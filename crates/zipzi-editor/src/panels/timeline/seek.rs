//! Playhead scrubbing from pointer input and timeline navigation.
use super::{drawing::x_time, input::Gesture, *};
use zipzi_editor_core::{Editor, TimelineScrubToken};

#[derive(Clone, Copy)]
struct SeekMapping {
    left: Pixels,
    width: Pixels,
    range: (f64, f64),
    end: f64,
    fps: f32,
    snap: bool,
}

impl SeekMapping {
    fn time_at(self, position: Point<Pixels>) -> Option<f32> {
        let x = (position.x - self.left).as_f32();
        if !x.is_finite() || self.width <= px(0.) {
            return None;
        }
        let time = x_time(x, self.range, self.width.as_f32()).clamp(0., self.end);
        let end = self.end as f32;
        if time == self.end {
            Some(end)
        } else {
            timeline_time(time, self.fps, self.snap)
                .ok()
                .map(|time| time.min(end))
        }
    }
}

pub(super) struct SeekDrag {
    pub(super) token: TimelineScrubToken,
    model_revision: u64,
    pub(super) pointer_trace: u64,
}

impl FunctionEditor {
    pub(super) fn seek_token(&self) -> Option<TimelineScrubToken> {
        match self.gesture() {
            Some(Gesture::Seek(drag)) => Some(drag.token),
            _ => None,
        }
    }

    pub(super) fn begin_seek_at(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) || crate::benchmark::ignore_native_pointer_event() {
            return;
        }
        let Some(target) = self.target(cx) else {
            return;
        };
        self.edge_scroll = None;
        let start = self
            .owner
            .update(cx, |owner, cx| {
                let time = self.seek_mapping(&owner.editor)?.time_at(position)?;
                let result = owner.editor.begin_timeline_scrub(target.binding, time);
                let started = result
                    .as_ref()
                    .ok()
                    .map(|token| (*token, owner.editor.document().unwrap().model_generation()));
                owner.presentation.animation_anchor = None;
                owner.complete_edit(result.map(|_| ()), cx);
                started
            })
            .ok()
            .flatten();
        if let Some((token, revision)) = start {
            window.focus(&self.focus, cx);
            self.set_gesture(Gesture::Seek(SeekDrag {
                token,
                model_revision: revision,
                pointer_trace: frame_trace::current_input(),
            }));
            self.pointer = position;
            self.start_edge_scroll(window, cx);
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(super) fn graph_time(&self, editor: &Editor, position: Point<Pixels>) -> Option<f32> {
        self.seek_mapping(editor)?.time_at(position)
    }

    fn seek_mapping(&self, editor: &Editor) -> Option<SeekMapping> {
        let state = editor.timeline_view()?;
        let projection = editor.timeline_projection()?;
        let bounds = self.ruler.get();
        Some(SeekMapping {
            left: bounds.left(),
            width: bounds.size.width,
            range: state.time_range,
            end: editor.timeline_seek_end()?,
            fps: projection.fps,
            snap: state.snap,
        })
    }

    pub(super) fn validate_seek(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TimelineScrubToken> {
        let Some(Gesture::Seek(drag)) = self.gesture() else {
            return None;
        };
        let (token, revision) = (drag.token, drag.model_revision);
        if self.allowed(window, cx)
            && !window.has_active_sheet(cx)
            && window.is_visible()
            && self.focus.is_focused(window)
            && self.owner.upgrade().is_some_and(|owner| {
                let editor = &owner.read(cx).editor;
                editor.timeline_scrub_valid(token)
                    && editor
                        .document()
                        .is_some_and(|doc| doc.model_generation() == revision)
            })
        {
            Some(token)
        } else {
            self.cancel(window, cx);
            None
        }
    }

    pub(super) fn seek_to_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(token) = self.validate_seek(window, cx) else {
            return;
        };
        let input = frame_trace::current_input();
        let trace = if input != 0 {
            input
        } else {
            self.gesture()
                .and_then(|gesture| match gesture {
                    Gesture::Seek(drag) => Some(drag.pointer_trace),
                    _ => None,
                })
                .unwrap_or_default()
        };
        let _ = self.owner.update(cx, |owner, cx| {
            if let Some(time) = self
                .seek_mapping(&owner.editor)
                .and_then(|mapping| mapping.time_at(self.pointer))
            {
                frame_trace::emit(trace, "timeline_seek_target", &[]);
                frame_trace::emit(trace, "timeline_seek_apply_begin", &[]);
                let result = owner.editor.update_timeline_scrub(token, time);
                if result.is_ok() {
                    // A seek changes the head and the requested pose, never
                    // the workspace layout. The accepted frame updates the
                    // inspector and the other time-dependent controls.
                    owner.clear_edit_error(cx);
                    owner.sync_runtime_editor_context();
                    owner.redraw_canvas_for_input(cx, trace);
                } else {
                    owner.complete_edit_for_input(result, trace, cx);
                }
                frame_trace::emit(trace, "timeline_seek_apply_end", &[]);
            }
        });
        cx.notify();
    }

    pub(super) fn release_seek(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(token) = self.validate_seek(window, cx) else {
            return;
        };
        self.edge_scroll = None;
        self.take_gesture();
        let _ = self.owner.update(cx, |owner, cx| {
            let result = self
                .seek_mapping(&owner.editor)
                .and_then(|mapping| {
                    mapping
                        .time_at(position)
                        .or_else(|| mapping.time_at(self.pointer))
                })
                .map_or_else(
                    || Err(anyhow::anyhow!("Invalid timeline release position")),
                    |time| owner.editor.finish_timeline_scrub(token, time),
                );
            if result.is_err() {
                owner.editor.cancel_timeline_scrub(token);
            }
            owner.complete_edit(result, cx);
        });
        cx.notify();
    }
}
