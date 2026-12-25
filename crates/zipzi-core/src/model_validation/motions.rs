use super::*;
use crate::document::MotionCurve;
impl Model<'_> {
    pub(crate) fn validate_motion(&self, clip: &MotionClipView) -> Status {
        self.validate_motion_clip(clip, false, true, None)
    }

    /// The complete document has already checked all record and nested IDs.
    pub(crate) fn validate_admitted_motion(&self, clip: &MotionClipView) -> Status {
        self.validate_motion_clip(clip, true, true, None)
    }

    pub(crate) fn validate_expression_source_scene(&self, clip: &MotionClipView) -> Status {
        self.validate_motion_clip(clip, false, false, None)
    }

    /// The scoped builder already checked IDs against the admitted base.
    /// Reuse its segment checks only when all clip-wide inputs still agree.
    pub(crate) fn validate_motion_replacement(
        &self,
        old: &MotionClipView,
        clip: &MotionClipView,
    ) -> Status {
        let reusable = old.duration == clip.duration
            && old.fps == clip.fps
            && old.restricted_beziers == clip.restricted_beziers
            && old.meta_extensions == clip.meta_extensions;
        self.validate_motion_clip(clip, true, true, reusable.then_some(old))
    }

    fn validate_motion_clip(
        &self,
        clip: &MotionClipView,
        identities_validated: bool,
        require_unique_motion_name: bool,
        admitted: Option<&MotionClipView>,
    ) -> Status {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = crate::benchmark::span("core.validate_motion");
        if !valid_uuid(&clip.id) {
            return Status::error("INVALID_MOTION_ID", &clip.id);
        }
        let mut nested_elsewhere = HashSet::new();
        if !identities_validated {
            for other in self
                .content
                .motions
                .values()
                .filter(|other| other.id != clip.id)
            {
                nested_elsewhere.extend(other.child_ids());
            }
            if nested_elsewhere.contains(clip.id.as_str()) {
                return Status::error("DUPLICATE_ID", &clip.id);
            }
        }
        if clip.name.is_empty() || clip.name.contains('\0') {
            return Status::error("INVALID_MOTION_NAME", &clip.id);
        }
        if require_unique_motion_name
            && self
                .content
                .motions
                .values()
                .any(|other| other.id != clip.id && other.name == clip.name)
        {
            return Status::error("DUPLICATE_MOTION_NAME", &clip.name);
        }
        let status = validate_properties(
            &clip.id,
            clip.duration,
            clip.fps,
            clip.fade_in,
            clip.fade_out,
        );
        if !status.is_ok() {
            return status;
        }
        let (minimum_time, maximum_time) = match time_range(clip, clip.duration) {
            Ok(range) => range,
            Err(status) => return status,
        };
        if !clip.track_order.is_empty()
            && (clip.track_order.len() != clip.grouped_tracks().count()
                || clip
                    .track_order
                    .iter()
                    .map(String::as_str)
                    .collect::<HashSet<_>>()
                    != clip
                        .grouped_tracks()
                        .map(|t| t.id())
                        .collect::<HashSet<_>>())
        {
            return Status::error("INVALID_TRACK_ORDER", &clip.id);
        }
        let mut ids = HashSet::new();
        let base_ids = (!identities_validated).then(|| self.base_identity_set());
        for (index, track) in clip.tracks.iter().enumerate() {
            if !identities_validated
                && (!valid_uuid(&track.id) || !ids.insert(track.id.as_str()) || track.id == clip.id)
            {
                return Status::error(
                    "INVALID_MOTION_TRACK_ID",
                    format!("{}.tracks[{index}]", clip.id),
                );
            }
            if base_ids.is_some_and(|ids| ids.contains(track.id.as_str()))
                || nested_elsewhere.contains(track.id.as_str())
            {
                return Status::error("DUPLICATE_ID", &track.id);
            }
            if let Some(base_ids) = base_ids {
                for key in track.keys() {
                    if !valid_uuid(&key.id) || !ids.insert(key.id.as_str()) {
                        return Status::error("INVALID_MOTION_KEY_ID", &key.id);
                    }
                    if key.id == clip.id
                        || base_ids.contains(key.id.as_str())
                        || nested_elsewhere.contains(key.id.as_str())
                    {
                        return Status::error("DUPLICATE_ID", &key.id);
                    }
                }
            }
            if [track.fade_in, track.fade_out]
                .into_iter()
                .flatten()
                .any(|value| !value.is_finite() || value < 0.0)
            {
                return Status::error(
                    "INVALID_MOTION_FADE",
                    format!("{}.tracks[{index}]", clip.id),
                );
            }
            if let Some(code) = channel_error(
                &track.target,
                |id| self.get_parameter(id).is_some(),
                |id| self.get_part(id).is_some(),
                |id| self.get_mesh(id).is_some(),
                |id| self.get_transform(id).map(|t| t.kind()),
                |id| self.get_glue(id).is_some(),
            ) {
                return Status::error(code, format!("{}.tracks[{index}]", clip.id));
            }
            if !track.initial.time.is_finite()
                || !track.initial.value.is_finite()
                || track.initial.time < minimum_time
                || track.initial.time > maximum_time
            {
                return Status::error(
                    "INVALID_MOTION_POINT",
                    format!("{}.tracks[{index}].initial", clip.id),
                );
            }
            if let MotionTrackTarget::Property { key } = &track.target {
                if key.is_reflection() && !reflection_curve(track.initial.value, &track.segments) {
                    return Status::error("INVALID_REFLECTION_KEYS", &track.id);
                }
            }
            // A preset also depends on the first point, which is stored
            // outside the shared array. Target, fade and initial-point
            // validation above still run for every candidate track.
            if admitted
                .and_then(|base| base.tracks.get(index))
                .is_some_and(|old| {
                    old.initial == track.initial && Arc::ptr_eq(&old.segments, &track.segments)
                })
            {
                continue;
            }
            // Apply motion3's half-frame tolerance to the end of the retained
            // source key range, which can extend past the playback duration.
            let maximum_end = maximum_motion_curve_end_time(maximum_time, clip.fps);
            let status = validate_curve_segments(
                &track.initial,
                &track.segments,
                maximum_end,
                clip.restricted_beziers,
                false,
                || format!("{}.tracks[{index}]", clip.id),
            );
            if !status.is_ok() {
                return status;
            }
        }
        for (index, event) in clip.events.iter().enumerate() {
            if !identities_validated
                && (!valid_uuid(&event.id) || !ids.insert(event.id.as_str()) || event.id == clip.id)
            {
                return Status::error(
                    "INVALID_MOTION_EVENT_ID",
                    format!("{}.events[{index}]", clip.id),
                );
            }
            if base_ids.is_some_and(|ids| ids.contains(event.id.as_str()))
                || nested_elsewhere.contains(event.id.as_str())
            {
                return Status::error("DUPLICATE_ID", &event.id);
            }
            let status = validate_event(event, clip.duration, || {
                format!("{}.events[{index}]", clip.id)
            });
            if !status.is_ok() {
                return status;
            }
        }
        if !identities_validated {
            for id in clip.skeletal.iter().flat_map(|s| s.channels.timeline_ids()) {
                if !valid_uuid(id) || !ids.insert(id) {
                    return Status::error("INVALID_SKELETAL_KEY_ID", id);
                }
                if id == clip.id
                    || base_ids.is_some_and(|ids| ids.contains(id))
                    || nested_elsewhere.contains(id)
                {
                    return Status::error("DUPLICATE_ID", id);
                }
            }
        }
        Status::ok()
    }
    pub(crate) fn validate_motion_groups(&self, groups: &[MotionGroup]) -> Status {
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for g in groups {
            if !valid_uuid(&g.id)
                || !ids.insert(&g.id)
                || (self.contains_id(&g.id) && self.get_motion_group(&g.id).is_none())
            {
                return Status::error("INVALID_MOTION_GROUP_ID", &g.id);
            }
            if g.name.contains('\0') || !names.insert(&g.name) {
                return Status::error("INVALID_MOTION_GROUP", &g.name);
            }
        }
        for e in groups
            .iter()
            .flat_map(|g| &g.entries)
            .chain(self.motion_roots())
        {
            if !valid_uuid(&e.id)
                || !ids.insert(&e.id)
                || (self.contains_id(&e.id) && self.get_motion_registration(&e.id).is_none())
            {
                return Status::error("INVALID_MOTION_REGISTRATION_ID", &e.id);
            }
            let status = self.validate_motion_registration(e);
            if !status.is_ok() {
                return status;
            }
        }
        Status::ok()
    }

    pub(crate) fn validate_motion_registration(&self, entry: &MotionRegistration) -> Status {
        if self.get_motion(&entry.clip_id).is_none() {
            return Status::error("MISSING_MOTION", &entry.clip_id);
        }
        if [entry.fade_in, entry.fade_out]
            .into_iter()
            .flatten()
            .any(|v| !v.is_finite() || v < 0.)
        {
            return Status::error("INVALID_MOTION_FADE", &entry.id);
        }
        if entry.sound.as_ref().is_some_and(|reference| {
            self.attachment_path(reference)
                .is_none_or(|path| !valid_attachment_path(path))
        }) {
            return Status::error("INVALID_MOTION_SOUND", &entry.id);
        }
        Status::ok()
    }
}
/// Validate the authored interval payload independently of its playback target.
pub(crate) fn validate_curve_segments(
    initial: &MotionKey,
    segments: &[MotionSegment],
    maximum_end: f32,
    restricted_beziers: bool,
    allow_sparse: bool,
    path: impl Fn() -> String,
) -> Status {
    let mut previous = initial.time;
    let mut previous_value = initial.value;
    for (segment_index, segment) in segments.iter().enumerate() {
        let end = segment.end();
        if !end.time.is_finite()
            || !end.value.is_finite()
            || end.time < previous
            || (end.time == previous
                && (!allow_sparse || matches!(segment.curve, MotionCurve::AutoSmooth {})))
            || end.time > maximum_end
        {
            return Status::error(
                "INVALID_MOTION_POINT",
                format!("{}.segments[{segment_index}]", path()),
            );
        }
        if matches!(
            segment.curve,
            MotionCurve::Sampled { .. } | MotionCurve::UniformCubic { .. }
        ) && (!allow_sparse || !segment.curve.valid_samples())
        {
            return Status::error("INVALID_MOTION_CURVE", &end.id);
        }
        if segment.frame_step.normalized().is_none() {
            return Status::error("INVALID_MOTION_FRAME_STEP", &end.id);
        }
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
            // Restricted playback uses the handle values and the segment's time span.
            if ![control1.time, control1.value, control2.time, control2.value]
                .into_iter()
                .all(f32::is_finite)
            {
                return Status::error(
                    "INVALID_MOTION_BEZIER",
                    format!("{}.segments[{segment_index}]", path()),
                );
            }
            if let Some(preset) = preset {
                let start = MotionPoint {
                    time: previous,
                    value: previous_value,
                };
                if preset.mapped_controls(start, end.point()) != Some([*control1, *control2]) {
                    return Status::error("INVALID_MOTION_EASING_PRESET", &end.id);
                }
                if restricted_beziers && !preset.supports_restricted_time() {
                    return Status::error("RESTRICTED_BEZIER_PRESET", &end.id);
                }
            }
        }
        previous = end.time;
        previous_value = end.value;
    }
    Status::ok()
}

