use super::{Canvas, Point};
use crate::overlay_bones::OverlayBone;
use crate::{ObservationError, RenderRequest, ViewMapping};
use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache};
use std::collections::HashMap;
use zipzi_contract::observation::BoneOverlay;

mod icons;

pub(crate) struct BoneFonts {
    fonts: FontSystem,
    cache: SwashCache,
}
impl BoneFonts {
    fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
        }
    }

    fn label(
        &mut self,
        canvas: &mut Canvas<'_>,
        at: Point,
        name: &str,
        anchor_gap: i32,
    ) -> Result<(), ObservationError> {
        if canvas.labels.placed >= 256
            || name.is_empty()
            || name.len() > 512
            || at.0 < 0.
            || at.1 < 0.
            || at.0 >= canvas.width as f64
            || at.1 >= canvas.height as f64
        {
            return Ok(());
        }
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(14., 19.));
        let mut text = buffer.borrow_with(&mut self.fonts);
        text.set_text(name, &Attrs::new(), Shaping::Advanced, None);
        let width = text.layout_runs().next().map_or(0., |r| r.line_w).ceil() as i32;
        if width == 0 || width > canvas.width {
            return Ok(());
        }
        let Some(rect) = canvas.labels.place(
            (at.0 as i32, at.1 as i32),
            width + 6,
            21,
            canvas.width,
            canvas.height,
            anchor_gap,
            2,
            256,
        ) else {
            return Ok(());
        };
        canvas.spend((rect.w * rect.h) as usize)?;
        for y in 0..rect.h {
            for x in 0..rect.w {
                canvas.pixel(rect.x + x, rect.y + y, [18, 24, 32, 236]);
            }
        }
        text.draw(
            &mut self.cache,
            Color::rgb(255, 255, 255),
            |x, y, w, h, c| {
                for row in y.max(0)..(y + h as i32).min(19) {
                    for col in x.max(0)..(x + w as i32).min(width) {
                        canvas.pixel(
                            rect.x + 3 + col,
                            rect.y + 1 + row,
                            [c.r(), c.g(), c.b(), c.a()],
                        );
                    }
                }
            },
        );
        Ok(())
    }
}

fn opacity(mut color: [u8; 4], alpha: f64) -> [u8; 4] {
    color[3] = (f64::from(color[3]) * alpha.clamp(0., 1.)).round() as u8;
    color
}

fn outline(color: [u8; 4]) -> [u8; 4] {
    // Keep authored black and navy controls readable on dark or transparent artwork.
    let [r, g, b, a] = color;
    let luma = (54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b)) / 256;
    let gray = if luma < 52 { 210 } else { 24 };
    opacity([gray, gray, gray, a], 0.82)
}

/// Geometry in the original observation PNG's top-left pixel coordinates.
#[derive(Clone, Debug, serde::Serialize)]
pub struct BonePickTarget {
    pub bone_id: String,
    pub parent_id: Option<zipzi_core::SpaceParentId>,
    pub name: String,
    pub root: [f64; 2],
    pub tip: [f64; 2],
    pub handle_radius: f64,
    /// Clipped centerline interval, shoulder station and maximum half width.
    pub shaft: Option<[f64; 4]>,
}

struct ScreenBone<'a> {
    record: &'a OverlayBone<'a>,
    root: Point,
    tip: Point,
    color: [u8; 4],
    half_width: f64,
    joint_radius: f64,
    glyph: Option<&'static tiny_skia::Path>,
    glyph_scale: f64,
    tip_trim: f64,
}

impl ScreenBone<'_> {
    fn shoulder(&self, length: f64) -> f64 {
        (self.seat() + self.half_width * 0.6).min(length * 0.8)
    }

    fn pick_target(&self) -> BonePickTarget {
        let pose = &self.record.pose;
        let length = (self.tip.0 - self.root.0).hypot(self.tip.1 - self.root.1);
        let end = length - self.tip_trim;
        let handle_radius = self.glyph.map_or(self.joint_radius + 1., |glyph| {
            let bounds = glyph.bounds();
            let x = bounds.left().abs().max(bounds.right().abs());
            let y = bounds.top().abs().max(bounds.bottom().abs());
            (f64::from(x.hypot(y)) + 0.625) * self.glyph_scale + 0.5
        });
        BonePickTarget {
            bone_id: pose.bone_id.into(),
            parent_id: pose.parent_id.cloned(),
            name: pose.name.into(),
            root: [self.root.0, self.root.1],
            tip: [self.tip.0, self.tip.1],
            handle_radius,
            shaft: (end > self.seat())
                .then(|| [self.seat(), end, self.shoulder(length), self.half_width]),
        }
    }

    fn seat(&self) -> f64 {
        if self.glyph.is_some() {
            4. * self.glyph_scale
        } else {
            self.joint_radius
        }
    }
}

