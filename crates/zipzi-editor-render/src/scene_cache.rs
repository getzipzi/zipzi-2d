//! Shared immutable scene texture preparation and active-source LRU policy.
mod onion;
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use zipzi_core::Vec2;
use zipzi_editor_core::{SceneSnapshot, SceneTexture, ViewportTransform};
use zipzi_render::texture::{premultiply_rgba8, premultiply_rgba8_in_place, straight_rgba_mipmaps};
use zipzi_render::{Affine2, ViewportConfig};

pub enum SceneInput<'a> {
    Full(&'a SceneSnapshot),
    Playback(zipzi_editor_core::PlaybackFrame<'a>),
}
impl<'a> SceneInput<'a> {
    pub fn textures(&self) -> &'a [SceneTexture] {
        match self {
            Self::Full(scene) => &scene.textures,
            Self::Playback(frame) => frame.textures,
        }
    }
}

type Mipmaps = Vec<(u32, u32, Vec<u8>)>;
pub(crate) struct PreparedTexture {
    rgba: Option<Vec<u8>>,
    pub(crate) mipmaps: Mipmaps,
}

impl PreparedTexture {
    pub(crate) fn rgba<'a>(&'a self, source: &'a SceneTexture) -> &'a [u8] {
        self.rgba.as_deref().unwrap_or(&source.rgba)
    }
}

fn prepare_texture(source: &SceneTexture, premultiplied: bool) -> PreparedTexture {
    let mut mipmaps = straight_rgba_mipmaps(source.width, source.height, &source.rgba);
    // Generate every straight level before premultiplying owned upload buffers.
    // The next level must always filter straight colors with alpha weighting.
    if premultiplied {
        for (_, _, pixels) in &mut mipmaps {
            premultiply_rgba8_in_place(pixels);
        }
    }
    PreparedTexture {
        rgba: premultiplied.then(|| premultiply_rgba8(&source.rgba)),
        mipmaps,
    }
}
type PendingTexture<'a> = (String, &'a zipzi_editor_core::SceneTexture);
const PREPARE_BATCH_BYTES: usize = 64 << 20;

fn preparation_bytes(source: &zipzi_editor_core::SceneTexture) -> usize {
    // Bound the premultiplied base plus every mip (which together fit in twice
    // the base RGBA size, even for single-pixel axes), footprint tables and metadata.
    source
        .rgba
        .len()
        .saturating_mul(2)
        .saturating_add(
            (source.width as usize)
                .saturating_add(source.height as usize)
                .saturating_mul(32),
        )
        .saturating_add(1024)
}

