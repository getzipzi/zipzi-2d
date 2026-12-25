//! Value-only curve algorithms. Commands install the resulting clip through Builder.
//! No source registry, Session, history or publication state is retained here.
mod admission;
pub(crate) use admission::check_track_content;
mod intervals;
mod mesh_deform;
mod paste;
pub use intervals::*;
mod retiming;
mod skeletal;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use zipzi_core::document::MotionCurve;
use zipzi_core::document::MotionTrackEditing;

use zipzi_animation::{
    motion_bezier_time_is_monotonic, sample_motion_curve_base, CompiledCurve, CompiledSegment,
};
use zipzi_core::curve::editing::{bezier_value_tolerance, is_monotonic, lerp, split, thirds};
use zipzi_core::document::{
    supported_model_motion_channel, MotionClipView, MotionKey, MotionPoint, MotionSegment,
    MotionTrack, MotionTrackTarget,
};
use zipzi_core::state::DocumentBuilder;

use crate::Status;
#[cfg(test)]
use zipzi_animation::sample_motion_curve;
use zipzi_contract::kernel_wire::MotionIntervalAction;
use zipzi_contract::motion_curve::{MotionEasingPreset, MotionFrameStep};

pub use zipzi_contract::kernel_commands::{
    MotionBezierHandle, MotionCurveEdit, MotionInterpolation, MotionKeyMove, MotionKeyRef,
    MotionRetimeFixedEnd,
};

/// One independently owned clip, suitable for immutable preview snapshots.
/// Rebuild from the gesture's original clip for each total displacement. UUIDs
/// come from the caller, so a gesture can reuse its insertion IDs across updates.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CurveWorkspace {
    clip: MotionClipView,
    batching: bool,
}

fn error(code: &str, message: impl AsRef<str>) -> Status {
    Status::error(code, message.as_ref())
}

fn collision(track_id: &str, first: &str, second: &str) -> Status {
    error(
        "MOTION_KEY_COLLISION",
        format!("{track_id}: key times for {first} and {second} must stay strictly increasing"),
    )
}

fn validate(document: &DocumentBuilder, clip: &MotionClipView) -> Result<(), Status> {
    let status = document.validate_motion(clip);
    if status.is_ok() {
        Ok(())
    } else {
        Err(status)
    }
}

fn editable(track: &MotionTrack) -> Result<(), Status> {
    match &track.target {
        MotionTrackTarget::Property { key } if key.motion_contribution().is_some() => Ok(()),
        MotionTrackTarget::Model { runtime_id } if supported_model_motion_channel(runtime_id) => {
            Ok(())
        }
        _ => Err(error("READ_ONLY_MOTION_TRACK", &track.id)),
    }
}

fn track_mut<'a>(clip: &'a mut MotionClipView, id: &str) -> Result<&'a mut MotionTrack, Status> {
    let track = clip
        .tracks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| error("MISSING_MOTION_TRACK", id))?;
    editable(track)?;
    Ok(track)
}

fn key_index(track: &MotionTrack, id: &str) -> Result<usize, Status> {
    track
        .keys()
        .position(|k| k.id == id)
        .ok_or_else(|| error("MISSING_MOTION_KEY", id))
}

pub(crate) fn time_in_clip(clip: &MotionClipView, time: f32) -> Result<(), Status> {
    key_time_in_range(time, clip.duration)
}

pub(crate) fn frame_to_key_time(clip: &MotionClipView, frame: f32) -> Result<f32, Status> {
    let last = clip.duration * clip.fps;
    key_time_in_range(frame, last)?;
    // The rounded last frame need not divide back to the stored duration.
    Ok(if frame == last && frame != 0. {
        clip.duration
    } else {
        frame / clip.fps
    })
}

fn key_time_in_range(value: f32, end: f32) -> Result<(), Status> {
    if value.is_finite() && (0.0..=end).contains(&value) {
        Ok(())
    } else {
        Err(error(
            "INVALID_MOTION_KEY_TIME",
            "Edited keys must be in [0, duration]",
        ))
    }
}

fn motion_mix(document: &DocumentBuilder, clip: &MotionClipView) -> zipzi_core::function::MixMode {
    document.function_mix_or_default(zipzi_core::state::PropertyHost::Motion(&clip.id))
}

fn value_in_track(
    document: &DocumentBuilder,
    mix: zipzi_core::function::MixMode,
    track: &MotionTrack,
    value: f32,
) -> Result<(), Status> {
    let (min, max) = match &track.target {
        MotionTrackTarget::Property {
            key:
                zipzi_core::function::PropertyKey::Parameter {
                    parameter: parameter_id,
                },
        } => {
            let parameter = document
                .parameter(parameter_id)
                .ok_or_else(|| error("MISSING_PARAMETER", parameter_id))?;
            mix.parameter_domain(
                parameter.minimum,
                parameter.maximum,
                parameter.default_value,
            )
            .0
        }
        MotionTrackTarget::Property { key } => match key.motion_contribution() {
            Some(zipzi_core::function::Contribution::Offset) => (-f32::MAX, f32::MAX),
            Some(zipzi_core::function::Contribution::Factor) => (0., f32::MAX),
            Some(zipzi_core::function::Contribution::Selection) if !matches!(value, 0. | 1.) => {
                return Err(error("INVALID_REFLECTION_KEYS", &track.id))
            }
            _ => (0., 1.),
        },
        _ => (0.0, 1.0),
    };
    if value.is_finite() && value >= min && value <= max {
        Ok(())
    } else {
        Err(error(
            "MOTION_VALUE_OUT_OF_RANGE",
            format!("{}: {value} outside [{min}, {max}]", track.id),
        ))
    }
}

