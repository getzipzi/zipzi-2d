use super::*;
use zipzi_animation::CompiledSegment;
use zipzi_animation::sample_motion_curve;
use zipzi_contract::kernel_commands::MotionBezierHandle;
use zipzi_editor_core::TimelineChannelId;

#[derive(Clone)]
pub(super) enum Hit {
    Curve(zipzi_editor_core::TimelineChannelId, Option<TimelineKeyRef>),
    Key(TimelineKeyRef),
    Summary(Vec<TimelineKeyRef>),
    Event(String),
    ExpressionEntry(zipzi_editor_core::ObjectRef),
    Handle {
        end: TimelineKeyRef,
        handle: MotionBezierHandle,
    },
}
#[derive(Clone)]
pub(super) struct Marker {
    pub position: Point<Pixels>,
    pub hit: Hit,
}
struct Stroke {
    points: Vec<Point<Pixels>>,
    color: Hsla,
    channel: Option<zipzi_editor_core::TimelineChannelId>,
    track: Option<String>,
}
#[derive(Clone, PartialEq)]
struct SceneKey {
    projection: usize,
    rows: usize,
    size: Size<Pixels>,
    time: (f64, f64),
    scroll: f64,
    mode: TimelineDisplayMode,
    selection: u64,
    range: (f64, f64),
    normalized: bool,
    fixed_scale: Option<super::axis::ScaleOverride>,
    row_height: f32,
}
pub(super) struct Scene {
    key: SceneKey,
    _projection: Arc<TimelineProjection>,
    _rows: Arc<[TimelineRow]>,
    strokes: Vec<Stroke>,
    pub markers: Vec<Marker>,
    pub ticks: Vec<super::axis::Tick>,
}
#[derive(Default)]
pub(super) struct SceneCache {
    pub scene: Option<Scene>,
    pub builds: u64,
    pub paints: u64,
    ruler: Option<RulerScene>,
}
impl Scene {
    pub fn hit(&self, position: Point<Pixels>) -> Result<Option<Hit>, ()> {
        let marker = hit_markers_scaled(&self.markers, position, 6. * self.key.row_height / ROW)?;
        if marker.is_some() {
            return Ok(marker);
        }
        let p = point(position.x.as_f32(), position.y.as_f32());
        let mut closest = None;
        let mut distance = (5. * self.key.row_height / ROW).powi(2);
        for stroke in &self.strokes {
            let Some(channel) = &stroke.channel else {
                continue;
            };
            for pair in stroke.points.windows(2) {
                let a = point(pair[0].x.as_f32(), pair[0].y.as_f32());
                let b = point(pair[1].x.as_f32(), pair[1].y.as_f32());
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-12))
                    .clamp(0., 1.);
                let d = (p.x - a.x - t * dx).powi(2) + (p.y - a.y - t * dy).powi(2);
                if d < distance {
                    distance = d;
                    let key = stroke.track.as_ref().and_then(|id| {
                        let track = self._projection.tracks.get(id)?;
                        let time = x_time(
                            position.x.as_f32(),
                            self.key.time,
                            self.key.size.width.as_f32(),
                        ) as f32;
                        let index = if let Some(curve) = track.curve() {
                            curve.segment_index(time)
                        } else {
                            track
                                .keys
                                .partition_point(|key| key.time <= f64::from(time))
                                .checked_sub(1)?
                        };
                        (index + 1 < track.keys.len()).then(|| track.keys[index].reference.clone())
                    });
                    closest = Some(Hit::Curve(channel.clone(), key));
                }
            }
        }
        Ok(closest)
    }
}

#[cfg(test)]
fn hit_markers(markers: &[Marker], position: Point<Pixels>) -> Result<Option<Hit>, ()> {
    hit_markers_scaled(markers, position, 6.)
}
fn hit_markers_scaled(
    markers: &[Marker],
    position: Point<Pixels>,
    radius: f32,
) -> Result<Option<Hit>, ()> {
    let mut closest: Option<(&Marker, f32)> = None;
    let mut ambiguous = false;
    for marker in markers {
        let dx = (marker.position.x - position.x).abs().as_f32();
        let dy = (marker.position.y - position.y).abs().as_f32();
        if dx > radius || dy > radius {
            continue;
        }
        let distance = dx * dx + dy * dy;
        let handle = matches!(marker.hit, Hit::Handle { .. });
        match closest {
            Some((previous, best)) => {
                let previous_handle = matches!(previous.hit, Hit::Handle { .. });
                if (handle && !previous_handle) || (handle == previous_handle && distance < best) {
                    closest = Some((marker, distance));
                    ambiguous = false;
                } else if handle == previous_handle && marker.position == previous.position {
                    ambiguous = true;
                }
            }
            None => closest = Some((marker, distance)),
        }
    }
    if ambiguous {
        Err(())
    } else {
        Ok(closest.map(|(marker, _)| marker.hit.clone()))
    }
}

