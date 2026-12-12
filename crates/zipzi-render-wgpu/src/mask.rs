//! Texture types for the shared coverage cache.
use crate::surface::PooledTexture;
pub(crate) type MaskAttachment = zipzi_render::mask_jobs::MaskAttachment<PooledTexture>;
pub(crate) type MaskCache = zipzi_render::mask_jobs::MaskCache<PooledTexture, wgpu::TextureView>;
