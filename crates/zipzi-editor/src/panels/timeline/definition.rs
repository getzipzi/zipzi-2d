//! Control functions use their declared ports and pure program samples.
//! There is deliberately no motion registration or transport in this view.
use super::{
    calls::{Address, Field, confirm_action},
    control_functions::grid_row,
    *,
};
use zipzi_core::function::{Domain, FunctionDef};

pub(super) fn bounds(domain: Domain) -> (f32, f32) {
    match domain {
        Domain::Control(d) | Domain::Degrees(d) => (d.minimum, d.maximum),
        Domain::Weight => (0., 1.),
        Domain::Seconds { duration, .. } => (0., duration),
    }
}

impl Timeline {
    pub(super) fn definition_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(host) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let editor = &host.read(cx).editor;
        let Some(view) = editor.definition_view() else {
            return div().into_any_element();
        };
        let document = editor.active_id().unwrap();
        let model = editor.document().unwrap().skeletal_document();
        let program = model.function_program().unwrap();
        let Some(FunctionDef::Composite(body)) = program.definition(&view.definition) else {
            return div().into_any_element();
        };
        let mut panel = div()
            .id("definition-editor")
            .track_focus(&self.focus)
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .text_xs()
            .gap_1();
        let address = view.axis_view().map(|(context, at)| Address {
            target: editor.inspection_context_token().unwrap(),
            document,
            revision: model.content_id(),
            view: context,
            at,
        });
        if let Some(address) = &address {
            let mut bar = grid_row(29.);
            for input in &view.inputs {
                let (min, max) = bounds(input.domain);
                let value = view.values[&input.id];
                let scale = match input.domain {
                    Domain::Seconds { fps, .. } => fps,
                    _ => 1.,
                };
                let display = match input.domain {
                    Domain::Seconds { fps, .. } => format!(
                        "{} {}",
                        axis::frame_label(value, fps),
                        t!("timeline.frames_label")
                    ),
                    _ => value.to_string(),
                };
                let name = input.name.clone();
                let id = input.id.clone();
                let host = self.owner.clone();
                let target = address.clone();
                let axis = id.clone();
                let owner = self.owner.clone();
                let at = address.clone();
                bar = bar
                    .child(
                        compact::header_button(Button::new(SharedString::from(format!(
                            "definition-axis-{id}"
                        ))))
                        .label(name.clone())
                        .selected(input.id == address.view.axis.id)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |o, cx| {
                                if !at.valid(o) {
                                    return;
                                }
                                let result =
                                    o.editor.set_function_input(document, &axis, value, true);
                                o.complete_edit(result, cx);
                            });
                        }),
                    )
                    .child(
                        compact::header_button(Button::new(SharedString::from(format!(
                            "definition-input-{id}"
                        ))))
                        .label(display)
                        .on_click(move |_, w, cx| {
                            let id = id.clone();
                            confirm_action(
                                host.clone(),
                                target.clone(),
                                name.clone(),
                                format!("{} … {}", min * scale, max * scale),
                                Field::Number(value * scale, min * scale, max * scale),
                                move |e, doc, text| {
                                    e.set_function_input(
                                        doc,
                                        &id,
                                        text.parse::<f32>()? / scale,
                                        false,
                                    )
                                },
                                w,
                                cx,
                            );
                        }),
                    );
            }
            panel = panel.child(bar.children(self.template_menu(&model, address, true)));
        }
        let samples = match editor.definition_samples(false) {
            Ok(samples) => samples,
            Err(error) => return panel.child(error.to_string()).into_any_element(),
        };
        for edge in &body.calls {
            let Some(def) = program.definition(&edge.function_id) else {
                continue;
            };
            let name = model
                .function_catalog()
                .get(&edge.function_id)
                .map(|t| t.name.clone())
                .or_else(|| {
                    model
                            .function_catalog()
                            .get(&view.definition)?
                            .applications
                            .iter()
                            .find(|app| {
                                body.outputs
                                    .iter()
                                    .any(|out| out.call_id == edge.id && out.id == app.output_id)
                            })
                            .and_then(|a| match &a.target {
                                zipzi_core::function::Target::Timeline {
                                    channel:
                                        zipzi_core::function::TimelineTarget::Scalar { target, .. },
                                } => model.bone(target).map(|b| b.name.clone()),
                                _ => None,
                            })
                })
                .unwrap_or_else(|| edge.id.clone());
            let mut row = grid_row(26.);
            let id = edge.id.clone();
            let owner = self.owner.clone();
            if matches!(def, FunctionDef::Composite(_)) {
                let token = editor.editing_context_token();
                if let Some(at) = &address {
                    row = row.children(self.port_controls(&model, at, edge, true));
                }
                panel = panel.child(
                    row.child(
                        div()
                            .id(SharedString::from(format!("definition-call-{id}")))
                            .test_support()
                            .child(format!("ƒ  {name}"))
                            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                                if ev.click_count == 2 {
                                    let _ = owner.update(cx, |o, cx| {
                                        if token != o.editor.editing_context_token()
                                            || !o.prepare_property_inputs(document, w, cx)
                                        {
                                            return;
                                        }
                                        let r = o.editor.open_definition_call(document, &id);
                                        o.complete_edit(r, cx);
                                    });
                                }
                            }),
                    ),
                );
                continue;
            }
            let sampled = samples
                .iter()
                .find(|(_, s)| s.path.first() == Some(&edge.id))
                .and_then(|(_, s)| s.scalar());
            row = row.child(
                div()
                    .w(self.item_column_width())
                    .truncate()
                    .child(name.clone()),
            );
            if let (Some((initial, keys)), Some(at)) = (scalar_points(def), &address) {
                let target = at.clone();
                let value = sampled.unwrap_or(initial);
                let can_key = editor.definition_key(&edge.id, value).is_ok();
                let description = format!(
                    "{} = {}  ·  {} {}",
                    at.view.axis.name,
                    at.at,
                    t!("timeline.call_uses"),
                    program.locations(&view.definition).len()
                );
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "definition-key-{id}"
                    ))))
                    .label(if can_key {
                        format!("{value}  K")
                    } else {
                        value.to_string()
                    })
                    .disabled(!can_key)
                    .on_click(move |_, w, cx| {
                        let call = id.clone();
                        confirm_action(
                            owner.clone(),
                            target.clone(),
                            name.clone(),
                            description.clone(),
                            Field::Number(value, -f32::MAX, f32::MAX),
                            move |e, doc, text| {
                                let edit = e.definition_key(&call, text.parse()?)?;
                                let plan = e.document().unwrap().plan_function(edit)?;
                                e.execute_function(doc, &plan)?;
                                Ok(())
                            },
                            w,
                            cx,
                        );
                    }),
                );
                if let FunctionDef::Curve(curve) = def {
                    row = row.children(function_curve::tools(
                        self.owner.clone(),
                        at,
                        &edge.function_id,
                        curve,
                        1.,
                        can_key,
                    ));
                }
                let (lo, hi) = bounds(at.view.axis.domain);
                let pos = |x: f32| relative((x - lo) / (hi - lo).max(f32::MIN_POSITIVE));
                let mut plot = div()
                    .relative()
                    .h_full()
                    .flex_1()
                    .mx_2()
                    .bg(cx.theme().secondary);
                if let FunctionDef::Curve(curve) = def {
                    panel = panel.child(row.h(compact::rem(64.)).child(self.scalar_plot(
                        at,
                        &edge.function_id,
                        curve,
                        (-f32::MAX, f32::MAX),
                        can_key && program.caller_count(&edge.function_id) == 1,
                        cx,
                    )));
                    continue;
                }
                for (key, time) in keys {
                    let owner = self.owner.clone();
                    let at = at.clone();

                    plot = plot.child(
                        div()
                            .id(SharedString::from(format!("definition-point-{key}")))
                            .absolute()
                            .left(pos(time))
                            .ml(compact::rem(-4.))
                            .w(compact::rem(8.))
                            .h_full()
                            .cursor_pointer()
                            .when(!matches!(def, FunctionDef::Curve(_)), |d| d.child("◆"))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                let _ = owner.update(cx, |o, cx| {
                                    if !at.valid(o) {
                                        return;
                                    }
                                    let r = o.editor.set_function_input(
                                        document,
                                        &at.view.axis.id,
                                        time,
                                        false,
                                    );
                                    o.complete_edit(r, cx);
                                });
                            }),
                    );
                }
                row = row.child(
                    plot.child(
                        div()
                            .absolute()
                            .left(pos(at.at))
                            .w(px(1.))
                            .h_full()
                            .bg(cx.theme().primary),
                    ),
                );
            } else if let Some(value) = sampled {
                row = row.child(value.to_string());
            }
            panel = panel.child(row);
        }
        if !view.path.is_empty()
            && let Ok(outputs) = editor.definition_samples(true)
        {
            for (id, sample) in outputs {
                if sample.path.starts_with(&view.path)
                    && let Some(value) = sample.scalar()
                {
                    panel = panel.child(grid_row(24.).child(format!(
                        "{}  ·  {id}   {value}",
                        t!("timeline.call_context")
                    )));
                }
            }
        }
        panel.into_any_element()
    }
}

fn scalar_points(def: &FunctionDef) -> Option<(f32, Vec<(&str, f32)>)> {
    match def {
        FunctionDef::Curve(c) => Some((
            c.initial.value,
            std::iter::once(&c.initial)
                .chain(c.segments.iter().map(|s| &s.end))
                .map(|key| (key.id.as_str(), key.time))
                .collect(),
        )),
        FunctionDef::Timeline(zipzi_core::function::Timeline::Scalar {
            initial_key_id,
            curve,
        }) => Some((
            curve.initial.value,
            std::iter::once((initial_key_id.as_str(), curve.initial.time))
                .chain(
                    curve
                        .segments
                        .iter()
                        .map(|s| (s.key_id.as_str(), s.end.time)),
                )
                .collect(),
        )),
        _ => None,
    }
}
