//! CPU planning for target crops and command-local reusable color textures.
use crate::{
    surface_layout_bounds, Affine2, Bounds2, ScenePlan, TargetId, TargetItem, ViewportConfig,
};
use zipzi_contract::model::{Status, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct SurfaceLayout {
    pub size: (u32, u32),
    pub transform: Affine2,
    pub screen_origin: Vec2,
}

impl SurfaceLayout {
    pub(crate) fn unit_to_pixels(self) -> Affine2 {
        Affine2 {
            a: Vec2::new(self.size.0 as f32, 0.),
            b: Vec2::new(0., self.size.1 as f32),
            origin: Vec2::default(),
        }
    }

    /// The child and parent use the same screen pixel grid, even with different crops.
    pub fn composite_view(self, parent: Self) -> Affine2 {
        Affine2 {
            origin: Vec2::new(
                self.screen_origin.x - parent.screen_origin.x,
                self.screen_origin.y - parent.screen_origin.y,
            ),
            ..self.unit_to_pixels()
        }
    }

    pub fn composite_mask_view(self) -> Result<Affine2, Status> {
        Ok(crate::gpu::compose_affine(
            crate::gpu::inverse_affine(self.transform)?,
            self.unit_to_pixels(),
        ))
    }
}

pub struct ColorLayout {
    pub surfaces: Vec<SurfaceLayout>,
    /// Additional color storage including any private main surface.
    pub bytes: u64,
}

impl ColorLayout {
    /// The host output remains live even when a private main surface is used.
    pub fn bytes_with_output(&self) -> u64 {
        let (w, h) = self.surfaces[TargetId::MAIN.0].size;
        self.bytes
            .saturating_add(u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4))
    }
}

#[derive(Default)]
pub struct ColorPool {
    sizes: Vec<(u32, u32)>,
    free: Vec<usize>,
}

impl ColorPool {
    pub fn acquire(&mut self, size: (u32, u32)) -> usize {
        if let Some(index) = self.free.iter().position(|&slot| self.sizes[slot] == size) {
            return self.free.swap_remove(index);
        }
        self.sizes.push(size);
        self.sizes.len() - 1
    }

    pub fn release(&mut self, slot: usize) {
        self.free.push(slot);
    }

    pub fn into_sizes(self) -> Vec<(u32, u32)> {
        self.sizes
    }

    fn bytes(&self) -> u64 {
        self.sizes.iter().fold(0u64, |bytes, &(width, height)| {
            bytes.saturating_add(
                u64::from(width)
                    .saturating_mul(u64::from(height))
                    .saturating_mul(4),
            )
        })
    }
}

pub fn item_reads_destination(scene: &ScenePlan, item: TargetItem) -> bool {
    match item {
        TargetItem::Draw(id) => {
            scene.meshes()[id.0].reads_destination && scene.meshes()[id.0].draws_color
        }
        TargetItem::Composite(id) => {
            let target = &scene.targets()[id.0];
            target.active && target.reads_destination
        }
    }
}

/// Choose the smaller of per-target crops and a shared crop for the color pool.
/// A main presentation texture, when required, stays live throughout traversal.
pub fn color_layout(
    scene: &ScenePlan,
    view: ViewportConfig,
    main_size: (u32, u32),
    allocate_main: bool,
    force_global: bool,
    reads_destination: impl Fn(TargetItem) -> bool,
) -> Result<ColorLayout, Status> {
    let main = SurfaceLayout {
        size: main_size,
        transform: view.transform,
        screen_origin: Vec2::default(),
    };
    let crop = |bounds: Bounds2| -> Result<SurfaceLayout, Status> {
        let (size, transform) = surface_layout_bounds(bounds, view.transform, view.target_extent)?;
        Ok(SurfaceLayout {
            size: (size.width as u32, size.height as u32),
            transform,
            screen_origin: Vec2::new(
                view.transform.origin.x - transform.origin.x,
                view.transform.origin.y - transform.origin.y,
            ),
        })
    };
    let mut surfaces = vec![main; scene.targets().len()];
    for (layout, target) in surfaces.iter_mut().zip(scene.targets()).skip(1) {
        if target.active {
            *layout = crop(target.bounds)?;
        }
    }
    let measure = |surfaces: &[SurfaceLayout]| {
        color_slots(
            scene,
            surfaces,
            allocate_main,
            &reads_destination,
            |_, _, _, _| {},
        )
        .bytes()
    };
    let bytes = measure(&surfaces);
    if scene.active_target_count() == 0 {
        return Ok(ColorLayout { surfaces, bytes });
    }
    let mut shared = vec![crop(scene.effective_bounds())?; surfaces.len()];
    shared[0] = main;
    let shared_bytes = measure(&shared);
    Ok(if force_global || shared_bytes < bytes {
        ColorLayout {
            surfaces: shared,
            bytes: shared_bytes,
        }
    } else {
        ColorLayout { surfaces, bytes }
    })
}

