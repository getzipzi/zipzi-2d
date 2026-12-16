//! Call lanes share the parent's ruler, seek gesture and display coordinates.
//! Source values are displayed in the child's units and saved in native units.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use gpui_kit::{
    base::StyledExt as _,
    component::{Icon, tooltip::Tooltip},
};
use uuid::Uuid;
use zipzi_core::{
    function::{
        Argument, Domain, FunctionArgument, FunctionDef, FunctionEdit, FunctionValue, Target,
        TimelineTarget, Unit,
    },
    state::{ContentId, DocumentState},
};
use zipzi_editor_core::{Document, EditPreview, FunctionView};

#[derive(Clone)]
pub(super) struct Address {
    pub document: DocumentId,
    pub target: zipzi_editor_core::InspectionContextToken,
    pub revision: ContentId,
    pub view: FunctionView,
    pub at: f32,
}

impl Address {
    pub(super) fn open_definition(
        &self,
        owner: WeakEntity<EditorView>,
        call: String,
    ) -> impl Fn(&mut Window, &mut App) + Clone + use<> {
        let at = self.clone();
        move |w, cx| {
            let _ = owner.update(cx, |o, cx| {
                if !at.valid(o) || !o.prepare_property_inputs(at.document, w, cx) {
                    return;
                }
                let result = o.editor.open_definition_call(at.document, &call);
                o.complete_edit(result, cx);
            });
        }
    }

    pub(super) fn valid(&self, owner: &EditorView) -> bool {
        let editor = &owner.editor;
        if editor.inspection_context_token() != Some(self.target)
            || editor.active_id() != Some(self.document)
        {
            return false;
        }
        let Some(doc) = editor.document() else {
            return false;
        };
        if doc.skeletal_document().content_id() != self.revision {
            return false;
        }
        if editor.edit_target() == zipzi_editor_core::EditTarget::Definition {
            return editor
                .definition_view()
                .and_then(|v| v.axis_view())
                .is_some_and(|(v, at)| v == self.view && at == self.at);
        }
        if !matches!(
            editor.edit_target(),
            zipzi_editor_core::EditTarget::Character | zipzi_editor_core::EditTarget::Motion
        ) {
            return false;
        }
        if editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling) {
            doc.parameter_timeline()
                .is_some_and(|p| p.context == self.view && p.cursor == self.at)
        } else {
            editor
                .timeline_projection()
                .is_some_and(|p| p.context == self.view)
                && editor
                    .animation()
                    .is_some_and(|a| !a.playing && a.edit_time == self.at)
        }
    }
}

#[derive(Clone)]
pub(super) enum Field {
    Number(f32, f32, f32),
    Name(String),
    Confirm,
}
pub(super) fn confirm(
    owner: WeakEntity<EditorView>,
    address: Address,
    title: String,
    description: String,
    field: Field,
    action: impl Fn(&str) -> anyhow::Result<FunctionEdit> + 'static,
    w: &mut Window,
    cx: &mut App,
) {
    confirm_batch(
        owner,
        address,
        title,
        description,
        field,
        move |text| Ok(vec![action(text)?]),
        w,
        cx,
    )
}
pub(super) fn confirm_batch(
    owner: WeakEntity<EditorView>,
    address: Address,
    title: String,
    description: String,
    field: Field,
    action: impl Fn(&str) -> anyhow::Result<Vec<FunctionEdit>> + 'static,
    w: &mut Window,
    cx: &mut App,
) {
    confirm_operation(
        owner,
        address,
        title,
        description,
        field,
        move |doc, text| doc.plan_functions(action(text)?),
        w,
        cx,
    )
}
pub(super) fn confirm_operation(
    owner: WeakEntity<EditorView>,
    address: Address,
    title: String,
    description: String,
    field: Field,
    action: impl Fn(&Document, &str) -> anyhow::Result<EditPreview<zipzi_editor_core::FunctionTarget>>
    + 'static,
    w: &mut Window,
    cx: &mut App,
) {
    confirm_action(
        owner,
        address,
        title,
        description,
        field,
        move |editor, doc, text| {
            let plan = action(editor.document().unwrap(), text)?;
            editor.execute_function(doc, &plan)?;
            Ok(())
        },
        w,
        cx,
    )
}

