//! Call lanes share the parent's ruler, seek gesture and display coordinates.
//! Source values are displayed in the child's units and saved in native units.
pub(super) mod sample;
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

#[derive(Clone, PartialEq)]
pub(super) struct Address {
    pub document: DocumentId,
    pub target: zipzi_editor_core::InspectionContextToken,
    pub revision: ContentId,
    pub parameter_source: Option<zipzi_editor_core::ParameterTimelineSource>,
    pub view: PortView,
    pub at: f32,
}

/// Port edits also work on constant definitions without a coordinate.
#[derive(Clone, PartialEq)]
pub(super) struct PortView {
    pub instance: Option<String>,
    pub path: Vec<String>,
    pub definition: String,
    pub axis: Option<zipzi_core::function::Input>,
    pub fixed: zipzi_core::function::Arguments,
}
impl From<FunctionView> for PortView {
    fn from(v: FunctionView) -> Self {
        Self {
            instance: v.instance,
            path: v.path,
            definition: v.definition,
            axis: Some(v.axis),
            fixed: v.fixed,
        }
    }
}
impl PortView {
    pub(super) fn definition(v: &zipzi_editor_core::DefinitionView) -> (Self, f32) {
        if let Some((view, at)) = v.axis_view() {
            return (view.into(), at);
        }
        (
            Self {
                instance: v.instance.clone(),
                path: v.path.clone(),
                definition: v.definition.clone(),
                axis: None,
                fixed: v.values.clone(),
            },
            0.,
        )
    }
}
impl Address {
    /// Only tracks with a ruler use this accessor. Port menus use view.axis.
    pub(super) fn axis(&self) -> &zipzi_core::function::Input {
        self.view
            .axis
            .as_ref()
            .expect("track requires a coordinate")
    }

    pub(super) fn apply(
        &self,
        owner: &WeakEntity<EditorView>,
        edits: Vec<FunctionEdit>,
        w: &mut Window,
        cx: &mut App,
    ) {
        _ = owner.update(cx, |o, cx| {
            if !self.valid(o) || !o.prepare_property_inputs(self.document, w, cx) || !self.valid(o)
            {
                return;
            }
            let result = o
                .editor
                .document()
                .unwrap()
                .plan_functions(edits)
                .and_then(|plan| o.editor.execute_function(self.document, &plan))
                .map(|_| ());
            o.complete_edit(result, cx);
        });
    }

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
                .map(PortView::definition)
                .is_some_and(|(v, at)| v == self.view && at == self.at);
        }
        if !matches!(
            editor.edit_target(),
            zipzi_editor_core::EditTarget::Character | zipzi_editor_core::EditTarget::Motion
        ) {
            return false;
        }
        if editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling) {
            doc.parameter_timeline().is_some_and(|p| {
                self.parameter_source.as_ref() == Some(&p.source())
                    && PortView::from(p.context.clone()) == self.view
                    && p.cursor == self.at
            })
        } else {
            editor
                .timeline_projection()
                .is_some_and(|p| PortView::from(p.context.clone()) == self.view)
                && editor
                    .animation()
                    .is_some_and(|a| !a.playing && a.edit_time == self.at)
        }
    }
}

#[derive(Clone)]
pub(super) enum Field {
    Number(f32, f32, f32),
    Independent(f32),
    Name(String),
    Immediate,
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
    open_call_form(
        owner,
        address,
        title,
        description,
        field,
        Action::Direct(Box::new(action)),
        w,
        cx,
    )
}

use super::weight_grid::GridReview;
type Prepare = Box<dyn Fn(&Document, &str) -> anyhow::Result<GridReview>>;
enum Action {
    Direct(Box<dyn Fn(&mut zipzi_editor_core::Editor, DocumentId, &str) -> anyhow::Result<()>>),
    Preview {
        prepare: Prepare,
        candidate: Option<(String, GridReview)>,
    },
}

