//! Parameter slices and independent rotation curves share the ruler. An
//! explicit output edit records which character call receives a new channel.
use super::{
    calls::{Address, Field, confirm, confirm_batch},
    *,
};
use uuid::Uuid;
use zipzi_core::function::{
    Argument, CHARACTER_INSTANCE, Domain, FunctionArgument, FunctionDef, FunctionEdit,
    FunctionValue, Target, TimelineTarget, Unit,
};
use zipzi_editor_core::{EditorCommand, ObjectRef, ParameterTimeline};

fn new_id() -> String {
    Uuid::new_v4().to_string()
}
fn input(id: &str) -> FunctionValue {
    FunctionValue::Input { input: id.into() }
}
pub(super) fn grid_row(height: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(compact::rem(height))
        .gap_2()
        .px_2()
}

impl Timeline {
    pub(super) fn control_rows(
        &self,
        document: DocumentId,
        view: &ParameterTimeline,
        selection: &[ObjectRef],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let h = self.owner.upgrade()?;
        let model = h.read(cx).editor.document()?.skeletal_document();
        if !model.callable_functions_enabled() {
            return None;
        }
        let axis = &view.context.axis;
        let Domain::Control(domain) = axis.domain else {
            return None;
        };
        let address = Address {
            target: h.read(cx).editor.inspection_context_token()?,
            document,
            view: view.context.clone(),
            at: view.cursor,
            revision: model.content_id(),
        };
        let axis_id = axis.id.clone();
        let full_height = h.read(cx).editor.function_editor_enabled() && view.rows.is_empty();
        let mut rows = div()
            .flex()
            .flex_col()
            .when(full_height, |r| r.flex_1().min_h_0())
            .when(!full_height, |r| r.flex_shrink_0());
        let mut bar = grid_row(28.);
        let create = self.owner.clone();
        let create_address = address.clone();
        let desc = format!("{}   {} … {}", axis.name, domain.minimum, domain.maximum);
        let create_input = axis.id.clone();
        bar = bar.child(
            compact::header_button(Button::new("function-control-create"))
                .label(t!("timeline.call_control"))
                .on_click(move |_, w, cx| {
                    let port = create_input.clone();
                    confirm_batch(
                        create.clone(),
                        create_address.clone(),
                        t!("timeline.call_control").into_owned(),
                        desc.clone(),
                        Field::Name("Turn".into()),
                        move |name| {
                            let id = new_id();
                            Ok(vec![
                                FunctionEdit::Create {
                                    id: id.clone(),
                                    name: name.into(),
                                    domain,
                                    unit: Unit::Control,
                                },
                                FunctionEdit::AddCall {
                                    owner: CHARACTER_INSTANCE.into(),
                                    id: new_id(),
                                    function: id,
                                    outputs: None,
                                    arguments: vec![FunctionArgument {
                                        port: "x".into(),
                                        value: input(&port),
                                    }],
                                },
                            ])
                        },
                        w,
                        cx,
                    )
                }),
        );
        bar = bar.child(self.link_controls(&model, &address));
        let targets = view
            .rows
            .iter()
            .filter(|row| !row.extracted && selection.contains(&row.mesh))
            .collect::<Vec<_>>();
        let bindings = targets
            .iter()
            .map(|r| r.binding.clone())
            .collect::<Vec<_>>();
        let ports = targets
            .iter()
            .flat_map(|r| r.axes.iter().map(|a| a.parameter_id.as_str()))
            .collect::<std::collections::BTreeSet<_>>();
        let port_names = ports
            .into_iter()
            .filter_map(|id| model.parameter(id).map(|p| p.name.clone()))
            .collect::<Vec<_>>()
            .join(", ");
        let description = format!(
            "{port_names}  →  {}",
            targets
                .iter()
                .map(|r| r.label.clone())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let host = self.owner.clone();
        let extract = address.clone();
        bar = bar.child(
            compact::header_button(Button::new("function-extract"))
                .label(format!(
                    "{} ({})",
                    t!("timeline.call_extract"),
                    bindings.len()
                ))
                .disabled(bindings.is_empty())
                .tooltip(t!("timeline.call_multiple"))
                .on_click(move |_, w, cx| {
                    let selected = bindings.clone();
                    confirm(
                        host.clone(),
                        extract.clone(),
                        t!("timeline.call_extract").into_owned(),
                        description.clone(),
                        Field::Name("Eyes".into()),
                        move |name| {
                            Ok(FunctionEdit::ExtractMeshes {
                                definition: new_id(),
                                name: name.into(),
                                call: new_id(),
                                bindings: selected.clone(),
                            })
                        },
                        w,
                        cx,
                    )
                }),
        );
        if let Some(add) = self.mapping_menu(&model, view, &address) {
            bar = bar.child(add);
        }
        let unified = h.read(cx).editor.function_editor_enabled();
        if unified {
            bar = bar.children(self.template_menu(&model, &address, true));
        }
        rows = rows.child(bar);
        let Some(program) = model.function_program() else {
            return Some(rows.into_any_element());
        };
        let graph = program.graph();
        let mut values = view.context.fixed.clone();
        values.insert(axis_id.clone(), view.cursor);
        let mut list = div()
            .id("control-functions")
            .flex()
            .flex_col()
            .when(full_height, |r| r.flex_1().min_h_0())
            .when(!full_height, |r| r.max_h(compact::rem(136.)))
            .overflow_y_scroll();
        if let Some(frame) = &view.controls {
            for row in self.control_link_rows(&model, &address, frame, cx) {
                list = list.child(row);
            }
        }
        for mapped in view.mapped_motions(&model) {
            list = list.child(self.mapping_rows(view, &address, mapped, cx));
        }
        for call in model.function_calls(CHARACTER_INSTANCE) {
            let Some(template) = model.function_catalog().get(&call.function_id) else {
                continue;
            };
            let Some(FunctionDef::Composite(body)) = graph.functions.get(&call.function_id) else {
                continue;
            };
            let port = body.inputs.iter().find(|p| {
                call.arguments[&p.id].input() == Some(&axis_id)
                    || p.id == axis_id && matches!(call.arguments[&p.id], Argument::Constant { .. })
            });
            if port.is_none() && !unified {
                continue;
            }
            let Ok(args) =
                program.arguments_at(CHARACTER_INSTANCE, &values, std::slice::from_ref(&call.id))
            else {
                continue;
            };
            let current = port
                .and_then(|p| args.get(&p.id))
                .copied()
                .unwrap_or_default();
            let target = address.clone();
            let owner = self.owner.clone();
            let edge = call.id.clone();
            let title = if let Some(port) = port.filter(|_| !unified) {
                format!(
                    "{} ({})   {}",
                    template.name,
                    port.name,
                    axis::number(f64::from(current))
                )
            } else {
                format!("ƒ {}", template.name)
            };
            let label = div()
                .id(SharedString::from(format!("control-name-{edge}")))
                .test_support()
                .text_color(cx.theme().primary)
                .child(title)
                .when(unified, |d| {
                    d.on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                        if ev.click_count == 2 {
                            let _ = owner.update(cx, |o, cx| {
                                if !target.valid(o) || !o.prepare_property_inputs(document, w, cx) {
                                    return;
                                }
                                let r = o.editor.open_definition_call(document, &edge);
                                o.complete_edit(r, cx);
                            });
                        }
                    })
                });
            let mut header = grid_row(26.).child(label);
            if unified {
                header = header.children(self.port_controls(&model, &address, call, true));
                let id = call.id.clone();
                let target = address.clone();
                let owner = self.owner.clone();
                header = header.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "open-call-{id}"
                    ))))
                    .label(t!("timeline.call_go"))
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |o, cx| {
                            if !target.valid(o) || !o.prepare_property_inputs(document, w, cx) {
                                return;
                            }
                            let result = o.editor.open_definition_call(document, &id);
                            o.complete_edit(result, cx);
                        });
                    }),
                );
            }
            if unified
                && let Some(FunctionDef::Composite(root)) = program.definition(CHARACTER_INSTANCE)
            {
                for input in &body.inputs {
                    let Some((producer, false)) =
                        ports::mapping_curve(program, root, &call.arguments[&input.id], &axis_id)
                    else {
                        continue;
                    };
                    let Some(FunctionDef::Curve(curve)) = program.definition(&producer.function_id)
                    else {
                        continue;
                    };
                    let limits = definition::bounds(input.domain);
                    list = list.child(
                        grid_row(64.)
                            .child(format!("{} · {}", template.name, input.name))
                            .children(function_curve::tools(
                                self.owner.clone(),
                                &address,
                                &producer.function_id,
                                curve,
                                ports::scale(input.domain),
                                true,
                            ))
                            .child(self.scalar_plot(
                                &address,
                                &producer.function_id,
                                curve,
                                limits,
                                true,
                                cx,
                            )),
                    );
                }
            }
            let Some(port) = port else {
                list = list.child(header);
                continue;
            };
            let source = call.function_id.clone();
            let call_id = call.id.clone();
            if template
                .applications
                .iter()
                .any(|a| matches!(a.target, Target::Mesh { .. }))
            {
                if unified {
                    list = list.child(header);
                    continue;
                }
                let fixed = call.arguments[&port.id].input().is_none();
                let label = if fixed {
                    t!("timeline.call_restore")
                } else {
                    t!("timeline.call_fixed")
                };
                let (host, at, name, port, axis) = (
                    self.owner.clone(),
                    address.clone(),
                    template.name.clone(),
                    port.id.clone(),
                    axis_id.clone(),
                );
                header = header.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "control-fixed-{call_id}"
                    ))))
                    .label(label.clone())
                    .on_click(move |_, w, cx| {
                        let (id, axis, port) = (call_id.clone(), axis.clone(), port.clone());
                        confirm(
                            host.clone(),
                            at.clone(),
                            label.clone().into_owned(),
                            name.clone(),
                            if fixed {
                                Field::Confirm
                            } else {
                                Field::Number(current, domain.minimum, domain.maximum)
                            },
                            move |s| {
                                Ok(FunctionEdit::SetArgument {
                                    owner: CHARACTER_INSTANCE.into(),
                                    call: id.clone(),
                                    argument: FunctionArgument {
                                        port: port.clone(),
                                        value: if fixed {
                                            input(&axis)
                                        } else {
                                            FunctionValue::Constant {
                                                unit: Unit::Control,
                                                value: s.parse()?,
                                            }
                                        },
                                    },
                                })
                            },
                            w,
                            cx,
                        )
                    }),
                );
                list = list.child(header);
                continue;
            }
            let bones = model
                .bone_order()
                .iter()
                .filter_map(|id| Some((id.clone(), model.bone(id)?.name.clone())))
                .collect::<Vec<_>>();
            let host = self.owner.clone();
            let at = address.clone();
            let (parent, edge) = (source.clone(), call_id.clone());
            let active = template.name.clone();

            header = header.child(
                compact::header_button(Button::new(SharedString::from(format!(
                    "control-add-{source}"
                ))))
                .label(t!("timeline.call_rotation"))
                .disabled(bones.is_empty())
                .dropdown_menu(move |m, _, _| {
                    let mut m = compact::menu(m);
                    for (bone, name) in &bones {
                        let (host, at, source, edge) =
                            (host.clone(), at.clone(), parent.clone(), edge.clone());
                        let bone = bone.clone();
                        let title = format!("{active} › {name}   {current}");
                        let label = name.clone();
                        let id = SharedString::from(format!("control-bone-{bone}"));
                        m = m.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(id.clone()).test_support().child(label.clone())
                            })
                            .on_click(move |_, w, cx| {
                                rotation_key(
                                    host.clone(),
                                    at.clone(),
                                    source.clone(),
                                    edge.clone(),
                                    bone.clone(),
                                    current,
                                    0.,
                                    title.clone(),
                                    w,
                                    cx,
                                );
                            }),
                        );
                    }
                    m
                }),
            );
            list = list.child(header);
            if unified {
                continue;
            }
            let sampled = program.sample(&source, &args).ok()?;
            for app in &template.applications {
                let Target::Timeline {
                    channel: TimelineTarget::Scalar { target, .. },
                } = &app.target
                else {
                    continue;
                };
                let Some(sample) = sampled.get(&app.output_id) else {
                    continue;
                };
                let FunctionDef::Curve(curve) = &graph.functions[&sample.definition] else {
                    continue;
                };
                let bone = target.clone();
                let name = model.bone(&bone)?.name.clone();
                let (host, at, source, edge) = (
                    self.owner.clone(),
                    address.clone(),
                    source.clone(),
                    call_id.clone(),
                );
                let title = format!("{} › {name}   {current}", template.name);
                let value = sample.scalar()?;
                let button = compact::header_button(Button::new(SharedString::from(format!(
                    "rotation-key-{source}-{bone}"
                ))))
                .label(format!("{}°  K", axis::number(value.into())))
                .on_click(move |_, w, cx| {
                    rotation_key(
                        host.clone(),
                        at.clone(),
                        source.clone(),
                        edge.clone(),
                        bone.clone(),
                        current,
                        value,
                        title.clone(),
                        w,
                        cx,
                    )
                });
                let label = div()
                    .w(self.item_column_width())
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(name))
                    .child(button);
                let mut plot = div().flex_1().h_full().relative().overflow_hidden();
                let fraction = |x: f32| (x - domain.minimum) / (domain.maximum - domain.minimum);
                for k in
                    std::iter::once(&curve.initial).chain(curve.segments.iter().map(|s| &s.end))
                {
                    let host = self.owner.clone();
                    let (time, parameter) = (k.time, axis_id.clone());
                    let pos = address.clone();
                    let source = sample.definition.clone();
                    let key = k.clone();
                    plot = plot.child(
                        div()
                            .id(SharedString::from(format!("rotation-point-{}", k.id)))
                            .test_support()
                            .absolute()
                            .left(relative(fraction(time)))
                            .ml(compact::rem(-4.))
                            .text_color(cx.theme().primary)
                            .child("◆")
                            .on_mouse_down(MouseButton::Left, move |event, w, cx| {
                                if event.click_count == 2 {
                                    let (source, key) = (source.clone(), key.clone());
                                    confirm(
                                        host.clone(),
                                        pos.clone(),
                                        t!("timeline.call_move").into_owned(),
                                        format!("{}°", key.value),
                                        Field::Number(time, domain.minimum, domain.maximum),
                                        move |s| {
                                            Ok(FunctionEdit::MoveKey {
                                                definition: source.clone(),
                                                key: key.id.clone(),
                                                coordinate: s.parse()?,
                                                value: key.value,
                                            })
                                        },
                                        w,
                                        cx,
                                    )
                                } else {
                                    let _ = host.update(cx, |o, cx| {
                                        let result = o.editor.execute_for(
                                            document,
                                            EditorCommand::SetPreviewParameter {
                                                parameter_id: parameter.clone(),
                                                value: time,
                                            },
                                        );
                                        o.complete_preview_edit(result, cx);
                                    });
                                }
                            }),
                    );
                }
                list = list.child(
                    grid_row(ROW).child(label).child(
                        plot.child(
                            div()
                                .absolute()
                                .left(relative(fraction(view.cursor)))
                                .w(px(1.))
                                .h_full()
                                .bg(cx.theme().primary),
                        ),
                    ),
                );
            }
        }
        Some(rows.child(list).into_any_element())
    }
}

fn rotation_key(
    host: WeakEntity<EditorView>,
    at: Address,
    source: String,
    edge: String,
    bone: String,
    x: f32,
    value: f32,
    title: String,
    w: &mut Window,
    cx: &mut App,
) {
    confirm_batch(
        host,
        at,
        title,
        t!("timeline.call_rotation").into_owned(),
        Field::Number(value, -3600., 3600.),
        move |s| {
            Ok(vec![
                FunctionEdit::RotationKey {
                    owner: source.clone(),
                    bone: bone.clone(),
                    coordinate: x,
                    value: s.parse()?,
                },
                FunctionEdit::ExposeOutputs {
                    owner: CHARACTER_INSTANCE.into(),
                    call: edge.clone(),
                },
            ])
        },
        w,
        cx,
    )
}
