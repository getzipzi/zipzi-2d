//! A separate strip, aligned to the same bounds, units and snap settings as
//! the ruler. Dragging a pin never moves the playhead.
use super::*;
use gpui_kit::component::tooltip::Tooltip;
use zipzi_editor_core::{OnionDrag, OnionSample};

pub(in crate::panels::timeline) struct PinDrag {
    pub(in crate::panels::timeline) token: OnionDrag,
    origin: Pixels,
    bounds: (f64, f64),
    moved: bool,
}

impl FunctionEditor {
    fn pin_position(&self, x: Pixels, bounds: (f64, f64), clamp: bool) -> Option<f32> {
        let axis = self.axis.as_ref()?;
        let b = self.ruler.get();
        if b.size.width <= px(0.) {
            return None;
        }
        let value = drawing::x_time(
            (x - b.left()).as_f32(),
            self.view.time_range,
            b.size.width.as_f32(),
        );
        if !clamp && !(bounds.0..=bounds.1).contains(&value) {
            return None;
        }
        Some(
            axis.drag_coordinate(value, self.view.snap)
                .clamp(bounds.0 as f32, bounds.1 as f32),
        )
    }

    pub(in crate::panels::timeline) fn move_pin(
        &mut self,
        x: Pixels,
        release: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(TimelineInteraction::Onion(drag)) = &mut self.interaction else {
            return;
        };
        drag.moved |= (x - drag.origin).abs() > px(1.);
        let (token, bounds, moved) = (drag.token, drag.bounds, drag.moved);
        let position = self.pin_position(x, bounds, true).filter(|_| moved);
        let _ = self.owner.update(cx, |host, _| {
            let changed = position.is_some_and(|value| host.editor.move_onion_drag(token, value));
            if release {
                host.editor.end_onion_drag(token, true);
            }
            if changed {
                host.request_preview_for_input(frame_trace::current_input());
            }
        });
        if release {
            self.interaction = None;
        }
        cx.notify();
        cx.stop_propagation();
    }

    pub(in crate::panels::timeline) fn onion_row(
        &self,
        markers: &OnionMarkers,
        left: Pixels,
        time: f32,
        cx: &Context<Self>,
    ) -> Div {
        let range = self.view.time_range;
        let Some(target) = self.target(cx) else {
            return div();
        };
        let controls = Controls::new(self, target.document, cx);
        let axis = markers.axis.clone();
        let bounds = markers.bounds;
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let Some(doc) = owner.read(cx).editor.document() else {
            return div();
        };
        let skin = &doc.onion;
        let pins = skin.pins(&axis).to_vec();
        let label =
            controls.strip_label(markers, skin, time, left, self.item_column_max_share(), cx);
        let cursor = drawing::time_x(time.into(), range, 1.);
        let mut track = div()
            .id("onion-markers")
            .test_support()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .cursor_crosshair()
            .when((0. ..=1.).contains(&cursor), |row| {
                row.child(
                    div()
                        .absolute()
                        .left(relative(cursor))
                        .h_full()
                        .w(px(1.))
                        .bg(cx.theme().primary),
                )
            });
        // Share available space with adjacent markers. A dense frame strip
        // uses narrow ticks, and a pin always gets the topmost hit target.
        let mut visible = markers
            .samples
            .iter()
            .filter_map(|sample| {
                let x = drawing::time_x(sample.position.into(), range, 1.);
                (0. ..=1.).contains(&x).then_some((x, *sample))
            })
            .collect::<Vec<_>>();
        visible.sort_by(|a, b| a.0.total_cmp(&b.0));
        let scale = compact::scale(cx);
        let width = self.ruler.get().size.width.as_f32();
        let ordered = visible.iter().enumerate();
        let automatic = ordered.clone().filter(|(_, (_, s))| !s.fixed);
        let fixed = ordered.filter(|(_, (_, s))| s.fixed);
        for (index, &(fraction, sample)) in automatic.chain(fixed) {
            let pos = sample.position;
            let previous = index.checked_sub(1).map_or(1., |i| fraction - visible[i].0);
            let next = visible.get(index + 1).map_or(1., |(x, _)| *x - fraction);
            let gap = if width > 0. {
                width * previous.min(next)
            } else {
                14. * scale
            };
            let hit = px(gap.clamp(if sample.fixed { 8. } else { 2. } * scale, 14. * scale));
            let position = controls.coordinate(pos);
            let value = if controls.fps.is_some() {
                format!("{position} {}  ·  {pos:.4} s", t!("onion.frame_unit"))
            } else {
                position
            };
            let text = if sample.fixed {
                format!("{}  ·  {value}", t!("onion.fixed"))
            } else {
                format!(
                    "{}  ·  {value}\n{}",
                    t!("onion.automatic"),
                    t!("onion.pin_here")
                )
            };
            let auto_axis = axis.clone();
            let pin_axis = axis.clone();
            let id = format!("onion-pin-{}", pos.to_bits());
            track = track.child(
                div()
                    .id(SharedString::from(id))
                    .test_support()
                    .absolute()
                    .left(relative(fraction))
                    .ml(-hit / 2.)
                    .w(hit)
                    .h_full()
                    .child(marker(sample, scale))
                    .when(!sample.fixed, |element| {
                        element.cursor_pointer().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                if event.click_count == 1
                                    && this.allowed(window, cx)
                                    && this.interaction.is_none()
                                {
                                    this.change_onion(
                                        target.document,
                                        |s| s.pin(auto_axis.clone(), pos),
                                        cx,
                                    );
                                }
                            }),
                        )
                    })
                    .tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
                    .when(sample.fixed, |element| {
                        element.cursor(CursorStyle::ResizeColumn).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                if !this.allowed(window, cx) || this.interaction.is_some() {
                                    return;
                                }
                                if event.click_count == 2 {
                                    this.change_onion(
                                        target.document,
                                        |s| s.unpin(&pin_axis, pos),
                                        cx,
                                    );
                                    return;
                                }
                                window.focus(&this.focus, cx);
                                if let Ok(Some(token)) = this.owner.update(cx, |host, _| {
                                    host.editor.begin_onion_drag(
                                        target.binding,
                                        pin_axis.clone(),
                                        pos,
                                    )
                                }) {
                                    this.interaction = Some(TimelineInteraction::Onion(PinDrag {
                                        token,
                                        bounds,
                                        origin: event.position.x,
                                        moved: false,
                                    }));
                                }
                            }),
                        )
                    }),
            );
        }
        let menu_axis = axis.clone();
        let ruler = self.ruler.clone();
        let track = track
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if this.allowed(window, cx)
                        && this.interaction.is_none()
                        && let Some(pos) = this.pin_position(event.position.x, bounds, false)
                    {
                        this.change_onion(target.document, |s| s.pin(axis.clone(), pos), cx);
                    }
                }),
            )
            .context_menu(move |menu, w, _| {
                let b = ruler.get();
                let x = (w.mouse_position().x - b.left()).as_f32();
                let pos = pins
                    .iter()
                    .copied()
                    .filter(|p| (bounds.0 as f32..=bounds.1 as f32).contains(p))
                    .map(|p| {
                        (
                            p,
                            (drawing::time_x(p.into(), range, b.size.width.as_f32()) - x).abs(),
                        )
                    })
                    .filter(|(_, distance)| *distance <= 7. * scale)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(p, _)| p);
                let axis = menu_axis.clone();
                let controls = controls.clone();
                compact::menu(menu).item(
                    PopupMenuItem::new(if pos.is_some() {
                        t!("onion.remove")
                    } else {
                        t!("onion.clear")
                    })
                    .disabled(pins.is_empty())
                    .on_click(move |_, _, cx| {
                        controls.change(cx, |s| match pos {
                            Some(p) => s.unpin(&axis, p),
                            None => s.clear_pins(&axis),
                        })
                    }),
                )
            });
        div()
            .h(compact::rem(24.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .text_size(compact::rem(compact::BODY))
            .bg(cx.theme().foreground.opacity(0.035))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(label)
            .child(track)
    }
}

