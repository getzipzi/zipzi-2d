use super::*;
use zipzi_contract::document::NumericBinding;
use zipzi_contract::{document::MotionTrackView, kernel_wire::MotionIntervalAction};
use zipzi_core::{
    document::{motion_interval_lock, EditorState},
    skeleton::{BoundChannel, Channel},
    state::DocumentState,
};

/// Supported edits depend on the operation and the current interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionIntervalCapabilities {
    ReadOnly,
    Stepped,
    LinearStepped,
    ManualBezier,
    Curve,
}

impl MotionIntervalCapabilities {
    pub fn scalar(
        channel: Channel,
        start: MotionPoint,
        segment: &zipzi_contract::document::MotionSegment,
    ) -> Self {
        match channel {
            Channel::Bone(_) if start.time >= segment.end.time => Self::ReadOnly,
            channel if channel.is_discrete() => Self::Stepped,
            Channel::Bone(_) if segment.handles().is_some() => Self::ManualBezier,
            Channel::Bone(_)
                if (segment.stepped() || segment.interior().is_empty())
                    && straight_bezier_preserves_values(start, segment.end.point()) =>
            {
                Self::ManualBezier
            }
            Channel::Bone(_) | Channel::Constraint(_) => Self::LinearStepped,
            _ => Self::ReadOnly,
        }
    }

    pub fn supports_interpolation(self, kind: MotionInterpolation) -> bool {
        use MotionInterpolation as I;
        match self {
            Self::ReadOnly => false,
            Self::Stepped => kind == I::Stepped,
            Self::LinearStepped => matches!(kind, I::Linear | I::Stepped),
            Self::ManualBezier => matches!(kind, I::Linear | I::Stepped | I::Bezier),
            Self::Curve => true,
        }
    }

    pub fn intersection(self, other: Self) -> Self {
        use MotionIntervalCapabilities::*;
        match (self, other) {
            (ReadOnly, _) | (_, ReadOnly) => ReadOnly,
            (Stepped, _) | (_, Stepped) => Stepped,
            (LinearStepped, _) | (_, LinearStepped) => LinearStepped,
            (ManualBezier, _) | (_, ManualBezier) => ManualBezier,
            (Curve, Curve) => Curve,
        }
    }

    pub fn supports_easing_preset(self) -> bool {
        matches!(self, Self::Curve | Self::ManualBezier)
    }

    pub fn supports_frame_step(self) -> bool {
        self == Self::Curve
    }

    pub fn supports_handle_tools(self) -> bool {
        self == Self::Curve
    }
}

pub(super) fn straight_controls(start: MotionPoint, end: MotionPoint) -> [MotionPoint; 2] {
    let mut first = lerp(start, end, 1. / 3.);
    let mut second = lerp(start, end, 2. / 3.);
    // Use the same rounding as restricted playback and vertical handle edits.
    (first.time, second.time) = thirds(start.time, end.time);
    [first, second]
}

fn straight_bezier_preserves_values(start: MotionPoint, end: MotionPoint) -> bool {
    if start.value == end.value {
        return true;
    }
    if !(end.value - start.value).is_finite() {
        return false;
    }
    let controls = straight_controls(start, end);
    let values = [start.value, controls[0].value, controls[1].value, end.value].map(f64::from);
    let value_span = values[3] - values[0];
    let time_span = f64::from(end.time) - f64::from(start.time);
    // Subtract the target line from the cubic. Its residual is a
    // Bernstein polynomial bounded by the residuals at its controls.
    let roundoff =
        f64::from(f32::EPSILON) * (8. * value_span.abs() + values[0].abs().max(values[3].abs()));
    let tolerance = bezier_value_tolerance(values) - roundoff;
    controls.into_iter().all(|point| {
        let fraction = (f64::from(point.time) - f64::from(start.time)) / time_span;
        let linear = values[0] + value_span * fraction;
        (f64::from(point.value) - linear).abs() <= tolerance
    })
}

pub fn bezier_time_editable(start: f32, segment: &zipzi_contract::document::MotionSegment) -> bool {
    segment.handles().is_some_and(|[first, second]| {
        motion_bezier_time_is_monotonic(start, first.time, second.time, segment.end.time)
    })
}

pub(super) fn scalar_interpolation(action: MotionIntervalAction) -> Option<MotionInterpolation> {
    match action {
        MotionIntervalAction::Interpolation { kind } => Some(kind),
        MotionIntervalAction::EasingPreset { .. } => Some(MotionInterpolation::Bezier),
        MotionIntervalAction::FrameStep { .. } => None,
    }
}

pub(super) fn scalar_interval_edit(
    editor: &EditorState,
    clip: &str,
    track: &BoundChannel,
    index: usize,
    interpolation: Option<MotionInterpolation>,
) -> Result<(), Status> {
    let (start_id, start) = track.keys().nth(index).unwrap();
    let segment = &track.curve.segments[index];
    if let Some(id) = zipzi_core::document::motion_target_lock(
        editor,
        MotionTrackView::Numeric(NumericBinding::Rig(track)),
    ) {
        return Err(error("OBJECT_LOCKED", id));
    }
    if let Some(reason) = motion_interval_locked(editor, clip, &track.id, start_id, &segment.end.id)
    {
        return Err(reason);
    }
    check_scalar_interpolation(track, start_id, start, segment, interpolation)
}

