//! Persistent scene, view, and geometry state for the Metal renderer.
use super::context::{validate_target, MAX_TEXTURE_DIMENSION};
use super::geometry::{upload_buffer, MeshBuffers, PlaybackVertices};
use super::mask::MaskCache;
use super::pipeline::{sampler, Pipelines};
use super::{MetalContext, MetalTargetConfig, MetalTextureCatalog};
use metal::{CommandQueue, Device, SamplerState};
use std::sync::Arc;
use zipzi_core::{evaluation::DrawableFrame, Status};
use zipzi_render::geometry::{upload_slabs, validate_buffer_sizes, Changes};
use zipzi_render::gpu::{append_vertices_for, quad_indices, quad_vertices, Vertex};
use zipzi_render::{surface_layout_bounds, Affine2, RetainedScene, ViewportConfig};

/// ScenePlan-driven native Metal renderer. It owns the Metal pipelines but
/// source textures and the presentation texture remain host owned.
pub struct MetalRenderer {
    pub(super) device: Device,
    pub(super) queue: CommandQueue,
    pub(super) state: RetainedScene<MetalTargetConfig>,
    pub(super) pipelines: Pipelines,
    pub(super) clamp_sampler: SamplerState,
    pub(super) repeat_sampler: SamplerState,
    pub(super) meshes: Vec<MeshBuffers>,
    topology: Vec<Option<(u64, usize)>>,
    pub(super) playback_vertices: PlaybackVertices,
    pub(super) quad: MeshBuffers,
    pub(super) next_geometry_revision: u64,
    pub(super) pending_uploads: usize,
    pub(super) mask_cache: MaskCache,
}

impl MetalRenderer {
    pub fn new(context: &MetalContext, target: MetalTargetConfig) -> Result<Self, Status> {
        validate_target(target)?;
        let clamp_sampler = sampler(context.device(), false);
        let repeat_sampler = sampler(context.device(), true);
        Ok(Self {
            device: context.device().to_owned(),
            queue: context.queue().to_owned(),
            state: RetainedScene::new(target),
            pipelines: Pipelines::new(context.device(), target.format)?,
            clamp_sampler,
            repeat_sampler,
            meshes: Vec::new(),
            topology: vec![],
            playback_vertices: PlaybackVertices::default(),
            quad: MeshBuffers::new(
                context.device(),
                quad_vertices((1, 1), Affine2::IDENTITY, Affine2::IDENTITY),
                quad_indices(),
                0,
            ),
            next_geometry_revision: 1,
            pending_uploads: 0,
            mask_cache: MaskCache::default(),
        })
    }

    pub fn target(&self) -> MetalTargetConfig {
        self.state.target()
    }

    pub fn clear_model(&mut self) {
        self.state.clear();
        self.meshes.clear();
        self.topology.clear();
        self.playback_vertices = PlaybackVertices::default();
        self.pending_uploads = 0;
        self.mask_cache.clear();
    }

    pub fn resize(&mut self, target: MetalTargetConfig) -> Result<(), Status> {
        validate_target(target)?;
        if self.state.target().format != target.format {
            self.pipelines = Pipelines::new(&self.device, target.format)?;
        }
        self.state.resize(target);
        Ok(())
    }

    pub fn sync_model(
        &mut self,
        frame: &DrawableFrame,
        textures: &MetalTextureCatalog<'_>,
    ) -> Result<(), Status> {
        self.sync_model_shared(Arc::new(frame.clone()), textures)
    }

    /// Retain the host's immutable snapshot without copying all mesh positions.
    pub fn sync_model_shared(
        &mut self,
        model: impl Into<zipzi_render::RenderModel>,
        textures: &MetalTextureCatalog<'_>,
    ) -> Result<(), Status> {
        let mut model = model.into();
        model.frame = zipzi_render::clip_render_geometry(model.frame)?;
        let frame = &model.frame;
        let max_buffer = self.device.max_buffer_length();
        validate_buffer_sizes(frame, size_of::<Vertex>(), max_buffer, "Metal")?;
        let old = self.state.sync(model, textures)?;
        self.topology.clear();
        self.playback_vertices = PlaybackVertices::default();
        let frame = self.state.frame();
        // All fallible preflight checks are complete. Retain unchanged slots
        // in place, including their revisions for mask cache lookups.
        let meshes = &mut self.meshes;
        meshes.resize_with(frame.drawables.len(), || self.quad.clone());
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for (slot, mesh) in frame.drawables.iter().enumerate() {
            let previous = old.drawables.get(slot);
            let changes = Changes::between(previous, mesh);
            if !changes.any() {
                continue;
            }
            if changes.positions || changes.uvs {
                vertices.push(slot);
            }
            if changes.indices {
                indices.push(slot);
            }
            meshes[slot].index_count = mesh.indices.len() as u64;
            meshes[slot].revision = self.next_geometry_revision;
            self.next_geometry_revision += 1;
        }
        self.pending_uploads += upload_slabs(
            &vertices,
            max_buffer,
            |i, data| append_vertices_for(&frame.drawables[i], data),
            |data| upload_buffer(&self.device, data),
            |i, buffer, offset, _| {
                meshes[i].vertex = buffer.clone();
                meshes[i].vertex_offset = offset;
            },
            |i| frame.drawables[i].positions.len(),
        );
        self.pending_uploads += upload_slabs(
            &indices,
            max_buffer,
            |i, data| {
                let (triangles, _) = frame.drawables[i].indices.as_chunks::<3>();
                data.extend(triangles.iter().flat_map(|t| [t[0], t[2], t[1]]));
            },
            |data| upload_buffer(&self.device, data),
            |i, buffer, offset, _| {
                meshes[i].index = buffer.clone();
                meshes[i].index_offset = offset;
            },
            |i| frame.drawables[i].indices.len(),
        );
        Ok(())
    }

