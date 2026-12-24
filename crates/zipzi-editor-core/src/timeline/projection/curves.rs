use super::*;
use zipzi_animation::motion_bezier_time_is_monotonic;
use zipzi_core::document::{MotionCurve, MotionTrack};
use zipzi_core::state::DocumentState;

impl TimelineTrack {
    /// Refresh authored values and interpolation while retaining key IDs, times and lock state.
    /// Returns whether time is monotonic across all outgoing intervals.
    fn update_curve(&mut self, track: &MotionTrack, fps: f32, restricted_beziers: bool) -> bool {
        let mut previous_monotonic = true;
        let mut all_monotonic = true;
        for (index, (key, point)) in self.keys.iter_mut().zip(track.keys()).enumerate() {
            let outgoing = track.segments.get(index);
            let monotonic = outgoing.is_none_or(|segment| match &segment.curve {
                MotionCurve::Bezier {
                    control1, control2, ..
                } if !restricted_beziers => motion_bezier_time_is_monotonic(
                    point.time,
                    control1.time,
                    control2.time,
                    segment.end.time,
                ),
                _ => true,
            });
            key.value = point.value;
            key.outgoing = outgoing.map(|segment| curve_interpolation(&segment.curve));
            key.interval_capabilities = if outgoing.is_some() {
                MotionIntervalCapabilities::Curve
            } else {
                MotionIntervalCapabilities::ReadOnly
            };
            key.preset = outgoing.and_then(|segment| match segment.curve {
                MotionCurve::Bezier { preset, .. } => preset,
                _ => None,
            });
            key.frame_step = outgoing.map_or(Default::default(), |segment| segment.frame_step);
            key.time_editable = self.editable && !key.locked && previous_monotonic && monotonic;
            key.outgoing_split_editable = self.editable && outgoing.is_some() && monotonic;
            all_monotonic &= monotonic;
            previous_monotonic = monotonic;
        }
        self.data = TimelineTrackData::Curve(CompiledCurve::from_track(track, fps));
        all_monotonic
    }
}

impl TimelineProjection {
    pub(super) fn append_curve_track(&mut self, model: &DocumentState, track: &MotionTrack) {
        let channel = TimelineChannelId::from_target(&track.target);
        let keys: Vec<_> = track
            .keys()
            .enumerate()
            .map(|(index, point)| {
                let mut key = TimelineKey::new(
                    TimelineKeyRef {
                        clip_id: self.clip_id.clone(),
                        track_id: track.id.clone(),
                        key_id: point.id.clone(),
                    },
                    point.time,
                    point.value,
                );
                key.locked = model.editor_state().get(&point.id).locked;
                key.outgoing_locked = track.segments.get(index).is_some_and(|segment| {
                    zipzi_sdk::motion_interval_locked(
                        model.editor_state(),
                        &self.clip_id,
                        &track.id,
                        &point.id,
                        &segment.end.id,
                    )
                    .is_some()
                });
                key
            })
            .collect();
        self.display_end = self.display_end.max(keys.last().expect("initial key").time);
        let channel_index = self.channel_indices[&channel];
        let mut projected = TimelineTrack {
            id: track.id.clone(),
            channel,
            key_indices: TimelineTrack::index_keys(&keys),
            keys,
            editable: self.channels[channel_index].editable
                && !model.editor_state().get(&self.clip_id).locked
                && !model.editor_state().get(&track.id).locked,
            data: TimelineTrackData::Timed,
        };
        if !projected.update_curve(track, self.fps, self.restricted_beziers) {
            Arc::make_mut(&mut self.channels).update(channel_index, |channel| {
                channel
                    .diagnostics
                    .push(TimelineDiagnostic::NonMonotonicBezier);
            });
        }
        self.tracks.insert(track.id.clone(), Arc::new(projected));
    }

