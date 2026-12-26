//! Editor scene adapter using the cross-platform wgpu renderer.
use crate::scene_cache::{SceneCache, SceneInput, viewport_config};
use anyhow::{Result, anyhow, ensure};
use std::collections::HashSet;
use zipzi_editor_core::{SceneSnapshot, ViewState, ViewportMetrics, ViewportTransform};
use zipzi_render_wgpu::{
    WgpuContext, WgpuOutputMode, WgpuRenderer, WgpuTexture, WgpuTextureCatalog,
};

pub use zipzi_render_wgpu::WgpuTargetConfig;

/// A submitted image and its completion index on this adapter's wgpu queue.
pub struct WgpuSubmittedFrame {
    pub image: wgpu::Texture,
    pub submission: wgpu::SubmissionIndex,
}

pub struct WgpuSceneRenderer {
    context: WgpuContext,
    renderer: WgpuRenderer,
    cache: SceneCache<wgpu::TextureView>,
    draws: u64,
    synced_scene: Option<SceneSnapshot>,
    last_stats: zipzi_render_wgpu::WgpuRenderStats,
    image_readback: Option<crate::WgpuImageReadback>,
}

fn status(error: zipzi_core::Status) -> anyhow::Error {
    anyhow!("{}: {}", error.code, error.message)
}

impl WgpuSceneRenderer {
    pub fn new(config: WgpuTargetConfig) -> Result<Self> {
        let context = WgpuContext::new().map_err(status)?;
        Self::with_context(context, config)
    }

    pub fn with_context(context: WgpuContext, config: WgpuTargetConfig) -> Result<Self> {
        let renderer = WgpuRenderer::new(context.device(), config).map_err(status)?;
        Ok(Self {
            context,
            renderer,
            cache: SceneCache::default(),
            draws: 0,
            synced_scene: None,
            last_stats: Default::default(),
            image_readback: None,
        })
    }

    /// Submit an immutable image on the adapter's queue without a CPU wait or readback.
    pub fn draw(
        &mut self,
        config: WgpuTargetConfig,
        scene: &SceneSnapshot,
        view: ViewState,
    ) -> Result<wgpu::Texture> {
        let metrics = ViewportMetrics {
            width: config.width as f32,
            height: config.height as f32,
            scale_factor: 1.,
        };
        let transform =
            ViewportTransform::new(metrics, view).ok_or_else(|| anyhow!("Invalid viewport"))?;
        self.draw_transformed(config, scene, transform)
    }

    pub fn stats(&self) -> (u64, u64, u64) {
        self.cache.stats(self.draws)
    }
    /// Called on the render worker after the preceding GPU submission is retired.
    pub fn retain_cached_textures(&mut self, live: &HashSet<String>) -> Result<()> {
        self.renderer.clear_model();
        self.synced_scene = None;
        self.cache.retain(live);
        Ok(())
    }
    pub fn last_frame_stats(&self) -> zipzi_render_wgpu::WgpuRenderStats {
        self.last_stats
    }
    pub fn draw_transformed(
        &mut self,
        config: WgpuTargetConfig,
        scene: &SceneSnapshot,
        transform: ViewportTransform,
    ) -> Result<wgpu::Texture> {
        Ok(self.submit_transformed(config, scene, transform)?.image)
    }

    pub fn submit_transformed(
        &mut self,
        config: WgpuTargetConfig,
        scene: &SceneSnapshot,
        transform: ViewportTransform,
    ) -> Result<WgpuSubmittedFrame> {
        self.submit_transformed_traced(config, scene, transform, |_| {})
    }

