//! Character control applications use the existing axis, scalar keys and Draft dialog.
use super::{
    calls::{Address, Field, confirm_batch},
    control_functions::grid_row,
    *,
};
use gpui_kit::{base::StyledExt as _, component::Icon};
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

impl FunctionEditor {
    pub(super) fn link_controls(&self, model: &DocumentState, address: &Address) -> AnyElement {
        let host = self.owner.clone();
        let at = address.clone();
        action_button(Button::new("control-link"), IconName::Link)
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
        channels: &mut Channels,
        model: &DocumentState,
        at: &Address,
        frame: &ControlFrame,
        cx: &Context<Self>,
    ) {
        let Some(program) = model.function_program() else {
            return;
        };
        let Some(FunctionDef::Composite(root)) = program.definition(CHARACTER_INSTANCE) else {
            return;
        };
        let axis = &at.view.axis.id;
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
            let mut result = div()
                .id(SharedString::from(format!("control-result-{}", app.id)))
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .w_full()
                .child(
                    Icon::new(IconName::Link)
                        .small()
                        .text_color(cx.theme().primary),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_semibold()
                        .child(p.name.clone()),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} →", axis::number(item.before.into()))),
                )
                .child(
                    div()
                        .text_color(cx.theme().primary)
                        .font_semibold()
                        .child(axis::number(item.after.into())),
                );
            let mut row = grid_row(30.).gap_1();
            let id = &app.id;
            // A shared source edits the definition named by the sampled path.
            // Keep the local weight curve in the caller.
            let mut owner = CHARACTER_INSTANCE;
            let mut path = vec![producer];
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
                path.push(child);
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
                    Some(template) => format!("{} → {}", template.name, p.name),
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
                row = row.child(super::driver_number::DriverNumber {
                    owner: host,
                    timeline: self.id,
                    address: at,
                    id: format!("control-key-{id}"),
                    label: caption,
                    value,
                    range: (min, max),
                    edit: Rc::new(move |value| FunctionEdit::ScalarKey {
                        owner: owner.clone(),
                        call: call.clone(),
                        axis: axis.clone(),
                        unit: sig.output,
                        coordinate: x,
                        value,
                    }),
                });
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
            if item.blend == Blend::Multiply {
                result = result.child(div().child(mode(item.blend)));
            } else {
                let mut change = edit.clone();
                if let FunctionEdit::ApplyControl { weight, .. } = &mut change
                    && let Some(control) = &app.control
                {
                    *weight = match &control.weight {
                        Argument::Input(input) => FunctionValue::Input {
                            input: input.clone(),
                        },
                        Argument::Output { call_id, output_id } => FunctionValue::Output {
                            call: call_id.clone(),
                            output: output_id.clone(),
                        },
                        Argument::Constant { unit, value } => FunctionValue::Constant {
                            unit: *unit,
                            value: *value,
                        },
                    };
                }
                let host = owner.clone();
                let address = at.clone();
                let blend = item.blend;
                result = result.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "driver-blend-{id}"
                    ))))
                    .ghost()
                    .label(mode(blend))
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = compact::menu(menu);
                        for choice in [Blend::Overwrite, Blend::Add] {
                            let mut change = change.clone();
                            if let FunctionEdit::ApplyControl { blend, .. } = &mut change {
                                *blend = choice;
                            }
                            let (address, host) = (address.clone(), host.clone());
                            menu = menu.item(
                                PopupMenuItem::new(mode(choice))
                                    .checked(choice == blend)
                                    .on_click(move |_, w, cx| {
                                        if choice != blend {
                                            address.apply(&host, vec![change.clone()], w, cx);
                                        }
                                    }),
                            );
                        }
                        menu
                    }),
                );
            }
            let direct = app
                .control
                .as_ref()
                .is_some_and(|mix| matches!(mix.weight, Argument::Constant { .. }));
            let local = dynamic.as_ref().filter(|call| {
                root.calls.iter().any(|c| {
                    c.id == **call
                        && c.arguments.get("x").and_then(Argument::input) == Some(axis)
                        && program.caller_count(&c.function_id) == 1
                        && matches!(
                            program.definition(&c.function_id),
                            Some(FunctionDef::Curve(_))
                        )
                })
            });
            if direct || local.is_some() {
                let base = edit.clone();
                let curve = local.cloned();
                let port = axis.clone();
                let x = at.at;
                row = row.child(div().child(t!("timeline.control_weight"))).child(
                    super::driver_number::DriverNumber {
                        owner: owner.clone(),
                        timeline: self.id,
                        address: at.clone(),
                        id: format!(
                            "control-weight-{id}-{}",
                            if direct { "false" } else { "curve" }
                        ),
                        label: t!("timeline.control_weight").into_owned(),
                        value: w,
                        range: (0., 1.),
                        edit: Rc::new(move |value| {
                            if let Some(call) = &curve {
                                return point(call, &port, Unit::Weight, x, value);
                            }
                            let mut edit = base.clone();
                            if let FunctionEdit::ApplyControl { weight, .. } = &mut edit {
                                *weight = FunctionValue::Constant {
                                    unit: Unit::Weight,
                                    value,
                                };
                            }
                            edit
                        }),
                    },
                );
            } else {
                row = row.child(div().child(format!(
                    "{}  {}  ↗ {}",
                    t!("timeline.control_weight"),
                    axis::number(w.into()),
                    dynamic.as_deref().unwrap_or("")
                )));
            }
            if reads && (direct || local.is_some()) {
                let weight = local.cloned();
                let (host, at) = (owner.clone(), at.clone());
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-weight-{id}-true"
                    ))))
                    .ghost()
                    .icon(IconName::Diamond)
                    .tooltip(t!("timeline.control_key_weight"))
                    .on_click(move |_, window, cx| {
                        let call = weight.clone().unwrap_or_else(guid);
                        let mut edits =
                            vec![point(&call, &at.view.axis.id, Unit::Weight, at.at, w)];
                        if weight.is_none() {
                            let mut edit = edit.clone();
                            if let FunctionEdit::ApplyControl { weight, .. } = &mut edit {
                                *weight = FunctionValue::Output {
                                    call,
                                    output: "value".into(),
                                };
                            }
                            edits.push(edit);
                        }
                        at.apply(&host, edits, window, cx);
                    }),
                );
            }
            if let Some(before) = prior {
                let (host, at, id, before) =
                    (owner.clone(), at.clone(), id.clone(), before.clone());
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-up-{id}"
                    ))))
                    .ghost()
                    .icon(IconName::ArrowUp)
                    .tooltip(t!("authoring.move_up"))
                    .on_click(move |_, w, cx| {
                        at.apply(
                            &host,
                            vec![FunctionEdit::MoveControl {
                                id: id.clone(),
                                before: Some(before.clone()),
                            }],
                            w,
                            cx,
                        );
                    }),
                );
            }
            let (id, remove_at) = (id.clone(), at.clone());
            let label = desc.clone();
            row = row.child(
                compact::header_button(Button::new(SharedString::from(format!(
                    "control-remove-{id}"
                ))))
                .ghost()
                .icon(IconName::Trash)
                .accessibility_label(t!("timeline.control_disconnect").into_owned())
                .tooltip(t!("timeline.control_disconnect"))
                .on_click(move |_, w, cx| {
                    remove_at.apply(
                        &owner,
                        vec![FunctionEdit::RemoveControl { id: id.clone() }],
                        w,
                        cx,
                    );
                }),
            );
            channels.properties(&app.id, &label, result, row);
            // A child's keys have the caller's coordinates only when every
            // argument on the path forwards the very same input. Never draw
            // a remapped source against the caller's ruler.
            if valid
                && reads
                && let Some(FunctionDef::Curve(curve)) = program.definition(&leaf.function_id)
                && curve.signature.is_some()
                && path
                    .iter()
                    .rev()
                    .try_fold(curve.input_id.as_str(), |input, edge| {
                        edge.arguments.get(input)?.input()
                    })
                    == Some(axis.as_str())
                && drawn.insert(&leaf.function_id)
            {
                let local = path.len() == 1 && program.caller_count(&leaf.function_id) == 1;
                let limits = match item.blend {
                    Blend::Overwrite => (p.minimum, p.maximum),
                    Blend::Add => (p.minimum - p.maximum, p.maximum - p.minimum),
                    Blend::Multiply => (-f32::MAX, f32::MAX),
                };
                let caption = model
                    .function_catalog()
                    .get(&producer.function_id)
                    .map(|source| format!("{} → {}", source.name, p.name))
                    .unwrap_or(title);
                channels.track(
                    &caption,
                    grid_row(ROW)
                        .w_full()
                        .gap_1()
                        .child(
                            Icon::default()
                                .data(include_bytes!("../../../assets/icons/bezier-curve.svg"))
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(div().min_w_0().flex_1().truncate().child(caption.clone()))
                        .when(!local, |line| {
                            line.child(
                                Icon::new(IconName::Lock)
                                    .xsmall()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                        .children(
                            local
                                .then(|| {
                                    function_curve::tools(
                                        self.owner.clone(),
                                        at,
                                        &leaf.function_id,
                                        curve,
                                        1.,
                                        true,
                                        cx,
                                    )
                                })
                                .flatten(),
                        ),
                    || {
                        self.curve_track(
                            at,
                            &leaf.function_id,
                            curve,
                            limits,
                            local,
                            None,
                            &self.view,
                            cx,
                        )
                    },
                );
            }
        }
    }
}