pub(super) fn confirm_action(
    owner: WeakEntity<EditorView>,
    address: Address,
    title: String,
    description: String,
    field: Field,
    action: impl Fn(&mut zipzi_editor_core::Editor, DocumentId, &str) -> anyhow::Result<()> + 'static,
    w: &mut Window,
    cx: &mut App,
) {
    if w.has_active_dialog(cx) {
        return;
    }
    let text = match field {
        Field::Number(v, ..) => axis::number(f64::from(v)),
        Field::Name(ref name) => name.clone(),
        Field::Confirm => String::new(),
    };
    let input = cx.new(|cx| InputState::new(w, cx).default_value(text));
    if !matches!(field, Field::Confirm) {
        input.update(cx, |input, cx| input.select_all(w, cx));
    }
    let dialog = cx.new(|cx: &mut Context<CallDialog>| {
        let mut state = FormDialogState::new(cx);
        state.set_validation(true, true);
        let events = cx.subscribe_in(&input, w, |this, _, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                this.state.edited();
                cx.notify();
            }
            form_dialog::input_enter(event, w, cx);
        });
        CallDialog {
            owner,
            address,
            description,
            field,
            input,
            state,
            action: Box::new(action),
            _events: events,
        }
    });
    let d = dialog.read(cx);
    let initial_focus = match d.field {
        Field::Confirm => d.state.focus.clone(),
        _ => d.input.read(cx).focus_handle(cx),
    };
    form_dialog::open(
        dialog,
        FormDialogOptions {
            title,
            initial_focus,
            submit_label: t!("timeline.apply_change").into(),
            footer_id: "function-footer",
            cancel_id: "function-cancel",
            submit_id: "function-submit",
        },
        w,
        cx,
    )
}
type Action = Box<dyn Fn(&mut zipzi_editor_core::Editor, DocumentId, &str) -> anyhow::Result<()>>;
struct CallDialog {
    owner: WeakEntity<EditorView>,
    address: Address,
    description: String,
    field: Field,
    input: Entity<InputState>,
    state: FormDialogState,
    action: Action,
    _events: Subscription,
}
impl FormDialogView for CallDialog {
    fn dialog(&self) -> &FormDialogState {
        &self.state
    }
    fn dialog_mut(&mut self) -> &mut FormDialogState {
        &mut self.state
    }
    fn error_message(e: &anyhow::Error) -> String {
        e.to_string()
    }
    fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let text = self.input.read(cx).value();
        if let Field::Number(_, lo, hi) = self.field {
            anyhow::ensure!(
                text.trim()
                    .parse::<f32>()
                    .is_ok_and(|v| (lo..=hi).contains(&v)),
                "{lo} … {hi}"
            );
        }
        self.owner.update(cx, |o, cx| -> anyhow::Result<()> {
            anyhow::ensure!(self.address.valid(o), "{}", t!("timeline.call_stale"));
            (self.action)(&mut o.editor, self.address.document, text.trim())?;
            o.redraw(cx);
            Ok(())
        })??;
        Ok(())
    }
}
impl Render for CallDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("function-dialog")
            .test_support()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .child(self.description.clone())
            .when(matches!(self.field, Field::Name(_)), |v| {
                v.child(gpui_kit::component::input::Input::new(&self.input).id("function-name"))
            })
            .when_some(
                match self.field {
                    Field::Number(_, lo, hi) => Some((lo, hi)),
                    _ => None,
                },
                |v, (lo, hi)| {
                    v.child(crate::ui::slide_number_input::SlideNumberInput::text_field(
                        &self.input,
                        "function-value",
                        t!("timeline.call_value"),
                        f64::from(lo)..=f64::from(hi),
                        1.,
                        false,
                        w,
                        cx,
                    ))
                },
            )
            .when_some(self.state.error.clone(), |v, e| {
                v.child(div().text_color(cx.theme().red).child(e))
            })
    }
}

