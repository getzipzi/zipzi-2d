//! Metal resource bindings and pass encoding for the shared color and mask plans.
use super::context::create_texture;
use super::geometry::MeshBuffers;
use super::mask::{CachedMask, MaskAttachment, MaskCacheKey};
use super::pipeline::Uniform;
use super::{MetalOutputMode, MetalRenderStats, MetalRenderer, MetalTextureCatalog};
use metal::{
    CommandBufferRef, MTLClearColor, MTLCullMode, MTLIndexType, MTLLoadAction, MTLOrigin,
    MTLPrimitiveType, MTLSize, MTLStoreAction, MTLTextureUsage, MTLWinding, RenderPassDescriptor,
    RenderPipelineState, Texture, TextureRef,
};
use std::collections::HashMap;
use zipzi_core::{
    evaluation::{DrawableFrame, OffscreenFrame},
    BlendMode, Status, Vec2,
};
use zipzi_render::{
    mask_jobs::{MaskJobs, MaskSharing},
    Affine2, ColorPlan, MeshId, SurfaceLayout, TargetId, TargetItem, ViewportConfig,
};

impl MetalRenderer {
    /// Add all Metal render and blit passes to a host-owned command buffer.
    /// Commit that buffer before encoding another frame with this renderer.
    /// Use the same command queue for the lifetime of a renderer: cached mask
    /// writes and later reads are ordered by that queue, without CPU waits.
    pub fn encode(
        &mut self,
        command: &CommandBufferRef,
        output: &TextureRef,
        output_mode: MetalOutputMode,
        textures: &MetalTextureCatalog<'_>,
    ) -> Result<MetalRenderStats, Status> {
        // Encoders and render-pass descriptors are autoreleased by metal-rs.
        // Rust/Python callers need not have an AppKit event-loop pool.
        metal::objc::rc::autoreleasepool(|| {
            self.encode_inner(command, output, output_mode, textures)
        })
    }

