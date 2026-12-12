//! Persistent scene, view, and geometry state for the Metal renderer.
use super::context::{validate_target, MAX_TEXTURE_DIMENSION};
use super::geometry::{upload_buffer, MeshBuffers};
use super::mask::{CachedMask, MaskCacheKey};
use super::pipeline::{sampler, Pipelines};
use super::{MetalContext, MetalTargetConfig, MetalTextureCatalog};
use metal::{CommandQueue, Device, SamplerState, Texture};
use std::{collections::HashMap, sync::Arc};
use zipzi_core::{evaluation::DrawableFrame, Status, Vec2};
use zipzi_render::geometry::{upload_slabs, validate_buffer_sizes, Changes};
use zipzi_render::gpu::{append_vertices_for, quad_indices, quad_vertices, Vertex};
use zipzi_render::{surface_layout_bounds, Affine2, ScenePlan, ViewportConfig};

/// ScenePlan-driven native Metal renderer. It owns the Metal pipelines but
/// source textures and the presentation texture remain host owned.
pub struct MetalRenderer {
    pub(super) device: Device,
    pub(super) queue: CommandQueue,
    pub(super) target: MetalTargetConfig,
    pub(super) pipelines: Pipelines,
    pub(super) clamp_sampler: SamplerState,
    pub(super) repeat_sampler: SamplerState,
    pub(super) scene: ScenePlan,
    pub(super) frame: Option<Arc<DrawableFrame>>,
    pub(super) viewport: Option<ViewportConfig>,
    pub(super) meshes: Vec<MeshBuffers>,
    pub(super) quad: MeshBuffers,
    pub(super) next_geometry_revision: u64,
    pub(super) pending_uploads: usize,
    pub(super) mask_cache: HashMap<MaskCacheKey, CachedMask>,
    pub(super) mask_atlas_pages: Vec<Texture>,
}

impl MetalRenderer {
    pub fn new(context: &MetalContext, target: MetalTargetConfig) -> Result<Self, Status> {
        validate_target(target)?;
        let clamp_sampler = sampler(context.device(), false);
        let repeat_sampler = sampler(context.device(), true);
        Ok(Self {
            device: context.device().to_owned(),
            queue: context.queue().to_owned(),
            target,
            pipelines: Pipelines::new(context.device(), target.format)?,
            clamp_sampler,
            repeat_sampler,
            scene: ScenePlan::default(),
            frame: None,
            viewport: None,
            meshes: Vec::new(),
            quad: MeshBuffers::new(
                context.device(),
                quad_vertices((1, 1), Affine2::IDENTITY, Affine2::IDENTITY),
                quad_indices(),
                0,
            ),
            next_geometry_revision: 1,
            pending_uploads: 0,
            mask_cache: HashMap::new(),
            mask_atlas_pages: Vec::new(),
        })
    }

    pub fn target(&self) -> MetalTargetConfig {
        self.target
    }

    pub fn clear_model(&mut self) {
        self.scene = ScenePlan::default();
        self.frame = None;
        self.viewport = None;
        self.meshes.clear();
        self.pending_uploads = 0;
        self.mask_cache.clear();
        self.mask_atlas_pages.clear();
    }

    pub fn resize(&mut self, target: MetalTargetConfig) -> Result<(), Status> {
        validate_target(target)?;
        if self.target.format != target.format {
            self.pipelines = Pipelines::new(&self.device, target.format)?;
        }
        if self.target != target {
            self.viewport = None;
        }
        self.target = target;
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
        frame: Arc<DrawableFrame>,
        textures: &MetalTextureCatalog<'_>,
    ) -> Result<(), Status> {
        let frame = zipzi_render::clip_render_geometry(frame)?;
        let max_buffer = self.device.max_buffer_length();
        validate_buffer_sizes(&frame, size_of::<Vertex>(), max_buffer, "Metal")?;
        self.scene.update(&frame, textures)?;
        // All fallible preflight checks are complete. Retain unchanged slots
        // in place, including their revisions for mask cache lookups.
        let meshes = &mut self.meshes;
        meshes.resize_with(frame.drawables.len(), || self.quad.clone());
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for (slot, mesh) in frame.drawables.iter().enumerate() {
            let previous = self.frame.as_ref().and_then(|f| f.drawables.get(slot));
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
        self.frame = Some(frame);
        Ok(())
    }

    pub fn update_view(&mut self, viewport: ViewportConfig) -> Result<(), Status> {
        if self.frame.is_none() {
            return Err(Status::error(
                "MISSING_MODEL",
                "Submit a model before updating the view.",
            ));
        }
        if viewport.target_extent != Vec2::new(self.target.width as f32, self.target.height as f32)
        {
            return Err(Status::error(
                "INVALID_TARGET",
                "Viewport extent must match the output target.",
            ));
        }
        if !viewport.mask_scale.is_finite() || viewport.mask_scale <= 0.0 {
            return Err(Status::error(
                "INVALID_MASK_SCALE",
                "Mask scale must be positive and finite.",
            ));
        }
        let (size, _) = surface_layout_bounds(
            self.scene.effective_bounds(),
            viewport.transform,
            viewport.target_extent,
        )?;
        if size.width > MAX_TEXTURE_DIMENSION as i32 || size.height > MAX_TEXTURE_DIMENSION as i32 {
            return Err(Status::error(
                "OFFSCREEN_BUDGET_EXCEEDED",
                "Offscreen surface exceeds Metal limits.",
            ));
        }
        self.viewport = Some(viewport);
        Ok(())
    }
}
