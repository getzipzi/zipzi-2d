//! Local time is edited in the child's frames at a fixed parent coordinate.
use super::*;
use crate::ui::keyframe_mark::KeyframeMark;
use crate::ui::slide_number_input::{
    SlideNumberChange, SlideNumberGesture, SlideNumberInput, SlideNumberOptions, format_one_decimal,
};
use zipzi_editor_core::{TimelineBinding, TimelineCandidateIdentity};

pub(in super::super) struct SampleInput {
    lane: Lane,
    input: Entity<InputState>,
    pub(in super::super) number: Entity<SlideNumberInput>,
    _subscriptions: [Subscription; 3],
}

impl SampleInput {
    pub(in super::super) fn fps(&self) -> f32 {
        self.lane.fps
    }
}

pub(in super::super) struct SampleDrag {
    pub(in super::super) binding: TimelineBinding,
    pub(in super::super) token: TimelineCandidateIdentity,
    pub(in super::super) call: String,
    lane: Lane,
    curve: String,
    changed: bool,
}

enum SampleEdit {
    Write(f32),
    Delete(String),
    Hold,
}

impl Lane {
    fn sample_edit(&self, curve: String, frames: f32) -> FunctionEdit {
        FunctionEdit::ArgumentKey {
            owner: self.address.view.definition.clone(),
            call: self.call.clone(),
            port: self.port.clone(),
            axis: self.address.axis().id.clone(),
            create: self.curve.is_none(),
            curve,
            coordinate: self.address.at,
            value: (frames / self.fps).min(self.limit),
        }
    }

    fn curve_id(&self) -> String {
        self.curve
            .as_ref()
            .map(|mapping| mapping.definition.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string())
    }
}

impl FunctionEditor {
    pub(super) fn key_sample(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.interaction.is_some() {
            return;
        }
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let editor = &host.read(cx).editor;
        let Some(address) = Address::motion(editor) else {
            return;
        };
        let Some(model) = editor.call_curve_model() else {
            return;
        };
        let Some(lane) = lanes(&model, &address)
            .into_iter()
            .find(|lane| lane.call == id)
        else {
            return;
        };
        if lane.external {
            return;
        }
        if let Some(mapping) = &lane.curve {
            let Some(FunctionDef::Curve(curve)) = model
                .function_program()
                .and_then(|p| p.definition(&mapping.definition))
            else {
                return;
            };
            if function_curve::key_at(curve, lane.address.at).is_some() {
                return;
            }
        }
        self.commit_sample(
            &lane,
            &SampleEdit::Write(lane.value * lane.fps),
            true,
            w,
            cx,
        );
    }