pub(crate) fn validate_properties(
    id: &str,
    duration: f32,
    fps: f32,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
) -> Status {
    if !duration.is_finite() || duration <= 0.0 {
        return Status::error("INVALID_MOTION_DURATION", id);
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Status::error("INVALID_MOTION_FPS", id);
    }
    if [fade_in, fade_out]
        .into_iter()
        .flatten()
        .any(|value| !value.is_finite() || value < 0.0)
    {
        return Status::error("INVALID_MOTION_FADE", id);
    }
    Status::ok()
}

pub(crate) fn time_range(clip: &MotionClipView, duration: f32) -> Result<(f32, f32), Status> {
    let source_range = clip.source_key_range();
    if clip.meta_extensions.has_malformed_source_key_range()
        || source_range.is_some_and(|range| {
            !range.start.is_finite() || !range.end.is_finite() || range.start > 0. || range.end < 0.
        })
    {
        return Err(Status::error("INVALID_MOTION_SOURCE_RANGE", &clip.id));
    }
    Ok((
        source_range.map_or(0., |r| r.start),
        source_range.map_or(duration, |r| r.end.max(duration)),
    ))
}

pub(crate) fn reflection_curve(initial: f32, segments: &[MotionSegment]) -> bool {
    matches!(initial, 0. | 1.)
        && segments
            .iter()
            .all(|s| matches!(s.curve, MotionCurve::Stepped {}) && matches!(s.end.value, 0. | 1.))
}