    fn encode_inner(
        &mut self,
        command: &CommandBufferRef,
        output: &TextureRef,
        output_mode: MetalOutputMode,
        textures: &MetalTextureCatalog<'_>,
    ) -> Result<MetalRenderStats, Status> {
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| Status::error("MISSING_MODEL", "Submit a model before encoding."))?;
        let viewport = self
            .viewport
            .ok_or_else(|| Status::error("MISSING_VIEW", "Update the view before encoding."))?;
        if output.width() != self.target.width as u64
            || output.height() != self.target.height as u64
            || output.pixel_format() != self.target.format
            || output.texture_type() != metal::MTLTextureType::D2
            || output.sample_count() != 1
            || !output.usage().contains(MTLTextureUsage::RenderTarget)
        {
            return Err(Status::error(
                "INVALID_TARGET",
                "Metal output texture extent, format, or usage differs from target.",
            ));
        }
        for drawable in frame.drawables.iter().filter(|d| d.renderable) {
            let texture = textures
                .get(&drawable.texture_asset_id)
                .ok_or_else(|| Status::error("MISSING_TEXTURE", &drawable.texture_asset_id))?;
            if texture.view.width() != texture.width as u64
                || texture.view.height() != texture.height as u64
                || texture.view.texture_type() != metal::MTLTextureType::D2
                || texture.view.sample_count() != 1
                || !texture.view.usage().contains(MTLTextureUsage::ShaderRead)
                || !std::ptr::eq(texture.view.device(), self.device.as_ref())
            {
                return Err(Status::error("INVALID_TEXTURE", &drawable.texture_asset_id));
            }
        }
        if !std::ptr::eq(output.device(), self.device.as_ref()) {
            return Err(Status::error(
                "DEVICE_MISMATCH",
                "Output texture belongs to another Metal device.",
            ));
        }
        let color = ColorPlan::new(
            &self.scene,
            frame,
            viewport,
            (self.target.width, self.target.height),
            output_mode == MetalOutputMode::Composite,
            cfg!(feature = "benchmark-global-surfaces"),
        )?;
        let plan = MaskJobs::fit(
            &self.scene,
            frame,
            viewport,
            4096,
            color.layout.bytes_with_output(),
            MaskSharing::ResolvedLayout,
        )?;
        // Writable colors and snapshots are private to this command.
        let colors: Vec<_> = color
            .sizes
            .iter()
            .map(|&(w, h)| create_texture(&self.device, w, h, self.target.format))
            .collect();
        // Preflight failures must preserve cached coverage and upload accounting.
        // Transfer ownership only once the command is ready to encode passes.
        let mask_cache = std::mem::take(&mut self.mask_cache);
        let atlas_pages = std::mem::take(&mut self.mask_atlas_pages);
        let buffer_uploads = std::mem::take(&mut self.pending_uploads);
        let mut state = FrameEncoder {
            renderer: self,
            frame,
            mask_jobs: &plan,
            textures,
            command,
            masks: Vec::with_capacity(plan.jobs.len()),
            pass: None,
            mask_cache,
            atlas_pages,
            atlas_cleared: Default::default(),
            stats: MetalRenderStats {
                buffer_uploads,
                attachment_budget_bytes: plan.attachment_bytes,
                mask_resolution_limit: plan.resolution_limit,
                active_surfaces: self.scene.active_target_count(),
                color_attachment_bytes: colors.iter().map(|t| t.width() * t.height() * 4).sum(),
                ..Default::default()
            },
        };
        state.encode_masks()?;
        state.stats.attachment_budget_bytes += state
            .atlas_pages
            .iter()
            .map(|texture| texture.width() * texture.height() * 4)
            .sum::<u64>();
        state.encode_colors(&color, &colors, output)?;
        if let Some(main) = color.slot(TargetId::MAIN) {
            state.begin_pass(output, false);
            let mut uniform = Uniform::new(
                (self.target.width, self.target.height),
                [1.0; 4],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
            );
            uniform.view(Affine2 {
                a: Vec2::new(self.target.width as f32, 0.),
                b: Vec2::new(0., self.target.height as f32),
                origin: Vec2::default(),
            });
            state.draw(
                &self.pipelines.present_composite,
                &colors[main],
                None,
                None,
                &self.quad,
                &uniform,
                false,
                true,
            );
        }
        state.finish_pass();
        let mask_cache = std::mem::take(&mut state.mask_cache);
        let atlas_pages = std::mem::take(&mut state.atlas_pages);
        let stats = state.stats;
        debug_assert_eq!(stats.color_attachment_bytes, color.layout.bytes);
        drop(state);
        self.mask_cache = mask_cache;
        self.mask_atlas_pages = atlas_pages;
        Ok(stats)
    }

    pub fn render(
        &mut self,
        output: &TextureRef,
        frame: &DrawableFrame,
        textures: &MetalTextureCatalog<'_>,
        viewport: ViewportConfig,
    ) -> Result<MetalRenderStats, Status> {
        self.sync_model(frame, textures)?;
        self.update_view(viewport)?;
        metal::objc::rc::autoreleasepool(|| {
            let queue = self.queue.clone();
            let command = queue.new_command_buffer();
            let stats = self.encode(command, output, MetalOutputMode::Replace, textures)?;
            command.commit();
            Ok(stats)
        })
    }
}
pub(super) struct FrameEncoder<'a, 'tex> {
    pub(super) renderer: &'a MetalRenderer,
    pub(super) frame: &'a DrawableFrame,
    pub(super) mask_jobs: &'a MaskJobs,
    pub(super) textures: &'a MetalTextureCatalog<'tex>,
    pub(super) command: &'a CommandBufferRef,
    pub(super) masks: Vec<MaskAttachment>,
    pub(super) pass: Option<(Texture, metal::RenderCommandEncoder)>,
    pub(super) mask_cache: HashMap<MaskCacheKey, CachedMask>,
    pub(super) atlas_pages: Vec<Texture>,
    pub(super) atlas_cleared: std::collections::HashSet<usize>,
    pub(super) stats: MetalRenderStats,
}

