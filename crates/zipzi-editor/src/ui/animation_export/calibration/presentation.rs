use super::*;
use gpui_kit::{
    assets::IconName,
    base::{Disableable, ElementExt},
    component::{ActiveTheme, Sizable, button::Button, input::Input},
};

fn tool_button(
    id: &'static str,
    icon: IconName,
    name: &'static str,
    hint: &'static str,
    selected: Option<bool>,
) -> Button {
    let button = Button::new(id)
        .icon(icon)
        .accessibility_label(t!(name).into_owned())
        .tooltip(t!(hint).into_owned());
    let button = match selected {
        Some(selected) => compact::toggle(button, selected),
        None => compact::button(button),
    };
    button.flex_shrink_0()
}

impl Calibration {
    fn handle(
        &self,
        id: (&'static str, usize),
        x: f32,
        y: f32,
        grip: Grip,
        cursor: CursorStyle,
        color: Hsla,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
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
                    .size(px(7.))
                    .bg(color)
                    .border_1()
                    .border_color(rgb(0x343434)),
            )
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |cal, e, win, cx| cal.press(grip, e, win, cx)),
            )
    }

    fn overlay(&self, cx: &Context<Self>) -> Div {
        let [x0, y0, x1, y1] = self.viewport;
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
                    .when(self.enabled && self.crop, |el| {
                        el.cursor(if self.drag.is_some() {
                            CursorStyle::ClosedHand
                        } else {
                            CursorStyle::OpenHand
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|cal, e, win, cx| cal.press(Grip::Body, e, win, cx)),
                        )
                    }),
            )
            .when(self.crop && self.enabled, |el| {
                let orange: Hsla = rgb(0xf2a24d).into();
                el.child(rect(l, t, r - l, b - t).border_1().border_color(orange))
                    .children(
                        [
                            (-1, 1),
                            (1, 1),
                            (-1, -1),
                            (1, -1),
                            (-1, 0),
                            (1, 0),
                            (0, 1),
                            (0, -1),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (x, y))| {
                            let hx = if x < 0 {
                                l
                            } else if x > 0 {
                                r
                            } else {
                                (l + r) * 0.5
                            };
                            let hy = if y < 0 {
                                b
                            } else if y > 0 {
                                t
                            } else {
                                (b + t) * 0.5
                            };
                            let cursor = match (x, y) {
                                (0, _) => CursorStyle::ResizeUpDown,
                                (_, 0) => CursorStyle::ResizeLeftRight,
                                _ if x == y => CursorStyle::ResizeUpRightDownLeft,
                                _ => CursorStyle::ResizeUpLeftDownRight,
                            };
                            self.handle(
                                ("render-frame-corner", i),
                                hx,
                                hy,
                                Grip::Crop { x, y },
                                cursor,
                                orange,
                                cx,
                            )
                        }),
                    )
            })
            .when_some(
                self.artwork
                    .filter(|_| self.bounds_density.is_none() && !self.crop),
                |el, [ax, ay, bx, by]| {
                    let (al, ar) = ((ax - x0) / (x1 - x0), (bx - x0) / (x1 - x0));
                    let (at, ab) = ((y1 - by) / (y1 - y0), (y1 - ay) / (y1 - y0));
                    let color = cx.theme().primary;
                    el.child(
                        rect(al, at, ar - al, ab - at)
                            .id("render-artwork")
                            .test_support()
                            .when(self.selected, |el| el.border_1().border_color(color))
                            .when(self.enabled, |el| {
                                el.cursor(CursorStyle::OpenHand).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|cal, e, w, cx| {
                                        cal.press(Grip::MoveArtwork, e, w, cx)
                                    }),
                                )
                            }),
                    )
                    .when(self.selected && self.enabled, |el| {
                        el.children(
                            [
                                (ax, by, bx, ay),
                                (bx, by, ax, ay),
                                (ax, ay, bx, by),
                                (bx, ay, ax, by),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (x, y, ox, oy))| {
                                self.handle(
                                    ("render-artwork-corner", i),
                                    (x - x0) / (x1 - x0),
                                    (y1 - y) / (y1 - y0),
                                    Grip::ScaleArtwork {
                                        anchor: [ox, oy],
                                        handle: [x, y],
                                    },
                                    if i == 1 || i == 2 {
                                        CursorStyle::ResizeUpRightDownLeft
                                    } else {
                                        CursorStyle::ResizeUpLeftDownRight
                                    },
                                    color,
                                    cx,
                                )
                            }),
                        )
                    })
                },
            )
    }
}

