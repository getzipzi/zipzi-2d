//! Character control applications use the existing axis, scalar keys and Draft dialog.
use super::{
    calls::{Address, Field, confirm, confirm_batch},
    control_functions::grid_row,
    *,
};
use uuid::Uuid;
use zipzi_core::{
    document::ExpressionBlend as Blend,
    function::{
        Argument, CHARACTER_INSTANCE, ControlFrame, Domain, FunctionDef, FunctionEdit,
        FunctionValue, Unit,
    },
    state::DocumentState,
};

fn mode(blend: Blend) -> String {
    match blend {
        Blend::Add => t!("workspace.blend_add"),
        Blend::Multiply => t!("workspace.blend_multiply"),
        Blend::Overwrite => t!("workspace.blend_overwrite"),
    }
    .into_owned()
}

fn guid() -> String {
    Uuid::new_v4().to_string()
}

fn point(call: &str, axis: &str, unit: Unit, coordinate: f32, value: f32) -> FunctionEdit {
    FunctionEdit::ScalarKey {
        owner: CHARACTER_INSTANCE.into(),
        call: call.into(),
        axis: axis.into(),
        unit,
        coordinate,
        value,
    }
}

impl Timeline {
    pub(super) fn link_controls(&self, model: &DocumentState, address: &Address) -> AnyElement {
        let host = self.owner.clone();
        let at = address.clone();
        compact::header_button(Button::new("control-link"))
            .label(t!("timeline.control_link"))
            .disabled(model.parameter_order().len() < 2)
            .dropdown_menu(move |menu, _, cx| {
                let mut menu = compact::menu(menu);
                let Some(owner) = host.upgrade() else {
                    return menu;
                };
                let Some(doc) = owner.read(cx).editor.document() else {
                    return menu;
                };
                let model = doc.skeletal_document();
                let axis = &at.view.axis;
                let Domain::Control(domain) = axis.domain else {
                    return menu;
                };
                for id in model.parameter_order().iter().filter(|id| **id != axis.id) {
                    let Some(p) = model.parameter(id) else {
                        continue;
                    };
                    let range = p.maximum - p.minimum;
                    for (blend, reverse, lo, hi) in [
                        (Blend::Overwrite, false, p.minimum, p.maximum),
                        (Blend::Overwrite, true, p.maximum, p.minimum),
                        (Blend::Add, false, 0., range),
                        (Blend::Multiply, false, 1., 0.),
                    ] {
                        let name = if reverse {
                            t!("timeline.call_reverse").into_owned()
                        } else {
                            mode(blend)
                        };
                        let title = format!("{} · {name}", p.name);
                        let label = title.clone();
                        let description = format!(
                            "{}  {} … {}  →  {}  {} … {}",
                            axis.name, domain.minimum, domain.maximum, p.name, lo, hi
                        );
                        let item =
                            SharedString::from(format!("control-link-{id}-{blend:?}-{reverse}"));
                        let (host, at, target) = (host.clone(), at.clone(), id.clone());
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(item.clone()).test_support().child(label.clone())
                            })
                            .on_click(move |_, w, cx| {
                                let (target, axis) = (target.clone(), at.view.axis.id.clone());
                                confirm_batch(
                                    host.clone(),
                                    at.clone(),
                                    title.clone(),
                                    description.clone(),
                                    Field::Confirm,
                                    move |_| {
                                        let call = guid();
                                        let unit = if blend == Blend::Multiply {
                                            Unit::Ratio
                                        } else {
                                            Unit::Control
                                        };
                                        Ok(vec![
                                            point(&call, &axis, unit, domain.minimum, lo),
                                            point(&call, &axis, unit, domain.maximum, hi),
                                            FunctionEdit::ApplyControl {
                                                id: guid(),
                                                call,
                                                output: "value".into(),
                                                parameter: target.clone(),
                                                blend,
                                                weight: FunctionValue::Constant {
                                                    unit: Unit::Weight,
                                                    value: 1.,
                                                },
                                            },
                                        ])
                                    },
                                    w,
                                    cx,
                                );
                            }),
                        );
                    }
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn control_link_rows(
        &self,
        model: &DocumentState,
        at: &Address,
        frame: &ControlFrame,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let Some(program) = model.function_program() else {
            return rows;
        };
        let Some(FunctionDef::Composite(root)) = program.definition(CHARACTER_INSTANCE) else {
            return rows;
        };
        let axis = &at.view.axis.id;
        let direct = self
            .owner
            .upgrade()
            .is_some_and(|o| o.read(cx).editor.function_editor_enabled());
        let mut drawn = std::collections::HashSet::new();
        let mut previous = HashMap::new();
        for item in &frame.contributions {
            let prior = previous.insert(&item.parameter, &item.application);
            let Some(app) = model
                .function_applications(CHARACTER_INSTANCE)
                .find(|a| a.id == item.application)
            else {
                continue;
            };
            let Some(export) = root.outputs.iter().find(|e| e.id == app.output_id) else {
                continue;
            };
            let Some(producer) = root.calls.iter().find(|c| c.id == export.call_id) else {
                continue;
            };
            // A motion mapping reads its axis through a local time curve.
            let input = producer.arguments.values().find_map(|arg| match arg {
                Argument::Input(id) => Some(id.as_str()),
                Argument::Output { call_id, .. } => root
                    .calls
                    .iter()
                    .find(|c| c.id == *call_id)?
                    .arguments
                    .values()
                    .find_map(Argument::input),
                _ => None,
            });
            let reads = input == Some(axis.as_str());
            if !reads && item.parameter != *axis {
                continue;
            }
            let Some(p) = model.parameter(&item.parameter) else {
                continue;
            };
            let title = format!("{} · {}", p.name, mode(item.blend));
            let desc = format!(
                "{title}    {} → {}",
                axis::number(item.before.into()),
                axis::number(item.after.into())
            );
            let mut row = grid_row(26.)
                .id(SharedString::from(format!("control-result-{}", app.id)))
                .test_support()
                .child(desc.clone());
            if direct
                && reads
                && let Some(FunctionDef::Curve(curve)) = program.definition(&producer.function_id)
                && curve.signature.is_some()
                && program.caller_count(&producer.function_id) == 1
                && drawn.insert(&producer.function_id)
            {
                let limits = match item.blend {
                    Blend::Overwrite => (p.minimum, p.maximum),
                    Blend::Add => (p.minimum - p.maximum, p.maximum - p.minimum),
                    Blend::Multiply => (-f32::MAX, f32::MAX),
                };
                rows.push(
                    grid_row(64.)
                        .child(title.clone())
                        .children(function_curve::tools(
                            self.owner.clone(),
                            at,
                            &producer.function_id,
                            curve,
                            1.,
                            true,
                        ))
                        .child(self.scalar_plot(at, &producer.function_id, curve, limits, true, cx))
                        .into_any_element(),
                );
            }
            let id = &app.id;
            // A shared source edits the definition named by the sampled path.
            // Keep the local weight curve in the caller.
            let mut owner = CHARACTER_INSTANCE;
            let mut leaf = producer;
            let mut valid = true;
            for step in item.source.path.iter().skip(1) {
                let Some(FunctionDef::Composite(parent)) = program.definition(&leaf.function_id)
                else {
                    valid = false;
                    break;
                };
                let Some(child) = parent.calls.iter().find(|c| c.id == *step) else {
                    valid = false;
                    break;
                };
                owner = &leaf.function_id;
                leaf = child;
            }
            if reads
                && valid
                && (owner == CHARACTER_INSTANCE || model.function_catalog().contains_key(owner))
                && let Some(FunctionDef::Curve(curve)) = program.definition(&leaf.function_id)
                && let Some(port) = leaf
                    .arguments
                    .get(&curve.input_id)
                    .and_then(Argument::input)
                && let Some(sig) = curve.signature
                && let Some(&x) = item.source.arguments.get(&curve.input_id)
            {
                let value = item.source.scalar().unwrap_or(curve.initial.value);
                let caption = match model.function_catalog().get(owner) {
                    Some(template) => format!("{} › {}", template.name, leaf.id),
                    None => title.clone(),
                };
                let (host, at, call, axis, owner) = (
                    self.owner.clone(),
                    at.clone(),
                    leaf.id.clone(),
                    port.to_owned(),
                    owner.to_owned(),
                );
                let (min, max) = match item.blend {
                    Blend::Overwrite => (p.minimum, p.maximum),
                    Blend::Add => (p.minimum - p.maximum, p.maximum - p.minimum),
                    Blend::Multiply => (-f32::MAX, f32::MAX),
                };
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-key-{id}"
                    ))))
                    .label(format!(
                        "{}  {}",
                        t!("timeline.keyform"),
                        axis::number(value.into())
                    ))
                    .on_click(move |_, w, cx| {
                        let (call, axis, owner) = (call.clone(), axis.clone(), owner.clone());
                        confirm(
                            host.clone(),
                            at.clone(),
                            caption.clone(),
                            format!("{} = {}", at.view.axis.name, x),
                            Field::Number(value, min, max),
                            move |s| {
                                Ok(FunctionEdit::ScalarKey {
                                    owner: owner.clone(),
                                    call: call.clone(),
                                    axis: axis.clone(),
                                    unit: sig.output,
                                    coordinate: x,
                                    value: s.parse()?,
                                })
                            },
                            w,
                            cx,
                        );
                    }),
                );
            }
            if !reads
                && let Some(input) = input
                && let Some(source) = model.parameter(input)
            {
                let (host, doc, source_id) = (self.owner.clone(), at.document, source.id.clone());
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-source-{id}"
                    ))))
                    .label(format!("← {}", source.name))
                    .on_click(move |_, w, cx| {
                        let _ =
                            host.update(cx, |v, cx| v.show_parameter_axis(doc, &source_id, w, cx));
                    }),
                );
            }
            let w = item.weight.unwrap_or(0.);
            let dynamic = app.control.as_ref().and_then(|mix| match &mix.weight {
                Argument::Output { call_id, .. } => Some(call_id.clone()),
                _ => None,
            });
            let owner = self.owner.clone();
            let edit = FunctionEdit::ApplyControl {
                id: id.clone(),
                call: producer.id.clone(),
                output: export.output_id.clone(),
                parameter: p.id.clone(),
                blend: item.blend,
                weight: FunctionValue::Constant {
                    unit: Unit::Weight,
                    value: w,
                },
            };
            for keyed in [false, true] {
                if keyed && !reads || !keyed && dynamic.is_some() {
                    continue;
                }
                let weight = dynamic.clone();
                if let Some(call) = &weight
                    && !root.calls.iter().any(|c| {
                        c.id == *call
                            && c.arguments.get("x").and_then(Argument::input) == Some(axis)
                            && matches!(
                                program.definition(&c.function_id),
                                Some(FunctionDef::Curve(_))
                            )
                    })
                {
                    continue;
                }
                let label = if keyed {
                    t!("timeline.control_key_weight")
                } else {
                    t!("timeline.control_weight")
                };
                let (host, at, edit, caption) =
                    (owner.clone(), at.clone(), edit.clone(), title.clone());
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-weight-{id}-{keyed}"
                    ))))
                    .label(if keyed && weight.is_none() {
                        label.into_owned()
                    } else {
                        format!("{label}  {}", axis::number(w.into()))
                    })
                    .on_click(move |_, window, cx| {
                        let (edit, axis, x, weight) =
                            (edit.clone(), at.view.axis.id.clone(), at.at, weight.clone());
                        confirm_batch(
                            host.clone(),
                            at.clone(),
                            caption.clone(),
                            t!("timeline.control_weight").into_owned(),
                            Field::Number(w, 0., 1.),
                            move |text| {
                                let mut edit = edit.clone();
                                let value = text.parse()?;
                                let FunctionEdit::ApplyControl { weight: arg, .. } = &mut edit
                                else {
                                    unreachable!()
                                };
                                if keyed {
                                    let call = weight.clone().unwrap_or_else(guid);
                                    *arg = FunctionValue::Output {
                                        call: call.clone(),
                                        output: "value".into(),
                                    };
                                    Ok(vec![point(&call, &axis, Unit::Weight, x, value), edit])
                                } else {
                                    *arg = FunctionValue::Constant {
                                        unit: Unit::Weight,
                                        value,
                                    };
                                    Ok(vec![edit])
                                }
                            },
                            window,
                            cx,
                        );
                    }),
                );
            }
            if let Some(before) = prior {
                let (host, at, id, before, desc) = (
                    owner.clone(),
                    at.clone(),
                    id.clone(),
                    before.clone(),
                    desc.clone(),
                );
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-up-{id}"
                    ))))
                    .label("↑")
                    .tooltip(t!("authoring.move_up"))
                    .on_click(move |_, w, cx| {
                        let (id, before) = (id.clone(), before.clone());
                        confirm(
                            host.clone(),
                            at.clone(),
                            t!("authoring.move_up").into_owned(),
                            desc.clone(),
                            Field::Confirm,
                            move |_| {
                                Ok(FunctionEdit::MoveControl {
                                    id: id.clone(),
                                    before: Some(before.clone()),
                                })
                            },
                            w,
                            cx,
                        );
                    }),
                );
            }
            let (id, at) = (id.clone(), at.clone());
            row = row.child(
                compact::header_button(Button::new(SharedString::from(format!(
                    "control-remove-{id}"
                ))))
                .label(t!("timeline.control_disconnect"))
                .on_click(move |_, w, cx| {
                    let id = id.clone();
                    confirm(
                        owner.clone(),
                        at.clone(),
                        t!("timeline.control_disconnect").into_owned(),
                        desc.clone(),
                        Field::Confirm,
                        move |_| Ok(FunctionEdit::RemoveControl { id: id.clone() }),
                        w,
                        cx,
                    );
                }),
            );
            rows.push(row.into_any_element());
        }
        rows
    }
}