impl FrameEncoder<'_, '_> {
    fn encode_colors(
        &mut self,
        color: &ColorPlan,
        colors: &[Texture],
        output: &TextureRef,
    ) -> Result<(), Status> {
        let surface = |id| color.slot(id).map_or(output, |slot| colors[slot].as_ref());
        for (pass, items) in color.passes() {
            // End reads from the previous batch before a slot can be overwritten.
            self.finish_pass();
            let target = surface(pass.target);
            let layout = color.layout.surfaces[pass.target.0];
            if pass.clear && pass.snapshot.is_some() {
                self.begin_pass(target, true);
            }
            let mut destination = pass.snapshot.map(|slot| {
                let copy = colors[slot].as_ref();
                self.snapshot(target, copy, layout.size);
                copy
            });
            self.begin_pass(target, pass.clear && destination.is_none());
            for &item in items {
                match item {
                    TargetItem::Draw(id) => self.encode_mesh(id.0, layout, destination.take())?,
                    TargetItem::Composite(child) => self.encode_composite(
                        child,
                        layout,
                        color.layout.surfaces[child.0],
                        surface(child),
                        destination.take(),
                    )?,
                }
            }
        }
        Ok(())
    }

    fn encode_mesh(
        &mut self,
        index: usize,
        layout: SurfaceLayout,
        destination: Option<&TextureRef>,
    ) -> Result<(), Status> {
        let drawable = &self.frame.drawables[index];
        let texture = self
            .textures
            .get(&drawable.texture_asset_id)
            .ok_or_else(|| Status::error("MISSING_TEXTURE", &drawable.texture_asset_id))?;
        let mut uniform = Uniform::new(
            layout.size,
            drawable.multiply_color,
            drawable.screen_color,
            drawable.opacity,
        );
        uniform.dark_color = [
            drawable.dark_color[0],
            drawable.dark_color[1],
            drawable.dark_color[2],
            0.0,
        ];
        uniform.view(layout.transform);
        let mask = self
            .mask_jobs
            .mesh(MeshId(index))
            .map(|i| self.masks[i].clone());
        if let Some(mask) = &mask {
            uniform.mask(mask, drawable.inverted_mask);
        }
        let pipeline = if let Some(mode) = drawable.raw_blend_mode {
            uniform.raw_blend(mode);
            &self.renderer.pipelines.extended_draw
        } else {
            match drawable.blend_mode {
                BlendMode::Normal => &self.renderer.pipelines.draw,
                BlendMode::Additive => {
                    uniform.flags[2] = 1;
                    &self.renderer.pipelines.additive
                }
                BlendMode::Multiplicative => {
                    uniform.flags[2] = 2;
                    &self.renderer.pipelines.multiplicative
                }
            }
        };
        self.draw(
            pipeline,
            texture.view,
            mask.as_ref().map(|m| m.texture.as_ref()),
            destination,
            &self.renderer.meshes[index],
            &uniform,
            drawable
                .texture_repeat
                .unwrap_or_else(|| self.textures.repeats(&drawable.texture_asset_id)),
            drawable.double_sided,
        );
        Ok(())
    }

    fn encode_composite(
        &mut self,
        child: TargetId,
        parent: SurfaceLayout,
        layout: SurfaceLayout,
        source: &TextureRef,
        destination: Option<&TextureRef>,
    ) -> Result<(), Status> {
        let offscreen: &OffscreenFrame = &self.frame.offscreens[child.0 - 1];
        let mut uniform = Uniform::new(
            parent.size,
            offscreen.multiply_color,
            offscreen.screen_color,
            offscreen.opacity,
        );
        uniform.view(layout.composite_view(parent));
        uniform.mask_view(layout.composite_mask_view()?);
        let mask = self.mask_jobs.group(child).map(|i| self.masks[i].clone());
        if let Some(mask) = &mask {
            uniform.mask(mask, offscreen.flags & 8 != 0);
        }
        let pipeline = if offscreen.blend_mode != 0 {
            uniform.raw_blend(offscreen.blend_mode);
            &self.renderer.pipelines.extended_composite
        } else {
            &self.renderer.pipelines.composite
        };
        self.draw(
            pipeline,
            source,
            mask.as_ref().map(|m| m.texture.as_ref()),
            destination,
            &self.renderer.quad,
            &uniform,
            false,
            true,
        );
        Ok(())
    }

