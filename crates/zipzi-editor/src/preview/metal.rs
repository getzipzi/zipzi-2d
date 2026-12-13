//! Native shared-queue Metal presentation on macOS.
use super::*;
use ::metal::MTLPixelFormat;
use gpui_kit::{IntoElement, Styled, Window};
#[cfg(not(feature = "wgpu-backend"))]
use zipzi_editor_render::MetalSceneRenderer;
use zipzi_editor_render::MetalTargetConfig;
#[cfg(feature = "wgpu-backend")]
use zipzi_editor_render::WgpuMetalSceneRenderer as MetalSceneRenderer;
pub type Image = ::metal::Texture;
pub type Device = ::metal::Device;
pub type Context = gpui_kit::SharedMetalContext;
pub fn context(window: &Window) -> Option<Context> {
    window.metal_context()
}
pub fn start(window: &Window) -> anyhow::Result<Connection> {
    let gpu = context(window)
        .ok_or_else(|| anyhow::anyhow!("The window did not provide a native Metal device"))?;
    start_worker("zipzi-metal-preview", gpu.device.clone(), move || {
        crate::worker::configure(1);
        let renderer = objc2::rc::autoreleasepool(|_| {
            MetalSceneRenderer::new(
                gpu.device,
                MetalTargetConfig {
                    width: 1,
                    height: 1,
                    format: MTLPixelFormat::RGBA8Unorm,
                },
            )
        })?;
        Ok(MetalPreview {
            renderer,
            queue: gpu.queue,
        })
    })
}

struct MetalPreview {
    renderer: MetalSceneRenderer,
    queue: ::metal::CommandQueue,
}

impl PreviewBackend for MetalPreview {
    type Completion = Option<::metal::CommandBuffer>;

    fn render(&mut self, request: &Request) -> anyhow::Result<Option<(Image, Self::Completion)>> {
        let trace_id = request.trace_id;
        frame_trace::emit(trace_id, "dequeued", &[]);
        frame_trace::emit(trace_id, "worker_begin", &[]);
        let cpu_start = crate::worker::cpu_time(trace_id);
        // NSApplication's autorelease pool does not cover this thread.
        let submitted = objc2::rc::autoreleasepool(|_| {
            self.renderer.submit_transformed_traced(
                &self.queue,
                MetalTargetConfig {
                    width: request.target.width,
                    height: request.target.height,
                    format: MTLPixelFormat::RGBA8Unorm,
                },
                &request.scene,
                request.transform,
                |stage| frame_trace::emit(trace_id, stage, &[]),
            )
        });
        crate::worker::record_cpu_time(trace_id, "render_cpu", cpu_start);
        let submitted = submitted?;
        if trace_id != 0 {
            submitted.image.set_label(&format!(
                "{}{trace_id}",
                frame_trace::PREVIEW_TEXTURE_LABEL_PREFIX
            ));
        }
        Ok(Some((submitted.image, submitted.command)))
    }

    fn stats(&self) -> (u64, u64, u64) {
        self.renderer.stats()
    }

    fn retain_cached_textures(&mut self, keys: &HashSet<String>) {
        objc2::rc::autoreleasepool(|_| {
            if let Err(error) = self.renderer.retain_cached_textures(keys) {
                eprintln!("Preview cache release failed: {error}");
            }
        });
    }

    fn published(&self, trace_id: u64, image: &Image) {
        let stats = self.renderer.last_frame_stats();
        frame_trace::emit(
            trace_id,
            "published",
            &[
                (
                    "texture",
                    image.as_ref() as *const ::metal::TextureRef as u64,
                ),
                ("draw_calls", stats.draw_calls as u64),
                ("render_passes", stats.render_passes as u64),
                ("mask_redraws", stats.masks as u64),
                ("mask_hits", stats.mask_cache_hits as u64),
                ("buffer_uploads", stats.buffer_uploads as u64),
                ("color_attachment_bytes", stats.color_attachment_bytes),
            ],
        );
    }

    fn complete(&mut self, command: Self::Completion, trace_id: u64) {
        let Some(command) = command else { return };
        command.wait_until_completed();
        if trace_id == 0 {
            return;
        }
        frame_trace::emit(
            trace_id,
            "preview_complete",
            &[("status", command.status() as u64)],
        );
        let object = unsafe {
            &*(command.as_ref() as *const ::metal::CommandBufferRef
                as *const objc2::runtime::AnyObject)
        };
        let start: f64 = unsafe { objc2::msg_send![object, GPUStartTime] };
        let end: f64 = unsafe { objc2::msg_send![object, GPUEndTime] };
        if start > 0. && end >= start {
            frame_trace::emit_at(trace_id, "preview_gpu_start", (start * 1e9) as u64, &[]);
            frame_trace::emit_at(trace_id, "preview_gpu_end", (end * 1e9) as u64, &[]);
        }
    }
}

pub fn device_changed(window: &Window, device: Option<&::metal::Device>) -> bool {
    window.metal_context().is_some_and(|ctx| {
        device.is_none_or(|device| !std::ptr::eq(ctx.device.as_ref(), device.as_ref()))
    })
}

pub fn element(image: Image, kind: zipzi_editor_core::ViewportKind) -> impl IntoElement {
    use gpui_kit::SurfaceSource;
    use zipzi_editor_core::ViewportKind;
    // Animation has its own evaluator and presentation cadence. Only the
    // modeling canvas opts into the display-link scheduling experiment.
    let source = match kind {
        ViewportKind::Modeling => SurfaceSource::PacedMetalTexture(image),
        ViewportKind::Animation => SurfaceSource::MetalTexture(image),
    };
    gpui_kit::surface(source).size_full()
}

#[cfg(test)]
pub fn test_image() -> Image {
    let device = ::metal::Device::system_default().expect("Metal test device");
    let descriptor = ::metal::TextureDescriptor::new();
    descriptor.set_width(1);
    descriptor.set_height(1);
    descriptor.set_pixel_format(MTLPixelFormat::RGBA8Unorm);
    device.new_texture(&descriptor)
}
