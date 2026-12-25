use super::drawing::{Hit, track_range, x_time, y_value};
use super::*;
use zipzi_sdk::MotionBezierHandle;

pub(super) fn extend_selection(event: &MouseDownEvent) -> bool {
    event.modifiers.shift || crate::settings::primary_modifier(event.modifiers)
}

pub(super) enum Gesture {
    Pan {
        last: Point<f32>,
        button: MouseButton,
    },
    Seek(super::seek::SeekDrag),
    Curve(super::function_curve::Drag),
    Range(super::function_curve::RangeDrag),
    LoopRange(super::loop_range::Drag),
    Duration(super::duration::Drag),
    Marquee {
        row_click: bool,
        origin: Point<f32>,
        current: Point<f32>,
        keys: Vec<TimelineKeyRef>,
        events: Vec<String>,
    },
    Keys {
        token: Option<TimelineCandidateIdentity>,
        click: bool,
        dragged: bool,
        origin: Point<f32>,
        keys: Vec<TimelineKeyRef>,
        anchor: TimelineKeyRef,
        time_editable: bool,
        value_editable: bool,
        scale: (f64, f64),
    },
    Handle {
        token: TimelineCandidateIdentity,
        origin: Point<f32>,
        end: TimelineKeyRef,
        handle: MotionBezierHandle,
        time: f64,
        value: f32,
        horizontal: bool,
        aligned: bool,
        scale: (f64, f64),
    },
    Event {
        token: TimelineCandidateIdentity,
        origin: f32,
        id: String,
        time: f64,
        value: String,
    },
}
impl Gesture {
    pub(super) fn edge_scroll(&self) -> Option<bool> {
        match self {
            Self::Pan { .. } | Self::Curve(_) | Self::Range(_) => None,
            Self::Seek(_) | Self::Duration(_) | Self::Event { .. } => Some(false),
            Self::LoopRange(_) | Self::Marquee { .. } | Self::Keys { .. } | Self::Handle { .. } => {
                Some(true)
            }
        }
    }