fn constrain_handles(
    start: f32,
    end: f32,
    first: &mut MotionPoint,
    second: &mut MotionPoint,
    restricted: bool,
) {
    if restricted {
        (first.time, second.time) = thirds(start, end);
    } else {
        first.time = first.time.clamp(start, end);
        second.time = second.time.clamp(start, end);
    }
}

/// Route bone and ordinary keys together so a mixed edit remains atomic.
fn edit_scalar_targets(
    document: &DocumentBuilder,
    clip: &mut MotionClipView,
    keys: &[MotionKeyRef],
    action: MotionIntervalAction,
) -> Result<Vec<(usize, usize)>, Status> {
    let (ordinary, skeletal): (Vec<_>, Vec<_>) = keys
        .iter()
        .cloned()
        .partition(|key| clip.tracks.iter().any(|track| track.id == key.track_id));
    let targets = outgoing_targets(document, clip, &ordinary)?;
    if !skeletal.is_empty() {
        skeletal::set_scalar_intervals(document, clip, &skeletal, action)?;
    }
    Ok(targets)
}

fn outgoing_targets(
    document: &DocumentBuilder,
    clip: &MotionClipView,
    keys: &[MotionKeyRef],
) -> Result<Vec<(usize, usize)>, Status> {
    let tracks: HashMap<_, _> = clip
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.as_str(), i))
        .collect();
    let mut indices = HashMap::new();
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for key in keys {
        let Some(&track_index) = tracks.get(key.track_id.as_str()) else {
            let track = clip
                .skeletal
                .as_ref()
                .and_then(|motion| {
                    motion
                        .channels
                        .scalars
                        .iter()
                        .find(|track| track.id == key.track_id)
                })
                .ok_or_else(|| error("MISSING_MOTION_TRACK", &key.track_id))?;
            let index = track
                .keys()
                .position(|(id, _)| id == key.key_id)
                .ok_or_else(|| error("MISSING_MOTION_KEY", &key.key_id))?;
            if index < track.curve.segments.len() {
                scalar_interval_edit(document.editor_state(), &clip.id, track, index, None)?;
            }
            continue;
        };
        let track = &clip.tracks[track_index];
        let keys = indices.entry(track_index).or_insert_with(|| {
            track
                .keys()
                .enumerate()
                .map(|(i, k)| (k.id.as_str(), i))
                .collect::<HashMap<_, _>>()
        });
        let index = *keys
            .get(key.key_id.as_str())
            .ok_or_else(|| error("MISSING_MOTION_KEY", &key.key_id))?;
        if index < track.segments.len() && seen.insert((track_index, index)) {
            editable(track)?;
            if let Some(reason) = motion_interval_locked(
                document.editor_state(),
                &clip.id,
                &track.id,
                &key.key_id,
                &track.segments[index].end.id,
            ) {
                return Err(reason);
            }
            targets.push((track_index, index));
        }
    }
    Ok(targets)
}

/// In normalized time the cubic differs from u by at most the largest
/// control-time rounding error (convex hull property). Multiplying by a
/// bound on |dy/du| bounds the change at every inverse-time sample.
fn check_unrestricted_precision(
    start: MotionPoint,
    first: MotionPoint,
    second: MotionPoint,
    end: MotionPoint,
) -> Result<(), Status> {
    if start.time.next_up() >= end.time {
        return Ok(());
    }
    let span = f64::from(end.time) - f64::from(start.time);
    let normalized = |time: f32| (f64::from(time) - f64::from(start.time)) / span;
    let time_error = (normalized(first.time) - 1. / 3.)
        .abs()
        .max((normalized(second.time) - 2. / 3.).abs());
    let values = [start.value, first.value, second.value, end.value].map(f64::from);
    let derivative_bound = 3.
        * values
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0., f64::max);
    let tolerance = bezier_value_tolerance(values);
    if derivative_bound * time_error <= tolerance {
        return Ok(());
    }
    // A third rounded by more than the normalized tolerance means the interval
    // spans few f32 ticks relative to its origin. Check its actual samples:
    // even rounded, coincident controls can preserve every representable time.
    let segment = CompiledSegment::Bezier {
        control1: first,
        control2: second,
        end,
    };
    let mut time = start.time.next_up();
    while time < end.time {
        let restricted = zipzi_animation::sample_motion_segment(start, &segment, time, true);
        let unrestricted = zipzi_animation::sample_motion_segment(start, &segment, time, false);
        if (f64::from(restricted) - f64::from(unrestricted)).abs() > tolerance {
            return Err(error("MOTION_BEZIER_CONVERSION_PRECISION",
                "The stored control times cannot preserve this restricted Bezier within numerical tolerance"));
        }
        time = time.next_up();
    }
    Ok(())
}