    /// Only a timeline key write may use this path. Structural edits and changes
    /// to other records require a fresh projection. Keep all track identities,
    /// bindings, channel order, group membership and diagnostics stable.
    pub(in crate::timeline) fn with_key_changes(
        &self,
        model: &DocumentState,
        previous: &MotionClipView,
        next: &MotionClipView,
    ) -> Option<Self> {
        if self.clip_id != previous.id
            || self.display_end > self.duration
            || previous.tracks.len() != next.tracks.len()
            || next.has_extensions()
            || !self.editable
        {
            return None;
        }
        let mut shape = previous.clone();
        shape.tracks = next.tracks.clone();
        shape.skeletal = next.skeletal.clone();
        if shape != *next {
            return None;
        }
        let mut result = self.clone();
        for (old, track) in previous.tracks.iter().zip(&next.tracks) {
            if old.id != track.id || old.target != track.target {
                return None;
            }
            if old.before_first == track.before_first
                && old.initial == track.initial
                && Arc::ptr_eq(&old.segments, &track.segments)
            {
                continue;
            }
            self.tracks.get(&track.id)?;
            if !next.restricted_beziers && (!monotonic_track(old) || !monotonic_track(track)) {
                return None;
            }
            result.append_curve_track(model, track);
        }
        match (&previous.skeletal, &next.skeletal) {
            (None, None) => (),
            (Some(old), Some(new)) if old.binding_name == new.binding_name => {
                let (a, b) = (&old.channels, &new.channels);
                if !Arc::ptr_eq(a, b) {
                    if a.scalars.len() != b.scalars.len()
                        || a.deforms.len() != b.deforms.len()
                        || a.attachments != b.attachments
                        || a.physics_resets != b.physics_resets
                        || a.draw_order != b.draw_order
                        || a.sequences != b.sequences
                        || a.warps != b.warps
                        || a.source_deforms != b.source_deforms
                    {
                        return None;
                    }
                    for (old, track) in a.scalars.iter().zip(&b.scalars) {
                        if old.id != track.id
                            || old.target != track.target
                            || old.channel != track.channel
                        {
                            return None;
                        }
                        if old != track {
                            result.replace_bone_keys(model, track)?;
                        }
                    }
                    for (mesh, track) in &b.deforms {
                        let old = a.deforms.get(mesh)?;
                        if old.id != track.id || old.keys.is_empty() {
                            return None;
                        }
                        if old != track {
                            result.replace_mesh_keys(model, track)?;
                        }
                    }
                }
            }
            _ => return None,
        }
        if self.bone_preview.is_some() {
            result.bone_preview = TimelineBonePreview::new(model, next).map(Arc::new);
        }
        result.refresh_key_rows(self);
        Some(result)
    }

    /// Numeric channel edits keep key identities, times and row layout intact.
    /// Share that structure and every unchanged track with earlier projections.
    pub(crate) fn with_value_changes(
        &self,
        previous: &MotionClipView,
        next: &MotionClipView,
    ) -> Option<Self> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.timeline_incremental_projection");
        if previous.id != next.id
            || previous.duration != next.duration
            || previous.tracks.len() != next.tracks.len()
            || previous.track_order != next.track_order
            || previous.restricted_beziers != next.restricted_beziers
            || previous.fps != next.fps
            || previous.events.len() != next.events.len()
            || (!(previous.events.is_empty()
                || std::ptr::eq(previous.events.as_slice(), next.events.as_slice()))
                && previous.events != next.events)
        {
            return None;
        }
        let mut result = self.clone();
        for (before, track) in previous.tracks.iter().zip(&next.tracks) {
            if before.id != track.id || before.target != track.target {
                return None;
            }
            if before.before_first == track.before_first
                && before.initial == track.initial
                && Arc::ptr_eq(&before.segments, &track.segments)
            {
                continue;
            }
            let existing = self.tracks.get(&track.id)?;
            if !existing.has_key_layout(track.keys().map(|point| (point.id.as_str(), point.time))) {
                return None;
            }
            let mut changed = (**existing).clone();
            let monotonic = changed.update_curve(track, next.fps, next.restricted_beziers);
            if !next.restricted_beziers && monotonic != monotonic_track(before) {
                // Rebuild the aggregate channel diagnostic when an interval's
                // continuity changes and other tracks may still contribute it.
                return None;
            }
            result.tracks.insert(track.id.clone(), Arc::new(changed));
        }
        result.update_skeletal_values(previous, next)?;
        if let Some(preview) = &self.bone_preview {
            result.bone_preview = TimelineBonePreview::new(&preview.model, next).map(Arc::new);
        }
        Some(result)
    }
}

fn monotonic_track(track: &MotionTrack) -> bool {
    track
        .keys()
        .zip(track.segments.iter())
        .all(|(point, segment)| match segment.curve {
            MotionCurve::Bezier {
                control1, control2, ..
            } => motion_bezier_time_is_monotonic(
                point.time,
                control1.time,
                control2.time,
                segment.end.time,
            ),
            _ => true,
        })
}

fn curve_interpolation(curve: &MotionCurve) -> MotionInterpolation {
    match curve {
        MotionCurve::Linear {} => MotionInterpolation::Linear,
        MotionCurve::AutoSmooth {} => MotionInterpolation::AutoSmooth,
        MotionCurve::Bezier { .. } => MotionInterpolation::Bezier,
        MotionCurve::Stepped {} => MotionInterpolation::Stepped,
        MotionCurve::InverseStepped {} => MotionInterpolation::InverseStepped,
        MotionCurve::UniformCubic { .. } => MotionInterpolation::Bezier,
        MotionCurve::Sampled { stepped: true, .. } => MotionInterpolation::Stepped,
        MotionCurve::Sampled { stepped: false, .. } => MotionInterpolation::Linear,
    }
}
