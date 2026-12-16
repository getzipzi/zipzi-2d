//! Call lanes share the parent's ruler, seek gesture and display coordinates.
//! Source values are displayed in the child's units and saved in native units.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use uuid::Uuid;
use zipzi_core::{
    function::{
        Argument, Domain, FunctionArgument, FunctionDef, FunctionEdit, FunctionValue, Target,
        TimelineTarget, Unit,
    },
    state::{ContentId, DocumentState},
};
use zipzi_editor_core::{Document, EditPreview, FunctionView, PanelKind, WorkspaceKind};

#[derive(Clone)]
pub(super) struct Address {
    pub document: DocumentId,
    pub target: zipzi_editor_core::InspectionContextToken,
    pub revision: ContentId,
    pub view: FunctionView,
    pub at: f32,
}

impl Address {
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
        if editor.function_editor_enabled()
            && !matches!(
                editor.edit_target(),
                zipzi_editor_core::EditTarget::Character | zipzi_editor_core::EditTarget::Motion
            )
        {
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
            submit_label: t!("binding.apply").into(),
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
    address: Address,
    call: String,
    name: String,
    port: String,
    fps: f32,
    limit: f32,
    value: f32,
    curve: Option<String>,
    external: bool,
    private: bool,
    keys: Vec<f32>,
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
        let description = format!(
            "{}   ·   {}   →   {}   ·   {} FPS",
            self.address.view.axis.name,
            if constant {
                t!("timeline.call_fixed")
            } else if create {
                t!("timeline.call_create_curve")
            } else {
                t!("timeline.call_local")
            },
            self.name,
            self.fps
        );
        let title = format!("{}  /  {}", self.name, t!("timeline.call_sample"));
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
            let mut lane = Lane {
                address: address.clone(),
                call: edge.id.clone(),
                name,
                port: port.id.clone(),
                fps,
                limit: duration,
                value: args[&port.id],
                curve: None,
                external: false,
                private: model.function_catalog().contains_key(&edge.function_id),
                keys: vec![],
            };
            let argument = &edge.arguments[&port.id];
            lane.external = matches!(argument, Argument::Output { .. });
            if let Some((source, shared)) =
                ports::mapping_curve(program, c, argument, &address.view.axis.id)
                && let FunctionDef::Curve(body) = program.definition(&source.function_id)?
            {
                lane.external = shared;
                lane.curve = Some(source.function_id.clone());
                lane.keys = std::iter::once(body.initial.time)
                    .chain(body.segments.iter().map(|s| s.end.time))
                    .collect();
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

impl Timeline {
    pub(super) fn key_selected_call(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((document, view, id)) = &self.selected_call else {
            return false;
        };
        if !self.editable(w, cx) {
            return false;
        }
        let Some(h) = self.owner.upgrade() else {
            return false;
        };
        let e = &h.read(cx).editor;
        let Some(p) = e
            .timeline_projection()
            .filter(|p| e.active_id() == Some(*document) && &p.context == view)
        else {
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

    pub(super) fn call_rows(
        &self,
        projection: &TimelineProjection,
        state: &TimelineViewState,
        time: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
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
            .gap_2()
            .h(compact::rem(26.))
            .flex_shrink_0();
        if e.function_editor_enabled() {
            bar = bar.child(div().flex_1().min_w_0().child(self.function_tabs(cx)));
        }
        if !e.function_editor_enabled() && !projection.context.path.is_empty() {
            let owner = self.owner.clone();
            bar = bar.child(
                compact::header_button(Button::new("function-back"))
                    .icon(IconName::ChevronLeft)
                    .label(t!("timeline.call_back"))
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |o, cx| {
                            if !o.prepare_property_inputs(document, w, cx) {
                                return;
                            }
                            let r = o.editor.leave_function(document);
                            if r.is_ok() && o.editor.workspace() == WorkspaceKind::Modeling {
                                o.sync_workspace_layout(w, cx);
                                o.show_panel(PanelKind::AnimationTimeline, w, cx);
                            }
                            o.complete_edit(r, cx);
                        });
                    }),
            );
        }
        if !e.function_editor_enabled() {
            bar = bar.child(
                div()
                    .text_color(cx.theme().primary)
                    .child(e.function_breadcrumbs().join("  ›  ")),
            );
        }
        if !projection.context.path.is_empty() {
            let host = self.owner.clone();
            bar = bar.child(
                compact::header_button(Button::new("function-context"))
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
                        if e.function_editor_enabled() && e.motion_head_editable() {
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
            if !callers.is_empty() && e.function_editor_enabled() {
                bar = bar.child(
                    compact::header_button(Button::new("function-uses"))
                        .label(format!("{} · {}", t!("timeline.call_uses"), callers.len()))
                        .dropdown_menu(move |menu, _, _| {
                            let mut menu = compact::menu(menu);
                            for name in &callers {
                                menu =
                                    menu.item(PopupMenuItem::new(SharedString::from(name.clone())));
                            }
                            menu
                        }),
                );
            } else if !callers.is_empty() {
                bar = bar.child(
                    div()
                        .overflow_hidden()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "{}   {}",
                            t!("timeline.call_uses"),
                            callers.join(", ")
                        )),
                );
            }
        }
        let owner = self.owner.clone();
        let here = address.clone();
        bar = bar
            .when(!e.function_editor_enabled(), |b| b.child(div().flex_1()))
            .child(
                compact::header_button(Button::new("function-add"))
                    .label(t!("timeline.call_add"))
                    .disabled(!enabled || choices.is_empty())
                    .dropdown_menu(move |m, _, _| {
                        let mut m = compact::menu(m);
                        for (id, function, label, targets) in &choices {
                            let (owner, here) = (owner.clone(), here.clone());
                            let description = format!(
                                "{}  →  {}\n{}",
                                t!("timeline.call_follow"),
                                label,
                                targets
                            );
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
        let unified = e.function_editor_enabled();
        if unified {
            bar = bar.children(self.template_menu(&model, &address, enabled));
        }
        let rows = lanes(&model, &address);
        let mut body = div().flex().flex_col().flex_shrink_0().text_sm().child(bar);
        if unified {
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
                let id = edge.id.clone();
                let route = address.clone();
                let host = self.owner.clone();
                let label = div()
                    .id(SharedString::from(format!("function-label-{id}")))
                    .test_support()
                    .child(format!("ƒ {name}"))
                    .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                        if ev.click_count == 2 {
                            let _ = host.update(cx, |o, cx| {
                                if !route.valid(o)
                                    || !o.prepare_property_inputs(route.document, w, cx)
                                {
                                    return;
                                }
                                let result = o.editor.open_definition_call(route.document, &id);
                                o.complete_edit(result, cx);
                            });
                        }
                    });
                body = body.child(
                    control_functions::grid_row(26.)
                        .child(label)
                        .children(self.port_controls(&model, &address, edge, enabled)),
                );
            }
        }
        if !rows.is_empty() {
            let mut list = div()
                .id("function-lanes")
                .flex()
                .flex_col()
                .max_h(compact::rem(108.))
                .overflow_y_scroll();
            for lane in rows {
                let open = !unified
                    && lane.private
                    && self
                        .selected_call
                        .as_ref()
                        .is_some_and(|(doc, view, call)| {
                            *doc == address.document && *view == address.view && call == &lane.call
                        });
                let outputs = open.then(|| self.private_keys(&model, &lane, enabled, cx));
                list = list
                    .child(self.lane(&model, lane, state, enabled, cx))
                    .children(outputs);
            }
            body = body.child(list);
        }
        Some(body.into_any_element())
    }

    fn lane(
        &self,
        model: &DocumentState,
        lane: Lane,
        state: &TimelineViewState,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let range = state.time_range;
        let unified = self
            .owner
            .upgrade()
            .is_some_and(|h| h.read(cx).editor.function_editor_enabled());
        let curve = lane
            .curve
            .as_deref()
            .filter(|_| unified)
            .and_then(|source| {
                let FunctionDef::Curve(curve) = model.function_program()?.definition(source)?
                else {
                    return None;
                };
                Some((source, curve))
            });
        let expanded = curve.is_some() && state.mode == TimelineDisplayMode::Curves;
        let id = lane.call.clone();
        let address = lane.address.clone();
        let selected = (address.document, address.view.clone(), id.clone());
        let active = self.selected_call.as_ref() == Some(&selected);
        let lane_target = selected.clone();
        let panel = self.target(cx).map(|t| t.binding);
        let selection = self
            .owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.call_key_selection().cloned())
            .filter(|s| {
                active && panel == Some(s.binding) && lane.curve.as_ref() == Some(&s.source)
            });
        let selection = selection.as_ref();
        let owner = self.owner.clone();
        let row = lane.clone();
        let edit = compact::header_button(Button::new(SharedString::from(format!(
            "function-key-{id}"
        ))))
        .label(format!("{}  K", axis::frame_label(lane.value, lane.fps)))
        .disabled(!enabled || lane.external)
        .on_click(move |_, w, cx| row.key(owner.clone(), false, w, cx));
        let timeline = cx.weak_entity();
        let name_id = id.clone();
        let route = address.clone();
        let private = lane.private && !unified;
        let left = div()
            .flex()
            .items_center()
            .gap_1()
            .pl_2()
            .w(self.item_column_width())
            .flex_shrink_0()
            .child(
                div()
                    .id(SharedString::from(format!("function-label-{id}")))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(format!("ƒ {}  {}", lane.name, t!("timeline.call_sample")))
                    .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, w, cx| {
                        let enter = event.click_count == 2 && !private;
                        let Ok(owner) = timeline.update(cx, |this, cx| {
                            this.selected_call = (!enter).then(|| selected.clone());
                            w.focus(&this.focus, cx);
                            cx.notify();
                            this.owner.clone()
                        }) else {
                            return;
                        };
                        if enter {
                            let _ = owner.update(cx, |o, cx| {
                                if !route.valid(o)
                                    || !o.prepare_property_inputs(route.document, w, cx)
                                {
                                    return;
                                }
                                let r = o.editor.enter_function(route.document, &name_id);
                                o.complete_edit(r, cx);
                            });
                        }
                    }),
            )
            .child(edit)
            .children(curve.and_then(|(source, curve)| {
                function_curve::tools(
                    self.owner.clone(),
                    &address,
                    source,
                    curve,
                    lane.fps,
                    enabled && !lane.external,
                )
            }))
            .child(self.wiring_menu(model, &lane, enabled, cx));
        let fraction = |v: f32| ((f64::from(v) - range.0) / (range.1 - range.0)) as f32;
        let plot_size = curve.map(|(source, body)| match self.gesture() {
            Some(input::Gesture::CallCurve(drag)) if drag.source == source => drag.plot,
            _ => function_curve::Plot::new(
                body,
                range,
                55. * compact::scale(cx),
                self.graph.get().size.width.as_f32(),
                lane.limit,
            ),
        });
        let handles = curve
            .zip(plot_size)
            .filter(|_| expanded && enabled && !lane.external)
            .and_then(|((source, body), plot)| {
                Some((source, plot, plot.handles(body, address.at)?))
            });
        let snap = match address.view.axis.domain {
            Domain::Seconds { fps, .. } if state.snap => Some(fps),
            _ => None,
        };
        let graph = self.graph.get();
        let selection_box = match self.gesture() {
            Some(input::Gesture::CallRange(drag)) if lane.curve.as_ref() == Some(&drag.source) => {
                Some(
                    div()
                        .absolute()
                        .left(drag.start.min(drag.current) - graph.origin.x)
                        .w((drag.start - drag.current).abs())
                        .h_full()
                        .border_1()
                        .border_color(cx.theme().primary)
                        .bg(cx.theme().primary.opacity(0.14)),
                )
            }
            _ => None,
        };
        let range_target = lane_target.clone();
        let selectable = curve
            .filter(|_| enabled && !lane.external)
            .map(|(s, c)| (s.to_owned(), c.clone()));
        let plot = div()
            .id(SharedString::from(format!("function-plot-{id}")))
            .test_support()
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .children(curve.filter(|_| expanded).map(|(_, curve)| {
                function_curve::graph(
                    curve,
                    range,
                    cx.theme().primary,
                    plot_size,
                    handles.as_ref().map(|h| &h.2),
                )
            }))
            .children(
                lane.keys
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(index, time)| (index, time, fraction(time)))
                    .filter(|(_, _, x)| (0.0..=1.).contains(x))
                    .map(|(index, time, x)| {
                        let owner = self.owner.clone();
                        let binding = address.clone();
                        let lane_target = lane_target.clone();
                        let timeline = cx.weak_entity();
                        let drag =
                            curve
                                .filter(|_| enabled && !lane.external)
                                .and_then(|(source, c)| {
                                    let key = if index == 0 {
                                        &c.initial
                                    } else {
                                        &c.segments.get(index - 1)?.end
                                    };
                                    Some(function_curve::Drag {
                                        token: None,
                                        origin: Point::default(),
                                        source: source.to_owned(),
                                        keys: vec![key.id.clone()],
                                        point: key.point(),
                                        fps: snap,
                                        plot: plot_size?,
                                        handle: None,
                                        vertical: expanded,
                                        limit: lane.limit,
                                        last: None,
                                    })
                                });
                        let highlighted = drag.as_ref().is_some_and(|d| {
                            selection.is_some_and(|s| s.keys.contains(&d.keys[0]))
                        });
                        let other_keys = selection.filter(|_| highlighted).map(|s| s.keys.clone());
                        div()
                            .when(highlighted, |d| d.bg(cx.theme().primary.opacity(0.25)))
                            .id(SharedString::from(format!(
                                "function-marker-{id}-{}",
                                time.to_bits()
                            )))
                            .test_support()
                            .absolute()
                            .left(relative(x))
                            .ml(compact::rem(-5.))
                            .w(compact::rem(10.))
                            .h_full()
                            .cursor_pointer()
                            .text_color(cx.theme().primary)
                            .when(!expanded, |d| {
                                d.flex().items_center().justify_center().child("◆")
                            })
                            .when(unified, |d| {
                                d.on_mouse_down(MouseButton::Left, move |event, w, cx| {
                                    cx.stop_propagation();
                                    let located = owner.update(cx, |o, cx| {
                                        if !binding.valid(o)
                                            || !o.prepare_property_inputs(binding.document, w, cx)
                                        {
                                            return false;
                                        }
                                        let result = o.editor.seek_timeline(binding.document, time);
                                        let ok = result.is_ok();
                                        o.complete_edit(result, cx);
                                        ok
                                    });
                                    if let (Ok(true), Some(mut drag)) = (located, drag.clone()) {
                                        let _ = timeline.update(cx, |this, cx| {
                                            if this.gesture().is_some() || !this.editable(w, cx) {
                                                return;
                                            }
                                            w.focus(&this.focus, cx);
                                            let Some(panel) = panel else { return };
                                            this.selected_call = Some(lane_target.clone());
                                            if let Some(keys) = &other_keys {
                                                let anchor = drag.keys[0].clone();
                                                drag.keys.extend(
                                                    keys.iter().filter(|k| **k != anchor).cloned(),
                                                );
                                            }
                                            let _ = this.owner.update(cx, |o, _| {
                                                o.editor.set_call_key_selection(
                                                    panel,
                                                    Some(zipzi_editor_core::CallKeySelection {
                                                        binding: panel,
                                                        source: drag.source.clone(),
                                                        keys: drag.keys.clone(),
                                                    }),
                                                )
                                            });
                                            drag.origin = event.position;
                                            this.set_gesture(input::Gesture::CallCurve(drag));
                                            cx.notify();
                                        });
                                    }
                                })
                            })
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(fraction(address.at)))
                    .h_full()
                    .w(px(1.))
                    .bg(cx.theme().primary),
            )
            .children(
                handles
                    .map(|(source, plot, h)| h.controls(source, plot, &address, &self.owner, cx))
                    .unwrap_or_default(),
            )
            .children(selection_box)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, w, cx| {
                    if event.click_count != 1 {
                        return;
                    }

                    if event.modifiers.shift
                        && let (Some((source, curve)), Some(binding)) = (&selectable, panel)
                        && this.editable(w, cx)
                        && this.gesture().is_none()
                    {
                        let bounds = this.graph.get();
                        let positions = std::iter::once(&curve.initial)
                            .chain(curve.segments.iter().map(|s| &s.end))
                            .map(|key| {
                                (
                                    bounds.origin.x
                                        + bounds.size.width
                                            * ((key.time as f64 - range.0) / (range.1 - range.0))
                                                as f32,
                                    key.id.clone(),
                                )
                            })
                            .collect();
                        w.focus(&this.focus, cx);
                        this.selected_call = Some(range_target.clone());
                        this.set_gesture(input::Gesture::CallRange(function_curve::RangeDrag {
                            start: event.position.x,
                            current: event.position.x,
                            source: source.clone(),
                            binding,
                            positions,
                        }));
                        cx.stop_propagation();
                        cx.notify();
                    } else {
                        this.begin_seek_at(event.position, w, cx);
                    }
                }),
            );
        div()
            .id(SharedString::from(format!("function-lane-{id}")))
            .test_support()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(compact::rem(if expanded { 55. } else { 25. }))
            .when(active, |d| d.bg(cx.theme().secondary))
            .child(left)
            .child(plot)
            .into_any_element()
    }

    // A forked composite has no playback registration. Keep its numeric
    // keys reachable in the row where the user detached this occurrence.
    fn private_keys(
        &self,
        model: &DocumentState,
        lane: &Lane,
        enabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let selected = (
            lane.address.document,
            lane.address.view.clone(),
            lane.call.clone(),
        );
        let mut row = div()
            // The frame clears the selected call on pointer down. Keep this
            // detail row mounted until its button receives the release.
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, _, _| {
                this.selected_call = Some(selected.clone());
            }))
            .flex()
            .items_center()
            .pl_3()
            .gap_2()
            .h(compact::rem(25.))
            .flex_shrink_0();
        let program = model.function_program().unwrap();
        let keys = independent_keys(model, lane);
        if keys.is_empty() {
            row = row
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(t!("timeline.call_sample")),
                )
                .child(axis::number(f64::from(lane.value * lane.fps)));
        }
        for entry in keys {
            let label = format!("{}   {}", entry.name, axis::number(entry.value.into()));
            if model.function_definition(&entry.source).is_none()
                || program.locations(&entry.source).len() != 1
            {
                row = row.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{}  ·  {label}", t!("timeline.call_shared_key"))),
                );
                continue;
            }
            let owner = self.owner.clone();
            let address = lane.address.clone();
            let name = lane.name.clone();
            let key = SharedString::from(format!("function-private-{}", entry.key));
            row = row.child(
                compact::header_button(Button::new(key))
                    .label(label)
                    .disabled(!enabled)
                    .on_click(move |_, w, cx| {
                        let entry = entry.clone();
                        confirm(
                            owner.clone(),
                            address.clone(),
                            t!("timeline.call_private").into_owned(),
                            format!("{} › {}", name, entry.name),
                            Field::Number(entry.value, -1e6, 1e6),
                            move |text| {
                                Ok(FunctionEdit::MoveKey {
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
        row.into_any_element()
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
                for (output, unit) in program.scalar_outputs(&a.function_id) {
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
        .icon(IconName::Ellipsis)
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
