//! One Add strip for the current editing target. Build the motion catalog only
//! on opening it, and discard the snapshot when the target or playhead changes.
use super::{calls::Address, *};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::function::{FunctionArgument, FunctionEdit, FunctionValue};

pub(super) fn tool_group() -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(compact::rem(4.))
}

pub(super) struct AddPanel {
    pub address: Address,
    picker: Option<Picker>,
}
struct Picker {
    groups: Vec<Group>,
    joint_axes: Vec<(String, String, usize)>,
    axis_choices: Option<Vec<Rc<Choice>>>,
    selected: usize,
    input: Entity<InputState>,
    _events: Subscription,
}
struct Group {
    id: &'static str,
    label: SharedString,
    hint: SharedString,
    choices: Vec<Rc<Choice>>,
}
pub(super) struct Choice {
    pub id: ElementId,
    pub name: String,
    pub detail: String,
    pub action: Action,
}
#[derive(Clone)]
pub(super) enum Preset {
    Definition,
    Motion(String),
}
#[derive(Clone)]
pub(super) enum Action {
    Constraint(Rc<constraint_inputs::InputChoice>),
    LocateLock(zipzi_editor_core::ObjectRef),
    Track(TimelineChannelId),
    DrawOrder {
        member: String,
        name: String,
        value: i32,
    },
    Property(TimelineChannelId),
    RotationOverride {
        bone: String,
        name: String,
    },
    Joint(TimelineChannelId, String),
    Mapping(Rc<zipzi_editor_core::MotionMapping>, bool),
    Call {
        function: String,
        arguments: Vec<FunctionArgument>,
        preset: Option<Preset>,
    },
}
impl Action {
    pub(super) fn apply(
        &self,
        owner: &WeakEntity<EditorView>,
        address: &Address,
        w: &mut Window,
        cx: &mut App,
    ) {
        match self {
            Self::Constraint(_) => unreachable!("constraint inputs have a source menu"),
            Self::LocateLock(source) => {
                let _ = owner.update(cx, |o, cx| {
                    if !address.valid(o) {
                        return;
                    }
                    let result = o
                        .editor
                        .select_workspace_objects(address.document, vec![source.clone()]);
                    o.complete_edit(result, cx);
                });
            }
            Self::RotationOverride { bone, name } => {
                let Some(source) = address.parameter_source else {
                    return;
                };
                let bone = bone.clone();
                calls::confirm_action(
                    owner.clone(),
                    address.clone(),
                    name.clone(),
                    t!("timeline.rotation_override").into_owned(),
                    calls::Field::Number(0., -f32::MAX, f32::MAX),
                    move |editor, document, text| {
                        editor.add_rotation_override(document, source, &bone, text.parse()?)
                    },
                    w,
                    cx,
                )
            }
            Self::Mapping(mapping, reverse) => {
                FunctionEditor::apply_mapping_choice(owner, address, mapping, *reverse, w, cx)
            }
            Self::Property(channel) | Self::Joint(channel, _) => {
                let Some(source) = address.parameter_source else {
                    return;
                };
                let _ = owner.update(cx, |o, cx| {
                    if !address.valid(o)
                        || !o.prepare_property_inputs(address.document, w, cx)
                        || !address.valid(o)
                    {
                        return;
                    }
                    let result = match self {
                        Self::Joint(_, other) => {
                            o.editor
                                .add_joint_property(address.document, source, channel, other)
                        }
                        _ => o
                            .editor
                            .add_parameter_property(address.document, source, channel),
                    };
                    o.complete_edit(result, cx);
                });
            }
            Self::DrawOrder {
                member,
                name,
                value,
            } => {
                let member = member.clone();
                calls::confirm_action(
                    owner.clone(),
                    address.clone(),
                    name.clone(),
                    t!("properties.draw_order").into_owned(),
                    calls::Field::Name(value.to_string()),
                    move |editor, document, text| {
                        editor.execute_timeline(
                            document,
                            zipzi_editor_core::TimelineCommand::WriteDrawOrder {
                                member: member.clone(),
                                value: Some(text.trim().parse()?),
                            },
                        )
                    },
                    w,
                    cx,
                )
            }
            Self::Track(channel) => {
                let _ = owner.update(cx, |o, cx| {
                    if !address.valid(o)
                        || !o.prepare_property_inputs(address.document, w, cx)
                        || !address.valid(o)
                    {
                        return;
                    }
                    let result = o
                        .editor
                        .motion_field_command(channel, None)
                        .and_then(|cmd| o.editor.execute_timeline(address.document, cmd));
                    o.complete_edit(result, cx);
                });
            }
            Self::Call {
                function,
                arguments,
                preset,
            } => {
                let call = uuid::Uuid::new_v4().to_string();
                let mut edits = vec![FunctionEdit::AddCall {
                    owner: address.view.definition.clone(),
                    id: call.clone(),
                    function: function.clone(),
                    arguments: arguments.clone(),
                }];
                if let Some(preset) = preset {
                    edits.push(FunctionEdit::ApplyPreset {
                        owner: address.view.definition.clone(),
                        call,
                        source_instance: match preset {
                            Preset::Motion(id) => Some(id.clone()),
                            Preset::Definition => None,
                        },
                        presets: None,
                    });
                }
                address.apply(owner, edits, w, cx);
            }
        }
    }
}

