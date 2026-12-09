//! Model-space output framing over one stationary, independently rendered pose.
use super::*;
use gpui_kit::{base::ElementExt, component::ActiveTheme};
use std::{cell::Cell, rc::Rc};

#[derive(PartialEq)]
pub(super) struct ReferenceKey {
    pub source: QuerySource,
    pub clip: String,
    pub time: f64,
}

pub(super) struct ReferenceArea {
    pub key: ReferenceKey,
    pub roi: [f32; 4],
}

impl ReferenceArea {
    pub fn around(key: ReferenceKey, [x0, y0, x1, y1]: [f32; 4]) -> Self {
        let aspect = REFERENCE_WIDTH as f32 / REFERENCE_HEIGHT as f32;
        // Leave room to grab any corner and move the frame in either axis.
        let width = (x1 - x0).max((y1 - y0) * aspect) * 1.35;
        let height = width / aspect;
        let x = x0 + (x1 - x0 - width) * 0.5;
        let y = y0 + (y1 - y0 - height) * 0.5;
        Self {
            key,
            roi: [x, y, x + width, y + height],
        }
    }
}

#[derive(Clone, Copy)]
enum Grip {
    Body,
    Corner { right: bool, top: bool },
}

#[derive(Clone, Copy)]
struct Drag {
    grip: Grip,
    initial: [f32; 4],
    press: Point<Pixels>,
    units_per_pixel: f32,
}

#[derive(Default)]
pub(super) struct Calibration {
    reference: Option<(ReferenceArea, Arc<RenderImage>)>,
    frame: [f32; 4],
    drag: Option<Drag>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    enabled: bool,
    background: Option<[u8; 3]>,
}

impl EventEmitter<[f32; 4]> for Calibration {}

