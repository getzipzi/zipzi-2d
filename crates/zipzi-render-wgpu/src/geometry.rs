use std::collections::HashMap;
use std::sync::Arc;

use wgpu::util::DeviceExt;
use zipzi_core::evaluation::DrawableFrame;
use zipzi_core::types::{Status, Vec2};

use zipzi_render::geometry::{upload_slabs, validate_buffer_sizes, Changes};

use crate::api::WgpuTextureCatalog;
use crate::modern::WgpuRenderer;

#[derive(Clone)]
pub(crate) struct MeshBuffers {
    pub positions: wgpu::Buffer,
    pub position_offset: u64,
    pub position_bytes: u64,
    pub uvs: wgpu::Buffer,
    pub uv_offset: u64,
    pub uv_bytes: u64,
    pub indices: wgpu::Buffer,
    pub index_offset: u64,
    pub index_bytes: u64,
    pub index_count: u32,
    pub revision: u64,
}

impl MeshBuffers {
    pub fn quad(device: &wgpu::Device) -> Self {
        let positions: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let uvs: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        let pos_bytes = bytemuck::cast_slice(&positions);
        let uv_bytes = bytemuck::cast_slice(&uvs);
        let idx_bytes = bytemuck::cast_slice(&indices);
        Self {
            positions: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("zipzi.quad.positions"),
                contents: pos_bytes,
                usage: wgpu::BufferUsages::VERTEX,
            }),
            position_offset: 0,
            position_bytes: pos_bytes.len() as u64,
            uvs: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("zipzi.quad.uvs"),
                contents: uv_bytes,
                usage: wgpu::BufferUsages::VERTEX,
            }),
            uv_offset: 0,
            uv_bytes: uv_bytes.len() as u64,
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("zipzi.quad.indices"),
                contents: idx_bytes,
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_offset: 0,
            index_bytes: idx_bytes.len() as u64,
            index_count: indices.len() as u32,
            revision: 0,
        }
    }
}

impl WgpuRenderer {
    pub fn sync_model(
        &mut self,
        device: &wgpu::Device,
        frame: &DrawableFrame,
        textures: &WgpuTextureCatalog<'_>,
    ) -> Result<(), Status> {
        self.sync_model_shared(device, Arc::new(frame.clone()), textures)
    }

    pub fn sync_model_shared(
        &mut self,
        device: &wgpu::Device,
        model: impl Into<zipzi_render::RenderModel>,
        textures: &WgpuTextureCatalog<'_>,
    ) -> Result<(), Status> {
        self.ensure_device(device)?;
        let mut model = model.into();
        model.frame = zipzi_render::clip_render_geometry(model.frame)?;
        let frame = &model.frame;
        self.validate_frame_textures(frame.as_ref(), textures)?;
        let max_buffer = device.limits().max_buffer_size;
        validate_buffer_sizes(frame, size_of::<[f32; 2]>(), max_buffer, "wgpu")?;
        let previous = self.state.sync(model, textures)?;
        self.static_streams.clear();
        let frame = self.state.frame();
        // Poses normally preserve mesh order. Only build an ID map for a reorder
        // or model edit, so unchanged buffers can still follow their mesh.
        let old = &previous.drawables;
        let meshes = &frame.drawables;
        let reordered =
            !old.is_empty() && !old.iter().map(|d| &d.id).eq(meshes.iter().map(|d| &d.id));
        let mut by_id = reordered.then(|| {
            old.iter()
                .zip(self.geometry.drain(..))
                .filter_map(|(d, b)| Some((d.id.as_str(), (d, b?))))
                .collect::<HashMap<_, _>>()
        });
        self.geometry.resize_with(meshes.len(), || None);
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        let mut indices = Vec::new();
        for (slot, (mesh, buffers)) in meshes.iter().zip(&mut self.geometry).enumerate() {
            if mesh.positions.is_empty() || mesh.indices.is_empty() {
                *buffers = None;
                continue;
            }
            let previous = if let Some(map) = &mut by_id {
                map.remove(mesh.id.as_str()).map(|(d, b)| {
                    *buffers = Some(b);
                    d
                })
            } else {
                buffers.as_ref().and_then(|_| old.get(slot))
            };
            let changes = Changes::between(previous, mesh);
            if !changes.any() {
                continue;
            }
            if changes.positions {
                positions.push(slot);
            }
            if changes.uvs {
                uvs.push(slot);
            }
            if changes.indices {
                indices.push(slot);
            }
            let buffers = buffers.get_or_insert_with(|| self.quad.clone());
            buffers.index_count = mesh.indices.len() as u32;
            buffers.revision = self.next_geometry_revision;
            self.next_geometry_revision += 1;
        }
        Self::upload_streams(
            device,
            &mut self.geometry,
            &positions,
            &uvs,
            &indices,
            |i| (&meshes[i].positions, &meshes[i].uvs, &meshes[i].indices),
            &mut self.pending_uploads,
            &mut self.pending_vertex_bytes,
            &mut self.pending_index_bytes,
        );
        Ok(())
    }

