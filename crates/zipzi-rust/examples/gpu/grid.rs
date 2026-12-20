//! Same offscreen path for all skinning methods, including texture sampling.
use super::Result;
use bytemuck::{Pod, Zeroable};
use std::{collections::HashMap, ops::Range};
use wgpu::util::DeviceExt;
use zipzi_core::BlendMode;
use zipzi_rust::gpu::{Batch, WgpuContext, WgpuTargetConfig};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    uv: [f32; 2],
    index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq)]
struct Tint {
    light: [f32; 4],
    screen: [f32; 3],
    dark: [f32; 3],
}

struct Item {
    indices: Range<u32>,
    image: usize,
    pipeline: usize,
}
pub struct Grid {
    pub target: wgpu::Texture,
    view: wgpu::TextureView,
    inputs: Vec<wgpu::BindGroup>,
    pipelines: Vec<wgpu::RenderPipeline>,
    images: Vec<wgpu::BindGroup>,
    items: Vec<Item>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    tints: wgpu::Buffer,
    colors: Vec<Tint>,
}

fn blend(mode: usize) -> wgpu::BlendState {
    use wgpu::BlendFactor::*;
    let component = |src_factor, dst_factor| wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation: wgpu::BlendOperation::Add,
    };
    match mode {
        1 => wgpu::BlendState {
            color: component(One, One),
            alpha: component(Zero, One),
        },
        2 => wgpu::BlendState {
            color: component(Zero, Src),
            alpha: component(Zero, One),
        },
        3 => wgpu::BlendState {
            color: component(One, OneMinusSrc),
            alpha: component(One, OneMinusSrcAlpha),
        },
        _ => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
    }
}