pub(crate) fn channel_error(
    target: &MotionTrackTarget,
    parameter_exists: impl Fn(&str) -> bool,
    part_exists: impl Fn(&str) -> bool,
    mesh_exists: impl Fn(&str) -> bool,
    transform_kind: impl Fn(&str) -> Option<crate::TransformKind>,
    glue_exists: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    use crate::function::PropertyKey as P;
    let invalid_id = |id: &str| id.is_empty() || id.contains('\0');
    match target {
        MotionTrackTarget::Property {
            key:
                crate::function::PropertyKey::Parameter {
                    parameter: parameter_id,
                },
        } if !parameter_exists(parameter_id) => Some("MISSING_PARAMETER"),
        MotionTrackTarget::Property {
            key: crate::function::PropertyKey::MeshAppearance { mesh: mesh_id, .. },
        } if !mesh_exists(mesh_id) => Some("MISSING_MESH"),
        MotionTrackTarget::Property {
            key: crate::function::PropertyKey::PartOpacity { part: part_id },
        } if !part_exists(part_id) => Some("MISSING_PART"),
        MotionTrackTarget::Property {
            key: P::GlueIntensity { glue },
        } if !glue_exists(glue) => Some("MISSING_GLUE"),
        MotionTrackTarget::Property {
            key: P::PartOrder { part },
        } if !part_exists(part) => Some("MISSING_PART"),
        MotionTrackTarget::Property {
            key: P::Rotation { deformer, .. },
        } if transform_kind(deformer) != Some(crate::TransformKind::Rotation) => {
            Some("INVALID_ROTATION_TARGET")
        }
        MotionTrackTarget::Property {
            key: P::DeformerAppearance { deformer, .. },
        } if transform_kind(deformer).is_none() => Some("MISSING_TRANSFORM"),
        MotionTrackTarget::Property { key } if key.motion_contribution().is_none() => {
            Some("INVALID_MOTION_TARGET")
        }
        MotionTrackTarget::Model { runtime_id }
            if invalid_id(runtime_id) || runtime_id == "Opacity" =>
        {
            Some("INVALID_MOTION_TARGET")
        }
        MotionTrackTarget::Unresolved {
            category,
            runtime_id,
        } if !matches!(category.as_str(), "Parameter" | "PartOpacity")
            || invalid_id(runtime_id) =>
        {
            Some("INVALID_MOTION_TARGET")
        }
        _ => None,
    }
}

pub(crate) fn validate_event(
    event: &MotionEvent,
    duration: f32,
    label: impl FnOnce() -> String,
) -> Status {
    if event.skeletal.as_ref().is_some_and(|payload| {
        !payload.float.is_finite()
            || payload.volume.is_some_and(|v| !v.is_finite())
            || payload.balance.is_some_and(|v| !v.is_finite())
    }) {
        return Status::error("INVALID_MOTION_EVENT_PAYLOAD", &event.id);
    }
    if !event.time.is_finite()
        || event.time < 0.0
        || (event.fires_in_motion_preview() && event.time > duration)
    {
        return Status::error("INVALID_MOTION_EVENT_TIME", label());
    }
    Status::ok()
}