/// Preflight and encoding follow exactly the same slot lifetimes. The callback
/// receives each item in execution order, with any child and snapshot still live.
fn color_slots(
    scene: &ScenePlan,
    layout: &[SurfaceLayout],
    allocate_main: bool,
    reads_destination: &impl Fn(TargetItem) -> bool,
    mut emit: impl FnMut(TargetId, TargetItem, Option<usize>, Option<usize>),
) -> ColorPool {
    let mut pool = ColorPool::default();
    if allocate_main {
        pool.acquire(layout[TargetId::MAIN.0].size);
    }
    let mut stack = vec![(TargetId::MAIN, 0, None)];
    while let Some((id, next, slot)) = stack.last_mut() {
        let (target, item, child_slot) = match scene.targets()[id.0].items.get(*next).copied() {
            Some(item) => {
                *next += 1;
                if let TargetItem::Composite(child) = item {
                    if scene.targets()[child.0].active {
                        let slot = pool.acquire(layout[child.0].size);
                        stack.push((child, 0, Some(slot)));
                    }
                    continue;
                }
                (*id, item, None)
            }
            None => {
                let (child, slot) = (*id, *slot);
                stack.pop();
                let Some(&(parent, _, _)) = stack.last() else {
                    break;
                };
                (parent, TargetItem::Composite(child), slot)
            }
        };
        let snapshot = reads_destination(item).then(|| pool.acquire(layout[target.0].size));
        emit(target, item, child_slot, snapshot);
        if let Some(slot) = snapshot {
            pool.release(slot);
        }
        if let Some(slot) = child_slot {
            pool.release(slot);
        }
    }
    pool
}

/// Consecutive draws to one target. Clear the target before the optional
/// snapshot. Only the first draw in the batch reads that snapshot.
#[derive(Debug)]
pub struct ColorPass {
    pub target: TargetId,
    pub clear: bool,
    pub snapshot: Option<usize>,
    range: std::ops::Range<usize>,
}

#[derive(Clone, Copy, Default)]
struct TargetState {
    filter: crate::CompositeFilter,
    slot: Option<usize>,
    started: bool,
    sampled: bool,
}

/// Slots are reusable within one encoding. A backend must finish all pending
/// reads before starting the next pass, which may write a previously sampled slot.
pub struct ColorPlan {
    pub layout: ColorLayout,
    pub sizes: Vec<(u32, u32)>,
    pub destination_targets: usize,
    targets: Vec<TargetState>,
    passes: Vec<ColorPass>,
    items: Vec<TargetItem>,
}

impl ColorPlan {
    pub fn new(
        scene: &ScenePlan,
        view: ViewportConfig,
        size: (u32, u32),
        allocate_main: bool,
        force_global: bool,
    ) -> Result<Self, Status> {
        if scene.targets().is_empty() {
            return Err(Status::error(
                "MISSING_MODEL",
                "Submit a scene before planning color passes.",
            ));
        }
        let reads = |item| item_reads_destination(scene, item);
        let layout = color_layout(scene, view, size, allocate_main, force_global, reads)?;
        let mut passes = Vec::<ColorPass>::new();
        let mut items = Vec::with_capacity(scene.meshes().len());
        let mut targets = vec![TargetState::default(); scene.targets().len()];
        // A private main attachment is always acquired first and remains live.
        targets[TargetId::MAIN.0].slot = allocate_main.then_some(0);
        let pool = color_slots(
            scene,
            &layout.surfaces,
            allocate_main,
            &reads,
            |target, item, child_slot, snapshot| {
                match item {
                    TargetItem::Draw(id) if !scene.meshes()[id.0].draws_color => return,
                    TargetItem::Composite(child) => targets[child.0].slot = child_slot,
                    _ => {}
                }
                if snapshot.is_some() || passes.last().is_none_or(|p| p.target != target) {
                    let state = &mut targets[target.0];
                    state.sampled |= snapshot.is_some();
                    passes.push(ColorPass {
                        target,
                        clear: !state.started,
                        snapshot,
                        range: items.len()..items.len(),
                    });
                    state.started = true;
                }
                items.push(item);
                passes.last_mut().unwrap().range.end = items.len();
            },
        );
        if passes.is_empty() {
            // Empty and fully hidden models must still erase the output.
            passes.push(ColorPass {
                target: TargetId::MAIN,
                clear: true,
                snapshot: None,
                range: 0..0,
            });
        }
        debug_assert_eq!(pool.bytes(), layout.bytes);
        Ok(Self {
            layout,
            sizes: pool.into_sizes(),
            destination_targets: targets.iter().filter(|s| s.sampled).count(),
            targets,
            passes,
            items,
        })
    }

    pub fn with_filters(mut self, filters: &[crate::CompositeFilter]) -> Self {
        for (target, filter) in self.targets.iter_mut().skip(1).zip(filters) {
            target.filter = *filter;
        }
        self
    }

    pub(crate) fn filter(&self, target: TargetId) -> crate::CompositeFilter {
        self.targets[target.0].filter
    }

    /// The only active target without a slot is a directly rendered host output.
    pub fn slot(&self, target: TargetId) -> Option<usize> {
        self.targets[target.0].slot
    }

    pub fn passes(&self) -> impl Iterator<Item = (&ColorPass, &[TargetItem])> {
        self.passes
            .iter()
            .map(|pass| (pass, &self.items[pass.range.clone()]))
    }
}
