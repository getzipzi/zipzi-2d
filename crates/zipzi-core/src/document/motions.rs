use crate::document::{EditorState, MotionCurve, MotionKey, MotionSegment, MotionTrackView};
use crate::types::Status;
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};
pub use zipzi_contract::document::MotionTrack;
use zipzi_contract::document::NumericBinding;

/// Cubism rounds the declared duration separately from its curve timestamps.
pub fn maximum_motion_curve_end_time(duration: f32, fps: f32) -> f32 {
    duration + (0.5 / fps).max(0.0001)
}

/// Transformed keys must still describe an interval in the stored f32 time domain.
pub fn validate_motion_interval_times(start: f32, end: f32) -> Result<(), Status> {
    if !start.is_finite() || !end.is_finite() {
        return Err(Status::error(
            "INVALID_MOTION_POINT",
            "Transformed key time must be finite",
        ));
    }
    if start >= end {
        return Err(Status::error(
            "MOTION_KEY_COLLISION",
            "Key times must be strictly increasing",
        ));
    }
    Ok(())
}

/// Slot and constraint writes also require the target itself to be unlocked.
pub fn motion_target_lock<'a>(state: &EditorState, track: MotionTrackView<'a>) -> Option<&'a str> {
    let target = match track {
        MotionTrackView::Numeric(NumericBinding::Rig(t))
            if !matches!(t.channel, crate::skeleton::Channel::Bone(_)) =>
        {
            &t.target
        }
        MotionTrackView::Attachment(t) => &t.slot,
        MotionTrackView::PhysicsReset(id, _) => id,
        _ => return None,
    };
    state.get(target).locked.then_some(target)
}

/// Resolve the lock that prevents editing a particular outgoing interval.
pub fn motion_interval_lock<'a>(
    state: &EditorState,
    clip: &'a str,
    track: &'a str,
    start: &'a str,
    end: &'a str,
) -> Option<&'a str> {
    [clip, track, start, end]
        .into_iter()
        .find(|id| state.get(id).locked)
}

pub trait MotionTrackEditing {
    fn retain_keys(&mut self, retain: impl Fn(&str) -> bool, restricted: bool) -> bool;
}
impl MotionTrackEditing for MotionTrack {
    /// Retain stable keys using final surviving neighbours. Returns false when
    /// no keys remain, so the owning clip can retire the whole track.
    fn retain_keys(&mut self, retain: impl Fn(&str) -> bool, restricted: bool) -> bool {
        let original = self.clone();
        let all: Vec<_> = original.keys().collect();
        let survivors: Vec<_> = all
            .iter()
            .enumerate()
            .filter_map(|(i, k)| retain(&k.id).then_some(i))
            .collect();
        let Some(&first) = survivors.first() else {
            return false;
        };
        self.initial = all[first].clone();
        let mut segments = Vec::with_capacity(survivors.len() - 1);
        for pair in survivors.windows(2) {
            let [left, right] = [pair[0], pair[1]];
            if right == left + 1 {
                segments.push(original.segments[left].clone());
                continue;
            }
            // The outgoing settings belong to the left survivor. A deleted
            // interior key must not select a different mode or frame count.
            let mut merged = original.segments[left].clone();
            merged.end = all[right].clone();
            if let MotionCurve::Bezier {
                control1,
                control2,
                preset,
            } = &mut merged.curve
            {
                *preset = None;
                if let MotionCurve::Bezier { control2: last, .. } =
                    &original.segments[right - 1].curve
                {
                    *control2 = *last;
                } else {
                    control2.time += all[right].time - all[left + 1].time;
                    control2.value += all[right].value - all[left + 1].value;
                }
                if restricted {
                    let width = f64::from(all[right].time) - f64::from(all[left].time);
                    control1.time = (f64::from(all[left].time) + width / 3.) as f32;
                    control2.time = (f64::from(all[right].time) - width / 3.) as f32;
                } else {
                    control1.time = control1.time.clamp(all[left].time, all[right].time);
                    control2.time = control2.time.clamp(all[left].time, all[right].time);
                }
            }
            segments.push(merged);
        }
        self.segments = std::sync::Arc::new(segments);
        true
    }
}

pub use zipzi_contract::document::{MotionClipView, MotionSourceRange};
pub trait MotionClipEditing {
    fn preserve_source_key_range(&mut self);
}
impl MotionClipEditing for MotionClipView {
    fn preserve_source_key_range(&mut self) {
        let range = self.source_key_range();
        let start = self
            .tracks
            .iter()
            .map(|track| track.initial.time)
            .fold(range.map_or(0., |range| range.start), f32::min);
        let end = self
            .tracks
            .iter()
            .map(|track| {
                track
                    .segments
                    .last()
                    .map_or(track.initial.time, |segment| segment.end().time)
            })
            .fold(range.map_or(self.duration, |range| range.end), f32::max);
        if start < 0. || end > self.duration {
            self.set_source_key_range(MotionSourceRange { start, end });
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum MotionDisabledReason {
    NeedsConfiguration,
    UnresolvedTarget,
    UnsupportedModelChannel,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DisabledMotionTrack {
    pub track_id: String,
    pub authored_slot: usize,
    pub reason: MotionDisabledReason,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MotionProjection {
    pub clip_id: String,
    pub runtime_to_authored: Vec<usize>,
    pub authored_to_runtime: Vec<Option<usize>>,
    pub disabled: Vec<DisabledMotionTrack>,
}

/// Keep untouched neighbouring segments and copied internal segments. New paste
/// boundaries are linear; a paste does not claim to preserve the destination curve.
pub fn rebuild_key_connections(
    track: &mut MotionTrack,
    keys: Vec<MotionKey>,
    internal: &BTreeMap<(String, String), MotionSegment>,
) -> Result<(), Status> {
    rebuild_curve_connections(&mut track.initial, &mut track.segments, keys, internal)
}

/// Keep authored interpolation only for unchanged neighbours and for pairs
/// transferred together. Mapping curves and registered tracks share this rule.
pub fn rebuild_curve_connections(
    initial: &mut MotionKey,
    original: &mut Arc<Vec<MotionSegment>>,
    keys: Vec<MotionKey>,
    internal: &BTreeMap<(String, String), MotionSegment>,
) -> Result<(), Status> {
    if keys.is_empty() {
        return Err(Status::error(
            "INVALID_SELECTION",
            "Expected at least one key",
        ));
    }
    for pair in keys.windows(2) {
        validate_motion_interval_times(pair[0].time, pair[1].time)?;
    }
    let old: Vec<_> = std::iter::once(&*initial)
        .chain(original.iter().map(|s| &s.end))
        .collect();
    let connections: BTreeMap<_, _> = original
        .iter()
        .enumerate()
        .map(|(i, s)| ((old[i].id.clone(), old[i + 1].id.clone()), (old[i], s)))
        .collect();
    let segments = keys
        .windows(2)
        .map(|p| {
            let pair = (p[0].id.clone(), p[1].id.clone());
            internal
                .get(&pair)
                .or_else(|| {
                    connections.get(&pair).and_then(|(start, segment)| {
                        (*start == &p[0] && segment.end() == &p[1]).then_some(*segment)
                    })
                })
                .cloned()
                .unwrap_or_else(|| MotionSegment::new(p[1].clone(), MotionCurve::Linear {}))
        })
        .collect();
    *initial = keys[0].clone();
    *original = Arc::new(segments);
    Ok(())
}