    /// Upload directly from the actor, reusing completed playback vertex slabs.
    pub fn sync_playback(
        &mut self,
        frame: zipzi_render::RenderFrameView<'_>,
        textures: &MetalTextureCatalog<'_>,
    ) -> Result<(), Status> {
        let max_buffer = self.device.max_buffer_length();
        let mut streams = vec![None; frame.mesh_count()];
        for d in frame.draws().chain(frame.dependencies()) {
            if d.positions.len() as u64 > max_buffer / size_of::<Vertex>() as u64
                || d.indices.len() as u64 > max_buffer / 4
            {
                return Err(Status::error("GPU_BUFFER_LIMIT", d.id));
            }
            streams[d.mesh] = Some((d.positions, d.uvs, d.indices, d.static_image));
        }
        self.state.sync_playback(frame, textures)?;
        self.playback_vertices.begin_sample();
        self.meshes.resize_with(streams.len(), || self.quad.clone());
        self.topology.resize(streams.len(), None);
        let mut vertices = vec![];
        let mut indices = vec![];
        for (i, s) in streams.iter().enumerate() {
            let Some((_, _, triangles, image)) = s.filter(|(_, _, t, _)| !t.is_empty()) else {
                self.meshes[i] = self.quad.clone();
                self.meshes[i].index_count = 0;
                self.topology[i] = None;
                continue;
            };
            vertices.push(i);
            let key = image.map(|j| (frame.generation(), j));
            if key.is_none() || key != self.topology[i] {
                indices.push(i);
            }
            self.topology[i] = key;
            self.meshes[i].index_count = triangles.len() as u64;
            self.meshes[i].revision = self.next_geometry_revision;
            self.next_geometry_revision += 1;
        }
        let meshes = &mut self.meshes;
        self.pending_uploads += upload_slabs(
            &vertices,
            max_buffer,
            |i, data| {
                let (p, u, ..) = streams[i].unwrap();
                zipzi_render::gpu::append_vertices(p, u, data)
            },
            |data| self.playback_vertices.upload(&self.device, data),
            |i, buffer, offset, _| {
                meshes[i].vertex = buffer.clone();
                meshes[i].vertex_offset = offset;
            },
            |i| streams[i].unwrap().0.len(),
        );
        self.pending_uploads += upload_slabs(
            &indices,
            max_buffer,
            |i, data| {
                let (triangles, _) = streams[i].unwrap().2.as_chunks::<3>();
                data.extend(triangles.iter().flat_map(|t| [t[0], t[2], t[1]]));
            },
            |data| upload_buffer(&self.device, data),
            |i, buffer, offset, _| {
                meshes[i].index = buffer.clone();
                meshes[i].index_offset = offset;
            },
            |i| streams[i].unwrap().2.len(),
        );
        Ok(())
    }

    pub fn update_view(&mut self, viewport: ViewportConfig) -> Result<(), Status> {
        let extent = (self.target().width, self.target().height);
        self.state.update_view(viewport, extent, |scene, _| {
            let (size, _) = surface_layout_bounds(
                scene.effective_bounds(),
                viewport.transform,
                viewport.target_extent,
            )?;
            if size.width > MAX_TEXTURE_DIMENSION as i32
                || size.height > MAX_TEXTURE_DIMENSION as i32
            {
                return Err(Status::error(
                    "OFFSCREEN_BUDGET_EXCEEDED",
                    "Offscreen surface exceeds Metal limits.",
                ));
            }
            Ok(())
        })
    }
}
