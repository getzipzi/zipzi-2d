//! Metal mask resources and coverage caching. Only ordered submissions
//! on the renderer's queue may reuse the previous coverage.
use super::context::create_texture;
use super::encoder::FrameEncoder;
use metal::{MTLPixelFormat, Texture};
use zipzi_core::Status;
use zipzi_render::draw::texture_repeat;
use zipzi_render::gpu::EMPTY_MASK_LAYOUT;
pub(super) use zipzi_render::mask_jobs::MaskCacheKey;
use zipzi_render::mask_jobs::{MaskInputs, MaskJob, MaskSourceStamp};

#[derive(Clone)]
pub(super) struct MaskAttachment {
    pub(super) texture: Texture,
    pub(super) region: [f32; 4],
}

// Keep the texture alive for as long as its identity participates in cache lookup.
struct SourceTexture(Texture);

impl PartialEq for SourceTexture {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0.as_ref(), other.0.as_ref())
    }
}

pub(super) struct CachedMask {
    attachment: MaskAttachment,
    sources: Vec<MaskSourceStamp<SourceTexture>>,
}

impl FrameEncoder<'_, '_> {
    /// Batch large sets of raw masks into shelves at their original pixel
    /// density. A dirty atlas is rebuilt as a unit; unchanged atlases still
    /// reuse their rendered coverage. Queue ordering protects in-flight reads.
    fn prepare_mask_atlas(
        &mut self,
        inputs: &[MaskInputs<SourceTexture>],
    ) -> Vec<(usize, u32, u32)> {
        if !self.mask_jobs.use_atlas {
            if !self.atlas_pages.is_empty() {
                self.mask_cache.clear();
                self.atlas_pages.clear();
            }
            return Vec::new();
        }
        let cached_bytes: u64 = self
            .atlas_pages
            .iter()
            .map(|t| t.width() * t.height() * 4)
            .sum();
        if self.mask_jobs.attachment_bytes.saturating_add(cached_bytes)
            <= zipzi_render::OFFSCREEN_BUDGET_BYTES as u64
            && inputs.iter().all(|input| {
                self.mask_cache
                    .get(&input.key)
                    .is_some_and(|c| input.matches(&c.sources))
            })
        {
            return Vec::new();
        }
        self.mask_cache.clear();
        let Some(atlas) = self.mask_jobs.pack_atlas(4096) else {
            self.atlas_pages.clear();
            return Vec::new();
        };
        let old_pages = std::mem::take(&mut self.atlas_pages);
        self.atlas_pages = atlas
            .sizes
            .into_iter()
            .enumerate()
            .map(|(i, (w, h))| {
                old_pages
                    .get(i)
                    .filter(|t| t.width() == w as u64 && t.height() == h as u64)
                    .cloned()
                    .unwrap_or_else(|| {
                        create_texture(&self.renderer.device, w, h, MTLPixelFormat::RGBA8Unorm)
                    })
            })
            .collect();
        atlas.slots
    }

    pub(super) fn encode_masks(&mut self) -> Result<(), Status> {
        let scene = &self.renderer.scene;
        let jobs = self.mask_jobs;
        let inputs = jobs
            .jobs
            .iter()
            .map(|job| job.inputs(scene, |id| self.mask_source_stamp(id.0)))
            .collect::<Result<Vec<_>, Status>>()?;
        let slots = self.prepare_mask_atlas(&inputs);
        let mut previous = std::mem::replace(
            &mut self.mask_cache,
            std::collections::HashMap::with_capacity(inputs.len()),
        );
        for (index, (&job, input)) in jobs.jobs.iter().zip(inputs).enumerate() {
            let old = previous.remove(&input.key);
            let mask = match old {
                Some(mask) if input.matches(&mask.sources) => mask,
                old => self.encode_mask(job, input.stamps, old, slots.get(index).copied()),
            };
            self.masks.push(mask.attachment.clone());
            self.mask_cache.insert(input.key, mask);
        }
        // Metal reports hits per consumer, including within-frame reuse.
        self.stats.mask_cache_hits = jobs.consumer_count - self.stats.masks;
        Ok(())
    }

    /// Atlas validation and individual masks must compare the same source state.
    fn mask_source_stamp(&self, index: usize) -> Result<MaskSourceStamp<SourceTexture>, Status> {
        let source = &self.frame.drawables[index];
        let texture = self
            .textures
            .get(&source.texture_asset_id)
            .ok_or_else(|| Status::error("MISSING_TEXTURE", &source.texture_asset_id))?;
        Ok(MaskSourceStamp {
            double_sided: source.double_sided,
            geometry: self.renderer.meshes[index].revision,
            texture: SourceTexture(texture.view.to_owned()),
            revision: self.textures.revision(&source.texture_asset_id),
            repeat: texture_repeat(source, |id| self.textures.repeats(id)),
        })
    }

    fn encode_mask(
        &mut self,
        job: MaskJob,
        stamps: Vec<MaskSourceStamp<SourceTexture>>,
        old: Option<CachedMask>,
        atlas_slot: Option<(usize, u32, u32)>,
    ) -> CachedMask {
        let layout = job.layout.unwrap_or(EMPTY_MASK_LAYOUT);
        let source_indices = &self.renderer.scene.masks()[job.mask.0].sources;
        let texture = if let Some((page, _, _)) = atlas_slot {
            self.atlas_pages[page].clone()
        } else {
            old.as_ref()
                .filter(|cached| {
                    cached.attachment.texture.width() == layout.width as u64
                        && cached.attachment.texture.height() == layout.height as u64
                })
                .map(|cached| cached.attachment.texture.clone())
                .unwrap_or_else(|| {
                    create_texture(
                        &self.renderer.device,
                        layout.width,
                        layout.height,
                        MTLPixelFormat::RGBA8Unorm,
                    )
                })
        };
        let (_, x, y) = atlas_slot.unwrap_or((0, 0, 0));
        let size = (texture.width() as u32, texture.height() as u32);
        let transform = job.transform(x, y);
        let clear = atlas_slot.is_none_or(|(page, _, _)| self.atlas_cleared.insert(page));
        self.begin_pass(&texture, clear);
        self.pass
            .as_ref()
            .unwrap()
            .1
            .set_scissor_rect(metal::MTLScissorRect {
                x: x as u64,
                y: y as u64,
                width: layout.width as u64,
                height: layout.height as u64,
            });
        if job.layout.is_some() {
            for (id, stamp) in source_indices.iter().zip(&stamps) {
                let mesh = &self.renderer.meshes[id.0];
                if mesh.index_count == 0 {
                    continue;
                }
                self.draw(
                    &self.renderer.pipelines.mask,
                    &stamp.texture.0,
                    None,
                    mesh,
                    &stamp.draw_params(size, transform),
                );
            }
        }
        let attachment = MaskAttachment {
            texture,
            region: job.region(x, y, size),
        };
        self.stats.masks += 1;
        CachedMask {
            attachment,
            sources: stamps,
        }
    }
}