#[derive(Clone)]
struct Lane {
    caller: String,
    address: Address,
    call: String,
    name: String,
    port: String,
    fps: f32,
    limit: f32,
    value: f32,
    curve: Option<String>,
    external: bool,
    follows_input: bool,
}
impl Lane {
    fn key(&self, owner: WeakEntity<EditorView>, constant: bool, w: &mut Window, cx: &mut App) {
        if self.external && !constant {
            return;
        }
        let create = self.curve.is_none();
        let curve = self
            .curve
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let input = match self.address.view.axis.domain {
            Domain::Seconds { fps, .. } => axis::frame_label(self.address.at, fps),
            _ => axis::number(self.address.at.into()),
        };
        let mode = if constant {
            t!("timeline.call_fixed")
        } else if create {
            t!("timeline.call_create_curve")
        } else {
            t!("timeline.change_sample")
        };
        let description = format!(
            "{mode}\n{}   {} {}    →    {}   0 … {} {}",
            self.caller,
            input,
            t!("timeline.frames_label"),
            self.name,
            axis::frame_label(self.limit, self.fps),
            t!("timeline.frames_label")
        );
        let title = format!("{}  ·  {}", self.name, t!("timeline.call_sample"));
        let lane = self.clone();
        confirm(
            owner,
            self.address.clone(),
            title,
            description,
            Field::Number(self.value * self.fps, 0., self.limit * self.fps),
            move |s| {
                let value = s.parse::<f32>()? / lane.fps;
                let owner = lane.address.view.definition.clone();
                let call = lane.call.clone();
                let port = lane.port.clone();
                Ok(if constant {
                    FunctionEdit::SetArgument {
                        owner,
                        call,
                        argument: FunctionArgument {
                            port,
                            value: FunctionValue::Constant {
                                unit: Unit::Seconds,
                                value,
                            },
                        },
                    }
                } else {
                    FunctionEdit::ArgumentKey {
                        owner,
                        call,
                        port,
                        axis: lane.address.view.axis.id.clone(),
                        create,
                        curve: curve.clone(),
                        coordinate: lane.address.at,
                        value,
                    }
                })
            },
            w,
            cx,
        )
    }
}

fn lanes(model: &DocumentState, address: &Address) -> Vec<Lane> {
    let Some(program) = model.function_program() else {
        return vec![];
    };
    let root = &address.view.definition;
    let Some(FunctionDef::Composite(c)) = program.definition(root) else {
        return vec![];
    };
    let mut inputs = address.view.fixed.clone();
    inputs.insert(address.view.axis.id.clone(), address.at);
    c.calls
        .iter()
        .filter_map(|edge| {
            let FunctionDef::Composite(child) = program.definition(&edge.function_id)? else {
                return None;
            };
            let port = child
                .inputs
                .iter()
                .find(|i| i.domain.unit() == Unit::Seconds)?;
            let Domain::Seconds { fps, duration, .. } = port.domain else {
                return None;
            };
            let args = program
                .arguments_at(root, &inputs, std::slice::from_ref(&edge.id))
                .ok()?;
            let name = motion_name(model, &edge.function_id);
            let argument = &edge.arguments[&port.id];
            let mut lane = Lane {
                caller: motion_name(model, root),
                address: address.clone(),
                call: edge.id.clone(),
                name,
                port: port.id.clone(),
                fps,
                limit: duration,
                value: args[&port.id],
                curve: None,
                external: matches!(argument, Argument::Output { .. }),
                follows_input: matches!(argument, Argument::Input(_)),
            };
            if let Some((source, shared)) =
                ports::mapping_curve(program, c, argument, &address.view.axis.id)
                && let FunctionDef::Curve(_) = program.definition(&source.function_id)?
            {
                lane.external = shared;
                lane.curve = Some(source.function_id.clone());
            }
            Some(lane)
        })
        .collect()
}

fn motion_name(model: &DocumentState, id: &str) -> String {
    model
        .motion_order()
        .iter()
        .filter_map(|m| model.motion_source(m))
        .find(|m| m.function_id == id)
        .map(|m| m.name.clone())
        .or_else(|| model.function_catalog().get(id).map(|t| t.name.clone()))
        .unwrap_or_else(|| id.into())
}
fn motion_outputs(model: &DocumentState, id: &str) -> String {
    let source = model.motion_source(id).unwrap();
    source
        .curves
        .iter()
        .map(|u| &u.application)
        .chain(
            source
                .skeletal
                .iter()
                .flat_map(|s| s.timelines.iter().map(|u| &u.application)),
        )
        .chain(model.function_applications(id))
        .filter_map(|app| match &app.target {
            Target::Control { input_id, .. } => Some(model.parameter(input_id)?.name.clone()),
            Target::Timeline {
                channel: TimelineTarget::Scalar { target, channel },
            } => Some(format!(
                "{} {channel:?}",
                model.bone(target).map_or(target, |b| &b.name)
            )),
            Target::Timeline {
                channel: TimelineTarget::Events | TimelineTarget::PhysicsReset { .. },
            } => None,
            t => Some(format!("{t:?}")),
        })
        .collect::<Vec<_>>()
        .join("   ·   ")
}