    /// Upload borrowed streams before the caller advances the instance. Only
    /// immutable image streams can survive a pose change without an upload.
    pub fn sync_playback(
        &mut self,
        device: &wgpu::Device,
        frame: zipzi_render::RenderFrameView<'_>,
        textures: &WgpuTextureCatalog<'_>,
    ) -> Result<(), Status> {
        self.ensure_device(device)?;
        let limit = device.limits().max_buffer_size;
        let mut streams = vec![None; frame.mesh_count()];
        self.validate_textures(
            frame
                .draws()
                .chain(frame.dependencies())
                .map(|d| d.texture_id),
            textures,
        )?;
        for d in frame.draws().chain(frame.dependencies()) {
            if d.positions.len() as u64 > limit / 8
                || d.indices.len() as u64 > limit / 4
                || d.indices.len() > u32::MAX as usize
            {
                return Err(Status::error("GPU_BUFFER_LIMIT", d.id));
            }
            streams[d.mesh] = Some((d.positions, d.uvs, d.indices, d.static_image));
        }
        self.state.sync_playback(frame, textures)?;
        self.geometry.resize_with(streams.len(), || None);
        self.static_streams.resize(streams.len(), None);
        let mut positions = vec![];
        let mut topology = vec![];
        for (i, entry) in streams.iter().enumerate() {
            let Some((_, _, indices, image)) = entry.filter(|(_, _, idx, _)| !idx.is_empty())
            else {
                self.geometry[i] = None;
                self.static_streams[i] = None;
                continue;
            };
            let key = image.map(|index| (frame.generation(), index));
            if key.is_none() || self.static_streams[i] != key {
                topology.push(i);
            }
            self.static_streams[i] = key;
            positions.push(i);
            let b = self.geometry[i].get_or_insert_with(|| self.quad.clone());
            b.index_count = indices.len() as u32;
            b.revision = self.next_geometry_revision;
            self.next_geometry_revision += 1;
        }
        Self::upload_streams(
            device,
            &mut self.geometry,
            &positions,
            &topology,
            &topology,
            |i| {
                let (p, u, t, _) = streams[i].unwrap();
                (p, u, t)
            },
            &mut self.pending_uploads,
            &mut self.pending_vertex_bytes,
            &mut self.pending_index_bytes,
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn upload_streams<'a>(
        device: &wgpu::Device,
        geometry: &mut [Option<MeshBuffers>],
        positions: &[usize],
        uvs: &[usize],
        indices: &[usize],
        streams: impl Fn(usize) -> (&'a [Vec2], &'a [Vec2], &'a [u32]),
        uploads: &mut u64,
        vertex_bytes: &mut u64,
        index_bytes: &mut u64,
    ) {
        let max_buffer = device.limits().max_buffer_size;
        let upload = |label, usage, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };

        // Vec2 has no stable GPU representation. Pack both streams as XY pairs.
        for (slots, label, uv) in [
            (positions, "zipzi.positions", false),
            (uvs, "zipzi.uvs", true),
        ] {
            let values = |i: usize| -> &[Vec2] {
                if uv {
                    streams(i).1
                } else {
                    streams(i).0
                }
            };
            *uploads += upload_slabs(
                slots,
                max_buffer,
                |i, data| data.extend(values(i).iter().map(|v| [v.x, v.y])),
                |data| {
                    upload(
                        label,
                        wgpu::BufferUsages::VERTEX,
                        bytemuck::cast_slice(data),
                    )
                },
                |i, buffer, offset, bytes| {
                    let b = geometry[i].as_mut().unwrap();
                    if uv {
                        (b.uvs, b.uv_offset, b.uv_bytes) = (buffer.clone(), offset, bytes);
                    } else {
                        (b.positions, b.position_offset, b.position_bytes) =
                            (buffer.clone(), offset, bytes);
                    }
                    *vertex_bytes += bytes;
                },
                |i| values(i).len(),
            ) as u64;
        }
        *uploads += upload_slabs(
            indices,
            max_buffer,
            |i, data| data.extend_from_slice(streams(i).2),
            |data| {
                upload(
                    "zipzi.indices",
                    wgpu::BufferUsages::INDEX,
                    bytemuck::cast_slice(data),
                )
            },
            |i, buffer, offset, bytes| {
                let b = geometry[i].as_mut().unwrap();
                (b.indices, b.index_offset, b.index_bytes) = (buffer.clone(), offset, bytes);
                *index_bytes += bytes;
            },
            |i| streams(i).2.len(),
        ) as u64;
    }
}