/// Keep the exact draft visible in the inline form until the next input,
/// cancellation, or publication. Never replay an edit at confirmation.
pub(super) fn confirm_preview(
    owner: WeakEntity<EditorView>,
    address: Address,
    title: String,
    field: Field,
    prepare: impl Fn(&Document, &str) -> anyhow::Result<GridReview> + 'static,
    w: &mut Window,
    cx: &mut App,
) {
    open_call_form(
        owner,
        address,
        title,
        String::new(),
        field,
        Action::Preview {
            prepare: Box::new(prepare),
            candidate: None,
        },
        w,
        cx,
    )
}

fn open_call_form(
    owner: WeakEntity<EditorView>,
    address: Address,
    title: String,
    description: String,
    field: Field,
    action: Action,
    w: &mut Window,
    cx: &mut App,
) {
    if w.has_active_dialog(cx) {
        return;
    }
    let text = match field {
        Field::Number(v, ..) | Field::Independent(v) => v.to_string(),
        Field::Name(ref name) => name.clone(),
        Field::Immediate => {
            let Action::Direct(action) = action else {
                unreachable!()
            };
            let _ = owner.update(cx, |o, cx| {
                if !address.valid(o)
                    || !o.prepare_property_inputs(address.document, w, cx)
                    || !address.valid(o)
                {
                    return;
                }
                let result = action(&mut o.editor, address.document, "");
                o.complete_edit(result, cx);
            });
            return;
        }
    };
    let input = cx.new(|cx| InputState::new(w, cx).default_value(text));
    input.update(cx, |input, cx| input.select_all(w, cx));
    let dialog = cx.new(|cx: &mut Context<CallDialog>| {
        let mut state = FormDialogState::new(cx);
        state.set_validation(true, true);
        let events = cx.subscribe_in(&input, w, |this, _, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                this.state.edited();
                this.refresh_preview(cx);
                cx.notify();
            }
            if matches!(this.field, Field::Independent(_)) {
                form_dialog::input_enter(event, w, cx);
            } else if matches!(
                event,
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false
                }
            ) {
                this.finish(true, w, cx);
            }
        });
        let mut dialog = CallDialog {
            title: title.clone(),
            owner,
            address,
            description,
            field,
            input,
            state,
            action,
            _events: events,
        };
        dialog.refresh_preview(cx);
        dialog
    });
    let d = dialog.read(cx);
    let initial_focus = d.input.read(cx).focus_handle(cx);
    if !matches!(d.field, Field::Independent(_)) {
        if let Some(panel) = d.panel(cx) {
            panel.update(cx, |this, cx| {
                this.link_form = None;
                this.output_form = None;
                this.track_picker = None;
                this.call_form = Some(dialog);
                cx.notify();
            });
            w.defer(cx, move |w, cx| w.focus(&initial_focus, cx));
        }
        return;
    }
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
pub(super) struct CallDialog {
    title: String,
    owner: WeakEntity<EditorView>,
    address: Address,
    description: String,
    field: Field,
    input: Entity<InputState>,
    state: FormDialogState,
    action: Action,
    _events: Subscription,
}
impl CallDialog {
    fn refresh_preview(&mut self, cx: &App) {
        let Action::Preview { prepare, candidate } = &mut self.action else {
            return;
        };
        let text = self.input.read(cx).value().trim().to_owned();
        if candidate
            .as_ref()
            .is_some_and(|(current, _)| *current == text)
        {
            return;
        }
        *candidate = None;
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let view = host.read(cx);
        if !self.address.valid(view) {
            return;
        }
        match prepare(view.editor.document().unwrap(), &text) {
            Ok(review) => {
                self.description = review.description.clone();
                self.state.error = None;
                *candidate = Some((text, review));
            }
            Err(error) => self.state.error = Some(error.to_string()),
        }
    }

