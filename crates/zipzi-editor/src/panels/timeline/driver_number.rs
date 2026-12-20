//! One hosted draft per scalar gesture. Text commits only on Enter or blur.
use super::*;
use crate::ui::slide_number_input::{
    SlideNumberChange, SlideNumberGesture, SlideNumberInput, SlideNumberOptions, format_one_decimal,
};
use zipzi_core::function::FunctionEdit;
use zipzi_editor_core::{CurveCandidate, TimelineBinding};

#[derive(gpui_kit::IntoElement, Clone)]
pub(super) struct DriverNumber {
    pub owner: WeakEntity<EditorView>,
    pub timeline: zipzi_editor_core::TimelineId,
    pub address: calls::Address,
    pub id: String,
    pub label: String,
    pub value: f32,
    pub range: (f32, f32),
    pub edit: Rc<dyn Fn(f32) -> FunctionEdit>,
}

struct Field {
    spec: DriverNumber,
    input: Entity<InputState>,
    number: Entity<SlideNumberInput>,
    drag: Option<(TimelineBinding, CurveCandidate)>,
    _events: [Subscription; 3],
}

impl Field {
    fn begin(&mut self, cx: &mut App) {
        let s = &self.spec;
        self.drag = s
            .owner
            .update(cx, |o, _| {
                if !s.address.valid(o) {
                    return None;
                }
                let b = o.editor.timeline_binding(s.timeline)?;
                Some((b, o.editor.begin_driver_value(b, &s.id).ok()?))
            })
            .ok()
            .flatten();
    }

    fn change(&mut self, value: f32, cx: &mut App) {
        let Some((b, token)) = self.drag else {
            return;
        };
        let s = &self.spec;
        let panel = s.owner.update(cx, |o, cx| {
            if !o.editor.function_curve_owned(b, token) {
                self.drag = None;
                return None;
            }
            let r = o
                .editor
                .preview_driver_value(b, token, &s.id, (s.edit)(value));
            if r.is_err() {
                o.editor.cancel_function_curve(b, token);
                self.drag = None;
            }
            o.complete_preview_edit(r, cx);
            let dock = o.dock.as_ref()?;
            App::notify(cx, dock.properties.entity_id());
            dock.displayed(zipzi_editor_core::PanelKind::Parameters, cx)
                .then(|| dock.parameters.clone())
        });
        // The panel reads the candidate through its owner. Update only the
        // changed readouts after returning the owner to GPUI.
        if let Ok(Some(panel)) = panel {
            panel.update(cx, |p, cx| p.sync_linked_values(cx));
        }
    }

    fn finish(&mut self, commit: bool, cx: &mut App) {
        let Some((b, token)) = self.drag.take() else {
            return;
        };
        _ = self.spec.owner.update(cx, |o, cx| {
            if !o.editor.function_curve_owned(b, token) {
                return;
            }
            let r = if commit {
                o.editor.finish_function_curve(b, token)
            } else {
                o.editor.cancel_function_curve(b, token);
                Ok(())
            };
            if r.is_err() {
                o.editor.cancel_function_curve(b, token);
            }
            o.complete_edit(r, cx);
        });
    }

    fn submit(&mut self, w: &mut Window, cx: &mut App) {
        if self.drag.is_some() {
            return;
        }
        let text = self.input.read(cx).value();

        let s = &self.spec;
        let result = s.owner.update(cx, |o, cx| {
            if !s.address.valid(o) {
                return false;
            }
            let r = (|| -> anyhow::Result<()> {
                let value = text.trim().parse::<f32>()?;
                anyhow::ensure!(
                    (s.range.0..=s.range.1).contains(&value),
                    "{} … {}",
                    s.range.0,
                    s.range.1
                );
                if value != s.value {
                    let plan = o
                        .editor
                        .document()
                        .unwrap()
                        .plan_function((s.edit)(value))?;
                    o.editor.execute_function(s.address.document, &plan)?;
                }
                Ok(())
            })();
            let ok = r.is_ok();
            o.complete_edit(r, cx);
            ok
        });
        if !matches!(result, Ok(true)) {
            self.input
                .update(cx, |i, cx| i.set_value(s.value.to_string(), w, cx));
        }
    }
}

impl RenderOnce for DriverNumber {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let options = SlideNumberOptions {
            value: self.value.into(),
            min: self.range.0.into(),
            max: self.range.1.into(),
            step: 0.01,
            drag_distance: None,
            disabled: false,
        };
        let id = SharedString::from(self.id.clone());
        let state = w.use_keyed_state(
            SharedString::from(format!(
                "driver-input-{}-{:?}",
                self.id, self.address.document
            )),
            cx,
            |w, cx: &mut Context<Field>| {
                let input =
                    cx.new(|cx| InputState::new(w, cx).default_value(self.value.to_string()));
                let number = cx.new(|cx| {
                    SlideNumberInput::new(input.clone(), self.label.clone(), options, w, cx)
                        .readout_format(format_one_decimal)
                        .xsmall()
                        .snap_to_step()
                });
                let gestures = cx.subscribe_in(
                    &number,
                    w,
                    |field, _, e: &SlideNumberGesture, _, cx| match e {
                        SlideNumberGesture::Begin => field.begin(cx),
                        SlideNumberGesture::End => field.finish(true, cx),
                        SlideNumberGesture::Cancel => field.finish(false, cx),
                    },
                );
                let changes =
                    cx.subscribe_in(&number, w, |field, _, e: &SlideNumberChange, _, cx| {
                        field.change(e.0 as f32, cx)
                    });
                let events = cx.subscribe_in(&input, w, |field, _, event, w, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        field.submit(w, cx);
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            w.blur(cx);
                        }
                    }
                });
                cx.on_release(|field, cx| field.finish(false, cx)).detach();
                Field {
                    spec: self.clone(),
                    input,
                    number,
                    drag: None,
                    _events: [gestures, changes, events],
                }
            },
        );
        let number = state.update(cx, |field, cx| {
            if field.drag.is_none() && !field.input.read(cx).focus_handle(cx).is_focused(w) {
                let text = self.value.to_string();
                if field.input.read(cx).value().as_ref() != text {
                    field.input.update(cx, |i, cx| i.set_value(text, w, cx));
                }
                field.spec = self.clone();
            }
            field
                .number
                .update(cx, |n, cx| n.configure(self.label, options, cx));
            field.number.clone()
        });
        let action = state.clone();
        div()
            .id(id)
            .test_support()
            .capture_action(move |cmd: &crate::actions::RunCommand, w, cx| {
                use zipzi_editor_core::CommandId;
                if matches!(
                    cmd.id,
                    CommandId::CommitProperty | CommandId::CancelProperty
                ) && action
                    .read(cx)
                    .input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(w)
                {
                    action.update(cx, |f, cx| {
                        if cmd.id == CommandId::CommitProperty {
                            f.submit(w, cx);
                        } else {
                            f.input
                                .update(cx, |i, cx| i.set_value(f.spec.value.to_string(), w, cx));
                        }
                    });
                    w.blur(cx);
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            })
            .capture_key_down(move |e: &KeyDownEvent, w, cx| {
                let field = state.read(cx);

                if !field.input.read(cx).focus_handle(cx).is_focused(w) {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "enter" => {}
                    "escape" => {
                        let text = field.spec.value.to_string();
                        field
                            .input
                            .clone()
                            .update(cx, |i, cx| i.set_value(text, w, cx));
                    }
                    _ => return,
                }
                w.blur(cx);
                cx.stop_propagation();
            })
            .flex_shrink_0()
            .w(compact::rem(52.))
            .child(number)
    }
}
