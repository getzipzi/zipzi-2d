//! Command-local targets and batched render passes. No queued uniform overwrites.
use crate::{
    geometry::MeshBuffers,
    mask::{CachedMask, MaskAttachment, MaskInputs},
    pipeline::{Uniform, UniformKey},
    surface::PooledTexture,
    WgpuEncodeTarget, WgpuOutputMode, WgpuRenderStats, WgpuRenderer, WgpuTextureCatalog,
};
use std::collections::{HashMap, HashSet};
use wgpu::util::DeviceExt;
use zipzi_core::{BlendMode, Status};
use zipzi_render::gpu::EMPTY_MASK_LAYOUT;
use zipzi_render::mask_jobs::{MaskJobs, MaskSharing};
use zipzi_render::{
    draw::{DrawBlend, DrawParams, FaceMode},
    ColorPlan, TargetId, TargetItem,
};

/// Only immutable bindings to source textures and masks survive an encoding.
/// Transient color/snapshot views never enter this cache or retain their storage.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct BindingKey {
    uniform: wgpu::Buffer,
    source: wgpu::TextureView,
    mask: Option<wgpu::TextureView>,
    repeat: bool,
}
pub(crate) struct CachedBinding {
    group: wgpu::BindGroup,
    used: bool,
}
struct DrawCall {
    mesh: MeshBuffers,
    bindings: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    scissor: Option<(u32, u32, u32, u32)>,
}
struct FrameEncoder<'a, 'b> {
    renderer: &'a WgpuRenderer,
    encoder: &'a mut wgpu::CommandEncoder,
    textures: &'a WgpuTextureCatalog<'b>,
    masks: Vec<MaskAttachment>,
    mask_jobs: &'a MaskJobs,
    stats: WgpuRenderStats,
    uniforms: HashMap<UniformKey, wgpu::Buffer>,
    bindings: HashMap<BindingKey, CachedBinding>,
    used_uniforms: HashSet<UniformKey>,
}
impl WgpuRenderer {
    // wgpu handles hash/compare by stable resource identity, not mutable contents.
    #[allow(clippy::mutable_key_type)]
    pub fn encode(
        &mut self,
        target: WgpuEncodeTarget<'_>,
        textures: &WgpuTextureCatalog<'_>,
    ) -> Result<WgpuRenderStats, Status> {
        self.ensure_device(target.device)?;
        if self.scene.targets().is_empty() {
            return Err(Status::error("MISSING_MODEL", "Submit a model first"));
        }
        let view = self.viewport.ok_or_else(|| {
            Status::error("MISSING_VIEW", "Submit model and view before encoding")
        })?;
        self.validate_frame_textures(&self.frame, textures)?;
        let output = target.output.texture();
        if output.width() != self.target.width
            || output.height() != self.target.height
            || output.format() != self.target.format
            || output.dimension() != wgpu::TextureDimension::D2
            || output.depth_or_array_layers() != 1
            || output.sample_count() != 1
            || !output
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        {
            return Err(Status::error(
                "INVALID_TARGET",
                "Output extent, format or usage differs from target",
            ));
        }
        // A view-only host does not promise COPY_SRC. Direct Replace is safe
        // when the main target never needs a destination snapshot or reads itself.
        let direct_main = target.output_mode == WgpuOutputMode::Replace
            && !self.scene.targets()[0]
                .items
                .iter()
                .any(|&item| self.item_reads_destination(item))
            && !self
                .frame
                .drawables
                .iter()
                .filter(|d| d.renderable)
                .any(|d| {
                    textures
                        .get(&d.texture_asset_id)
                        .is_some_and(|t| t.view.texture() == output)
                });
        let color = ColorPlan::new(
            &self.scene,
            &self.frame,
            view,
            (self.target.width, self.target.height),
            !direct_main,
            cfg!(feature = "benchmark-global-surfaces"),
        )?;
        self.validate_layouts(&color.layout)?;
        let plan = MaskJobs::fit(
            &self.scene,
            &self.frame,
            view,
            self.device.limits().max_texture_dimension_2d,
            color.layout.bytes_with_output(),
            MaskSharing::ResolvedLayout,
        )?;
        let inputs = self.mask_inputs(&plan, textures)?;
        let mut cache = std::mem::take(&mut self.mask_cache);
        let mut pages = std::mem::take(&mut self.atlas_pages);
        let mut stats = WgpuRenderStats {
            vertex_upload_bytes: std::mem::take(&mut self.pending_vertex_bytes),
            index_upload_bytes: std::mem::take(&mut self.pending_index_bytes),
            geometry_buffer_creations: std::mem::take(&mut self.pending_uploads),
            active_surfaces: self.scene.active_target_count(),
            masks: plan.jobs.len(),
            attachment_bytes: plan.attachment_bytes,
            mask_resolution_limit: plan.resolution_limit,
            ..Default::default()
        };
        let slots = prepare_atlas(self, &plan, &inputs, &mut cache, &mut pages);
        stats.attachment_bytes += pages
            .iter()
            .map(|t| u64::from(t.size.0) * u64::from(t.size.1) * 4)
            .sum::<u64>();
        let uniforms = std::mem::take(&mut self.uniforms);
        let mut bindings = std::mem::take(&mut self.bindings);
        for binding in bindings.values_mut() {
            binding.used = false;
        }
        let mut state = FrameEncoder {
            bindings,
            uniforms,
            used_uniforms: HashSet::new(),
            renderer: self,
            encoder: target.encoder,
            textures,
            masks: Vec::with_capacity(plan.jobs.len()),
            mask_jobs: &plan,
            stats,
        };
        let mut cleared_pages = HashSet::new();
        let mut atlas_draws: Vec<Vec<DrawCall>> = (0..pages.len()).map(|_| Vec::new()).collect();
        let mut previous = cache;
        let mut cache = HashMap::with_capacity(inputs.len());
        for (index, (job, input)) in plan.jobs.iter().zip(inputs).enumerate() {
            let l = job.layout.unwrap_or(EMPTY_MASK_LAYOUT);
            let old = match previous.remove(&input.key) {
                Some(cached) if input.matches(&cached.sources) => {
                    state.masks.push(cached.attachment.clone());
                    state.stats.mask_cache_hits += 1;
                    cache.insert(input.key, cached);
                    continue;
                }
                old => old,
            };
            let atlas_page = slots.get(index).copied();
            let (texture, x, y) = if let Some((page, x, y)) = atlas_page {
                cleared_pages.insert(page);
                (pages[page].clone(), x, y)
            } else {
                let texture = old
                    .as_ref()
                    .filter(|c| {
                        c.attachment.region == [0., 0., 1., 1.]
                            && c.attachment.texture.size == (l.width, l.height)
                    })
                    .map(|c| c.attachment.texture.clone())
                    .unwrap_or_else(|| {
                        PooledTexture::new(
                            &self.device,
                            (l.width, l.height),
                            wgpu::TextureFormat::Rgba8Unorm,
                        )
                    });
                (texture, 0, 0)
            };
            let transform = job.transform(x, y);
            let mut local_draws = Vec::new();
            let draws = if let Some((page, _, _)) = atlas_page {
                &mut atlas_draws[page]
            } else {
                &mut local_draws
            };
            if job.layout.is_some() {
                for id in &self.scene.masks()[job.mask.0].sources {
                    let i = id.0;
                    let Some(mesh) = &self.geometry[i] else {
                        continue;
                    };
                    let d = &self.frame.drawables[i];
                    let params = DrawParams::mask_source(texture.size, transform, d, |id| {
                        textures.repeats(id)
                    });
                    let t = textures
                        .get(&d.texture_asset_id)
                        .expect("preflight textures");
                    let mut call = state.draw_call(mesh, &params, t.view, None, |mode| {
                        self.pipelines.mask.get(mode)
                    });
                    call.scissor = Some((x, y, l.width, l.height));
                    draws.push(call);
                }
            }
            if atlas_page.is_none() {
                let mut clear = true;
                state.flush(&texture.view, &mut local_draws, &mut clear);
            }
            let attachment = MaskAttachment {
                region: job.region(x, y, texture.size),
                texture,
            };
            cache.insert(
                input.key,
                CachedMask {
                    attachment: attachment.clone(),
                    sources: input.stamps,
                },
            );
            state.masks.push(attachment);
            state.stats.mask_redraws += 1;
        }
        for (page, mut draws) in atlas_draws.into_iter().enumerate() {
            if cleared_pages.contains(&page) || !draws.is_empty() {
                let mut clear = cleared_pages.contains(&page);
                state.flush(&pages[page].view, &mut draws, &mut clear);
            }
        }
        let host = PooledTexture {
            texture: output.clone(),
            view: target.output.clone(),
            size: (self.target.width, self.target.height),
        };
        let colors: Vec<_> = color
            .sizes
            .iter()
            .map(|&size| PooledTexture::new(&self.device, size, self.target.format))
            .collect();
        state.stats.color_attachment_bytes = colors
            .iter()
            .map(|t| u64::from(t.size.0) * u64::from(t.size.1) * 4)
            .sum();
        state.stats.destination_targets = color.destination_targets;
        state.encode_colors(&color, &colors, &host)?;
        if let Some(slot) = color.slot(TargetId::MAIN) {
            let main = &colors[slot];
            let params = DrawParams::present(color.layout.surfaces[TargetId::MAIN.0]);
            let pipeline = if target.output_mode == WgpuOutputMode::Replace {
                &self.pipelines.present_replace
            } else {
                &self.pipelines.present
            };
            let call = state.draw_call(&self.quad, &params, &main.view, None, |_| pipeline);
            let mut present_clear = target.output_mode == WgpuOutputMode::Replace;
            state.flush(target.output, &mut vec![call], &mut present_clear);
        }
        let stats = state.stats;
        state
            .uniforms
            .retain(|k, _| state.used_uniforms.contains(k));
        state.bindings.retain(|_, binding| binding.used);
        let bindings = state.bindings;
        let uniforms = state.uniforms;
        self.bindings = bindings;
        self.uniforms = uniforms;
        debug_assert_eq!(stats.color_attachment_bytes, color.layout.bytes);
        self.mask_cache = cache;
        self.atlas_pages = pages;
        Ok(stats)
    }
}

