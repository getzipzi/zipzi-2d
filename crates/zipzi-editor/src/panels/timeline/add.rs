//! One Add dialog for the current editing target. Build the motion catalog only
//! on opening it, and discard the snapshot when the target or playhead changes.
use super::{calls::Address, *};
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogView};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::function::{FunctionArgument, FunctionEdit, FunctionValue};

pub(super) fn tool_group() -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(compact::rem(4.))
}

pub(super) fn side_action(id: &'static str) -> Button {
    Button::new(id).xsmall().ghost().justify_start().w_full()
}

struct Options {
    title: SharedString,
    build: Rc<dyn Fn(&mut App) -> Div>,
    standalone: bool,
}

struct Details {
    content: AnyView,
    confirm: Rc<dyn Fn(&mut Window, &mut App) -> bool>,
}

fn timeline(owner: &WeakEntity<EditorView>, cx: &App) -> Option<Entity<FunctionEditor>> {
    Some(owner.upgrade()?.read(cx).dock.as_ref()?.timeline.clone())
}

pub(super) fn active(owner: &WeakEntity<EditorView>, cx: &App) -> Option<Entity<FunctionEditor>> {
    timeline(owner, cx).filter(|p| p.read(cx).add_panel.is_some())
}

pub(super) fn choices(
    owner: &WeakEntity<EditorView>,
    at: &Address,
    w: &mut Window,
    cx: &mut App,
    title: SharedString,
    build: impl Fn(&mut App) -> Div + 'static,
) {
    let Some(panel) = timeline(owner, cx) else {
        return;
    };
    panel.update(cx, |this, cx| {
        let standalone = this.add_panel.is_none();
        if standalone {
            if w.has_active_dialog(cx) || !owner.upgrade().is_some_and(|o| at.valid(o.read(cx))) {
                return;
            }
            this.show_add(at, None, None, w, cx);
        }
        if let Some(add) = &mut this.add_panel {
            add.details = None;
            if let Some(p) = &mut add.picker {
                p.pending = None;
            }
            add.options = Some(Options {
                title,
                build: Rc::new(build),
                standalone,
            });
            cx.notify();
        }
    });
}

pub(super) fn details<V: Render>(
    panel: Entity<FunctionEditor>,
    view: Entity<V>,
    confirm: impl Fn(&mut Window, &mut App) -> bool + 'static,
    cx: &mut App,
) {
    panel.update(cx, |this, cx| {
        if let Some(add) = &mut this.add_panel {
            add.details = Some(Details {
                content: view.into(),
                confirm: Rc::new(confirm),
            });
            cx.notify();
        }
    });
}

struct Fields<V: FormDialogView> {
    title: String,
    view: Entity<V>,
    footer: AnyView,
}
impl<V: FormDialogView> Render for Fields<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().truncate().child(self.title.clone()))
            .child(self.view.clone())
            .child(self.footer.clone())
    }
}

pub(super) fn form<V: FormDialogView>(
    panel: Option<Entity<FunctionEditor>>,
    view: Entity<V>,
    options: FormDialogOptions,
    w: &mut Window,
    cx: &mut App,
) {
    let Some(panel) = panel else {
        return form_dialog::open(view, options, w, cx);
    };
    let focus = options.initial_focus.clone();
    let title = options.title.clone();
    let footer = form_dialog::footer(&view, options, cx);
    let fields = cx.new(|_| Fields {
        title,
        view: view.clone(),
        footer: footer.into(),
    });
    details(
        panel,
        fields,
        move |w, cx| view.update(cx, |v, cx| form_dialog::submit(v, w, cx)),
        cx,
    );
    w.defer(cx, move |w, cx| w.focus(&focus, cx));
}

pub(super) fn choice(
    id: impl Into<ElementId>,
    label: String,
    select: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .small()
        .w_full()
        .justify_start()
        .label(label)
        .on_click(move |_, w, cx| {
            select(w, cx);
        })
}

