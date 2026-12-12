//! Texture types for the shared coverage cache.
use crate::surface::PooledTexture;
pub(super) use zipzi_render::mask_jobs::MaskCacheKey;
pub(crate) type MaskAttachment = zipzi_render::mask_jobs::MaskAttachment<PooledTexture>;
pub(crate) type CachedMask = zipzi_render::mask_jobs::CachedMask<PooledTexture, wgpu::TextureView>;