    fn snapshot(&mut self, source: &TextureRef, destination: &TextureRef, size: (u32, u32)) {
        self.finish_pass();
        let blit = self.command.new_blit_command_encoder();
        blit.copy_from_texture(
            source,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
            MTLSize::new(size.0 as u64, size.1 as u64, 1),
            destination,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
        );
        blit.end_encoding();
        self.stats.destination_copies += 1;
    }

    pub(super) fn finish_pass(&mut self) {
        if let Some((_, encoder)) = self.pass.take() {
            encoder.end_encoding();
        }
    }

    pub(super) fn begin_pass(&mut self, target: &TextureRef, clear: bool) {
        if !clear
            && self
                .pass
                .as_ref()
                .is_some_and(|(texture, _)| std::ptr::eq(texture.as_ref(), target))
        {
            return;
        }
        self.finish_pass();
        let descriptor = render_pass(target, clear);
        let encoder = self
            .command
            .new_render_command_encoder(descriptor)
            .to_owned();
        // Only the source sampler varies between draws in this pass.
        encoder.set_fragment_sampler_state(1, Some(&self.renderer.clamp_sampler));
        encoder.set_fragment_sampler_state(2, Some(&self.renderer.clamp_sampler));
        self.pass = Some((target.to_owned(), encoder));
        self.stats.render_passes += 1;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        pipeline: &RenderPipelineState,
        source: &TextureRef,
        mask: Option<&TextureRef>,
        destination: Option<&TextureRef>,
        mesh: &MeshBuffers,
        uniform: &Uniform,
        repeat: bool,
        double_sided: bool,
    ) {
        let encoder = &self.pass.as_ref().unwrap().1;
        encoder.set_render_pipeline_state(pipeline);
        encoder.set_cull_mode(if double_sided {
            MTLCullMode::None
        } else {
            MTLCullMode::Back
        });
        // Front faces are counterclockwise in model space. Viewport and mask
        // targets may reflect Y, so account for their transform independently.
        let determinant =
            uniform.view_a[0] * uniform.view_b[1] - uniform.view_a[1] * uniform.view_b[0];
        encoder.set_front_facing_winding(if determinant < 0. {
            MTLWinding::Clockwise
        } else {
            MTLWinding::CounterClockwise
        });
        encoder.set_vertex_buffer(0, Some(&mesh.vertex), mesh.vertex_offset);
        encoder.set_vertex_bytes(
            1,
            std::mem::size_of::<Uniform>() as u64,
            (uniform as *const Uniform).cast(),
        );
        encoder.set_fragment_bytes(
            1,
            std::mem::size_of::<Uniform>() as u64,
            (uniform as *const Uniform).cast(),
        );
        encoder.set_fragment_texture(0, Some(source));
        if let Some(mask) = mask {
            encoder.set_fragment_texture(1, Some(mask));
        }
        if let Some(destination) = destination {
            encoder.set_fragment_texture(2, Some(destination));
        }
        let sampler = if repeat {
            &self.renderer.repeat_sampler
        } else {
            &self.renderer.clamp_sampler
        };
        encoder.set_fragment_sampler_state(0, Some(sampler));
        encoder.draw_indexed_primitives(
            MTLPrimitiveType::Triangle,
            mesh.index_count,
            MTLIndexType::UInt32,
            &mesh.index,
            mesh.index_offset,
        );
        self.stats.draw_calls += 1;
    }
}

impl Drop for FrameEncoder<'_, '_> {
    fn drop(&mut self) {
        self.finish_pass();
    }
}

fn render_pass(target: &TextureRef, clear: bool) -> &metal::RenderPassDescriptorRef {
    let descriptor = RenderPassDescriptor::new();
    let color = descriptor.color_attachments().object_at(0).unwrap();
    color.set_texture(Some(target));
    color.set_load_action(if clear {
        MTLLoadAction::Clear
    } else {
        MTLLoadAction::Load
    });
    color.set_store_action(MTLStoreAction::Store);
    color.set_clear_color(MTLClearColor::new(0.0, 0.0, 0.0, 0.0));
    descriptor
}