    /// Optional CPU boundary observer; the normal path monomorphizes to a no-op.
    pub fn submit_transformed_traced(
        &mut self,
        config: WgpuTargetConfig,
        scene: &SceneSnapshot,
        transform: ViewportTransform,
        boundary: impl FnMut(&'static str),
    ) -> Result<WgpuSubmittedFrame> {
        self.submit_scene(config, SceneInput::Full(scene), transform, boundary)
    }

    /// The view is consumed during upload. Submitted commands own their buffers.
    pub fn submit_playback(
        &mut self,
        config: WgpuTargetConfig,
        frame: zipzi_editor_core::PlaybackFrame<'_>,
        transform: ViewportTransform,
    ) -> Result<WgpuSubmittedFrame> {
        self.submit_scene(config, SceneInput::Playback(frame), transform, |_| {})
    }

    pub fn submit_scene(
        &mut self,
        config: WgpuTargetConfig,
        scene: SceneInput<'_>,
        transform: ViewportTransform,
        mut boundary: impl FnMut(&'static str),
    ) -> Result<WgpuSubmittedFrame> {
        let sources = scene.prepare_textures();
        let sources = sources.as_ref();
        ensure!(transform.metrics.visible(), "Hidden canvas");
        self.draws += 1;
        let keys = self.cache.prepare(
            sources,
            self.context.device().limits().max_texture_dimension_2d,
            false,
            |source, prepared| {
                let texture = self
                    .context
                    .upload_rgba8(
                        source.width,
                        source.height,
                        prepared.rgba(source),
                        &prepared.mipmaps,
                    )
                    .map_err(status)?;
                Ok(texture.create_view(&Default::default()))
            },
        )?;
        let model = self.cache.prepare_model(
            &scene,
            self.synced_scene.as_ref(),
            transform.scale,
            sources,
        )?;
        // Asset ids are local aliases for this scene; cache identity is immutable content.
        let mut textures = WgpuTextureCatalog::new(
            sources
                .iter()
                .zip(&keys)
                .map(|(source, key)| {
                    let texture = self.cache.texture(key);
                    (
                        source.asset_id.clone(),
                        WgpuTexture {
                            view: &texture.value,
                            width: texture.width,
                            height: texture.height,
                        },
                    )
                })
                .collect(),
        );
        for (source, key) in sources.iter().zip(&keys) {
            let texture = self.cache.texture(key);
            textures.set_revision(source.asset_id.clone(), texture.revision);
            textures.set_repeat(source.asset_id.clone(), true);
        }
        boundary("textures_ready");
        let output = self.context.output_texture(config).map_err(status)?;
        self.renderer
            .resize(self.context.device(), config)
            .map_err(status)?;
        match scene {
            SceneInput::Playback(frame) => {
                self.renderer
                    .sync_playback(self.context.device(), frame.view, &textures)
                    .map_err(status)?;
                self.synced_scene = None;
            }
            SceneInput::Full(scene) => {
                if let Some(model) = model {
                    self.renderer
                        .sync_model_shared(self.context.device(), model, &textures)
                        .map_err(status)?;
                    self.synced_scene = Some(scene.clone());
                }
            }
        }
        boundary("model_synced");
        self.renderer
            .update_view(
                self.context.device(),
                viewport_config([config.width, config.height], transform),
            )
            .map_err(status)?;
        let view = output.create_view(&Default::default());
        let mut encoder = self
            .context
            .device()
            .create_command_encoder(&Default::default());
        boundary("encode_begin");
        self.last_stats = self
            .renderer
            .encode(
                zipzi_render_wgpu::WgpuEncodeTarget {
                    device: self.context.device(),
                    queue: self.context.queue(),
                    encoder: &mut encoder,
                    output: &view,
                    output_mode: WgpuOutputMode::Replace,
                },
                &textures,
            )
            .map_err(status)?;
        boundary("preview_commit_begin");
        let submission = self.context.queue().submit([encoder.finish()]);
        boundary("preview_submitted");
        Ok(WgpuSubmittedFrame {
            image: output,
            submission,
        })
    }
    pub fn context(&self) -> &WgpuContext {
        &self.context
    }

    /// Worker-side conversion/readback for GPUI's straight BGRA image atlas.
    pub fn read_straight_bgra8(&mut self, texture: &wgpu::Texture) -> Result<Vec<u8>> {
        let readback = self
            .image_readback
            .get_or_insert_with(|| crate::WgpuImageReadback::new(self.context.device()));
        readback.read(&self.context, texture)
    }
}
