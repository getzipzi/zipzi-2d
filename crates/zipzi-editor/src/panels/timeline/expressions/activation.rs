//! Activation keys are relative to an expression trigger, independent of the clip clock.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use gpui_kit::component::input::Input;
use zipzi_core::{
    document::{MotionCurve, MotionKey, MotionSegment},
    function::{Domain, FunctionEdit},
};

pub(in crate::panels::timeline) struct KeyEditor {
    document: DocumentId,
    revision: u64,
    expression: String,
    entry: String,
    key: Option<String>,
    time: Entity<InputState>,
    value: Entity<InputState>,
}

impl FunctionEditor {
    pub(super) fn activation_key(
        &mut self,
        entry: &str,
        key: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.activation_draft(entry, key, w, cx) else {
            return;
        };
        self.expression_table_state.activation = Some(draft);
        self.error = None;
        cx.notify();
    }

    fn activation_draft(
        &self,
        entry: &str,
        key: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<KeyEditor> {
        let Some(host) = self.owner.upgrade() else {
            return None;
        };
        let e = &host.read(cx).editor;
        let (Some(document), Some(doc), Some(id)) =
            (e.active_id(), e.document(), e.expression_target())
        else {
            return None;
        };
        let model = doc.skeletal_document();
        let Some((asset, row)) = model.expression_entry(entry).filter(|(a, _)| a.id == id) else {
            return None;
        };
        let segments = model
            .expression_curve(id, entry)
            .map(|c| c.segments.as_slice())
            .unwrap_or_default();
        let k = segments.iter().find(|s| Some(s.end.id.as_str()) == key);
        let (time, value) = k.map(|s| (s.end.time, s.end.value)).unwrap_or_else(|| {
            segments
                .last()
                .map(|s| (s.end.time + 1., s.end.value))
                .unwrap_or((1., row.value))
        });
        let revision = doc.model_generation();
        let expression = asset.id.clone();
        Some(KeyEditor {
            document,
            revision,
            expression,
            entry: entry.to_owned(),
            key: key.map(str::to_owned),
            time: cx.new(|cx| InputState::new(w, cx).default_value(time.to_string())),
            value: cx.new(|cx| InputState::new(w, cx).default_value(value.to_string())),
        })
    }

    fn add_activation(&self, entry: &str, w: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(w, cx) {
            return;
        }
        let Some(draft) = self.activation_draft(entry, None, w, cx) else {
            return;
        };
        let initial_focus = draft.time.read(cx).focus_handle(cx);
        let panel = cx.weak_entity();
        let dialog = cx.new(|cx| {
            let mut state = FormDialogState::new(cx);
            state.set_validation(true, true);
            let events = [&draft.time, &draft.value].map(|input| {
                cx.subscribe_in(input, w, |this: &mut ActivationDialog, _, event, w, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.state.edited();
                        cx.notify();
                    }
                    form_dialog::input_enter(event, w, cx);
                })
            });
            ActivationDialog {
                panel,
                draft,
                state,
                _events: events,
            }
        });
        form_dialog::open(
            dialog,
            FormDialogOptions {
                title: format!(
                    "{} · {}",
                    t!("timeline.add_content"),
                    t!("timeline.activation_time")
                ),
                initial_focus,
                submit_label: t!("timeline.activation_apply").into(),
                footer_id: "activation-add-footer",
                cancel_id: "activation-add-cancel",
                submit_id: "activation-add-save",
            },
            w,
            cx,
        );
    }

    pub(super) fn activation_axis(
        &self,
        e: &Editor,
        id: &str,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let ui = self.expression_table_state.activation.as_ref()?;
        let doc = e.document()?;
        if Some(ui.document) != e.active_id()
            || ui.revision != doc.model_generation()
            || ui.expression != id
        {
            return None;
        }
        let model = doc.skeletal_document();
        let (_, entry) = model.expression_entry(&ui.entry)?;
        let curve = model.expression_curve(id, &ui.entry);
        let segments = curve.map(|c| c.segments.as_slice()).unwrap_or_default();
        let duration = segments.last().map_or(1., |s| s.end.time);
        let name = self
            .visible_rows
            .iter()
            .find(|row| matches!(&row.id,TimelineRowId::Object(o) if o.id==ui.entry))
            .map(|row| row.name.clone())
            .unwrap_or_default();
        let id = ui.entry.clone();
        let header = div()
            .id("activation-actions")
            .flex()
            .items_center()
            .gap_2()
            .overflow_x_scroll()
            .flex_shrink_0()
            .child(
                Button::new("activation-back")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronLeft)
                    .label(t!("timeline.entries"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expression_table_state.activation = None;
                        this.error = None;
                        cx.notify();
                    })),
            )
            .child(format!("{} · {}", name, t!("timeline.activation_time")))
            .child(
                Button::new("activation-new")
                    .xsmall()
                    .ghost()
                    .icon(IconName::Plus)
                    .on_click(cx.listener(move |this, _, w, cx| this.add_activation(&id, w, cx))),
            );
        let mut axis = div()
            .relative()
            .w_full()
            .h(compact::rem(26.))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .top(compact::rem(11.))
                    .w_full()
                    .h(px(1.))
                    .bg(cx.theme().border),
            )
            .child(div().absolute().text_color(cx.theme().primary).child("◆"));
        let mut keys = div()
            .id("activation-keys")
            .flex()
            .overflow_x_scroll()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(format!("0 s · {}", entry.value));
        for (i, s) in segments.iter().enumerate() {
            let selected = ui.key.as_ref() == Some(&s.end.id);
            let id = ui.entry.clone();
            let key = s.end.id.clone();
            let label = format!("{} s · {}", s.end.time, s.end.value);
            let mark_id = id.clone();
            let mark_key = key.clone();
            axis = axis.child(
                div()
                    .id(("activation-marker", i))
                    .absolute()
                    .left(relative(s.end.time / duration))
                    .ml(-px(5.))
                    .cursor_pointer()
                    .when(selected, |d| d.text_color(cx.theme().primary))
                    .child("◆")
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.activation_key(&mark_id, Some(&mark_key), w, cx)
                    })),
            );
            keys = keys.child(
                Button::new(("activation-key", i))
                    .ghost()
                    .xsmall()
                    .selected(selected)
                    .label(label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.activation_key(&id, Some(&key), w, cx)
                    })),
            );
        }
        let edit = div()
            .id("activation-fields")
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .child(t!("timeline.time").into_owned())
            .child(
                div()
                    .w(compact::rem(82.))
                    .child(Input::new(&ui.time).id("activation-time").small()),
            )
            .child(t!("timeline.value").into_owned())
            .child(
                div()
                    .w(compact::rem(82.))
                    .child(Input::new(&ui.value).id("activation-value").small()),
            )
            .child(
                Button::new("activation-save")
                    .small()
                    .label(t!("timeline.activation_apply"))
                    .on_click(cx.listener(|this, _, w, cx| this.apply_activation(false, w, cx))),
            )
            .when(ui.key.is_some(), |d| {
                d.child(
                    Button::new("activation-remove")
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .on_click(cx.listener(|this, _, w, cx| this.apply_activation(true, w, cx))),
                )
            });
        Some(
            div()
                .id("activation-axis")
                .overflow_y_scroll()
                .size_full()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(header)
                .child(div().px_2().child(axis))
                .child(keys)
                .child(edit)
                .into_any_element(),
        )
    }

    fn apply_activation(&mut self, remove: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(w, cx) {
            return;
        }
        let Some(ui) = self.expression_table_state.activation.as_ref() else {
            return;
        };
        match commit_activation(&self.owner, ui, remove, cx) {
            Ok(selected) => self.activation_key(&ui.entry.clone(), selected.as_deref(), w, cx),
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }
}

