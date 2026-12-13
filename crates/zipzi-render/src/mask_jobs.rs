//! Physical mask requests and coverage reuse for one validated scene and view.
//! Each backend supplies texture identities, allocation and submission order.
use crate::gpu::{fit_mask_budget, MaskLayout, MaskViewport, EMPTY_MASK_LAYOUT};
use crate::{Affine2, MaskId, MeshId, ScenePlan, TargetId, ViewportConfig, OFFSCREEN_BUDGET_BYTES};
use std::{collections::HashMap, sync::Arc};
use zipzi_core::{DrawableFrame, Status, Vec2};

/// Some recorders allocate independent slots for distinct requested densities,
/// even if both requests eventually clip to the same dimensions.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MaskSharing {
    RequestedScale,
    ResolvedLayout,
}

#[derive(Clone, Copy, Debug)]
pub struct MaskJob {
    pub mask: MaskId,
    /// None still needs a cleared one-texel surface, with no source draws.
    pub layout: Option<MaskLayout>,
}

fn layout_bits(layout: Option<MaskLayout>) -> Option<[u32; 7]> {
    layout.map(|l| {
        [
            l.width,
            l.height,
            l.origin.x.to_bits(),
            l.origin.y.to_bits(),
            l.logical_size.x.to_bits(),
            l.logical_size.y.to_bits(),
            l.scale.to_bits(),
        ]
    })
}

/// Scene-local IDs may be reassigned on update. Persistent cache identity
/// includes ordered source names and the exact sampling grid, including origin.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MaskCacheKey {
    sources: Arc<[String]>,
    layout: Option<[u32; 7]>,
}

/// Native texture identities stay owned by each backend. The conditions for
/// reusing coverage are identical on backends with ordered submissions.
#[derive(PartialEq, Eq)]
pub struct MaskSourceStamp<T> {
    pub texture: T,
    pub revision: Option<u64>,
    pub geometry: u64,
    pub repeat: bool,
    pub double_sided: bool,
}

#[derive(Clone)]
pub struct MaskAttachment<P> {
    pub texture: P,
    pub region: [f32; 4],
}

struct CachedMask<P, S> {
    attachment: MaskAttachment<P>,
    sources: Vec<MaskSourceStamp<S>>,
}

pub struct MaskInputs<T> {
    pub key: MaskCacheKey,
    pub stamps: Vec<MaskSourceStamp<T>>,
}

impl<T: PartialEq> MaskInputs<T> {
    pub fn matches(&self, previous: &[MaskSourceStamp<T>]) -> bool {
        self.stamps.iter().all(|s| s.revision.is_some()) && self.stamps == previous
    }
}

impl MaskJob {
    pub fn inputs<T>(
        self,
        scene: &ScenePlan,
        stamp: impl FnMut(MeshId) -> Result<MaskSourceStamp<T>, Status>,
    ) -> Result<MaskInputs<T>, Status> {
        let sources = &scene.masks()[self.mask.0].sources;
        Ok(MaskInputs {
            key: self.cache_key(scene),
            stamps: sources
                .iter()
                .copied()
                .map(stamp)
                .collect::<Result<_, _>>()?,
        })
    }

    fn cache_key(self, scene: &ScenePlan) -> MaskCacheKey {
        MaskCacheKey {
            sources: scene.mask_source_names[self.mask.0].clone(),
            layout: layout_bits(self.layout),
        }
    }

    pub fn extent(self) -> [u32; 2] {
        self.layout.map_or([1, 1], |l| [l.width, l.height])
    }

    /// Normalized rectangle in a standalone texture or an atlas page.
    pub fn region(self, x: u32, y: u32, size: (u32, u32)) -> [f32; 4] {
        let [w, h] = self.extent();
        [
            x as f32 / size.0 as f32,
            y as f32 / size.1 as f32,
            w as f32 / size.0 as f32,
            h as f32 / size.1 as f32,
        ]
    }

