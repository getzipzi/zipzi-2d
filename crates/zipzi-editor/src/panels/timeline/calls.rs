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
        Argument, Domain, FunctionArgument, FunctionDef, FunctionEdit, FunctionValue, Target, Unit,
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
    pub(super) fn motion(editor: &zipzi_editor_core::Editor) -> Option<Self> {
        let projection = editor.timeline_projection()?;
        Some(Self {
            parameter_source: None,
            target: editor.inspection_context_token()?,
            document: editor.active_id()?,
            revision: editor.call_curve_model()?.content_id(),
            view: projection.context.clone().into(),
            at: editor.animation()?.edit_time,
        })
    }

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
                let result = if o.editor.edit_target() == zipzi_editor_core::EditTarget::Motion {
                    o.editor.enter_function(at.document, &call)
                } else {
                    o.editor.open_definition_call(at.document, &call)
                };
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

pub(super) fn key_pair(text: &str) -> anyhow::Result<(f64, f32)> {
    let (x, y) = text
        .split_once([',', '，'])
        .ok_or_else(|| anyhow::anyhow!("{}", t!("timeline.key_pair")))?;
    let (x, y) = (x.trim().parse::<f64>()?, y.trim().parse::<f32>()?);
    anyhow::ensure!(
        x.is_finite() && y.is_finite(),
        "{}",
        t!("timeline.key_pair")
    );
    Ok((x, y))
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
    let add = super::add::active(&owner, cx);
    let modal = add.is_some() || matches!(field, Field::Independent(_));
    if w.has_active_dialog(cx) && add.is_none() {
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
            if this.modal {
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
            modal,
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
    if !d.modal {
        if let Some(panel) = d.panel(cx) {
            panel.update(cx, |this, cx| {
                this.link_form = None;
                this.output_form = None;
                this.call_form = Some(dialog);
                cx.notify();
            });
            w.defer(cx, move |w, cx| w.focus(&initial_focus, cx));
        }
        return;
    }
    super::add::form(
        add,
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
    modal: bool,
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
    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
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
        if self.modal
            && let Some(panel) = self.panel(cx)
        {
            let focus = panel.read(cx).focus.clone();
            w.focus(&focus, cx);
        }
        Ok(())
    }
}
impl Render for CallDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.modal {
            return self.inline(cx);
        }
        div()
            .id("function-dialog")
            .test_support()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.description.clone()),
            )
            .child(div().mt_2().child(match self.field {
                Field::Name(_) => t!("workspace.resource_name"),
                _ => t!("timeline.value"),
            }))
            .child(match self.field {
                Field::Independent(_) => {
                    crate::ui::slide_number_input::SlideNumberInput::text_field(
                        &self.input,
                        "function-value",
                        t!("timeline.call_value"),
                        -1e6..=1e6,
                        1.,
                        false,
                        w,
                        cx,
                    )
                    .into_any_element()
                }
                _ => gpui_kit::component::input::Input::new(&self.input)
                    .id(if matches!(self.field, Field::Name(_)) {
                        "function-name"
                    } else {
                        "function-value"
                    })
                    .into_any_element(),
            })
            .when_some(self.state.error.clone(), |v, e| {
                v.child(div().text_color(cx.theme().red).child(e))
            })
            .into_any_element()
    }
}