    pub fn button(&self) -> MouseButton {
        match self {
            Self::Pan { button, .. } => *button,
            _ => MouseButton::Left,
        }
    }
    pub fn token(&self) -> Option<TimelineCandidateIdentity> {
        match self {
            Self::Keys { token, .. } => *token,
            Self::Handle { token, .. } | Self::Event { token, .. } => Some(*token),
            _ => None,
        }
    }
}
impl FunctionEditor {
    pub(super) fn local(&self, position: Point<Pixels>) -> Point<f32> {
        let local = position - self.graph.get().origin;
        point(local.x.as_f32(), local.y.as_f32())
    }
    pub(super) fn begin(&mut self, cx: &mut Context<Self>) -> Option<TimelineCandidateIdentity> {
        let target = self.target(cx)?;
        let result = self
            .owner
            .update(cx, |owner, cx| {
                let token = owner
                    .editor
                    .begin_timeline_edit_for(target.binding, "Edit motion");
                owner.redraw(cx);
                token
            })
            .ok()?;
        match result {
            Ok(token) => {
                self.error = None;
                Some(token)
            }
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }
    pub(super) fn update_candidate(
        &mut self,
        token: TimelineCandidateIdentity,
        command: TimelineCommand,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.target(cx) else {
            return false;
        };
        let result = self
            .owner
            .update(cx, |owner, cx| {
                if !owner.editor.timeline_edit_owned(target.binding, token) {
                    anyhow::bail!("Timeline gesture changed");
                }
                let handle = matches!(
                    command,
                    TimelineCommand::Handle { .. } | TimelineCommand::AlignedHandle { .. }
                );
                let result = owner
                    .editor
                    .update_timeline_edit(target.document, token, command);
                if handle && result.is_ok() {
                    owner.refresh_motion_candidate(crate::frame_trace::current_input(), cx);
                } else {
                    owner.request_preview();
                }
                owner.sync_animation_clock(cx);
                result
            })
            .ok();
        let valid = matches!(result, Some(Ok(_)));
        self.error = result.and_then(Result::err).map(|error| error.to_string());
        cx.notify();
        valid
    }
    pub(super) fn start_graph(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) || matches!(self.gesture(), Some(Gesture::Duration(_))) {
            return;
        }
        if self.pan_tool {
            self.start_pan(event, window, cx);
            return;
        }
        if self.seek_token().is_some() {
            self.cancel(window, cx);
        }
        self.finish_number(cx);
        window.focus(&self.focus, cx);
        let local = self.local(event.position);
        let hit = self
            .scene
            .borrow()
            .scene
            .as_ref()
            .map(|scene| scene.hit(point(px(local.x), px(local.y))));
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let Some(projection) = owner.read(cx).editor.timeline_projection() else {
            return;
        };
        let state = owner
            .read(cx)
            .editor
            .timeline_view()
            .cloned()
            .unwrap_or_default();
        let _ = owner.update(cx, |owner, cx| {
            if let Some(document) = owner.editor.active_id() {
                let _ = owner.editor.inspect_timeline_selection(document);
                cx.notify();
            }
        });
        let additive = extend_selection(event);
        match hit {
            Some(Ok(Some(Hit::Curve(channel, key)))) => {
                if let Some(key) = key {
                    self.select_keys(vec![key], additive, false, cx);
                }
                self.change_view(move |view| view.curve_focus = Some(channel), cx);
                cx.stop_propagation();
                return;
            }
            Some(Err(())) => {
                self.error = Some(t!("timeline.ambiguous").into_owned());
                cx.notify();
                return;
            }
            Some(Ok(Some(hit @ (Hit::Summary(_) | Hit::Key(_))))) => {
                let (points, single) = match hit {
                    Hit::Summary(keys) => (keys, false),
                    Hit::Key(key) => (vec![key], true),
                    _ => unreachable!(),
                };
                let Some(anchor) = points.first().cloned() else {
                    return;
                };
                if additive && points.iter().all(|key| state.keys.contains(key)) {
                    self.change_view(
                        move |view| {
                            for key in points {
                                view.keys.remove(&key);
                            }
                        },
                        cx,
                    );
                    return;
                }
                if !single || !state.keys.contains(&anchor) {
                    self.select_keys(points, additive, false, cx);
                }
                let channel = projection.tracks[&anchor.track_id].channel.clone();
                self.change_view(move |view| view.curve_focus = Some(channel), cx);
                let track = &projection.tracks[&anchor.track_id];
                if single
                    && !additive
                    && event.click_count == 2
                    && track.editable
                    && track.channel.has_scalar_value()
                    && let Some(key) = projection.key(&anchor)
                    && key.time_editable
                    && !key.locked
                    && self.editable(window, cx)
                    && let Some(address) = calls::Address::motion(&owner.read(cx).editor)
                {
                    let fps = f64::from(projection.fps);
                    let time = key.time;
                    let frame = time * fps;
                    let host = self.owner.clone();
                    let value = key.value;
                    // The form updates this panel, so open it after the pointer handler returns.
                    window.defer(cx, move |window, cx| {
                        if !host.upgrade().is_some_and(|o| address.valid(o.read(cx))) {
                            return;
                        }
                        calls::confirm_action(
                            host,
                            address,
                            t!("timeline.call_move").into_owned(),
                            t!("timeline.key_pair").into_owned(),
                            calls::Field::Name(format!("{frame}, {value}")),
                            move |editor, doc, text| {
                                let (x, value) = calls::key_pair(text)?;
                                editor.execute_timeline(
                                    doc,
                                    TimelineCommand::SetKey {
                                        key: anchor.clone(),
                                        time: if x == frame { time } else { x / fps },
                                        value,
                                    },
                                )
                            },
                            window,
                            cx,
                        );
                    });
                    return;
                }
                let keys: Vec<_> = owner
                    .read(cx)
                    .editor
                    .timeline_view()
                    .unwrap()
                    .keys
                    .iter()
                    .cloned()
                    .collect();
                let time_editable = keys
                    .iter()
                    .all(|key| projection.key(key).is_some_and(|key| key.time_editable));
                let value_editable = state.mode == TimelineDisplayMode::Curves
                    && keys.iter().all(|key| key.track_id == anchor.track_id)
                    && projection.tracks[&anchor.track_id].editable;

                let scale = track_range(&projection, &anchor.track_id);
                {
                    let token = if self.editable(window, cx) && (time_editable || value_editable) {
                        self.begin(cx)
                    } else {
                        None
                    };
                    self.set_gesture(Gesture::Keys {
                        token,
                        click: single && !additive,
                        dragged: false,
                        origin: local,
                        keys,
                        anchor,
                        time_editable,
                        value_editable,
                        scale,
                    });
                }
            }
            Some(Ok(Some(Hit::Handle { end, handle }))) => {
                let channel = projection.tracks[&end.track_id].channel.clone();
                self.change_view(move |view| view.curve_focus = Some(channel), cx);
                if !self.editable(window, cx) {
                    return;
                }
                let Some(handles) = projection
                    .display_handles(&end)
                    .filter(|handles| handles.value_editable)
                else {
                    self.error = Some(t!("timeline.non_monotonic").into_owned());
                    return;
                };
                let control = match handle {
                    MotionBezierHandle::Control1 => handles.control1,
                    MotionBezierHandle::Control2 => handles.control2,
                };
                let scale = track_range(&projection, &end.track_id);
                if let Some(token) = self.begin(cx) {
                    self.set_gesture(Gesture::Handle {
                        token,
                        origin: local,
                        end,
                        handle,
                        time: f64::from(control.time),
                        value: control.value,
                        horizontal: handles.horizontal_editable,
                        aligned: handles.supports_alignment,
                        scale,
                    });
                }
            }
            Some(Ok(Some(Hit::Event(id)))) => {
                let selected = id.clone();
                self.change_view(
                    move |view| {
                        if !additive {
                            view.keys.clear();
                            view.events.clear();
                            view.curve_focus = None;
                            view.channels.clear();
                        }
                        view.events.insert(selected);
                        view.channels.insert(TimelineRowId::Events);
                    },
                    cx,
                );
                if !self.editable(window, cx) {
                    return;
                }
                let event = projection
                    .events
                    .iter()
                    .find(|event| event.id == id)
                    .unwrap();
                if let Some(token) = self.begin(cx) {
                    self.set_gesture(Gesture::Event {
                        token,
                        origin: local.x,
                        id,
                        time: f64::from(event.time),
                        value: event.value.clone(),
                    });
                }
            }
            _ => {
                self.set_gesture(Gesture::Marquee {
                    row_click: !additive && state.mode == TimelineDisplayMode::Overview,
                    origin: local,
                    current: local,
                    keys: if additive {
                        state.keys.into_iter().collect()
                    } else {
                        vec![]
                    },
                    events: if additive {
                        state.events.into_iter().collect()
                    } else {
                        vec![]
                    },
                });
                if !additive {
                    self.change_view(
                        |view| {
                            view.keys.clear();
                            view.events.clear();
                            view.curve_focus = None;
                        },
                        cx,
                    );
                }
            }
        }
        self.pointer = event.position;
        cx.notify();
        cx.stop_propagation();
    }
    pub(super) fn move_pointer(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.seek_token().is_some() && crate::benchmark::ignore_native_pointer_event() {
            return;
        }
        self.discard_stale_interactions(window, cx);
        if self.gesture().is_none() {
            return;
        }
        if !self.allowed(window, cx) || event.pressed_button != self.gesture().map(Gesture::button)
        {
            self.cancel(window, cx);
            return;
        }
        self.pointer = event.position;
        if let Some(Gesture::Seek(drag)) = TimelineInteraction::pointer_mut(&mut self.interaction) {
            drag.pointer_trace = frame_trace::current_input();
            self.seek_to_pointer(window, cx);
            return;
        }
        if matches!(self.gesture(), Some(Gesture::LoopRange(_))) {
            self.move_loop_range(event.position, window, cx);
            cx.stop_propagation();
            return;
        }
        if matches!(self.gesture(), Some(Gesture::Duration(_))) {
            self.update_duration_drag(event.position, window, cx);
            cx.stop_propagation();
            return;
        }
        if let Some(Gesture::Range(range)) = TimelineInteraction::pointer_mut(&mut self.interaction)
        {
            range.current = event.position;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if matches!(self.gesture(), Some(Gesture::Curve(_))) {
            self.move_curve(event.position, cx);
            cx.stop_propagation();
            return;
        }
        let local = self.local(event.position);
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let mut state = owner
            .read(cx)
            .editor
            .function_view_state()
            .unwrap_or(&self.view)
            .clone();
        // Markers in the cached motion scene use the graph's local origin.
        state.scroll = (state.scroll - f64::from(self.channel_height)).max(0.);
        let curve_pan = state.mode == TimelineDisplayMode::Curves
            && !self.numeric(cx)
            && self.graph.get().contains(&event.position);
        if let Some(Gesture::Pan { last, .. }) =
            TimelineInteraction::pointer_mut(&mut self.interaction)
        {
            let delta = local - *last;
            *last = local;
            self.pan_by(-delta.x, -delta.y, curve_pan, cx);
            cx.stop_propagation();
            return;
        }
        self.start_edge_scroll(window, cx);
        let width = self.graph.get().size.width.as_f32().max(1.);
        let height = self.graph.get().size.height.as_f32();
        let time_delta = |origin: f32| {
            (local.x - origin) as f64 / width as f64 * (state.time_range.1 - state.time_range.0)
        };
        let row_height = self.row_height();
        let value_delta = |origin: f32, scale: (f64, f64)| {
            let delta = y_value(local.y, self.value_range, height, row_height)
                - y_value(origin, self.value_range, height, row_height);
            delta
                * if state.normalized {
                    scale.1 - scale.0
                } else {
                    1.
                }
        };
        let command = match TimelineInteraction::pointer_mut(&mut self.interaction).unwrap() {
            Gesture::Pan { .. }
            | Gesture::Range(_)
            | Gesture::Curve(_)
            | Gesture::Seek(_)
            | Gesture::LoopRange(_)
            | Gesture::Duration(_) => {
                unreachable!()
            }
            Gesture::Marquee {
                row_click: _,
                origin,
                current,
                keys,
                events,
            } => {
                *current = local;
                let (mut selected, mut selected_events) = super::navigation::marquee_selection(
                    &owner.read(cx).editor.timeline_projection().unwrap(),
                    &state,
                    &self.visible_rows,
                    *origin,
                    local,
                    self.value_range,
                    width,
                    height,
                    row_height,
                );
                selected.extend(keys.clone());
                selected_events.extend(events.clone());
                let projection = owner.read(cx).editor.timeline_projection().unwrap();
                self.change_view(
                    move |view| {
                        view.keys = selected.into_iter().collect();
                        view.curve_focus = None;
                        view.events = selected_events.into_iter().collect();
                        for row in projection.rows.iter() {
                            if row.keys.iter().any(|key| view.keys.contains(key)) {
                                view.channels.insert(row.id.clone());
                            }
                        }
                    },
                    cx,
                );
                cx.notify();
                return;
            }
            Gesture::Keys {
                token,
                origin,
                keys,
                anchor,
                time_editable,
                value_editable,
                scale,
                dragged,
                ..
            } => {
                if (local.x - origin.x).abs().max((local.y - origin.y).abs()) >= 3. {
                    *dragged = true;
                }
                let Some(token) = *token else {
                    return;
                };
                if !*dragged {
                    return;
                }
                Some((
                    token,
                    TimelineCommand::MoveKeys {
                        keys: keys.clone(),
                        anchor: anchor.clone(),
                        time_delta: if *time_editable {
                            time_delta(origin.x)
                        } else {
                            0.
                        },
                        value_delta: if *value_editable {
                            value_delta(origin.y, *scale)
                        } else {
                            0.
                        },
                    },
                ))
            }
            Gesture::Handle {
                token,
                origin,
                end,
                handle,
                time,
                value,
                horizontal,
                aligned,
                scale,
            } => Some((
                *token,
                if *aligned && state.aligned_handles {
                    TimelineCommand::AlignedHandle {
                        end: end.clone(),
                        handle: *handle,
                        time: *time
                            + if *horizontal {
                                time_delta(origin.x)
                            } else {
                                0.
                            },
                        value: (f64::from(*value) + value_delta(origin.y, *scale)) as f32,
                    }
                } else {
                    TimelineCommand::Handle {
                        end: end.clone(),
                        handle: *handle,
                        time: *time
                            + if *horizontal {
                                time_delta(origin.x)
                            } else {
                                0.
                            },
                        value: (f64::from(*value) + value_delta(origin.y, *scale)) as f32,
                    }
                },
            )),
            Gesture::Event {
                token,
                origin,
                id,
                time,
                value,
            } => Some((
                *token,
                TimelineCommand::Event {
                    id: id.clone(),
                    time: *time + time_delta(*origin),
                    value: value.clone(),
                },
            )),
        };
        if let Some((token, command)) = command {
            self.update_candidate(token, command, cx);
        }
        cx.stop_propagation();
    }
    pub(super) fn release_pointer(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.seek_token().is_some() {
            if event.button == MouseButton::Left && !crate::benchmark::ignore_native_pointer_event()
            {
                self.release_seek(event.position, window, cx);
            }
            return;
        }
        self.discard_stale_interactions(window, cx);
        self.edge_scroll = None;
        if !self.allowed(window, cx) {
            if self.interaction.is_some() {
                self.cancel(window, cx);
            }
            return;
        }
        if self
            .gesture()
            .is_some_and(|gesture| gesture.button() != event.button)
        {
            return;
        }
        if matches!(self.gesture(), Some(Gesture::Duration(_))) {
            self.update_duration_drag(event.position, window, cx);
            self.edge_scroll = None;
        }
        if matches!(self.gesture(), Some(Gesture::Curve(_))) {
            if !self.move_curve(event.position, cx) {
                self.cancel(window, cx);
                return;
            }
        }
        if let Some(gesture) = self.take_gesture() {
            if let Gesture::Marquee {
                origin,
                row_click: true,
                ..
            } = &gesture
            {
                let pos = self.local(event.position);
                let scroll = (self.view.scroll as f32 - self.channel_height).max(0.);
                let index = ((origin.y + scroll) / self.row_height()).floor() as usize;
                if (pos.x - origin.x).abs().max((pos.y - origin.y).abs()) < 3.
                    && let Some(row) = self.visible_rows.get(index).filter(|r| r.channel.is_some())
                    && let Some(target) = self.target(cx)
                {
                    let id = row.id.clone();
                    let channel = row.channel.clone();
                    let insert = event.click_count == 2 && self.editable(window, cx);
                    self.change_view(
                        move |view| {
                            view.channels.clear();
                            view.channels.insert(id);
                            view.curve_focus = channel;
                            view.focused_call = None;
                        },
                        cx,
                    );
                    let _ = self.owner.update(cx, |o, cx| {
                        let Some(time) = self.graph_time(&o.editor, event.position) else {
                            return;
                        };
                        o.editor.set_call_key_selection(target.binding, None);
                        let result = o
                            .editor
                            .seek_timeline(target.document, time)
                            .and_then(|()| {
                                if insert {
                                    o.editor.key_function_selection(target.document)
                                } else {
                                    Ok(())
                                }
                            });
                        o.complete_edit(result, cx);
                    });
                }
            }
            if let Gesture::Curve(drag) = gesture {
                self.finish_curve(drag, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            if let Gesture::Range(mut range) = gesture {
                let binding = range.binding;
                let _ = self.owner.update(cx, |o, _| {
                    if let Some(lane) = range.lane.take() {
                        o.editor.focus_motion_call(binding, Some(lane));
                    }
                    o.editor
                        .set_call_key_selection(binding, range.finish(event.position))
                });
                cx.notify();
                cx.stop_propagation();
                return;
            }
            if let Gesture::Duration(drag) = gesture {
                self.finish_duration_drag(drag, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            if let Gesture::LoopRange(drag) = gesture {
                self.finish_loop_range(drag, event.position, window, cx);
                cx.stop_propagation();
                return;
            }
            if let Some(token) = gesture.token() {
                self.finish_token(token, cx);
            }
            if let Gesture::Keys {
                click: true,
                dragged: false,
                anchor,
                origin,
                ..
            } = gesture
            {
                let local = self.local(event.position);
                if (local.x - origin.x).abs().max((local.y - origin.y).abs()) < 3. {
                    self.select_keys(vec![anchor.clone()], false, false, cx);
                    if let Some(target) = self.target(cx) {
                        let _ = self.owner.update(cx, |owner, cx| {
                            let result = owner.editor.locate_timeline_key(target.document, &anchor);
                            if result.is_ok()
                                && let Some(object) = owner
                                    .editor
                                    .animation()
                                    .and_then(|a| a.selection.inspected_field.as_ref())
                                    .and_then(|c| c.object())
                            {
                                owner.reveal_visible_object(target.document, &object, window, cx);
                            }
                            owner.complete_edit(result, cx);
                        });
                    }
                }
            }
            cx.notify();
        }
        if self.number_edit().is_some_and(|edit| edit.sliding) {
            self.finish_number(cx);
        }
    }
    pub(super) fn finish_token(
        &mut self,
        token: TimelineCandidateIdentity,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.target(cx) else {
            return;
        };
        let _ = self.owner.update(cx, |owner, cx| {
            if !owner.editor.timeline_edit_owned(target.binding, token) {
                return;
            }
            let result = owner.editor.finish_timeline_edit(target.document, token);
            owner.complete_edit(result, cx);
        });
    }
    pub(super) fn wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx)
            || self.number_edit().is_some()
            || matches!(self.gesture(), Some(Gesture::Duration(_)))
        {
            return;
        }
        if matches!(self.gesture(), Some(Gesture::Curve(_) | Gesture::Range(_)))
            || self.axis_drag.is_some()
        {
            return;
        }
        if self.seek_token().is_some() && self.validate_seek(window, cx).is_none() {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Pixels(p) => point(p.x.as_f32(), p.y.as_f32()),
            ScrollDelta::Lines(p) => point(p.x * self.row_height(), p.y * self.row_height()),
        };
        if !delta.x.is_finite() || !delta.y.is_finite() || (delta.x == 0. && delta.y == 0.) {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner
            .read(cx)
            .editor
            .function_view_state()
            .unwrap_or(&self.view)
            .clone();
        let bounds = self.ruler.get();
        let zoom_factor = || (-f64::from(delta.y) * 0.01).exp().clamp(0.5, 2.);
        let mut moved = false;
        if crate::settings::primary_modifier(event.modifiers) {
            if self.gesture().is_some() {
                return;
            }
            let anchor = x_time(
                (event.position.x - bounds.left()).as_f32(),
                state.time_range,
                bounds.size.width.as_f32(),
            );
            let span = ((state.time_range.1 - state.time_range.0) * zoom_factor()).clamp(1e-4, 1e6);
            let fraction =
                (anchor - state.time_range.0) / (state.time_range.1 - state.time_range.0);
            let range = self.input_range(anchor - fraction * span, span, cx);
            self.change_view(move |view| view.time_range = range, cx);
        } else if event.modifiers.shift || delta.x.abs() > delta.y.abs() {
            let horizontal = if event.modifiers.shift && delta.x.abs() <= delta.y.abs() {
                delta.y
            } else {
                delta.x
            };
            moved = self.pan_by(-horizontal, 0., false, cx);
        } else if state.mode == TimelineDisplayMode::Curves
            && !self.numeric(cx)
            && self.graph.get().contains(&event.position)
        {
            if self.gesture().is_some() {
                return;
            }
            let bounds = self.graph.get();
            let (min, max) = self.value_range;
            let anchor = y_value(
                (event.position.y - bounds.top()).as_f32(),
                self.value_range,
                bounds.size.height.as_f32(),
                self.row_height(),
            );
            let span = max - min;
            let next_span = (span * zoom_factor()).clamp(1e-4, span.max(1e6));
            let scale = next_span / span;
            let range = (
                anchor + (min - anchor) * scale,
                anchor + (max - anchor) * scale,
            );
            if range != self.value_range
                && range.0 < range.1
                && range.0.is_finite()
                && range.1.is_finite()
            {
                self.value_range = range;
                cx.notify();
            }
        } else {
            moved = self.pan_by(0., -delta.y, false, cx);
        }
        if moved {
            self.resample_after_pan(event.modifiers, window, cx);
        }
        cx.stop_propagation();
    }
    pub(super) fn escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape"
            && self.allowed(window, cx)
            && (self.interaction.is_some())
        {
            self.cancel(window, cx);
            window.focus(&self.focus, cx);
            cx.stop_propagation();
        }
    }
    pub(super) fn user_command(
        &mut self,
        id: zipzi_editor_core::CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) || window.has_focused_input(cx) {
            return;
        }
        self.finish_number(cx);
        let Some(target) = self.target(cx) else {
            return;
        };
        let command = self.owner.upgrade().map(|owner| {
            owner.read(cx).editor.command_for_timeline(
                id,
                target.binding,
                zipzi_editor_core::CommandSource::Toolbar,
            )
        });
        if let Some(command) = command {
            self.user_invocation(command, window, cx);
        }
    }
    pub(super) fn user_invocation(
        &mut self,
        command: zipzi_editor_core::Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) || window.has_focused_input(cx) {
            return;
        }
        let _ = self
            .owner
            .update(cx, |owner, cx| owner.run_invocation(command, window, cx));
        // A matched but disabled local command stays consumed by this panel.
        cx.stop_propagation();
    }
}