    pub fn transform(self, x: u32, y: u32) -> Affine2 {
        let l = self.layout.unwrap_or(EMPTY_MASK_LAYOUT);
        Affine2 {
            a: Vec2::new(l.scale, 0.),
            b: Vec2::new(0., l.scale),
            origin: Vec2::new(
                -l.origin.x * l.scale + x as f32,
                -l.origin.y * l.scale + y as f32,
            ),
        }
    }
}

#[derive(Default)]
pub struct MaskJobs {
    pub jobs: Vec<MaskJob>,
    pub consumer_count: usize,
    /// Threshold uses the logical mask count, even if some consumers are hidden.
    pub use_atlas: bool,
    meshes: Vec<Option<usize>>,
    groups: Vec<Option<usize>>,
    /// Includes the host, color slots and logical masks. Atlas storage is extra.
    pub attachment_bytes: u64,
    pub resolution_limit: u32,
}

impl MaskJobs {
    pub fn mesh(&self, id: MeshId) -> Option<usize> {
        self.meshes.get(id.0).copied().flatten()
    }

    pub fn group(&self, id: TargetId) -> Option<usize> {
        self.groups.get(id.0).copied().flatten()
    }

    /// color_bytes includes the host output exactly once. Only publish the
    /// successful density attempt, before doing any GPU allocation or caching.
    pub fn fit(
        scene: &ScenePlan,
        frame: &DrawableFrame,
        view: ViewportConfig,
        device_limit: u32,
        color_bytes: u64,
        sharing: MaskSharing,
    ) -> Result<Self, Status> {
        let mut result = Self::default();
        fit_mask_budget(view, device_limit, |v, crop| {
            result = Self::collect(scene, frame, crop, v.mask_scale, sharing)?;
            result.attachment_bytes = result.jobs.iter().fold(color_bytes, |sum, job| {
                let [w, h] = job.extent();
                sum.saturating_add(u64::from(w) * u64::from(h) * 4)
            });
            if result.attachment_bytes > OFFSCREEN_BUDGET_BYTES as u64 {
                return Err(Status::error(
                    "OFFSCREEN_BUDGET_EXCEEDED",
                    "Color and mask attachments exceed the budget",
                ));
            }
            result.resolution_limit = crop.max_dimension();
            Ok(result.attachment_bytes)
        })?;
        Ok(result)
    }

    fn collect(
        scene: &ScenePlan,
        frame: &DrawableFrame,
        crop: MaskViewport,
        scale: f64,
        sharing: MaskSharing,
    ) -> Result<Self, Status> {
        let mut out = Self::default();
        if scene.masks().is_empty() {
            return Ok(out);
        }
        // Only two possible densities per logical mask. Compute each layout
        // at most once per candidate view, regardless of consumer count.
        let mut slots = vec![[None::<usize>; 2]; scene.masks().len()];
        let mut add = |mask: MaskId, group: bool| -> Result<usize, Status> {
            out.consumer_count += 1;
            let pair = &mut slots[mask.0];
            let high = group && scale < 1.;
            let i = usize::from(high);
            if let Some(slot) = pair[i] {
                return Ok(slot);
            }
            let layout =
                crop.layout(scene.masks()[mask.0].bounds, if high { 1. } else { scale })?;
            if high && sharing == MaskSharing::ResolvedLayout {
                if let Some(slot) = pair[0]
                    .filter(|&slot| layout_bits(out.jobs[slot].layout) == layout_bits(layout))
                {
                    pair[i] = Some(slot);
                    return Ok(slot);
                }
            }
            let index = out.jobs.len();
            out.jobs.push(MaskJob { mask, layout });
            pair[i] = Some(index);
            Ok(index)
        };
        out.meshes.resize(scene.meshes().len(), None);
        out.groups.resize(scene.targets().len(), None);
        for (index, (mesh, d)) in scene.meshes().iter().zip(&frame.drawables).enumerate() {
            if let Some(mask) = mesh.mask {
                if crate::scene::draws_color(d) && scene.targets()[mesh.target.0].active {
                    out.meshes[index] = Some(add(mask, false)?);
                }
            }
        }
        for (i, target) in scene.targets().iter().enumerate().skip(1) {
            if let Some(mask) = target.mask.filter(|_| target.active) {
                out.groups[i] = Some(add(mask, true)?);
            }
        }
        out.use_atlas = scene.masks().len() >= 32 && !out.jobs.is_empty();
        Ok(out)
    }