impl FunctionEditor {
    pub(super) fn dismiss_add(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.add_panel.take().is_none() {
            return false;
        }
        w.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(super) fn add_button(
        &self,
        address: &Address,
        enabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let address = address.clone();

        let label = t!("timeline.add_content");
        compact::header_button(Button::new("function-add"))
            .primary()
            .icon(IconName::Plus)
            .selected(self.add_panel.is_some())
            .when(!self.header_compact, |b| b.label(label.clone()))
            .accessibility_label(label.clone().into_owned())
            .tooltip(label)
            .disabled(!enabled)
            .on_click(cx.listener(move |this, _, w, cx| {
                if this.dismiss_add(w, cx) {
                    return;
                }
                let Some(host) = this.owner.upgrade() else {
                    return;
                };
                if !address.valid(host.read(cx)) || w.has_active_dialog(cx) {
                    return;
                }
                let picker = if this.numeric(cx) && address.parameter_source.is_none() {
                    w.focus(&this.focus, cx);
                    None
                } else {
                    let Some(picker) = this.property_picker(&address, w, cx) else {
                        return;
                    };
                    Some(picker)
                };
                this.parameter_drivers_open = false;
                this.parameter_review = None;
                this.call_form = None;
                this.link_form = None;
                this.output_form = None;
                this.add_panel = Some(AddPanel {
                    address: address.clone(),
                    picker,
                });
                cx.notify();
            }))
            .into_any_element()
    }

    fn property_picker(
        &self,
        address: &Address,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Picker> {
        let host = self.owner.upgrade()?;
        let editor = &host.read(cx).editor;
        let doc = editor.document()?;
        let model = doc.skeletal_document();
        let mut groups = vec![
            Group {
                id: "track-add-parameter",
                label: t!("editor.parameters").into(),
                hint: t!("timeline.track_parameter").into(),
                choices: vec![],
            },
            Group {
                id: "track-add-property",
                label: t!("editor.properties").into(),
                hint: t!("timeline.track_property").into(),
                choices: vec![],
            },
        ];
        let mut joint_axes = vec![];
        let mut locked = vec![];
        let states = doc.object_state_index();
        let motions = if let Some(source) = address.parameter_source {
            let view = doc.parameter_timeline()?;
            if source != view.source() || view.linked_preview {
                return None;
            }
            joint_axes = view
                .joint_axes(&model)
                .into_iter()
                .map(|(id, cells)| {
                    let p = model.parameter(&id).unwrap();
                    let name = if p.name.is_empty() {
                        p.runtime_id.clone()
                    } else {
                        p.name.clone()
                    };
                    (id, name, cells)
                })
                .collect();
            let candidates = doc.parameter_property_candidates(&view);
            locked = candidates.locked;
            for mut property in candidates.scalars {
                let group = usize::from(!matches!(
                    property.channel,
                    TimelineChannelId::Property(StateProperty::Parameter { .. })
                ));
                let index = groups[group].choices.len();
                if let TimelineChannelId::Property(StateProperty::MeshAppearance {
                    mesh: mesh_id,
                    ..
                }) = &property.channel
                {
                    if let Some(grid) = view.rows.iter().find(|r| {
                        r.kind == zipzi_editor_core::ParameterGridKind::Ordinary
                            && r.target.id == *mesh_id
                    }) {
                        for a in grid
                            .axes
                            .iter()
                            .filter(|a| a.parameter_id != view.context.axis.id)
                        {
                            let other = model.parameter(&a.parameter_id)?;
                            property.runtime_id.push_str(&format!(
                                " · {} {}",
                                t!("timeline.all_slices"),
                                other.name
                            ));
                        }
                    }
                }
                let action = if let TimelineChannelId::Property(StateProperty::Bone {
                    bone: bone_id,
                    ..
                }) = &property.channel
                    && property.overrides_rotation
                {
                    property.runtime_id = format!(
                        "{} · {}",
                        t!("timeline.rotation_override"),
                        property.runtime_id
                    );
                    Action::RotationOverride {
                        bone: bone_id.clone(),
                        name: property.name.clone(),
                    }
                } else {
                    Action::Property(property.channel)
                };
                groups[group].choices.push(Rc::new(Choice {
                    id: ("add-property", index).into(),
                    name: property.name,
                    detail: property.runtime_id,
                    action,
                }));
            }
            let existing = candidates
                .geometry
                .iter()
                .filter(|(_, used)| *used)
                .map(|(id, _)| id.as_str())
                .collect::<std::collections::HashSet<_>>();
            for (id, _) in &candidates.geometry {
                let mesh = model.mesh(id)?;
                let joint = existing.contains(id.as_str())
                    && !view.rows.iter().any(|r| {
                        r.kind == zipzi_editor_core::ParameterGridKind::Deform && r.target.id == *id
                    });
                groups[1].choices.push(Rc::new(Choice {
                    id: SharedString::from(format!("add-deform-{id}")).into(),
                    name: format!("{} · Deform", mesh.name),
                    detail: if joint {
                        format!("{} · {}", mesh.runtime_id, t!("timeline.deform_joint"))
                    } else {
                        mesh.runtime_id.clone()
                    },
                    action: Action::Property(TimelineChannelId::Property(
                        StateProperty::MeshGeometry { mesh: id.clone() },
                    )),
                }));
            }
            for (i, (name, id)) in candidates.steps.into_iter().enumerate() {
                groups[1].choices.push(Rc::new(Choice {
                    id: ("add-step", i).into(),
                    name,
                    detail: id.object().unwrap().id,
                    action: Action::Property(id),
                }));
            }
            if !joint_axes.is_empty() {
                let choices = groups[1]
                    .choices
                    .iter()
                    .filter(|choice| match &choice.action {
                        Action::Property(TimelineChannelId::Property(
                            StateProperty::MeshAppearance { .. },
                        )) => true,
                        Action::Property(TimelineChannelId::Property(
                            StateProperty::MeshGeometry { mesh: id },
                        )) => !existing.contains(id.as_str()),
                        _ => false,
                    })
                    .cloned()
                    .collect();
                groups.push(Group {
                    id: "track-add-joint",
                    label: t!("timeline.joint_sampling").into(),
                    hint: t!("timeline.joint_sampling").into(),
                    choices,
                });
            }
            let inputs = constraint_inputs::choices(&model, address, doc);
            if !inputs.is_empty() {
                groups.push(Group {
                    id: "track-add-constraint",
                    label: t!("timeline.source_constraint").into(),
                    hint: t!("timeline.property_source").into(),
                    choices: inputs,
                });
            }
            let mut choices = vec![];
            for mapping in view.mapping_choices(&model) {
                let mapping = Rc::new(mapping);
                for reverse in [false, true] {
                    let id = match &mapping.control {
                        Some(parameter) => format!("map-{}-{parameter}-{reverse}", mapping.clip),
                        None => format!("map-{}-{reverse}", mapping.clip),
                    };
                    let detail = if reverse {
                        format!(
                            "{} · {}",
                            mapping.targets.join(", "),
                            t!("timeline.call_reverse")
                        )
                    } else {
                        mapping.targets.join(", ")
                    };
                    choices.push(Rc::new(Choice {
                        id: SharedString::from(id).into(),
                        name: mapping.name.clone(),
                        detail,
                        action: Action::Mapping(mapping.clone(), reverse),
                    }));
                }
            }
            choices
        } else {
            let projection = editor.timeline_projection()?;
            let order = model
                .motion(&projection.clip_id)
                .and_then(|m| m.skeletal.as_ref())
                .and_then(|s| {
                    s.channels
                        .draw_order
                        .keys
                        .iter()
                        .rev()
                        .find(|k| k.time <= address.at)
                });
            for id in model.slot_order().iter().chain(model.mesh_order()) {
                let (name, value) = if let Some(slot) = model.slot(id) {
                    (
                        &slot.name,
                        order
                            .and_then(|k| k.values.get(id))
                            .copied()
                            .unwrap_or(slot.draw_order),
                    )
                } else if let Some(mesh) =
                    model.mesh(id).filter(|_| model.slot_for_mesh(id).is_none())
                {
                    (
                        &mesh.name,
                        order
                            .and_then(|k| k.mesh_values.get(id))
                            .copied()
                            .unwrap_or_else(|| mesh.draw_order.unwrap_or_default().round() as i32),
                    )
                } else {
                    continue;
                };
                let name = format!("{} · {}", name, t!("properties.draw_order"));
                let kind = if model.slot(id).is_some() {
                    zipzi_editor_core::ObjectKind::Slot
                } else {
                    zipzi_editor_core::ObjectKind::Mesh
                };
                let target = zipzi_editor_core::ObjectRef::new(kind, id);
                if states.is_locked(&target) || model.editor_state().get(id).locked {
                    locked.push((name, target));
                    continue;
                }
                groups[1].choices.push(Rc::new(Choice {
                    id: SharedString::from(format!("add-order-{id}")).into(),
                    name: name.clone(),
                    detail: value.to_string(),
                    action: Action::DrawOrder {
                        member: id.clone(),
                        name,
                        value,
                    },
                }));
            }
            for ch in projection.channels.iter() {
                if !ch.editable
                    && ch.tracks.is_empty()
                    && let Some(target) = ch.id.object()
                    && states.is_locked(&target)
                {
                    locked.push((ch.name.clone(), target));
                }
                if !ch.editable
                    || !ch.tracks.is_empty()
                    || (!ch.id.has_scalar_value()
                        && !matches!(
                            ch.id,
                            TimelineChannelId::Property(StateProperty::WarpPoints { .. })
                        ))
                {
                    continue;
                }
                let group = usize::from(!matches!(
                    ch.id,
                    TimelineChannelId::Property(StateProperty::Parameter { .. })
                ));
                let index = groups[group].choices.len();
                groups[group].choices.push(Rc::new(Choice {
                    id: ("add-track", index).into(),
                    name: ch.name.clone(),
                    detail: if ch.name == ch.runtime_id {
                        String::new()
                    } else {
                        ch.runtime_id.clone()
                    },
                    action: Action::Track(ch.id.clone()),
                }));
            }
            model
                .motion_order()
                .iter()
                .filter(|id| *id != &projection.clip_id)
                .filter_map(|id| {
                    let m = model.motion_source(id)?;
                    Some(Rc::new(Choice {
                        id: SharedString::from(format!("function-add-{id}")).into(),
                        name: m.name.clone(),
                        detail: calls::motion_outputs(&model, id),
                        action: Action::Call {
                            function: m.function_id.clone(),
                            arguments: vec![FunctionArgument {
                                port: "time".into(),
                                value: FunctionValue::Input {
                                    input: address.axis().id.clone(),
                                },
                            }],
                            preset: Some(Preset::Motion(id.clone())),
                        },
                    }))
                })
                .collect()
        };
        if !locked.is_empty() {
            let index = doc.object_index();
            for (i, (name, target)) in locked.into_iter().enumerate() {
                let group = usize::from(target.kind != zipzi_editor_core::ObjectKind::Parameter);
                let state = states.state(&target);
                let source = state.locked_by.first().cloned().unwrap_or(target);
                groups[group].choices.push(Rc::new(Choice {
                    id: ("locate-locked-property", i).into(),
                    name,
                    detail: t!("editor.locate_lock_source", name = index.name(&source))
                        .into_owned(),
                    action: Action::LocateLock(source),
                }));
            }
        }
        groups.push(Group {
            id: "track-add-motion",
            label: t!("editor.motions").into(),
            hint: t!("timeline.insert_motion").into(),
            choices: motions,
        });
        groups.push(Group {
            id: "track-add-function",
            label: t!("timeline.definitions").into(),
            hint: t!("timeline.insert_function").into(),
            choices: self
                .template_choices(&model, address)
                .into_iter()
                .map(Rc::new)
                .collect(),
        });
        let selected = groups
            .iter()
            .position(|g| !g.choices.is_empty())
            .unwrap_or(0);
        let input = cx.new(|cx| InputState::new(w, cx).placeholder(t!("timeline.search")));
        let events = cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let focus = input.read(cx).focus_handle(cx);
        w.defer(cx, move |w, cx| w.focus(&focus, cx));
        Some(Picker {
            groups,
            joint_axes,
            axis_choices: None,
            selected,
            input,
            _events: events,
        })
    }

    pub(super) fn add_strip(
        &self,
        actions: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.add_panel.as_ref()?;
        let close = compact::header_button(Button::new("function-add-close"))
            .ghost()
            .icon(IconName::X)
            .tooltip(t!("project.cancel"))
            .accessibility_label(t!("project.cancel").into_owned())
            .on_click(cx.listener(|this, _, w, cx| {
                this.dismiss_add(w, cx);
            }));
        let strip = div()
            .id("function-add-strip")
            .test_support()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .px_1()
            .py(compact::rem(2.))
            .border_b_1()
            .border_color(cx.theme().border);
        let scroll = div()
            .id("function-add-actions")
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .overflow_x_scroll();
        let header = tool_group().h(compact::rem(24.)).w_full();
        let Some(picker) = &panel.picker else {
            return Some(
                strip
                    .child(header.child(scroll.child(actions?)).child(close))
                    .into_any_element(),
            );
        };
        let mut buttons = vec![];
        for (index, group) in picker.groups.iter().enumerate() {
            let selected = index == picker.selected;
            buttons.push(
                compact::header_button(compact::toggle(Button::new(group.id), selected))
                    .label(group.label.clone())
                    .tooltip(group.hint.clone())
                    .disabled(group.choices.is_empty())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(picker) =
                            this.add_panel.as_mut().and_then(|p| p.picker.as_mut())
                        {
                            picker.selected = index;
                            picker.axis_choices = None;
                            picker.input.update(cx, |input, cx| {
                                input.set_value("", w, cx);
                                input.focus(w, cx);
                            });
                            cx.notify();
                        }
                    })),
            );
        }
        let tabs = compact::group(
            "track-types",
            t!("timeline.add_content"),
            Axis::Horizontal,
            buttons,
        );
        let search = div()
            .w(compact::rem(if self.header_tiny { 94. } else { 158. }))
            .flex_shrink_0()
            .child(
                crate::panels::toolbar::PanelToolbarSearch::new(&picker.input)
                    .id("track-search")
                    .label(t!("timeline.search").into_owned()),
            );
        let query = picker.input.read(cx).value().trim().to_lowercase();
        let group = &picker.groups[picker.selected];
        let choose_property = group.id == "track-add-joint" && picker.axis_choices.is_none();
        let items: Vec<_> = picker
            .axis_choices
            .as_ref()
            .unwrap_or(&group.choices)
            .iter()
            .filter(|item| {
                query.is_empty()
                    || item.name.to_lowercase().contains(&query)
                    || item.detail.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        let header = header.child(scroll.child(tabs)).child(search).child(close);
        let strip = strip.child(header).when_some(actions, |strip, actions| {
            strip.child(
                div()
                    .id("parameter-add-actions")
                    .w_full()
                    .overflow_x_scroll()
                    .child(actions),
            )
        });
        if items.is_empty() {
            return Some(
                strip
                    .child(
                        div()
                            .h(compact::rem(48.))
                            .px_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("editor.tree_no_matches")),
                    )
                    .into_any_element(),
            );
        }
        let owner = self.owner.clone();
        let address = panel.address.clone();
        let focus = self.focus.clone();
        let panel = cx.weak_entity();
        let rows = uniform_list(
            (
                if picker.axis_choices.is_some() {
                    "joint-axes"
                } else {
                    "track-options"
                },
                picker.selected,
            ),
            items.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let item = items[i].clone();
                        let (owner, address, focus) =
                            (owner.clone(), address.clone(), focus.clone());
                        let panel = panel.clone();
                        if let Action::Constraint(input) = &item.action {
                            return div()
                                .h(compact::rem(24.))
                                .w_full()
                                .flex()
                                .items_center()
                                .child(input.button(&item, owner, panel, address))
                                .into_any_element();
                        }
                        let detail = item.detail.clone();
                        let hint = if detail.is_empty() {
                            item.name.clone()
                        } else {
                            format!("{} · {detail}", item.name)
                        };
                        div()
                            .id(item.id.clone())
                            .test_support()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .w_full()
                            .h(compact::rem(24.))
                            .hover(|s| s.bg(cx.theme().primary.opacity(0.1)))
                            .child(
                                gpui_kit::component::Icon::new(
                                    if matches!(item.action, Action::LocateLock(_)) {
                                        IconName::Lock
                                    } else {
                                        IconName::Plus
                                    },
                                )
                                .xsmall(),
                            )
                            .child(
                                div()
                                    .max_w(relative(0.6))
                                    .truncate()
                                    .child(item.name.clone()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(detail),
                            )
                            .tooltip(move |w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(hint.clone())
                                    .build(w, cx)
                            })
                            .on_click(move |_, w, cx| {
                                if choose_property && let Action::Property(channel) = &item.action {
                                    let _ = panel.update(cx, |this, cx| {
                                        let Some(picker) =
                                            this.add_panel.as_mut().and_then(|p| p.picker.as_mut())
                                        else {
                                            return;
                                        };
                                        picker.axis_choices = Some(
                                            picker
                                                .joint_axes
                                                .iter()
                                                .map(|(id, name, cells)| {
                                                    Rc::new(Choice {
                                                        id: SharedString::from(format!(
                                                            "joint-axis-{id}"
                                                        ))
                                                        .into(),
                                                        name: name.clone(),
                                                        detail: format!(
                                                            "{} · 0 → {cells}",
                                                            item.name
                                                        ),
                                                        action: Action::Joint(
                                                            channel.clone(),
                                                            id.clone(),
                                                        ),
                                                    })
                                                })
                                                .collect(),
                                        );
                                        picker.input.update(cx, |input, cx| {
                                            input.set_value("", w, cx);
                                            input.focus(w, cx);
                                        });
                                        cx.notify();
                                    });
                                    return;
                                }
                                w.focus(&focus, cx);
                                let _ = panel.update(cx, |this, cx| {
                                    this.dismiss_add(w, cx);
                                });
                                item.action.apply(&owner, &address, w, cx);
                            })
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h(compact::rem(48.));
        Some(strip.child(rows).into_any_element())
    }
}