#[derive(Clone)]
struct SampleCurve {
    call: String,
    definition: String,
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
    curve: Option<SampleCurve>,
    external: bool,
    follows_input: bool,
}
impl Lane {
    fn fixed_sample(&self, value: f32) -> FunctionEdit {
        FunctionEdit::SetArgument {
            owner: self.address.view.definition.clone(),
            call: self.call.clone(),
            argument: FunctionArgument {
                port: self.port.clone(),
                value: FunctionValue::Constant {
                    unit: Unit::Seconds,
                    value,
                },
            },
        }
    }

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
            move |s| Ok(lane.fixed_sample(s.parse::<f32>()? / lane.fps)),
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
            {
                lane.external = shared;
                lane.curve = Some(SampleCurve {
                    call: source.id.clone(),
                    definition: source.function_id.clone(),
                });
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
pub(super) fn motion_outputs(
    model: &DocumentState,
    id: &str,
    projection: &TimelineProjection,
    doc: &Document,
) -> String {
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
            t if let Some(input_id) = t.control_id() => {
                Some(model.parameter(input_id)?.name.clone())
            }
            Target::Property { key, .. } => {
                let id = TimelineChannelId::Property(key.clone());
                projection
                    .channel(&id)
                    .map(|ch| ch.name.clone())
                    .or_else(|| Some(doc.object_index().name(&id.object()?).to_owned()))
            }
            Target::ModelEffect { runtime_id } | Target::Unresolved { runtime_id, .. } => {
                Some(runtime_id.clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("   ·   ")
}

impl FunctionEditor {
    pub(super) fn insert_call_at(
        &mut self,
        id: &str,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editable(w, cx) || self.interaction.is_some() {
            return;
        }
        let ok = self.owner.update(cx, |o, cx| {
            let time = self.graph_time(&o.editor, pos)?;
            let doc = o.editor.active_id()?;
            let result = o.editor.seek_timeline(doc, time);
            let ok = result.is_ok();
            o.complete_edit(result, cx);
            Some(ok)
        });
        if matches!(ok, Ok(Some(true))) {
            self.key_sample(id, w, cx);
        }
    }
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
        self.key_sample(&id, w, cx);
        true
    }

    // Calls without a time input have no lane to select.
    fn call_properties_menu(
        &self,
        model: &DocumentState,
        address: &Address,
        lanes: &[Lane],
        cx: &App,
    ) -> Option<AnyElement> {
        let FunctionDef::Composite(body) = model
            .function_program()?
            .definition(&address.view.definition)?
        else {
            return None;
        };
        let mut choices = Vec::new();
        for edge in &body.calls {
            let Some(entry) = model.function_catalog().get(&edge.function_id) else {
                continue;
            };
            if !lanes.iter().any(|lane| lane.call == edge.id) {
                choices.push((edge.id.clone(), format!("{} · {}", entry.name, edge.id)));
            }
        }
        if choices.is_empty() {
            return None;
        }
        let owner = self.owner.clone();
        let binding = self.target(cx)?.binding;
        let document = address.document;
        let button = action_button(Button::new("motion-call-properties"), IconName::GitBranch)
            .tooltip(t!("editor.properties"));
        Some(
            button
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, label) in &choices {
                        let owner = owner.clone();
                        let call = id.clone();
                        let item = PopupMenuItem::new(label.clone()).on_click(move |_, w, cx| {
                            _ = owner.update(cx, |o, cx| {
                                if o.editor.timeline_binding_valid(binding)
                                    && o.prepare_property_inputs(document, w, cx)
                                {
                                    o.editor.focus_motion_call(binding, Some(call.clone()));
                                    o.redraw(cx);
                                }
                            });
                        });
                        menu = menu.item(item);
                    }
                    menu
                })
                .into_any_element(),
        )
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
        let mut has_context = !projection.context.path.is_empty();
        let mut bar = div()
            .flex()
            .items_center()
            .px_2()
            .gap_1()
            .h(compact::rem(24.))
            .flex_shrink_0();

        let rows = lanes(&model, &address);
        if let Some(menu) = self.call_properties_menu(&model, &address, &rows, cx) {
            channels.tool(menu);
        }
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
                                t if let Some(input_id) = t.control_id() => model
                                    .parameter(input_id)
                                    .map_or(input_id, |p| &p.name)
                                    .clone(),
                                t if let Some((target, channel)) = t.skeletal_channel() => format!(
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
        if let Some(doc) = e.document()
            && let Some(token) = e.editing_context_token()
        {
            let definition = projection.context.definition.clone();
            let count = doc
                .asset_index()
                .direct_count(&definition)
                .unwrap_or_default();
            if count > 0 {
                has_context = true;
                let owner = self.owner.clone();
                bar = bar.child(
                    action_button(Button::new("function-uses"), IconName::Link)
                        .tooltip(t!("timeline.motion_uses_hint"))
                        .label(format!("{} · {count}", t!("timeline.linked_source")))
                        .dropdown_menu(move |menu, _, cx| {
                            tabs::motion_uses_menu(menu, &owner, token, &definition, cx)
                        }),
                );
            }
        }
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
        channels.add = Some(self.add_button(&address, enabled, cx));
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
        let curve = lane.curve.as_ref().and_then(|mapping| {
            let source = mapping.definition.as_str();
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
        let edit = self.sample_key_button(&lane, curve.map(|(_, curve)| curve), enabled, cx);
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
            .tooltip(move |w, cx| {
                Tooltip::new(format!(
                    "{caption} · {}",
                    t!("timeline.edit_source_motion_hint")
                ))
                .build(w, cx)
            })
            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, w, cx| {
                let enter = event.click_count == 2;
                let Ok(owner) = timeline.update(cx, |this, cx| {
                    if let Some(target) = this.target(cx) {
                        let _ = this.owner.update(cx, |o, cx| {
                            o.editor
                                .focus_motion_call(target.binding, Some(selected.clone()));
                            o.redraw(cx);
                        });
                    }
                    w.focus(&this.focus, cx);
                    cx.notify();
                    this.owner.clone()
                }) else {
                    return;
                };
                if enter {
                    open(&owner, w, cx);
                }
            });
        let menu = self.wiring_menu(model, &lane, curve, enabled, cx);
        let buttons = self.target(cx).and_then(|target| {
            self.clip_column(
                format!("call-{id}"),
                &lane.name,
                Some(Arc::from([
                    zipzi_contract::kernel_tasks::ClipSelectionItem::Call {
                        instance: target.clip,
                        path: vec![id.clone()],
                    },
                ])),
                cx,
            )
        });
        let muted = buttons.as_ref().is_some_and(|(_, muted)| *muted);
        let left = div()
            .flex()
            .items_center()
            .flex_1()
            .h_full()
            .px_1()
            .min_w_0()
            .child(
                name.min_w(compact::rem(34.))
                    .when(muted, |label| label.opacity(0.45)),
            )
            .child(menu)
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
            .child(edit);
        let plot_call = id.clone();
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
                        cx.listener(move |this, ev: &MouseDownEvent, w, cx| {
                            if let Some(target) = this.target(cx) {
                                let _ = this.owner.update(cx, |o, _| {
                                    o.editor
                                        .focus_motion_call(target.binding, Some(plot_call.clone()))
                                });
                            }
                            if ev.click_count == 2 {
                                this.insert_call_at(&plot_call, ev.position, w, cx);
                            } else {
                                this.begin_input_at(ev.position, w, cx)
                            }
                        }),
                    )
                    .into_any_element()
            }
        };
        channels.track(
            &lane.name,
            div()
                .id(SharedString::from(format!("function-lane-{id}")))
                .test_support()
                .size_full()
                .relative()
                .flex()
                .children(buttons.map(|(column, _)| column))
                .child(
                    left.id(SharedString::from(format!("function-lane-scroll-{id}")))
                        .overflow_x_scroll(),
                )
                .when(active, |d| {
                    d.bg(cx.theme().primary.opacity(0.12)).child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .w(px(2.))
                            .bg(cx.theme().primary),
                    )
                }),
            plot,
        );
    }

    fn wiring_menu(
        &self,
        model: &DocumentState,
        lane: &Lane,
        curve: Option<(&str, &zipzi_core::function::Curve)>,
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
        let settings = curve
            .filter(|_| !lane.external)
            .and_then(|(source, curve)| {
                let (_, available, menu) = function_curve::settings(
                    owner.clone(),
                    &lane.address,
                    source,
                    curve,
                    lane.fps,
                )?;
                available.then_some(menu)
            });
        compact::header_button(Button::new(SharedString::from(format!(
            "function-menu-{}",
            lane.call
        ))))
        .ghost()
        .icon(IconName::Ellipsis)
        .tooltip(t!("timeline.open_call_menu"))
        .accessibility_label(t!("timeline.open_call_menu").into_owned())
        .disabled(!enabled)
        .dropdown_menu(move |m, w, cx| {
            let fixed = lane.clone();
            let host = owner.clone();
            let mut m = compact::menu(m);
            if let Some(menu) = &settings {
                let menu = menu.clone();
                m = m.submenu(
                    t!("timeline.curve_settings").into_owned(),
                    w,
                    cx,
                    move |m, _, _| menu(m),
                );
            }
            m = m.item(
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
                    let k = function_curve::key_at(c, t)?;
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
                t if let Some(input_id) = t.control_id() => model.parameter(input_id)?.name.clone(),
                t if let Some((target, channel)) = t.skeletal_channel() => format!(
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