fn unrestrict_beziers(
    clip: &mut MotionClipView,
    document: &DocumentBuilder,
    targets: &[(usize, usize)],
) -> Result<(), Status> {
    let replaced: HashSet<_> = targets.iter().copied().collect();
    for (track_index, track) in clip.tracks.iter_mut().enumerate() {
        if !track.segments.iter().any(|s| {
            matches!(
                s.curve,
                MotionCurve::Bezier { .. } | MotionCurve::AutoSmooth {}
            )
        }) {
            continue;
        }
        let compiled = CompiledCurve::from_track(track, clip.fps);
        for (index, base) in compiled.segments.iter().enumerate() {
            let CompiledSegment::Bezier {
                control1: mut first,
                control2: mut second,
                end,
            } = *base
            else {
                continue;
            };
            if replaced.contains(&(track_index, index)) {
                continue;
            }
            let start = index
                .checked_sub(1)
                .map_or(&track.initial, |i| &track.segments[i].end);
            let segment = &track.segments[index];
            if matches!(segment.curve, MotionCurve::Bezier { .. }) {
                if let Some(id) = zipzi_core::document::motion_interval_lock(
                    document.editor_state(),
                    &clip.id,
                    &track.id,
                    &start.id,
                    &segment.end.id,
                ) {
                    return Err(error("OBJECT_LOCKED", id));
                }
            }
            // A validated compatible preset already stores its rounded thirds.
            // Keep its exact controls and provenance through the mode change.
            let custom = matches!(segment.curve, MotionCurve::Bezier { preset: None, .. });
            if custom {
                (first.time, second.time) = thirds(start.time, segment.end.time);
            }
            check_unrestricted_precision(start.point(), first, second, end)?;
            if custom {
                Arc::make_mut(&mut track.segments)[index].curve = MotionCurve::Bezier {
                    control1: first,
                    control2: second,
                    preset: None,
                };
            }
        }
    }
    // Removing the time restriction affects native rig cubics in this
    // clip too. Imported uniform curves retain their original time controls.
    if let Some(rig) = &mut clip.skeletal {
        for track in &mut Arc::make_mut(&mut rig.channels).scalars {
            let mut start = track.curve.initial;
            let mut start_id = &track.initial_key_id;
            let mut changes = Vec::new();
            for (i, seg) in track.curve.segments.iter().enumerate() {
                if let MotionCurve::Bezier {
                    mut control1,
                    mut control2,
                    ..
                } = seg.curve
                {
                    (control1.time, control2.time) = thirds(start.time, seg.end.time);
                    check_unrestricted_precision(start, control1, control2, seg.end.point())?;
                    if seg.handles() != Some([control1, control2]) {
                        if let Some(reason) = motion_interval_locked(
                            document.editor_state(),
                            &clip.id,
                            &track.id,
                            start_id,
                            &seg.end.id,
                        ) {
                            return Err(reason);
                        }
                        changes.push((
                            i,
                            MotionCurve::Bezier {
                                control1,
                                control2,
                                preset: None,
                            },
                        ));
                    }
                }
                start = seg.end.point();
                start_id = &seg.end.id;
            }
            for (i, curve) in changes {
                Arc::make_mut(&mut track.curve.segments)[i].curve = curve;
            }
        }
    }
    clip.restricted_beziers = false;
    Ok(())
}

impl CurveWorkspace {
    pub fn new(document: &DocumentBuilder, clip: MotionClipView) -> Result<Self, Status> {
        let original = document
            .motion(&clip.id)
            .ok_or_else(|| error("MISSING_MOTION", &clip.id))?;
        if original.has_extensions() || clip.has_extensions() {
            return Err(error(
                "OPAQUE_EDIT_REQUIRES_IMPORT",
                "Reimport motion3 to edit unknown fields",
            ));
        }
        validate(document, &clip)?;
        Ok(Self {
            clip,
            batching: false,
        })
    }

    #[cfg(test)]
    pub fn clip(&self) -> &MotionClipView {
        &self.clip
    }
    pub fn into_clip(self) -> MotionClipView {
        self.clip
    }

    pub(crate) fn validate_clip(&mut self, document: &DocumentBuilder) -> Result<(), Status> {
        self.clip.sync_track_order();
        validate(document, &self.clip)
    }

    // The caller discards the entire candidate on any error.
    pub(crate) fn begin_batch(&mut self) {
        self.batching = true;
    }

