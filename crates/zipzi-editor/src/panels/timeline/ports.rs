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
        Domain::Seconds { .. } | Domain::Weight => 0.,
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
    pub(super) fn template_menu(
        &self,
        model: &DocumentState,
        address: &Address,
        enabled: bool,
    ) -> Option<AnyElement> {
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
                Some((id.clone(), template.name.clone(), args, defaults))
            })
            .collect();
        if choices.is_empty() {
            return None;
        }
        let address = address.clone();
        let owner = self.owner.clone();
        Some(
            action_button(Button::new("function-add-definition"), IconName::GitBranch)
                .label(t!("timeline.insert_function"))
                .tooltip(t!("timeline.call_add"))
                .disabled(!enabled)
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = compact::menu(menu);
                    for (id, title, args, description) in &choices {
                        let address = address.clone();
                        let owner = owner.clone();
                        let (id, title, args, description) =
                            (id.clone(), title.clone(), args.clone(), description.clone());
                        let item = SharedString::from(format!("add-definition-{id}"));
                        let name = title.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(item.clone()).test_support().child(name.clone())
                            })
                            .on_click(move |_, w, cx| {
                                let command = FunctionEdit::AddCall {
                                    owner: address.view.definition.clone(),
                                    id: uuid::Uuid::new_v4().to_string(),
                                    function: id.clone(),
                                    arguments: args.clone(),
                                    outputs: None,
                                };
                                confirm(
                                    owner.clone(),
                                    address.clone(),
                                    title.clone(),
                                    description.clone(),
                                    Field::Confirm,
                                    move |_| Ok(command.clone()),
                                    w,
                                    cx,
                                );
                            }),
                        );
                    }
                    menu
                })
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
        let FunctionDef::Composite(child) = program.definition(&edge.function_id)? else {
            return None;
        };
        let mut values = address.view.fixed.clone();
        values.insert(address.view.axis.id.clone(), address.at);
        let args = program
            .arguments_at(
                &address.view.definition,
                &values,
                std::slice::from_ref(&edge.id),
            )
            .ok()?;
        let mut row = div().flex().gap_1().items_center().flex_shrink_0();
        for port in &child.inputs {
            let unit = port.domain.unit();
            // Enumerate compatible outputs only when this port is opened.
            let catalog = model.clone();
            let at = address.clone();
            let call = edge.id.clone();
            let host = self.owner.clone();
            let port_id = port.id.clone();
            let name = port.name.clone();
            let value = args[&port.id];
            let scale = scale(port.domain);
            let (lo, hi) = super::definition::bounds(port.domain);
            let numeric = Field::Number(value * scale, lo * scale, hi * scale);
            let reading = axis::number((value * scale).into());
            let label = match edge.arguments[&port.id]
                .input()
                .and_then(|id| body.inputs.iter().find(|input| input.id == id))
            {
                Some(input) if input.name != port.name => {
                    format!("{} → {}  {reading}", input.name, port.name)
                }
                _ => format!("{} = {reading}", port.name),
            };
            let producer = mapping_curve(
                program,
                body,
                &edge.arguments[&port.id],
                &address.view.axis.id,
            )
            .filter(|(_, shared)| !shared)
            .map(|(source, _)| source.function_id.clone());
            let connected = matches!(edge.arguments[&port.id], Argument::Output { .. });
            let keyable = !connected || producer.is_some();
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
                                Field::Confirm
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
                                                    axis: at.view.axis.id.clone(),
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
