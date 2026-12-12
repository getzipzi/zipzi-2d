//! Metal mask resources and coverage caching. Only ordered submissions
//! on the renderer's queue may reuse the previous coverage.
use super::context::create_texture;
use super::encoder::FrameEncoder;
use metal::{MTLPixelFormat, Texture};
use zipzi_core::Status;
use zipzi_render::gpu::EMPTY_MASK_LAYOUT;
pub(super) use zipzi_render::mask_jobs::MaskCacheKey;
use zipzi_render::mask_jobs::{MaskJob, MaskSourceStamp};

pub(super) type MaskAttachment = zipzi_render::mask_jobs::MaskAttachment<Texture>;
pub(super) type CachedMask = zipzi_render::mask_jobs::CachedMask<Texture, SourceTexture>;

// Keep the texture alive for as long as its identity participates in cache lookup.
pub(super) struct SourceTexture(Texture);

impl PartialEq for SourceTexture {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0.as_ref(), other.0.as_ref())
    }
}

impl FrameEncoder<'_, '_> {
    pub(super) fn encode_masks(&mut self) -> Result<(), Status> {
        let jobs = self.mask_jobs;
        let inputs = jobs.source_inputs(
            self.renderer.state.plan(),
            self.frame,
            self.textures,
            |view| SourceTexture(view.to_owned()),
            |index| self.renderer.meshes[index].revision,
        )?;
        let slots = jobs.prepare_atlas(
            &inputs,
            &mut self.mask_cache,
            &mut self.atlas_pages,
            4096,
            |t| (t.width() as u32, t.height() as u32),
            |(w, h)| create_texture(&self.renderer.device, w, h, MTLPixelFormat::RGBA8Unorm),
        );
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

    fn encode_mask(
        &mut self,
        job: MaskJob,
        stamps: Vec<MaskSourceStamp<SourceTexture>>,
        old: Option<CachedMask>,
        atlas_slot: Option<(usize, u32, u32)>,
    ) -> CachedMask {
        let layout = job.layout.unwrap_or(EMPTY_MASK_LAYOUT);
        let source_indices = &self.renderer.state.plan().masks()[job.mask.0].sources;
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
        // Shelf packing starts each fresh page at (0, 0) in job order.
        let clear = x == 0 && y == 0;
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
