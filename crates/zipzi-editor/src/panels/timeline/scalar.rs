//! Direct editing for local curves with a numeric input and no motion transport.
use super::{
    calls::Address,
    function_curve::{self, Plot},
    *,
};
use zipzi_core::{document::MotionPoint, function::Curve};
use zipzi_editor_core::{EditTarget, FunctionCurveEdit as Edit, TimelineBinding};

#[derive(Clone)]
struct PointTarget {
    key: String,
    point: MotionPoint,
    handle: Option<(bool, f32, f32)>,
}

pub(super) struct Drag {
    binding: TimelineBinding,
    address: Address,
    source: String,
    token: Option<uuid::Uuid>,
    keys: Vec<String>,
    start: Point<Pixels>,
    plot: Plot,
    target: PointTarget,
    limits: (f32, f32),
    last: Option<Edit>,
}

impl Timeline {
    pub(super) fn reconcile_scalar(&mut self, cx: &mut Context<Self>) {
        let Some(h) = self.owner.upgrade() else {
            return;
        };
        let host = h.read(cx);
        let stale = self.scalar_drag.as_ref().is_some_and(|d| {
            !host.editor.timeline_binding_valid(d.binding)
                || match d.token {
                    Some(t) => !host.editor.scalar_curve_owned(d.binding, t),
                    None => !d.address.valid(host),
                }
        }) || self
            .scalar_range
            .as_ref()
            .is_some_and(|(_, r)| !host.editor.timeline_binding_valid(r.binding));
        if stale {
            self.cancel_scalar(cx)
        }
    }

    pub(super) fn scalar_active(&self) -> bool {
        self.scalar_drag.is_some() || self.scalar_range.is_some()
    }