fn commit_activation(
    owner: &WeakEntity<EditorView>,
    ui: &KeyEditor,
    remove: bool,
    cx: &mut App,
) -> anyhow::Result<Option<String>> {
    let parse = |s: &Entity<InputState>| {
        s.read(cx)
            .value()
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
    };
    let (time, value) = (parse(&ui.time), parse(&ui.value));
    let mut selected = None;
    owner.update(cx, |host, cx| -> anyhow::Result<()> {
        let e = &mut host.editor;
        let stale = || anyhow::anyhow!("{}", t!("timeline.call_stale"));
        let invalid = || anyhow::anyhow!("{}", t!("timeline.activation_invalid"));
        let doc = e
            .document()
            .filter(|doc| {
                e.active_id() == Some(ui.document)
                    && can_edit_expression(e)
                    && e.expression_target() == Some(ui.expression.as_str())
                    && doc.model_generation() == ui.revision
            })
            .ok_or_else(stale)?;
        let model = doc.skeletal_document();
        let curve = model.expression_curve(&ui.expression, &ui.entry);
        let fps = curve
            .and_then(|c| c.signature)
            .and_then(|s| match s.domain {
                Domain::Seconds { fps, .. } => Some(fps),
                _ => None,
            })
            .unwrap_or(30.);
        let mut segments = curve
            .map(|c| c.segments.as_ref().clone())
            .unwrap_or_default();
        let old = if let Some(key) = &ui.key {
            let i = segments
                .iter()
                .position(|s| s.end.id == *key)
                .ok_or_else(stale)?;
            Some(segments.remove(i))
        } else {
            None
        };
        if !remove {
            let time = time
                .filter(|t| *t > 0. && !segments.iter().any(|s| s.end.time == *t))
                .ok_or_else(invalid)?;
            let value = value.ok_or_else(invalid)?;
            let mut segment = old.unwrap_or_else(|| {
                MotionSegment::new(
                    MotionKey {
                        id: uuid::Uuid::new_v4().to_string(),
                        time,
                        value,
                    },
                    MotionCurve::Linear {},
                )
            });
            segment.end.time = time;
            segment.end.value = value;
            selected = Some(segment.end.id.clone());
            segments.push(segment);
            segments.sort_by(|a, b| a.end.time.total_cmp(&b.end.time));
        }
        let plan = doc.plan_function(FunctionEdit::ExpressionCurve {
            entry: ui.entry.clone(),
            fps,
            segments,
        })?;
        e.execute_function(ui.document, &plan)?;
        host.redraw(cx);
        Ok(())
    })??;
    Ok(selected)
}

struct ActivationDialog {
    panel: WeakEntity<FunctionEditor>,
    draft: KeyEditor,
    state: FormDialogState,
    _events: [Subscription; 2],
}
impl FormDialogView for ActivationDialog {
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
        self.panel.update(cx, |panel, cx| {
            let key = commit_activation(&panel.owner, &self.draft, false, cx)?;
            panel.activation_key(&self.draft.entry, key.as_deref(), w, cx);
            Ok(())
        })?
    }
}
impl Render for ActivationDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .track_focus(&self.state.focus)
            .child(t!("timeline.time"))
            .child(Input::new(&self.draft.time).id("activation-add-time"))
            .child(t!("timeline.value"))
            .child(Input::new(&self.draft.value).id("activation-add-value"))
            .when_some(self.state.error.clone(), |d, msg| {
                d.child(div().text_color(cx.theme().red).child(msg))
            })
    }
}