#[cfg(test)]
mod hit_tests {
    use super::{Hit, Marker, bone_curve_points, hit_markers, tick_label, ticks};
    use gpui_kit::{point, px};
    fn marker(x: f32, id: &str) -> Marker {
        Marker {
            position: point(px(x), px(10.)),
            hit: Hit::Event(id.into()),
        }
    }
    #[test]
    fn dense_points_choose_the_nearest_in_either_draw_order() {
        for markers in [
            vec![marker(10., "nearest"), marker(14., "far")],
            vec![marker(14., "far"), marker(10., "nearest")],
        ] {
            assert!(
                matches!(hit_markers(&markers, point(px(10.5), px(10.))), Ok(Some(Hit::Event(id))) if id == "nearest")
            );
        }
    }
    #[test]
    fn coincident_points_require_disambiguation_only_when_nearest() {
        let markers = vec![marker(10., "a"), marker(10., "b"), marker(14., "c")];
        assert!(hit_markers(&markers, point(px(10.), px(10.))).is_err());
        assert!(
            matches!(hit_markers(&markers, point(px(14.), px(10.))), Ok(Some(Hit::Event(id))) if id == "c")
        );
    }
    #[test]
    fn sampled_bone_plot_preserves_both_step_edges_and_interior_points() {
        use zipzi_core::document::MotionPoint;
        use zipzi_core::skeleton::{ScalarCurve, ScalarSegment};
        let point = |time, value| MotionPoint { time, value };
        let curve = ScalarCurve {
            initial: point(1., 3.),
            segments: vec![
                ScalarSegment {
                    key_id: "last-step".into(),
                    end: point(2., 7.),
                    stepped: true,
                    spine_bezier: None,
                    interior: vec![],
                },
                ScalarSegment {
                    key_id: "end".into(),
                    end: point(3., 10.),
                    stepped: false,
                    spine_bezier: None,
                    interior: vec![point(2.5, 8.)],
                },
            ]
            .into(),
        };
        assert_eq!(
            bone_curve_points(&curve, 0., 0., 2.75),
            vec![
                point(0., 0.),
                point(1., 0.),
                point(1., 3.),
                point(2., 3.),
                point(2., 7.),
                point(2.5, 8.),
                point(2.75, 9.),
            ]
        );
    }
    #[test]
    fn folded_bone_plot_matches_playback_on_both_sides_of_the_jump() {
        use zipzi_animation::skeletal::{sample_scalar_curve, sample_scalar_edge};
        use zipzi_core::document::MotionPoint;
        use zipzi_core::skeleton::{ScalarCurve, ScalarSegment};
        let point = |time, value| MotionPoint { time, value };
        let curve = ScalarCurve {
            initial: point(1.4, 4.),
            segments: vec![ScalarSegment {
                key_id: "end".into(),
                end: point(1.8, 6.),
                stepped: false,
                spine_bezier: Some([point(2.2, 3.), point(1., 5.)]),
                interior: vec![],
            }]
            .into(),
        };
        let jump = curve.segments[0]
            .samples(curve.initial)
            .nth(2)
            .unwrap()
            .time;
        for (start, end) in [(0., 2.), (1.686, 1.69), (jump, 1.69)] {
            let plot = bone_curve_points(&curve, 0., start.into(), end.into());
            assert!(
                plot.windows(2).any(|p| p[0].time == jump
                    && p[1].time == jump
                    && p[1].value - p[0].value > 1.)
            );
            for time in [1.687, jump.next_down(), jump, jump.next_up(), 1.689] {
                if time < start {
                    continue;
                }
                let drawn = if time == start {
                    plot[0].value
                } else {
                    let edge = plot
                        .windows(2)
                        .find(|p| p[0].time < time && time <= p[1].time)
                        .unwrap();
                    sample_scalar_edge(edge[0], edge[1], time)
                };
                assert!(
                    (drawn - sample_scalar_curve(&curve, time, 0.)).abs() < 1e-5,
                    "{time}: {drawn}"
                );
            }
        }
    }

    #[test]
    fn zoomed_ruler_preserves_subframe_and_subsecond_labels() {
        for seconds in [false, true] {
            let marks = ticks((0., 0.001), 600., 30., seconds);
            let step = marks[1] - marks[0];
            let labels: std::collections::HashSet<_> = marks
                .iter()
                .map(|t| tick_label(*t, step, 30., seconds))
                .collect();
            assert_eq!(labels.len(), marks.len());
        }
    }
}
pub(super) fn time_x(time: f64, range: (f64, f64), width: f32) -> f32 {
    ((time - range.0) / (range.1 - range.0) * width as f64) as f32
}
pub(super) fn x_time(x: f32, range: (f64, f64), width: f32) -> f64 {
    range.0 + x as f64 / width.max(1.) as f64 * (range.1 - range.0)
}
pub(super) fn value_y(value: f64, range: (f64, f64), height: f32, row_height: f32) -> f32 {
    8. * row_height / ROW
        + ((range.1 - value) / (range.1 - range.0) * curve_height(height, row_height) as f64) as f32
}
pub(super) fn y_value(y: f32, range: (f64, f64), height: f32, row_height: f32) -> f64 {
    range.1
        - (y - 8. * row_height / ROW) as f64 / curve_height(height, row_height) as f64
            * (range.1 - range.0)
}
pub(super) fn curve_height(height: f32, row_height: f32) -> f32 {
    // Preserve the normal event lane, but share the limited height in short docks.
    (height - row_height.min(height * 0.2) - 16. * row_height / ROW).max(1.)
}
pub(super) fn track_range(projection: &TimelineProjection, track: &str) -> (f64, f64) {
    let track = &projection.tracks[track];
    projection
        .channel(&track.channel)
        .map_or((0., 1.), channel_range)
}
pub(super) fn display_value(value: f64, normalized: bool, range: (f64, f64)) -> f64 {
    if normalized {
        (value - range.0) / (range.1 - range.0)
    } else {
        value
    }
}
pub(super) fn selected_tracks<'a>(
    projection: &'a TimelineProjection,
    state: &TimelineViewState,
) -> Vec<&'a TimelineTrack> {
    let mut tracks = vec![];
    for row in projection.rows.iter() {
        if state.channels.contains(&row.id) {
            if let Some(id) = &row.track_id {
                if !tracks.iter().any(|track: &&TimelineTrack| track.id == *id) {
                    tracks.push(&projection.tracks[id]);
                }
            }
        }
    }
    tracks
}

