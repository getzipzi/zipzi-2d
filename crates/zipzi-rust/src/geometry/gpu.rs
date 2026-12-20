//! Batched vertex and compute skinning. One independently sampled
//! pose per instance. Submit the encoder before reusing the batch on its queue.
use super::*;
use crate::{RigClip, RigPlayer};
use bytemuck::{Pod, Zeroable};
use std::{sync::mpsc, time::Duration};
use wgpu::{util::DeviceExt, BufferUsages as Usage};
pub use zipzi_render_wgpu::{WgpuContext, WgpuTargetConfig};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    local: [f32; 2],
    index: u32,
    count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Weight {
    local: [f32; 2],
    bone: u32,
    weight: f32,
}

/// Include in a vertex shader using `Batch::vertex_buffers`. Set the
/// `bones_per_actor` override to `Batch::bone_stride()` and call
/// `skinned_position(instance_index, vertex_index)` with a clip-local index.
pub const VERTEX_WGSL: &str = include_str!("skin.wgsl");

/// How to produce world-space vertex positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skinning {
    /// Reference implementation. Upload the CPU player's positions.
    Cpu,
    /// Upload affine matrices and run one WGSL compute pass.
    Compute,
    /// Prepare poses for the caller's vertex shader. No intermediate XY write.
    Vertex,
}

/// Static texture/geometry pairing. Positions are relative to an actor's base.
pub struct Part<'a> {
    pub mesh: usize,
    pub texture: usize,
    pub vertices: Range<usize>,
    pub uvs: &'a [Vec2],
    pub indices: &'a [u32],
    pub blend: BlendMode,
    pub raw_blend_mode: Option<u32>,
    pub double_sided: bool,
    pub texture_repeat: Option<bool>,
}

#[derive(Clone, Copy, Debug)]
pub struct BatchDraw {
    pub part: usize,
    pub appearance: Appearance,
    pub dark: [f32; 3],
}

struct Region {
    mesh: usize,
    image: usize,
    vertices: Range<usize>,
}

struct StaticData {
    parts: Vec<Region>,
    starts: Vec<usize>,
    vertices: Vec<Vertex>,
    weights: Vec<Weight>,
}

fn limit() -> Status {
    Status::error("GPU_BATCH_LIMIT", "Clip or batch exceeds device limits")
}

fn buffer_size<T>(n: usize, max: u64) -> Result<u64, Status> {
    let size = n.checked_mul(size_of::<T>()).ok_or_else(limit)? as u64;
    if size == 0 || size > max {
        return Err(limit());
    }
    Ok(size)
}

impl StaticData {
    fn compile(clip: &RigClip, bones: u32, max: u64) -> Result<Self, Status> {
        let meshes = &clip.geometry().meshes;
        let mut used = vec![false; meshes.len()];
        for &m in clip.layouts().flatten() {
            used[m] = true;
        }
        let mut data = Self {
            parts: Vec::new(),
            starts: vec![0; meshes.len()],
            vertices: Vec::new(),
            weights: Vec::new(),
        };
        for (id, m) in meshes.iter().enumerate().filter(|(i, _)| used[*i]) {
            data.starts[id] = data.parts.len();
            // Sequence frames changing only texture/UVs share position storage.
            let mut shared = None;
            for (image, img) in m.images.iter().enumerate() {
                let base = img.replacement.as_deref().unwrap_or(&m.base);
                let reusable =
                    img.replacement.is_none() || matches!(m.binding, Binding::Weighted { .. });
                let vertices = if let Some(range) = shared.clone().filter(|_| reusable) {
                    range
                } else {
                    let first = data.vertices.len();
                    buffer_size::<Vertex>(first.saturating_add(base.len()), max)?;
                    match &m.binding {
                        Binding::Weighted { ends, influences } => {
                            buffer_size::<Weight>(
                                data.weights.len().saturating_add(influences.len()),
                                max,
                            )?;
                            let start = data.weights.len();
                            data.weights.extend(influences.iter().map(|w| Weight {
                                local: [w.local.x, w.local.y],
                                bone: w.bone as u32,
                                weight: w.weight,
                            }));
                            let mut last = 0;
                            for &end in ends {
                                if end <= last {
                                    return Err(Status::error(
                                        "GPU_WEIGHTS",
                                        "Empty vertex binding",
                                    ));
                                }
                                data.vertices.push(Vertex {
                                    local: [0.; 2],
                                    index: (start + last) as u32,
                                    count: (end - last) as u32,
                                });
                                last = end;
                            }
                        }
                        other => {
                            let index = match other {
                                Binding::Rigid(b) => *b as u32,
                                _ => bones, // Extra identity matrix for unparented geometry.
                            };
                            data.vertices.extend(base.iter().map(|p| Vertex {
                                local: [p.x, p.y],
                                index,
                                count: 0,
                            }));
                        }
                    }
                    let range = first..data.vertices.len();
                    if reusable {
                        shared = Some(range.clone());
                    }
                    range
                };
                if img.uvs.len() != vertices.len()
                    || m.indices.iter().any(|&v| v as usize >= vertices.len())
                {
                    return Err(Status::error("GPU_GEOMETRY", "UV/index mismatch"));
                }
                data.parts.push(Region {
                    mesh: id,
                    image,
                    vertices,
                });
            }
        }
        if data.weights.is_empty() {
            data.weights.push(Weight::zeroed());
        }
        Ok(data)
    }
}