fn prepare_atlas(
    renderer: &WgpuRenderer,
    plan: &MaskJobs,
    jobs: &[MaskInputs],
    cache: &mut HashMap<crate::mask::MaskCacheKey, CachedMask>,
    pages: &mut Vec<PooledTexture>,
) -> Vec<(usize, u32, u32)> {
    if !plan.use_atlas {
        if !pages.is_empty() {
            cache.clear();
            pages.clear();
        }
        return Vec::new();
    }
    let old_bytes: u64 = pages
        .iter()
        .map(|t| u64::from(t.size.0) * u64::from(t.size.1) * 4)
        .sum();
    if !pages.is_empty()
        && plan.attachment_bytes + old_bytes <= zipzi_render::OFFSCREEN_BUDGET_BYTES as u64
        && jobs
            .iter()
            .all(|j| cache.get(&j.key).is_some_and(|c| j.matches(&c.sources)))
    {
        return Vec::new();
    }
    cache.clear();
    let Some(atlas) = plan.pack_atlas(renderer.device.limits().max_texture_dimension_2d) else {
        pages.clear();
        return Vec::new();
    };
    let old = std::mem::take(pages);
    *pages = atlas
        .sizes
        .into_iter()
        .enumerate()
        .map(|(i, size)| {
            old.get(i)
                .filter(|p| p.size == size)
                .cloned()
                .unwrap_or_else(|| {
                    PooledTexture::new(&renderer.device, size, wgpu::TextureFormat::Rgba8Unorm)
                })
        })
        .collect();
    atlas.slots
}