fn unanimated_channels<'a>(
    projection: &'a TimelineProjection,
    state: &'a TimelineViewState,
) -> impl Iterator<Item = &'a TimelineChannel> {
    projection
        .rows
        .iter()
        .filter(|row| state.channels.contains(&row.id))
        .filter_map(|row| row.channel.as_ref().and_then(|id| projection.channel(id)))
        .filter(|channel| channel.tracks.is_empty())
}
pub(super) fn channel_range(channel: &TimelineChannel) -> (f64, f64) {
    channel.curve_range.map_or((0., 1.), |(a, b)| {
        if a < b {
            (a as f64, b as f64)
        } else {
            (a as f64 - 0.5, b as f64 + 0.5)
        }
    })
}
impl Timeline {
    pub(super) fn update_range(
        &mut self,
        projection: &TimelineProjection,
        state: &TimelineViewState,
    ) {
        let key = super::axis::RangeKey::new(projection, state);
        if self.range_key.as_ref() == Some(&key) {
            return;
        }
        if self.gesture().is_some() || self.number_edit().is_some() {
            return;
        }
        self.range_key = Some(key);
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for track in selected_tracks(projection, state) {
            if track.curve().is_none() && track.bone_curve().is_none() {
                continue;
            }
            let range = track_range(projection, &track.id);
            for value in [range.0, range.1]
                .into_iter()
                .chain(track.keys.iter().map(|key| key.value as f64))
                .chain(
                    track
                        .bone_handle_range()
                        .into_iter()
                        .flat_map(|(min, max)| [f64::from(min), f64::from(max)]),
                )
                .chain(
                    track
                        .curve()
                        .into_iter()
                        .flat_map(|curve| curve.segments.iter())
                        .flat_map(|segment| match segment {
                            CompiledSegment::Bezier {
                                control1, control2, ..
                            } => vec![control1.value as f64, control2.value as f64],
                            _ => vec![],
                        }),
                )
            {
                let value = display_value(value, state.normalized, range);
                min = min.min(value);
                max = max.max(value);
            }
        }
        for channel in unanimated_channels(projection, state) {
            let scale = channel_range(channel);
            for value in [scale.0, scale.1, f64::from(curve_default(channel))] {
                let value = display_value(value, state.normalized, scale);
                min = min.min(value);
                max = max.max(value);
            }
        }
        if !min.is_finite() {
            min = 0.;
            max = 1.;
        }
        let padding = ((max - min) * 0.1).max(0.01);
        self.value_range = (min - padding, max + padding);
    }
}
fn build_scene(
    key: SceneKey,
    projection: &Arc<TimelineProjection>,
    state: &TimelineViewState,
    rows: &Arc<[TimelineRow]>,
) -> Scene {
    let row_height = key.row_height;
    let width = key.size.width.as_f32();
    let height = key.size.height.as_f32();
    let ticks = if state.mode == TimelineDisplayMode::Curves {
        super::axis::ticks(
            projection,
            state,
            key.range,
            height,
            row_height,
            key.fixed_scale.as_ref(),
        )
    } else {
        vec![]
    };
    let mut scene = Scene {
        key,
        _projection: projection.clone(),
        _rows: rows.clone(),
        strokes: vec![],
        markers: vec![],
        ticks,
    };
    let x = |time| px(time_x(time, state.time_range, width));
    if state.mode == TimelineDisplayMode::Overview {
        let first = (state.scroll / row_height as f64).floor() as usize;
        for (index, row) in rows
            .iter()
            .enumerate()
            .skip(first)
            .take((height / row_height).ceil() as usize + 2)
        {
            let y = px(index as f32 * row_height + row_height / 2. - state.scroll as f32);
            if let Some(track) = row
                .track_id
                .as_ref()
                .and_then(|id| projection.tracks.get(id))
            {
                for key in track.visible_keys(state.time_range.0, state.time_range.1) {
                    scene.markers.push(Marker {
                        position: point(x(key.time), y),
                        hit: Hit::Key(key.reference.clone()),
                    });
                }
            }
            for summary in row.summary.iter() {
                if (state.time_range.0..=state.time_range.1).contains(&summary.time) {
                    scene.markers.push(Marker {
                        position: point(x(summary.time), y),
                        hit: Hit::Summary(summary.keys.clone()),
                    });
                }
            }
            if row.id == TimelineRowId::Events {
                for event in &projection.events {
                    if (state.time_range.0..=state.time_range.1).contains(&f64::from(event.time)) {
                        scene.markers.push(Marker {
                            position: point(x(f64::from(event.time)), y),
                            hit: Hit::Event(event.id.clone()),
                        });
                    }
                }
            }
            if state.time_range.0 == 0.
                && let TimelineRowId::Object(object) = &row.id
                && object.kind == zipzi_editor_core::ObjectKind::ExpressionEntry
            {
                scene.markers.push(Marker {
                    position: point(x(0.), y),
                    hit: Hit::ExpressionEntry(object.clone()),
                });
            }
        }
    } else {
        for track in selected_tracks(projection, state) {
            if track.curve().is_none() && track.bone_curve().is_none() {
                continue;
            }
            let color = channel_color(projection, &track.channel);
            let channel = projection.channel(&track.channel).unwrap();
            let scale = super::axis::scale(channel, scene.key.fixed_scale.as_ref());
            let y = |value: f32| {
                px(value_y(
                    display_value(value as f64, state.normalized, scale),
                    scene.key.range,
                    height,
                    row_height,
                ))
            };
            let position = |time: f64, value: f32| point(x(time), y(value));
            let (start, end) = state.time_range;
            if let Some(curve) = track.bone_curve() {
                let neutral = curve_default(channel);
                let points = bone_curve_points(curve, neutral, start, end)
                    .into_iter()
                    .map(|p| position(f64::from(p.time), p.value))
                    .collect();
                scene.strokes.push(Stroke {
                    points,
                    color,
                    channel: Some(track.channel.clone()),
                    track: Some(track.id.clone()),
                });
            } else if let Some(curve) = track.curve() {
                // Read through the runtime sampler, including its non-monotonic branch.
                // Step segments get explicit vertical edges rather than diagonal approximations.
                let mut points = vec![];
                points.push(position(
                    start,
                    sample_motion_curve(curve, start as f32, projection.restricted_beziers),
                ));
                let first = track
                    .keys
                    .partition_point(|key| key.time <= start)
                    .saturating_sub(1);
                let count = track
                    .keys
                    .partition_point(|key| key.time <= end)
                    .saturating_sub(first)
                    + 1;
                for (segment_index, segment) in
                    curve.segments.iter().enumerate().skip(first).take(count)
                {
                    let a = &track.keys[segment_index];
                    let b = &track.keys[segment_index + 1];
                    if b.time < start || a.time > end {
                        continue;
                    }
                    let left = a.time.max(start);
                    let right = b.time.min(end);
                    let max_edges = ((time_x(right, state.time_range, width)
                        - time_x(left, state.time_range, width))
                    .ceil()
                    .max(1.)) as usize;
                    if let Some(steps) = projection.frame_step_points(
                        track,
                        segment_index,
                        left as f32,
                        right as f32,
                        max_edges,
                    ) {
                        points.extend(
                            steps
                                .into_iter()
                                .map(|p| position(f64::from(p.time), p.value)),
                        );
                        continue;
                    }
                    match segment {
                        CompiledSegment::Stepped { .. } => {
                            points.push(position(left, a.value));
                            points.push(position(right, a.value));
                            if b.time <= end {
                                points.push(position(b.time, b.value));
                            }
                        }
                        CompiledSegment::InverseStepped { .. } => {
                            if a.time >= start {
                                points.push(position(a.time, a.value));
                            }
                            points.push(position(left, b.value));
                            points.push(position(right, b.value));
                        }
                        CompiledSegment::Linear { .. } => {
                            points.push(position(
                                left,
                                sample_motion_curve(
                                    curve,
                                    left as f32,
                                    projection.restricted_beziers,
                                ),
                            ));
                            points.push(position(
                                right,
                                sample_motion_curve(
                                    curve,
                                    right as f32,
                                    projection.restricted_beziers,
                                ),
                            ));
                        }
                        CompiledSegment::Bezier { .. } => {
                            let samples = ((time_x(right, state.time_range, width)
                                - time_x(left, state.time_range, width))
                                / 2.)
                                .ceil()
                                .max(2.) as usize;
                            for i in 0..=samples {
                                let time = left + (right - left) * i as f64 / samples as f64;
                                points.push(position(
                                    time,
                                    sample_motion_curve(
                                        curve,
                                        time as f32,
                                        projection.restricted_beziers,
                                    ),
                                ));
                            }
                        }
                    }
                }
                points.push(position(
                    end,
                    sample_motion_curve(curve, end as f32, projection.restricted_beziers),
                ));
                scene.strokes.push(Stroke {
                    points,
                    color,
                    channel: Some(track.channel.clone()),
                    track: Some(track.id.clone()),
                });
            }
            for key in track.visible_keys(start, end) {
                scene.markers.push(Marker {
                    position: position(key.time, key.value),
                    hit: Hit::Key(key.reference.clone()),
                });
            }
            for pair in track.keys.windows(2) {
                if !state.keys.contains(&pair[0].reference)
                    && !state.keys.contains(&pair[1].reference)
                {
                    continue;
                }
                if let Some(handles) = projection.display_handles(&pair[1].reference) {
                    for (handle, control, anchor) in [
                        (MotionBezierHandle::Control1, handles.control1, &pair[0]),
                        (MotionBezierHandle::Control2, handles.control2, &pair[1]),
                    ] {
                        let point = position(f64::from(control.time), control.value);
                        scene.strokes.push(Stroke {
                            track: None,
                            points: vec![position(anchor.time, anchor.value), point],
                            color,
                            channel: None,
                        });
                        scene.markers.push(Marker {
                            position: point,
                            hit: Hit::Handle {
                                end: pair[1].reference.clone(),
                                handle,
                            },
                        });
                    }
                }
            }
        }
        for channel in unanimated_channels(projection, state) {
            let value = display_value(
                f64::from(curve_default(channel)),
                state.normalized,
                channel_range(channel),
            );
            let y = px(value_y(value, scene.key.range, height, row_height));
            scene.strokes.push(Stroke {
                points: vec![point(px(0.), y), point(px(width), y)],
                color: channel_color(projection, &channel.id),
                channel: Some(channel.id.clone()),
                track: None,
            });
        }
        for event in &projection.events {
            if (state.time_range.0..=state.time_range.1).contains(&f64::from(event.time)) {
                scene.markers.push(Marker {
                    position: point(x(f64::from(event.time)), px(height - row_height / 2.)),
                    hit: Hit::Event(event.id.clone()),
                });
            }
        }
    }
    scene
}

