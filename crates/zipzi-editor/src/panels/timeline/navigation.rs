use super::drawing::{display_value, selected_tracks, track_range, value_y, x_time, y_value};
use super::input::Gesture;
use super::*;
use std::time::Duration;

impl FunctionEditor {
    pub(super) fn start_pan(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) || matches!(self.gesture(), Some(Gesture::Duration(_))) {
            return;
        }
        if self.seek_token().is_some() {
            self.cancel(window, cx);
        }
        self.finish_number(cx);
        self.edge_scroll = None;
        window.focus(&self.focus, cx);
        self.set_gesture(Gesture::Pan {
            last: self.local(event.position),
            button: event.button,
        });
        cx.stop_propagation();
        cx.notify();
    }

    /// Move the camera without canceling an in-flight SDK candidate. Gesture
    /// origins move with their world coordinates, so total deltas stay stable.
    pub(super) fn pan_by(
        &mut self,
        dx: f32,
        dy: f32,
        curve_pan: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.target(cx) else {
            return false;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let state = owner
            .read(cx)
            .editor
            .function_view_state()
            .unwrap_or(&self.view)
            .clone();
        let bounds = self.graph.get();
        let width = self.ruler.get().size.width.as_f32().max(1.);
        let height = bounds.size.height.as_f32().max(1.);
        let span = state.time_range.1 - state.time_range.0;
        let range = self.input_range(state.time_range.0 + f64::from(dx / width) * span, span, cx);
        let left = range.0;
        let horizontal = ((left - state.time_range.0) / span * f64::from(width)) as f32;
        let max_scroll = (self.visible_rows.len() as f64 * self.row_height() as f64
            + f64::from(self.channel_height)
            - f64::from(self.body_height))
        .max(0.);
        let scroll = if curve_pan {
            state.scroll
        } else {
            (state.scroll + f64::from(dy)).clamp(0., max_scroll)
        };
        let vertical = (scroll - state.scroll) as f32;
        let value_shift = if curve_pan {
            y_value(dy, self.value_range, height, self.row_height())
                - y_value(0., self.value_range, height, self.row_height())
        } else {
            0.
        };
        if horizontal == 0. && vertical == 0. && value_shift == 0. {
            return false;
        }
        let old_range = self.value_range;
        self.value_range = (old_range.0 + value_shift, old_range.1 + value_shift);
        let row_height = self.row_height();
        let move_origin = |origin: &mut Point<f32>| {
            origin.x -= horizontal;
            if curve_pan {
                origin.y = value_y(
                    y_value(origin.y, old_range, height, row_height),
                    self.value_range,
                    height,
                    row_height,
                );
            } else if state.mode == TimelineDisplayMode::Overview {
                origin.y -= vertical;
            }
        };
        match TimelineInteraction::pointer_mut(&mut self.interaction) {
            Some(
                Gesture::Marquee { origin, .. }
                | Gesture::Keys { origin, .. }
                | Gesture::Handle { origin, .. },
            ) => move_origin(origin),
            Some(Gesture::Event { origin, .. }) => *origin -= horizontal,
            _ => {}
        }
        let live_navigation =
            self.seek_token().is_some() || matches!(self.gesture(), Some(Gesture::Duration(_)));
        let numeric = self.numeric(cx);
        let _ = self.owner.update(cx, |owner, cx| {
            let result = if numeric {
                owner.editor.update_function_view(target.document, |v| {
                    v.time_range = range;
                    v.scroll = scroll;
                })
            } else {
                owner
                    .editor
                    .navigate_timeline_view(target.document, (left, left + span), scroll)
            };
            // Moving the ruler changes the Timeline's view. During Seek,
            // resampling the pointer requests the preview at its new time.
            if !live_navigation || result.is_err() {
                owner.complete_edit(result, cx);
            }
        });
        cx.notify();
        true
    }

    pub(super) fn start_edge_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edge_scroll.is_some() || self.gesture().and_then(Gesture::edge_scroll).is_none() {
            return;
        }
        self.edge_scroll = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let running = this
                    .update_in(cx, |this, window, cx| this.edge_tick(window, cx))
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        }));
    }

    fn edge_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.discard_stale_interactions(window, cx);
        let Some(vertical_scroll) = self.gesture().and_then(Gesture::edge_scroll) else {
            return false;
        };
        if !self.allowed(window, cx) {
            self.cancel(window, cx);
            return false;
        }
        if self.seek_token().is_some() && self.validate_seek(window, cx).is_none() {
            return false;
        }
        let point = self.local(self.pointer);
        let bounds = self.graph.get();
        let velocity = |position: f32, length: f32| {
            let edge = 24_f32.min(length / 3.);
            if edge <= 0. {
                0.
            } else if position < edge {
                -((edge - position) / edge).clamp(0., 2.) * 8.
            } else if position > length - edge {
                ((position - length + edge) / edge).clamp(0., 2.) * 8.
            } else {
                0.
            }
        };
        let mut dx = velocity(point.x, bounds.size.width.as_f32());
        let resizing_duration = matches!(self.gesture(), Some(Gesture::Duration(_)));
        if dx > 0. {
            if let Some(owner) = self.owner.upgrade() {
                let editor = &owner.read(cx).editor;
                if let Some(view) = editor.timeline_view() {
                    let span = view.time_range.1 - view.time_range.0;
                    let end = if resizing_duration {
                        Some(zipzi_editor_core::property::motion::DURATION.max)
                    } else {
                        editor.timeline_seek_end()
                    };
                    if let Some(end) = end {
                        let remaining = (end - view.time_range.1).max(0.);
                        dx = dx
                            .min((remaining / span * f64::from(bounds.size.width.as_f32())) as f32);
                    }
                }
            }
        }
        let dy = if vertical_scroll {
            velocity(point.y, bounds.size.height.as_f32())
        } else {
            0.
        };
        let curves = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).editor.timeline_view().map(|view| view.mode))
            == Some(TimelineDisplayMode::Curves);
        if self.pan_by(dx, dy, curves, cx) {
            self.resample_after_pan(Modifiers::default(), window, cx);
        }
        self.gesture().is_some()
    }

    pub(super) fn resample_after_pan(
        &mut self,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.seek_token().is_some() {
            self.seek_to_pointer(window, cx);
        } else if let Some(gesture) = self.gesture() {
            self.move_pointer(
                &MouseMoveEvent {
                    position: self.pointer,
                    pressed_button: Some(gesture.button()),
                    modifiers,
                },
                window,
                cx,
            );
        }
    }
}