impl FrameEncoder<'_, '_> {
    fn draw_call<'p>(
        &mut self,
        mesh: &MeshBuffers,
        params: &DrawParams,
        source: &wgpu::TextureView,
        destination: Option<&wgpu::TextureView>,
        pipeline: impl FnOnce(FaceMode) -> &'p wgpu::RenderPipeline,
    ) -> DrawCall {
        let r = self.renderer;
        let mask = params.mask.as_ref().map(|m| &self.masks[m.slot]);
        let uniform = Uniform::new(params, mask.map(|m| m.region));
        let pipeline = pipeline(FaceMode::from_clip_rows(
            params.double_sided,
            uniform.view_a,
            uniform.view_b,
        ));
        let repeat = params.repeat;
        let mask = mask.map(|m| &m.texture.view);
        let key: UniformKey = bytemuck::bytes_of(&uniform).try_into().unwrap();
        self.used_uniforms.insert(key);
        let buffer = self.uniforms.entry(key).or_insert_with(|| {
            self.stats.uniform_buffer_creations += 1;
            r.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("zipzi.uniform"),
                    contents: &key,
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        });
        let cache_key = (destination.is_none()
            && !params.composite
            && pipeline != &r.pipelines.present
            && pipeline != &r.pipelines.present_replace)
            .then(|| BindingKey {
                uniform: buffer.clone(),
                source: source.clone(),
                mask: mask.cloned(),
                repeat,
            });
        if let Some(key) = &cache_key {
            if let Some(binding) = self.bindings.get_mut(key) {
                binding.used = true;
                return DrawCall {
                    mesh: mesh.clone(),
                    bindings: binding.group.clone(),
                    pipeline: pipeline.clone(),
                    scissor: None,
                };
            }
        }
        let sampler = if repeat {
            &r.pipelines.linear_repeat
        } else {
            &r.pipelines.linear_clamp
        };
        let bindings = r.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zipzi.draw"),
            layout: &r.pipelines.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(mask.unwrap_or(&r.fallback.view)),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&r.pipelines.linear_clamp),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(
                        destination.unwrap_or(&r.fallback.view),
                    ),
                },
            ],
        });
        if let Some(key) = cache_key {
            self.bindings.insert(
                key,
                CachedBinding {
                    group: bindings.clone(),
                    used: true,
                },
            );
        }
        self.stats.bind_group_creations += 1;
        DrawCall {
            mesh: mesh.clone(),
            bindings,
            pipeline: pipeline.clone(),
            scissor: None,
        }
    }
    fn flush(&mut self, target: &wgpu::TextureView, draws: &mut Vec<DrawCall>, clear: &mut bool) {
        if draws.is_empty() && !*clear {
            return;
        }
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if std::mem::replace(clear, false) {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            },
        })];
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("zipzi.pass"),
            color_attachments: &colors,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.stats.render_passes += 1;
        for call in draws.iter() {
            let m = &call.mesh;
            pass.set_pipeline(&call.pipeline);
            pass.set_bind_group(0, &call.bindings, &[]);
            pass.set_vertex_buffer(
                0,
                m.positions
                    .slice(m.position_offset..m.position_offset + m.position_bytes),
            );
            pass.set_vertex_buffer(1, m.uvs.slice(m.uv_offset..m.uv_offset + m.uv_bytes));
            pass.set_index_buffer(
                m.indices
                    .slice(m.index_offset..m.index_offset + m.index_bytes),
                wgpu::IndexFormat::Uint32,
            );
            if let Some((x, y, w, h)) = call.scissor {
                pass.set_scissor_rect(x, y, w, h);
            }
            pass.draw_indexed(0..m.index_count, 0, 0..1);
            self.stats.draw_calls += 1;
        }
        drop(pass);
        draws.clear();
    }
    fn encode_colors(
        &mut self,
        color: &ColorPlan,
        colors: &[PooledTexture],
        host: &PooledTexture,
    ) -> Result<(), Status> {
        let r = self.renderer;
        let mut draws = Vec::new();
        let surface = |id| color.slot(id).map_or(host, |slot| &colors[slot]);
        for (pass, items) in color.passes() {
            let target = surface(pass.target);
            let mut clear = pass.clear;
            let mut destination = pass.snapshot.map(|slot| {
                self.flush(&target.view, &mut draws, &mut clear);
                let snapshot = &colors[slot];
                self.encoder.copy_texture_to_texture(
                    target.texture.as_image_copy(),
                    snapshot.texture.as_image_copy(),
                    target.texture.size(),
                );
                self.stats.destination_copies += 1;
                &snapshot.view
            });
            for &item in items {
                let params =
                    pass.draw_params(&color.layout, &r.frame, self.mask_jobs, item, |id| {
                        self.textures.repeats(id)
                    })?;
                let (mesh, source) = match item {
                    TargetItem::Draw(id) => {
                        let mesh = r.geometry[id.0]
                            .as_ref()
                            .expect("visible mesh has packed geometry");
                        let asset = &r.frame.drawables[id.0].texture_asset_id;
                        let texture = self.textures.get(asset).expect("validated textures");
                        (mesh, texture.view)
                    }
                    TargetItem::Composite(child) => (&r.quad, &surface(child).view),
                };
                let pipelines = match params.blend {
                    DrawBlend::Extended { .. } => &r.pipelines.extended_draw,
                    DrawBlend::Legacy(BlendMode::Normal) => &r.pipelines.draw,
                    DrawBlend::Legacy(BlendMode::Additive) => &r.pipelines.additive,
                    DrawBlend::Legacy(BlendMode::Multiplicative) => &r.pipelines.multiplicative,
                };
                draws.push(
                    self.draw_call(mesh, &params, source, destination.take(), |mode| {
                        pipelines.get(mode)
                    }),
                );
            }
            self.flush(&target.view, &mut draws, &mut clear);
        }
        Ok(())
    }
}