fn curve_default(channel: &TimelineChannel) -> f32 {
    match channel.id {
        TimelineChannelId::Bone { channel, .. } => channel.neutral(),
        _ => channel.default_value,
    }
}

fn bone_curve_points(
    curve: &zipzi_core::skeleton::ScalarCurve,
    neutral: f32,
    start: f64,
    end: f64,
) -> Vec<zipzi_core::document::MotionPoint> {
    use zipzi_core::document::MotionPoint;
    let (start, end) = (start as f32, end as f32);
    let sample = |time| MotionPoint {
        time,
        value: zipzi_animation::skeletal::sample_scalar_curve(curve, time, neutral),
    };
    let mut points = vec![sample(start)];
    if curve.initial.time > start && curve.initial.time <= end {
        points.push(MotionPoint {
            time: curve.initial.time,
            value: neutral,
        });
        points.push(curve.initial);
    }
    let first = curve
        .segments
        .partition_point(|segment| segment.end.time < start);
    let mut left = first
        .checked_sub(1)
        .map_or(curve.initial, |i| curve.segments[i].end);
    for segment in &curve.segments[first..] {
        if left.time > end {
            break;
        }
        if segment.stepped {
            points.push(MotionPoint {
                time: segment.end.time.min(end),
                value: left.value,
            });
        } else {
            let mut previous = left.time;
            let ordered = segment.samples(left).all(|point| {
                let ordered = point.time > previous && point.time < segment.end.time;
                previous = point.time;
                ordered
            });
            if ordered {
                points.extend(
                    segment
                        .samples(left)
                        .filter(|point| (start..=end).contains(&point.time)),
                );
            } else {
                let mut through = left.time.max(start);
                let limit = segment.end.time.min(end);
                let mut previous = left;
                points.push(sample(through));
                // Playback takes the first rising edge that reaches each time.
                // A later edge can resume at the same time with a different value.
                for right in segment.samples(left).chain([segment.end]) {
                    if through >= limit {
                        break;
                    }
                    if right.time > through {
                        let until = right.time.min(limit);
                        for time in [through, until] {
                            points.push(MotionPoint {
                                time,
                                value: zipzi_animation::skeletal::sample_scalar_edge(
                                    previous, right, time,
                                ),
                            });
                        }
                        through = until;
                    }
                    previous = right;
                }
            }
        }
        if segment.end.time <= end {
            points.push(segment.end);
        }
        left = segment.end;
    }
    points.push(sample(end));
    points
}

