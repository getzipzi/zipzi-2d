//! Operators are ordinary local calls. Their operands use the same port
//! editor as child functions, with no implicit scene target.
use super::{
    calls::{Address, Field, confirm_batch, confirm_operation},
    control_functions::grid_row,
    *,
};
use uuid::Uuid;
use zipzi_core::{
    function::{Domain, FunctionArgument, FunctionEdit, FunctionValue, Input, ScalarOp, Unit},
    state::DocumentState,
};

pub(super) fn bounds(unit: Unit) -> (f32, f32) {
    match unit {
        Unit::Weight => (0., 1.),
        Unit::Seconds => (0., f32::MAX),
        _ => (-f32::MAX, f32::MAX),
    }
}

pub(super) fn unit_name(unit: Unit) -> String {
    match unit {
        Unit::Control => t!("timeline.scalar_control"),
        Unit::Weight => t!("timeline.scalar_weight"),
        Unit::Ratio => t!("timeline.scalar_ratio"),
        Unit::Degrees => t!("timeline.scalar_degrees"),
        Unit::Seconds => t!("timeline.scalar_seconds"),
        Unit::Distance => t!("timeline.scalar_distance"),
    }
    .into_owned()
}

pub(super) fn label(op: ScalarOp) -> String {
    use ScalarOp::*;
    match op {
        Periodic { .. } => t!("timeline.scalar_periodic"),
        Identity { .. } => t!("timeline.scalar_identity"),
        Constant { .. } => t!("timeline.scalar_constant"),
        Lerp { .. } => t!("timeline.scalar_lerp"),
        Add { .. } => t!("timeline.scalar_add"),
        Subtract { .. } => t!("timeline.scalar_subtract"),
        Multiply { .. } => t!("timeline.scalar_multiply"),
        Min { .. } => t!("timeline.scalar_min"),
        Max { .. } => t!("timeline.scalar_max"),
        Clamp { .. } => t!("timeline.scalar_clamp"),
        Remap { .. } => t!("timeline.scalar_remap"),
    }
    .into_owned()
}

fn operations(unit: Unit, input: Unit) -> Vec<ScalarOp> {
    use ScalarOp::*;
    let mut ops = vec![
        Lerp { unit },
        Min { unit },
        Max { unit },
        Clamp { unit },
        Remap { input, unit },
        Constant { unit, value: 0. },
        Identity { unit },
    ];
    if unit == Unit::Control {
        ops.push(Periodic {
            preset: zipzi_core::function::BreathDef::STANDARD,
        });
    }
    if !matches!(unit, Unit::Weight | Unit::Seconds) {
        ops.extend([Add { unit }, Subtract { unit }, Multiply { unit }]);
    }
    ops
}

fn insert(
    at: &Address,
    inputs: &[Input],
    op: ScalarOp,
    name: &str,
) -> anyhow::Result<Vec<FunctionEdit>> {
    let owner = &at.view.definition;
    let axis = at.view.axis.as_ref();
    let (op, id) = if let ScalarOp::Constant { unit, .. } = op {
        let value = name.parse::<f32>()?;
        (
            ScalarOp::Constant { unit, value },
            format!(
                "{} {value} · {}",
                label(op),
                &Uuid::new_v4().to_string()[..6]
            ),
        )
    } else {
        (op, name.trim().to_owned())
    };
    let arguments = op
        .ports()
        .map(|(port, unit)| {
            let axis_input = matches!(port, "x" | "a" | "time")
                && !matches!(op, ScalarOp::Lerp { .. })
                || port == "b" && matches!(op, ScalarOp::Lerp { .. });
            let input = if port == "k" {
                inputs.iter().find(|p| p.domain.unit() == Unit::Weight)
            } else if axis_input {
                axis.filter(|p| p.domain.unit() == unit)
                    .or_else(|| inputs.iter().find(|p| p.domain.unit() == unit))
            } else {
                None
            };
            let default = match port {
                "k" => 0.5,
                "to" | "max" | "end" => 1.,
                "a" if matches!(op, ScalarOp::Lerp { unit: Unit::Ratio }) => 1.,
                "b" if matches!(op, ScalarOp::Multiply { .. }) => 1.,
                _ => 0.,
            };
            FunctionArgument {
                port: port.into(),
                value: input.map_or(
                    FunctionValue::Constant {
                        unit,
                        value: default,
                    },
                    |p| FunctionValue::Input {
                        input: p.id.clone(),
                    },
                ),
            }
        })
        .collect();
    Ok(vec![
        FunctionEdit::AddScalarOp {
            owner: owner.clone(),
            id: id.clone(),
            function: Uuid::new_v4().to_string(),
            operation: op,
            arguments,
        },
        FunctionEdit::ExportOutput {
            owner: owner.clone(),
            id: id.clone(),
            call: id,
            output: ScalarOp::OUTPUT.into(),
        },
    ])
}

