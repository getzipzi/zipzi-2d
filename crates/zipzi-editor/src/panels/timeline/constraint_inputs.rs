//! Scalar sources are edited on a parameter slice. Setup and existing motion
//! tracks stay on the constraint, including while the application is detached.
use super::{
    calls::{Address, Field, confirm},
    control_functions::grid_row,
    drivers::source_name,
    *,
};
use zipzi_core::{
    function::{
        CHARACTER_INSTANCE as ROOT, Domain, FunctionDef, FunctionEdit, FunctionValue, Unit,
        constraint_input, constraint_input_unit,
    },
    skeleton::{Channel, ConstraintChannel as C},
    state::DocumentState,
};

pub(crate) fn channel_name(ch: C) -> String {
    match ch {
        C::Time => t!("timeline.time"),
        C::Wind => t!("constraint_fields.wind"),
        C::Mix => t!("constraint_fields.mix"),
        _ => return format!("{ch:?}"),
    }
    .into_owned()
}

fn tracks(model: &DocumentState, target: &str, ch: C) -> String {
    let names = model
        .motion_order()
        .iter()
        .filter_map(|id| {
            let m = model.motion(id)?;
            let direct = m.skeletal.as_ref().is_some_and(|s| {
                s.channels
                    .scalars
                    .iter()
                    .any(|t| t.target == target && t.channel == Channel::Constraint(ch))
            });
            let nested = model
                .function_applications(id)
                .any(|a| constraint_input(a) == Some((target, ch)));
            (direct || nested).then_some(m.name.as_str())
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        String::new()
    } else {
        format!(
            "   {}  {}",
            t!("timeline.constraint_track_priority"),
            names.join(", ")
        )
    }
}

fn current(model: &DocumentState, target: &str, ch: C) -> Option<FunctionValue> {
    let app = model
        .function_applications(ROOT)
        .find(|a| constraint_input(a) == Some((target, ch)))?;
    let FunctionDef::Composite(body) = model.function_program()?.definition(ROOT)? else {
        return None;
    };
    let export = body.outputs.iter().find(|e| e.id == app.output_id)?;
    Some(FunctionValue::Output {
        call: export.call_id.clone(),
        output: export.output_id.clone(),
    })
}

impl FunctionEditor {
    pub(super) fn constraint_rows(
        &self,
        channels: &mut Channels,
        model: &DocumentState,
        at: &Address,
        cx: &Context<Self>,
    ) {
        if !channels.inspector {
            return;
        }
        let Domain::Control(domain) = at.axis().domain else {
            return;
        };
        for id in model.skeletal_constraint_order() {
            let Some(c) = model.skeletal_constraint(id) else {
                continue;
            };
            // Keep the commonly mapped inputs visible together in a short inspector.
            let mut inputs = c.setup_channels();
            inputs.sort_by_key(|(ch, _)| !matches!(ch, C::Time | C::Mix | C::Wind));
            for (group, pair) in inputs.chunks(2).enumerate() {
                let mut row = grid_row(30.).gap_1();
                let mut visible = false;
                for &(ch, setup) in pair {
                    let Some(unit) = constraint_input_unit(c, ch) else {
                        continue;
                    };
                    let name = channel_name(ch);
                    let range = match unit {
                        Unit::Seconds => (0., model.motion(&c.target).map_or(0., |m| m.duration)),
                        Unit::Weight => (0., 1.),
                        _ => (
                            domain
                                .minimum
                                .max(if ch == C::Softness {
                                    0.
                                } else {
                                    ch.minimum_key_value().unwrap_or(f32::MIN)
                                })
                                .min(setup),
                            domain.maximum.max(setup),
                        ),
                    };
                    let linked = current(model, id, ch).is_some();
                    let (model, target, at, panel, host) = (
                        model.clone(),
                        id.clone(),
                        at.clone(),
                        cx.weak_entity(),
                        self.owner.clone(),
                    );
                    let label = format!("{} · {name}", c.name);
                    let button = compact::button(Button::new(SharedString::from(format!(
                        "constraint-source-{id}-{ch:?}"
                    ))))
                    .label(name)
                    .selected(linked)
                    .dropdown_menu(move |menu, w, cx| {
                        let mut menu = compact::menu(menu).scrollable(true);
                        let address = zipzi_core::function::PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::Constraint {
                                constraint: target.clone(),
                                channel: ch,
                            },
                            application: None,
                            blend: None,
                        };
                        let prop_owner = host.clone();
                        menu = menu.submenu(
                            t!("timeline.property_source").into_owned(),
                            w,
                            cx,
                            move |m, w, cx| {
                                super::source_picker::menu(
                                    m,
                                    prop_owner.clone(),
                                    address.clone(),
                                    w,
                                    cx,
                                )
                            },
                        );
                        let current = current(&model, &target, ch);
                        let setup = t!("timeline.constraint_setup").into_owned();
                        let old = current
                            .as_ref()
                            .map_or_else(|| setup.clone(), |v| source_name(&model, ROOT, v));
                        let masks = tracks(&model, &target, ch);
                        let offer =
                            |menu: PopupMenu,
                             key: String,
                             text: String,
                             mut edits: Vec<FunctionEdit>,
                             source: Option<FunctionValue>| {
                                let summary = format!("{label}   {old} → {text}{masks}");
                                let (panel, at, key) =
                                    (panel.clone(), at.clone(), SharedString::from(key));
                                edits.push(FunctionEdit::SetProperty {
                                    address: zipzi_core::function::PropertyAddress::State {
                                        key: zipzi_core::function::PropertyKey::Constraint {
                                            constraint: target.clone(),
                                            channel: ch,
                                        },
                                        application: None,
                                        blend: None,
                                    },
                                    source,
                                });
                                menu.item(
                                    PopupMenuItem::element(move |_, _| {
                                        div().id(key.clone()).test_support().child(text.clone())
                                    })
                                    .on_click(
                                        move |_, _, cx| {
                                            let _ = panel.update(cx, |this, cx| {
                                                this.stage_property(
                                                    at.clone(),
                                                    edits.clone(),
                                                    |_, _| Ok(summary.clone()),
                                                    cx,
                                                )
                                            });
                                        },
                                    ),
                                )
                            };
                        if let Some(source) = &current {
                            menu = offer(
                                menu,
                                format!("constraint-restore-{target}-{ch:?}"),
                                setup,
                                vec![],
                                None,
                            );
                            if let FunctionValue::Output { call, .. } = source
                                && let Some(local) =
                                    model.function_calls(ROOT).find(|c| c.id == *call)
                                && let Some(FunctionDef::Curve(curve)) =
                                    model.function_definition(&local.function_id)
                                && local.arguments.get(&curve.input_id).and_then(|a| a.input())
                                    == Some(at.axis().id.as_str())
                            {
                                let (at, call, host, title, desc) = (
                                    at.clone(),
                                    call.clone(),
                                    host.clone(),
                                    label.clone(),
                                    format!("{old}{masks}"),
                                );
                                let mut args = at.view.fixed.clone();
                                args.insert(at.axis().id.clone(), at.at);
                                let value = model
                                    .sample_calls(ROOT, &args)
                                    .ok()
                                    .and_then(|results| {
                                        results
                                            .into_iter()
                                            .find(|(a, _)| {
                                                constraint_input(a) == Some((&target, ch))
                                            })?
                                            .1
                                            .scalar()
                                    })
                                    .unwrap_or(curve.initial.value);
                                let key =
                                    SharedString::from(format!("constraint-key-{target}-{ch:?}"));
                                menu = menu.item(
                                    PopupMenuItem::element(move |_, _| {
                                        div()
                                            .id(key.clone())
                                            .test_support()
                                            .child(format!("{}  {value}", t!("timeline.keyform")))
                                    })
                                    .on_click(
                                        move |_, w, cx| {
                                            let (call, axis, x) =
                                                (call.clone(), at.axis().id.clone(), at.at);
                                            let (lo, hi) = match unit {
                                                Unit::Weight => (0., 1.),
                                                Unit::Seconds => (0., f32::MAX),
                                                _ => (-f32::MAX, f32::MAX),
                                            };
                                            confirm(
                                                host.clone(),
                                                at.clone(),
                                                title.clone(),
                                                desc.clone(),
                                                Field::Number(value, lo, hi),
                                                move |s| {
                                                    Ok(FunctionEdit::ScalarKey {
                                                        owner: ROOT.into(),
                                                        axis: axis.clone(),
                                                        call: call.clone(),
                                                        unit,
                                                        coordinate: x,
                                                        value: s.parse()?,
                                                    })
                                                },
                                                w,
                                                cx,
                                            );
                                        },
                                    ),
                                );
                            }
                        }
                        if domain.minimum < domain.maximum && !ch.is_discrete() {
                            let call = uuid::Uuid::new_v4().to_string();
                            let key = |coordinate, value| FunctionEdit::ScalarKey {
                                owner: ROOT.into(),
                                call: call.clone(),
                                axis: at.axis().id.clone(),
                                unit,
                                coordinate,
                                value,
                            };
                            let text = format!(
                                "{} · {}  {} → {}",
                                t!("timeline.constraint_curve"),
                                at.axis().name,
                                range.0,
                                range.1
                            );
                            menu = offer(
                                menu,
                                format!("constraint-map-{target}-{ch:?}"),
                                text,
                                vec![key(domain.minimum, range.0), key(domain.maximum, range.1)],
                                Some(FunctionValue::Output {
                                    call,
                                    output: "value".into(),
                                }),
                            );
                        }
                        // An ordinary imported rig has no compiled calls yet.
                        // Only listing existing outputs needs the program.
                        let Some(program) = model.function_program() else {
                            return menu;
                        };
                        for c in model.function_calls(ROOT) {
                            for (output, u) in program.sampleable_scalar_outputs(ROOT, &c.id) {
                                if u != unit {
                                    continue;
                                }
                                let source = FunctionValue::Output {
                                    call: c.id.clone(),
                                    output: output.into(),
                                };
                                if current.as_ref() == Some(&source) {
                                    continue;
                                }
                                menu = offer(
                                    menu,
                                    format!("constraint-bind-{target}-{ch:?}-{}-{output}", c.id),
                                    source_name(&model, ROOT, &source),
                                    vec![],
                                    Some(source),
                                );
                            }
                        }
                        menu
                    });
                    visible = true;
                    row = row.child(button);
                }
                if visible {
                    channels.properties(
                        &format!("constraint-{id}-{group}"),
                        &c.name,
                        div().truncate().child(c.name.clone()),
                        row,
                    );
                }
            }
        }
    }
}