impl FunctionEditor {
    pub(super) fn key_selected_call(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.editable(w, cx) {
            return false;
        }
        let Some(h) = self.owner.upgrade() else {
            return false;
        };
        let e = &h.read(cx).editor;
        let Some(id) = e
            .function_view_state()
            .and_then(|v| v.focused_call.as_ref())
        else {
            return false;
        };
        let Some(p) = e.timeline_projection() else {
            return false;
        };
        let model = e.document().unwrap().skeletal_document();
        let address = Address {
            target: e.inspection_context_token().unwrap(),
            document: e.active_id().unwrap(),
            revision: model.content_id(),
            view: p.context.clone(),
            at: e.animation().unwrap().edit_time,
        };
        let Some(lane) = lanes(&model, &address).into_iter().find(|l| &l.call == id) else {
            return false;
        };
        lane.key(self.owner.clone(), false, w, cx);
        true
    }

    pub(super) fn motion_channels(
        &self,
        channels: &mut Channels,
        projection: &TimelineProjection,
        state: &TimelineViewState,
        time: f32,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let h = self.owner.upgrade()?;
        let e = &h.read(cx).editor;
        let model = e.call_curve_model()?;
        if !model.callable_functions_enabled() {
            return None;
        }
        let document = e.active_id()?;
        let enabled = self.can_edit(cx);
        let address = Address {
            target: e.inspection_context_token().unwrap(),
            document,
            revision: model.content_id(),
            view: projection.context.clone(),
            at: time.min(projection.duration as f32),
        };
        let choices = model
            .motion_order()
            .iter()
            .filter(|id| *id != &projection.clip_id)
            .filter_map(|id| {
                let m = model.motion_source(id)?;
                Some((
                    id.clone(),
                    m.function_id.clone(),
                    m.name.clone(),
                    motion_outputs(&model, id),
                ))
            })
            .collect::<Vec<_>>();
        let mut bar = div()
            .flex()
            .items_center()
            .px_2()
            .gap_1()
            .h(compact::rem(30.))
            .flex_shrink_0();

        let rows = lanes(&model, &address);
        let current = match rows.as_slice() {
            [only] => Some(only),
            _ => rows
                .iter()
                .find(|lane| state.focused_call.as_ref() == Some(&lane.call)),
        };
        if let Some(lane) = current
            && !self.header_compact
        {
            let unit = t!("timeline.frames_label");
            bar = bar.child(
                div()
                    .id("function-sample-readout")
                    .test_support()
                    .max_w(compact::rem(255.))
                    .mr_2()
                    .truncate()
                    .child(format!(
                        "{}  {} {unit}   →   {}  {} {unit}",
                        lane.caller,
                        axis::frame_label(address.at, projection.fps),
                        lane.name,
                        axis::frame_label(lane.value, lane.fps)
                    )),
            );
        }
        if !projection.context.path.is_empty() {
            let host = self.owner.clone();
            bar = bar.child(
                action_button(Button::new("function-context"), IconName::Eye)
                    .label(if e.parent_preview().is_some() {
                        t!("timeline.preview_parent")
                    } else {
                        t!("timeline.call_context")
                    })
                    .dropdown_menu(move |menu, _, cx| {
                        let Some(host) = host.upgrade() else {
                            return menu;
                        };
                        let e = &host.read(cx).editor;
                        let Some(doc) = e.document() else { return menu };
                        let model = doc.skeletal_document();
                        let Some(program) = model.function_program() else {
                            return menu;
                        };
                        let Some(instance) = e.timeline_projection().and_then(|p| {
                            p.context
                                .instance
                                .as_ref()
                                .and_then(|i| program.instances().get(i))
                        }) else {
                            return menu;
                        };
                        let Ok(values) = e.function_context_values() else {
                            return menu;
                        };
                        let mut menu = compact::menu(menu);
                        for (id, sample) in values {
                            let Some(a) = instance.applications.iter().find(|a| a.output_id == id)
                            else {
                                continue;
                            };
                            let label = match &a.target {
                                Target::Control { input_id, .. } => model
                                    .parameter(input_id)
                                    .map_or(input_id, |p| &p.name)
                                    .clone(),
                                Target::Timeline {
                                    channel: TimelineTarget::Scalar { target, channel },
                                } => format!(
                                    "{} {channel:?}",
                                    model.bone(target).map_or(target, |b| &b.name)
                                ),
                                _ => continue,
                            };
                            if let Some(value) = sample.scalar() {
                                menu = menu.item(PopupMenuItem::new(SharedString::from(format!(
                                    "{label}   {}",
                                    axis::number(value.into())
                                ))));
                            }
                        }
                        if e.motion_head_editable() {
                            let on = e.parent_preview().is_some();
                            let weak = host.downgrade();
                            let token = e.editing_context_token();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id("function-context-toggle").test_support().child(
                                        if on {
                                            t!("timeline.preview_local")
                                        } else {
                                            t!("timeline.preview_parent")
                                        },
                                    )
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = weak.update(cx, |o, cx| {
                                        let Some(token) = token
                                            .filter(|t| o.editor.editing_context_token_valid(*t))
                                        else {
                                            return;
                                        };
                                        let r = o.editor.toggle_parent_preview(token.document);
                                        o.complete_edit(r, cx);
                                    });
                                }),
                            );
                        }
                        menu
                    }),
            );
        }
        if let Some(program) = model.function_program() {
            let locations = program.locations(&projection.context.definition);
            let callers = locations
                .iter()
                .filter(|l| !l.path.is_empty())
                .map(|l| {
                    let name = model
                        .motion_source(&l.instance)
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| t!("timeline.character").into_owned());
                    format!("{} › {}", name, l.path.join(" › "))
                })
                .collect::<Vec<_>>();
            if !callers.is_empty() {
                bar = bar.child(
                    action_button(Button::new("function-uses"), IconName::Link)
                        .tooltip(t!("timeline.open_source_hint"))
                        .label(format!(
                            "{} · {}",
                            t!("timeline.linked_source"),
                            callers.len()
                        ))
                        .dropdown_menu(move |menu, _, _| {
                            let mut menu = compact::menu(menu);
                            for name in &callers {
                                menu =
                                    menu.item(PopupMenuItem::new(SharedString::from(name.clone())));
                            }
                            menu
                        }),
                );
            }
        }
        let owner = self.owner.clone();
        let here = address.clone();
        bar = bar.child(
            compact::button(Button::new("function-add"))
                .primary()
                .icon(IconName::Plus)
                .label(t!("timeline.insert_motion"))
                .tooltip(t!("timeline.call_add"))
                .disabled(!enabled || choices.is_empty())
                .dropdown_menu(move |m, _, _| {
                    let mut m = compact::menu(m);
                    for (id, function, label, targets) in &choices {
                        let (owner, here) = (owner.clone(), here.clone());
                        let description =
                            format!("{}  →  {}\n{}", t!("timeline.call_follow"), label, targets);
                        let title = format!("{}  ›  {label}", t!("timeline.call_add"));
                        let function = function.clone();
                        let item = SharedString::from(format!("function-add-{id}"));
                        let name = label.clone();
                        m = m.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(item.clone()).test_support().child(name.clone())
                            })
                            .on_click(move |_, w, cx| {
                                let edit = FunctionEdit::AddCall {
                                    owner: here.view.definition.clone(),
                                    function: function.clone(),
                                    id: Uuid::new_v4().to_string(),
                                    outputs: None,
                                    arguments: vec![FunctionArgument {
                                        port: "time".into(),
                                        value: FunctionValue::Input {
                                            input: here.view.axis.id.clone(),
                                        },
                                    }],
                                };
                                confirm(
                                    owner.clone(),
                                    here.clone(),
                                    title.clone(),
                                    description.clone(),
                                    Field::Confirm,
                                    move |_| Ok(edit.clone()),
                                    w,
                                    cx,
                                )
                            }),
                        );
                    }
                    m
                }),
        );
        bar = bar.children(self.template_menu(&model, &address, enabled));
        channels.tool(bar);
        for edge in model.function_calls(&projection.clip_id) {
            if rows.iter().any(|lane| lane.call == edge.id) {
                continue;
            }
            let Some(name) = model
                .function_catalog()
                .get(&edge.function_id)
                .map(|t| t.name.clone())
            else {
                continue;
            };
            let (label, actions) = channels::source_controls(
                &name,
                format!("function-label-{}", edge.id),
                format!("function-open-{}", edge.id),
                self.port_controls(&model, &address, edge, enabled),
                address.open_definition(self.owner.clone(), edge.id.clone()),
                cx,
            );
            channels.properties(&edge.id, &name, label, actions);
        }
        for lane in rows {
            self.lane(channels, &model, lane, state, enabled, cx);
        }
        Some(())
    }

    fn lane(
        &self,
        channels: &mut Channels,
        model: &DocumentState,
        lane: Lane,
        state: &TimelineViewState,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let curve = lane.curve.as_deref().and_then(|source| {
            let FunctionDef::Curve(curve) = model.function_program()?.definition(source)? else {
                return None;
            };
            Some((source, curve))
        });

        let id = lane.call.clone();
        let address = lane.address.clone();
        let selected = id.clone();
        let active = state.focused_call.as_ref() == Some(&id);
        let owner = self.owner.clone();
        let row = lane.clone();
        let keyed = curve.is_some_and(|(_, curve)| {
            function_curve::CurveSource::Local(curve).has_key(address.at)
        });
        let value = format!(
            "{} {}",
            axis::frame_label(lane.value, lane.fps),
            t!("timeline.frames_label")
        );
        let edit = value_button(
            Button::new(SharedString::from(format!("function-key-{id}"))),
            value,
            keyed,
            cx,
        )
        .tooltip(format!("{}   K", t!("timeline.change_sample")))
        .disabled(!enabled || lane.external)
        .on_click(move |_, w, cx| row.key(owner.clone(), false, w, cx));
        let timeline = cx.weak_entity();
        let name_id = id.clone();
        let route = address.clone();
        let open = move |owner: &WeakEntity<EditorView>, w: &mut Window, cx: &mut App| {
            let _ = owner.update(cx, |o, cx| {
                if !route.valid(o) || !o.prepare_property_inputs(route.document, w, cx) {
                    return;
                }
                let r = o.editor.enter_function(route.document, &name_id);
                o.complete_edit(r, cx);
            });
        };
        let double_click = open.clone();
        let caption = format!("{}  ·  {}", lane.name, t!("timeline.call_sample"));
        let name = div()
            .id(SharedString::from(format!("function-label-{id}")))
            .test_support()
            .role(Role::Button)
            .aria_label(caption.clone())
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .flex_1()
            .cursor_pointer()
            .child(
                Icon::new(IconName::Film)
                    .small()
                    .text_color(cx.theme().primary),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .child(lane.name.clone()),
            )
            .tooltip(move |w, cx| Tooltip::new(caption.clone()).build(w, cx))
            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, w, cx| {
                let enter = event.click_count == 2;
                let Ok(owner) = timeline.update(cx, |this, cx| {
                    if let Some(target) = this.target(cx) {
                        let _ = this.owner.update(cx, |o, _| {
                            o.editor
                                .focus_motion_call(target.binding, Some(selected.clone()));
                        });
                    }
                    w.focus(&this.focus, cx);
                    cx.notify();
                    this.owner.clone()
                }) else {
                    return;
                };
                if enter {
                    double_click(&owner, w, cx);
                }
            });
        let host = self.owner.clone();
        let wide = !self.header_tiny && self.item_column_width() >= compact::scaled(200., cx);
        let enter = action_button(
            Button::new(SharedString::from(format!("function-open-{id}"))),
            IconName::GitBranch,
        )
        .when(wide, |b| b.label(t!("timeline.open_source")))
        .accessibility_label(format!("{} {}", t!("timeline.open_source"), lane.name))
        .tooltip(t!("timeline.open_source_hint"))
        .on_click(move |_, w, cx| open(&host, w, cx));
        let tools = curve.and_then(|(source, curve)| {
            function_curve::tools(
                self.owner.clone(),
                &address,
                source,
                curve,
                lane.fps,
                enabled && !lane.external,
                cx,
            )
        });
        let menu = self.wiring_menu(model, &lane, enabled, cx);
        let line = || {
            div()
                .flex()
                .items_center()
                .w_full()
                .gap_1()
                .px_1()
                .min_w_0()
        };
        let left = div()
            .flex()
            .flex_col()
            .justify_center()
            .size_full()
            .gap_1()
            .child(line().child(name).child(enter))
            .child(
                line()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .pl_1()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("timeline.call_sample")),
                    )
                    .child(edit)
                    .children(tools)
                    .child(menu),
            );
        let plot = || {
            if let Some((source, curve)) = curve {
                self.curve_track(
                    &address,
                    source,
                    curve,
                    (0., lane.limit),
                    enabled && !lane.external,
                    Some(&id),
                    state,
                    cx,
                )
            } else {
                div()
                    .id(SharedString::from(format!("function-plot-{id}")))
                    .test_support()
                    .flex()
                    .items_center()
                    .px_3()
                    .text_color(cx.theme().muted_foreground)
                    .child(if lane.follows_input {
                        t!("timeline.call_follow")
                    } else if lane.external {
                        t!("timeline.call_output")
                    } else {
                        t!("timeline.call_fixed")
                    })
                    .flex_1()
                    .h_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, w, cx| {
                            this.begin_input_at(ev.position, w, cx)
                        }),
                    )
                    .into_any_element()
            }
        };
        channels.track(
            &lane.name,
            left.id(SharedString::from(format!("function-lane-{id}")))
                .test_support()
                .when(active, |d| {
                    d.bg(cx.theme().primary.opacity(0.12))
                        .border_l_2()
                        .border_color(cx.theme().primary)
                }),
            plot,
        );
    }

    fn wiring_menu(
        &self,
        model: &DocumentState,
        lane: &Lane,
        enabled: bool,
        _: &App,
    ) -> AnyElement {
        let lane = lane.clone();
        let owner = self.owner.clone();
        let snapshot = model.clone();
        let mut choices = vec![(
            t!("timeline.call_follow").into_owned(),
            FunctionEdit::SetArgument {
                owner: lane.address.view.definition.clone(),
                call: lane.call.clone(),
                argument: FunctionArgument {
                    port: lane.port.clone(),
                    value: FunctionValue::Input {
                        input: lane.address.view.axis.id.clone(),
                    },
                },
            },
        )];
        let program = model.function_program().unwrap();
        if let Some(FunctionDef::Composite(c)) = program.definition(&lane.address.view.definition) {
            for a in &c.calls {
                if a.id == lane.call {
                    continue;
                }
                for (output, unit) in
                    program.sampleable_scalar_outputs(&lane.address.view.definition, &a.id)
                {
                    if unit != Unit::Seconds {
                        continue;
                    }
                    let label = c
                        .calls
                        .iter()
                        .find(|edge| {
                            edge.arguments.values().any(
                                |arg| matches!(arg,Argument::Output{call_id,..} if call_id==&a.id),
                            )
                        })
                        .map(|edge| motion_name(model, &edge.function_id))
                        .unwrap_or_else(|| motion_name(model, &a.function_id));
                    let label = format!("{label} / {output}");
                    choices.push((
                        format!("{}  ·  {label}", t!("timeline.call_output")),
                        FunctionEdit::SetArgument {
                            owner: lane.address.view.definition.clone(),
                            call: lane.call.clone(),
                            argument: FunctionArgument {
                                port: lane.port.clone(),
                                value: FunctionValue::Output {
                                    call: a.id.clone(),
                                    output: output.into(),
                                },
                            },
                        },
                    ));
                }
            }
        }
        choices.push((
            t!("timeline.call_remove").into_owned(),
            FunctionEdit::RemoveCall {
                owner: lane.address.view.definition.clone(),
                call: lane.call.clone(),
            },
        ));
        compact::header_button(Button::new(SharedString::from(format!(
            "function-menu-{}",
            lane.call
        ))))
        .ghost()
        .icon(IconName::Ellipsis)
        .tooltip(t!("timeline.open_call_menu"))
        .accessibility_label(t!("timeline.open_call_menu").into_owned())
        .disabled(!enabled)
        .dropdown_menu(move |m, _, _| {
            let fixed = lane.clone();
            let host = owner.clone();
            let mut m = compact::menu(m).item(
                PopupMenuItem::element(|_, _| div().child(t!("timeline.call_fixed")))
                    .on_click(move |_, w, cx| fixed.key(host.clone(), true, w, cx)),
            );
            for entry in independent_keys(&snapshot, &lane) {
                let (address, host) = (lane.address.clone(), owner.clone());
                let title = format!("{}  ·  {}", t!("timeline.call_independent"), entry.name);
                let label = title.clone();
                let key = SharedString::from(format!("function-independent-{}", entry.key));
                m = m.item(
                    PopupMenuItem::element(move |_, _| {
                        div().id(key.clone()).test_support().child(label.clone())
                    })
                    .on_click(move |_, w, cx| {
                        let entry = entry.clone();
                        confirm(
                            host.clone(),
                            address.clone(),
                            title.clone(),
                            entry.path.join("  ›  "),
                            Field::Number(entry.value, -1e6, 1e6),
                            move |text| {
                                Ok(FunctionEdit::IndependentKey {
                                    instance: entry.instance.clone(),
                                    path: entry.path.clone(),
                                    definition: entry.source.clone(),
                                    key: entry.key.clone(),
                                    coordinate: entry.time,
                                    value: text.parse()?,
                                })
                            },
                            w,
                            cx,
                        )
                    }),
                );
            }
            for (label, action) in &choices {
                let (address, host, action) = (lane.address.clone(), owner.clone(), action.clone());
                let title = label.clone();
                let name = lane.name.clone();
                let label = title.clone();
                m = m.item(
                    PopupMenuItem::element(move |_, _| div().child(label.clone())).on_click(
                        move |_, w, cx| {
                            let action = action.clone();
                            confirm(
                                host.clone(),
                                address.clone(),
                                title.clone(),
                                name.clone(),
                                Field::Confirm,
                                move |_| Ok(action.clone()),
                                w,
                                cx,
                            )
                        },
                    ),
                );
            }
            m
        })
        .into_any_element()
    }
}