/// A reusable GPU allocation for one immutable clip. The position stride
/// covers the union of reachable meshes, including hidden attachments.
pub struct Batch {
    clip: RigClip,
    player: RigPlayer,
    capacity: usize,
    stride: usize,
    parts: Vec<Region>,
    starts: Vec<usize>,
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    weights: wgpu::Buffer,
    bone_stride: u32,
    mode: Option<Skinning>,
    poses: wgpu::Buffer,
    positions: wgpu::Buffer,
    draws: Vec<BatchDraw>,
    ranges: Vec<Range<usize>>,
}

impl Batch {
    pub fn new(device: &wgpu::Device, clip: &RigClip, capacity: usize) -> Result<Self, Status> {
        let limits = device.limits();
        let max = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let max_groups = limits.max_compute_workgroups_per_dimension as usize;
        if capacity == 0 || capacity > max_groups {
            return Err(limit());
        }
        let bones = u32::try_from(clip.model().document().rig().unwrap().bones.len())
            .map_err(|_| limit())?;
        let bone_stride = bones.checked_add(1).ok_or_else(limit)?;
        let data = StaticData::compile(clip, bones, max)?;
        let stride = data.vertices.len();
        if stride.div_ceil(64) > max_groups {
            return Err(limit());
        }
        let xy_size = buffer_size::<[f32; 2]>(stride.saturating_mul(capacity), max)?;
        let pose_size =
            buffer_size::<[f32; 6]>(capacity.saturating_mul(bone_stride as usize), max)?;
        let storage = |label, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: Usage::STORAGE,
            })
        };
        let vertices = storage("zipzi.bind vertices", bytemuck::cast_slice(&data.vertices));
        let weights = storage("zipzi.weights", bytemuck::cast_slice(&data.weights));
        let dynamic = |label, size, extra| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: Usage::STORAGE | Usage::COPY_DST | extra,
                mapped_at_creation: false,
            })
        };
        let poses = dynamic("zipzi.poses", pose_size, Usage::empty());
        let positions = dynamic("zipzi.positions", xy_size, Usage::COPY_SRC | Usage::VERTEX);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("zipzi.skin"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("skin.wgsl"), include_str!("dispatch.wgsl")).into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("zipzi.skin"),
            layout: None,
            module: &module,
            entry_point: Some("skin"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[("bones_per_actor", f64::from(bone_stride))],
                ..Default::default()
            },
            cache: None,
        });
        let buffers = [&vertices, &weights, &poses, &positions];
        let entries = std::array::from_fn::<_, 4, _>(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: buffers[i].as_entire_binding(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zipzi.skin"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(Self {
            clip: clip.clone(),
            player: clip.player(),
            capacity,
            stride,
            parts: data.parts,
            starts: data.starts,
            pipeline,
            group,
            vertices,
            weights,
            bone_stride,
            mode: None,
            poses,
            positions,
            draws: Vec::new(),
            ranges: Vec::new(),
        })
    }

    pub fn clip(&self) -> &RigClip {
        &self.clip
    }
    /// Read-only storage buffers for VERTEX_WGSL at group 0, bindings 0..=2.
    pub fn vertex_buffers(&self) -> [&wgpu::Buffer; 3] {
        [&self.vertices, &self.weights, &self.poses]
    }
    pub fn bone_stride(&self) -> u32 {
        self.bone_stride
    }
    pub fn mode(&self) -> Option<Skinning> {
        self.mode
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }
    pub fn len(&self) -> usize {
        self.ranges.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
    pub fn stride(&self) -> usize {
        self.stride
    }
    /// CPU and compute modes only. Tightly packed model-space XY pairs.
    /// Add actor * stride to each Part's vertex range. Read visible parts only.
    pub fn positions(&self) -> &wgpu::Buffer {
        &self.positions
    }
    pub fn draws(&self, actor: usize) -> &[BatchDraw] {
        &self.draws[self.ranges[actor].clone()]
    }
    pub fn parts(&self) -> impl ExactSizeIterator<Item = Part<'_>> {
        self.parts.iter().map(|r| {
            let m = &self.clip.geometry().meshes[r.mesh];
            let img = &m.images[r.image];
            Part {
                mesh: r.mesh,
                texture: img.texture,
                vertices: r.vertices.clone(),
                uvs: &img.uvs,
                indices: &m.indices,
                blend: m.blend,
                raw_blend_mode: m.raw,
                double_sided: m.double_sided,
                texture_repeat: m.repeat,
            }
        })
    }

    /// Each time is independently sampled in clip-local seconds. Queue writes
    /// take effect at submission. Render after this call in the same encoder.
    /// Returns the number of dynamic position or pose bytes uploaded.
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        times: &[f32],
        mode: Skinning,
    ) -> Result<usize, Status> {
        if times.is_empty() || times.len() > self.capacity {
            return Err(limit());
        }
        if times
            .iter()
            .any(|t| !(0. ..=self.clip.duration()).contains(t))
        {
            return Err(Status::error("INVALID_TIME", "Outside clip"));
        }
        self.mode = None;
        self.ranges.clear();
        self.draws.clear();
        // Fill queue staging memory directly. Avoid a second batch-sized
        // host copy in both the CPU reference and pose upload paths.
        let (buffer, stride) = if mode == Skinning::Cpu {
            (&self.positions, self.stride * 8)
        } else {
            (&self.poses, self.bone_stride as usize * 24)
        };
        let bytes = stride * times.len();
        let size = wgpu::BufferSize::new(bytes as u64).ok_or_else(limit)?;
        let mut staging = queue
            .write_buffer_with(buffer, 0, size)
            .ok_or_else(|| Status::error("GPU_UPLOAD", "Failed to allocate staging memory"))?;
        for (actor, &time) in times.iter().enumerate() {
            let first = self.draws.len();
            let row = staging.slice(actor * stride..(actor + 1) * stride);
            match mode {
                Skinning::Cpu => {
                    let mut cpu = row.into_chunks::<8>().0;
                    let frame = self.player.sample(time)?;
                    for d in &frame.output.commands {
                        let part = self.starts[d.mesh] + d.image;
                        let begin = self.parts[part].vertices.start;
                        let dst = cpu.slice(begin..begin + d.range.len());
                        dst.write_iter(
                            frame.output.positions[d.range.clone()]
                                .iter()
                                .map(|p| bytemuck::cast([p.x, p.y])),
                        );
                        self.draws.push(BatchDraw {
                            part,
                            appearance: d.appearance,
                            dark: d.dark,
                        });
                    }
                }
                Skinning::Compute | Skinning::Vertex => {
                    let layout = self.player.solve(time)?;
                    let mut poses = row.into_chunks::<24>().0.into_iter();
                    for w in self.player.worlds() {
                        let [x, y] = w.x_axis;
                        let [u, v] = w.y_axis;
                        let [tx, ty] = w.origin;
                        let mat = [x as f32, y as f32, u as f32, v as f32, tx as f32, ty as f32];
                        if !mat.iter().all(|f| f.is_finite()) {
                            return Err(Status::error("GPU_PALETTE", "Pose exceeds f32 range"));
                        }
                        poses.next().unwrap().write(bytemuck::cast(mat));
                    }
                    poses
                        .next()
                        .unwrap()
                        .write(bytemuck::cast([1_f32, 0., 0., 1., 0., 0.]));
                    for &index in self.clip.meshes(layout) {
                        let mesh = &self.clip.geometry().meshes[index];
                        if let Some((image, appearance, dark)) =
                            mesh.resolve(&self.player.colors, time)
                        {
                            self.draws.push(BatchDraw {
                                part: self.starts[index] + image,
                                appearance,
                                dark,
                            });
                        }
                    }
                }
            }
            self.ranges.push(first..self.draws.len());
        }
        drop(staging);
        self.mode = Some(mode);
        if mode != Skinning::Compute {
            return Ok(bytes);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("zipzi.skin"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups(self.stride.div_ceil(64) as u32, times.len() as u32, 1);
        Ok(bytes)
    }

    /// Blocking diagnostic copy after submitting the frame. Keep off the hot path.
    pub fn readback(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<[f32; 2]>, Status> {
        if self.mode == Some(Skinning::Vertex) || (self.mode.is_none() && !self.is_empty()) {
            return Err(Status::error(
                "GPU_READBACK",
                "No materialized positions for this frame",
            ));
        }
        if self.is_empty() {
            return Ok(Vec::new());
        }
        let size = (self.len() * self.stride * 8) as u64;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zipzi.readback"),
            size,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.positions, 0, &staging, 0, size);
        queue.submit([encoder.finish()]);
        let (send, recv) = mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = send.send(v);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(30)),
            })
            .map_err(|e| Status::error("GPU_WAIT", e.to_string()))?;
        recv.recv_timeout(Duration::from_secs(2))
            .map_err(|e| Status::error("GPU_READBACK", e.to_string()))?
            .map_err(|e| Status::error("GPU_READBACK", e.to_string()))?;
        let result = bytemuck::cast_slice(&staging.slice(..).get_mapped_range()).to_vec();
        staging.unmap();
        Ok(result)
    }
}
