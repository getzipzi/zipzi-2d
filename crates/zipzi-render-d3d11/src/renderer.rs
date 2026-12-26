use anyhow::{ensure, Context, Result};
use std::sync::Arc;
use windows::{
    core::s,
    Win32::Graphics::{Direct3D11::*, Dxgi::Common::*},
};
use zipzi_core::DrawableFrame;
use zipzi_render::{
    gpu::inverse_affine,
    mask_jobs::{MaskJobs, MaskSharing},
    ColorPlan, ScenePlan, ViewportConfig,
};

use crate::{
    encoding::ConstantBuffers,
    resources::{buffer, dynamic_buffer, valid_extent, MAX_TEXTURE_DIMENSION},
    D3d11Target, D3d11TextureCatalog, D3d11ValidationError,
};

/// Records on a private deferred context. All lists from this renderer must
/// execute on the immediate context of its device.
pub struct D3d11Renderer {
    pub(crate) device: ID3D11Device,
    pub(crate) deferred: ID3D11DeviceContext,
    pub(crate) input: ID3D11InputLayout,
    pub(crate) vertex: ID3D11VertexShader,
    pub(crate) pixel: ID3D11PixelShader,
    pub(crate) mask_pixel: ID3D11PixelShader,
    pub(crate) raw_pixel: ID3D11PixelShader,
    pub(crate) blend: [ID3D11BlendState; 3],
    pub(crate) raster: [ID3D11RasterizerState; 3],
    pub(crate) samplers: [Option<ID3D11SamplerState>; 2],
    pub(crate) frame: Option<Arc<DrawableFrame>>,
    pub(crate) plan: ScenePlan,
    pub(crate) playback: zipzi_render::PlaybackMaterials,
    pub(crate) geometry: Option<Geometry>,
    constants: ConstantBuffers,
    pub(crate) masks: Vec<D3d11Target>,
    pub(crate) colors: Vec<D3d11Target>,
}

#[derive(Clone, Copy)]
pub(crate) struct DrawRange {
    pub(crate) count: u32,
    pub(crate) first_index: u32,
    pub(crate) base_vertex: i32,
}

pub(crate) struct Geometry {
    pub(crate) vertex: ID3D11Buffer,
    pub(crate) index: ID3D11Buffer,
    pub(crate) ranges: Vec<DrawRange>,
    pub(crate) vertices: Vec<[f32; 4]>,
    topology: Vec<Option<(usize, Topology)>>,
}

enum Topology {
    Full(Arc<[u32]>),
    Static(u64, usize),
    Dynamic,
}

struct Stream<'a> {
    positions: &'a [zipzi_core::Vec2],
    uvs: &'a [zipzi_core::Vec2],
    indices: &'a [u32],
    topology: Topology,
}