pub(super) struct AddPanel {
    id: gpui_kit::component::dialog::DialogId,
    pub address: Address,
    pub connections: bool,
    picker: Option<Picker>,
    constraint: Option<Rc<Choice>>,
    options: Option<Options>,
    details: Option<Details>,
}
struct Picker {
    groups: Vec<Group>,
    joint_axes: Vec<(String, String, usize)>,
    axis_choices: Option<Vec<Rc<Choice>>>,
    selected: usize,
    pending: Option<Rc<Choice>>,
    scroll: UniformListScrollHandle,
    previous_query: String,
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
    fn needs_fields(&self) -> bool {
        matches!(self, Self::RotationOverride { .. })
            || matches!(self,Self::Mapping(m,_) if !m.discrete.is_empty())
    }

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
            Self::DrawOrder { member, value } => {
                let _ = owner.update(cx, |o, cx| {
                    if !address.valid(o)
                        || !o.prepare_property_inputs(address.document, w, cx)
                        || !address.valid(o)
                    {
                        return;
                    }
                    let result = o.editor.execute_timeline(
                        address.document,
                        zipzi_editor_core::TimelineCommand::WriteDrawOrder {
                            member: member.clone(),
                            value: Some(*value),
                        },
                    );
                    o.complete_edit(result, cx);
                });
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

// The dialog lives outside the dock tree. Observe the panel so search, tab
// changes and joint-axis navigation refresh the dialog without moving the ruler.
struct AddDialog {
    panel: WeakEntity<FunctionEditor>,
    _observe: Subscription,
}

impl Render for AddDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = (w.viewport_size().height - compact::scaled(156., cx)).clamp(
            px(60.),
            compact::scaled(
                12. * compact::ROW + compact::DOCK_HEADER + compact::PADDING,
                cx,
            ),
        );
        self.panel
            .update(cx, |panel, cx| panel.add_content(height, cx))
            .ok()
            .flatten()
            .unwrap_or_else(|| div().into_any_element())
    }
}

pub(super) fn close_picker(owner: &WeakEntity<EditorView>, w: &mut Window, cx: &mut App) -> bool {
    let Some(panel) = active(owner, cx) else {
        return false;
    };
    panel.update(cx, |this, cx| this.dismiss_add(w, cx))
}

impl FunctionEditor {
    fn clear_add(&mut self) {
        self.add_panel = None;
        self.parameter_review = None;
        self.link_form = None;
        self.output_form = None;
    }

