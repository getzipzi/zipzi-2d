use anyhow::Result;
use std::collections::{hash_map::Entry, HashMap};
use windows::Win32::Graphics::{
    Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D11::*,
    Dxgi::Common::DXGI_FORMAT_R32_UINT,
};
use zipzi_core::BlendMode;
use zipzi_render::{
    gpu::{MaskLayout, EMPTY_MASK_LAYOUT},
    mask_jobs::MaskJobs,
    Affine2, ColorPlan, TargetItem,
};

use crate::{
    renderer::DrawRange,
    resources::{dynamic_buffer, write_discard},
    D3d11Renderer, D3d11Target, D3d11TextureCatalog,
};

#[derive(Clone, Copy, PartialEq)]
enum Program {
    Mask,
    Legacy(BlendMode),
    Raw(u32),
}

type Constants = [[f32; 4]; 9];
type ConstantKey = [[u32; 4]; 9];
#[derive(Default)]
pub(crate) struct ConstantBuffers {
    buffers: Vec<ID3D11Buffer>,
    used: HashMap<ConstantKey, usize>,
}

impl ConstantBuffers {
    pub(crate) fn clear(&mut self) {
        self.buffers.clear();
        self.used.clear();
    }

    fn begin(&mut self) {
        // Retain only the last recording's working set, never a pose history.
        self.buffers.truncate(self.used.len());
        self.used.clear();
    }

    fn get(
        &mut self,
        renderer: &D3d11Renderer,
        key: ConstantKey,
        data: &Constants,
    ) -> Result<&ID3D11Buffer> {
        let next = self.used.len();
        let slot = match self.used.entry(key) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                if next == self.buffers.len() {
                    self.buffers.push(dynamic_buffer(
                        &renderer.device,
                        std::mem::size_of::<Constants>(),
                        D3D11_BIND_CONSTANT_BUFFER,
                    )?);
                }
                write_discard(&renderer.deferred, &self.buffers[next], data)?;
                *entry.insert(next)
            }
        };
        Ok(&self.buffers[slot])
    }
}

struct Draw<'a> {
    range: DrawRange,
    source: &'a ID3D11ShaderResourceView,
    mask: Option<&'a ID3D11ShaderResourceView>,
    destination: Option<&'a ID3D11ShaderResourceView>,
    data: Constants,
    program: Program,
    double_sided: bool,
    repeat: bool,
}

impl<'a> Draw<'a> {
    fn new(
        range: DrawRange,
        source: &'a ID3D11ShaderResourceView,
        view: Affine2,
        extent: [u32; 2],
        program: Program,
    ) -> Self {
        let [w, h] = extent.map(|n| n as f32);
        let (legacy, raw_color, raw_alpha) = match program {
            Program::Mask | Program::Legacy(BlendMode::Normal) => (0., 0., 0.),
            Program::Legacy(BlendMode::Additive) => (1., 0., 0.),
            Program::Legacy(BlendMode::Multiplicative) => (2., 0., 0.),
            Program::Raw(mode) => (0., (mode & 255) as f32, ((mode >> 8) & 255) as f32),
        };
        Self {
            range,
            source,
            mask: None,
            destination: None,
            program,
            double_sided: true,
            repeat: true,
            data: [
                [
                    2. * view.a.x / w,
                    2. * view.b.x / w,
                    0.,
                    2. * view.origin.x / w - 1.,
                ],
                [
                    -2. * view.a.y / h,
                    -2. * view.b.y / h,
                    0.,
                    1. - 2. * view.origin.y / h,
                ],
                [1.; 4],
                [0.; 4],
                [0.; 4],
                [0.; 4],
                [1., 0., 0., legacy],
                [0., raw_color, raw_alpha, 0.],
                [0.; 4],
            ],
        }
    }

    fn masked(
        &mut self,
        target: &'a D3d11Target,
        layout: MaskLayout,
        space: Affine2,
        inverted: bool,
    ) {
        let size = layout.logical_size;
        self.mask = Some(&target.view);
        self.data[4] = [
            space.a.x / size.x,
            space.b.x / size.x,
            (space.origin.x - layout.origin.x) / size.x,
            0.,
        ];
        self.data[5] = [
            space.a.y / size.y,
            space.b.y / size.y,
            (space.origin.y - layout.origin.y) / size.y,
            0.,
        ];
        self.data[6][1] = 1.;
        self.data[6][2] = u8::from(inverted) as f32;
    }
}

