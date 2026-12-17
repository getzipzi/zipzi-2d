//! Wiring is local to a composite. Only unit-compatible sources appear in a
//! port menu. The hosted draft checks cycles, domains and output ownership.
use super::{
    calls::{Address, Field, confirm},
    *,
};
use zipzi_core::{
    function::{
        Argument, Call, Composite, Domain, FunctionArgument, FunctionDef, FunctionEdit,
        FunctionProgram, FunctionValue, Input, Unit,
    },
    state::DocumentState,
};

/// A reusable or exported producer remains visible, but editing it needs
/// explicit navigation to the shared source.
pub(super) fn mapping_curve<'a>(
    program: &FunctionProgram,
    body: &'a Composite,
    argument: &Argument,
    axis: &str,
) -> Option<(&'a Call, bool)> {
    let Argument::Output { call_id, output_id } = argument else {
        return None;
    };
    let source = body.calls.iter().find(|c| c.id == *call_id)?;
    let FunctionDef::Curve(curve) = program.definition(&source.function_id)? else {
        return None;
    };
    if curve.output_id != *output_id
        || curve.signature.is_none()
        || source.arguments.get(&curve.input_id)?.input() != Some(axis)
    {
        return None;
    }
    let shared = program.caller_count(&source.function_id) > 1
        || body.outputs.iter().any(|o| o.call_id == *call_id)
        || body
            .calls
            .iter()
            .flat_map(|c| c.arguments.values())
            .filter(|a| matches!(a,Argument::Output{call_id:id,..} if id==call_id))
            .nth(1)
            .is_some();
    Some((source, shared))
}

fn compatible_sources(
    model: &DocumentState,
    owner: &str,
    call: &str,
    unit: Unit,
) -> Vec<(String, FunctionValue)> {
    let Some(program) = model.function_program() else {
        return vec![];
    };
    let Some(FunctionDef::Composite(body)) = program.definition(owner) else {
        return vec![];
    };
    let mut sources = vec![];
    for input in body.inputs.iter().filter(|i| i.domain.unit() == unit) {
        sources.push((
            input.name.clone(),
            FunctionValue::Input {
                input: input.id.clone(),
            },
        ));
    }
    for source in body.calls.iter().filter(|c| c.id != call) {
        let name = model
            .function_catalog()
            .get(&source.function_id)
            .map(|t| &t.name)
            .unwrap_or(&source.id);
        for (output, kind) in program.sampleable_scalar_outputs(owner, &source.id) {
            if kind == unit {
                sources.push((
                    format!("{name} · {output}"),
                    FunctionValue::Output {
                        call: source.id.clone(),
                        output: output.into(),
                    },
                ));
            }
        }
    }
    sources
}

fn default_value(input: &Input) -> f32 {
    match input.domain {
        Domain::Control(d) | Domain::Degrees(d) => d.default_value,
        Domain::Seconds { .. } | Domain::Weight | Domain::Value { .. } => 0.,
    }
}

pub(super) fn scale(domain: Domain) -> f32 {
    if let Domain::Seconds { fps, .. } = domain {
        fps
    } else {
        1.
    }
}