    pub(super) fn scalar_plot(
        &self,
        address: &Address,
        source: &str,
        curve: &Curve,
        limits: (f32, f32),
        enabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (min, max) = definition::bounds(address.view.axis.domain);
        let range = (min as f64, max as f64);
        if max <= min {
            return div().into_any_element();
        }
        let plot = self
            .scalar_drag
            .as_ref()
            .filter(|d| d.source == source)
            .map(|d| d.plot)
            .unwrap_or_else(|| Plot::new(curve, range, 64., 1., 1.));
        let handles = plot.handles(curve, address.at);
        let mut targets = std::iter::once(&curve.initial)
            .chain(curve.segments.iter().map(|s| &s.end))
            .map(|k| PointTarget {
                key: k.id.clone(),
                point: k.point(),
                handle: None,
            })
            .collect::<Vec<_>>();
        if let Some(h) = &handles {
            for (i, (_, point)) in h.pairs.iter().enumerate() {
                targets.push(PointTarget {
                    key: h.key.clone(),
                    point: *point,
                    handle: Some((i == 1, h.pairs[0].0.time, h.pairs[1].0.time)),
                });
            }
        }
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let b = bounds.clone();
        let mut row = div()
            .flex_1()
            .min_w_0()
            .relative()
            .h_full()
            .mx_2()
            .child(
                canvas(move |rect, _, _| b.set(rect), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(function_curve::graph(
                curve,
                range,
                cx.theme().primary,
                Some(plot),
                handles.as_ref(),
            ))
            .child(
                div()
                    .absolute()
                    .left(relative((address.at - min) / (max - min)))
                    .w(px(1.))
                    .h_full()
                    .bg(cx.theme().primary),
            );
        if !enabled {
            return row.into_any_element();
        }
        if let Some((offset, drag)) = &self.scalar_range
            && drag.source == source
        {
            row = row.child(
                div()
                    .absolute()
                    .left(drag.start.min(drag.current) - *offset)
                    .w((drag.start - drag.current).abs())
                    .h_full()
                    .border_1()
                    .border_color(cx.theme().primary)
                    .bg(cx.theme().primary.opacity(0.14)),
            );
        }
        let owner = self.owner.clone();
        let panel = cx.weak_entity();
        let panel_id = self.id;
        let selection = owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.call_key_selection().cloned())
            .filter(|s| s.source == source && s.binding.panel == panel_id);
        let positions = targets
            .iter()
            .filter(|t| t.handle.is_none())
            .map(|t| ((t.point.time - min) / (max - min), t.key.clone()))
            .collect::<Vec<_>>();
        let b = bounds.clone();
        let at = address.clone();
        let name = source.to_owned();
        let mut row = row
            .id(SharedString::from(format!("scalar-plot-{source}")))
            .test_support()
            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                let Ok(Some(binding)) = owner.update(cx, |o, cx| {
                    if !at.valid(o)
                        || !o.prepare_property_inputs(at.document, w, cx)
                        || !at.valid(o)
                    {
                        return None;
                    }
                    let binding = o.editor.timeline_binding(panel_id)?;
                    o.editor.set_call_key_selection(binding, None);
                    Some(binding)
                }) else {
                    return;
                };
                let _ = panel.update(cx, |this, cx| {
                    if ev.modifiers.shift {
                        w.focus(&this.focus, cx);
                        let rect = b.get();
                        this.scalar_range = Some((
                            rect.left(),
                            function_curve::RangeDrag {
                                start: ev.position.x,
                                current: ev.position.x,
                                source: name.clone(),
                                binding,
                                positions: positions
                                    .iter()
                                    .map(|(f, id)| (rect.left() + rect.size.width * *f, id.clone()))
                                    .collect(),
                            },
                        ));
                    }
                    cx.notify();
                });
            });
        for target in targets {
            let point = target.point;
            if !(min..=max).contains(&point.time) {
                continue;
            }
            let x = (point.time - min) / (max - min);
            let y = 1. - (point.value - plot.values.0) / (plot.values.1 - plot.values.0);
            let id = match target.handle {
                Some((second, ..)) => format!("scalar-handle-{source}-{}", usize::from(second)),
                None => format!("scalar-key-{source}-{}", target.key),
            };
            let selected = target.handle.is_none()
                && selection
                    .as_ref()
                    .is_some_and(|s| s.keys.contains(&target.key));
            let mut keys = vec![target.key.clone()];
            if selected {
                keys.extend(
                    selection
                        .as_ref()
                        .unwrap()
                        .keys
                        .iter()
                        .filter(|k| **k != target.key)
                        .cloned(),
                );
            }
            let panel = cx.weak_entity();
            let owner = self.owner.clone();
            let panel_id = self.id;
            let b = bounds.clone();
            let address = address.clone();
            let source = source.to_string();
            row = row.child(
                div()
                    .id(SharedString::from(id))
                    .test_support()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .mt(px(-10. * y))
                    .ml(px(-5.))
                    .size(px(10.))
                    .cursor_pointer()
                    .when(selected, |d| d.border_1().border_color(cx.theme().primary))
                    .when(target.handle.is_some(), |d| {
                        d.rounded(px(5.))
                            .border_1()
                            .border_color(cx.theme().primary)
                            .bg(cx.theme().background)
                    })
                    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        if w.has_active_dialog(cx) {
                            return;
                        }
                        let Ok(Some(binding)) = owner.update(cx, |o, cx| {
                            if !address.valid(o)
                                || !o.prepare_property_inputs(address.document, w, cx)
                                || !address.valid(o)
                            {
                                return None;
                            }
                            let binding = o.editor.timeline_binding(panel_id)?;
                            o.editor.set_call_key_selection(
                                binding,
                                Some(zipzi_editor_core::CallKeySelection {
                                    binding,
                                    source: source.clone(),
                                    keys: keys.clone(),
                                }),
                            );
                            Some(binding)
                        }) else {
                            return;
                        };
                        let _ = panel.update(cx, |this, cx| {
                            if this.scalar_drag.is_some() || this.axis_drag.is_some() {
                                return;
                            }
                            let size = b.get().size;
                            let mut plot = plot;
                            plot.seconds_per_pixel = (max - min) / size.width.as_f32().max(1.);
                            plot.height = (size.height.as_f32() - 10.).max(1.);
                            w.focus(&this.focus, cx);
                            this.scalar_drag = Some(Drag {
                                binding,
                                address: address.clone(),
                                source: source.clone(),
                                token: None,
                                start: ev.position,
                                plot,
                                keys: keys.clone(),
                                target: target.clone(),
                                limits,
                                last: None,
                            });
                            cx.notify();
                        });
                    }),
            );
        }
        row.into_any_element()
    }

    pub(super) fn scalar_capture(&self, cx: &mut Context<Self>) -> AnyElement {
        let panel = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, w, _| {
                let moving = panel.clone();
                w.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && let Some(p) = moving.upgrade()
                        && p.read(cx).scalar_active()
                    {
                        p.update(cx, |p, cx| {
                            if ev.pressed_button == Some(MouseButton::Left) {
                                p.move_scalar(ev.position, false, cx)
                            } else {
                                p.cancel_scalar(cx)
                            }
                        });
                    }
                });
                let up = panel.clone();
                w.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && ev.button == MouseButton::Left
                        && let Some(p) = up.upgrade()
                        && p.read(cx).scalar_active()
                    {
                        p.update(cx, |p, cx| p.move_scalar(ev.position, true, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full()
        .into_any_element()
    }

    pub(super) fn cancel_scalar(&mut self, cx: &mut Context<Self>) {
        if self.scalar_range.take().is_some() {
            cx.notify();
        }
        if let Some(d) = self.scalar_drag.take() {
            if let Some(token) = d.token {
                let _ = self.owner.update(cx, |o, cx| {
                    if o.editor.scalar_curve_owned(d.binding, token) {
                        o.editor.cancel_scalar_curve(d.binding, token);
                        o.redraw(cx);
                    }
                });
            }
            self.error = None;
            cx.notify();
        }
    }

    fn move_scalar(&mut self, pos: Point<Pixels>, finish: bool, cx: &mut Context<Self>) {
        if let Some((_, range)) = &mut self.scalar_range {
            range.current = pos.x;
            if finish {
                let (_, range) = self.scalar_range.take().unwrap();
                let _ = self.owner.update(cx, |o, _| {
                    o.editor
                        .set_call_key_selection(range.binding, range.finish(pos.x))
                });
            }
            cx.notify();
            return;
        }
        let Some(d) = self.scalar_drag.as_mut() else {
            return;
        };
        let delta = pos - d.start;
        let (x, y) = (delta.x.as_f32(), delta.y.as_f32());
        if d.token.is_none() && x.abs().max(y.abs()) < 3. {
            if finish {
                let d = self.scalar_drag.take().unwrap();
                if d.target.handle.is_none() {
                    let _ = self.owner.update(cx, |o, cx| {
                        if !d.address.valid(o) || !o.editor.timeline_binding_valid(d.binding) {
                            return;
                        }
                        let coordinate = d.target.point.time;
                        let axis = d.address.view.axis.id;
                        if o.editor.edit_target() == EditTarget::Definition {
                            let r = o.editor.set_function_input(
                                d.binding.document,
                                &axis,
                                coordinate,
                                false,
                            );
                            o.complete_edit(r, cx);
                        } else {
                            let r = o.editor.execute_for(
                                d.binding.document,
                                zipzi_editor_core::EditorCommand::SetPreviewParameter {
                                    parameter_id: axis,
                                    value: coordinate,
                                },
                            );
                            o.complete_preview_edit(r, cx);
                        }
                    });
                }
            }
            return;
        }
        let time = d.target.point.time + x * d.plot.seconds_per_pixel;
        let value = d.target.point.value - y * d.plot.slope();
        let edit = match d.target.handle {
            Some((second, lo, hi)) => Edit::Handle {
                second,
                point: MotionPoint {
                    time: time.clamp(lo, hi),
                    value,
                },
            },
            None => Edit::Move {
                coordinate: time.clamp(d.plot.range.0 as f32, d.plot.range.1 as f32),
                value: value.clamp(d.limits.0, d.limits.1),
            },
        };
        let result = self
            .owner
            .update(cx, |o, cx| -> anyhow::Result<()> {
                let token = match d.token {
                    Some(id) => id,
                    None => {
                        anyhow::ensure!(d.address.valid(o), "Curve changed");
                        let id = o.editor.begin_scalar_curve(d.binding, &d.source)?;
                        d.token = Some(id);
                        id
                    }
                };
                if d.last != Some(edit) {
                    o.editor
                        .update_scalar_curve(d.binding, token, &d.keys, edit)?;
                    d.last = Some(edit);
                    if !finish {
                        if o.editor.edit_target() == EditTarget::Definition {
                            o.refresh_motion_candidate(crate::frame_trace::current_input(), cx);
                            o.sync_animation_clock(cx);
                        } else {
                            o.complete_preview_edit(Ok(()), cx);
                        }
                    }
                }
                if finish {
                    o.editor.finish_scalar_curve(d.binding, token)?;
                    o.redraw(cx);
                }
                Ok(())
            })
            .and_then(|r| r);
        if finish {
            if result.is_err() {
                self.cancel_scalar(cx)
            } else {
                self.scalar_drag = None;
            }
        }
        self.error = result.err().map(|e| e.to_string());
        cx.notify();
    }
}