fn batch_end(pending: &[PendingTexture<'_>], start: usize, limit: usize) -> usize {
    let mut bytes = 0usize;
    let mut end = start;
    while let Some((_, source)) = pending.get(end) {
        let next = preparation_bytes(source);
        if end != start && next > limit.saturating_sub(bytes) {
            break;
        }
        bytes = bytes.saturating_add(next);
        end += 1;
        if bytes >= limit {
            break;
        }
    }
    end
}

fn prepare_texture_batch(
    pending: &[PendingTexture<'_>],
    premultiplied: bool,
) -> Vec<(usize, PreparedTexture)> {
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4)
        .min(pending.len());
    if workers <= 1 || pending.iter().map(|(_, s)| s.rgba.len()).sum::<usize>() < 1 << 20 {
        return pending
            .iter()
            .enumerate()
            .map(|(i, (_, s))| (i, prepare_texture(s, premultiplied)))
            .collect();
    }
    // Balance by pixels rather than asset count; model artwork has very
    // different dimensions. Only owned CPU buffers cross these thread boundaries.
    let mut jobs = vec![Vec::new(); workers];
    let mut loads = vec![0usize; workers];
    let mut order: Vec<_> = (0..pending.len()).collect();
    order.sort_unstable_by_key(|&i| std::cmp::Reverse(pending[i].1.rgba.len()));
    for i in order {
        let worker = (0..workers).min_by_key(|&w| loads[w]).unwrap();
        loads[worker] = loads[worker].saturating_add(pending[i].1.rgba.len());
        jobs[worker].push(i);
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .into_iter()
            .map(|indices| {
                scope.spawn(move || {
                    indices
                        .into_iter()
                        .map(|i| {
                            let source = pending[i].1;
                            (i, prepare_texture(source, premultiplied))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut prepared = Vec::with_capacity(pending.len());
        for handle in handles {
            prepared.extend(handle.join().expect("texture preparation worker"));
        }
        // Keep upload revisions/cache behavior independent of worker scheduling.
        prepared.sort_unstable_by_key(|(i, _)| *i);
        prepared
    })
}

pub(crate) struct CachedTexture<T> {
    pub(crate) value: T,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) revision: u64,
    used: u64,
    bytes: u64,
}

pub(crate) struct SceneCache<T> {
    onion: zipzi_editor_core::OnionCache,
    textures: HashMap<String, CachedTexture<T>>,
    epoch: u64,
    uploads: u64,
    pub(crate) budget: u64,
}

impl<T> Default for SceneCache<T> {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            epoch: 0,
            uploads: 0,
            onion: Default::default(),
            budget: 128 << 20,
        }
    }
}

impl<T> SceneCache<T> {
    pub(crate) fn texture(&self, key: &str) -> &CachedTexture<T> {
        &self.textures[key]
    }

    pub(crate) fn stats(&self, draws: u64) -> (u64, u64, u64) {
        (
            draws,
            self.uploads,
            self.textures.values().map(|t| t.bytes).sum(),
        )
    }

    pub(crate) fn retain(&mut self, live: &HashSet<String>) {
        self.onion.clear();
        self.textures.retain(|key, _| live.contains(key));
    }

    pub(crate) fn prepare(
        &mut self,
        textures: &[SceneTexture],
        limit: u32,
        premultiplied: bool,
        mut upload: impl FnMut(&SceneTexture, &PreparedTexture) -> Result<T>,
    ) -> Result<Vec<String>> {
        self.epoch += 1;
        let mut missing = Vec::new();
        let mut scheduled = HashSet::new();
        let keys: Vec<_> = textures.iter().map(crate::scene_texture_key).collect();
        for (source, key) in textures.iter().zip(&keys) {
            if let Some(cached) = self.textures.get_mut(key) {
                cached.used = self.epoch;
                continue;
            }
            ensure!(
                (1..=limit).contains(&source.width)
                    && (1..=limit).contains(&source.height)
                    && u64::from(source.width) * u64::from(source.height) * 4
                        == source.rgba.len() as u64,
                "Invalid texture dimensions or RGBA bytes"
            );
            if scheduled.insert(key.as_str()) {
                missing.push((key.clone(), source));
            }
        }
        let mut start = 0;
        while start < missing.len() {
            let end = batch_end(&missing, start, PREPARE_BATCH_BYTES);
            let batch = &missing[start..end];
            for (i, prepared) in prepare_texture_batch(batch, premultiplied) {
                let (key, source) = &batch[i];
                let value = upload(source, &prepared)?;
                let bytes = source.rgba.len() as u64
                    + prepared
                        .mipmaps
                        .iter()
                        .map(|m| m.2.len() as u64)
                        .sum::<u64>();
                self.uploads += 1;
                self.textures.insert(
                    key.clone(),
                    CachedTexture {
                        value,
                        width: source.width,
                        height: source.height,
                        revision: self.uploads,
                        used: self.epoch,
                        bytes,
                    },
                );
            }
            start = end;
        }
        self.evict_idle();
        Ok(keys)
    }

    fn evict_idle(&mut self) {
        let mut bytes = self.textures.values().map(|t| t.bytes).sum::<u64>();
        if bytes <= self.budget {
            return;
        }
        let mut idle: Vec<_> = self
            .textures
            .iter()
            .filter(|(_, texture)| texture.used != self.epoch)
            .map(|(key, texture)| (key.clone(), texture.used))
            .collect();
        idle.sort_unstable_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        for (key, _) in idle {
            if bytes <= self.budget {
                break;
            }
            bytes -= self.textures.remove(&key).expect("idle texture").bytes;
        }
    }
}

pub(crate) fn same_scene(a: &SceneSnapshot, b: &SceneSnapshot) -> bool {
    Arc::ptr_eq(&a.viewport_frame, &b.viewport_frame)
        && Arc::ptr_eq(&a.textures, &b.textures)
        && a.model_opacity == b.model_opacity
        && match (&a.onion, &b.onion) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_images(b),
            _ => false,
        }
}

pub(crate) fn viewport_config(extent: [u32; 2], transform: ViewportTransform) -> ViewportConfig {
    let dpi = transform.metrics.scale_factor;
    let scale = transform.scale * dpi;
    ViewportConfig {
        transform: Affine2 {
            a: Vec2::new(scale, 0.),
            b: Vec2::new(0., -scale),
            origin: Vec2::new(transform.offset.x * dpi, transform.offset.y * dpi),
        },
        target_extent: Vec2::new(extent[0] as f32, extent[1] as f32),
        mask_scale: f64::from(scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(width: u32, height: u32, color: u8) -> SceneTexture {
        SceneTexture {
            asset_id: color.to_string(),
            cache_key: color.to_string(),
            width,
            height,
            rgba: vec![color; width as usize * height as usize * 4].into(),
        }
    }

    #[test]
    fn preparation_batches_bound_workspace_and_isolate_an_oversized_image() {
        let images = [
            pixels(128, 128, 1),
            pixels(257, 257, 2),
            pixels(32, 32, 3),
            pixels(32, 32, 4),
        ];
        let pending: Vec<_> = images.iter().map(|s| (s.cache_key.clone(), s)).collect();
        let limit = 256 << 10;
        assert!(preparation_bytes(&images[0]) < limit);
        assert!(preparation_bytes(&images[1]) > limit);
        assert_eq!(batch_end(&pending, 0, limit), 1);
        assert_eq!(batch_end(&pending, 1, limit), 2);
        assert_eq!(batch_end(&pending, 2, limit), 4);
    }

    #[test]
    fn parallel_preparation_keeps_each_images_upload_bytes_in_request_order() {
        let images: Vec<_> = (0..8)
            .map(|i| pixels(257 + i, 257 - i, i as u8 * 31))
            .collect();
        let pending: Vec<_> = images.iter().map(|s| (s.cache_key.clone(), s)).collect();
        let prepared = prepare_texture_batch(&pending, true);
        assert_eq!(prepared.len(), images.len());
        for ((index, prepared), (expected_index, source)) in
            prepared.into_iter().zip(images.iter().enumerate())
        {
            assert_eq!(index, expected_index);
            assert_eq!(prepared.rgba(source), premultiply_rgba8(&source.rgba));
            let mut expected = straight_rgba_mipmaps(source.width, source.height, &source.rgba);
            for (_, _, rgba) in &mut expected {
                *rgba = premultiply_rgba8(rgba);
            }
            assert_eq!(prepared.mipmaps, expected);
        }
    }
}
