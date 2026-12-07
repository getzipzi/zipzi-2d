//! CPU planning for target crops and command-local reusable color textures.
use crate::{
    surface_layout_bounds, Affine2, Bounds2, ScenePlan, TargetId, TargetItem, ViewportConfig,
};
use zipzi_core::{DrawableFrame, Status, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct SurfaceLayout {
    pub size: (u32, u32),
    pub transform: Affine2,
    pub screen_origin: Vec2,
}

pub struct ColorLayout {
    pub surfaces: Vec<SurfaceLayout>,
    pub bytes: u64,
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

pub fn item_reads_destination(scene: &ScenePlan, frame: &DrawableFrame, item: TargetItem) -> bool {
    match item {
        TargetItem::Draw(id) => {
            let drawable = &frame.drawables[id.0];
            scene.meshes()[id.0].reads_destination
                && drawable.visible
                && drawable.opacity > 0.
                && !drawable.indices.is_empty()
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
    let bytes = color_bytes(scene, &surfaces, allocate_main, &reads_destination);
    if scene.active_target_count() == 0 {
        return Ok(ColorLayout { surfaces, bytes });
    }
    let mut shared = vec![crop(scene.effective_bounds())?; surfaces.len()];
    shared[0] = main;
    let shared_bytes = color_bytes(scene, &shared, allocate_main, &reads_destination);
    Ok(if force_global || shared_bytes < bytes {
        ColorLayout {
            surfaces: shared,
            bytes: shared_bytes,
        }
    } else {
        ColorLayout { surfaces, bytes }
    })
}

fn color_bytes(
    scene: &ScenePlan,
    layout: &[SurfaceLayout],
    allocate_main: bool,
    reads_destination: &impl Fn(TargetItem) -> bool,
) -> u64 {
    let mut pool = ColorPool::default();
    if allocate_main {
        pool.acquire(layout[TargetId::MAIN.0].size);
    }
    let mut stack = vec![(TargetId::MAIN, 0, None)];
    while let Some((target, next, slot)) = stack.last_mut() {
        let id = *target;
        match scene.targets()[id.0].items.get(*next).copied() {
            Some(item) => {
                *next += 1;
                if let TargetItem::Composite(child) = item {
                    if scene.targets()[child.0].active {
                        let slot = pool.acquire(layout[child.0].size);
                        stack.push((child, 0, Some(slot)));
                    }
                } else if reads_destination(item) {
                    let snapshot = pool.acquire(layout[id.0].size);
                    pool.release(snapshot);
                }
            }
            None => {
                let slot = *slot;
                stack.pop();
                if let Some(&(parent, _, _)) = stack.last() {
                    if reads_destination(TargetItem::Composite(id)) {
                        let snapshot = pool.acquire(layout[parent.0].size);
                        pool.release(snapshot);
                    }
                    pool.release(slot.expect("each child owns a color slot"));
                }
            }
        }
    }
    pool.bytes()
}