    fn panel(&self, cx: &App) -> Option<Entity<FunctionEditor>> {
        Some(
            self.owner
                .upgrade()?
                .read(cx)
                .dock
                .as_ref()?
                .timeline
                .clone(),
        )
    }
    fn finish(&mut self, apply: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.panel(cx) else { return };
        if panel.read(cx).call_form.as_ref() != Some(&cx.entity()) {
            return;
        }
        if apply && let Err(error) = self.submit(w, cx) {
            self.state.error = Some(error.to_string());
            cx.notify();
            return;
        }
        panel.update(cx, |this, cx| {
            this.call_form = None;
            w.focus(&this.focus, cx);
            cx.notify();
        });
    }
    pub(super) fn valid(&self, host: &EditorView) -> bool {
        self.address.valid(host)
    }
    fn inline(&self, cx: &Context<Self>) -> AnyElement {
        use gpui_kit::component::input::{Escape, Input};
        let name = matches!(self.field, Field::Name(_));
        let more = matches!(
            self.action,
            Action::Preview {
                candidate: Some(_),
                ..
            }
        )
        .then(|| {
            let form = cx.weak_entity();
            Button::new("weight-grid-continue")
                .small()
                .label(t!("timeline.grid_continue"))
                .dropdown_menu(move |menu, _, cx| {
                    let Some(form) = form.upgrade() else {
                        return menu;
                    };
                    form.update(cx, |this, cx| {
                        this.refresh_preview(cx);
                        let Some(panel) = this.panel(cx) else {
                            return menu;
                        };
                        if panel.read(cx).call_form.as_ref() != Some(&form) {
                            return menu;
                        }
                        let Action::Preview {
                            candidate: Some((_, review)),
                            ..
                        } = &this.action
                        else {
                            return menu;
                        };
                        review.menu(menu, &this.address, &this.owner, &panel.downgrade())
                    })
                })
        });
        div()
            .id("function-inline")
            .test_support()
            .track_focus(&self.state.focus)
            .flex()
            .w_full()
            .items_center()
            .gap_2()
            .p_1()
            .flex_shrink_0()
            .overflow_x_scroll()
            .capture_action(
                cx.listener(|this, cmd: &crate::actions::RunCommand, w, cx| {
                    use zipzi_editor_core::CommandId;
                    if matches!(
                        cmd.id,
                        CommandId::CommitProperty | CommandId::CancelProperty
                    ) && this.input.read(cx).focus_handle(cx).is_focused(w)
                    {
                        this.finish(cmd.id == CommandId::CommitProperty, w, cx);
                        cx.stop_propagation();
                    } else {
                        cx.propagate()
                    }
                }),
            )
            .capture_action(cx.listener(|this, _: &Escape, w, cx| {
                this.finish(false, w, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .max_w(compact::rem(180.))
                    .truncate()
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .w(compact::rem(if name { 148. } else { 88. }))
                    .flex_shrink_0()
                    .child(Input::new(&self.input).small().id(if name {
                        "function-name"
                    } else {
                        "function-value"
                    })),
            )
            .child(
                Button::new("function-submit")
                    .small()
                    .label(t!("timeline.apply_change"))
                    .on_click(cx.listener(|this, _, w, cx| this.finish(true, w, cx))),
            )
            .children(more)
            .child(
                Button::new("function-cancel")
                    .ghost()
                    .xsmall()
                    .icon(IconName::X)
                    .on_click(cx.listener(|this, _, w, cx| this.finish(false, w, cx))),
            )
            .child(
                div()
                    .text_color(if self.state.error.is_some() {
                        cx.theme().red
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(
                        self.state
                            .error
                            .clone()
                            .unwrap_or_else(|| self.description.replace('\n', " · ")),
                    ),
            )
            .into_any_element()
    }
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
        // Text input can be committed before GPUI delivers the queued Change.
        // Reuse the cached plan whenever the displayed text is already current.
        self.refresh_preview(cx);
        let text = self.input.read(cx).value();
        let range = match self.field {
            Field::Number(_, lo, hi) => Some((lo, hi)),
            Field::Independent(_) => Some((-1e6, 1e6)),
            _ => None,
        };
        if let Some((lo, hi)) = range {
            anyhow::ensure!(
                text.trim()
                    .parse::<f32>()
                    .is_ok_and(|v| (lo..=hi).contains(&v)),
                "{lo} … {hi}"
            );
        }
        self.owner.update(cx, |o, cx| -> anyhow::Result<()> {
            anyhow::ensure!(self.address.valid(o), "{}", t!("timeline.call_stale"));
            match &self.action {
                Action::Direct(run) => run(&mut o.editor, self.address.document, text.trim())?,
                Action::Preview { candidate, .. } => {
                    let Some((_, review)) = candidate.as_ref().filter(|(s, _)| s == text.trim())
                    else {
                        anyhow::bail!(
                            "{}",
                            self.state
                                .error
                                .clone()
                                .unwrap_or_else(|| t!("timeline.call_stale").into_owned())
                        );
                    };
                    o.editor
                        .execute_function(self.address.document, &review.plan)?;
                }
            }
            o.redraw(cx);
            Ok(())
        })??;
        Ok(())
    }
}
impl Render for CallDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !matches!(self.field, Field::Independent(_)) {
            return self.inline(cx);
        }
        div()
            .id("function-dialog")
            .test_support()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .child(self.description.clone())
            .child(crate::ui::slide_number_input::SlideNumberInput::text_field(
                &self.input,
                "function-value",
                t!("timeline.call_value"),
                -1e6..=1e6,
                1.,
                false,
                w,
                cx,
            ))
            .when_some(self.state.error.clone(), |v, e| {
                v.child(div().text_color(cx.theme().red).child(e))
            })
            .into_any_element()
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
    fn set_constant(&self, owner: WeakEntity<EditorView>, w: &mut Window, cx: &mut App) {
        let input = match self.address.axis().domain {
            Domain::Seconds { fps, .. } => axis::frame_label(self.address.at, fps),
            _ => axis::number(self.address.at.into()),
        };
        let mode = t!("timeline.call_fixed");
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
                Ok(FunctionEdit::SetArgument {
                    owner,
                    call,
                    argument: FunctionArgument {
                        port,
                        value: FunctionValue::Constant {
                            unit: Unit::Seconds,
                            value,
                        },
                    },
                })
            },
            w,
            cx,
        )
    }
}

pub(super) fn samples(model: &DocumentState, address: &Address) -> Vec<(String, String, String)> {
    lanes(model, address)
        .into_iter()
        .map(|lane| {
            let caption = format!(
                "{}  {} {}",
                t!("timeline.call_sample"),
                axis::frame_label(lane.value, lane.fps),
                t!("timeline.frames_label")
            );
            (lane.call, lane.name, caption)
        })
        .collect()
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
    inputs.insert(address.axis().id.clone(), address.at);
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
                ports::mapping_curve(program, c, argument, &address.axis().id)
                && let FunctionDef::Curve(_) = program.definition(&source.function_id)?
            {
                lane.external = shared;
                lane.curve = Some(source.function_id.clone());
            }
            Some(lane)
        })
        .collect()
}

