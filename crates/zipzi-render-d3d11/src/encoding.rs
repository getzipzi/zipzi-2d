use anyhow::Result;
use std::collections::{hash_map::Entry, HashMap};
use windows::Win32::Graphics::{
    Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D11::*,
    Dxgi::Common::DXGI_FORMAT_R32_UINT,
};
use zipzi_render::{
    draw::{DrawBlend, DrawParams, FaceMode},
    mask_jobs::MaskJobs,
    ColorPlan, TargetItem,
};

use crate::{
    renderer::DrawRange,
    resources::{dynamic_buffer, write_discard},
    D3d11Renderer, D3d11Target, D3d11TextureCatalog,
};

#[derive(Clone, Copy, PartialEq)]
enum Program {
    Mask,
    Legacy(usize),
    Raw,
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

/// Pack the nine HLSL registers. Mask translation occupies z, clip translation w.
fn draw_constants(p: &DrawParams) -> Constants {
    let [clip_x, clip_y] = p.clip_rows();
    let [mask_x, mask_y] = p.mask.as_ref().map_or([[0.; 4]; 2], |m| {
        m.uv_rows().map(|[x, y, offset]| [x, y, offset, 0.])
    });
    let [color, alpha] = p.blend.raw_modes();
    let flag = |value| u8::from(value) as f32;
    [
        clip_x,
        clip_y,
        p.multiply_color,
        p.screen_color,
        mask_x,
        mask_y,
        [
            p.opacity,
            flag(p.mask.is_some()),
            flag(p.mask.is_some_and(|m| m.inverted)),
            p.blend.legacy_code() as f32,
        ],
        [flag(p.composite), color as f32, alpha as f32, 0.],
        p.dark_color,
    ]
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
                    let [w, h] = target.extent;
                    let params = DrawParams::mask_source((w, h), view, mesh, |_| true);
                    encoder.draw(
                        Program::Mask,
                        range,
                        textures.view(&mesh.texture_asset_id)?,
                        None,
                        &params,
                    )?;
                }
            }
        }
    }
    let surface = |id| color.slot(id).map_or(output, |slot| &renderer.colors[slot]);
    for (pass, items) in color.passes() {
        let target = surface(pass.target);
        if pass.clear {
            encoder.clear(target);
        }
        let mut destination = encoder.snapshot(target, pass.snapshot);
        encoder.bind(target);
        for &item in items {
            // Native D3D11 textures repeat by default unless the mesh overrides it.
            let params = pass
                .draw_params(&color.layout, frame, masks, item, |_| true)
                .map_err(|s| anyhow::anyhow!("{}", s.message))?;
            let (range, source) = match item {
                TargetItem::Draw(id) => (
                    geometry.ranges[id.0],
                    textures.view(&frame.drawables[id.0].texture_asset_id)?,
                ),
                TargetItem::Composite(id) => (
                    DrawRange {
                        count: 6,
                        first_index: 0,
                        base_vertex: 0,
                    },
                    &surface(id).view,
                ),
            };
            let program = match params.blend {
                DrawBlend::Legacy(_) => Program::Legacy(params.blend.legacy_code() as usize),
                DrawBlend::Extended { .. } => Program::Raw,
            };
            encoder.draw(program, range, source, destination.take(), &params)?;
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
    face: Option<FaceMode>,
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

    fn draw(
        &mut self,
        program: Program,
        range: DrawRange,
        source: &ID3D11ShaderResourceView,
        destination: Option<&ID3D11ShaderResourceView>,
        params: &DrawParams,
    ) -> Result<()> {
        let renderer = self.renderer;
        let c = &renderer.deferred;
        let data = draw_constants(params);
        let key = data.map(|row| row.map(f32::to_bits));
        if self.constant_key != Some(key) {
            let constant = self.constants.get(renderer, key, &data)?;
            let constants = [Some(constant.clone())];
            unsafe {
                c.VSSetConstantBuffers(0, Some(&constants));
                c.PSSetConstantBuffers(0, Some(&constants));
            }
            self.constant_key = Some(key);
        }
        let face = FaceMode::from_clip_rows(params.double_sided, data[0], data[1]);
        unsafe {
            if self.repeat != Some(params.repeat) {
                c.PSSetSamplers(
                    0,
                    Some(&[
                        renderer.samplers[usize::from(!params.repeat)].clone(),
                        renderer.samplers[1].clone(),
                    ]),
                );
                self.repeat = Some(params.repeat);
            }
            if self.program != Some(program) {
                let (pixel, blend) = match program {
                    Program::Mask => (&renderer.mask_pixel, Some(&renderer.blend[0])),
                    Program::Legacy(index) => (&renderer.pixel, Some(&renderer.blend[index])),
                    Program::Raw => (&renderer.raw_pixel, None),
                };
                c.PSSetShader(pixel, None);
                c.OMSetBlendState(blend, None, u32::MAX);
                self.program = Some(program);
            }
            if self.face != Some(face) {
                c.RSSetState(&renderer.raster[face as usize]);
                self.face = Some(face);
            }
            c.PSSetShaderResources(
                0,
                Some(&[
                    Some(source.clone()),
                    params
                        .mask
                        .as_ref()
                        .map(|m| renderer.masks[m.slot].view.clone()),
                    destination.cloned(),
                ]),
            );
            c.DrawIndexed(range.count, range.first_index, range.base_vertex);
        }
        Ok(())
    }
}
