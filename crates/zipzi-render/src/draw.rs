//! Resolve appearance and sampling once per draw. Each backend packs these
//! values into its shader's existing constant layout.
use crate::{
    gpu::{MaskLayout, EMPTY_MASK_LAYOUT},
    mask_jobs::{MaskJobs, MaskSourceStamp},
    Affine2, ColorLayout, ColorPass, SurfaceLayout, TargetItem,
};
use zipzi_contract::{
    evaluation::Drawable,
    model::{BlendMode, Status},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawBlend {
    Legacy(BlendMode),
    Extended { color: u32, alpha: u32 },
}

impl DrawBlend {
    fn extended(raw: u32) -> Self {
        let [color, alpha] = split_modes(raw);
        Self::Extended { color, alpha }
    }

    #[inline]
    pub(crate) fn mesh(d: &Drawable) -> Self {
        // An explicit raw zero still samples the destination.
        Self::from_modes(d.blend_mode, d.raw_blend_mode)
    }
    pub(crate) fn from_modes(mode: BlendMode, raw: Option<u32>) -> Self {
        raw.map_or(Self::Legacy(mode), Self::extended)
    }

    pub(crate) fn group(raw: u32) -> Self {
        if raw == 0 {
            Self::Legacy(BlendMode::Normal)
        } else {
            Self::extended(raw)
        }
    }

    pub fn reads_destination(self) -> bool {
        matches!(self, Self::Extended { .. })
    }

    /// Shader selector for fixed-function blending. Extended draws use separate modes.
    pub fn legacy_code(self) -> u32 {
        match self {
            Self::Legacy(BlendMode::Additive) => 1,
            Self::Legacy(BlendMode::Multiplicative) => 2,
            Self::Legacy(BlendMode::Normal) | Self::Extended { .. } => 0,
        }
    }

    pub fn raw_modes(self) -> [u32; 2] {
        match self {
            Self::Extended { color, alpha } => [color, alpha],
            Self::Legacy(_) => [0; 2],
        }
    }
}

fn split_modes(raw: u32) -> [u32; 2] {
    [raw & 0xff, (raw >> 8) & 0xff]
}

pub(crate) fn valid_blend_mode(raw: u32) -> bool {
    let [color, alpha] = split_modes(raw);
    raw >> 16 == 0 && color <= 17 && alpha <= 4
}

/// Raster state for pipelines that project to clip space on the CPU.
/// Use the actual projected rows, including the Y flip and their rounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceMode {
    DoubleSided = 0,
    CullBackCcw = 1,
    CullBackCw = 2,
}