impl FunctionEditor {
    pub(super) fn scalar_tools(
        &self,
        model: &DocumentState,
        at: &Address,
        count: Option<usize>,
    ) -> Div {
        let owner = self.owner.clone();
        let addr = at.clone();
        let axis = at.view.axis.as_ref().map(|p| p.domain.unit());
        let count = count.map_or_else(|| "—".to_string(), |n| n.to_string());
        let add = compact::button(Button::new("definition-add-input"))
            .icon(IconName::Plus)
            .label(t!("timeline.scalar_add_input"))
            .on_click(move |_, w, cx| {
                let (owner, addr, count) = (owner.clone(), addr.clone(), count.clone());
                super::add::choices(
                    &owner.clone(),
                    &addr.clone(),
                    w,
                    cx,
                    t!("timeline.scalar_add_input").into(),
                    move |_| {
                        let mut rows = div();
                        let mut domains = vec![
                            Domain::Weight,
                            Domain::Seconds {
                                duration: 1.,
                                fps: 30.,
                                restricted_beziers: false,
                            },
                        ];
                        let default = zipzi_core::function::ControlDomain {
                            minimum: 0.,
                            maximum: 1.,
                            default_value: 0.,
                            decimal_places: 3,
                            repeat: false,
                        };
                        domains.extend([
                            Domain::Control(default),
                            Domain::Degrees(zipzi_core::function::ControlDomain {
                                minimum: -180.,
                                maximum: 180.,
                                ..default
                            }),
                        ]);
                        domains.extend(
                            [
                                Unit::Control,
                                Unit::Degrees,
                                Unit::Weight,
                                Unit::Seconds,
                                Unit::Ratio,
                                Unit::Distance,
                            ]
                            .map(|unit| Domain::Value { unit }),
                        );
                        for domain in domains {
                            let (host, at) = (owner.clone(), addr.clone());
                            let unit = domain.unit();
                            let name = unit_name(unit);
                            let (prefix, kind) = if domain.is_axis() {
                                ("type", t!("timeline.input_axis"))
                            } else {
                                ("value", t!("timeline.input_value"))
                            };
                            let key = SharedString::from(format!("input-{prefix}-{unit:?}"));
                            let label = format!("{kind} · {name}");
                            let count = count.clone();
                            rows = rows.child(super::add::choice(key, label, move |w, cx| {
                                let id = Uuid::new_v4().to_string();
                                let definition = at.view.definition.clone();
                                let initial = if unit == Unit::Weight { 0.5 } else { 0. };
                                confirm_operation(
                                    host.clone(),
                                    at.clone(),
                                    t!("timeline.scalar_add_input").into_owned(),
                                    format!(
                                        "{} · {} {initial} × {count}",
                                        unit_name(unit),
                                        t!("timeline.scalar_initial")
                                    ),
                                    Field::Name(name.clone()),
                                    move |doc, text| {
                                        doc.plan_function_input(
                                            &definition,
                                            Input {
                                                id: id.clone(),
                                                name: text.into(),
                                                domain,
                                            },
                                            initial,
                                        )
                                    },
                                    w,
                                    cx,
                                );
                            }));
                        }
                        rows
                    },
                )
            });
        let host = self.owner.clone();
        let at = at.clone();
        let Some(zipzi_core::function::FunctionDef::Composite(body)) =
            model.function_definition(&at.view.definition)
        else {
            return grid_row(30.);
        };
        let inputs = body.inputs.clone();
        let op = compact::button(Button::new("definition-add-operation"))
            .icon(IconName::Plus)
            .label(t!("timeline.scalar_add_op"))
            .on_click(move |_, w, cx| {
                let (host, at, inputs) = (host.clone(), at.clone(), inputs.clone());
                super::add::choices(
                    &host.clone(),
                    &at.clone(),
                    w,
                    cx,
                    t!("timeline.scalar_add_op").into(),
                    move |cx| {
                        let mut rows = div();
                        for unit in [
                            Unit::Control,
                            Unit::Ratio,
                            Unit::Weight,
                            Unit::Degrees,
                            Unit::Seconds,
                            Unit::Distance,
                        ] {
                            let (host, at, inputs) = (host.clone(), at.clone(), inputs.clone());
                            rows = rows.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(unit_name(unit)),
                            );
                            let mut group = div().flex().flex_wrap().gap_1();
                            for (index, op) in operations(
                                unit,
                                axis.or_else(|| inputs.first().map(|p| p.domain.unit()))
                                    .unwrap_or(unit),
                            )
                            .into_iter()
                            .enumerate()
                            {
                                let (host, at, inputs) = (host.clone(), at.clone(), inputs.clone());
                                let display = label(op);
                                let item =
                                    SharedString::from(format!("operation-{unit:?}-{index}"));
                                group =
                                    group.child(Button::new(item).small().label(display).on_click(
                                        move |_, w, cx| {
                                            let (addr, ports) = (at.clone(), inputs.clone());
                                            let field = if matches!(op, ScalarOp::Constant { .. }) {
                                                let (min, max) = bounds(unit);
                                                Field::Number(0., min, max)
                                            } else {
                                                Field::Name(label(op))
                                            };
                                            let title = if matches!(op, ScalarOp::Constant { .. }) {
                                                label(op)
                                            } else {
                                                t!("timeline.scalar_output").into_owned()
                                            };
                                            confirm_batch(
                                                host.clone(),
                                                at.clone(),
                                                title,
                                                format!("{} · {}", label(op), unit_name(unit)),
                                                field,
                                                move |name| insert(&addr, &ports, op, name),
                                                w,
                                                cx,
                                            );
                                        },
                                    ));
                            }
                            rows = rows.child(group);
                        }
                        rows
                    },
                )
            });
        super::add::tool_group()
            .flex_col()
            .w_full()
            .gap_2()
            .child(add.small().w_full().justify_start())
            .child(op.small().w_full().justify_start())
    }
}