    pub(super) fn sample_input(
        &mut self,
        lane: &Lane,
        enabled: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = axis::frame_label(lane.value, lane.fps);
        let label = format!("{} · {}", lane.name, t!("timeline.call_sample"));
        let options = SlideNumberOptions {
            value: f64::from(lane.value * lane.fps),
            min: 0.,
            max: f64::from(lane.limit * lane.fps),
            step: 1.,
            drag_distance: None,
            disabled: !enabled || lane.external,
        };
        let control = self.samples.entry(lane.call.clone()).or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(w, cx).default_value(text.clone()));
            let number = cx.new(|cx| {
                SlideNumberInput::new(input.clone(), label.clone(), options, w, cx)
                    .xsmall()
                    .readout_format(format_one_decimal)
            });
            let id = lane.call.clone();
            let events = cx.subscribe_in(&input, w, move |this, source, event, w, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                    && this.samples.get(&id).is_some_and(|c| &c.input == source)
                {
                    this.submit_sample(&id, matches!(event, InputEvent::PressEnter { .. }), w, cx);
                }
            });
            let id = lane.call.clone();
            let gesture = cx.subscribe_in(
                &number,
                w,
                move |this, source, event: &SlideNumberGesture, w, cx| {
                    if !this.samples.get(&id).is_some_and(|c| &c.number == source) {
                        return;
                    }
                    match event {
                        SlideNumberGesture::Begin => this.begin_sample(&id, w, cx),
                        SlideNumberGesture::End => this.end_sample(&id, true, w, cx),
                        SlideNumberGesture::Cancel => this.end_sample(&id, false, w, cx),
                    }
                },
            );
            let id = lane.call.clone();
            let changes = cx.subscribe_in(
                &number,
                w,
                move |this, source, event: &SlideNumberChange, w, cx| {
                    if this.samples.get(&id).is_some_and(|c| &c.number == source)
                        && source.read(cx).is_sliding()
                    {
                        this.move_sample(&id, event.0 as f32, w, cx);
                    }
                },
            );
            SampleInput {
                lane: lane.clone(),
                input,
                number,
                _subscriptions: [events, gesture, changes],
            }
        });
        let editing = control.input.read(cx).focus_handle(cx).is_focused(w);
        if !editing && !control.number.read(cx).is_sliding() {
            control.lane = lane.clone();
            if control.input.read(cx).value().as_ref() != text {
                control
                    .input
                    .update(cx, |input, cx| input.set_value(text, w, cx));
            }
        }
        control
            .number
            .update(cx, |number, cx| number.configure(label, options, cx));
        let id = lane.call.clone();
        div()
            .id(SharedString::from(format!("function-sample-{id}")))
            .test_support()
            .w(compact::rem(58.))
            .flex_shrink_0()
            .child(control.number.clone())
            .into_any_element()
    }

    pub(in super::super) fn finish_focused_sample(
        &mut self,
        commit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, control)) = self
            .samples
            .iter()
            .find(|(_, c)| c.input.read(cx).focus_handle(cx).is_focused(w))
        else {
            return false;
        };
        if commit {
            self.submit_sample(&id.clone(), true, w, cx);
        } else {
            let text = axis::frame_label(control.lane.value, control.lane.fps);
            control
                .input
                .update(cx, |input, cx| input.set_value(text, w, cx));
            self.error = None;
            w.focus(&self.focus, cx);
            cx.notify();
        }
        true
    }

    fn submit_sample(&mut self, id: &str, enter: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.editable(w, cx) || self.interaction.is_some() {
            return;
        }
        let control = &self.samples[id];
        let lane = &control.lane;
        let text = control.input.read(cx).value();
        let original = axis::frame_label(lane.value, lane.fps);
        if lane.external || (!enter && text.as_ref() == original) {
            return;
        }
        let Some(value) = text
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| (0. ..=lane.limit * lane.fps).contains(v))
        else {
            self.error = Some(format!(
                "0 … {} {}",
                axis::frame_label(lane.limit, lane.fps),
                t!("timeline.frames_label")
            ));
            cx.notify();
            return;
        };
        // Enter also keys a previously unkeyed value. A later blur is a no-op.
        control
            .input
            .update(cx, |input, cx| input.set_value(original, w, cx));
        let lane = lane.clone();
        self.commit_sample(&lane, &SampleEdit::Write(value), enter, w, cx);
    }

    pub(super) fn sample_key_button(
        &self,
        lane: &Lane,
        curve: Option<&zipzi_core::function::Curve>,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Button {
        let key = curve.and_then(|curve| function_curve::key_at(curve, lane.address.at));
        let mark = KeyframeMark::from(curve.map(|_| key.is_some()));
        let id = SharedString::from(format!("function-key-{}", lane.call));
        let blocked = !enabled || lane.external;
        let action = match (curve, key) {
            (Some(c), Some(_)) if c.segments.is_empty() => SampleEdit::Hold,
            (_, Some(k)) => SampleEdit::Delete(k.id.clone()),
            _ => SampleEdit::Write(lane.value * lane.fps),
        };
        let button = if matches!(action, SampleEdit::Hold) {
            mark.labeled_button(
                id,
                blocked,
                t!("timeline.call_hold_last").into_owned(),
                None,
            )
        } else {
            mark.timeline_button(id, blocked, None, cx)
        };
        let lane = lane.clone();
        button.on_click(cx.listener(move |this, _, w, cx| {
            if this.editable(w, cx) && this.interaction.is_none() && !lane.external {
                this.commit_sample(&lane, &action, true, w, cx);
            }
        }))
    }

    fn commit_sample(
        &mut self,
        lane: &Lane,
        action: &SampleEdit,
        focus: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self
            .owner
            .update(cx, |o, cx| -> anyhow::Result<()> {
                anyhow::ensure!(lane.address.valid(o), "{}", t!("timeline.call_stale"));
                let document = lane.address.document;
                let editor = &mut o.editor;
                match (action, &lane.curve) {
                    (SampleEdit::Write(value), _) => {
                        let plan = editor
                            .document()
                            .unwrap()
                            .plan_function(lane.sample_edit(lane.curve_id(), *value))?;
                        editor.execute_function(document, &plan)?;
                    }
                    (SampleEdit::Delete(key), Some(mapping)) => {
                        editor.edit_function_curve(
                            document,
                            &mapping.definition,
                            key,
                            zipzi_editor_core::FunctionCurveEdit::Delete,
                        )?;
                    }
                    (SampleEdit::Hold, Some(mapping)) => {
                        // A scalar curve cannot be empty. Keep the child's sampled
                        // time, removing only the private producer in the parent.
                        let plan = editor.document().unwrap().plan_functions(vec![
                            lane.fixed_sample(lane.value),
                            FunctionEdit::RemoveCall {
                                owner: lane.address.view.definition.clone(),
                                call: mapping.call.clone(),
                            },
                        ])?;
                        editor.execute_function(document, &plan)?;
                    }
                    (_, None) => anyhow::bail!("{}", t!("timeline.call_stale")),
                }
                if !matches!(action, SampleEdit::Write(_))
                    && let Some(binding) = editor.timeline_binding(self.id)
                {
                    editor.focus_motion_call(binding, Some(lane.call.clone()));
                }
                o.redraw(cx);
                Ok(())
            })
            .and_then(|r| r);
        self.error = result.err().map(|err| err.to_string());
        if focus {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn begin_sample(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if !self.editable(w, cx) || self.interaction.is_some() {
            return;
        }
        let Some(target) = self.target(cx) else {
            return;
        };
        let lane = self.samples[id].lane.clone();
        let result = self
            .owner
            .update(cx, |o, _| {
                anyhow::ensure!(
                    !lane.external && lane.address.valid(o),
                    "{}",
                    t!("timeline.call_stale")
                );
                o.editor.begin_timeline_edit_for(
                    target.binding,
                    t!("timeline.change_sample").into_owned(),
                )
            })
            .and_then(|r| r);
        match result {
            Ok(token) => {
                self.error = None;
                self.interaction = Some(TimelineInteraction::Sample(SampleDrag {
                    binding: target.binding,
                    token,
                    call: id.into(),
                    curve: lane.curve_id(),
                    lane,
                    changed: false,
                }));
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn move_sample(&mut self, id: &str, value: f32, w: &mut Window, cx: &mut Context<Self>) {
        let Some(TimelineInteraction::Sample(drag)) = &mut self.interaction else {
            return;
        };
        if drag.call != id {
            return;
        }
        let result = self
            .owner
            .update(cx, |o, cx| -> anyhow::Result<()> {
                anyhow::ensure!(drag.lane.address.valid(o), "{}", t!("timeline.call_stale"));
                o.editor.preview_motion_sample(
                    drag.binding,
                    drag.token,
                    drag.lane.sample_edit(drag.curve.clone(), value),
                )?;
                drag.changed = value != drag.lane.value * drag.lane.fps;
                o.refresh_motion_candidate(crate::frame_trace::current_input(), cx);
                Ok(())
            })
            .and_then(|r| r);
        if let Err(error) = result {
            self.end_sample(id, false, w, cx);
            self.error = Some(error.to_string());
        }
        cx.notify();
    }

    fn end_sample(&mut self, id: &str, commit: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(TimelineInteraction::Sample(drag)) = self
            .interaction
            .take_if(|i| matches!(i,TimelineInteraction::Sample(d) if d.call == id))
        else {
            return;
        };
        let commit = commit && drag.changed && self.editable(w, cx);
        _ = self.owner.update(cx, |o, cx| {
            if !o.editor.timeline_edit_owned(drag.binding, drag.token) {
                return;
            }
            let result = if commit && drag.lane.address.valid(o) {
                o.editor
                    .finish_timeline_edit(drag.binding.document, drag.token)
            } else {
                o.editor
                    .cancel_timeline_edit_for(drag.binding.document, drag.token);
                Ok(())
            };
            if result.is_err() {
                o.editor
                    .cancel_timeline_edit_for(drag.binding.document, drag.token);
            }
            o.complete_edit(result, cx);
        });
        cx.notify();
    }
}