impl Calibration {
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.reference = None;
        self.drag = None;
        cx.notify();
    }

    pub fn set_frame(
        &mut self,
        key: &ReferenceKey,
        frame: [f32; 4],
        cx: &mut Context<Self>,
    ) -> bool {
        self.frame = frame;
        self.drag = None;
        let reuse = self.reference.as_ref().is_some_and(|(area, _)| {
            let [x0, y0, x1, y1] = area.roi;
            let epsilon = (x1 - x0).max(y1 - y0) * 1e-6;
            area.key == *key
                && frame[0] >= x0 - epsilon
                && frame[1] >= y0 - epsilon
                && frame[2] <= x1 + epsilon
                && frame[3] <= y1 + epsilon
        });
        if !reuse {
            self.reference = None;
        }
        cx.notify();
        reuse
    }

    pub fn set_reference(
        &mut self,
        area: ReferenceArea,
        image: Arc<RenderImage>,
        cx: &mut Context<Self>,
    ) {
        self.reference = Some((area, image));
        cx.notify();
    }

    pub fn set_appearance(
        &mut self,
        enabled: bool,
        background: Option<[u8; 3]>,
        cx: &mut Context<Self>,
    ) {
        if self.enabled != enabled || self.background != background {
            self.background = background;
            self.enabled = enabled;
            if !enabled {
                self.cancel(cx);
            }
            cx.notify();
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.frame = drag.initial;
        cx.notify();
        true
    }

    fn press(&mut self, grip: Grip, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some((area, _)) = &self.reference else {
            return;
        };
        if !self.enabled {
            return;
        }
        self.drag = Some(Drag {
            grip,
            initial: self.frame,
            press: event.position,
            units_per_pixel: (area.roi[2] - area.roi[0]) / f32::from(self.bounds.get().size.width),
        });
        cx.stop_propagation();
        cx.notify();
    }

    fn move_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(drag), Some((area, _))) = (self.drag, &self.reference) else {
            return;
        };
        let [left, bottom, right, top] = area.roi;
        let [x0, y0, x1, y1] = drag.initial;
        let dx = f32::from(position.x - drag.press.x) * drag.units_per_pixel;
        let dy = f32::from(drag.press.y - position.y) * drag.units_per_pixel;
        self.frame = match drag.grip {
            Grip::Body => {
                let x = dx.clamp((left - x0).min(0.), (right - x1).max(0.));
                let y = dy.clamp((bottom - y0).min(0.), (top - y1).max(0.));
                [x0 + x, y0 + y, x1 + x, y1 + y]
            }
            Grip::Corner {
                right: east,
                top: north,
            } => {
                // Project onto the diagonal about the opposite (fixed) corner.
                let w = x1 - x0;
                let h = y1 - y0;
                let (x, sx, mx) = if east {
                    (x0, 1., right - x0)
                } else {
                    (x1, -1., x1 - left)
                };
                let (y, sy, my) = if north {
                    (y0, 1., top - y0)
                } else {
                    (y1, -1., y1 - bottom)
                };
                let limit = (mx / w).min(my / h).max(1.);
                let minimum = (12. * drag.units_per_pixel / w.min(h)).min(1.);
                let scale =
                    (1. + (dx * sx * w + dy * sy * h) / (w * w + h * h)).clamp(minimum, limit);
                let xx = x + sx * w * scale;
                let yy = y + sy * h * scale;
                [x.min(xx), y.min(yy), x.max(xx), y.max(yy)]
            }
        };
        cx.notify();
    }

    fn overlay(&self, area: &ReferenceArea, cx: &Context<Self>) -> Div {
        let [x0, y0, x1, y1] = area.roi;
        let [l, b, r, t] = self.frame;
        let (l, r) = ((l - x0) / (x1 - x0), (r - x0) / (x1 - x0));
        let (t, b) = ((y1 - t) / (y1 - y0), (y1 - b) / (y1 - y0));
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(w.max(0.)))
                .h(relative(h.max(0.)))
        };
        let shade = rgba(0x00000080);
        let outline = rgb(0xf1f1f1);
        div()
            .absolute()
            .inset_0()
            .child(rect(0., 0., 1., t).bg(shade))
            .child(rect(0., b, 1., 1. - b).bg(shade))
            .child(rect(0., t, l, b - t).bg(shade))
            .child(rect(r, t, 1. - r, b - t).bg(shade))
            .child(
                rect(l, t, r - l, b - t)
                    .id("render-frame-body")
                    .test_support()
                    .border_1()
                    .border_color(outline)
                    .when(self.enabled, |el| {
                        el.cursor(if self.drag.is_some() {
                            CursorStyle::ClosedHand
                        } else {
                            CursorStyle::OpenHand
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|cal, e, _, cx| cal.press(Grip::Body, e, cx)),
                        )
                    }),
            )
            .children(
                [
                    (l, t, false, true),
                    (r, t, true, true),
                    (l, b, false, false),
                    (r, b, true, false),
                ]
                .into_iter()
                .enumerate()
                .filter(|_| self.enabled)
                .map(|(i, (x, y, right, top))| {
                    div()
                        .id(("render-frame-corner", i))
                        .test_support()
                        .absolute()
                        .left(relative(x))
                        .top(relative(y))
                        .ml(px(-7.))
                        .mt(px(-7.))
                        .size(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(6.))
                                .bg(outline)
                                .border_1()
                                .border_color(rgb(0x424242)),
                        )
                        .cursor(if right == top {
                            CursorStyle::ResizeUpRightDownLeft
                        } else {
                            CursorStyle::ResizeUpLeftDownRight
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |cal, e, _, cx| {
                                cal.press(Grip::Corner { right, top }, e, cx)
                            }),
                        )
                }),
            )
    }
}

impl Render for Calibration {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bounds = self.bounds.clone();
        let weak = cx.weak_entity();
        div()
            .id("render-calibration")
            .test_support()
            .relative()
            .w_full()
            .aspect_ratio(REFERENCE_WIDTH as f32 / REFERENCE_HEIGHT as f32)
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(compact::rem(compact::RADIUS))
            .bg(cx.theme().muted)
            .when_some(self.background, |el, color| {
                el.bg(crate::theme::rgb8(color))
            })
            .when(self.background.is_none(), |el| {
                el.bg(checkerboard(cx.theme().muted_foreground.opacity(0.25), 6.))
            })
            .on_prepaint(move |rect, _, _| bounds.set(rect))
            .when_some(self.reference.as_ref(), |stage, (area, image)| {
                stage
                    .child(img(image.clone()).absolute().size_full())
                    .child(self.overlay(area, cx))
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moving = weak.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = moving.update(cx, |cal, cx| {
                                    if cal.drag.is_none() {
                                        return;
                                    }
                                    if e.pressed_button == Some(MouseButton::Left) {
                                        cal.move_to(e.position, cx);
                                    } else {
                                        cal.cancel(cx);
                                    }
                                    cx.stop_propagation();
                                });
                            }
                        });
                        let releasing = weak.clone();
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                                let _ = releasing.update(cx, |cal, cx| {
                                    if let Some(drag) = cal.drag {
                                        cal.move_to(e.position, cx);
                                        cal.drag = None;
                                        if cal.frame != drag.initial {
                                            cx.emit(cal.frame);
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}
