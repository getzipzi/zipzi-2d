//! Cross-platform wgpu preview worker for Linux/Wayland using GPUI's image atlas.
use super::*;
use gpui_kit::{Corners, IntoElement, RenderImage, Styled, Window, canvas};
use zipzi_editor_render::{WgpuSceneRenderer, WgpuTargetConfig};

pub type Device = ();

pub fn device_changed(_window: &Window, _device: Option<&Device>) -> bool {
    false
}

#[derive(Default)]
struct RetiredImages {
    pending: Mutex<Vec<Arc<RenderImage>>>,
}

pub struct ImageData {
    render_image: Arc<RenderImage>,
    retired: Arc<RetiredImages>,
}

impl Drop for ImageData {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.retired.pending.lock() {
            pending.push(self.render_image.clone());
        }
    }
}

pub type Image = Arc<ImageData>;

fn wgpu_target(width: u32, height: u32) -> WgpuTargetConfig {
    WgpuTargetConfig {
        width,
        height,
        format: ::wgpu::TextureFormat::Rgba8Unorm,
    }
}

struct WgpuPreview {
    renderer: WgpuSceneRenderer,
    retired: Arc<RetiredImages>,
}

impl PreviewBackend for WgpuPreview {
    type Completion = ();

    fn render(&mut self, request: &Request) -> anyhow::Result<Option<(Image, Self::Completion)>> {
        let trace_id = request.trace_id;
        frame_trace::emit(trace_id, "dequeued", &[]);
        frame_trace::emit(trace_id, "worker_begin", &[]);

        let max_dim = self
            .renderer
            .context()
            .device()
            .limits()
            .max_texture_dimension_2d
            .max(1);
        let width = request.target.width.clamp(1, max_dim);
        let height = request.target.height.clamp(1, max_dim);

        let submitted = self.renderer.submit_transformed_traced(
            wgpu_target(width, height),
            &request.scene,
            request.transform,
            |stage| frame_trace::emit(trace_id, stage, &[]),
        )?;
        let pixels = self.renderer.read_straight_bgra8(&submitted.image)?;
        let buffer = image::RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| anyhow::anyhow!("Invalid readback buffer size for {width}x{height}"))?;
        let render_image = Arc::new(RenderImage::new([image::Frame::new(buffer)]));
        let image = Arc::new(ImageData {
            render_image,
            retired: self.retired.clone(),
        });
        frame_trace::emit(
            trace_id,
            "preview_extent",
            &[("width", u64::from(width)), ("height", u64::from(height))],
        );
        Ok(Some((image, ())))
    }

    fn stats(&self) -> (u64, u64, u64) {
        self.renderer.stats()
    }

    fn poll(&self) {
        let _ = self
            .renderer
            .context()
            .device()
            .poll(::wgpu::PollType::Poll);
    }

    fn retain_cached_textures(&mut self, keys: &HashSet<String>) {
        if let Err(error) = self.renderer.retain_cached_textures(keys) {
            eprintln!("Preview cache release failed: {error}");
        }
        self.poll();
    }
}

pub fn element(image: Image) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if let Ok(mut pending) = image.retired.pending.lock() {
                for old in pending.drain(..) {
                    let _ = window.drop_image(old);
                }
            }
            let _ = window.paint_image(
                bounds,
                bounds,
                Corners::default(),
                image.render_image.clone(),
                0,
                false,
            );
        },
    )
    .size_full()
}

pub fn start(_window: &Window) -> anyhow::Result<Connection> {
    start_worker("zipzi-wgpu-preview", (), move || {
        let renderer = WgpuSceneRenderer::new(wgpu_target(1, 1))?;
        eprintln!(
            "Editor preview: {} / {} (wgpu readback)",
            renderer.context().adapter_name(),
            renderer.context().adapter_backend()
        );
        Ok(WgpuPreview {
            renderer,
            retired: Arc::new(RetiredImages::default()),
        })
    })
}

#[cfg(test)]
pub fn test_image() -> Image {
    let buffer = image::RgbaImage::from_raw(1, 1, vec![0, 0, 0, 0]).unwrap();
    Arc::new(ImageData {
        render_image: Arc::new(RenderImage::new([image::Frame::new(buffer)])),
        retired: Arc::new(RetiredImages::default()),
    })
}