pub(super) fn motion_name(model: &DocumentState, id: &str) -> String {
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
        let Some(id) = e.function_view_state().and_then(|v| v.focused_call.clone()) else {
            return false;
        };
        self.focus_sample(&id, w, cx);
        true
    }

    pub(super) fn motion_channels(
        &mut self,
        channels: &mut Channels,
        projection: &TimelineProjection,
        state: &TimelineViewState,
        time: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let h = self.owner.upgrade()?;
        let e = &h.read(cx).editor;
        let model = e.call_curve_model()?;
        let document = e.active_id()?;
        let enabled = self.can_edit(cx);
        let address = Address {
            parameter_source: None,
            target: e.inspection_context_token().unwrap(),
            document,
            revision: model.content_id(),
            view: projection.context.clone().into(),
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
        let mut has_context = !projection.context.path.is_empty();
        let mut bar = div()
            .flex()
            .items_center()
            .px_2()
            .gap_1()
            .h(compact::rem(24.))
            .flex_shrink_0();

        let rows = lanes(&model, &address);
        self.samples
            .retain(|id, _| rows.iter().any(|row| &row.call == id));
        if !projection.context.path.is_empty() {
            let host = self.owner.clone();
            bar = bar.child(
                action_button(Button::new("function-context"), IconName::GitBranch)
                    .accessibility_label(t!("timeline.call_context").into_owned())
                    .tooltip(t!("timeline.call_context"))
                    .when(!self.header_compact, |b| {
                        b.label(t!("timeline.call_context"))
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
                        menu
                    }),
            );
        }
        if let Some(program) = model.function_program() {
            let locations = program.locations(&projection.context.definition);
            let callers = locations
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
                has_context = true;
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
        if !projection.context.path.is_empty() {
            let parent = e.parent_preview().is_some();
            let token = e.editing_context_token();
            let mut modes = Vec::new();
            for (id, label, tip, selected) in [
                (
                    "function-context-local",
                    t!("timeline.solo"),
                    t!("timeline.preview_local"),
                    !parent,
                ),
                (
                    "function-context-toggle",
                    t!("timeline.parent_pose"),
                    t!("timeline.preview_parent"),
                    parent,
                ),
            ] {
                let weak = self.owner.clone();
                modes.push(
                    compact::header_button(compact::toggle(Button::new(id), selected))
                        .role(Role::RadioButton)
                        .label(label.clone().into_owned())
                        .accessibility_label(label)
                        .tooltip(tip)
                        .disabled(!e.paused_motion())
                        .on_click(move |_, _, cx| {
                            _ = weak.update(cx, |o, cx| {
                                let Some(token) =
                                    token.filter(|t| o.editor.editing_context_token_valid(*t))
                                else {
                                    return;
                                };
                                if (o.editor.parent_preview().is_some())
                                    == (id == "function-context-toggle")
                                {
                                    return;
                                }
                                let r = o.editor.toggle_parent_preview(token.document);
                                o.complete_edit(r, cx);
                            });
                        }),
                );
            }
            bar = bar.child(compact::group(
                "function-preview-modes",
                t!("timeline.call_context"),
                Axis::Horizontal,
                modes,
            ));
        }
        if has_context {
            channels.context = Some(bar.into_any_element());
        }
        let templates = self.template_items(&model, &address);
        let picker = cx.weak_entity();
        let source = address.clone();
        let catalog = projection.channels.clone();
        let bar = div().flex().flex_shrink_0().items_center().gap_1().child(
            compact::button(Button::new("function-add"))
                .primary()
                .icon(IconName::Plus)
                .accessibility_label(t!("timeline.add_content").into_owned())
                .when(
                    !self.header_compact
                        && self
                            .toolbar_width
                            .is_some_and(|w| w >= compact::scaled(860., cx)),
                    |b| b.label(t!("timeline.add_content")),
                )
                .tooltip(t!("timeline.add_content"))
                .disabled(!enabled)
                .dropdown_menu(move |m, _, _| {
                    let mut m = compact::menu(m).scrollable(true);
                    for (parameters, key, name) in [
                        (true, "track-add-parameter", t!("timeline.track_parameter")),
                        (false, "track-add-property", t!("timeline.track_property")),
                    ] {
                        let choices: Vec<_> = catalog
                            .iter()
                            .filter(|ch| {
                                ch.editable
                                    && ch.tracks.is_empty()
                                    && ch.id.has_scalar_value()
                                    && matches!(ch.id, TimelineChannelId::Parameter(_))
                                        == parameters
                            })
                            .map(|ch| (ch.id.clone(), ch.name.clone(), ch.runtime_id.clone()))
                            .collect();
                        if choices.is_empty() {
                            continue;
                        }
                        let panel = picker.clone();
                        let address = source.clone();
                        let label = name.into_owned();
                        m = m.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(key).test_support().child(label.clone())
                            })
                            .on_click(move |_, w, cx| {
                                let _ = panel.update(cx, |this, cx| {
                                    this.choose_track(address.clone(), choices.clone(), w, cx)
                                });
                            }),
                        );
                    }
                    for (id, function, label, targets) in &choices {
                        let (owner, here) = (owner.clone(), here.clone());
                        let description =
                            format!("{}  →  {}\n{}", t!("timeline.call_follow"), label, targets);
                        let instance = id.clone();
                        let function = function.clone();
                        let item = SharedString::from(format!("function-add-{id}"));
                        let name = format!("{} · {label}", t!("timeline.insert_motion"));
                        m = m.item(
                            PopupMenuItem::element(move |_, _| {
                                div()
                                    .id(item.clone())
                                    .test_support()
                                    .child(name.clone())
                                    .tooltip({
                                        let summary = description.clone();
                                        move |w, cx| Tooltip::new(summary.clone()).build(w, cx)
                                    })
                            })
                            .on_click(move |_, w, cx| {
                                let call = Uuid::new_v4().to_string();
                                let edit = FunctionEdit::AddCall {
                                    owner: here.view.definition.clone(),
                                    function: function.clone(),
                                    id: call.clone(),
                                    arguments: vec![FunctionArgument {
                                        port: "time".into(),
                                        value: FunctionValue::Input {
                                            input: here.axis().id.clone(),
                                        },
                                    }],
                                };
                                here.apply(
                                    &owner,
                                    vec![
                                        edit,
                                        FunctionEdit::ApplyPreset {
                                            owner: here.view.definition.clone(),
                                            call: call,
                                            source_instance: Some(instance.clone()),
                                            presets: None,
                                        },
                                    ],
                                    w,
                                    cx,
                                );
                            }),
                        );
                    }
                    if let Some(items) = &templates {
                        items(m)
                    } else {
                        m
                    }
                }),
        );
        channels.add = Some(bar.into_any_element());
        for lane in rows {
            self.lane(channels, &model, lane, state, enabled, window, cx);
        }
        Some(())
    }

    fn lane(
        &mut self,
        channels: &mut Channels,
        model: &DocumentState,
        lane: Lane,
        state: &TimelineViewState,
        enabled: bool,
        window: &mut Window,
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
        let sample = self.sample_input(&lane, enabled, window, cx);
        let keyed = curve.is_some_and(|(_, curve)| {
            function_curve::CurveSource::Local(curve).has_key(address.at)
        });
        let input_id = id.clone();
        let edit = compact::header_button(Button::new(SharedString::from(format!(
            "function-key-{id}"
        ))))
        .ghost()
        .icon(crate::ui::keyframe_mark::KeyframeMark::from(Some(keyed)).icon())
        .accessibility_label(t!("timeline.change_sample").into_owned())
        .tooltip(format!("{}   K", t!("timeline.change_sample")))
        .disabled(!enabled || lane.external)
        .on_click(cx.listener(move |this, _, w, cx| this.focus_sample(&input_id, w, cx)));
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
        let enter = action_button(
            Button::new(SharedString::from(format!("function-open-{id}"))),
            IconName::GitBranch,
        )
        .accessibility_label(format!(
            "{} {}",
            t!("timeline.edit_source_motion"),
            lane.name
        ))
        .tooltip(t!("timeline.edit_source_motion_hint"))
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
        let buttons = self.target(cx).and_then(|target| {
            self.clip_buttons(
                format!("call-{id}"),
                &lane.name,
                Arc::from([zipzi_contract::kernel_tasks::ClipSelectionItem::Call {
                    instance: target.clip,
                    path: vec![id.clone()],
                }]),
                cx,
            )
        });
        let muted = buttons.as_ref().is_some_and(|(_, muted)| *muted);
        let left = div()
            .flex()
            .items_center()
            .size_full()
            .px_1()
            .min_w_0()
            .children(buttons.map(|(buttons, _)| buttons))
            .child(
                name.min_w(compact::rem(34.))
                    .when(muted, |label| label.opacity(0.45)),
            )
            .child(enter)
            .when(
                self.item_column_width() >= compact::scaled(300., cx),
                |row| {
                    row.child(
                        div()
                            .text_size(compact::rem(compact::CAPTION))
                            .text_color(cx.theme().muted_foreground)
                            .pr_1()
                            .child(t!("timeline.call_sample")),
                    )
                },
            )
            .child(sample)
            .child(edit)
            .children(tools)
            .child(menu);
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
                .overflow_x_scroll()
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
        cx: &Context<Self>,
    ) -> AnyElement {
        let panel = cx.weak_entity();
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
                        input: lane.address.axis().id.clone(),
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
                    .on_click(move |_, w, cx| fixed.set_constant(host.clone(), w, cx)),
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
                            Field::Independent(entry.value),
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
            if let Some(program) = snapshot.function_program()
                && let Ok(binding) =
                    program.argument_binding(&lane.address.view.definition, &lane.call, &lane.port)
            {
                let old = super::drivers::source_name(
                    &snapshot,
                    &lane.address.view.definition,
                    &binding.current,
                );
                let offer =
                    |menu: PopupMenu, id: String, label: String, edits: Vec<FunctionEdit>| {
                        let panel = panel.clone();
                        let lane = lane.clone();
                        let description = format!("{} · {old} → {label}", lane.name);
                        let key = SharedString::from(id);
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(key.clone()).test_support().child(label.clone())
                            })
                            .on_click(move |_, _, cx| {
                                let _ = panel.update(cx, |this, cx| {
                                    this.stage_property(
                                        lane.address.clone(),
                                        edits.clone(),
                                        |_, plan| {
                                            let model = plan.snapshot().snapshot.document();
                                            let after = lanes(model, &lane.address)
                                                .into_iter()
                                                .find(|l| l.call == lane.call)
                                                .ok_or_else(|| {
                                                    anyhow::anyhow!("{}", t!("timeline.call_stale"))
                                                })?;
                                            Ok(format!(
                                                "{description}    {} → {} {}",
                                                axis::frame_label(lane.value, lane.fps),
                                                axis::frame_label(after.value, after.fps),
                                                t!("timeline.frames_label")
                                            ))
                                        },
                                        cx,
                                    );
                                });
                            }),
                        )
                    };
                if lane.limit > 0. {
                    for (key, factor) in [("half", 0.5f32), ("double", 2.)] {
                        // Scale the incoming clock before the child's duration
                        // clamp. Half speed needs two child durations of input.
                        let end = (lane.limit / factor).min(f32::MAX);
                        m = offer(
                            m,
                            format!("time-{key}-{}", lane.call),
                            format!("{} × {factor}", t!("timeline.call_sample")),
                            binding.remap(
                                binding.current.clone(),
                                Unit::Seconds,
                                [0., end],
                                [0., end * factor],
                            ),
                        );
                    }
                }
                if let Some(source) = &binding.before_mapping {
                    m = offer(
                        m,
                        format!("time-restore-{}", lane.call),
                        t!("timeline.restore_mapping").into_owned(),
                        vec![binding.connect(source.clone())],
                    );
                }
                for (index, (label, action)) in choices.iter().enumerate() {
                    if matches!(action, FunctionEdit::RemoveCall { .. }) {
                        let (at, host, action) =
                            (lane.address.clone(), owner.clone(), action.clone());
                        m = m.item(PopupMenuItem::new(label.clone()).on_click(move |_, w, cx| {
                            at.apply(&host, vec![action.clone()], w, cx)
                        }));
                    } else {
                        m = offer(
                            m,
                            format!("time-source-{}-{index}", lane.call),
                            label.clone(),
                            vec![action.clone()],
                        );
                    }
                }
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
        &std::collections::BTreeMap::from([(lane.address.axis().id.clone(), lane.address.at)]),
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