pub(super) fn check_scalar_interpolation(
    track: &BoundChannel,
    start_id: &str,
    start: MotionPoint,
    segment: &zipzi_contract::document::MotionSegment,
    interpolation: Option<MotionInterpolation>,
) -> Result<(), Status> {
    if !matches!(track.channel, Channel::Bone(_) | Channel::Constraint(_)) {
        return Err(error("READ_ONLY_MOTION_TRACK", &track.id));
    }
    let capabilities = MotionIntervalCapabilities::scalar(track.channel, start, segment);
    if capabilities == MotionIntervalCapabilities::ReadOnly {
        return Err(error("ZERO_DURATION_MOTION_INTERVAL", start_id));
    }
    if !interpolation.is_some_and(|kind| capabilities.supports_interpolation(kind)) {
        if matches!(track.channel,Channel::Bone(c) if c.discrete()) {
            return Err(error("INVALID_REFLECTION_KEYS", &track.id));
        }
        if interpolation == Some(MotionInterpolation::Bezier)
            && matches!(track.channel, Channel::Bone(_))
            && (segment.stepped() || segment.interior().is_empty())
        {
            return Err(error(
                "MOTION_BEZIER_CONVERSION_PRECISION",
                "Rounded controls cannot preserve a straight transition over this interval",
            ));
        }
        return Err(error("UNSUPPORTED_BONE_INTERPOLATION", &track.id));
    }
    Ok(())
}

pub fn motion_interval_locked(
    editor: &EditorState,
    clip: &str,
    track: &str,
    start: &str,
    end: &str,
) -> Option<Status> {
    motion_interval_lock(editor, clip, track, start, end).map(|id| error("OBJECT_LOCKED", id))
}

pub use zipzi_contract::authoring::reports::{MotionIntervalReport, MotionIntervalRow};
pub fn motion_intervals(
    doc: &DocumentState,
    clip_id: &str,
    keys: &[MotionKeyRef],
    action: MotionIntervalAction,
) -> Result<MotionIntervalReport, Status> {
    if keys.len() > 256 {
        return Err(error(
            "RESOURCE_LIMIT",
            "Select at most 256 interval starts",
        ));
    }
    let clip = doc
        .motion(clip_id)
        .ok_or_else(|| error("MISSING_MOTION", clip_id))?;
    let mut needs: HashMap<&str, HashSet<&str>> = HashMap::new();
    for key in keys {
        needs.entry(&key.track_id).or_default().insert(&key.key_id);
    }
    let mut ends = HashMap::new();
    let mut tracks = HashMap::new();
    for track in clip.all_tracks() {
        let Some(selected) = needs.get(track.id()) else {
            continue;
        };
        tracks.insert(track.id(), track);
        let mut iter = track.keys().enumerate().peekable();
        while let Some((index, key)) = iter.next() {
            if selected.contains(key.id) {
                ends.insert(
                    (track.id(), key.id),
                    iter.peek().map(|(_, k)| (index, k.id)),
                );
            }
        }
    }
    let mut intervals = Vec::new();
    for key in keys {
        let pair = (key.track_id.as_str(), key.key_id.as_str());
        let end = ends.get(&pair).copied().flatten().map(|(_, end)| end);
        let reason = match (tracks.get(pair.0), ends.get(&pair)) {
            (None, _) => Some(error("MISSING_MOTION_TRACK", pair.0)),
            (_, None) => Some(error("MISSING_MOTION_KEY", pair.1)),
            (_, Some(None)) => Some(error("NO_OUTGOING_INTERVAL", pair.1)),
            (Some(track), Some(Some((index, end)))) => {
                let lock =
                    || motion_interval_locked(doc.editor_state(), clip_id, pair.0, pair.1, end);
                match track {
                    MotionTrackView::Numeric(NumericBinding::Motion(t)) => {
                        editable(t).err().or_else(lock)
                    }
                    MotionTrackView::Numeric(NumericBinding::Rig(t)) => scalar_interval_edit(
                        doc.editor_state(),
                        clip_id,
                        t,
                        *index,
                        scalar_interpolation(action),
                    )
                    .err(),
                    _ => Some(error("READ_ONLY_MOTION_TRACK", pair.0)),
                }
            }
        };
        intervals.push(MotionIntervalRow {
            key: key.clone(),
            end: end.map(str::to_owned),
            error: reason,
        });
    }
    let doc = doc.builder();
    let batch_error = CurveWorkspace::new(&doc, clip.clone())
        .and_then(|mut workspace| match action {
            MotionIntervalAction::Interpolation { kind } => {
                workspace.set_interpolation(&doc, keys, kind)
            }
            MotionIntervalAction::EasingPreset { preset } => {
                workspace.set_easing_preset(&doc, keys, preset)
            }
            MotionIntervalAction::FrameStep { frame_step } => {
                workspace.set_frame_step(&doc, keys, frame_step)
            }
        })
        .err();
    Ok(MotionIntervalReport {
        intervals,
        batch_error,
    })
}
