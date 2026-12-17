//! Parameter slices and independent rotation curves share the ruler. An
//! explicit output edit records which character call receives a new channel.
use super::{
    calls::{Address, Field, confirm, confirm_batch},
    *,
};
use uuid::Uuid;
use zipzi_core::function::{
    Argument, CHARACTER_INSTANCE, Domain, FunctionArgument, FunctionDef, FunctionEdit,
    FunctionValue, Target, Unit,
};
use zipzi_editor_core::ParameterTimeline;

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

impl FunctionEditor {
    fn parameter_actions(
        &self,
        panel: WeakEntity<Self>,
        cx: &Context<gpui_kit::component::popover::PopoverState>,
    ) -> Option<Div> {
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        let doc = editor.document()?;
        let model = doc.skeletal_document();
        let view = &doc.parameter_timeline()?;
        let selection = editor.workspace_selection();
        let axis = &view.context.axis;
        let Domain::Control(domain) = axis.domain else {
            return None;
        };
        let address = Address {
            target: editor.inspection_context_token()?,
            document: editor.active_id()?,
            view: view.context.clone(),
            at: view.cursor,
            revision: model.content_id(),
        };
        let mut bar = div().flex().flex_col().gap_1().min_w(compact::rem(176.));
        let popover = cx.weak_entity();
        let create = self.owner.clone();
        let create_address = address.clone();
        let desc = format!("{}   {} … {}", axis.name, domain.minimum, domain.maximum);
        let create_input = axis.id.clone();
        let default_name = format!("{} · {}", axis.name, t!("timeline.parameter_function"));
        bar = bar.child(
            compact::button(Button::new("function-control-create"))
                .primary()
                .icon(IconName::Plus)
                .label(t!("timeline.call_control"))
                .on_click(move |_, w, cx| {
                    let _ = popover.update(cx, |state, cx| state.dismiss(w, cx));
                    let port = create_input.clone();
                    confirm_batch(
                        create.clone(),
                        create_address.clone(),
                        t!("timeline.call_control").into_owned(),
                        desc.clone(),
                        Field::Name(default_name.clone()),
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
        bar = bar.child(self.link_controls(&model, &address, panel, cx.weak_entity()));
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
        let popover = cx.weak_entity();
        if !bindings.is_empty() {
            let default_name = targets[0].label.clone();
            bar = bar.child(
                action_button(Button::new("function-extract"), IconName::Layers)
                    .label(format!(
                        "{} ({})",
                        t!("timeline.call_extract"),
                        bindings.len()
                    ))
                    .tooltip(t!("timeline.call_multiple"))
                    .on_click(move |_, w, cx| {
                        let _ = popover.update(cx, |state, cx| state.dismiss(w, cx));
                        let selected = bindings.clone();
                        confirm(
                            host.clone(),
                            extract.clone(),
                            t!("timeline.call_extract").into_owned(),
                            description.clone(),
                            Field::Name(default_name.clone()),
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
        }
        if let Some(add) = self.mapping_menu(&model, view, &address) {
            bar = bar.child(add);
        }
        bar = bar.children(self.template_menu(&model, &address, true));

        Some(bar)
    }
    pub(super) fn control_rows(
        &self,
        channels: &mut Channels,
        document: DocumentId,
        view: &ParameterTimeline,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let h = self.owner.upgrade()?;
        let model = h.read(cx).editor.document()?.skeletal_document();
        if !model.callable_functions_enabled() {
            return None;
        }
        let axis = &view.context.axis;
        let Domain::Control(_) = axis.domain else {
            return None;
        };
        let address = Address {
            target: h.read(cx).editor.inspection_context_token()?,
            document,
            view: view.context.clone(),
            at: view.cursor,
            revision: model.content_id(),
        };
        self.delta_links(channels, &model, &address);
        self.constraint_rows(channels, &model, &address, cx);
        let axis_id = axis.id.clone();
        if !channels.inspector && !view.linked_preview {
            let panel = cx.weak_entity();
            channels.add = Some(
                super::super::toolbar::PanelToolbarPopover::new(
                    "axis-add-popover",
                    Button::new("axis-add")
                        .primary()
                        .icon(IconName::Plus)
                        .label(t!("timeline.add_content")),
                )
                .content(move |_, _, cx| {
                    let actions = panel
                        .upgrade()
                        .and_then(|panel| panel.read(cx).parameter_actions(panel.downgrade(), cx));
                    div().flex().flex_col().gap_1().children(actions)
                })
                .into_any_element(),
            );
        }
        let Some(program) = model.function_program() else {
            self.auto_drive_row(channels, &model, &address);
            return Some(());
        };
        let graph = program.graph();
        let mut values = view.context.fixed.clone();
        values.insert(axis_id.clone(), view.cursor);
        if let Some(frame) = &view.controls {
            self.control_link_rows(channels, &model, &address, frame, cx);
        }
        for mapped in view.mapped_motions(&model) {
            self.mapping_rows(channels, &model, &address, mapped, cx);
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
            let mapped = body.inputs.iter().any(|p| {
                let Some(FunctionDef::Composite(root)) = program.definition(CHARACTER_INSTANCE)
                else {
                    return false;
                };
                ports::mapping_curve(program, root, &call.arguments[&p.id], &axis_id).is_some()
            });
            if port.is_none()
                && !mapped
                && !call
                    .arguments
                    .values()
                    .all(|arg| matches!(arg, Argument::Constant { .. }))
            {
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
            let (label, mut header) = channels::source_controls(
                &template.name,
                format!("control-name-{}", call.id),
                format!("open-call-{}", call.id),
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .children(self.output_links(&model, &address, call, cx))
                        .children(body.inputs.iter().filter_map(|input| {
                            let Argument::Constant {
                                unit: Unit::Weight,
                                value,
                            } = call.arguments.get(&input.id)?
                            else {
                                return None;
                            };
                            let call = call.id.clone();
                            let port = input.id.clone();
                            Some(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(input.name.clone())
                                    .child(super::driver_number::DriverNumber {
                                        owner: self.owner.clone(),
                                        timeline: self.id,
                                        address: address.clone(),
                                        id: format!("argument-weight-{}-{call}-{port}", call.len()),
                                        label: input.name.clone(),
                                        range: (0., 1.),
                                        value: *value,
                                        edit: Rc::new(move |value| FunctionEdit::SetArgument {
                                            owner: CHARACTER_INSTANCE.into(),
                                            call: call.clone(),
                                            argument: FunctionArgument {
                                                port: port.clone(),
                                                value: FunctionValue::Constant {
                                                    unit: Unit::Weight,
                                                    value,
                                                },
                                            },
                                        }),
                                    }),
                            )
                        }))
                        .children(self.port_controls(&model, &address, call, true))
                        .into_any_element(),
                ),
                address.open_definition(self.owner.clone(), call.id.clone()),
                cx,
            );
            let add_mapping_rows = |channels: &mut Channels, cx: &mut Context<Self>| {
                if let Some(FunctionDef::Composite(root)) = program.definition(CHARACTER_INSTANCE) {
                    for input in &body.inputs {
                        let Some((producer, false)) = ports::mapping_curve(
                            program,
                            root,
                            &call.arguments[&input.id],
                            &axis_id,
                        ) else {
                            continue;
                        };
                        let Some(FunctionDef::Curve(curve)) =
                            program.definition(&producer.function_id)
                        else {
                            continue;
                        };
                        let limits = definition::bounds(input.domain);
                        let title = format!("{} · {}", template.name, input.name);
                        channels.track(
                            &title,
                            grid_row(ROW)
                                .child(div().truncate().child(title.clone()))
                                .children(function_curve::tools(
                                    self.owner.clone(),
                                    &address,
                                    &producer.function_id,
                                    curve,
                                    ports::scale(input.domain),
                                    true,
                                    cx,
                                )),
                            || {
                                self.curve_track(
                                    &address,
                                    &producer.function_id,
                                    curve,
                                    limits,
                                    true,
                                    None,
                                    &self.view,
                                    cx,
                                )
                            },
                        );
                    }
                }
            };
            if !channels.inspector {
                if mapped {
                    add_mapping_rows(channels, cx);
                }
                continue;
            }
            let Some(_) = port else {
                channels.properties(&call.id, &template.name, label, header);
                add_mapping_rows(channels, cx);
                continue;
            };
            let source = call.function_id.clone();
            let call_id = call.id.clone();
            if template
                .applications
                .iter()
                .any(|a| matches!(a.target, Target::Mesh { .. }))
            {
                channels.properties(&call.id, &template.name, label, header);
                add_mapping_rows(channels, cx);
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
                .ghost()
                .icon(IconName::Plus)
                .tooltip(t!("timeline.call_rotation"))
                .accessibility_label(t!("timeline.call_rotation").into_owned())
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
            channels.properties(&call.id, &template.name, label, header);
            add_mapping_rows(channels, cx);
        }
        self.auto_drive_row(channels, &model, &address);
        Some(())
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
