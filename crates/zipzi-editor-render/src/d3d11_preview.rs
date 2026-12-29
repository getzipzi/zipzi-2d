//! Model preview on GPUI's device. The worker records, and the UI submits.
use crate::scene_cache::{SceneCache, SceneInput, viewport_config};
use anyhow::{Context, Result, ensure};
use std::{collections::HashSet, sync::Arc};
use windows::{Win32::Graphics::Direct3D11::*, core::Interface};
use zipzi_editor_core::{SceneSnapshot, ViewportTransform};
use zipzi_render::RenderModel;
use zipzi_render_d3d11::{
    D3d11Renderer, D3d11Target, D3d11Texture, D3d11TextureCatalog, upload_rgba8,
};

pub struct RecordedD3d11Preview {
    pub surface: Arc<gpui::DirectXSurface>,
    pub commands: ID3D11CommandList,
}

struct Slot {
    image: Arc<gpui::DirectXSurface>,
    target: D3d11Target,
}

impl Slot {
    fn reusable(&self) -> bool {
        Arc::strong_count(&self.image) == 1 && self.image.is_idle()
    }
}

pub struct D3d11Preview {
    device: ID3D11Device,
    renderer: D3d11Renderer,
    cache: SceneCache<D3d11Texture>,
    synced_scene: Option<(SceneSnapshot, RenderModel)>,
    slots: Vec<Slot>,
    draws: u64,
}

impl D3d11Preview {
    pub fn new(device: ID3D11Device) -> Result<Self> {
        Ok(Self {
            renderer: D3d11Renderer::new(device.clone())?,
            device,
            cache: SceneCache::default(),
            synced_scene: None,
            slots: Vec::new(),
            draws: 0,
        })
    }

    pub fn stats(&self) -> (u64, u64, u64) {
        self.cache.stats(self.draws)
    }

    pub fn retain_cached_textures(&mut self, live: &HashSet<String>) {
        self.cache.retain(live);
        self.slots.retain(|slot| !slot.reusable());
        self.renderer.clear_model();
        self.synced_scene = None;
    }

    pub fn record(
        &mut self,
        extent: [u32; 2],
        scene: &SceneSnapshot,
        transform: ViewportTransform,
        boundary: impl FnMut(&'static str),
    ) -> Result<Option<RecordedD3d11Preview>> {
        self.record_scene(extent, SceneInput::Full(scene), transform, boundary)
    }

    pub fn record_playback(
        &mut self,
        extent: [u32; 2],
        frame: zipzi_editor_core::PlaybackFrame<'_>,
        transform: ViewportTransform,
        boundary: impl FnMut(&'static str),
    ) -> Result<Option<RecordedD3d11Preview>> {
        self.record_scene(extent, SceneInput::Playback(frame), transform, boundary)
    }

    pub fn record_scene(
        &mut self,
        extent: [u32; 2],
        scene: SceneInput<'_>,
        transform: ViewportTransform,
        mut boundary: impl FnMut(&'static str),
    ) -> Result<Option<RecordedD3d11Preview>> {
        let sources = scene.prepare_textures();
        let sources = sources.as_ref();
        let Some(slot) = self.acquire(extent)? else {
            return Ok(None);
        };
        boundary("dequeued");
        boundary("worker_begin");
        let keys = self
            .cache
            .prepare(sources, 16384, false, |source, prepared| {
                upload_rgba8(
                    &self.device,
                    source.width,
                    source.height,
                    prepared.rgba(source),
                    &prepared.mipmaps,
                )
            })?;
        let previous = self.synced_scene.as_ref().map(|(scene, _)| scene);
        if let Some(model) = self
            .cache
            .prepare_model(&scene, previous, transform.scale, sources)?
            && let SceneInput::Full(scene) = &scene
        {
            self.synced_scene = Some(((*scene).clone(), model));
        }
        let catalog = D3d11TextureCatalog::new(
            sources
                .iter()
                .zip(&keys)
                .map(|(source, key)| (source.asset_id.as_str(), &self.cache.texture(key).value)),
        );
        boundary("textures_ready");
        let view = viewport_config(extent, transform);
        let slot = &self.slots[slot];
        let commands = match &scene {
            SceneInput::Full(_) => {
                let frame = self.synced_scene.as_ref().unwrap().1.clone();
                self.renderer
                    .record(&slot.target, frame, view, &catalog, &mut boundary)?
            }
            SceneInput::Playback(frame) => {
                self.synced_scene = None;
                self.renderer.record_playback(
                    &slot.target,
                    frame.view,
                    view,
                    &catalog,
                    &mut boundary,
                )?
            }
        };
        boundary("native_d3d11_recorded");
        self.draws += 1;
        Ok(Some(RecordedD3d11Preview {
            surface: slot.image.clone(),
            commands,
        }))
    }

    fn acquire(&mut self, extent: [u32; 2]) -> Result<Option<usize>> {
        ensure!(
            extent.into_iter().all(|v| (1..=16384).contains(&v))
                && u64::from(extent[0]) * u64::from(extent[1]) * 4
                    <= crate::windows_preview::MAX_FRAME_BYTES,
            "Invalid D3D11 preview extent"
        );
        unsafe { self.device.GetDeviceRemovedReason()? };
        if let Some(slot) = self
            .slots
            .iter()
            .position(|s| s.image.extent == extent && s.reusable())
        {
            return Ok(Some(slot));
        }
        self.slots.retain(|slot| !slot.reusable());
        if self.slots.len() >= crate::windows_preview::MAX_SLOTS {
            return Ok(None);
        }
        let target = D3d11Target::new(&self.device, extent)?;
        let device: ID3D11Device5 = self.device.cast()?;
        let mut ready = None;
        let mut consumed = None;
        unsafe {
            device.CreateFence::<ID3D11Fence>(0, D3D11_FENCE_FLAG_NONE, &mut ready)?;
            device.CreateFence::<ID3D11Fence>(0, D3D11_FENCE_FLAG_NONE, &mut consumed)?;
        }
        // Production and sampling are ordered on the same immediate context.
        let image = Arc::new(gpui::DirectXSurface {
            device: self.device.clone(),
            view: target.view().clone(),
            extent,
            ready: ready.context("D3D11 preview ready fence")?,
            ready_value: 0,
            consumed: consumed.context("D3D11 preview consumed fence")?,
            consumed_value: 0.into(),
        });
        self.slots.push(Slot { image, target });
        Ok(Some(self.slots.len() - 1))
    }
}