    /// Keep texture identities alive across ordered submissions. A missing
    /// revision always forces a redraw, even when the allocation is unchanged.
    pub fn source_inputs<V: Copy, S>(
        &self,
        scene: &ScenePlan,
        frame: &DrawableFrame,
        textures: &crate::sources::SourceTextures<V>,
        retain: impl Fn(V) -> S,
        revision: impl Fn(usize) -> u64,
    ) -> Result<Vec<MaskInputs<S>>, Status> {
        self.jobs
            .iter()
            .map(|job| {
                job.inputs(scene, |id| {
                    let d = &frame.drawables[id.0];
                    let asset = &d.texture_asset_id;
                    let t = textures
                        .get(asset)
                        .ok_or_else(|| Status::error("MISSING_TEXTURE", asset))?;
                    Ok(MaskSourceStamp {
                        texture: retain(t.view),
                        revision: textures.revision(asset),
                        geometry: revision(id.0),
                        repeat: crate::draw::texture_repeat(d, |id| textures.repeats(id)),
                        double_sided: d.double_sided,
                    })
                })
            })
            .collect()
    }

    /// Pack shelves in job order. Oversized masks occupy a page of their own.
    /// Keep logical bytes in the budget as well as physical page storage.
    pub fn pack_atlas(&self, page_limit: u32) -> Option<MaskAtlas> {
        let side = 1024.min(page_limit);
        let mut sizes: Vec<(u32, u32)> = Vec::new();
        let mut slots = Vec::with_capacity(self.jobs.len());
        let (mut x, mut y, mut row) = (0, 0, 0);
        for job in &self.jobs {
            let [w, h] = job.extent();
            if sizes.is_empty()
                || w > side
                || h > side
                || sizes.last().is_some_and(|&(w, h)| w > side || h > side)
            {
                sizes.push((0, 0));
                (x, y, row) = (0, 0, 0);
            }
            if x + w > side && x != 0 {
                y += row;
                x = 0;
                row = 0;
            }
            if y + h > side && y != 0 {
                sizes.push((0, 0));
                (x, y, row) = (0, 0, 0);
            }
            let page = sizes.len() - 1;
            slots.push((page, x, y));
            sizes[page].0 = sizes[page].0.max(x + w);
            sizes[page].1 = sizes[page].1.max(y + h);
            x += w;
            row = row.max(h);
        }
        let total = sizes.iter().fold(self.attachment_bytes, |sum, &(w, h)| {
            sum.saturating_add(u64::from(w) * u64::from(h) * 4)
        });
        (total <= OFFSCREEN_BUDGET_BYTES as u64).then_some(MaskAtlas { sizes, slots })
    }
}

pub struct MaskAtlas {
    pub sizes: Vec<(u32, u32)>,
    pub slots: Vec<(usize, u32, u32)>,
}

/// Retained coverage for one ordered submission queue. Pages and cache entries
/// must always be invalidated together when changing atlas layouts.
pub struct MaskCache<P, S> {
    entries: HashMap<MaskCacheKey, CachedMask<P, S>>,
    pages: Vec<P>,
}

impl<P, S> Default for MaskCache<P, S> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            pages: Vec::new(),
        }
    }
}

/// Only dirty coverage reaches a backend. A missing page denotes a standalone texture.
pub struct MaskRedraw<'a, P, S> {
    pub job: MaskJob,
    pub sources: &'a [MaskSourceStamp<S>],
    pub texture: &'a P,
    pub size: (u32, u32),
    pub page: Option<usize>,
    pub origin: (u32, u32),
}

impl<P: Clone, S: PartialEq> MaskCache<P, S> {
    pub fn pages(&self) -> &[P] {
        &self.pages
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.entries.clear();
    }