impl FaceMode {
    pub fn from_clip_rows(double_sided: bool, x: [f32; 4], y: [f32; 4]) -> Self {
        if double_sided {
            Self::DoubleSided
        } else if x[0] * y[1] - x[1] * y[0] < 0. {
            Self::CullBackCw
        } else {
            Self::CullBackCcw
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DrawMask {
    pub slot: usize,
    pub inverted: bool,
    pub view: Affine2,
    pub layout: MaskLayout,
}

impl DrawMask {
    fn new(masks: &MaskJobs, slot: usize, inverted: bool, view: Affine2) -> Self {
        Self {
            slot,
            inverted,
            view,
            layout: masks.jobs[slot].layout.unwrap_or(EMPTY_MASK_LAYOUT),
        }
    }

    /// Rows mapping vertices to unit mask UVs before atlas placement.
    pub fn uv_rows(&self) -> [[f32; 3]; 2] {
        let origin = self.layout.origin;
        let w = self.layout.logical_size.x.max(f32::EPSILON);
        let h = self.layout.logical_size.y.max(f32::EPSILON);
        [
            [
                self.view.a.x / w,
                self.view.b.x / w,
                (self.view.origin.x - origin.x) / w,
            ],
            [
                self.view.a.y / h,
                self.view.b.y / h,
                (self.view.origin.y - origin.y) / h,
            ],
        ]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DrawParams {
    pub size: (u32, u32),
    pub view: Affine2,
    pub multiply_color: [f32; 4],
    pub screen_color: [f32; 4],
    pub dark_color: [f32; 4],
    pub opacity: f32,
    pub blend: DrawBlend,
    pub composite: bool,
    pub filter: crate::CompositeFilter,
    pub mask: Option<DrawMask>,
    pub repeat: bool,
    pub double_sided: bool,
}

impl DrawParams {
    fn plain(size: (u32, u32), view: Affine2) -> Self {
        Self {
            size,
            view,
            multiply_color: [1.; 4],
            screen_color: [0.; 4],
            dark_color: [0.; 4],
            opacity: 1.,
            blend: DrawBlend::Legacy(BlendMode::Normal),
            composite: false,
            filter: crate::CompositeFilter::Normal,
            mask: None,
            repeat: false,
            double_sided: true,
        }
    }

    pub fn present(main: SurfaceLayout) -> Self {
        Self::plain(main.size, main.unit_to_pixels())
    }

    /// A mask reads raw texture alpha, independent of tint, opacity and visibility.
    pub fn mask_source(
        size: (u32, u32),
        view: Affine2,
        frame: &dyn crate::Materials,
        slot: usize,
        fallback: impl FnOnce(&str) -> bool,
    ) -> Self {
        let d = frame.material(slot);
        Self {
            repeat: d
                .texture_repeat
                .unwrap_or_else(|| fallback(frame.texture(slot))),
            double_sided: d.double_sided,
            ..Self::plain(size, view)
        }
    }

    /// Pixel coordinates to clip space for backends that project on the CPU.
    pub fn clip_rows(&self) -> [[f32; 4]; 2] {
        let view = self.view;
        let w = self.size.0.max(1) as f32;
        let h = self.size.1.max(1) as f32;
        [
            [
                2. * view.a.x / w,
                2. * view.b.x / w,
                0.,
                2. * view.origin.x / w - 1.,
            ],
            [
                -2. * view.a.y / h,
                -2. * view.b.y / h,
                0.,
                1. - 2. * view.origin.y / h,
            ],
        ]
    }
}

impl<T> MaskSourceStamp<T> {
    /// Encode coverage with exactly the addressing and culling used for cache lookup.
    pub fn draw_params(&self, size: (u32, u32), view: Affine2) -> DrawParams {
        DrawParams {
            repeat: self.repeat,
            double_sided: self.double_sided,
            ..DrawParams::plain(size, view)
        }
    }
}

impl ColorPass {
    /// Consume an item of this pass using the frame and plans for the same view.
    #[inline]
    pub fn draw_params(
        &self,
        layout: &ColorLayout,
        frame: &dyn crate::Materials,
        masks: &MaskJobs,
        item: TargetItem,
        fallback: impl FnOnce(&str) -> bool,
    ) -> Result<DrawParams, Status> {
        let parent = layout.surfaces[self.target.0];
        Ok(match item {
            TargetItem::Draw(id) => {
                let d = frame.material(id.0);
                let [r, g, b] = d.dark_color;
                DrawParams {
                    size: parent.size,
                    view: parent.transform,
                    multiply_color: d.multiply_color,
                    screen_color: d.screen_color,
                    dark_color: [r, g, b, 0.],
                    opacity: d.opacity,
                    blend: d.blend,
                    composite: false,
                    filter: crate::CompositeFilter::Normal,
                    mask: masks
                        .mesh(id)
                        .map(|slot| DrawMask::new(masks, slot, d.inverted_mask, Affine2::IDENTITY)),
                    repeat: d
                        .texture_repeat
                        .unwrap_or_else(|| fallback(frame.texture(id.0))),
                    double_sided: d.double_sided,
                }
            }
            TargetItem::Composite(id) => {
                let group = &frame.groups()[id.0 - 1];
                let child = layout.surfaces[id.0];
                let mask = if let Some(slot) = masks.group(id) {
                    Some(DrawMask::new(
                        masks,
                        slot,
                        group.flags & 8 != 0,
                        child.composite_mask_view()?,
                    ))
                } else {
                    None
                };
                DrawParams {
                    multiply_color: group.multiply_color,
                    screen_color: group.screen_color,
                    opacity: group.opacity,
                    blend: DrawBlend::group(group.blend_mode),
                    composite: true,
                    mask,
                    ..DrawParams::plain(parent.size, child.composite_view(parent))
                }
            }
        })
    }
}

/// The child surface is alive until the end of its parent's current batch.
pub enum DrawSource<'a> {
    Mesh(crate::MeshId, &'a str),
    Composite(usize),
}

/// A command-local view of one color pass. T is a borrowed backend target.
pub struct ColorBatch<'a, T> {
    plan: &'a crate::ColorPlan,
    pass: &'a ColorPass,
    items: &'a [TargetItem],
    pub target: T,
    pub snapshot: Option<T>,
    pub clear_before_copy: bool,
    pub clear_on_load: bool,
}

impl crate::ColorPlan {
    /// Finish all reads from one batch before starting the next. A slot can
    /// become a writable attachment immediately after its last read.
    #[inline]
    pub fn batches<'a, T: Copy + 'a>(
        &'a self,
        output: T,
        slot: impl Fn(usize) -> T + Copy + 'a,
    ) -> impl Iterator<Item = ColorBatch<'a, T>> {
        self.passes().map(move |(pass, items)| ColorBatch {
            plan: self,
            pass,
            items,
            target: self.slot(pass.target).map_or(output, slot),
            snapshot: pass.snapshot.map(slot),
            clear_before_copy: pass.clear && pass.snapshot.is_some(),
            clear_on_load: pass.clear && pass.snapshot.is_none(),
        })
    }
}

impl<'a, T: Copy + 'a> ColorBatch<'a, T> {
    pub fn size(&self) -> (u32, u32) {
        self.plan.layout.surfaces[self.pass.target.0].size
    }

    /// Resolve the source and parameters lazily. Only the first item can read
    /// the snapshot, even when legacy draws follow it in the same pass.
    #[inline]
    pub fn draws(
        self,
        frame: &'a dyn crate::Materials,
        masks: &'a MaskJobs,
        repeat: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = Result<(DrawSource<'a>, Option<T>, DrawParams), Status>> + 'a {
        let mut destination = self.snapshot;
        self.items.iter().map(move |&item| {
            let mut params =
                self.pass
                    .draw_params(&self.plan.layout, frame, masks, item, &repeat)?;
            let source = match item {
                TargetItem::Draw(id) => DrawSource::Mesh(id, frame.texture(id.0)),
                TargetItem::Composite(child) => {
                    params.filter = self.plan.filter(child);
                    DrawSource::Composite(
                        self.plan
                            .slot(child)
                            .expect("a composited child has its own color slot"),
                    )
                }
            };
            Ok((source, destination.take(), params))
        })
    }
}
