//! Wgpu resource identity and coverage caching for shared mask jobs.
use crate::{surface::PooledTexture, WgpuRenderer, WgpuTextureCatalog};
use zipzi_core::Status;
pub(super) use zipzi_render::mask_jobs::MaskCacheKey;
use zipzi_render::{
    gpu::MaskLayout,
    mask_jobs::{MaskJobs, MaskSourceStamp},
};

pub(crate) type MaskInputs = zipzi_render::mask_jobs::MaskInputs<wgpu::TextureView>;

#[derive(Clone)]
pub(crate) struct MaskAttachment {
    pub texture: PooledTexture,
    pub layout: MaskLayout,
    pub region: [f32; 4],
}
pub(crate) struct CachedMask {
    pub attachment: MaskAttachment,
    pub sources: Vec<MaskSourceStamp<wgpu::TextureView>>,
}

impl WgpuRenderer {
    pub(crate) fn mask_inputs(
        &self,
        plan: &MaskJobs,
        textures: &WgpuTextureCatalog<'_>,
    ) -> Result<Vec<MaskInputs>, Status> {
        plan.jobs
            .iter()
            .map(|job| {
                job.inputs(&self.scene, |id| {
                    let i = id.0;
                    let d = &self.frame.drawables[i];
                    let t = textures
                        .get(&d.texture_asset_id)
                        .ok_or_else(|| Status::error("MISSING_TEXTURE", &d.texture_asset_id))?;
                    Ok(MaskSourceStamp {
                        texture: t.view.clone(),
                        revision: textures.revision(&d.texture_asset_id),
                        geometry: self.geometry[i].as_ref().map_or(0, |g| g.revision),
                        repeat: d
                            .texture_repeat
                            .unwrap_or_else(|| textures.repeats(&d.texture_asset_id)),
                        double_sided: d.double_sided,
                    })
                })
            })
            .collect()
    }
}