impl Grid {
    pub fn new(ctx: &WgpuContext, batch: &Batch, bounds: [f32; 4], size: [u32; 2]) -> Result<Self> {
        let device = ctx.device();
        let n = batch.capacity() as u32;
        let [width, height] = size;
        let cols = (n as f32).sqrt().ceil() as u32;
        let rows = n.div_ceil(cols);
        let [left, bottom, right, top] = bounds;
        let w = width as f32 / cols as f32;
        let h = height as f32 / rows as f32;
        let scale = (w / (right - left).max(0.001)).min(h / (top - bottom).max(0.001)) * 1.86;
        let mut constants = [
            ("columns", cols as f64),
            ("rows", rows as f64),
            ("stride", batch.stride() as f64),
            ("cx", ((left + right) * 0.5) as f64),
            ("cy", ((top + bottom) * 0.5) as f64),
            ("sx", (scale / w) as f64),
            ("sy", (scale / h) as f64),
        ];
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = ctx.output_texture(WgpuTargetConfig {
            width,
            height,
            format,
        })?;
        let view = target.create_view(&Default::default());
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zipzi.grid.texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let mut pipelines = Vec::new();
        let mut inputs = Vec::new();
        // The same fragment, tint and texture path for all three modes.
        let skin = batch.vertex_buffers();
        let xy = [batch.positions()];
        for (source, buffers, specialization) in [
            (
                include_str!("positions.wgsl"),
                xy.as_slice(),
                ("stride", batch.stride() as f64),
            ),
            (
                zipzi_rust::gpu::VERTEX_WGSL,
                skin.as_slice(),
                ("bones_per_actor", f64::from(batch.bone_stride())),
            ),
        ] {
            constants[2] = specialization;
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zipzi.grid"),
                source: wgpu::ShaderSource::Wgsl(
                    format!("{source}\n{}", include_str!("draw.wgsl")).into(),
                ),
            });
            let entries: Vec<_> = (0..buffers.len())
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding: binding as u32,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("zipzi.grid.input"),
                entries: &entries,
            });
            let bindings: Vec<_> = buffers
                .iter()
                .enumerate()
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource: buffer.as_entire_binding(),
                })
                .collect();
            inputs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &frame_layout,
                entries: &bindings,
            }));
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("zipzi.grid"),
                bind_group_layouts: &[Some(&frame_layout), Some(&tex_layout)],
                immediate_size: 0,
            });
            let attributes = wgpu::vertex_attr_array![0=>Float32x2,1=>Uint32];
            let tint = wgpu::vertex_attr_array![2=>Float32x4,3=>Float32x3,4=>Float32x3];
            let buffers = [
                wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                },
                wgpu::VertexBufferLayout {
                    array_stride: size_of::<Tint>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &tint,
                },
            ];
            for mode in 0..4 {
                let color = wgpu::ColorTargetState {
                    format,
                    blend: Some(blend(mode)),
                    write_mask: wgpu::ColorWrites::ALL,
                };
                let vertex = wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        ..Default::default()
                    },
                    buffers: &buffers,
                };
                let selector = [("multiply", if mode == 2 { 1. } else { 0. })];
                let fragment = wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &selector,
                        ..Default::default()
                    },
                    targets: &[Some(color)],
                };
                pipelines.push(
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("zipzi.grid"),
                        layout: Some(&layout),
                        vertex,
                        fragment: Some(fragment),
                        primitive: Default::default(),
                        depth_stencil: None,
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    }),
                );
            }
        }
        let model = batch.clip().model();
        let mut lookup = HashMap::new();
        let mut images = Vec::new();
        let mut items = Vec::new();
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for part in batch.parts() {
            let key = (part.texture, part.texture_repeat.unwrap_or(false));
            let image = if let Some(&i) = lookup.get(&key) {
                i
            } else {
                let id = &model.document().asset_order()[part.texture];
                let asset = model.document().asset(id).ok_or("missing asset")?;
                let data = model.resources().read_texture(asset)?;
                let tex = ctx.upload_rgba8(data.width, data.height, &data.rgba, &[])?;
                let view = tex.create_view(&Default::default());
                let mode = if key.1 {
                    wgpu::AddressMode::Repeat
                } else {
                    wgpu::AddressMode::ClampToEdge
                };
                let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: mode,
                    address_mode_v: mode,
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                });
                let i = images.len();
                images.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &tex_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                    ],
                }));
                lookup.insert(key, i);
                i
            };
            let pipeline = match (part.raw_blend_mode, part.blend) {
                (Some(10), _) => 3,
                (Some(_), _) => return Err("unsupported extended blend in grid".into()),
                (None, BlendMode::Normal) => 0,
                (None, BlendMode::Additive) => 1,
                (None, BlendMode::Multiplicative) => 2,
            };
            let start = u32::try_from(indices.len())?;
            let base = u32::try_from(vertices.len())?;
            vertices.extend(
                part.uvs
                    .iter()
                    .zip(part.vertices)
                    .map(|(uv, index)| Vertex {
                        uv: [uv.x, uv.y],
                        index: index as u32,
                    }),
            );
            u32::try_from(vertices.len())?;
            indices.extend(part.indices.iter().map(|i| base + i));
            items.push(Item {
                pipeline,
                image,
                indices: start..u32::try_from(indices.len())?,
            });
        }
        if indices.is_empty() {
            return Err("no triangles".into());
        }
        let make = |usage, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        let vertices = make(wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&vertices));
        let indices = make(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&indices));
        let tint_count = items
            .len()
            .checked_mul(batch.capacity())
            .ok_or("tint count overflow")?;
        let bytes = tint_count
            .checked_mul(size_of::<Tint>())
            .ok_or("tint size overflow")? as u64;
        if bytes > device.limits().max_buffer_size {
            return Err("tint buffer too large".into());
        }
        let colors = vec![Tint::zeroed(); tint_count];
        let tints = make(
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            bytemuck::cast_slice(&colors),
        );
        Ok(Self {
            target,
            view,
            inputs,
            pipelines,
            images,
            items,
            vertices,
            indices,
            tints,
            colors,
        })
    }

    pub fn draw(
        &mut self,
        batch: &Batch,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) -> usize {
        let mut dirty = false;
        for actor in 0..batch.len() {
            for d in batch.draws(actor) {
                let [r, g, b] = d.appearance.multiply;
                let tint = Tint {
                    light: [r, g, b, d.appearance.opacity],
                    screen: d.appearance.screen,
                    dark: d.dark,
                };
                let dst = &mut self.colors[d.part * batch.capacity() + actor];
                if *dst != tint {
                    *dst = tint;
                    dirty = true;
                }
            }
        }
        if dirty {
            queue.write_buffer(&self.tints, 0, bytemuck::cast_slice(&self.colors));
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("zipzi.grid"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        let source = usize::from(batch.mode() == Some(zipzi_rust::gpu::Skinning::Vertex));
        pass.set_bind_group(0, &self.inputs[source], &[]);
        let mut first = 0;
        let mut calls = 0;
        // Different layouts are split into runs. Only identical ordered
        // lists can share one instanced draw per part.
        while first < batch.len() {
            let order = batch.draws(first);
            let mut end = first + 1;
            while end < batch.len()
                && order
                    .iter()
                    .map(|d| d.part)
                    .eq(batch.draws(end).iter().map(|d| d.part))
            {
                end += 1;
            }
            for draw in order {
                let item = &self.items[draw.part];
                pass.set_pipeline(&self.pipelines[source * 4 + item.pipeline]);
                pass.set_bind_group(1, &self.images[item.image], &[]);
                let offset = (draw.part * batch.capacity() * size_of::<Tint>()) as u64;
                pass.set_vertex_buffer(1, self.tints.slice(offset..));
                pass.draw_indexed(item.indices.clone(), 0, first as u32..end as u32);
                calls += 1;
            }
            first = end;
        }
        calls
    }
}