// Offer detachment only at a stored numeric key. No guess at an inverse
// mapping and no hidden key insertion on a mixed or interpolated pose.
#[derive(Clone)]
struct SourceKey {
    instance: String,
    path: Vec<String>,
    source: String,
    key: String,
    name: String,
    time: f32,
    value: f32,
}
fn independent_keys(model: &DocumentState, lane: &Lane) -> Vec<SourceKey> {
    use zipzi_core::function::Timeline;
    let Some(instance) = &lane.address.view.instance else {
        return vec![];
    };
    let Some(program) = model.function_program() else {
        return vec![];
    };
    let owner = &lane.address.view.definition;
    let Some(scope) = program
        .instances()
        .values()
        .find(|i| &i.function_id == owner)
    else {
        return vec![];
    };
    let Ok(values) = program.sample(
        owner,
        &std::collections::BTreeMap::from([(lane.address.view.axis.id.clone(), lane.address.at)]),
    ) else {
        return vec![];
    };
    scope
        .applications
        .iter()
        .filter_map(|a| {
            let sample = values.get(&a.output_id)?;
            if sample.path.first() != Some(&lane.call) {
                return None;
            }
            let source = sample.definition.clone();
            let (key, time, value) = match program.definition(&source)? {
                FunctionDef::Curve(c) => {
                    let t = sample.arguments[&c.input_id];
                    let k = std::iter::once(&c.initial)
                        .chain(c.segments.iter().map(|s| &s.end))
                        .find(|k| k.time == t)?;
                    (k.id.clone(), t, k.value)
                }
                FunctionDef::Timeline(Timeline::Scalar {
                    initial_key_id,
                    curve,
                }) => {
                    let t = sample.arguments[Timeline::INPUT];
                    let (id, k) = std::iter::once((initial_key_id, curve.initial))
                        .chain(curve.segments.iter().map(|s| (&s.key_id, s.end)))
                        .find(|(_, k)| k.time == t)?;
                    (id.clone(), t, k.value)
                }
                _ => return None,
            };
            let name = match &a.target {
                Target::Control { input_id, .. } => model.parameter(input_id)?.name.clone(),
                Target::Timeline {
                    channel: TimelineTarget::Scalar { target, channel },
                } => format!(
                    "{} {channel:?}",
                    model.bone(target).map_or(target, |b| &b.name)
                ),
                t => format!("{t:?}"),
            };
            let mut path = lane.address.view.path.clone();
            path.extend_from_slice(&sample.path);
            Some(SourceKey {
                instance: instance.clone(),
                path,
                source,
                key,
                name,
                time,
                value,
            })
        })
        .collect()
}