impl FunctionEditor {
    pub(super) fn template_items(
        &self,
        model: &DocumentState,
        address: &Address,
    ) -> Option<impl Fn(PopupMenu) -> PopupMenu + use<>> {
        let program = model.function_program()?;
        let choices: Vec<_> = model
            .function_catalog()
            .iter()
            .filter_map(|(id, template)| {
                if id == &address.view.definition {
                    return None;
                }
                let FunctionDef::Composite(body) = program.definition(id)? else {
                    return None;
                };
                let args = body
                    .inputs
                    .iter()
                    .map(|port| FunctionArgument {
                        port: port.id.clone(),
                        value: FunctionValue::Constant {
                            unit: port.domain.unit(),
                            value: default_value(port),
                        },
                    })
                    .collect::<Vec<_>>();
                let defaults = body
                    .inputs
                    .iter()
                    .map(|p| format!("{} = {}", p.name, default_value(p) * scale(p.domain)))
                    .collect::<Vec<_>>()
                    .join(", ");
                Some((
                    id.clone(),
                    template.name.clone(),
                    args,
                    defaults,
                    template.applications.len(),
                ))
            })
            .collect();
        if choices.is_empty() {
            return None;
        }
        let address = address.clone();
        let owner = self.owner.clone();
        Some(move |mut menu: PopupMenu| {
            for (id, title, args, description, count) in &choices {
                for apply in [false, true] {
                    if apply && *count == 0 {
                        continue;
                    }
                    let address = address.clone();
                    let owner = owner.clone();
                    let (id, title, args, description) =
                        (id.clone(), title.clone(), args.clone(), description.clone());
                    let item = SharedString::from(if apply {
                        format!("add-preset-{id}")
                    } else {
                        format!("add-definition-{id}")
                    });
                    let description = if apply {
                        format!(
                            "{} · {} ({count})",
                            description,
                            t!("timeline.apply_preset")
                        )
                    } else if *count == 0 {
                        format!("{} · {}", description, t!("timeline.no_presets"))
                    } else {
                        format!("{} · {}", description, t!("timeline.values_only"))
                    };
                    let name = format!(
                        "{} · {}   {}",
                        t!("timeline.insert_function"),
                        title,
                        description
                    );
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div().id(item.clone()).test_support().child(name.clone())
                        })
                        .on_click(move |_, w, cx| {
                            let call = uuid::Uuid::new_v4().to_string();
                            let command = FunctionEdit::AddCall {
                                owner: address.view.definition.clone(),
                                id: call.clone(),
                                function: id.clone(),
                                arguments: args.clone(),
                            };
                            let mut edits = vec![command];
                            if apply {
                                edits.push(FunctionEdit::ApplyPreset {
                                    owner: address.view.definition.clone(),
                                    call,
                                    source_instance: None,
                                    presets: None,
                                });
                            }
                            address.apply(&owner, edits, w, cx);
                        }),
                    );
                }
            }
            menu
        })
    }

    pub(super) fn template_menu(
        &self,
        model: &DocumentState,
        address: &Address,
        enabled: bool,
    ) -> Option<AnyElement> {
        let items = self.template_items(model, address)?;
        Some(
            action_button(Button::new("function-add-definition"), IconName::GitBranch)
                .label(t!("timeline.insert_function"))
                .tooltip(t!("timeline.call_add"))
                .disabled(!enabled)
                .dropdown_menu(move |menu, _, _| items(compact::menu(menu)))
                .into_any_element(),
        )
    }

    pub(super) fn port_controls(
        &self,
        model: &DocumentState,
        address: &Address,
        edge: &Call,
        enabled: bool,
    ) -> Option<AnyElement> {
        let program = model.function_program()?;
        let FunctionDef::Composite(body) = program.definition(&address.view.definition)? else {
            return None;
        };
        let child = program.definition(&edge.function_id)?;
        if !matches!(child, FunctionDef::Composite(_) | FunctionDef::ScalarOp(_)) {
            return None;
        }
        let mut values = address.view.fixed.clone();
        if let Some(axis) = &address.view.axis {
            values.insert(axis.id.clone(), address.at);
        }
        let args = program
            .arguments_at(
                &address.view.definition,
                &values,
                std::slice::from_ref(&edge.id),
            )
            .ok()?;
        let mut row = div().flex().gap_1().items_center().flex_shrink_0();
        for (id, unit) in program.scalar_inputs(&edge.function_id) {
            let declaration = match child {
                FunctionDef::Composite(c) => c.inputs.iter().find(|p| p.id == id),
                _ => None,
            };
            let catalog = model.clone();
            let at = address.clone();
            let call = edge.id.clone();
            let host = self.owner.clone();
            let port_id = id.to_owned();
            let name = declaration.map_or_else(|| port_id.clone(), |p| p.name.clone());
            let value = args[id];
            let scale = declaration.map_or(1., |p| scale(p.domain));
            let (lo, hi) = declaration.map_or_else(
                || super::scalar::bounds(unit),
                |p| super::definition::bounds(p.domain),
            );
            let numeric = Field::Number(value * scale, lo * scale, hi * scale);
            let reading = axis::number((value * scale).into());
            let source = match &edge.arguments[id] {
                Argument::Input(id) => body
                    .inputs
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.name.clone()),
                Argument::Output { call_id, output_id } if declaration.is_none() => {
                    Some(format!("{call_id}.{output_id}"))
                }
                _ => None,
            };
            let label = match source {
                Some(source) if source != name => format!("{source} → {name}  {reading}"),
                _ => format!("{name} = {reading}"),
            };
            let producer = address
                .view
                .axis
                .as_ref()
                .and_then(|axis| mapping_curve(program, body, &edge.arguments[id], &axis.id))
                .filter(|(_, shared)| !shared)
                .map(|(source, _)| source.function_id.clone());
            let connected = matches!(edge.arguments[id], Argument::Output { .. });
            let keyable = address.view.axis.is_some()
                && declaration.is_some()
                && (!connected || producer.is_some());
            let id = SharedString::from(format!("function-port-{call}-{port_id}"));
            row = row.child(
                compact::button(Button::new(id))
                    .icon(IconName::SlidersHorizontal)
                    .label(label)
                    .disabled(!enabled)
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = compact::menu(menu);
                        let mut actions =
                            vec![(t!("timeline.call_fixed").into_owned(), None, false)];
                        if keyable {
                            actions.push((
                                if connected {
                                    t!("timeline.call_local")
                                } else {
                                    t!("timeline.call_create_curve")
                                }
                                .into_owned(),
                                None,
                                true,
                            ));
                        }
                        actions.extend(
                            compatible_sources(&catalog, &at.view.definition, &call, unit)
                                .iter()
                                .map(|(name, value)| (name.clone(), Some(value.clone()), false)),
                        );
                        for (index, (label, source, key)) in actions.into_iter().enumerate() {
                            let (address, host, call, port, name, curve) = (
                                at.clone(),
                                host.clone(),
                                call.clone(),
                                port_id.clone(),
                                name.clone(),
                                producer.clone(),
                            );
                            let field = if source.is_some() {
                                Field::Immediate
                            } else {
                                numeric.clone()
                            };
                            let item = SharedString::from(format!("argument-choice-{index}"));
                            let title = label.clone();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id(item.clone()).test_support().child(label.clone())
                                })
                                .on_click(move |_, w, cx| {
                                    let (at, call, port, source, curve) = (
                                        address.clone(),
                                        call.clone(),
                                        port.clone(),
                                        source.clone(),
                                        curve.clone(),
                                    );
                                    confirm(
                                        host.clone(),
                                        address.clone(),
                                        title.clone(),
                                        name.clone(),
                                        field.clone(),
                                        move |text| {
                                            let owner = at.view.definition.clone();
                                            if key {
                                                return Ok(FunctionEdit::ArgumentKey {
                                                    owner,
                                                    call: call.clone(),
                                                    port: port.clone(),
                                                    axis: at.axis().id.clone(),
                                                    create: curve.is_none(),
                                                    curve: curve.clone().unwrap_or_else(|| {
                                                        uuid::Uuid::new_v4().to_string()
                                                    }),
                                                    coordinate: at.at,
                                                    value: text.parse::<f32>()? / scale,
                                                });
                                            }
                                            let value = match &source {
                                                Some(source) => source.clone(),
                                                None => FunctionValue::Constant {
                                                    unit,
                                                    value: text.parse::<f32>()? / scale,
                                                },
                                            };
                                            Ok(FunctionEdit::SetArgument {
                                                owner,
                                                call: call.clone(),
                                                argument: FunctionArgument {
                                                    port: port.clone(),
                                                    value,
                                                },
                                            })
                                        },
                                        w,
                                        cx,
                                    );
                                }),
                            );
                        }
                        menu
                    }),
            );
        }
        Some(row.into_any_element())
    }
}