pub(crate) fn encode(
    renderer: &D3d11Renderer,
    output: &D3d11Target,
    textures: &D3d11TextureCatalog<'_>,
    color: &ColorPlan,
    masks: &MaskJobs,
    constants: &mut ConstantBuffers,
) -> Result<()> {
    let geometry = renderer.geometry.as_ref().unwrap();
    let frame = renderer.frame.as_ref().unwrap();
    let c = &renderer.deferred;
    // Upload on every list, including view-only redraws of the same frame: the
    // preceding recording may never have been submitted by the host.
    write_discard(c, &geometry.vertex, &geometry.vertices)?;
    constants.begin();
    unsafe {
        c.IASetInputLayout(&renderer.input);
        c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.IASetVertexBuffers(
            0,
            1,
            Some(&Some(geometry.vertex.clone())),
            Some(&16),
            Some(&0),
        );
        c.IASetIndexBuffer(&geometry.index, DXGI_FORMAT_R32_UINT, 0);
        c.VSSetShader(&renderer.vertex, None);
    }
    let mut encoder = Encoder {
        renderer,
        bound: None,
        repeat: None,
        program: None,
        face: None,
        constant_key: None,
        constants,
    };
    // An Editor frame may be discarded before submission. Each list establishes
    // the contents of every scratch attachment it reads, including pooled masks.
    for (job, target) in masks.jobs.iter().zip(&renderer.masks) {
        encoder.clear(target);
        if job.layout.is_some() {
            let view = job.transform(0, 0);
            for id in &renderer.plan.masks()[job.mask.0].sources {
                let mesh = &frame.drawables[id.0];
                let range = geometry.ranges[id.0];
                if range.count > 0 {
                    let mut draw = Draw::new(
                        range,
                        textures.view(&mesh.texture_asset_id)?,
                        view,
                        target.extent,
                        Program::Mask,
                    );
                    draw.double_sided = mesh.double_sided;
                    draw.repeat = mesh.texture_repeat.unwrap_or(true);
                    encoder.draw(&draw)?;
                }
            }
        }
    }
    let surface = |id| color.slot(id).map_or(output, |slot| &renderer.colors[slot]);
    for (pass, items) in color.passes() {
        let target = surface(pass.target);
        let parent_layout = color.layout.surfaces[pass.target.0];
        if pass.clear {
            encoder.clear(target);
        }
        let mut destination = encoder.snapshot(target, pass.snapshot);
        encoder.bind(target);
        for &item in items {
            let mut draw = match item {
                TargetItem::Draw(id) => {
                    let mesh = &frame.drawables[id.0];
                    let program = mesh
                        .raw_blend_mode
                        .map_or(Program::Legacy(mesh.blend_mode), Program::Raw);
                    let mut draw = Draw::new(
                        geometry.ranges[id.0],
                        textures.view(&mesh.texture_asset_id)?,
                        parent_layout.transform,
                        target.extent,
                        program,
                    );
                    draw.data[2] = mesh.multiply_color;
                    draw.data[3] = mesh.screen_color;
                    draw.data[6][0] = mesh.opacity;
                    draw.data[8] = [
                        mesh.dark_color[0],
                        mesh.dark_color[1],
                        mesh.dark_color[2],
                        0.,
                    ];
                    draw.double_sided = mesh.double_sided;
                    draw.repeat = mesh.texture_repeat.unwrap_or(true);
                    if let Some(slot) = masks.mesh(id) {
                        draw.masked(
                            &renderer.masks[slot],
                            masks.jobs[slot].layout.unwrap_or(EMPTY_MASK_LAYOUT),
                            Affine2::IDENTITY,
                            mesh.inverted_mask,
                        );
                    }
                    draw
                }
                TargetItem::Composite(child) => {
                    let group = &frame.offscreens[child.0 - 1];
                    let layout = color.layout.surfaces[child.0];
                    let view = layout.composite_view(parent_layout);
                    let program = if group.blend_mode == 0 {
                        Program::Legacy(BlendMode::Normal)
                    } else {
                        Program::Raw(group.blend_mode)
                    };
                    let mut draw = Draw::new(
                        DrawRange {
                            count: 6,
                            first_index: 0,
                            base_vertex: 0,
                        },
                        &surface(child).view,
                        view,
                        [parent_layout.size.0, parent_layout.size.1],
                        program,
                    );
                    draw.repeat = false;
                    draw.data[2] = group.multiply_color;
                    draw.data[3] = group.screen_color;
                    draw.data[6][0] = group.opacity;
                    draw.data[7][0] = 1.;
                    if let Some(slot) = masks.group(child) {
                        let mask_view = layout
                            .composite_mask_view()
                            .map_err(|s| anyhow::anyhow!("{}", s.message))?;
                        draw.masked(
                            &renderer.masks[slot],
                            masks.jobs[slot].layout.unwrap_or(EMPTY_MASK_LAYOUT),
                            mask_view,
                            group.flags & 8 != 0,
                        );
                    }
                    draw
                }
            };
            draw.destination = destination.take();
            encoder.draw(&draw)?;
        }
    }
    encoder.unbind();
    Ok(())
}

