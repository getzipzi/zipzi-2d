#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WgpuTargetConfig {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
}

pub type WgpuTexture<'a> = zipzi_render::sources::SourceTexture<&'a wgpu::TextureView>;
pub type WgpuTextureCatalog<'a> = zipzi_render::sources::SourceTextures<&'a wgpu::TextureView>;