type TrackChoice = (TimelineChannelId, String, String);
pub(super) struct TrackPicker {
    address: Address,
    choices: Vec<TrackChoice>,
    input: Entity<InputState>,
    _events: Subscription,
}
impl FunctionEditor {
    fn choose_track(
        &mut self,
        address: Address,
        choices: Vec<TrackChoice>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let o = owner.read(cx);
        if !address.valid(o) {
            return;
        }
        let input = cx.new(|cx| InputState::new(w, cx));
        let events = cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let focus = input.read(cx).focus_handle(cx);
        self.call_form = None;
        self.track_picker = Some(TrackPicker {
            address,
            choices,
            input,
            _events: events,
        });
        w.defer(cx, move |w, cx| w.focus(&focus, cx));
        cx.notify();
    }
    pub(super) fn track_choices(
        &mut self,
        host: &EditorView,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.track_picker.as_ref()?;
        if !picker.address.valid(host) || self.view.connections {
            self.track_picker = None;
            return None;
        }
        let query = picker.input.read(cx).value().trim().to_lowercase();
        let items: Vec<_> = picker
            .choices
            .iter()
            .filter(|(_, name, id)| {
                name.to_lowercase().contains(&query) || id.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        let owner = self.owner.clone();
        let address = picker.address.clone();
        let panel = cx.weak_entity();
        let rows = uniform_list(
            "track-options",
            items.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|i| {
                        let (channel, name, runtime) = items[i].clone();
                        let label = if runtime.is_empty() || name == runtime {
                            name
                        } else {
                            format!("{name}   ·   {runtime}")
                        };
                        let owner = owner.clone();
                        let panel = panel.clone();
                        let address = address.clone();
                        div()
                            .id(("add-track", i))
                            .test_support()
                            .cursor_pointer()
                            .w_full()
                            .h(compact::rem(24.))
                            .px_2()
                            .child(format!("＋  {label}"))
                            .on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |o, cx| {
                                    if !address.valid(o)
                                        || !o.prepare_property_inputs(address.document, w, cx)
                                        || !address.valid(o)
                                    {
                                        return;
                                    }
                                    let result =
                                        o.editor.motion_field_command(&channel, None).and_then(
                                            |cmd| o.editor.execute_timeline(address.document, cmd),
                                        );
                                    if result.is_ok() {
                                        let _ = panel.update(cx, |this, cx| {
                                            this.track_picker = None;
                                            w.focus(&this.focus, cx);
                                            cx.notify();
                                        });
                                    }
                                    o.complete_edit(result, cx);
                                });
                            })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h(compact::rem(72.));
        Some(
            div()
                .id("track-picker")
                .test_support()
                .flex()
                .w_full()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .capture_action(cx.listener(
                    |this, _: &gpui_kit::component::input::Escape, w, cx| {
                        this.track_picker = None;
                        w.focus(&this.focus, cx);
                        cx.stop_propagation();
                        cx.notify();
                    },
                ))
                .child(
                    div().w(compact::rem(150.)).child(
                        crate::panels::toolbar::PanelToolbarSearch::new(&picker.input)
                            .id("track-search")
                            .label(t!("timeline.search").into_owned()),
                    ),
                )
                .child(div().min_w_0().flex_1().child(rows))
                .child(
                    Button::new("track-cancel")
                        .xsmall()
                        .ghost()
                        .icon(IconName::X)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.track_picker = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }
}