/// A marquee covers world coordinates, including keys scrolled off screen.
pub(super) fn marquee_selection(
    projection: &TimelineProjection,
    state: &TimelineViewState,
    rows: &[TimelineRow],
    origin: Point<f32>,
    current: Point<f32>,
    range: (f64, f64),
    width: f32,
    height: f32,
    row_height: f32,
) -> (Vec<TimelineKeyRef>, Vec<String>) {
    let a = x_time(origin.x, state.time_range, width);
    let b = x_time(current.x, state.time_range, width);
    let time = a.min(b)..=a.max(b);
    let mut keys = Vec::new();
    let mut events = Vec::new();
    if state.mode == TimelineDisplayMode::Overview {
        let top = origin.y.min(current.y) as f64 + state.scroll;
        let bottom = origin.y.max(current.y) as f64 + state.scroll;
        for (index, row) in rows.iter().enumerate() {
            let y = index as f64 * row_height as f64 + row_height as f64 / 2.;
            if y < top || y > bottom {
                continue;
            }
            if let Some(track) = row
                .track_id
                .as_ref()
                .and_then(|id| projection.tracks.get(id))
            {
                keys.extend(
                    track
                        .visible_keys(*time.start(), *time.end())
                        .iter()
                        .map(|key| key.reference.clone()),
                );
            }
            if row.id == TimelineRowId::Events {
                events.extend(
                    projection
                        .events
                        .iter()
                        .filter(|event| time.contains(&f64::from(event.time)))
                        .map(|event| event.id.clone()),
                );
            }
        }
    } else {
        let a = y_value(origin.y, range, height, row_height);
        let b = y_value(current.y, range, height, row_height);
        let values = a.min(b)..=a.max(b);
        for track in selected_tracks(projection, state) {
            let scale = track_range(projection, &track.id);
            keys.extend(
                track
                    .visible_keys(*time.start(), *time.end())
                    .iter()
                    .filter(|key| {
                        values.contains(&display_value(
                            f64::from(key.value),
                            state.normalized,
                            scale,
                        ))
                    })
                    .map(|key| key.reference.clone()),
            );
        }
        if values.contains(&y_value(
            height - row_height / 2.,
            range,
            height,
            row_height,
        )) {
            events.extend(
                projection
                    .events
                    .iter()
                    .filter(|event| time.contains(&f64::from(event.time)))
                    .map(|event| event.id.clone()),
            );
        }
    }
    (keys, events)
}