    /// Resolve attachments in job order. A dirty page is rendered in full,
    /// starting at (0, 0), but independent textures can be reused individually.
    pub fn resolve(
        &mut self,
        jobs: &MaskJobs,
        inputs: Vec<MaskInputs<S>>,
        limit: u32,
        size: impl Fn(&P) -> (u32, u32),
        allocate: impl Fn((u32, u32)) -> P,
        mut redraw: impl FnMut(MaskRedraw<'_, P, S>),
    ) -> Vec<MaskAttachment<P>> {
        debug_assert_eq!(jobs.jobs.len(), inputs.len());
        let mut masks = Vec::with_capacity(inputs.len());
        if !self.pages.is_empty() && (!jobs.use_atlas || inputs.is_empty()) {
            self.clear();
        }
        // Avoid rebuilding or rehashing the map on a warm pan. Validate all
        // entries before reusing an atlas, including its full storage cost.
        let bytes = self
            .pages
            .iter()
            .fold(jobs.attachment_bytes, |total, page| {
                let (w, h) = size(page);
                total.saturating_add(u64::from(w) * u64::from(h) * 4)
            });
        if bytes <= OFFSCREEN_BUDGET_BYTES as u64 && !self.entries.is_empty() {
            for input in &inputs {
                let Some(mask) = self
                    .entries
                    .get(&input.key)
                    .filter(|m| input.matches(&m.sources))
                else {
                    break;
                };
                masks.push(mask.attachment.clone());
            }
        }
        let all_cached = masks.len() == inputs.len();
        if all_cached && self.entries.len() == inputs.len() {
            return masks;
        }
        // A subset can keep the old pages. Drop unused entries below.
        masks.clear();
        let slots = if jobs.use_atlas && !all_cached {
            self.repack(jobs, limit, &size, &allocate)
        } else {
            Vec::new()
        };
        let mut previous = (!self.entries.is_empty()).then(|| std::mem::take(&mut self.entries));
        self.entries.reserve(inputs.len());
        for (index, (&job, input)) in jobs.jobs.iter().zip(inputs).enumerate() {
            let old = previous.as_mut().and_then(|map| map.remove(&input.key));
            let mask = match old {
                Some(mask) if input.matches(&mask.sources) => mask,
                old => {
                    let (texture, page, x, y) = if let Some(&(page, x, y)) = slots.get(index) {
                        (self.pages[page].clone(), Some(page), x, y)
                    } else {
                        let [w, h] = job.extent();
                        let texture = old
                            .map(|m| m.attachment.texture)
                            .filter(|t| size(t) == (w, h))
                            .unwrap_or_else(|| allocate((w, h)));
                        (texture, None, 0, 0)
                    };
                    let size = size(&texture);
                    redraw(MaskRedraw {
                        job,
                        sources: &input.stamps,
                        texture: &texture,
                        size,
                        page,
                        origin: (x, y),
                    });
                    CachedMask {
                        attachment: MaskAttachment {
                            texture,
                            region: job.region(x, y, size),
                        },
                        sources: input.stamps,
                    }
                }
            };
            masks.push(mask.attachment.clone());
            self.entries.insert(input.key, mask);
        }
        masks
    }

    fn repack(
        &mut self,
        jobs: &MaskJobs,
        limit: u32,
        size: impl Fn(&P) -> (u32, u32),
        allocate: impl Fn((u32, u32)) -> P,
    ) -> Vec<(usize, u32, u32)> {
        let Some(atlas) = jobs.pack_atlas(limit) else {
            // Keep matching standalone allocations on repeated budget fallback.
            if !self.pages.is_empty() {
                self.clear();
            }
            return Vec::new();
        };
        self.entries.clear();
        self.pages.truncate(atlas.sizes.len());
        for (index, extent) in atlas.sizes.into_iter().enumerate() {
            if let Some(page) = self.pages.get_mut(index) {
                if size(page) != extent {
                    *page = allocate(extent);
                }
            } else {
                self.pages.push(allocate(extent));
            }
        }
        atlas.slots
    }
}
