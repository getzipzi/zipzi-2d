//! Wgpu pooled surface storage and its shared CPU plan.
use crate::modern::WgpuRenderer;
use zipzi_core::Status;
pub(crate) use zipzi_render::{ColorLayout, SurfaceLayout};
use zipzi_render::{TargetItem, ViewportConfig};

#[derive(Clone)]
pub(crate) struct PooledTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: (u32, u32),
}

impl PooledTexture {
    pub fn new(device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zipzi.surface"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size,
        }
    }
}

impl WgpuRenderer {
    pub(crate) fn color_layout(
        &self,
        view: ViewportConfig,
        direct_main: bool,
    ) -> Result<ColorLayout, Status> {
        zipzi_render::color_layout(
            &self.scene,
            view,
            (self.target.width, self.target.height),
            !direct_main,
            cfg!(feature = "benchmark-global-surfaces"),
            |item| self.item_reads_destination(item),
        )
    }

    pub(crate) fn item_reads_destination(&self, item: TargetItem) -> bool {
        zipzi_render::item_reads_destination(&self.scene, &self.frame, item)
    }
}