/// Walk the long axis so a bone crossing a small ROI has bounded raster cost.
fn shaft(canvas: &mut Canvas<'_>, bone: &ScreenBone<'_>) -> Result<(), ObservationError> {
    let (root, tip) = (bone.root, bone.tip);
    let transpose = (tip.1 - root.1).abs() > (tip.0 - root.0).abs();
    let orient = |p: Point| if transpose { (p.1, p.0) } else { p };
    let (a, b) = (orient(root), orient(tip));
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy);
    let seat = bone.seat();
    if length <= seat + bone.tip_trim {
        return Ok(());
    }
    let (width, height) = if transpose {
        (canvas.height, canvas.width)
    } else {
        (canvas.width, canvas.height)
    };
    let widest = bone.half_width;
    let rim = 0.70;
    let fill = opacity(bone.color, 0.72);
    let edge = outline(bone.color);
    let extent = (widest + rim + 1.) * length / dx.abs();
    let start = (a.0.min(b.0) - extent).floor().clamp(0., width as f64) as i32;
    let end = (a.0.max(b.0) + extent).ceil().clamp(0., width as f64) as i32;
    let shoulder = bone.shoulder(length);
    for x in start..end {
        let mid = a.1 + (x as f64 - a.0) * dy / dx;
        let y0 = (mid - extent).floor().clamp(0., height as f64) as i32;
        let y1 = (mid + extent).ceil().clamp(0., height as f64) as i32;
        canvas.spend((y1 - y0) as usize + 1)?;
        for y in y0..y1 {
            let (u, v) = (x as f64 - a.0, y as f64 - a.1);
            let along = (u * dx + v * dy) / length;
            if along < seat || along > length - bone.tip_trim {
                continue;
            }
            if !bone.record.pose.active && (along / 4.) as u64 % 2 == 1 {
                continue;
            }
            let taper = if along < shoulder {
                along / shoulder
            } else {
                (length - along) / (length - shoulder)
            };
            let radius = widest * taper;
            let across = (v * dx - u * dy).abs() / length;
            let coverage = (radius + rim + 0.5 - across).clamp(0., 1.);
            if coverage > 0. {
                let (px, py) = if transpose { (y, x) } else { (x, y) };
                let inside = (radius + 0.5 - across).clamp(0., 1.);
                canvas.pixel(px, py, opacity(edge, coverage - inside));
                canvas.pixel(px, py, opacity(fill, inside));
            }
        }
    }
    Ok(())
}