impl FunctionEditor {
    pub(super) fn scalar_output_menu(
        &self,
        address: &Address,
        call: &str,
        export: Option<String>,
        label: &str,
    ) -> impl IntoElement + use<> {
        let (host, at, call, name) = (
            self.owner.clone(),
            address.clone(),
            call.to_owned(),
            label.to_owned(),
        );
        action_button(
            Button::new(SharedString::from(format!("scalar-output-{call}"))),
            IconName::Settings,
        )
        .tooltip(t!("timeline.scalar_output"))
        .dropdown_menu(move |menu, _, _| {
            let mut menu = compact::menu(menu);
            let owner = at.view.definition.clone();
            let (h, a, n, id, c) = (
                host.clone(),
                at.clone(),
                name.clone(),
                export.clone(),
                call.clone(),
            );
            let title = if export.is_some() {
                t!("timeline.scalar_output")
            } else {
                t!("timeline.scalar_expose")
            };
            menu = menu.item(PopupMenuItem::new(title.clone()).on_click(move |_, w, cx| {
                let (owner, id, c) = (a.view.definition.clone(), id.clone(), c.clone());
                calls::confirm(
                    h.clone(),
                    a.clone(),
                    title.clone().into_owned(),
                    n.clone(),
                    Field::Name(n.clone()),
                    move |name| {
                        Ok(if let Some(id) = &id {
                            FunctionEdit::RenameOutput {
                                owner: owner.clone(),
                                id: id.clone(),
                                name: Some(name.into()),
                            }
                        } else {
                            FunctionEdit::ExportOutput {
                                owner: owner.clone(),
                                id: name.trim().into(),
                                call: c.clone(),
                                output: ScalarOp::OUTPUT.into(),
                            }
                        })
                    },
                    w,
                    cx,
                )
            }));
            if let Some(id) = export.clone() {
                let (h, a) = (host.clone(), at.clone());
                menu = menu.item(PopupMenuItem::new(t!("timeline.scalar_internal")).on_click(
                    move |_, w, cx| {
                        a.apply(
                            &h,
                            vec![FunctionEdit::RemoveOutput {
                                owner: a.view.definition.clone(),
                                id: id.clone(),
                            }],
                            w,
                            cx,
                        )
                    },
                ));
            }
            let (h, a, c) = (host.clone(), at.clone(), call.clone());
            menu.item(
                PopupMenuItem::new(t!("timeline.call_remove")).on_click(move |_, w, cx| {
                    a.apply(
                        &h,
                        vec![FunctionEdit::RemoveCall {
                            owner: owner.clone(),
                            call: c.clone(),
                        }],
                        w,
                        cx,
                    )
                }),
            )
        })
    }
}
