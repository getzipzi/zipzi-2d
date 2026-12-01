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
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(12., 16.));
        let mut text = buffer.borrow_with(&mut self.fonts);
        text.set_text(name, &Attrs::new(), Shaping::Advanced, None);
        let width = text.layout_runs().next().map_or(0., |r| r.line_w).ceil() as i32;
        if width == 0 || width > canvas.width {
            return Ok(());
        }
        let Some(rect) = canvas.labels.place(
            (at.0 as i32, at.1 as i32),
            width + 4,
            18,
            canvas.width,
            canvas.height,
            2,
            256,
        ) else {
            return Ok(());
        };
        canvas.spend((rect.w * rect.h) as usize)?;
        for y in 0..rect.h {
            for x in 0..rect.w {
                canvas.pixel(rect.x + x, rect.y + y, [0, 0, 0, 190]);
            }
        }
        text.draw(
            &mut self.cache,
            Color::rgb(255, 255, 255),
            |x, y, w, h, c| {
                for row in y.max(0)..(y + h as i32).min(16) {
                    for col in x.max(0)..(x + w as i32).min(width) {
                        canvas.pixel(
                            rect.x + 2 + col,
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
    for bone in visible() {
        let p = project(bone.world.origin);
        let tip = project(bone.tip);
        let color = if bone.active {
            [255, 186, 55, 255]
        } else {
            [176, 176, 176, 255]
        };
        canvas.stroke(p, tip, color, !bone.active)?;
        for joint in [p, tip] {
            canvas.line((joint.0 - 2., joint.1), (joint.0 + 2., joint.1), color)?;
            canvas.line((joint.0, joint.1 - 2.), (joint.0, joint.1 + 2.), color)?;
        }
        if overlay.axes {
            for (axis, ink) in [
                (bone.world.x_axis, [255, 45, 50, 255]),
                (bone.world.y_axis, [70, 245, 100, 255]),
            ] {
                let len = axis[0].hypot(axis[1]);
                if len > 0. {
                    canvas.line(p, (p.0 + axis[0] / len * 9., p.1 - axis[1] / len * 9.), ink)?;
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
            )?;
        }
    }
    Ok(())
}