    pub(super) fn dismiss_add(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.add_panel.take() else {
            return false;
        };
        self.clear_add();
        w.close_dialog_by_id(panel.id, cx);
        if !w.has_active_dialog(cx) {
            w.focus(&self.focus, cx);
        }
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
                this.open_add(&address, None, w, cx);
            }))
            .into_any_element()
    }

    pub(super) fn open_add(
        &mut self,
        address: &Address,
        review: Option<Rc<parameter_axis::ParameterReview>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dismiss_add(w, cx) {
            return;
        }
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        if !address.valid(host.read(cx)) || w.has_active_dialog(cx) {
            return;
        }
        let picker = if review.is_some() || (self.numeric(cx) && address.parameter_source.is_none())
        {
            None
        } else {
            let Some(picker) = self.property_picker(address, w, cx) else {
                return;
            };
            Some(picker)
        };
        self.show_add(address, review, picker, w, cx);
    }
    fn show_add(
        &mut self,
        address: &Address,
        review: Option<Rc<parameter_axis::ParameterReview>>,
        picker: Option<Picker>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.parameter_drivers_open = false;
        self.parameter_review = review;
        self.call_form = None;
        self.link_form = None;
        self.output_form = None;
        let focus = picker.as_ref().map(|p| p.input.read(cx).focus_handle(cx));
        w.focus(&self.focus, cx);
        let panel = cx.entity();
        let body = cx.new(|cx: &mut Context<AddDialog>| AddDialog {
            panel: panel.downgrade(),
            _observe: cx.observe(&panel, |_, _, cx| cx.notify()),
        });
        let panel = panel.downgrade();
        let title = if address.parameter_source.is_some() {
            format!("{} · {}", t!("timeline.add_content"), address.axis().name)
        } else {
            t!("timeline.add_content").into_owned()
        };
        let width = if picker.is_none() { 460. } else { 640. };
        let id = w.open_dialog(cx, move |dialog, w, cx| {
            let panel = panel.clone();
            let confirm = panel.clone();
            dialog
                .title(title.clone())
                .close_button(false)
                .w(compact::scaled(width, cx).min(w.viewport_size().width - px(24.)))
                .text_size(compact::rem(compact::BODY))
                .child(
                    div()
                        .id("function-add-surface")
                        .test_support()
                        .child(body.clone()),
                )
                .on_ok(move |_, w, cx| {
                    // A selection may open another step. Only the selected action
                    // can decide when to close this dialog.
                    Self::submit_add(&confirm, w, cx);
                    false
                })
                .on_close(move |_, _, cx| {
                    let _ = panel.update(cx, |this, cx| {
                        this.clear_add();
                        cx.notify();
                    });
                })
        });
        self.add_panel = Some(AddPanel {
            connections: self.view.connections,
            id,
            address: address.clone(),
            picker,
            constraint: None,
            options: None,
            details: None,
        });
        if let Some(focus) = focus {
            w.defer(cx, move |w, cx| w.focus(&focus, cx));
        }
        cx.notify();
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
                let mut choices: Vec<_> = groups[1]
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
                choices.extend(candidates.joint_shapes.into_iter().map(
                    |(name, detail, channel)| {
                        let TimelineChannelId::Property(key) = &channel else {
                            unreachable!()
                        };
                        Rc::new(Choice {
                            id: SharedString::from(format!(
                                "joint-shape-{}-{}",
                                key.object().unwrap(),
                                key.shape_field().unwrap()
                            ))
                            .into(),
                            name,
                            detail,
                            action: Action::Property(channel),
                        })
                    },
                ));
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
                    name,
                    detail: value.to_string(),
                    action: Action::DrawOrder {
                        member: id.clone(),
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
                        detail: calls::motion_outputs(&model, id, &projection, doc),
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
        let events = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(panel) = this.add_panel.as_mut()
                && let Some(picker) = panel.picker.as_mut()
            {
                if picker
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.action.needs_fields())
                {
                    panel.details = None;
                }
                picker.pending = None;
                picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        });
        Some(Picker {
            groups,
            joint_axes,
            axis_choices: None,
            selected,
            pending: None,
            scroll: UniformListScrollHandle::new(),
            previous_query: String::new(),
            input,
            _events: events,
        })
    }

    fn add_content(&mut self, height: Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.output_form.is_some() {
            return self.output_preview(cx);
        }
        if self.link_form.is_some() {
            return self.link_preview(cx);
        }
        if self.parameter_review.is_some() {
            return self.parameter_review_strip(cx);
        }
        let panel = self.add_panel.as_ref()?;
        let inline = panel
            .picker
            .as_ref()
            .and_then(|p| p.pending.as_ref())
            .is_some_and(|p| p.action.needs_fields())
            && panel.constraint.is_none();
        if panel.options.is_some() || (panel.details.is_some() && !inline) {
            let mut body = div().flex().flex_col().gap_2().w_full();
            let standalone = panel.options.as_ref().is_some_and(|o| o.standalone);
            if !standalone || panel.details.is_some() {
                body = body.child(
                    Button::new("add-back")
                        .xsmall()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .label(t!("timeline.call_back"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            if let Some(add) = &mut this.add_panel {
                                if add.details.take().is_none() {
                                    add.options = None;
                                }
                                if add.options.is_none()
                                    && let Some(p) = &add.picker
                                {
                                    w.focus(&p.input.read(cx).focus_handle(cx), cx);
                                }
                                cx.notify();
                            }
                        })),
                );
            }
            if let Some(o) = &panel.options {
                body = body.child(o.title.clone()).child(
                    div()
                        .id("function-choices")
                        .test_support()
                        .max_h(if panel.details.is_some() {
                            height * 0.45
                        } else {
                            height
                        })
                        .overflow_y_scroll()
                        .child((o.build)(cx).flex().flex_col().gap_1().w_full()),
                );
            }
            if let Some(d) = &panel.details {
                body = body.child(
                    div()
                        .id("add-fields")
                        .max_h(height)
                        .overflow_y_scroll()
                        .child(d.content.clone()),
                );
            } else {
                body = body.child(
                    tool_group().justify_end().child(
                        Button::new("function-add-close")
                            .xsmall()
                            .label(t!("project.cancel"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.dismiss_add(w, cx);
                            })),
                    ),
                );
            }
            return Some(body.into_any_element());
        }
        let host = self.owner.upgrade()?;
        let doc = host.read(cx).editor.document()?;
        let model = doc.skeletal_document();
        let address = &panel.address;
        if let Some(item) = &panel.constraint
            && let Action::Constraint(input) = &item.action
        {
            let back = Button::new("constraint-back")
                .small()
                .ghost()
                .icon(IconName::ChevronLeft)
                .label(t!("timeline.call_back"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(p) = this.add_panel.as_mut() {
                        p.constraint = None;
                    }
                    cx.notify();
                }));
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(back)
                    .child(
                        div()
                            .id("constraint-options")
                            .max_h(height)
                            .overflow_y_scroll()
                            .child(input.options(
                                item,
                                self.owner.clone(),
                                cx.weak_entity(),
                                address.clone(),
                            )),
                    )
                    .into_any_element(),
            );
        }
        let actions = if panel.picker.is_none() {
            Some(
                self.scalar_tools(
                    &model,
                    address,
                    doc.asset_index().direct_count(&address.view.definition),
                )
                .children(self.template_menu(&model, address, true))
                .into_any_element(),
            )
        } else if address.parameter_source.is_some() {
            self.parameter_actions(&model, &doc.parameter_timeline()?, address, cx)
                .map(|bar| bar.into_any_element())
        } else {
            None
        };
        let close = Button::new("function-add-close")
            .xsmall()
            .label(t!("project.cancel"))
            .on_click(cx.listener(|this, _, w, cx| {
                this.dismiss_add(w, cx);
            }));
        let body = div()
            .id("function-add-dialog")
            .test_support()
            .flex()
            .flex_col()
            .w_full()
            .gap_2();
        let footer = tool_group()
            .w_full()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_2()
            .gap_2();
        let Some(picker) = &panel.picker else {
            return Some(
                body.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(t!("timeline.add_definition_prompt")),
                )
                .child(actions?)
                .child(footer.justify_end().child(close))
                .into_any_element(),
            );
        };
        let group = &picker.groups[picker.selected];
        let joint = picker.axis_choices.is_some();
        let mut sidebar = div()
            .id("add-categories")
            .overflow_y_scroll()
            .h_full()
            .w(relative(0.26))
            .flex_shrink_0()
            .pr_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .flex()
            .flex_col()
            .gap(compact::rem(compact::GAP));
        for (index, category) in picker.groups.iter().enumerate() {
            let selected = index == picker.selected;
            let count = category.choices.len();
            sidebar = sidebar.child(
                Button::new(category.id)
                    .xsmall()
                    .ghost()
                    .w_full()
                    .flex_shrink_0()
                    .justify_between()
                    .disabled(count == 0)
                    .selected(selected)
                    .when(selected, |b| {
                        b.bg(cx.theme().primary.opacity(0.12))
                            .text_color(cx.theme().primary)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(category.label.clone()),
                    )
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(count.to_string()),
                    )
                    .tooltip(category.hint.clone())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(add) = this.add_panel.as_mut()
                            && let Some(picker) = add.picker.as_mut()
                        {
                            picker.selected = index;
                            picker.axis_choices = None;
                            picker.previous_query.clear();
                            picker.reset_search("", w, cx);
                            add.details = None;
                            cx.notify();
                        }
                    })),
            );
        }
        sidebar = sidebar.when_some(actions, |sidebar, actions| {
            sidebar.child(
                div()
                    .mt_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .px_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("timeline.add_actions")),
                    )
                    .child(actions),
            )
        });
        let mut heading = tool_group()
            .w_full()
            .h(compact::rem(compact::DOCK_HEADER))
            .gap_1();
        if joint {
            heading = heading.child(
                Button::new("joint-back")
                    .xsmall()
                    .ghost()
                    .icon(IconName::ChevronLeft)
                    .tooltip(t!("timeline.call_back"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        if let Some(add) = this.add_panel.as_mut()
                            && let Some(picker) = add.picker.as_mut()
                        {
                            picker.axis_choices = None;
                            let query = std::mem::take(&mut picker.previous_query);
                            picker.reset_search(&query, w, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        let query = picker.input.read(cx).value().trim().to_lowercase();
        let items: Rc<Vec<_>> = Rc::new(
            picker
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
                .collect(),
        );
        let pending = picker
            .pending
            .as_ref()
            .filter(|p| items.iter().any(|i| Rc::ptr_eq(i, p)))
            .cloned();
        let search = crate::panels::toolbar::PanelToolbarSearch::new(&picker.input)
            .id("track-search")
            .label(t!("timeline.search").into_owned());
        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(compact::rem(compact::PADDING))
            // PanelToolbarSearch grows along its parent’s main axis. Keep it
            // inside a fixed-height horizontal row so only the list grows.
            .child(
                heading
                    .when(joint, |bar| bar.child(t!("timeline.add_joint_axis")))
                    .child(search)
                    .when(!query.is_empty() || joint, |bar| {
                        bar.child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(items.len().to_string()),
                        )
                    }),
            );
        if items.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("editor.tree_no_matches")),
            );
        } else {
            let choices = items.clone();
            let selected = pending.clone();
            let rows = uniform_list(
                (
                    if joint { "joint-axes" } else { "track-options" },
                    picker.selected,
                ),
                choices.len(),
                cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let item = choices[i].clone();
                            let active = selected.as_ref().is_some_and(|p| Rc::ptr_eq(p, &item));
                            let detail = item.detail.clone();
                            let panel = cx.weak_entity();
                            div()
                                .id(item.id.clone())
                                .test_support()
                                .aria_selected(active)
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .rounded(cx.theme().radius)
                                .w_full()
                                .h(compact::rem(compact::ROW))
                                .when(active, |row| row.bg(cx.theme().primary.opacity(0.12)))
                                .hover(|s| s.bg(cx.theme().primary.opacity(0.08)))
                                .child(div().flex_1().min_w_0().truncate().child(item.name.clone()))
                                .when(!detail.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .w(relative(0.50))
                                            .min_w_0()
                                            .truncate()
                                            .text_size(compact::rem(compact::CAPTION))
                                            .text_color(cx.theme().muted_foreground)
                                            .child(detail),
                                    )
                                })
                                .when(
                                    active || matches!(item.action, Action::LocateLock(_)),
                                    |row| {
                                        row.child(
                                            gpui_kit::component::Icon::new(if active {
                                                IconName::Check
                                            } else {
                                                IconName::Lock
                                            })
                                            .xsmall(),
                                        )
                                    },
                                )
                                .on_click(move |event, w, cx| {
                                    let _ = panel.update(cx, |this, cx| {
                                        let Some(add) = this.add_panel.as_mut() else {
                                            return;
                                        };
                                        let Some(picker) = add.picker.as_mut() else {
                                            return;
                                        };
                                        picker.input.read(cx).focus_handle(cx).focus(w, cx);
                                        picker.pending = Some(item.clone());
                                        add.details = None;
                                        cx.notify();
                                    });
                                    if item.action.needs_fields() || event.click_count() == 2 {
                                        Self::submit_add(&panel, w, cx);
                                    }
                                })
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&picker.scroll)
            .flex_1()
            .min_h_0();
            content = content.child(compact::scroll_frame(rows, &picker.scroll));
        }
        let fields = pending
            .as_ref()
            .and_then(|_| panel.details.as_ref())
            .map(|d| d.content.clone());
        let next = group.id == "track-add-joint" && !joint;
        let action = match pending.as_ref().map(|p| &p.action) {
            Some(Action::LocateLock(_)) => t!("timeline.add_locate"),
            Some(Action::Constraint(_)) => t!("timeline.property_source"),
            Some(Action::RotationOverride { .. }) => t!("timeline.call_rotation"),
            Some(Action::Mapping(mapping, _)) if !mapping.discrete.is_empty() => {
                t!("sequence.outputs")
            }
            _ if next => t!("timeline.add_joint_axis"),
            _ => t!("timeline.add_content"),
        };
        let summary = pending
            .as_ref()
            .map(|p| {
                if p.detail.is_empty() {
                    p.name.clone()
                } else {
                    format!("{} · {}", p.name, p.detail)
                }
            })
            .unwrap_or_else(|| t!("timeline.add_prompt").into_owned());
        let hint = summary.clone();
        let handle = cx.weak_entity();
        let submit = Button::new("function-add-submit")
            .primary()
            .xsmall()
            .label(action)
            .disabled(pending.is_none())
            .on_click(move |_, w, cx| Self::submit_add(&handle, w, cx));
        let handle = cx.weak_entity();
        Some(
            body.child(
                div()
                    .flex()
                    .gap_2()
                    .h(if fields.is_some() {
                        height * 0.55
                    } else {
                        height
                    })
                    .w_full()
                    .child(sidebar)
                    .child(content),
            )
            .child(if let Some(fields) = fields {
                div()
                    .id("add-fields")
                    .max_h(height * 0.8)
                    .overflow_y_scroll()
                    .child(fields)
                    .into_any_element()
            } else {
                footer
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .id("add-summary")
                            .test_support()
                            .when(pending.is_some(), |label| {
                                label.tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(hint.clone())
                                        .build(w, cx)
                                })
                            })
                            .child(summary),
                    )
                    .child(close)
                    .child(submit)
                    .into_any_element()
            })
            .capture_key_down(move |event: &KeyDownEvent, w, cx| {
                if event.keystroke.modifiers.modified() || event.prefer_character_input {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let Some(panel) = handle.upgrade() else {
                    return;
                };
                let Some(picker) = panel
                    .read(cx)
                    .add_panel
                    .as_ref()
                    .and_then(|p| p.picker.as_ref())
                else {
                    return;
                };
                if !picker.input.read(cx).focus_handle(cx).is_focused(w) {
                    return;
                }
                if key == "enter" {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !event.is_held {
                        Self::submit_add(&handle, w, cx);
                    }
                } else if matches!(key, "up" | "down") && !items.is_empty() {
                    let at = picker
                        .pending
                        .as_ref()
                        .and_then(|p| items.iter().position(|v| Rc::ptr_eq(v, p)));
                    cx.stop_propagation();
                    w.prevent_default();
                    let index = match (at, key) {
                        (Some(n), "up") => n.saturating_sub(1),
                        (Some(n), _) => (n + 1).min(items.len() - 1),
                        (None, "up") => items.len() - 1,
                        _ => 0,
                    };
                    panel.update(cx, |this, cx| {
                        if let Some(add) = this.add_panel.as_mut()
                            && let Some(picker) = add.picker.as_mut()
                        {
                            picker.pending = Some(items[index].clone());
                            picker.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                            add.details = None;
                            cx.notify();
                        }
                    });
                }
            })
            .into_any_element(),
        )
    }

    fn submit_add(handle: &WeakEntity<Self>, w: &mut Window, cx: &mut App) {
        let Some(panel) = handle.upgrade() else {
            return;
        };
        let state = panel.read(cx);
        if state.link_form.is_some()
            || state.parameter_review.is_some()
            || state.output_form.is_some()
        {
            return;
        }
        if let Some(confirm) = state
            .add_panel
            .as_ref()
            .and_then(|a| a.details.as_ref())
            .map(|d| d.confirm.clone())
        {
            if confirm(w, cx) {
                panel.update(cx, |this, cx| this.dismiss_add(w, cx));
            }
            return;
        }
        // Release the panel borrow before applying the choice.
        let Ok(Some((owner, address, item))) = handle.update(cx, |this, cx| {
            let panel = this.add_panel.as_mut()?;
            if panel.options.is_some() {
                return None;
            }
            let picker = panel.picker.as_mut()?;
            let item = picker.pending.clone()?;
            if !item.action.needs_fields() {
                picker.pending = None;
            }
            if matches!(item.action, Action::Constraint(_)) {
                panel.constraint = Some(item);
                cx.notify();
                return None;
            }
            if picker.groups[picker.selected].id == "track-add-joint"
                && picker.axis_choices.is_none()
                && let Action::Property(channel) = &item.action
            {
                picker.previous_query = picker.input.read(cx).value().to_string();
                picker.axis_choices = Some(
                    picker
                        .joint_axes
                        .iter()
                        .map(|(id, name, cells)| {
                            Rc::new(Choice {
                                id: SharedString::from(format!("joint-axis-{id}")).into(),
                                name: name.clone(),
                                detail: format!("{} · 0 → {cells}", item.name),
                                action: Action::Joint(channel.clone(), id.clone()),
                            })
                        })
                        .collect(),
                );
                picker.reset_search("", w, cx);
                cx.notify();
                return None;
            }
            let address = panel.address.clone();
            let owner = this.owner.clone();
            if !item.action.needs_fields() {
                this.dismiss_add(w, cx);
            }
            Some((owner, address, item))
        }) else {
            return;
        };
        item.action.apply(&owner, &address, w, cx);
    }
}
impl Picker {
    fn reset_search(&mut self, query: &str, w: &mut Window, cx: &mut App) {
        self.pending = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.input.update(cx, |input, cx| {
            input.set_value(query.to_owned(), w, cx);
            input.focus(w, cx);
        });
    }
}
