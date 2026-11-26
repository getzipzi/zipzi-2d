//! Immutable mesh-overlay textures on the consumer's Metal queue.
use anyhow::{Result, ensure};
use zipzi_editor_core::OverlaySnapshot;
use zipzi_render_metal::metal::*;

use crate::canvas_overlay::{CanvasDrawList, CanvasRenderStats};
use crate::overlay_data::Key;
use crate::{OverlayPass, OverlayStyle, OverlayViewport};
use std::sync::Arc;
pub struct MetalOverlayRenderer {
    device: Device,
    queue: Option<CommandQueue>,
    edges: RenderPipelineState,
    markers: RenderPipelineState,
    canvas: RenderPipelineState,
    skeletal_canvas: RenderPipelineState,
    canvas_stats: CanvasRenderStats,
    canvas_cached: Option<(OverlayViewport, Arc<CanvasDrawList>, Texture)>,
    cached: [Option<(Key, Texture)>; 3],
    #[cfg(feature = "bench-instrumentation")]
    pub command_observer: Option<fn(OverlayPass, &CommandBufferRef)>,
}
impl MetalOverlayRenderer {
    pub fn new(device: Device) -> Result<Self> {
        let options = CompileOptions::new();
        options.set_fast_math_enabled(false);
        let library = device
            .new_library_with_source(
                concat!(
                    include_str!("overlay.metal"),
                    include_str!("bone_shaft.shader"),
                    include_str!("bone_circle.shader")
                ),
                &options,
            )
            .map_err(anyhow::Error::msg)?;
        let pipeline = |vertex: &str,
                        fragment: &str,
                        samples,
                        constants: Option<FunctionConstantValues>|
         -> Result<RenderPipelineState> {
            let desc = RenderPipelineDescriptor::new();
            let v = library
                .get_function(vertex, constants.clone())
                .map_err(anyhow::Error::msg)?;
            let f = library
                .get_function(fragment, constants)
                .map_err(anyhow::Error::msg)?;
            desc.set_vertex_function(Some(&v));
            desc.set_fragment_function(Some(&f));
            desc.set_raster_sample_count(samples);
            let color = desc.color_attachments().object_at(0).unwrap();
            color.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
            color.set_blending_enabled(true);
            color.set_source_rgb_blend_factor(MTLBlendFactor::One);
            color.set_source_alpha_blend_factor(MTLBlendFactor::One);
            color.set_destination_rgb_blend_factor(MTLBlendFactor::OneMinusSourceAlpha);
            color.set_destination_alpha_blend_factor(MTLBlendFactor::OneMinusSourceAlpha);
            device
                .new_render_pipeline_state(&desc)
                .map_err(anyhow::Error::msg)
        };
        let edges = pipeline("edge_vertex", "solid_fragment", 4, None)?;
        let markers = pipeline("marker_vertex", "marker_fragment", 1, None)?;
        let canvas_pipeline = |bones: bool| {
            let constants = FunctionConstantValues::new();
            constants.set_constant_value_at_index(
                std::ptr::from_ref(&bones).cast(),
                MTLDataType::Bool,
                0,
            );
            pipeline("canvas_vertex", "canvas_fragment", 4, Some(constants))
        };
        let canvas = canvas_pipeline(false)?;
        let skeletal_canvas = canvas_pipeline(true)?;
        Ok(Self {
            device,
            queue: None,
            edges,
            markers,
            canvas,
            skeletal_canvas,
            canvas_stats: CanvasRenderStats::default(),
            canvas_cached: None,
            cached: [None, None, None],
            #[cfg(feature = "bench-instrumentation")]
            command_observer: None,
        })
    }
    pub fn uses_device(&self, device: &DeviceRef) -> bool {
        std::ptr::eq(self.device.as_ref(), device)
    }
    pub fn canvas_stats(&self) -> CanvasRenderStats {
        self.canvas_stats
    }
    /// One ordered instance stream and one surface for every canvas geometry layer.
    pub fn draw_prepared(
        &mut self,
        queue: &CommandQueueRef,
        viewport: OverlayViewport,
        list: Arc<CanvasDrawList>,
    ) -> Result<Option<Texture>> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("overlay.metal_canvas");
        ensure!(
            self.uses_device(queue.device()),
            "Overlay queue/device mismatch"
        );
        let uniforms = crate::overlay_data::canvas_uniforms(viewport)?;
        self.canvas_stats = CanvasRenderStats {
            instances: list.primitives.len(),
            ..Default::default()
        };
        if self
            .queue
            .as_ref()
            .is_none_or(|old| !std::ptr::eq(old.as_ref(), queue))
        {
            self.queue = Some(queue.to_owned());
            self.cached = [None, None, None];
            self.canvas_cached = None;
        }
        if list.primitives.is_empty() {
            self.canvas_cached = None;
            return Ok(None);
        }
        if let Some((v, old, image)) = &self.canvas_cached {
            if *v == viewport && (Arc::ptr_eq(old, &list) || **old == *list) {
                self.canvas_stats.cached = true;
                return Ok(Some(image.clone()));
            }
        }
        ensure!(
            std::mem::size_of_val(list.primitives.as_slice()) <= 128 * 1024 * 1024,
            "Canvas buffer exceeds budget"
        );
        let td = TextureDescriptor::new();
        td.set_width(viewport.extent[0] as u64);
        td.set_height(viewport.extent[1] as u64);
        td.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
        td.set_storage_mode(MTLStorageMode::Private);
        td.set_usage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        let image = self.device.new_texture(&td);
        td.set_texture_type(MTLTextureType::D2Multisample);
        td.set_sample_count(4);
        td.set_storage_mode(if self.device.supports_family(MTLGPUFamily::Apple1) {
            MTLStorageMode::Memoryless
        } else {
            MTLStorageMode::Private
        });
        td.set_usage(MTLTextureUsage::RenderTarget);
        let msaa = self.device.new_texture(&td);
        let buffer = self.device.new_buffer_with_data(
            list.primitives.as_ptr().cast(),
            std::mem::size_of_val(list.primitives.as_slice()) as u64,
            MTLResourceOptions::StorageModeShared,
        );
        let command = queue.new_command_buffer();
        let pass = RenderPassDescriptor::new();
        let color = pass.color_attachments().object_at(0).unwrap();
        color.set_texture(Some(&msaa));
        color.set_resolve_texture(Some(&image));
        color.set_load_action(MTLLoadAction::Clear);
        color.set_clear_color(MTLClearColor::new(0., 0., 0., 0.));
        color.set_store_action(MTLStoreAction::MultisampleResolve);
        let encoder = command.new_render_command_encoder(pass);
        // Metal tags from 5 onward are skeletal primitives. Specializing the
        // ordinary pipeline keeps their shader code out of dense mesh overlays.
        let pipeline = if list
            .primitives
            .iter()
            .any(|primitive| primitive.parameters[0] >= 5.)
        {
            &self.skeletal_canvas
        } else {
            &self.canvas
        };
        encoder.set_render_pipeline_state(pipeline);
        encoder.set_vertex_bytes(
            1,
            std::mem::size_of_val(&uniforms) as u64,
            std::ptr::from_ref(&uniforms).cast(),
        );
        encoder.set_vertex_buffer(0, Some(&buffer), 0);
        encoder.draw_primitives_instanced(
            MTLPrimitiveType::Triangle,
            0,
            6,
            list.primitives.len() as u64,
        );
        encoder.end_encoding();
        #[cfg(feature = "bench-instrumentation")]
        if let Some(observer) = self.command_observer {
            observer(OverlayPass::All, command);
        }
        command.commit();
        self.canvas_stats.upload_bytes = std::mem::size_of_val(list.primitives.as_slice());
        self.canvas_stats.draw_calls = 1;
        self.canvas_cached = Some((viewport, list, image.clone()));
        Ok(Some(image))
    }
    /// Canvas-local logical coordinates. Never modifies a published texture or
    /// in-flight buffer and never waits on the UI thread. Commands retain inputs.
    /// The caller must use the same queue for subsequent GPUI composition.
    pub fn draw(
        &mut self,
        queue: &CommandQueueRef,
        viewport: OverlayViewport,
        overlay: &OverlaySnapshot,
        style: OverlayStyle,
    ) -> Result<Option<Texture>> {
        self.draw_pass(queue, viewport, overlay, style, OverlayPass::All)
    }
    pub fn draw_pass(
        &mut self,
        queue: &CommandQueueRef,
        viewport: OverlayViewport,
        overlay: &OverlaySnapshot,
        style: OverlayStyle,
        pass: OverlayPass,
    ) -> Result<Option<Texture>> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("overlay.metal_total");
        let OverlayViewport {
            extent,
            scale,
            origin,
        } = viewport;
        ensure!(
            self.uses_device(queue.device()),
            "Overlay queue/device mismatch"
        );
        ensure!(
            extent.iter().all(|v| *v > 0 && *v <= 16384)
                && scale.is_finite()
                && scale > 0.
                && origin.iter().all(|v| v.is_finite()),
            "Invalid overlay viewport"
        );
        // A new window can expose another queue on the same device. Re-render
        // there rather than reusing an image whose producer is on the old queue.
        if self
            .queue
            .as_ref()
            .is_none_or(|old| !std::ptr::eq(old.as_ref(), queue))
        {
            self.cached = [None, None, None];
            self.canvas_cached = None;
            self.queue = Some(queue.to_owned());
        }
        let slot = match pass {
            OverlayPass::All => 0,
            OverlayPass::Edges => 1,
            OverlayPass::Vertices => 2,
        };
        #[cfg(feature = "bench-instrumentation")]
        let key_span = zipzi_core::benchmark::span("overlay.metal_key");
        let key = Key::new(viewport, overlay, style, pass)?;
        #[cfg(feature = "bench-instrumentation")]
        drop(key_span);
        if key.edges.is_empty() && key.markers.is_empty() {
            self.cached[slot] = None;
            return Ok(None);
        }
        if let Some((old, image)) = &self.cached[slot] {
            if old == &key {
                return Ok(Some(image.clone()));
            }
        }
        #[cfg(feature = "bench-instrumentation")]
        let resource_span = zipzi_core::benchmark::span("overlay.metal_resources");
        let uniforms = key.uniforms();
        let td = TextureDescriptor::new();
        td.set_width(extent[0] as u64);
        td.set_height(extent[1] as u64);
        td.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
        td.set_storage_mode(MTLStorageMode::Private);
        td.set_usage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        let image = self.device.new_texture(&td);
        td.set_texture_type(MTLTextureType::D2Multisample);
        td.set_sample_count(4);
        td.set_storage_mode(if self.device.supports_family(MTLGPUFamily::Apple1) {
            MTLStorageMode::Memoryless
        } else {
            MTLStorageMode::Private
        });
        td.set_usage(MTLTextureUsage::RenderTarget);
        let msaa = (!key.edges.is_empty()).then(|| self.device.new_texture(&td));
        #[cfg(feature = "bench-instrumentation")]
        drop(resource_span);
        #[cfg(feature = "bench-instrumentation")]
        let _encode_span = zipzi_core::benchmark::span("overlay.metal_encode");
        let command = queue.new_command_buffer();
        let pass = RenderPassDescriptor::new();
        let color = pass.color_attachments().object_at(0).unwrap();
        color.set_texture(msaa.as_deref());
        color.set_resolve_texture(Some(&image));
        color.set_load_action(MTLLoadAction::Clear);
        color.set_clear_color(MTLClearColor::new(0., 0., 0., 0.));
        color.set_store_action(MTLStoreAction::MultisampleResolve);
        let encode = |pass: &RenderPassDescriptorRef,
                      pipeline: &RenderPipelineStateRef,
                      instances: &[[f32; 4]]| {
            let encoder = command.new_render_command_encoder(pass);
            encoder.set_render_pipeline_state(pipeline);
            encoder.set_vertex_bytes(
                1,
                std::mem::size_of_val(&uniforms) as u64,
                std::ptr::from_ref(&uniforms).cast(),
            );
            if !instances.is_empty() {
                let buffer = self.device.new_buffer_with_data(
                    instances.as_ptr().cast(),
                    std::mem::size_of_val(instances) as u64,
                    MTLResourceOptions::StorageModeShared,
                );
                encoder.set_vertex_buffer(0, Some(&buffer), 0);
                encoder.draw_primitives_instanced(
                    MTLPrimitiveType::Triangle,
                    0,
                    6,
                    instances.len() as u64,
                );
            }
            encoder.end_encoding();
        };
        if msaa.is_some() {
            encode(pass, &self.edges, &key.edges);
        }
        if !key.markers.is_empty() {
            let pass = RenderPassDescriptor::new();
            let color = pass.color_attachments().object_at(0).unwrap();
            color.set_texture(Some(&image));
            color.set_load_action(if msaa.is_some() {
                MTLLoadAction::Load
            } else {
                MTLLoadAction::Clear
            });
            color.set_clear_color(MTLClearColor::new(0., 0., 0., 0.));
            color.set_store_action(MTLStoreAction::Store);
            encode(pass, &self.markers, &key.markers);
        }
        #[cfg(feature = "bench-instrumentation")]
        if let Some(observer) = self.command_observer {
            observer(pass_kind(slot), command);
        }
        command.commit();
        self.cached[slot] = Some((key, image.clone()));
        Ok(Some(image))
    }
}

#[cfg(feature = "bench-instrumentation")]
fn pass_kind(slot: usize) -> OverlayPass {
    match slot {
        0 => OverlayPass::All,
        1 => OverlayPass::Edges,
        _ => OverlayPass::Vertices,
    }
}