pub(crate) fn draw_bones(
    rgba: &mut [u8],
    request: &RenderRequest,
    view: ViewMapping,
    bones: &[OverlayBone<'_>],
    overlay: &BoneOverlay,
    fonts: &mut Option<BoneFonts>,
) -> Result<Option<Vec<BonePickTarget>>, ObservationError> {
    let mut canvas = Canvas {
        rgba,
        width: request.width as i32,
        height: request.height as i32,
        remaining: 64_000_000,
        labels: Default::default(),
    };
    let project = |[x, y]: [f64; 2]| {
        (
            x * f64::from(view.scale) + f64::from(view.offset.0),
            -y * f64::from(view.scale) + f64::from(view.offset.1),
        )
    };
    let short_side = f64::from(canvas.width.min(canvas.height));
    let unit = (0.55 + short_side / 1250.).min(2.25);
    // Keep the overview readable at small output sizes. As the ROI tightens,
    // model-space handles grow with it, up to a fraction of the viewport.
    let zoom = f64::from(view.scale).min(short_side / 110.);
    let handle_unit = (1.1 * unit).hypot(0.95 * zoom);
    let mut visible = Vec::new();
    for record in bones {
        let b = &record.pose;
        let mut color = record.rgba.to_be_bytes();
        if (b.hidden && !overlay.include_hidden)
            || (!b.active && !overlay.include_inactive)
            || record.size <= 0.
            || color[3] == 0
        {
            continue;
        }
        if !b.active {
            color[..3].fill(176);
        }
        let root = project(b.world.origin);
        let tip = project(b.tip);
        let length = (tip.0 - root.0).hypot(tip.1 - root.1);
        let authored_size = f64::from(record.size);
        // A short projected bone should still point toward its tip in a thumbnail.
        let width = (1.8 * handle_unit + (0.035 * length).min(2. * handle_unit)).min(0.20 * length);
        let radius = 1.55 * handle_unit + (0.012 * length).min(0.85 * handle_unit);
        // Leave a visible span between neighboring pivots on short facial bones.
        let joint_radius = (radius * authored_size)
            .min((0.24 * length).max(1.3 * unit))
            .min(10. * unit);
        let glyph = icons::get(record.icon)
            .or_else(|| (length == 0.).then(|| icons::get("cross")).flatten());
        visible.push(ScreenBone {
            record,
            root,
            tip,
            color,
            half_width: (width * authored_size).min(12. * unit),
            joint_radius,
            glyph,
            glyph_scale: (handle_unit * authored_size).min(7. * unit),
            tip_trim: 0.,
        });
    }
    let indices: HashMap<_, _> = visible
        .iter()
        .enumerate()
        .map(|(i, b)| (b.record.pose.bone_id, i))
        .collect();
    for i in 0..visible.len() {
        let child = &visible[i];
        let Some(parent) = child
            .record
            .pose
            .parent_id
            .and_then(zipzi_core::SpaceParentId::bone_id)
            .and_then(|id| indices.get(id))
            .copied()
        else {
            continue;
        };
        let tip = visible[parent].tip;
        if (child.root.0 - tip.0).hypot(child.root.1 - tip.1) <= 0.5 {
            visible[parent].tip_trim = visible[parent].tip_trim.max(child.seat());
        }
    }
    for bone in &visible {
        shaft(&mut canvas, bone)?;
    }
    for bone in &visible {
        let p = bone.root;
        let color = bone.color;
        if let Some(glyph) = bone.glyph {
            let pose = &bone.record.pose;
            let [mut x, mut y] = pose.world.x_axis;
            if pose.local_before_constraints.scale_x < 0. {
                x = -x;
                y = -y;
            }
            if x == 0. && y == 0. {
                [y, x] = [-pose.world.y_axis[0], pose.world.y_axis[1]];
            }
            let angle = (-y).atan2(x) - f64::from(bone.record.rotation).to_radians();
            icons::draw(&mut canvas, glyph, p, angle, bone.glyph_scale, color)?;
        } else {
            let r = bone.joint_radius;
            let edge = outline(color);
            canvas.disc(p, r + 1., |_, _, d| {
                if d > r {
                    opacity(edge, 1. - (d - r))
                } else {
                    opacity(color, ((0.35 * r).clamp(1.2, 2.5) - (r - d)).clamp(0., 1.))
                }
            })?;
        }
        let bone = &bone.record.pose;
        if overlay.axes {
            for (axis, ink) in [
                (bone.world.x_axis, [255, 45, 50, 255]),
                (bone.world.y_axis, [70, 245, 100, 255]),
            ] {
                let len = axis[0].hypot(axis[1]);
                if len > 0. {
                    let (dx, dy) = (axis[0] / len, -axis[1] / len);
                    let steps = (18. * unit).ceil() as i32;
                    for (radius, color) in [
                        (1.6 * unit, outline(color)),
                        (0.85 * unit, [ink[0], ink[1], ink[2], color[3]]),
                    ] {
                        for step in 0..=steps {
                            let center = (p.0 + dx * f64::from(step), p.1 + dy * f64::from(step));
                            canvas.disc(center, radius, |_, _, _| color)?;
                        }
                    }
                }
            }
        }
    }
    if overlay.labels {
        for bone in &visible {
            fonts.get_or_insert_with(BoneFonts::new).label(
                &mut canvas,
                bone.root,
                bone.record.pose.name,
                (if overlay.axes {
                    22. * unit
                } else {
                    bone.seat() + 4.
                })
                .ceil() as i32,
            )?;
        }
    }
    Ok(overlay
        .pickable
        .then(|| visible.iter().map(ScreenBone::pick_target).collect()))
}