impl Controls {
    fn strip_label(
        &self,
        markers: &OnionMarkers,
        skin: &OnionSkin,
        time: f32,
        left: Pixels,
        max_share: f32,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let axis = markers.axis.clone();
        let bounds = markers.bounds;
        let pinned = skin.pins(&axis).contains(&time);
        let settings = skin.settings;
        let toggle = self.clone();
        let timed = self.fps.is_some();
        let range = settings.range(timed);
        let uniform = range.sampling == OnionSampling::Interval;
        let name = if uniform {
            self.interval_text(range.interval)
        } else if timed {
            t!("onion.keyframes").into_owned()
        } else {
            t!("onion.keys").into_owned()
        };
        let tip = if pinned {
            t!("onion.remove")
        } else {
            t!("onion.pin")
        };
        let stepper = uniform && left >= compact::scaled(136., cx);
        div()
            .id("onion-strip-label")
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .w(left)
            .max_w(relative(max_share))
            .flex_shrink_0()
            .min_w_0()
            .overflow_hidden()
            .px_1()
            .border_r_1()
            .border_color(cx.theme().border)
            .when(left >= compact::scaled(208., cx), |row| {
                row.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_nowrap()
                        .child(t!("onion.title")),
                )
            })
            .when(stepper, |row| {
                row.child(self.interval_control("onion-strip-step", settings))
            })
            .when(!stepper, |row| {
                row.child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(name),
                )
            })
            .child(div().flex_1())
            .child(
                compact::header_button(compact::toggle(Button::new("onion-pin-current"), pinned))
                    .icon(if pinned {
                        IconName::PinOff
                    } else {
                        IconName::Pin
                    })
                    .disabled(!(bounds.0 as f32..=bounds.1 as f32).contains(&time))
                    .tooltip(tip.clone())
                    .accessibility_label(tip)
                    .on_click(move |_, _, cx| {
                        toggle.change(cx, |s| {
                            if pinned {
                                s.unpin(&axis, time)
                            } else {
                                s.pin(axis.clone(), time)
                            }
                        })
                    }),
            )
            .tooltip(|w, cx| Tooltip::new(t!("onion.strip_hint").into_owned()).build(w, cx))
    }
}

fn marker(sample: OnionSample, scale: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let color = rgb(sample.color).into();
            if sample.fixed {
                drawing::diamond(window, center, 4.7 * scale, color);
            } else {
                let half = px((bounds.size.width.as_f32() * 0.4).min(4.5 * scale));
                let mut path = PathBuilder::fill();
                path.move_to(center + point(-half, px(-3. * scale)));
                path.line_to(center + point(half, px(-3. * scale)));
                path.line_to(center + point(px(0.), px(4. * scale)));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color)
                }
            }
        },
    )
    .size_full()
}