impl Render for Calibration {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bounds = self.bounds.clone();
        let weak = cx.weak_entity();
        let layout = weak.clone();
        let device_scale = self.pixels.scale;
        let visible_reference = self.reference.as_ref().map(|detail| {
            if contains(detail.0.roi, self.viewport) {
                detail
            } else {
                self.overview
                    .as_ref()
                    .filter(|wide| contains(wide.0.roi, detail.0.roi))
                    .unwrap_or(detail)
            }
        });
        let stage = div()
            .id("render-calibration")
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|cal, _, window, cx| {
                    cal.focus.focus(window, cx);
                    if cal.selected && !cal.pixels.active {
                        cal.selected = false;
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|cal, e, _, cx| cal.nudge(e, cx)))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::start_pan))
            .on_scroll_wheel(cx.listener(|cal, e, _, cx| cal.scroll(e, cx)))
            .on_pinch(cx.listener(|cal, e, _, cx| cal.pinch(e, cx)))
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
            .on_prepaint(move |rect, window, cx| {
                let changed = bounds.replace(rect).size != rect.size;
                let scale = window.scale_factor();
                if changed || scale != device_scale {
                    window.defer(cx, move |_, cx| {
                        let _ = layout.update(cx, |cal, cx| {
                            cal.pixels.resize(rect.size, scale);
                            if cal.pixels.active {
                                cx.emit(FrameChange::Inspect);
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .when_some(
                visible_reference.filter(|_| !self.pixels.active),
                |stage, (area, image)| {
                    let [l, b, r, t] = self.viewport;
                    let [x0, y0, x1, y1] = area.roi;
                    stage
                        .child(
                            div()
                                .id("render-reference-image")
                                .test_support()
                                .absolute()
                                .left(relative((x0 - l) / (r - l)))
                                .top(relative((t - y1) / (t - b)))
                                .w(relative((x1 - x0) / (r - l)))
                                .h(relative((y1 - y0) / (t - b)))
                                .child(img(image.clone()).absolute().size_full()),
                        )
                        .child(self.overlay(cx))
                },
            )
            .when(self.pixels.active, |stage| {
                stage.child(self.pixels.content(self.bounds.get()))
            })
            .when(self.panning(), |stage| {
                stage.child(div().absolute().inset_0().cursor(CursorStyle::ClosedHand))
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moving = weak.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = moving.update(cx, |cal, cx| {
                                    if cal.panning() {
                                        if e.pressed_button == Some(MouseButton::Middle) {
                                            cal.pan_to(e.position, cx);
                                        } else {
                                            cal.cancel_navigation(cx);
                                        }
                                        cx.stop_propagation();
                                        return;
                                    }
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
                            if phase == DispatchPhase::Capture {
                                let _ = releasing.update(cx, |cal, cx| {
                                    if e.button == MouseButton::Middle && cal.panning() {
                                        cal.pan_to(e.position, cx);
                                        cal.navigation = None;
                                        cx.stop_propagation();
                                        cx.notify();
                                    } else if e.button == MouseButton::Left
                                        && let Some(drag) = cal.drag
                                    {
                                        cal.move_to(e.position, cx);
                                        cal.drag = None;
                                        if cal.frame != drag.initial {
                                            cx.emit(FrameChange::Commit(cal.frame));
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
            );
        let actual = self.pixels.active;
        let has_frame = self.output_pixels[0] > 0;
        let density = self
            .bounds_density
            .unwrap_or_else(|| if has_frame { self.density() } else { 1. });
        let value = format!("{:.1}", density * 100.);
        if self.shown_percent != value {
            self.shown_percent.clone_from(&value);
            self.scale_input
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }
        let scale_control = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("render_export.content_zoom")),
            )
            .child(
                div().w(compact::rem(60.)).flex_shrink_0().child(
                    Input::new(&self.scale_input)
                        .id("render-content-zoom")
                        .xsmall()
                        .suffix("%")
                        .disabled(!self.enabled),
                ),
            )
            .child(
                tool_button(
                    "render-unit-density",
                    IconName::Ruler,
                    "render_export.unit_density",
                    "render_export.unit_density_tip",
                    None,
                )
                .disabled(!self.enabled || self.bounds_density.is_some())
                .on_click(cx.listener(|cal, _, _, cx| cal.align_pixels(cx))),
            );
        let toolbar = div()
            .id("render-preview-scale")
            .overflow_x_scroll()
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .w_full()
            .child(
                tool_button(
                    "render-arrange",
                    IconName::Move,
                    "render_export.arrange",
                    "render_export.arrange_tip",
                    Some(self.bounds_density.is_none() && !self.crop && !actual),
                )
                .disabled(!self.enabled || self.bounds_density.is_some())
                .on_click(cx.listener(|cal, _, window, cx| {
                    cal.cancel(cx);
                    cal.crop = false;
                    cal.pixels.active = false;
                    cal.focus.focus(window, cx);
                    cx.notify();
                })),
            )
            .child(
                tool_button(
                    "render-crop",
                    IconName::Crop,
                    "render_export.crop",
                    "render_export.crop_tip",
                    Some(self.crop && !actual),
                )
                .disabled(!self.enabled || self.bounds_density.is_some())
                .on_click(cx.listener(|cal, _, _, cx| {
                    cal.cancel(cx);
                    cal.selected = false;
                    if cal.resize_step.is_none() {
                        cx.emit(FrameChange::BeginCrop);
                    }
                    cal.crop = true;
                    cal.pixels.active = false;
                    cx.notify();
                })),
            )
            .child(
                tool_button(
                    "render-fit",
                    IconName::RotateCcw,
                    "render_export.auto_fit",
                    "render_export.auto_fit_tip",
                    None,
                )
                .disabled(!self.can_restore)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(FrameChange::RestoreFraming))),
            )
            .child(scale_control.flex_shrink_0())
            .child(div().flex_1())
            .when(has_frame, |bar| {
                let zoom = if actual {
                    100.
                } else {
                    self.bounds.get().size.width.as_f32() * window.scale_factor() * 100.
                        / ((self.viewport[2] - self.viewport[0]) * self.density())
                };
                bar.child(
                    div()
                        .id("render-view-magnification")
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .test_support()
                        .text_color(cx.theme().muted_foreground)
                        .text_size(compact::rem(compact::CAPTION))
                        .child(t!(
                            "render_export.view_zoom",
                            percent = format!("{zoom:.0}")
                        )),
                )
            })
            .child(
                tool_button(
                    "render-view-fit",
                    IconName::Maximize,
                    "render_export.view_fit",
                    "render_export.view_fit_tip",
                    None,
                )
                .disabled(!has_frame)
                .on_click(cx.listener(|cal, _, _, cx| cal.fit_view(cx))),
            )
            .child(
                tool_button(
                    "render-view-pixels",
                    IconName::Grid2x2,
                    "render_export.view_pixels",
                    "render_export.view_pixels_tip",
                    Some(actual),
                )
                .disabled(!has_frame)
                .on_click(cx.listener(|cal, _, window, cx| {
                    if cal.pixels.active {
                        cal.fit_view(cx);
                        return;
                    }
                    cal.navigation = None;
                    cal.crop = false;
                    cal.pixels.active = true;
                    cal.pixels.retry();
                    cal.selected = cal.bounds_density.is_none() && cal.artwork.is_some();
                    cal.focus.focus(window, cx);
                    cx.emit(FrameChange::Inspect);
                    cx.notify();
                })),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(stage)
            .child(toolbar)
    }
}