pub(super) fn channel_color(
    projection: &TimelineProjection,
    channel: &zipzi_editor_core::TimelineChannelId,
) -> Hsla {
    let index = projection
        .channels
        .iter()
        .position(|entry| &entry.id == channel)
        .unwrap_or(0);
    rgb([0x55a9ed, 0xe7a65e, 0x79bb83, 0xc58de7, 0xe77e98, 0x61bfc3][index % 6]).into()
}
pub(super) fn line(
    window: &mut Window,
    a: Point<Pixels>,
    b: Point<Pixels>,
    color: Hsla,
    width: f32,
) {
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(a);
    path.line_to(b);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
pub(super) fn diamond(window: &mut Window, p: Point<Pixels>, r: f32, color: Hsla) {
    let mut path = PathBuilder::fill();
    path.move_to(p + point(px(0.), px(-r)));
    path.line_to(p + point(px(r), px(0.)));
    path.line_to(p + point(px(0.), px(r)));
    path.line_to(p + point(px(-r), px(0.)));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
fn shape_label(
    window: &mut Window,
    font: Font,
    size: Pixels,
    text: String,
    color: Hsla,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.into(), size, &[run], None)
}

fn label(window: &mut Window, cx: &mut App, origin: Point<Pixels>, text: String, color: Hsla) {
    let font = window.text_style().font();
    let shaped = shape_label(
        window,
        font,
        compact::scaled(compact::CAPTION, cx),
        text,
        color,
    );
    let _ = shaped.paint(
        origin,
        compact::scaled(14., cx),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

fn ticks(range: (f64, f64), width: f32, fps: f32, seconds: bool) -> Vec<f64> {
    let raw = (range.1 - range.0) / (width / 70.).max(1.) as f64;
    let units = if seconds { 1. } else { fps as f64 };
    let power = 10f64.powf((raw * units).max(1e-9).log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|n| power * n)
        .find(|step| *step >= raw * units)
        .unwrap()
        / units;
    let start = (range.0 / step).ceil() * step;
    (0..256)
        .map(|i| start + i as f64 * step)
        .take_while(|time| *time <= range.1)
        .collect()
}
fn tick_label(time: f64, step: f64, fps: f32, seconds: bool) -> String {
    let units = if seconds { 1. } else { fps as f64 };
    let precision = (-(step * units).max(1e-9).log10().floor()).clamp(0., 9.) as usize;
    if seconds {
        format!("{time:.precision$}s", precision = precision.max(2))
    } else {
        format!("{:.precision$}", time * units)
    }
}
#[derive(PartialEq)]
struct RulerKey {
    range: (f64, f64),
    width: Pixels,
    fps: f32,
    seconds: bool,
    color: Hsla,
    font: Font,
    size: Pixels,
}

struct RulerScene {
    key: RulerKey,
    marks: Vec<(f32, ShapedLine)>,
}

pub(super) fn paint_ruler(
    cache: &mut SceneCache,
    bounds: Bounds<Pixels>,
    projection: &TimelineProjection,
    state: &TimelineViewState,
    head: f32,
    seconds: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let foreground = cx.theme().muted_foreground;
    let primary = cx.theme().primary;
    let key = RulerKey {
        range: state.time_range,
        width: bounds.size.width,
        fps: projection.fps,
        seconds,
        color: foreground,
        font: window.text_style().font(),
        size: compact::scaled(compact::CAPTION, cx),
    };
    if cache.ruler.as_ref().is_none_or(|ruler| ruler.key != key) {
        let width = key.width.as_f32();
        let times = ticks(key.range, width, key.fps, key.seconds);
        let step = times
            .get(1)
            .zip(times.first())
            .map_or(key.range.1 - key.range.0, |(b, a)| b - a);
        let marks = times
            .into_iter()
            .map(|time| {
                let x = time_x(time, key.range, width);
                let text = tick_label(time, step, key.fps, key.seconds);
                (
                    x,
                    shape_label(window, key.font.clone(), key.size, text, key.color),
                )
            })
            .collect();
        cache.ruler = Some(RulerScene { key, marks });
    }
    let ruler = cache.ruler.as_ref().unwrap();
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for (x, text) in &ruler.marks {
            let x = *x;
            let _ = text.paint(
                bounds.origin + point(px(x + 3.), compact::scaled(9., cx)),
                compact::scaled(14., cx),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            line(
                window,
                bounds.origin + point(px(x), compact::scaled(RULER - 5., cx)),
                bounds.origin + point(px(x), compact::scaled(RULER, cx)),
                foreground,
                1.,
            );
        }
        let x = time_x(head as f64, state.time_range, bounds.size.width.as_f32());
        diamond(
            window,
            bounds.origin + point(px(x), compact::scaled(RULER - 5., cx)),
            4.,
            primary,
        );
    });
}

/// Cached GPUI subtree: playback invalidates the overlay, not these tracks.
pub(super) struct TracksLayer {
    cache: Rc<std::cell::RefCell<SceneCache>>,
    input: Option<LayerInput>,
}
struct LayerInput {
    weak_selection: bool,
    projection: Arc<TimelineProjection>,
    state: TimelineViewState,
    rows: Arc<[TimelineRow]>,
    composed: Arc<[effects::Curve]>,
    range: (f64, f64),
    fixed_scale: Option<super::axis::ScaleOverride>,
    seconds: bool,
    duration: f64,
    hint: String,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    colors: (Hsla, Hsla, Hsla, Hsla, Hsla, bool),
}
impl TracksLayer {
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.input.take().is_some() {
            self.cache.borrow_mut().scene = None;
            cx.notify();
        }
    }
    pub fn new(cache: Rc<std::cell::RefCell<SceneCache>>) -> Self {
        Self { cache, input: None }
    }
    pub fn configure(
        &mut self,
        projection: Arc<TimelineProjection>,
        state: TimelineViewState,
        rows: Arc<[TimelineRow]>,
        composed: Arc<[effects::Curve]>,
        range: (f64, f64),
        fixed_scale: Option<super::axis::ScaleOverride>,
        duration: f64,
        seconds: bool,
        bounds: Rc<Cell<Bounds<Pixels>>>,
        weak_selection: bool,
        cx: &mut Context<Self>,
    ) {
        let theme = cx.theme();
        let colors = (
            theme.background,
            theme.border,
            theme.primary,
            theme.foreground,
            theme.muted_foreground,
            theme.is_dark(),
        );
        let hint = t!("timeline.select_curves");
        let same = self.input.as_ref().is_some_and(|old| {
            (Arc::ptr_eq(&old.projection, &projection)
                || (state.mode == TimelineDisplayMode::Overview
                    && Arc::ptr_eq(&old.projection.rows, &projection.rows)))
                && old.state.time_range == state.time_range
                && old.state.scroll == state.scroll
                && old.state.mode == state.mode
                && old.state.channels == state.channels
                && old.state.curve_focus == state.curve_focus
                && old.state.keys == state.keys
                && old.state.events == state.events
                && old.state.normalized == state.normalized
                && old.weak_selection == weak_selection
                && old.range == range
                && old.fixed_scale == fixed_scale
                && old.duration == duration
                && old.seconds == seconds
                && old.hint == hint.as_ref()
                && old.colors == colors
                && Arc::ptr_eq(&old.rows, &rows)
                && Arc::ptr_eq(&old.composed, &composed)
        });
        if !same {
            self.input = Some(LayerInput {
                weak_selection,
                projection,
                state,
                rows,
                composed,
                range,
                fixed_scale,
                duration,
                seconds,
                hint: hint.into_owned(),
                bounds,
                colors,
            });
            cx.notify();
        }
    }
}
impl Render for TracksLayer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some(input) = &self.input else {
            return div().into_any_element();
        };
        let cache = self.cache.clone();
        let measuring = input.bounds.clone();
        let projection = input.projection.clone();
        let state = input.state.clone();
        let rows = input.rows.clone();
        let composed = input.composed.clone();
        let range = input.range;
        let fixed_scale = input.fixed_scale.clone();
        let duration = input.duration;
        let seconds = input.seconds;
        let weak_selection = input.weak_selection;
        canvas(
            move |bounds, _, _| measuring.set(bounds),
            move |bounds, _, window, cx| {
                paint_scene(
                    &mut cache.borrow_mut(),
                    bounds,
                    &projection,
                    &state,
                    &rows,
                    &composed,
                    range,
                    fixed_scale.clone(),
                    duration,
                    seconds,
                    weak_selection,
                    window,
                    cx,
                );
            },
        )
        .size_full()
        .into_any_element()
    }
}
pub(super) fn paint_head(
    bounds: Bounds<Pixels>,
    range: (f64, f64),
    head: f32,
    marquee: Option<(Point<f32>, Point<f32>)>,
    color: Hsla,
    window: &mut Window,
) {
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let x = time_x(f64::from(head), range, bounds.size.width.as_f32());
        line(
            window,
            bounds.origin + point(px(x), px(0.)),
            bounds.origin + point(px(x), bounds.size.height),
            color,
            1.5,
        );
        if let Some((a, b)) = marquee {
            let min = point(px(a.x.min(b.x)), px(a.y.min(b.y)));
            let max = point(px(a.x.max(b.x)), px(a.y.max(b.y)));
            window.paint_quad(fill(
                Bounds::from_corners(bounds.origin + min, bounds.origin + max),
                color.opacity(0.15),
            ));
        }
    });
}