enum Input<'a> {
    Full(&'a zipzi_render::RenderModel),
    Playback(zipzi_render::RenderFrameView<'a>),
}

impl D3d11Renderer {
    pub fn clear_model(&mut self) {
        self.frame = None;
        self.playback = Default::default();
        self.geometry = None;
        self.constants.clear();
        self.plan = ScenePlan::default();
        self.masks.clear();
        self.colors.clear();
    }

    pub fn record(
        &mut self,
        output: &D3d11Target,
        model: impl Into<zipzi_render::RenderModel>,
        view: ViewportConfig,
        textures: &D3d11TextureCatalog<'_>,
        boundary: impl FnMut(&'static str),
    ) -> Result<ID3D11CommandList> {
        self.record_input(output, Input::Full(&model.into()), view, textures, boundary)
    }
    pub fn record_playback(
        &mut self,
        output: &D3d11Target,
        frame: zipzi_render::RenderFrameView<'_>,
        view: ViewportConfig,
        textures: &D3d11TextureCatalog<'_>,
        boundary: impl FnMut(&'static str),
    ) -> Result<ID3D11CommandList> {
        self.record_input(output, Input::Playback(frame), view, textures, boundary)
    }
    fn record_input(
        &mut self,
        output: &D3d11Target,
        frame: Input<'_>,
        view: ViewportConfig,
        textures: &D3d11TextureCatalog<'_>,
        mut boundary: impl FnMut(&'static str),
    ) -> Result<ID3D11CommandList> {
        ensure!(
            unsafe { output.texture.GetDevice()? } == self.device,
            "D3D11 output belongs to a different device"
        );
        ensure!(
            output.extent.map(|v| v as f32) == [view.target_extent.x, view.target_extent.y],
            "Viewport and D3D11 output extent differ"
        );
        unsafe { self.device.GetDeviceRemovedReason()? };
        textures.validate_device(&self.device)?;
        inverse_affine(view.transform).map_err(status)?;
        let mut filters = &[][..];
        match frame {
            Input::Full(model) => {
                filters = model.filters.as_slice();
                let frame =
                    zipzi_render::clip_render_geometry(model.frame.clone()).map_err(status)?;
                if self
                    .frame
                    .as_ref()
                    .is_none_or(|old| !Arc::ptr_eq(old, &frame))
                {
                    self.plan.update(&frame, textures).map_err(status)?;
                    self.frame = None;
                    self.playback = Default::default();
                    boundary("native_d3d11_plan_ready");
                    let streams = frame
                        .drawables
                        .iter()
                        .map(|m| {
                            m.renderable.then(|| Stream {
                                positions: &m.positions,
                                uvs: &m.uvs,
                                indices: &m.indices,
                                topology: Topology::Full(m.indices.clone()),
                            })
                        })
                        .collect();
                    self.sync_geometry(streams)?;
                    self.frame = Some(frame);
                }
            }
            Input::Playback(frame) => {
                self.plan.update_playback(frame, textures).map_err(status)?;
                self.frame = None;
                boundary("native_d3d11_plan_ready");
                let mut streams = Vec::new();
                streams.resize_with(frame.mesh_count(), || None);
                for d in frame.draws().chain(frame.dependencies()) {
                    streams[d.mesh] = Some(Stream {
                        positions: d.positions,
                        uvs: d.uvs,
                        indices: d.indices,
                        topology: d.static_image.map_or(Topology::Dynamic, |j| {
                            Topology::Static(frame.generation(), j)
                        }),
                    });
                }
                self.sync_geometry(streams)?;
                self.playback.update(frame);
            }
        }
        boundary("model_synced");
        boundary("encode_begin");
        let color = ColorPlan::new(
            &self.plan,
            view,
            (output.extent[0], output.extent[1]),
            false,
            false,
        )
        .map_err(status)?
        .with_filters(filters);
        let sizes = color.sizes.iter().map(|&(w, h)| [w, h]);
        if !sizes.clone().all(valid_extent) {
            return Err(status(zipzi_core::Status::error(
                "OFFSCREEN_BUDGET_EXCEEDED",
                "D3D11 offscreen exceeds device limits",
            )));
        }
        let color_bytes = color.layout.bytes_with_output();
        if color_bytes > zipzi_render::OFFSCREEN_BUDGET_BYTES as u64 {
            return Err(status(zipzi_core::Status::error(
                "OFFSCREEN_BUDGET_EXCEEDED",
                "D3D11 color attachments exceed the budget",
            )));
        }
        let masks = MaskJobs::fit(
            &self.plan,
            view,
            MAX_TEXTURE_DIMENSION,
            color_bytes,
            MaskSharing::RequestedScale,
        )
        .map_err(status)?;
        boundary("native_d3d11_layout_ready");
        prepare_targets(&self.device, &mut self.colors, sizes)?;
        prepare_targets(
            &self.device,
            &mut self.masks,
            masks.jobs.iter().map(|job| job.extent()),
        )?;
        boundary("native_d3d11_targets_ready");

        let mut constants = std::mem::take(&mut self.constants);
        let encoded =
            crate::encoding::encode(self, output, textures, &color, &masks, &mut constants);
        boundary("native_d3d11_encoded");
        self.constants = constants;
        // Discard even a partial recording on error before accepting another frame.
        let mut commands = None;
        let finished = unsafe { self.deferred.FinishCommandList(false, Some(&mut commands)) };
        encoded?;
        finished?;
        commands.context("D3D11 model command list")
    }
}

impl D3d11Renderer {
    fn sync_geometry(&mut self, streams: Vec<Option<Stream<'_>>>) -> Result<()> {
        if let Some(g) = self.geometry.as_mut().filter(|g| g.matches(&streams)) {
            g.vertices.truncate(4);
            for m in streams.into_iter().flatten() {
                g.vertices
                    .extend(zipzi_render::gpu::vertices(m.positions, m.uvs));
            }
        } else {
            self.geometry = Some(Geometry::new(&self.device, streams)?);
        }
        Ok(())
    }
}
impl Geometry {
    fn matches(&self, streams: &[Option<Stream<'_>>]) -> bool {
        self.topology.len() == streams.len()
            && self
                .topology
                .iter()
                .zip(streams)
                .all(|(old, m)| match (old, m) {
                    (None, None) => true,
                    (Some((len, top)), Some(m)) if *len == m.positions.len() => {
                        match (top, &m.topology) {
                            (Topology::Full(a), Topology::Full(b)) => Arc::ptr_eq(a, b),
                            (Topology::Static(a, i), Topology::Static(b, j)) => a == b && i == j,
                            _ => false,
                        }
                    }
                    _ => false,
                })
    }
    fn new(device: &ID3D11Device, streams: Vec<Option<Stream<'_>>>) -> Result<Self> {
        // The first quad composites cropped offscreen textures in pixel space.
        let mut vertices = vec![
            [0., 0., 0., 0.],
            [1., 0., 1., 0.],
            [1., 1., 1., 1.],
            [0., 1., 0., 1.],
        ];
        let mut indices = vec![0_u32, 1, 2, 0, 2, 3];
        let mut ranges = Vec::with_capacity(streams.len());
        for stream in &streams {
            let base_vertex = i32::try_from(vertices.len())?;
            let first_index = u32::try_from(indices.len())?;
            if let Some(mesh) = stream {
                vertices.extend(zipzi_render::gpu::vertices(mesh.positions, mesh.uvs));
                indices.extend_from_slice(mesh.indices);
            }
            ranges.push(DrawRange {
                count: u32::try_from(indices.len())? - first_index,
                first_index,
                base_vertex,
            });
        }
        Ok(Self {
            vertex: dynamic_buffer(
                device,
                std::mem::size_of_val(vertices.as_slice()),
                D3D11_BIND_VERTEX_BUFFER,
            )?,
            index: buffer(device, &indices, D3D11_BIND_INDEX_BUFFER)?,
            ranges,
            vertices,
            topology: streams
                .into_iter()
                .map(|s| s.map(|m| (m.positions.len(), m.topology)))
                .collect(),
        })
    }
}

fn prepare_targets(
    device: &ID3D11Device,
    targets: &mut Vec<D3d11Target>,
    sizes: impl Iterator<Item = [u32; 2]>,
) -> Result<()> {
    let mut available = std::mem::take(targets);
    for extent in sizes {
        let target = match available.iter().position(|target| target.extent == extent) {
            Some(i) => available.swap_remove(i),
            None => D3d11Target::new(device, extent)?,
        };
        targets.push(target);
    }
    Ok(())
}

fn status(error: zipzi_core::Status) -> anyhow::Error {
    D3d11ValidationError(error).into()
}

impl D3d11Renderer {
    pub fn new(device: ID3D11Device) -> Result<Self> {
        let shader = zipzi_render_shaders::HLSL.as_bytes();
        let compile = crate::compile_shader;
        let vertex_code = compile(shader, "vs_draw", "vs_5_0")?;
        let pixel_code = compile(shader, "ps_draw", "ps_5_0")?;
        let mask_code = compile(shader, "ps_mask", "ps_5_0")?;
        let raw_code = compile(shader, "ps_extended_draw", "ps_5_0")?;
        let mut deferred = None;
        let mut input = None;
        let mut vertex = None;
        let mut pixel = None;
        let mut mask_pixel = None;
        let mut raw_pixel = None;
        unsafe {
            device.CreateDeferredContext(0, Some(&mut deferred))?;
            device.CreateInputLayout(
                &[
                    D3D11_INPUT_ELEMENT_DESC {
                        SemanticName: s!("POSITION"),
                        Format: DXGI_FORMAT_R32G32_FLOAT,
                        ..Default::default()
                    },
                    D3D11_INPUT_ELEMENT_DESC {
                        SemanticName: s!("TEXCOORD"),
                        Format: DXGI_FORMAT_R32G32_FLOAT,
                        AlignedByteOffset: 8,
                        ..Default::default()
                    },
                ],
                &vertex_code,
                Some(&mut input),
            )?;
            device.CreateVertexShader(&vertex_code, None, Some(&mut vertex))?;
            device.CreatePixelShader(&pixel_code, None, Some(&mut pixel))?;
            device.CreatePixelShader(&mask_code, None, Some(&mut mask_pixel))?;
            device.CreatePixelShader(&raw_code, None, Some(&mut raw_pixel))?;
        }
        let raster = |cull, ccw: bool| -> Result<ID3D11RasterizerState> {
            let mut state = None;
            unsafe {
                device.CreateRasterizerState(
                    &D3D11_RASTERIZER_DESC {
                        FillMode: D3D11_FILL_SOLID,
                        CullMode: cull,
                        FrontCounterClockwise: ccw.into(),
                        DepthClipEnable: true.into(),
                        ..Default::default()
                    },
                    Some(&mut state),
                )?;
            }
            state.context("D3D11 rasterizer")
        };
        let blend = |src, dst, src_alpha, dst_alpha| -> Result<ID3D11BlendState> {
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: src,
                DestBlend: dst,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: src_alpha,
                DestBlendAlpha: dst_alpha,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut state = None;
            unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
            state.context("D3D11 blend state")
        };
        let sampler = |mode| -> Result<Option<ID3D11SamplerState>> {
            let mut state = None;
            unsafe {
                device.CreateSamplerState(
                    &D3D11_SAMPLER_DESC {
                        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                        AddressU: mode,
                        AddressV: mode,
                        AddressW: mode,
                        MaxAnisotropy: 1,
                        ComparisonFunc: D3D11_COMPARISON_NEVER,
                        MaxLOD: f32::MAX,
                        ..Default::default()
                    },
                    Some(&mut state),
                )?;
            }
            Ok(state)
        };
        Ok(Self {
            deferred: deferred.context("D3D11 deferred context")?,
            input: input.context("D3D11 input layout")?,
            vertex: vertex.context("D3D11 vertex shader")?,
            pixel: pixel.context("D3D11 pixel shader")?,
            mask_pixel: mask_pixel.context("D3D11 mask shader")?,
            raw_pixel: raw_pixel.context("D3D11 blend shader")?,
            raster: [
                raster(D3D11_CULL_NONE, true)?,
                raster(D3D11_CULL_BACK, true)?,
                raster(D3D11_CULL_BACK, false)?,
            ],
            blend: [
                blend(
                    D3D11_BLEND_ONE,
                    D3D11_BLEND_INV_SRC_ALPHA,
                    D3D11_BLEND_ONE,
                    D3D11_BLEND_INV_SRC_ALPHA,
                )?,
                blend(
                    D3D11_BLEND_ONE,
                    D3D11_BLEND_ONE,
                    D3D11_BLEND_ZERO,
                    D3D11_BLEND_ONE,
                )?,
                blend(
                    D3D11_BLEND_ZERO,
                    D3D11_BLEND_SRC_COLOR,
                    D3D11_BLEND_ZERO,
                    D3D11_BLEND_ONE,
                )?,
            ],
            samplers: [
                sampler(D3D11_TEXTURE_ADDRESS_WRAP)?,
                sampler(D3D11_TEXTURE_ADDRESS_CLAMP)?,
            ],
            device,
            frame: None,
            playback: Default::default(),
            plan: ScenePlan::default(),
            geometry: None,
            constants: ConstantBuffers::default(),
            masks: Vec::new(),
            colors: Vec::new(),
        })
    }
}