struct Encoder<'a, 'cache> {
    renderer: &'a D3d11Renderer,
    bound: Option<&'a D3d11Target>,
    repeat: Option<bool>,
    program: Option<Program>,
    face: Option<usize>,
    constant_key: Option<ConstantKey>,
    constants: &'cache mut ConstantBuffers,
}

impl<'a> Encoder<'a, '_> {
    fn unbind(&mut self) {
        unsafe {
            self.renderer
                .deferred
                .PSSetShaderResources(0, Some(&[None, None, None]));
            self.renderer.deferred.OMSetRenderTargets(None, None);
        }
        self.bound = None;
    }

    fn bind(&mut self, target: &'a D3d11Target) {
        if self.bound.is_some_and(|prev| std::ptr::eq(prev, target)) {
            return;
        }
        self.unbind();
        unsafe {
            let c = &self.renderer.deferred;
            c.OMSetRenderTargets(Some(&[Some(target.rtv.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: target.extent[0] as f32,
                Height: target.extent[1] as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
        }
        self.bound = Some(target);
    }

    fn clear(&mut self, target: &'a D3d11Target) {
        self.bind(target);
        unsafe {
            self.renderer
                .deferred
                .ClearRenderTargetView(&target.rtv, &[0.; 4])
        };
    }

    fn snapshot(
        &mut self,
        source: &D3d11Target,
        slot: Option<usize>,
    ) -> Option<&'a ID3D11ShaderResourceView> {
        let target = &self.renderer.colors[slot?];
        self.unbind();
        unsafe {
            self.renderer
                .deferred
                .CopyResource(&target.texture, &source.texture)
        };
        Some(&target.view)
    }

    fn draw(&mut self, draw: &Draw<'_>) -> Result<()> {
        let renderer = self.renderer;
        let c = &renderer.deferred;
        let key = draw.data.map(|row| row.map(f32::to_bits));
        if self.constant_key != Some(key) {
            let constant = self.constants.get(renderer, key, &draw.data)?;
            let constants = [Some(constant.clone())];
            unsafe {
                c.VSSetConstantBuffers(0, Some(&constants));
                c.PSSetConstantBuffers(0, Some(&constants));
            }
            self.constant_key = Some(key);
        }
        let determinant = draw.data[0][0] * draw.data[1][1] - draw.data[0][1] * draw.data[1][0];
        let face = if draw.double_sided {
            0
        } else if determinant < 0. {
            2
        } else {
            1
        };
        let program = match draw.program {
            Program::Raw(_) => Program::Raw(0),
            program => program,
        };
        unsafe {
            if self.repeat != Some(draw.repeat) {
                c.PSSetSamplers(
                    0,
                    Some(&[
                        renderer.samplers[usize::from(!draw.repeat)].clone(),
                        renderer.samplers[1].clone(),
                    ]),
                );
                self.repeat = Some(draw.repeat);
            }
            if self.program != Some(program) {
                let (pixel, blend) = match program {
                    Program::Mask => (&renderer.mask_pixel, Some(&renderer.blend[0])),
                    Program::Legacy(BlendMode::Normal) => {
                        (&renderer.pixel, Some(&renderer.blend[0]))
                    }
                    Program::Legacy(BlendMode::Additive) => {
                        (&renderer.pixel, Some(&renderer.blend[1]))
                    }
                    Program::Legacy(BlendMode::Multiplicative) => {
                        (&renderer.pixel, Some(&renderer.blend[2]))
                    }
                    Program::Raw(_) => (&renderer.raw_pixel, None),
                };
                c.PSSetShader(pixel, None);
                c.OMSetBlendState(blend, None, u32::MAX);
                self.program = Some(program);
            }
            if self.face != Some(face) {
                c.RSSetState(&renderer.raster[face]);
                self.face = Some(face);
            }
            c.PSSetShaderResources(
                0,
                Some(&[
                    Some(draw.source.clone()),
                    draw.mask.cloned(),
                    draw.destination.cloned(),
                ]),
            );
            c.DrawIndexed(
                draw.range.count,
                draw.range.first_index,
                draw.range.base_vertex,
            );
        }
        Ok(())
    }
}