    fn apply(
        &mut self,
        document: &DocumentBuilder,
        change: impl FnOnce(&mut MotionClipView) -> Result<(), Status>,
    ) -> Result<(), Status> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("sdk.motion_candidate_apply");
        if self.batching {
            return change(&mut self.clip);
        }
        let mut clip = self.clip.clone();
        change(&mut clip)?;
        clip.sync_track_order();
        validate(document, &clip)?;
        self.clip = clip;
        Ok(())
    }

    /// Apply every absolute key position simultaneously, then validate once.
    /// Does not reorder, merge, overwrite or quantize keys. Adjacent Bezier
    /// controls follow their owning endpoints; unchanged segments stay shared.
    pub fn move_keys(
        &mut self,
        document: &DocumentBuilder,
        moves: &[MotionKeyMove],
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            Self::move_keys_in_clip(document, clip, moves)
        })
    }

    fn move_keys_in_clip(
        document: &DocumentBuilder,
        clip: &mut MotionClipView,
        moves: &[MotionKeyMove],
    ) -> Result<(), Status> {
        let mut by_track: HashMap<&str, HashMap<&str, MotionPoint>> = HashMap::new();
        for item in moves {
            time_in_clip(clip, item.point.time)?;
            if by_track
                .entry(&item.key.track_id)
                .or_default()
                .insert(&item.key.key_id, item.point)
                .is_some()
            {
                return Err(error("DUPLICATE_MOTION_KEY_EDIT", &item.key.key_id));
            }
        }
        let restricted = clip.restricted_beziers;
        let mix = motion_mix(document, clip);
        for (id, points) in by_track {
            if !clip.tracks.iter().any(|track| track.id == *id) {
                let skeletal = clip
                    .skeletal
                    .as_mut()
                    .ok_or_else(|| error("MISSING_MOTION_TRACK", id))?;
                skeletal::move_track(
                    document,
                    &clip.id,
                    Arc::make_mut(&mut skeletal.channels),
                    id,
                    &points,
                )?;
                continue;
            }
            let track = track_mut(clip, id)?;
            let keys: HashMap<_, _> = track.keys().map(|key| (key.id.as_str(), key)).collect();
            for (&key_id, &point) in &points {
                let key = keys
                    .get(key_id)
                    .ok_or_else(|| error("MISSING_MOTION_KEY", key_id))?;
                if point.value != key.value {
                    value_in_track(document, mix, track, point.value)?;
                }
            }
            let position = |key: &MotionKey| {
                points
                    .get(key.id.as_str())
                    .copied()
                    .unwrap_or_else(|| key.point())
            };
            let original = track.clone();
            let mut start = &original.initial;
            for segment in original.segments.iter() {
                let end = segment.end();
                if position(start).time >= position(end).time {
                    return Err(collision(id, &start.id, &end.id));
                }
                if !restricted
                    && !is_monotonic(start.time, segment)
                    && (position(start).time != start.time || position(end).time != end.time)
                {
                    return Err(error(
                        "NON_MONOTONIC_MOTION_BEZIER",
                        "Time edits cannot preserve the runtime inverse-time branch",
                    ));
                }
                start = end;
            }
            let initial = position(&original.initial);
            track.initial.time = initial.time;
            track.initial.value = initial.value;
            let mut start = &original.initial;
            // Copy the segment allocation only when an endpoint really changes.
            for (index, segment) in original.segments.iter().enumerate() {
                let end = segment.end();
                let new_start = position(start);
                let new_end = position(end);
                if new_start != start.point() || new_end != end.point() {
                    let slot = &mut Arc::make_mut(&mut track.segments)[index];
                    slot.end_mut().time = new_end.time;
                    slot.end_mut().value = new_end.value;
                    if let MotionSegment {
                        curve:
                            MotionCurve::Bezier {
                                control1,
                                control2,
                                preset,
                            },
                        ..
                    } = slot
                    {
                        control1.time += new_start.time - start.time;
                        control1.value += new_start.value - start.value;
                        control2.time += new_end.time - end.time;
                        control2.value += new_end.value - end.value;
                        // Keep imported non-monotone time coordinates untouched
                        // during the supported endpoint-value-only operation.
                        if restricted
                            || (new_start.time - start.time != new_end.time - end.time
                                && is_monotonic(start.time, segment))
                        {
                            constrain_handles(
                                new_start.time,
                                new_end.time,
                                control1,
                                control2,
                                restricted,
                            );
                        }
                        if let Some(source) = *preset {
                            let common = new_end.time == end.time + (new_start.time - start.time)
                                && new_end.value == end.value + (new_start.value - start.value);
                            if common {
                                [*control1, *control2] =
                                    source.mapped_controls(new_start, new_end).unwrap();
                            } else {
                                *preset = None;
                            }
                        }
                    }
                }
                start = end;
            }
        }
        Ok(())
    }

    /// Insert a new UUID at exact f32 time. `None` samples the original curve;
    /// `Some` first splits it, then moves the inserted value and its handles.
    /// The first authored interval is Auto Smooth; later exterior connections are
    /// Linear. Existing keys retain their identities.
    pub fn insert_key(
        &mut self,
        document: &DocumentBuilder,
        track_id: &str,
        key_id: &str,
        time: f32,
        value: Option<f32>,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let restricted = clip.restricted_beziers;
            let fps = clip.fps;
            let mix = motion_mix(document, clip);
            let track = track_mut(clip, track_id)?;
            if let Some(value) = value {
                value_in_track(document, mix, track, value)?;
            }
            if let Some(existing) = track.keys().find(|k| k.time == time) {
                return Err(collision(track_id, &existing.id, key_id));
            }
            let sampled = sample_motion_curve_base(
                &CompiledCurve::from_track(&*track, fps),
                time,
                restricted,
            );
            let mut key = MotionKey {
                id: key_id.into(),
                time,
                value: sampled,
            };
            if time < track.initial.time {
                // Sampling an ordinary Bezier before its initial time may follow
                // its inverse branch; endpoint insertion always holds that endpoint.
                key.value = track.initial.value;
                let old = std::mem::replace(&mut track.initial, key);
                let curve = if track.target.property().is_some_and(|k| k.is_reflection()) {
                    MotionCurve::Stepped {}
                } else if track.segments.is_empty() {
                    MotionCurve::AutoSmooth {}
                } else {
                    MotionCurve::Linear {}
                };
                Arc::make_mut(&mut track.segments).insert(0, MotionSegment::new(old, curve));
            } else if let Some(index) = track.segments.iter().position(|s| time < s.end().time) {
                let start = if index == 0 {
                    track.initial.point()
                } else {
                    track.segments[index - 1].end().point()
                };
                let (left, right) = split(start, &track.segments[index], key, restricted)?;
                Arc::make_mut(&mut track.segments).splice(index..=index, [left, right]);
            } else {
                let curve = if track.target.property().is_some_and(|k| k.is_reflection()) {
                    MotionCurve::Stepped {}
                } else if track.segments.is_empty() {
                    MotionCurve::AutoSmooth {}
                } else {
                    MotionCurve::Linear {}
                };
                Arc::make_mut(&mut track.segments).push(MotionSegment::new(key, curve));
            }
            if let Some(value) = value {
                // Reuse handle-following semantics without publishing an intermediate state.
                Self::move_keys_in_clip(
                    document,
                    clip,
                    &[MotionKeyMove {
                        key: MotionKeyRef {
                            track_id: track_id.into(),
                            key_id: key_id.into(),
                        },
                        point: MotionPoint { time, value },
                    }],
                )?;
            }
            Ok(())
        })
    }

    /// Delete all requested keys using the final surviving neighbours, independent
    /// of request order. Deleting a whole track removes it from the clip.
    pub fn delete_keys(
        &mut self,
        document: &DocumentBuilder,
        keys: &[MotionKeyRef],
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            let mut by_track: HashMap<&str, HashSet<&str>> = HashMap::new();
            for key in keys {
                by_track
                    .entry(&key.track_id)
                    .or_default()
                    .insert(&key.key_id);
            }
            let restricted = clip.restricted_beziers;
            let mut empty = HashSet::new();
            let mut removed_skeletal_key = false;
            for (id, removed) in by_track {
                if !clip.tracks.iter().any(|track| track.id == id) {
                    let skeletal = clip
                        .skeletal
                        .as_mut()
                        .ok_or_else(|| error("MISSING_MOTION_TRACK", id))?;
                    let channels = Arc::make_mut(&mut skeletal.channels);
                    if let Some(i) = channels.attachments.iter().position(|t| t.id == id) {
                        let track = &mut channels.attachments[i];
                        if skeletal::delete_timed_keys(&mut track.keys, removed)? {
                            channels.attachments.remove(i);
                        }
                    } else if let Some((target, track)) =
                        channels.physics_resets.iter_mut().find(|(_, t)| t.id == id)
                    {
                        if skeletal::delete_timed_keys(&mut track.keys, removed)? {
                            let target = target.clone();
                            channels.physics_resets.remove(&target);
                        }
                    } else if channels.sequences.values().any(|track| track.id == id) {
                        return Err(error("READ_ONLY_SEQUENCE", id));
                    } else if let Some((target, t)) =
                        channels.warps.iter_mut().find(|(_, t)| t.id == id)
                    {
                        if skeletal::delete_timed_keys(&mut t.keys, removed)? {
                            let id = target.clone();
                            channels.warps.remove(&id);
                        }
                    } else if !mesh_deform::delete_keys(channels, id, &removed)? {
                        skeletal::delete_bone_keys(channels, id, &removed)?;
                    }
                    removed_skeletal_key = true;
                    continue;
                }
                let track = track_mut(clip, id)?;
                let existing: HashSet<_> = track.keys().map(|key| key.id.as_str()).collect();
                for &id in &removed {
                    if !existing.contains(id) {
                        return Err(error("MISSING_MOTION_KEY", id));
                    }
                }
                if !track.retain_keys(|id| !removed.contains(id), restricted) {
                    empty.insert(id.to_owned());
                }
            }
            if !empty.is_empty() {
                clip.retain_curve_tracks(|id| !empty.contains(id));
            }
            if removed_skeletal_key
                && clip.skeletal.as_ref().is_some_and(|motion| {
                    // An explicit binding name remains addressable even without pose keys.
                    motion.binding_name == clip.id && motion.channels.tracks().next().is_none()
                })
                && clip.events.iter().all(|event| event.skeletal.is_none())
            {
                clip.skeletal = None;
            }
            Ok(())
        })
    }

    /// Apply to selected outgoing intervals. Endpoint-only keys are ignored.
    /// Auto Smooth to Bezier materializes the pre-operation compiled handles.
    pub fn set_interpolation(
        &mut self,
        document: &DocumentBuilder,
        keys: &[MotionKeyRef],
        kind: MotionInterpolation,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            let targets = edit_scalar_targets(
                document,
                clip,
                keys,
                MotionIntervalAction::Interpolation { kind },
            )?;
            let mut compiled = HashMap::new();
            if kind == MotionInterpolation::Bezier {
                for &(track, _) in &targets {
                    compiled.entry(track).or_insert_with(|| {
                        CompiledCurve::from_track(&clip.tracks[track], clip.fps)
                    });
                }
            }
            for (track_index, index) in targets {
                let track = &mut clip.tracks[track_index];
                let start = track.keys().nth(index).unwrap().point();
                let segment = &track.segments[index];
                let curve = match kind {
                    MotionInterpolation::Linear => MotionCurve::Linear {},
                    MotionInterpolation::AutoSmooth => MotionCurve::AutoSmooth {},
                    MotionInterpolation::Stepped => MotionCurve::Stepped {},
                    MotionInterpolation::InverseStepped => MotionCurve::InverseStepped {},
                    MotionInterpolation::Bezier => {
                        if matches!(segment.curve, MotionCurve::Bezier { .. }) {
                            continue;
                        }
                        if matches!(segment.curve, MotionCurve::AutoSmooth {}) {
                            let CompiledSegment::Bezier {
                                control1, control2, ..
                            } = compiled[&track_index].segments[index]
                            else {
                                unreachable!()
                            };
                            MotionCurve::Bezier {
                                control1,
                                control2,
                                preset: None,
                            }
                        } else {
                            let end = segment.end.point();
                            let [control1, control2] = straight_controls(start, end);
                            MotionCurve::Bezier {
                                control1,
                                control2,
                                preset: None,
                            }
                        }
                    }
                };
                if segment.curve != curve {
                    Arc::make_mut(&mut track.segments)[index].curve = curve;
                }
            }
            Ok(())
        })
    }

    /// Presets use each interval's own time/value range and retain its N.
    pub fn set_easing_preset(
        &mut self,
        document: &DocumentBuilder,
        keys: &[MotionKeyRef],
        preset: MotionEasingPreset,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            let targets = edit_scalar_targets(
                document,
                clip,
                keys,
                MotionIntervalAction::EasingPreset { preset },
            )?;
            if !targets.is_empty() && clip.restricted_beziers && !preset.supports_restricted_time()
            {
                unrestrict_beziers(clip, document, &targets)?;
            }
            for (track_index, index) in targets {
                let track = &mut clip.tracks[track_index];
                let start = track.keys().nth(index).unwrap().point();
                let end = track.segments[index].end.point();
                let [control1, control2] = preset.mapped_controls(start, end).unwrap();
                let curve = MotionCurve::Bezier {
                    control1,
                    control2,
                    preset: Some(preset),
                };
                if track.segments[index].curve != curve {
                    Arc::make_mut(&mut track.segments)[index].curve = curve;
                }
            }
            Ok(())
        })
    }

    pub fn set_frame_step(
        &mut self,
        document: &DocumentBuilder,
        keys: &[MotionKeyRef],
        step: MotionFrameStep,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            let step = step.normalized().ok_or_else(|| {
                error("INVALID_MOTION_FRAME_STEP", "Frame count must be positive")
            })?;
            for (track_index, index) in outgoing_targets(document, clip, keys)? {
                let track = &mut clip.tracks[track_index];
                if track.segments[index].frame_step != step {
                    Arc::make_mut(&mut track.segments)[index].frame_step = step;
                }
            }
            Ok(())
        })
    }

    /// A handle is addressed by its segment's endpoint UUID. Restricted Beziers
    /// accept vertical changes at their effective one-third/two-thirds positions.
    pub fn set_handle(
        &mut self,
        document: &DocumentBuilder,
        end_key: &MotionKeyRef,
        handle: MotionBezierHandle,
        point: MotionPoint,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            if !point.time.is_finite() || !point.value.is_finite() {
                return Err(error("INVALID_MOTION_BEZIER", &end_key.key_id));
            }
            if let Some(motion) = &mut clip.skeletal {
                if let Some(index) = motion
                    .channels
                    .scalars
                    .iter()
                    .position(|t| t.id == end_key.track_id)
                {
                    let track = &mut Arc::make_mut(&mut motion.channels).scalars[index];
                    return skeletal::set_channel_handle(
                        document,
                        &clip.id,
                        track,
                        &end_key.key_id,
                        clip.restricted_beziers,
                        handle,
                        point,
                    );
                }
            }
            let restricted = clip.restricted_beziers;
            let fps = clip.fps;
            let track = track_mut(clip, &end_key.track_id)?;
            let index = key_index(track, &end_key.key_id)?
                .checked_sub(1)
                .ok_or_else(|| error("MISSING_MOTION_SEGMENT", &end_key.key_id))?;
            let start = track.keys().nth(index).unwrap().time;
            if matches!(track.segments[index].curve, MotionCurve::AutoSmooth {}) {
                let curve = CompiledCurve::from_track(track, fps);
                let CompiledSegment::Bezier {
                    control1, control2, ..
                } = curve.segments[index]
                else {
                    unreachable!()
                };
                Arc::make_mut(&mut track.segments)[index].curve = MotionCurve::Bezier {
                    control1,
                    control2,
                    preset: None,
                };
            }
            let segment = &mut Arc::make_mut(&mut track.segments)[index];
            set_native_handle(start, segment, restricted, handle, point)
        })
    }

    /// Align the other handle at the shared key without forcing equal length.
    pub fn set_handle_aligned(
        &mut self,
        document: &DocumentBuilder,
        end_key: &MotionKeyRef,
        handle: MotionBezierHandle,
        point: MotionPoint,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            let fps = clip.fps;
            let track = track_mut(clip, &end_key.track_id)?;
            let index = key_index(track, &end_key.key_id)?
                .checked_sub(1)
                .ok_or_else(|| error("MISSING_MOTION_SEGMENT", &end_key.key_id))?;
            let anchor_index = match handle {
                MotionBezierHandle::Control1 => index,
                MotionBezierHandle::Control2 => index + 1,
            };
            let anchor = track.keys().nth(anchor_index).unwrap().point();
            let other_index = match handle {
                MotionBezierHandle::Control1 => index.checked_sub(1),
                MotionBezierHandle::Control2 => {
                    (index + 1 < track.segments.len()).then_some(index + 1)
                }
            };
            let compiled = CompiledCurve::from_track(track, fps);
            for i in std::iter::once(index).chain(other_index) {
                if matches!(track.segments[i].curve, MotionCurve::AutoSmooth {}) {
                    let CompiledSegment::Bezier {
                        control1, control2, ..
                    } = compiled.segments[i]
                    else {
                        unreachable!()
                    };
                    Arc::make_mut(&mut track.segments)[i].curve = MotionCurve::Bezier {
                        control1,
                        control2,
                        preset: None,
                    };
                }
            }
            let opposite = other_index.and_then(|i| {
                if let MotionCurve::Bezier {
                    control1, control2, ..
                } = track.segments[i].curve
                {
                    let (old, other_handle) = match handle {
                        MotionBezierHandle::Control1 => (control2, MotionBezierHandle::Control2),
                        MotionBezierHandle::Control2 => (control1, MotionBezierHandle::Control1),
                    };
                    Some((track.segments[i].end.id.clone(), old, other_handle))
                } else {
                    None
                }
            });
            let mut candidate = Self {
                clip: clip.clone(),
                batching: false,
            };
            candidate.set_handle(document, end_key, handle, point)?;
            if let Some((id, old, other_handle)) = opposite {
                let dx = f64::from(point.time) - f64::from(anchor.time);
                let dy = f64::from(point.value) - f64::from(anchor.value);
                let length = dx.hypot(dy);
                if length > 0. {
                    let old_length = (f64::from(old.time) - f64::from(anchor.time))
                        .hypot(f64::from(old.value) - f64::from(anchor.value));
                    let scale = old_length / length;
                    candidate.set_handle(
                        document,
                        &MotionKeyRef {
                            track_id: end_key.track_id.clone(),
                            key_id: id,
                        },
                        other_handle,
                        MotionPoint {
                            time: (f64::from(anchor.time) - dx * scale) as f32,
                            value: (f64::from(anchor.value) - dy * scale) as f32,
                        },
                    )?;
                }
            }
            *clip = candidate.into_clip();
            Ok(())
        })
    }

    /// Tidy restores straight thirds; the explicit user operation clears source
    /// labels and retains frame stepping. All selected intervals commit together.
    pub fn tidy_handles(
        &mut self,
        document: &DocumentBuilder,
        keys: &[MotionKeyRef],
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            for (track_index, index) in outgoing_targets(document, clip, keys)? {
                let track = &mut clip.tracks[track_index];
                if !matches!(
                    track.segments[index].curve,
                    MotionCurve::Bezier { .. } | MotionCurve::AutoSmooth {}
                ) {
                    return Err(error("NOT_MOTION_BEZIER", &track.segments[index].end.id));
                }
                let start = track.keys().nth(index).unwrap().point();
                let end = track.segments[index].end.point();
                let (first, second) = thirds(start.time, end.time);
                Arc::make_mut(&mut track.segments)[index].curve = MotionCurve::Bezier {
                    control1: MotionPoint {
                        time: first,
                        value: (f64::from(start.value)
                            + (f64::from(end.value) - f64::from(start.value)) / 3.)
                            as f32,
                    },
                    control2: MotionPoint {
                        time: second,
                        value: (f64::from(end.value)
                            - (f64::from(end.value) - f64::from(start.value)) / 3.)
                            as f32,
                    },
                    preset: None,
                };
            }
            Ok(())
        })
    }

    /// Explicit duration scaling transforms keys, control times and events together.
    /// Replacing clip duration/FPS directly does not rescale curves.
    pub fn scale_time(&mut self, document: &DocumentBuilder, duration: f32) -> Result<(), Status> {
        self.apply(document, |clip| {
            if !duration.is_finite() || duration <= 0.0 {
                return Err(error("INVALID_MOTION_DURATION", &clip.id));
            }
            if duration == clip.duration {
                return Ok(());
            }
            if clip
                .skeletal
                .as_ref()
                .is_some_and(|s| !s.channels.sequences.is_empty())
            {
                return Err(error("READ_ONLY_SEQUENCE", &clip.id));
            }
            // Unknown/unresolved tracks are read-only, including bulk time commands.
            for track in &clip.tracks {
                editable(track)?;
            }
            let ratio = f64::from(duration) / f64::from(clip.duration);
            let scale = |time: f32| (f64::from(time) * ratio) as f32;
            let source_range = clip.source_key_range();
            let restricted = clip.restricted_beziers;
            for track in &mut clip.tracks {
                track.initial.time = scale(track.initial.time);
                let mut start = track.initial.point();
                for segment in Arc::make_mut(&mut track.segments) {
                    segment.end_mut().time = scale(segment.end().time);
                    let end = segment.end().time;
                    let end_point = segment.end.point();
                    zipzi_core::document::validate_motion_interval_times(start.time, end)?;
                    if let MotionSegment {
                        curve:
                            MotionCurve::Bezier {
                                control1,
                                control2,
                                preset,
                            },
                        ..
                    } = segment
                    {
                        control1.time = scale(control1.time);
                        control2.time = scale(control2.time);
                        if restricted {
                            constrain_handles(start.time, end, control1, control2, true);
                        }
                        if let Some(source) = preset {
                            [*control1, *control2] =
                                source.mapped_controls(start, end_point).unwrap();
                        }
                    }
                    start = end_point;
                }
            }
            for event in &mut clip.events {
                event.time = scale(event.time);
            }
            if let Some(skeletal) = &mut clip.skeletal {
                skeletal::scale_times(Arc::make_mut(&mut skeletal.channels), scale)?;
            }
            clip.duration = duration;
            if let Some(range) = source_range {
                clip.set_source_key_range(zipzi_core::document::MotionSourceRange {
                    start: scale(range.start),
                    end: scale(range.end),
                });
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;

fn set_native_handle(
    start: f32,
    segment: &mut MotionSegment,
    restricted: bool,
    handle: MotionBezierHandle,
    mut point: MotionPoint,
) -> Result<(), Status> {
    let MotionSegment {
        end,
        curve:
            MotionCurve::Bezier {
                control1,
                control2,
                preset,
            },
        ..
    } = segment
    else {
        return Err(error("NOT_MOTION_BEZIER", &segment.end.id));
    };
    if restricted {
        let (first, second) = thirds(start, end.time);
        let (stored, expected, fraction) = match handle {
            MotionBezierHandle::Control1 => (control1.time, first, 1_f32 / 3.),
            MotionBezierHandle::Control2 => (control2.time, second, 2_f32 / 3.),
        };
        if point.time != expected {
            // Imported documents and presets may have rounded the fraction
            // before mapping it. Only accept an unchanged, rounded third.
            let rounded =
                f64::from(start) + (f64::from(end.time) - f64::from(start)) * f64::from(fraction);
            if point.time != stored || stored != rounded as f32 {
                return Err(error(
                    "RESTRICTED_BEZIER_TIME",
                    "Restricted Bezier handles only move vertically",
                ));
            }
            point.time = expected;
        }
        (control1.time, control2.time) = (first, second);
    }
    match handle {
        MotionBezierHandle::Control1 => *control1 = point,
        MotionBezierHandle::Control2 => *control2 = point,
    }
    if !(start <= control1.time
        && control1.time <= end.time
        && start <= control2.time
        && control2.time <= end.time)
        || !motion_bezier_time_is_monotonic(start, control1.time, control2.time, end.time)
    {
        return Err(error(
            "INVALID_MOTION_BEZIER",
            "Handle times must define a monotone curve inside its interval",
        ));
    }
    *preset = None;
    Ok(())
}
