use super::{Canvas, Point};
use crate::{ObservationError, RenderRequest, ViewMapping};
use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache};
use zipzi_contract::observation::BoneOverlay;
use zipzi_sdk::observed_bones::ObservedBone;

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

const OUTLINE: [u8; 4] = [34, 28, 38, 255];

/// Walk the long axis so a bone crossing a small ROI has bounded raster cost.
fn shaft(
    canvas: &mut Canvas<'_>,
    root: Point,
    tip: Point,
    unit: f64,
    color: [u8; 4],
    dashed: bool,
) -> Result<(), ObservationError> {
    let transpose = (tip.1 - root.1).abs() > (tip.0 - root.0).abs();
    let orient = |p: Point| if transpose { (p.1, p.0) } else { p };
    let (a, b) = (orient(root), orient(tip));
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy);
    if length < 1. {
        return Ok(());
    }
    let (width, height) = if transpose {
        (canvas.height, canvas.width)
    } else {
        (canvas.width, canvas.height)
    };
    let widest = (length * 0.11).clamp(2.4 * unit, 9. * unit);
    let rim = 1.5 * unit;
    let extent = (widest + rim + 1.) * length / dx.abs();
    let start = (a.0.min(b.0) - extent).floor().clamp(0., width as f64) as i32;
    let end = (a.0.max(b.0) + extent).ceil().clamp(0., width as f64) as i32;
    let shoulder = (length * 0.18).min(16. * unit);
    for x in start..end {
        let mid = a.1 + (x as f64 - a.0) * dy / dx;
        let y0 = (mid - extent).floor().clamp(0., height as f64) as i32;
        let y1 = (mid + extent).ceil().clamp(0., height as f64) as i32;
        canvas.spend((y1 - y0) as usize + 1)?;
        for y in y0..y1 {
            let (u, v) = (x as f64 - a.0, y as f64 - a.1);
            let along = (u * dx + v * dy) / length;
            if along < 0. || along > length {
                continue;
            }
            let taper = if along < shoulder {
                along / shoulder
            } else {
                (length - along) / (length - shoulder)
            };
            let radius = 1.1 * unit + (widest - 1.1 * unit) * taper;
            let across = (v * dx - u * dy).abs() / length;
            if across > radius + rim || (dashed && (along / (6. * unit)) as u64 % 2 != 0) {
                continue;
            }
            let (px, py) = if transpose { (y, x) } else { (x, y) };
            canvas.pixel(px, py, if across <= radius { color } else { OUTLINE });
        }
    }
    Ok(())
}

pub(crate) fn draw_bones(
    rgba: &mut [u8],
    request: &RenderRequest,
    view: ViewMapping,
    bones: &[ObservedBone<'_>],
    overlay: &BoneOverlay,
    fonts: &mut Option<BoneFonts>,
) -> Result<(), ObservationError> {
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
    let visible = || {
        bones.iter().filter(|b| {
            (!b.hidden || overlay.include_hidden) && (b.active || overlay.include_inactive)
        })
    };
    let unit = (canvas.width.min(canvas.height) as f64 / 480.).clamp(0.8, 1.8);
    for bone in visible() {
        let p = project(bone.world.origin);
        let tip = project(bone.tip);
        let color = if bone.active {
            [255, 186, 55, 255]
        } else {
            [176, 176, 176, 255]
        };
        shaft(&mut canvas, p, tip, unit, color, !bone.active)?;
        for (joint, radius) in [(tip, 3.2 * unit), (p, 5.2 * unit)] {
            canvas.disc(joint, radius + 1.5 * unit, |_, _, distance| {
                if distance <= radius {
                    color
                } else {
                    OUTLINE
                }
            })?;
        }
        if overlay.axes {
            for (axis, ink) in [
                (bone.world.x_axis, [255, 45, 50, 255]),
                (bone.world.y_axis, [70, 245, 100, 255]),
            ] {
                let len = axis[0].hypot(axis[1]);
                if len > 0. {
                    let (dx, dy) = (axis[0] / len, -axis[1] / len);
                    let steps = (18. * unit).ceil() as i32;
                    for (radius, color) in [(2.4 * unit, OUTLINE), (1.4 * unit, ink)] {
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
        for bone in visible() {
            fonts.get_or_insert_with(BoneFonts::new).label(
                &mut canvas,
                project(bone.world.origin),
                bone.name,
                ((if overlay.axes { 22. } else { 9. }) * unit).ceil() as i32,
            )?;
        }
    }
    Ok(())
}
