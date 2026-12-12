//! Metal mask resources and coverage caching. Only ordered submissions
//! on the renderer's queue may reuse the previous coverage.
use super::context::create_texture;
use super::encoder::FrameEncoder;
use metal::{MTLPixelFormat, Texture};
use zipzi_core::Status;
use zipzi_render::gpu::EMPTY_MASK_LAYOUT;
use zipzi_render::mask_jobs::MaskRedraw;

pub(super) type MaskAttachment = zipzi_render::mask_jobs::MaskAttachment<Texture>;
pub(super) type MaskCache = zipzi_render::mask_jobs::MaskCache<Texture, SourceTexture>;

// Keep the texture alive for as long as its identity participates in cache lookup.
pub(super) struct SourceTexture(Texture);

impl PartialEq for SourceTexture {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0.as_ref(), other.0.as_ref())
    }
}

impl FrameEncoder<'_, '_> {
    pub(super) fn encode_masks(&mut self, cache: &mut MaskCache) -> Result<(), Status> {
        let jobs = self.mask_jobs;
        let inputs = jobs.source_inputs(
            self.renderer.state.plan(),
            self.frame,
            self.textures,
            |view| SourceTexture(view.to_owned()),
            |index| self.renderer.meshes[index].revision,
        )?;
        let device = &self.renderer.device;
        self.masks = cache.resolve(
            jobs,
            inputs,
            4096,
            |t| (t.width() as u32, t.height() as u32),
            |(w, h)| create_texture(device, w, h, MTLPixelFormat::RGBA8Unorm),
            |draw| self.encode_mask(draw),
        );
        // Metal reports hits per consumer, including within-frame reuse.
        self.stats.mask_cache_hits = jobs.consumer_count - self.stats.masks;
        Ok(())
    }

    fn encode_mask(&mut self, draw: MaskRedraw<'_, Texture, SourceTexture>) {
        let MaskRedraw {
            job,
            texture,
            size,
            origin: (x, y),
            sources,
            ..
        } = draw;
        let layout = job.layout.unwrap_or(EMPTY_MASK_LAYOUT);
        let source_indices = &self.renderer.state.plan().masks()[job.mask.0].sources;
        let transform = job.transform(x, y);
        // Shelf packing starts each fresh page at (0, 0) in job order.
        let clear = x == 0 && y == 0;
        self.begin_pass(texture, clear);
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
            for (id, stamp) in source_indices.iter().zip(sources) {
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
        self.stats.masks += 1;
    }
}
