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
        Domain::Value { unit } => super::scalar::bounds(unit),
        Domain::Weight => (0., 1.),
        Domain::Seconds { duration, .. } => (0., duration),
    }
}

impl FunctionEditor {
    pub(super) fn definition_channels(
        &self,
        channels: &mut Channels,
        view: &zipzi_editor_core::DefinitionView,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let editor = &host.read(cx).editor;
        let document = editor.active_id().unwrap();
        let model = editor.document().unwrap().skeletal_document();
        let program = model.function_program().unwrap();
        let Some(FunctionDef::Composite(body)) = program.definition(&view.definition) else {
            return;
        };
        let (context, at) = calls::PortView::definition(view);
        let address = &Address {
            parameter_source: None,
            target: editor.inspection_context_token().unwrap(),
            document,
            revision: model.content_id(),
            view: context,
            at,
        };
        {
            let mut bar = super::add::tool_group().child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("timeline.axis_readout")),
            );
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
                let range = match input.domain {
                    Domain::Value { unit } => super::scalar::unit_name(unit),
                    _ => format!("{} … {}", min * scale, max * scale),
                };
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
                        .ghost()
                        .icon(IconName::SlidersHorizontal)
                        .label(if input.domain.is_axis() {
                            name.clone()
                        } else {
                            format!(
                                "{} · {}",
                                name,
                                super::scalar::unit_name(input.domain.unit())
                            )
                        })
                        .selected(view.axis.as_ref() == Some(&input.id))
                        .disabled(!input.domain.is_axis())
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
                        .icon(IconName::Pencil)
                        .label(display)
                        .on_click(move |_, w, cx| {
                            let id = id.clone();
                            confirm_action(
                                host.clone(),
                                target.clone(),
                                name.clone(),
                                range.clone(),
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
            channels.tool(bar);
            channels.add = Some(self.add_button(address, true, cx));
            if self.add_panel.is_some() {
                channels.add_actions = Some(
                    self.scalar_tools(
                        &model,
                        address,
                        editor
                            .document()
                            .unwrap()
                            .asset_index()
                            .direct_count(&address.view.definition),
                    )
                    .children(self.template_menu(&model, address, true))
                    .into_any_element(),
                );
            }
        }
        let samples = match editor.definition_samples(false) {
            Ok(samples) => samples,
            Err(error) => {
                channels.tool(div().child(error.to_string()));
                return;
            }
        };
        let direct_count = editor
            .document()
            .unwrap()
            .asset_index()
            .direct_count(&view.definition)
            .map_or_else(|| "—".to_owned(), |n| n.to_string());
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
                        .and_then(|a| model.bone(a.bone_channel()?.0).map(|b| b.name.clone()))
                })
                .unwrap_or_else(|| edge.id.clone());
            if let FunctionDef::ScalarOp(op) = def {
                let at = address;
                let export = body.outputs.iter().find(|e| e.call_id == edge.id);
                let label = export
                    .map(|e| {
                        model
                            .function_catalog()
                            .get(&view.definition)
                            .and_then(|t| t.output_names.get(&e.id))
                            .unwrap_or(&e.id)
                    })
                    .unwrap_or(&edge.id);
                let reading = export
                    .and_then(|e| samples.iter().find(|(id, _)| id == &e.id))
                    .and_then(|(_, s)| s.scalar())
                    .map(|v| axis::number(v.into()))
                    .unwrap_or_else(|| "—".into());
                let title = format!(
                    "{label} · {} · {}  {reading}",
                    super::scalar::label(*op),
                    super::scalar::unit_name(op.unit())
                );
                let row = grid_row(30.)
                    .gap_1()
                    .child(self.scalar_output_menu(
                        at,
                        &edge.id,
                        export.map(|e| e.id.clone()),
                        label,
                    ))
                    .children(self.port_controls(&model, at, edge, true));
                channels.properties(&edge.id, &title, title.clone(), row);
                continue;
            }
            let mut row = grid_row(26.);
            let id = edge.id.clone();
            let owner = self.owner.clone();
            if matches!(def, FunctionDef::Composite(_)) {
                let token = editor.editing_context_token();
                let go = move |w: &mut Window, cx: &mut App| {
                    let _ = owner.update(cx, |o, cx| {
                        if token != o.editor.editing_context_token()
                            || !o.prepare_property_inputs(document, w, cx)
                        {
                            return;
                        }
                        let r = o.editor.open_definition_call(document, &id);
                        o.complete_edit(r, cx);
                    });
                };
                let (label, actions) = channels::source_controls(
                    &name,
                    format!("definition-call-{}", edge.id),
                    format!("definition-open-{}", edge.id),
                    self.port_controls(&model, address, edge, true),
                    go,
                    cx,
                );
                channels.properties(&edge.id, &name, label, actions);
                continue;
            }
            let sampled = samples
                .iter()
                .find(|(_, s)| s.path.first() == Some(&edge.id))
                .and_then(|(_, s)| s.scalar());
            row = row.child(track_icon::badge(
                track_icon::definition(def).text_color(cx.theme().primary),
            ));
            let label = div().min_w_0().flex_1().truncate().child(name.clone());
            use function_curve::CurveSource;
            let scalar = match def {
                FunctionDef::Curve(c) => {
                    Some((CurveSource::Local(c), c.initial.value, c.input_id.as_str()))
                }
                FunctionDef::Timeline(zipzi_core::function::Timeline::Scalar {
                    initial_key_id,
                    curve,
                }) => Some((
                    CurveSource::Skeletal(initial_key_id, curve),
                    curve.initial.value,
                    zipzi_core::function::Timeline::INPUT,
                )),
                _ => None,
            };
            let at = address;
            if let Some((source, initial, input)) = scalar
                && at.view.axis.is_some()
                && edge.arguments.get(input).and_then(|arg| arg.input())
                    == Some(at.axis().id.as_str())
            {
                let target = at.clone();
                let title = name.clone();
                let value = sampled.unwrap_or(initial);
                let can_key = editor.definition_key(&edge.id, value).is_ok();
                let description = format!(
                    "{} = {}  ·  {} {}",
                    at.axis().name,
                    at.at,
                    t!("timeline.call_uses"),
                    direct_count
                );
                let local = matches!(source,CurveSource::Local(c) if c.signature.is_some())
                    && program.caller_count(&edge.function_id) == 1;
                let focus = self.focus_local_row(at, &edge.function_id);
                row = row.child(
                    label
                        .id(SharedString::from(format!("definition-label-{id}")))
                        .when(local && can_key, |label| {
                            label.cursor_pointer().on_mouse_down(
                                MouseButton::Left,
                                move |_, w, cx| {
                                    focus(w, cx);
                                },
                            )
                        }),
                );
                let toggle = self.local_key_button(
                    format!("definition-toggle-{id}").into(),
                    at,
                    &edge.function_id,
                    source,
                    local && can_key,
                );
                row = row.child(
                    compact::button(Button::new(SharedString::from(format!(
                        "definition-key-{id}"
                    ))))
                    .label(axis::number(value.into()))
                    .tooltip(description.clone())
                    .disabled(!can_key)
                    .on_click(move |_, w, cx| {
                        let call = id.clone();
                        confirm_action(
                            owner.clone(),
                            target.clone(),
                            title.clone(),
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
                row = row.child(toggle);
                if let FunctionDef::Curve(curve) = def {
                    row = row.children(function_curve::tools(
                        self.owner.clone(),
                        at,
                        &edge.function_id,
                        curve,
                        1.,
                        can_key,
                        cx,
                    ));
                }
                channels.track(&name, row.w_full(), || {
                    self.curve_track(
                        at,
                        &edge.function_id,
                        source,
                        (-f32::MAX, f32::MAX),
                        can_key && program.caller_count(&edge.function_id) == 1,
                        None,
                        &self.view,
                        cx,
                    )
                });
                continue;
            }
            row = row.child(label);
            if let Some(value) = sampled {
                row = row.child(value.to_string());
            }
            if address.view.axis.is_none() {
                channels.push(&name, 26., row);
            } else {
                channels.properties(&edge.id, &name, name.clone(), row);
            }
        }
        if !view.path.is_empty()
            && let Ok(outputs) = editor.definition_samples(true)
        {
            for (id, sample) in outputs {
                if let Some(value) = sample.scalar() {
                    channels.properties(
                        &format!("output-{id}"),
                        &id,
                        t!("timeline.call_context"),
                        grid_row(24.).child(format!(
                            "{}  ·  {id}   {value}",
                            t!("timeline.call_context")
                        )),
                    );
                }
            }
        }
    }
}