fn paint_scene(
    cache: &mut SceneCache,
    bounds: Bounds<Pixels>,
    projection: &Arc<TimelineProjection>,
    state: &TimelineViewState,
    rows: &Arc<[TimelineRow]>,
    composed: &[effects::Curve],
    range: (f64, f64),
    fixed_scale: Option<super::axis::ScaleOverride>,
    duration: f64,
    seconds: bool,
    weak_selection: bool,
    window: &mut Window,
    cx: &mut App,
) {
    cache.paints += 1;
    let key = SceneKey {
        projection: if state.mode == TimelineDisplayMode::Overview {
            Arc::as_ptr(&projection.rows) as usize
        } else {
            Arc::as_ptr(projection) as usize
        },
        rows: rows.as_ptr() as usize,
        size: bounds.size,
        time: state.time_range,
        scroll: state.scroll,
        mode: state.mode,
        selection: state.selection_revision(),
        range,
        normalized: state.normalized,
        fixed_scale,
        row_height: ROW * compact::scale(cx),
    };
    if cache.scene.as_ref().is_none_or(|scene| scene.key != key) {
        cache.scene = Some(build_scene(key, projection, state, rows));
        cache.builds += 1;
    }
    let scene = cache.scene.as_ref().unwrap();
    let row_height = scene.key.row_height;
    let theme = cx.theme().clone();
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let width = bounds.size.width.as_f32();
        let height = bounds.size.height.as_f32();
        let end = time_x(duration, state.time_range, width);
        duration::paint_outside(bounds, end, window, cx);
        for tick in ticks(state.time_range, width, projection.fps, seconds) {
            let x = time_x(tick, state.time_range, width);
            line(
                window,
                bounds.origin + point(px(x), px(0.)),
                bounds.origin + point(px(x), px(height)),
                theme.border.opacity(0.45),
                1.,
            );
        }
        if state.mode == TimelineDisplayMode::Overview {
            let first = (state.scroll / row_height as f64).floor() as usize;
            for index in first
                ..rows
                    .len()
                    .min(first + (height / row_height).ceil() as usize + 2)
            {
                let y = index as f32 * row_height - state.scroll as f32;
                if state.channels.contains(&rows[index].id) {
                    window.paint_quad(fill(
                        Bounds::new(
                            bounds.origin + point(px(0.), px(y)),
                            size(bounds.size.width, px(row_height)),
                        ),
                        theme.accent.opacity(0.08),
                    ));
                }
                line(
                    window,
                    bounds.origin + point(px(0.), px(y + row_height)),
                    bounds.origin + point(px(width), px(y + row_height)),
                    theme.border.opacity(0.4),
                    1.,
                );
            }
        } else {
            let channels = super::axis::channels(projection, state);
            let axis_color = super::axis::reference(&channels, state)
                .map(|channel| channel_color(projection, &channel.id));
            for tick in scene.ticks.iter().filter(|_| !scene.strokes.is_empty()) {
                let y = value_y(tick.value, range, height, row_height);
                line(
                    window,
                    bounds.origin + point(px(0.), px(y)),
                    bounds.origin + point(px(width), px(y)),
                    if tick.boundary {
                        axis_color.unwrap_or(theme.primary).opacity(0.4)
                    } else {
                        theme.border.opacity(0.4)
                    },
                    1.,
                );
                if !tick.label.is_empty() {
                    label(
                        window,
                        cx,
                        bounds.origin + point(px(4.), px(y - compact::scaled(14., cx).as_f32())),
                        tick.label.clone(),
                        if tick.boundary {
                            axis_color.unwrap_or(theme.foreground)
                        } else {
                            axis_color.unwrap_or(theme.muted_foreground)
                        },
                    );
                }
            }
            if scene.strokes.is_empty() {
                label(
                    window,
                    cx,
                    bounds.origin + point(px(12.), px(12.)),
                    t!("timeline.select_curves").into_owned(),
                    theme.muted_foreground,
                );
            }
        }
        if (0. ..=width).contains(&end) {
            line(
                window,
                bounds.origin + point(px(end), px(0.)),
                bounds.origin + point(px(end), bounds.size.height),
                theme.muted_foreground,
                1.5,
            );
        }
        for curve in composed {
            let Some(channel) = projection.channel(&curve.channel) else {
                continue;
            };
            let scale = super::axis::scale(channel, scene.key.fixed_scale.as_ref());
            let mut path = PathBuilder::stroke(px(1.5));
            for (index, &(time, value)) in curve.points.iter().enumerate() {
                let x = time_x(f64::from(time), state.time_range, width);
                let value = display_value(f64::from(value), state.normalized, scale);
                let y = value_y(value, range, height, row_height);
                let point = bounds.origin + point(px(x), px(y));
                if index == 0 {
                    path.move_to(point);
                } else {
                    path.line_to(point);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, theme.muted_foreground.opacity(0.72));
            }
        }
        for stroke in &scene.strokes {
            let mut path = PathBuilder::stroke(px(1.5));
            if let Some(first) = stroke.points.first() {
                path.move_to(bounds.origin + *first);
                for point in &stroke.points[1..] {
                    path.line_to(bounds.origin + *point);
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, stroke.color);
                }
            }
        }
        for marker in &scene.markers {
            let selected = match &marker.hit {
                Hit::Curve(..) | Hit::ExpressionEntry(_) => false,
                Hit::Key(key) => state.keys.contains(key),
                Hit::Event(id) => state.events.contains(id),
                Hit::Handle { .. } => true,
                Hit::Summary(keys) => keys.iter().all(|key| state.keys.contains(key)),
            };
            let color = if selected && weak_selection {
                theme.primary.opacity(0.48)
            } else if selected {
                theme.primary
            } else {
                theme.muted_foreground
            };
            if matches!(marker.hit, Hit::Handle { .. }) {
                window.paint_quad(
                    fill(
                        Bounds::new(
                            bounds.origin + marker.position - point(px(3.5), px(3.5)),
                            size(px(7.), px(7.)),
                        ),
                        color,
                    )
                    .corner_radii(px(3.5)),
                );
                window.paint_quad(
                    fill(
                        Bounds::new(
                            bounds.origin + marker.position - point(px(2.), px(2.)),
                            size(px(4.), px(4.)),
                        ),
                        theme.background,
                    )
                    .corner_radii(px(2.)),
                );
            } else {
                diamond(
                    window,
                    bounds.origin + marker.position,
                    4.5 * compact::scale(cx),
                    color,
                );
            }
        }
    });
}
