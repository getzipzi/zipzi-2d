use super::{drawing, input::Gesture, *};
use zipzi_editor_core::property::motion::{DURATION, minimum_duration};
use zipzi_editor_core::{ObjectKind, ObjectRef, PropertyEditToken, PropertyPatch, PropertyValue};

pub(super) struct Drag {
    pub token: PropertyEditToken,
    patch: PropertyPatch,
    press_x: Option<Pixels>,
    offset: f64,
    baseline: f32,
    minimum: f32,
    candidate: f32,
}

impl FunctionEditor {
    pub(super) fn duration_handle(
        &self,
        duration: f64,
        range: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !(range.0..=range.1).contains(&duration)
            || duration > DURATION.max
            || self.pan_tool
            || !self.editable(window, cx)
        {
            return None;
        }
        let theme = cx.theme();
        let color = if matches!(self.gesture(), Some(Gesture::Duration(_))) {
            theme.primary
        } else {
            theme.muted_foreground
        };
        let hover = theme.primary;
        let grip = theme.background;
        let hint = t!("timeline.duration_resize").into_owned();
        let target = self.target(cx)?;
        let owner = self.owner.clone();
        let panel = cx.weak_entity();
        Some(
            div()
                .id("timeline-duration-handle")
                .test_support()
                .absolute()
                .bottom_0()
                .left(relative(drawing::time_x(duration, range, 1.)))
                .ml(compact::rem(-8.))
                .w(compact::rem(16.))
                .h(compact::rem(13.))
                .flex()
                .justify_center()
                .items_end()
                .cursor(CursorStyle::ResizeLeftRight)
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
                })
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    let Some(panel) = panel.upgrade() else {
                        return;
                    };
                    let timeline = panel.read(cx);
                    if event.modifiers.shift
                        || timeline.interaction.is_some()
                        || timeline.target(cx).as_ref() != Some(&target)
                        || window.has_active_dialog(cx)
                    {
                        return;
                    }
                    // Settling other inputs can read this Timeline's capture region.
                    if owner
                        .update(cx, |owner, cx| {
                            owner.prepare_property_inputs(target.document, window, cx)
                        })
                        .unwrap_or(false)
                    {
                        panel.update(cx, |this, cx| {
                            this.start_duration_drag(event, window, cx);
                        });
                    }
                })
                .child(
                    div()
                        .w(compact::rem(10.))
                        .h(compact::rem(10.))
                        .rounded(compact::rem(2.))
                        .bg(color)
                        .hover(move |style| style.bg(hover))
                        .flex()
                        .justify_center()
                        .items_center()
                        .gap(compact::rem(2.))
                        .children((0..2).map(|_| div().w(px(1.)).h(compact::rem(5.)).bg(grip))),
                ),
        )
    }

    fn start_duration_drag(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(window, cx);
        if !self.editable(window, cx) {
            return;
        }
        let Some(target) = self.target(cx) else {
            return;
        };
        self.finish_number(cx);
        let bounds = self.ruler.get();
        let origin = event.position.x;
        let result = self
            .owner
            .update(cx, |owner, _| -> anyhow::Result<Option<Drag>> {
                let editor = &mut owner.editor;
                let Some(context) = editor.editing_context_token() else {
                    return Ok(None);
                };
                let Some(state) = editor.timeline_view() else {
                    return Ok(None);
                };
                let doc = editor.document().unwrap();
                let object = ObjectRef::new(ObjectKind::Motion, &target.clip);
                let model = doc.skeletal_document();
                let Some(clip) = model.motion(&target.clip) else {
                    return Ok(None);
                };
                let minimum = minimum_duration(clip);
                let expected = doc.property_values(&object)?;
                let PropertyValue::Float(baseline) = expected[&DURATION.key] else {
                    unreachable!("Motion duration is a scalar property");
                };
                let offset = f64::from(baseline)
                    - drawing::x_time(
                        (origin - bounds.left()).as_f32(),
                        state.time_range,
                        bounds.size.width.as_f32(),
                    );
                let patch = PropertyPatch {
                    scope: doc.property_scope(&object),
                    changes: [(DURATION.key, PropertyValue::Float(baseline))].into(),
                    expected,
                };
                let token = editor.begin_property_edit(context, object, &patch)?;
                Ok(Some(Drag {
                    token,
                    patch,
                    press_x: Some(origin),
                    offset,
                    baseline,
                    minimum,
                    candidate: baseline,
                }))
            });
        match result {
            Ok(Ok(Some(drag))) => {
                window.focus(&self.focus, cx);
                self.pointer = event.position;
                self.set_gesture(Gesture::Duration(drag));
                self.error = None;
            }
            Ok(Err(error)) => self.error = Some(error.to_string()),
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn update_duration_drag(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(operation @ TimelineOperation::Duration(..)) = self.operation() else {
            return;
        };
        let Some(Gesture::Duration(drag)) = TimelineInteraction::pointer_mut(&mut self.interaction)
        else {
            return;
        };
        let bounds = self.ruler.get();
        if let Some(press_x) = drag.press_x {
            if (position.x - press_x).abs() < px(self.ui_scale) {
                return;
            }
            drag.press_x = None;
        }
        let result = self.owner.update(cx, |owner, cx| -> anyhow::Result<()> {
            if !operation.valid(&owner.editor) {
                return Ok(());
            }
            let state = owner.editor.timeline_view().unwrap();
            let fps = owner.editor.timeline_projection().unwrap().fps;
            let width = bounds.size.width.as_f32();
            let time = drawing::x_time(
                (position.x - bounds.left()).as_f32(),
                state.time_range,
                width,
            ) + drag.offset;
            let baseline = f64::from(drag.baseline);
            let limit =
                drawing::x_time((width - 1.).max(0.), state.time_range, width).min(DURATION.max);
            let time = if time < baseline {
                let left = state.time_range.0;
                let lower = if state.snap && left > f64::from(drag.minimum) {
                    let fps = f64::from(fps);
                    ((left * fps).ceil() / fps) as f32
                } else {
                    (left as f32).max(drag.minimum)
                }
                .min(drag.baseline);
                timeline_time(time.max(f64::from(lower)), fps, state.snap)?
                    .clamp(lower, drag.baseline)
            } else if time > baseline && limit > baseline {
                let upper = if state.snap {
                    let fps = f64::from(fps);
                    ((limit * fps).floor() / fps) as f32
                } else {
                    limit as f32
                };
                timeline_time(time.min(limit), fps, state.snap)?
                    .min(upper)
                    .max(drag.baseline)
            } else {
                drag.baseline
            };
            if time != drag.candidate {
                if time == drag.baseline {
                    drag.patch.changes.clear();
                } else {
                    drag.patch
                        .changes
                        .insert(DURATION.key, PropertyValue::Float(time));
                }
                owner
                    .editor
                    .update_property_edit(&drag.token, &drag.patch)?;
                drag.candidate = time;
                owner.refresh_motion_candidate(frame_trace::current_input(), cx);
                if let Some(dock) = &owner.dock {
                    dock.notify_displayed(&[zipzi_editor_core::PanelKind::AnimationMotions], cx);
                }
            }
            Ok(())
        });
        self.error = result
            .ok()
            .and_then(Result::err)
            .map(|error| error.to_string());
        self.start_edge_scroll(window, cx);
        cx.notify();
    }

    pub(super) fn finish_duration_drag(&mut self, drag: Drag, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |owner, cx| {
            if owner.editor.property_edit_owned(&drag.token) {
                let result = owner.editor.finish_property_edit(&drag.token);
                if result.is_err() {
                    owner.editor.cancel_property_edit(&drag.token);
                }
                owner.complete_edit(result, cx);
            }
        });
    }
}

pub(super) fn paint_outside(bounds: Bounds<Pixels>, end: f32, window: &mut Window, cx: &App) {
    let width = bounds.size.width.as_f32();
    let left = end.max(0.);
    if left < width {
        let theme = cx.theme();
        let opacity = if theme.is_dark() { 0.12 } else { 0.16 };
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin + point(px(left), px(0.)),
                size(px(width - left), bounds.size.height),
            ),
            theme.foreground.opacity(opacity),
        ));
    }
}
