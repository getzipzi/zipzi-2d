use super::*;
use anyhow::{Result, ensure};
use zipzi_animation::motion_bezier_time_is_monotonic;
use zipzi_animation::sample_motion_curve;
use zipzi_animation::{CompiledCurve, MotionEditingPreview};
use zipzi_core::document::{
    MOTION_EFFECT_GROUPS, MotionClip, MotionEvent, MotionSegment, supported_model_motion_channel,
};
use zipzi_core::document::{MotionCurve, MotionTrackView};
use zipzi_core::skeleton::{
    BoneChannel, Channel, DeformKey, ScalarCurve, ScalarTrack, SkeletalKeyTrack,
};
use zipzi_sdk::MotionInterpolation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineDiagnostic {
    OpaqueClip,
    UnresolvedTarget,
    UnsupportedModelChannel,
    PartOpacityWithoutPose,
    NonMonotonicBezier,
}

#[derive(Debug, Clone)]
pub struct TimelineChannel {
    pub id: TimelineChannelId,
    pub name: String,
    pub runtime_id: String,
    pub range: Option<(f32, f32)>,
    /// Normalization bounds for the curve graph. Bone contributions have no input limits.
    pub curve_range: Option<(f32, f32)>,
    pub default_value: f32,
    pub tracks: Vec<String>,
    pub editable: bool,
    pub diagnostics: Vec<TimelineDiagnostic>,
}

#[derive(Debug, Clone)]
pub struct TimelineKey {
    pub reference: TimelineKeyRef,
    pub time: f64,
    pub value: f32,
    pub outgoing: Option<MotionInterpolation>,
    pub outgoing_sampled: bool,
    pub preset: Option<zipzi_core::document::MotionEasingPreset>,
    pub frame_step: zipzi_core::document::MotionFrameStep,
    pub outgoing_locked: bool,
    pub time_editable: bool,
    pub outgoing_split_editable: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TimelineBezierHandles {
    pub control1: zipzi_core::document::MotionPoint,
    pub control2: zipzi_core::document::MotionPoint,
    pub horizontal_editable: bool,
    pub value_editable: bool,
}
#[derive(Debug, Clone)]
pub struct TimelineTrack {
    pub id: String,
    pub channel: TimelineChannelId,
    pub keys: Vec<TimelineKey>,
    pub editable: bool,
    pub curve: Option<CompiledCurve>,
    bone_curve: Option<ScalarCurve>,
    key_indices: HashMap<String, usize>,
}
impl TimelineTrack {
    pub fn bone_curve(&self) -> Option<&ScalarCurve> {
        self.bone_curve.as_ref()
    }
    pub fn visible_keys(&self, start: f64, end: f64) -> &[TimelineKey] {
        let left = self.keys.partition_point(|key| key.time < start);
        let right = self.keys.partition_point(|key| key.time <= end);
        &self.keys[left.min(right)..right]
    }
}

#[derive(Debug, Clone)]
pub struct TimelineSummary {
    pub time: f64,
    pub keys: Vec<TimelineKeyRef>,
}
#[derive(Debug, Clone)]
pub struct TimelineRow {
    pub id: TimelineRowId,
    pub name: String,
    pub depth: usize,
    pub channel: Option<TimelineChannelId>,
    pub track_id: Option<String>,
    pub keys: Vec<TimelineKeyRef>,
    pub summary: Vec<TimelineSummary>,
}
impl TimelineRow {
    fn group(id: TimelineRowId, name: String, depth: usize) -> Self {
        Self {
            id,
            name,
            depth,
            channel: None,
            track_id: None,
            keys: vec![],
            summary: vec![],
        }
    }
}

/// Persistent track lookup map that shares unchanged tracks across incremental
/// value edits without cloning the full track table on every move.
#[derive(Debug, Clone, Default)]
pub struct TimelineTrackMap {
    base: Arc<HashMap<String, Arc<TimelineTrack>>>,
    overrides: HashMap<String, Arc<TimelineTrack>>,
}

impl TimelineTrackMap {
    pub fn get(&self, id: &str) -> Option<&Arc<TimelineTrack>> {
        self.overrides.get(id).or_else(|| self.base.get(id))
    }

    pub fn contains_key(&self, id: &str) -> bool {
        self.overrides.contains_key(id) || self.base.contains_key(id)
    }

    pub fn is_empty(&self) -> bool {
        self.base.is_empty() && self.overrides.is_empty()
    }

    pub fn len(&self) -> usize {
        if self.overrides.is_empty() {
            self.base.len()
        } else {
            self.base.len()
                + self
                    .overrides
                    .keys()
                    .filter(|key| !self.base.contains_key(*key))
                    .count()
        }
    }

    pub fn values(&self) -> impl Iterator<Item = &Arc<TimelineTrack>> {
        let overrides = &self.overrides;
        overrides.values().chain(
            self.base
                .iter()
                .filter(move |(id, _)| !overrides.contains_key(*id))
                .map(|(_, track)| track),
        )
    }

    fn insert(&mut self, id: String, track: Arc<TimelineTrack>) {
        if self.overrides.is_empty() {
            if let Some(base) = Arc::get_mut(&mut self.base) {
                base.insert(id, track);
                return;
            }
        }
        self.overrides.insert(id, track);
    }
}

impl std::ops::Index<&str> for TimelineTrackMap {
    type Output = Arc<TimelineTrack>;
    fn index(&self, id: &str) -> &Self::Output {
        self.get(id).expect("no entry found for track id")
    }
}

impl std::ops::Index<&String> for TimelineTrackMap {
    type Output = Arc<TimelineTrack>;
    fn index(&self, id: &String) -> &Self::Output {
        self.get(id.as_str()).expect("no entry found for track id")
    }
}

/// Ordered channels shared by snapshots, with sparse updates for live curve ranges.
#[derive(Debug, Clone, Default)]
pub struct TimelineChannels {
    base: Arc<Vec<TimelineChannel>>,
    updated: HashMap<usize, TimelineChannel>,
}

impl TimelineChannels {
    pub fn len(&self) -> usize {
        self.base.len()
    }

    pub fn is_empty(&self) -> bool {
        self.base.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&TimelineChannel> {
        self.updated.get(&index).or_else(|| self.base.get(index))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &TimelineChannel> + DoubleEndedIterator {
        self.base
            .iter()
            .enumerate()
            .map(|(index, channel)| self.updated.get(&index).unwrap_or(channel))
    }

    fn update(&mut self, index: usize, edit: impl FnOnce(&mut TimelineChannel)) {
        if self.updated.is_empty()
            && let Some(base) = Arc::get_mut(&mut self.base)
        {
            edit(&mut base[index]);
        } else {
            edit(
                self.updated
                    .entry(index)
                    .or_insert_with(|| self.base[index].clone()),
            );
        }
    }

    fn push(&mut self, channel: TimelineChannel) {
        Arc::make_mut(&mut self.base).push(channel);
    }
}

impl std::ops::Index<usize> for TimelineChannels {
    type Output = TimelineChannel;

    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).expect("invalid timeline channel index")
    }
}

#[derive(Debug, Clone)]
pub struct TimelineProjection {
    pub clip_id: String,
    pub duration: f64,
    pub display_end: f64,
    pub fps: f32,
    pub restricted_beziers: bool,
    pub editable: bool,
    pub channels: Arc<TimelineChannels>,
    channel_indices: Arc<HashMap<TimelineChannelId, usize>>,
    pub tracks: TimelineTrackMap,
    pub events: zipzi_core::SharedVec<MotionEvent>,
    pub rows: Arc<Vec<TimelineRow>>,
    bone_preview: Option<Arc<TimelineBonePreview>>,
}

struct TimelineBonePreview {
    model: zipzi_core::state::DocumentState,
    bone_slots: HashMap<String, usize>,
    clip: MotionClip,
    sample: std::sync::Mutex<BonePreviewSample>,
}

impl std::fmt::Debug for TimelineBonePreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineBonePreview")
            .field("motion", &self.clip.id)
            .finish_non_exhaustive()
    }
}

struct BonePreviewSample {
    preview: MotionEditingPreview,
    time: Option<f32>,
    locals: Vec<zipzi_core::skeleton::BoneLocal>,
}

impl TimelineBonePreview {
    fn new(model: &zipzi_core::state::DocumentState, clip: &MotionClip) -> Option<Self> {
        let rig = model.rig()?;
        if !model.scene_binding_order().iter().any(|id| {
            let binding = model.scene_binding(id).expect("ordered scene binding");
            matches!(binding.track, zipzi_core::SceneTrack::Bone { .. })
                && !binding.track.is_empty()
        }) {
            return None;
        }
        Some(Self {
            model: model.clone(),
            bone_slots: rig
                .bones
                .iter()
                .enumerate()
                .map(|(index, bone)| (bone.id.clone(), index))
                .collect(),
            clip: clip.clone(),
            sample: std::sync::Mutex::new(BonePreviewSample {
                preview: MotionEditingPreview::new(model),
                time: None,
                locals: vec![],
            }),
        })
    }

    fn local(&self, bone: &str, time: f32) -> Result<zipzi_core::skeleton::BoneLocal> {
        let mut sample = self
            .sample
            .lock()
            .map_err(|_| anyhow::anyhow!("Bone preview lock poisoned"))?;
        if sample.time != Some(time) {
            let snapshot = sample.preview.sample_clip(Some(&self.clip), time)?;
            sample.locals = zipzi_core::evaluation::sample_bone_base(&self.model, |id| {
                snapshot.parameters.get(id).copied()
            })?;
            sample.time = Some(time);
        }
        Ok(sample.locals[self.bone_slots[bone]])
    }
}

fn bone_curve_range(curve: &ScalarCurve, channel: BoneChannel) -> (f32, f32) {
    let neutral = channel.neutral();
    let mut range = (
        neutral.min(curve.initial.value),
        neutral.max(curve.initial.value),
    );
    let mut start = curve.initial;
    for segment in curve.segments.iter() {
        for point in segment.samples(start).chain(std::iter::once(segment.end)) {
            range = (range.0.min(point.value), range.1.max(point.value));
        }
        start = segment.end;
    }
    range
}

impl TimelineProjection {
    /// Numeric channel edits keep key identities, times and row layout intact.
    /// Share that structure and every unchanged track with earlier projections.
    pub(crate) fn with_value_changes(
        &self,
        previous: &MotionClip,
        next: &MotionClip,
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
            if before.initial == track.initial && Arc::ptr_eq(&before.segments, &track.segments) {
                continue;
            }
            if self.bone_preview.is_some() {
                return None;
            }
            let existing = self.tracks.get(&track.id)?;
            let points: Vec<_> = track.keys().collect();
            if points.len() != existing.keys.len()
                || points.iter().zip(&existing.keys).any(|(point, key)| {
                    point.id != key.reference.key_id || f64::from(point.time) != key.time
                })
            {
                return None;
            }
            let mut changed = (**existing).clone();
            let curve = CompiledCurve::from_track(track, next.fps);
            let monotonic: Vec<_> = curve
                .segments
                .iter()
                .enumerate()
                .map(|(i, segment)| match segment {
                    zipzi_animation::CompiledSegment::Bezier {
                        control1,
                        control2,
                        end,
                    } if !next.restricted_beziers => motion_bezier_time_is_monotonic(
                        points[i].time,
                        control1.time,
                        control2.time,
                        end.time,
                    ),
                    _ => true,
                })
                .collect();
            for (i, (point, key)) in points.iter().zip(&mut changed.keys).enumerate() {
                key.value = point.value;
                key.outgoing = track.segments.get(i).map(|s| curve_interpolation(&s.curve));
                key.preset = track.segments.get(i).and_then(|s| match s.curve {
                    MotionCurve::Bezier { preset, .. } => preset,
                    _ => None,
                });
                key.frame_step = track
                    .segments
                    .get(i)
                    .map_or(Default::default(), |s| s.frame_step);
                key.outgoing_split_editable =
                    changed.editable && monotonic.get(i).copied().unwrap_or(false);
                key.time_editable = changed.editable
                    && (i == 0 || monotonic[i - 1])
                    && monotonic.get(i).copied().unwrap_or(true);
            }
            changed.curve = Some(curve);
            result.tracks.insert(track.id.clone(), Arc::new(changed));
        }
        match (&previous.skeletal, &next.skeletal) {
            (None, None) => {}
            (Some(prev_sk), Some(next_sk)) => {
                if !Arc::ptr_eq(&prev_sk.channels, &next_sk.channels) {
                    let old_c = &prev_sk.channels;
                    let new_c = &next_sk.channels;
                    if old_c.scalars.len() != new_c.scalars.len()
                        || old_c.attachments != new_c.attachments
                        || old_c.physics_resets != new_c.physics_resets
                        || old_c.draw_order != new_c.draw_order
                        || old_c.sequences != new_c.sequences
                        || old_c.deforms != new_c.deforms
                        || old_c.source_deforms != new_c.source_deforms
                    {
                        return None;
                    }
                    for (before, track) in old_c.scalars.iter().zip(&new_c.scalars) {
                        if before.id != track.id
                            || before.target != track.target
                            || before.channel != track.channel
                        {
                            return None;
                        }
                        if before.initial_key_id == track.initial_key_id
                            && before.curve.initial == track.curve.initial
                            && Arc::ptr_eq(&before.curve.segments, &track.curve.segments)
                        {
                            continue;
                        }
                        let Channel::Bone(bone_channel) = track.channel else {
                            return None;
                        };
                        let existing = self.tracks.get(&track.id)?;
                        let points: Vec<_> = track.keys().collect();
                        if points.len() != existing.keys.len()
                            || points.iter().zip(&existing.keys).any(|((id, point), key)| {
                                *id != key.reference.key_id || f64::from(point.time) != key.time
                            })
                        {
                            return None;
                        }
                        let mut changed = (**existing).clone();
                        for ((_, point), key) in points.iter().zip(&mut changed.keys) {
                            key.value = point.value;
                        }
                        for (index, segment) in track.curve.segments.iter().enumerate() {
                            let key = &mut changed.keys[index];
                            key.outgoing_sampled = !segment.stepped && segment.has_samples();
                            key.outgoing = if key.outgoing_sampled {
                                None
                            } else if segment.stepped {
                                Some(MotionInterpolation::Stepped)
                            } else {
                                Some(MotionInterpolation::Linear)
                            };
                        }
                        changed.bone_curve = Some(track.curve.clone());
                        let range = Some(bone_curve_range(&track.curve, bone_channel));
                        let index = result.channel_index(&existing.channel)?;
                        if result.channels[index].curve_range != range {
                            Arc::make_mut(&mut result.channels)
                                .update(index, |channel| channel.curve_range = range);
                        }
                        result.tracks.insert(track.id.clone(), Arc::new(changed));
                    }
                }
            }
            _ => return None,
        }
        Some(result)
    }

    pub fn new(document: &crate::Document, clip_id: &str) -> Result<Self> {
        let clip = document
            .motion_definition(clip_id)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        Self::from_clip(document, &clip)
    }
    pub(crate) fn from_clip(document: &crate::Document, clip: &MotionClip) -> Result<Self> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.timeline_full_projection");
        let model = document.model();
        let mut result = Self {
            clip_id: clip.id.clone(),
            duration: f64::from(clip.duration),
            display_end: f64::from(clip.duration),
            fps: clip.fps,
            restricted_beziers: clip.restricted_beziers,
            editable: !clip.has_extensions(),
            channels: Arc::default(),
            channel_indices: Arc::new(HashMap::new()),
            tracks: TimelineTrackMap::default(),
            events: clip.events.clone(),
            rows: Arc::new(vec![]),
            bone_preview: TimelineBonePreview::new(&model, clip).map(Arc::new),
        };
        // Preserve execution order within a channel while grouping targets once.
        let mut tracks_by_channel = HashMap::<_, Vec<_>>::new();
        let mut bone_tracks = HashMap::new();
        let mut mesh_deforms = HashMap::new();
        let mut skeletal_rows = Vec::new();
        for track in clip.all_tracks() {
            match track {
                MotionTrackView::Curve(curve) => tracks_by_channel
                    .entry(TimelineChannelId::from_target(&curve.target))
                    .or_default()
                    .push(curve.id.clone()),
                MotionTrackView::MeshDeform(id, deform) => {
                    mesh_deforms.insert(id, deform);
                }
                MotionTrackView::Scalar(scalar) => {
                    if let Channel::Bone(channel) = scalar.channel {
                        bone_tracks.insert((scalar.target.as_str(), channel), scalar);
                    } else {
                        skeletal_rows.push(track);
                    }
                }
                _ => skeletal_rows.push(track),
            }
        }
        let parameters = document.parameters();
        for parameter in &parameters {
            let runtime_id = model.parameter(&parameter.id).unwrap().runtime_id.clone();
            result.add_channel(
                &mut tracks_by_channel,
                TimelineChannelId::Parameter(parameter.id.clone()),
                parameter.name.clone(),
                runtime_id,
                Some((parameter.minimum, parameter.maximum)),
                parameter.default_value,
                vec![],
            );
        }
        result.add_channel(
            &mut tracks_by_channel,
            TimelineChannelId::Model("Opacity".into()),
            "Opacity".into(),
            "Opacity".into(),
            Some((0., 1.)),
            1.,
            vec![],
        );
        for name in MOTION_EFFECT_GROUPS {
            if model
                .model3_settings()
                .parameter_group_named(name)
                .is_some()
                || tracks_by_channel.contains_key(&TimelineChannelId::Model(name.into()))
            {
                result.add_channel(
                    &mut tracks_by_channel,
                    TimelineChannelId::Model(name.into()),
                    name.into(),
                    name.into(),
                    Some((0., 1.)),
                    if name == "EyeBlink" { 1. } else { 0. },
                    vec![],
                );
            }
        }
        for id in model.part_order() {
            let part = model.part(id).unwrap();
            result.add_channel(
                &mut tracks_by_channel,
                TimelineChannelId::PartOpacity(id.clone()),
                part.name.clone(),
                part.runtime_id.clone(),
                Some((0., 1.)),
                1.,
                if model.pose().is_none() {
                    vec![TimelineDiagnostic::PartOpacityWithoutPose]
                } else {
                    vec![]
                },
            );
        }
        for track in clip.display_tracks() {
            let id = TimelineChannelId::from_target(&track.target);
            if result.channel(&id).is_none() {
                let (name, diagnostic) = match &id {
                    TimelineChannelId::Model(id) => {
                        (id.clone(), TimelineDiagnostic::UnsupportedModelChannel)
                    }
                    TimelineChannelId::Unresolved { runtime_id, .. } => {
                        (runtime_id.clone(), TimelineDiagnostic::UnresolvedTarget)
                    }
                    _ => unreachable!("validated model target"),
                };
                result.add_channel(
                    &mut tracks_by_channel,
                    id,
                    name.clone(),
                    name,
                    None,
                    0.,
                    vec![diagnostic],
                );
            }
        }
        for track in clip.display_tracks() {
            let channel = TimelineChannelId::from_target(&track.target);
            let editable = result.channel(&channel).unwrap().editable;
            let all: Vec<_> = track.keys().collect();
            let monotonic: Vec<_> = track
                .segments
                .iter()
                .enumerate()
                .map(|(i, segment)| match segment {
                    MotionSegment {
                        end,
                        curve:
                            MotionCurve::Bezier {
                                control1, control2, ..
                            },
                        ..
                    } if !clip.restricted_beziers => motion_bezier_time_is_monotonic(
                        all[i].time,
                        control1.time,
                        control2.time,
                        end.time,
                    ),
                    _ => true,
                })
                .collect();
            let keys: Vec<_> = all
                .iter()
                .enumerate()
                .map(|(i, key)| TimelineKey {
                    outgoing_sampled: false,
                    reference: TimelineKeyRef {
                        clip_id: clip.id.clone(),
                        track_id: track.id.clone(),
                        key_id: key.id.clone(),
                    },
                    time: f64::from(key.time),
                    value: key.value,
                    preset: track.segments.get(i).and_then(|s| match s.curve {
                        MotionCurve::Bezier { preset, .. } => preset,
                        _ => None,
                    }),
                    frame_step: track
                        .segments
                        .get(i)
                        .map_or(Default::default(), |s| s.frame_step),
                    outgoing_locked: track.segments.get(i).is_some_and(|segment| {
                        zipzi_core::document::motion_interval_lock(
                            model.editor_state(),
                            &clip.id,
                            &track.id,
                            &key.id,
                            &segment.end.id,
                        )
                        .is_some()
                    }),
                    outgoing: track.segments.get(i).map(|segment| match segment {
                        MotionSegment {
                            curve: MotionCurve::Linear {},
                            ..
                        } => MotionInterpolation::Linear,
                        MotionSegment {
                            curve: MotionCurve::AutoSmooth {},
                            ..
                        } => MotionInterpolation::AutoSmooth,
                        MotionSegment {
                            curve: MotionCurve::Bezier { .. },
                            ..
                        } => MotionInterpolation::Bezier,
                        MotionSegment {
                            curve: MotionCurve::Stepped {},
                            ..
                        } => MotionInterpolation::Stepped,
                        MotionSegment {
                            curve: MotionCurve::InverseStepped {},
                            ..
                        } => MotionInterpolation::InverseStepped,
                    }),
                    time_editable: editable
                        && (i == 0 || monotonic[i - 1])
                        && monotonic.get(i).copied().unwrap_or(true),
                    outgoing_split_editable: editable && monotonic.get(i).copied().unwrap_or(false),
                })
                .collect();
            result.display_end = result.display_end.max(f64::from(all.last().unwrap().time));
            if monotonic.iter().any(|value| !value) {
                let index = result.channel_indices[&channel];
                Arc::make_mut(&mut result.channels).update(index, |channel| {
                    channel
                        .diagnostics
                        .push(TimelineDiagnostic::NonMonotonicBezier);
                });
            }
            result.tracks.insert(
                track.id.clone(),
                Arc::new(TimelineTrack {
                    id: track.id.clone(),
                    channel,
                    key_indices: keys
                        .iter()
                        .enumerate()
                        .map(|(index, key)| (key.reference.key_id.clone(), index))
                        .collect(),
                    keys,
                    editable,
                    curve: Some(CompiledCurve::from_track(track, clip.fps)),
                    bone_curve: None,
                }),
            );
        }
        let layout =
            crate::ParameterLayout::new(&document.parameter_groups(), &parameters, "Ungrouped");
        for row in layout.rows() {
            match row {
                crate::ParameterRow::Group {
                    id, name, depth, ..
                } => Arc::make_mut(&mut result.rows).push(TimelineRow::group(
                    TimelineRowId::Group(id.clone()),
                    name.clone(),
                    *depth,
                )),
                crate::ParameterRow::Parameter { index, depth } => result.append_channel(
                    &TimelineChannelId::Parameter(parameters[*index].id.clone()),
                    *depth,
                ),
            }
        }
        for (category, name) in [
            (TimelineCategory::Model, "Model channels"),
            (TimelineCategory::Parts, "Part opacity"),
            (TimelineCategory::Unresolved, "Unresolved channels"),
        ] {
            let ids: Vec<_> = result
                .channels
                .iter()
                .filter(|c| {
                    matches!(
                        (&c.id, category),
                        (TimelineChannelId::Model(_), TimelineCategory::Model)
                            | (TimelineChannelId::PartOpacity(_), TimelineCategory::Parts)
                            | (
                                TimelineChannelId::Unresolved { .. },
                                TimelineCategory::Unresolved
                            )
                    )
                })
                .map(|c| c.id.clone())
                .collect();
            if !ids.is_empty() {
                Arc::make_mut(&mut result.rows).push(TimelineRow::group(
                    TimelineRowId::Category(category),
                    name.into(),
                    0,
                ));
                for id in ids {
                    result.append_channel(&id, 1);
                }
            }
        }
        if model.rig().is_some() {
            result.append_skeletal_tracks(&model, &bone_tracks, skeletal_rows);
        } else if let Some(track @ MotionTrackView::DrawOrder(_)) = skeletal_rows
            .into_iter()
            .find(|t| matches!(t, MotionTrackView::DrawOrder(_)) && t.keys().len() != 0)
        {
            result.append_skeletal_track(
                &model,
                track.id(),
                "Draw order".into(),
                false,
                track.keys().map(|k| (k.id, k.time, 0.)),
            );
        }
        result.append_mesh_deforms(&model, clip, &mesh_deforms);
        Arc::make_mut(&mut result.rows).push(TimelineRow::group(
            TimelineRowId::Events,
            "Events".into(),
            0,
        ));
        result.events.sort_by(|a, b| a.time.total_cmp(&b.time));
        Ok(result)
    }

    fn append_mesh_deforms(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        clip: &MotionClip,
        deforms: &HashMap<&str, &SkeletalKeyTrack<DeformKey>>,
    ) {
        let meshes = model
            .mesh_order()
            .iter()
            .filter_map(|id| model.mesh(id))
            .filter(|mesh| !mesh.vertex_ids.is_empty());
        for (index, mesh) in meshes.enumerate() {
            if index == 0 {
                Arc::make_mut(&mut self.rows).push(TimelineRow::group(
                    TimelineRowId::Category(TimelineCategory::MeshDeforms),
                    "Mesh deform".into(),
                    0,
                ));
            }
            let track = deforms.get(mesh.id.as_str()).copied();
            let channel = TimelineChannel {
                id: TimelineChannelId::MeshDeform(mesh.id.clone()),
                name: mesh.name.clone(),
                runtime_id: mesh.runtime_id.clone(),
                range: None,
                curve_range: None,
                default_value: 0.,
                tracks: track.into_iter().map(|track| track.id.clone()).collect(),
                editable: self.editable
                    && !model.editor_state().get(&clip.id).locked
                    && track.is_none_or(|track| !model.editor_state().get(&track.id).locked),
                diagnostics: vec![],
            };
            if let Some(track) = track {
                self.append_projected_skeletal_track(
                    model,
                    channel,
                    &track.id,
                    true,
                    None,
                    track.keys.iter().map(|key| (key.id.as_str(), key.time, 0.)),
                );
            } else {
                let id = channel.id.clone();
                self.push_channel(channel);
                self.append_channel(&id, 1);
            }
        }
    }

    fn append_skeletal_tracks(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        bones: &HashMap<(&str, BoneChannel), &ScalarTrack>,
        rows: Vec<MotionTrackView<'_>>,
    ) {
        Arc::make_mut(&mut self.rows).push(TimelineRow::group(
            TimelineRowId::Category(TimelineCategory::Skeletal),
            "Skeleton".into(),
            0,
        ));
        let rig = model.rig().expect("validated skeletal motion");
        for bone in &rig.bones {
            for channel in BoneChannel::ALL {
                let track = bones.get(&(bone.id.as_str(), channel)).copied();
                let id = TimelineChannelId::Bone {
                    bone_id: bone.id.clone(),
                    channel,
                };
                let channel = TimelineChannel {
                    id: id.clone(),
                    name: format!(
                        "{} · {}",
                        bone.name,
                        skeletal_channel_label(Channel::Bone(channel))
                    ),
                    runtime_id: String::new(),
                    range: None,
                    curve_range: track.map(|track| bone_curve_range(&track.curve, channel)),
                    default_value: channel.value(bone.setup),
                    tracks: track.into_iter().map(|track| track.id.clone()).collect(),
                    editable: self.editable
                        && !model.editor_state().get(&self.clip_id).locked
                        && track.is_none_or(|track| !model.editor_state().get(&track.id).locked),
                    diagnostics: vec![],
                };
                if let Some(track) = track {
                    self.append_projected_skeletal_track(
                        model,
                        channel,
                        &track.id,
                        true,
                        Some(track.curve.clone()),
                        track
                            .keys()
                            .map(|(id, point)| (id, point.time, point.value)),
                    );
                } else {
                    self.push_channel(channel);
                    self.append_channel(&id, 1);
                }
            }
        }
        for track in rows {
            let mut keys = track.keys().peekable();
            if keys.peek().is_none() {
                continue;
            }
            let name = match track {
                MotionTrackView::Scalar(scalar) => {
                    let owner = match scalar.channel {
                        Channel::Bone(_) => continue,
                        Channel::Constraint(_) => rig
                            .constraints
                            .iter()
                            .find(|c| c.id == scalar.target)
                            .map(|c| &c.name),
                        _ => rig
                            .slots
                            .iter()
                            .find(|s| s.id == scalar.target)
                            .map(|s| &s.name),
                    }
                    .unwrap_or(&scalar.target);
                    format!("{owner} · {}", skeletal_channel_label(scalar.channel))
                }
                MotionTrackView::Attachment(attachment) => {
                    let name = rig
                        .slots
                        .iter()
                        .find(|s| s.id == attachment.slot)
                        .map_or(attachment.slot.as_str(), |s| &s.name);
                    format!("{name} · Attachment")
                }
                MotionTrackView::DrawOrder(_) => "Draw order".into(),
                MotionTrackView::PhysicsReset(id, _) => {
                    let name = rig
                        .constraints
                        .iter()
                        .find(|c| c.id == id)
                        .map_or(id, |c| &c.name);
                    format!("{name} · Physics reset")
                }
                MotionTrackView::Sequence(id, _) | MotionTrackView::SourceDeform(id, _) => {
                    let name = rig.slot_member(id).map_or(id, |(_, member)| member.name());
                    let channel = if matches!(track, MotionTrackView::Sequence(..)) {
                        "Sequence"
                    } else {
                        "Deform"
                    };
                    format!("{name} · {channel}")
                }
                // Mesh deforms have their own rows, including empty authorable channels.
                MotionTrackView::MeshDeform(..) | MotionTrackView::Curve(_) => continue,
            };
            self.append_skeletal_track(
                model,
                track.id(),
                name,
                track.protects_adjacent_intervals(),
                keys.map(|key| (key.id, key.time, key.value.unwrap_or_default())),
            );
        }
    }

    fn append_skeletal_track<'a>(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        id: &str,
        name: String,
        protect_adjacent_intervals: bool,
        points: impl Iterator<Item = (&'a str, f32, f32)>,
    ) {
        self.append_projected_skeletal_track(
            model,
            TimelineChannel {
                id: TimelineChannelId::Skeletal(id.into()),
                name,
                runtime_id: String::new(),
                range: None,
                curve_range: None,
                default_value: 0.,
                tracks: vec![id.into()],
                editable: false,
                diagnostics: vec![],
            },
            id,
            protect_adjacent_intervals,
            None,
            points,
        );
    }

    fn append_projected_skeletal_track<'a>(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        channel: TimelineChannel,
        id: &str,
        protect_adjacent_intervals: bool,
        bone_curve: Option<ScalarCurve>,
        points: impl Iterator<Item = (&'a str, f32, f32)>,
    ) {
        let track_unlocked = self.editable
            && ![self.clip_id.as_str(), id]
                .into_iter()
                .any(|id| model.editor_state().get(id).locked);
        let mut keys: Vec<_> = points
            .map(|(key, time, value)| TimelineKey {
                reference: TimelineKeyRef {
                    clip_id: self.clip_id.clone(),
                    track_id: id.into(),
                    key_id: key.into(),
                },
                time: f64::from(time),
                value,
                outgoing: None,
                outgoing_sampled: false,
                preset: None,
                frame_step: Default::default(),
                outgoing_locked: false,
                time_editable: track_unlocked && !model.editor_state().get(key).locked,
                outgoing_split_editable: false,
            })
            .collect();
        if let Some(curve) = &bone_curve {
            for (index, segment) in curve.segments.iter().enumerate() {
                let [key, end] = &mut keys[index..index + 2] else {
                    unreachable!()
                };
                key.outgoing_locked = !key.time_editable || !end.time_editable;
                key.outgoing_sampled = !segment.stepped && segment.has_samples();
                key.outgoing = if key.outgoing_sampled {
                    None
                } else if segment.stepped {
                    Some(MotionInterpolation::Stepped)
                } else {
                    Some(MotionInterpolation::Linear)
                };
            }
        }
        if protect_adjacent_intervals && track_unlocked {
            let mut previous_locked = false;
            let mut iter = keys.iter_mut().peekable();
            while let Some(key) = iter.next() {
                let locked = !key.time_editable;
                key.time_editable &=
                    !previous_locked && iter.peek().is_none_or(|next| next.time_editable);
                previous_locked = locked;
            }
        }
        self.display_end = self.display_end.max(keys.last().map_or(0., |key| key.time));
        let key_indices = keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key.reference.key_id.clone(), index))
            .collect();
        let channel_id = channel.id.clone();
        let editable = channel.editable;
        self.push_channel(channel);
        self.tracks.insert(
            id.into(),
            Arc::new(TimelineTrack {
                id: id.into(),
                channel: channel_id.clone(),
                keys,
                key_indices,
                editable,
                curve: None,
                bone_curve,
            }),
        );
        self.append_channel(&channel_id, 1);
    }

    fn push_channel(&mut self, channel: TimelineChannel) {
        let index = self.channels.len();
        Arc::make_mut(&mut self.channel_indices).insert(channel.id.clone(), index);
        Arc::make_mut(&mut self.channels).push(channel);
    }

    fn add_channel(
        &mut self,
        tracks_by_channel: &mut HashMap<TimelineChannelId, Vec<String>>,
        id: TimelineChannelId,
        name: String,
        runtime_id: String,
        range: Option<(f32, f32)>,
        default_value: f32,
        mut diagnostics: Vec<TimelineDiagnostic>,
    ) {
        if !self.editable {
            diagnostics.push(TimelineDiagnostic::OpaqueClip);
        }
        let editable = self.editable
            && !matches!(&id, TimelineChannelId::Unresolved { .. })
            && !matches!(&id, TimelineChannelId::Model(id) if !supported_model_motion_channel(id));
        let tracks = tracks_by_channel.remove(&id).unwrap_or_default();
        self.push_channel(TimelineChannel {
            id,
            name,
            runtime_id,
            range,
            curve_range: range,
            default_value,
            tracks,
            editable,
            diagnostics,
        });
    }
    fn append_channel(&mut self, id: &TimelineChannelId, depth: usize) {
        let channel = self.channel(id).unwrap();
        let name = channel.name.clone();
        let tracks = channel.tracks.clone();
        let track_id = (tracks.len() == 1).then(|| tracks[0].clone());
        let keys = track_id.as_ref().map_or_else(Vec::new, |id| {
            self.tracks[id]
                .keys
                .iter()
                .map(|k| k.reference.clone())
                .collect()
        });
        Arc::make_mut(&mut self.rows).push(TimelineRow {
            id: TimelineRowId::Channel(id.clone()),
            name,
            depth,
            channel: Some(id.clone()),
            track_id,
            keys,
            summary: vec![],
        });
        if tracks.len() > 1 {
            for (index, track) in tracks.into_iter().enumerate() {
                Arc::make_mut(&mut self.rows).push(TimelineRow {
                    id: TimelineRowId::Track(track.clone()),
                    name: format!("Track {}", index + 1),
                    depth: depth + 1,
                    channel: Some(id.clone()),
                    track_id: Some(track.clone()),
                    keys: self.tracks[&track]
                        .keys
                        .iter()
                        .map(|key| key.reference.clone())
                        .collect(),
                    summary: vec![],
                });
            }
        }
    }
    pub fn channel(&self, id: &TimelineChannelId) -> Option<&TimelineChannel> {
        self.channels.get(self.channel_index(id)?)
    }
    pub fn channel_index(&self, id: &TimelineChannelId) -> Option<usize> {
        self.channel_indices.get(id).copied()
    }
    pub fn display_handles(&self, end: &TimelineKeyRef) -> Option<TimelineBezierHandles> {
        use zipzi_animation::CompiledCurve;
        let track = self.tracks.get(&end.track_id)?;
        self.key(end)?;
        let index = track.key_indices[&end.key_id].checked_sub(1)?;
        let CompiledCurve { segments, .. } = track.curve.as_ref()?;
        let zipzi_animation::CompiledSegment::Bezier {
            control1,
            control2,
            end: point,
        } = segments[index]
        else {
            return None;
        };
        let (mut control1, mut control2) = (control1, control2);
        if self.restricted_beziers {
            let start = track.keys[index].time;
            let span = f64::from(point.time) - start;
            control1.time = (start + span / 3.) as f32;
            control2.time = (f64::from(point.time) - span / 3.) as f32;
        }
        Some(TimelineBezierHandles {
            control1,
            control2,
            horizontal_editable: !self.restricted_beziers
                && track.keys[index].outgoing_split_editable
                && !track.keys[index].outgoing_locked,
            value_editable: track.keys[index].outgoing_split_editable
                && !track.keys[index].outgoing_locked,
        })
    }
    pub fn key(&self, key: &TimelineKeyRef) -> Option<&TimelineKey> {
        if key.clip_id != self.clip_id {
            return None;
        }
        let track = self.tracks.get(&key.track_id)?;
        track.keys.get(*track.key_indices.get(&key.key_id)?)
    }

    /// Convert an authored contribution into the local value shown by the Timeline.
    pub fn key_input_value(&self, key: &TimelineKey) -> Result<f32> {
        let track = &self.tracks[&key.reference.track_id];
        if let TimelineChannelId::Bone { channel, .. } = track.channel {
            let base = self.bone_base(self.channel(&track.channel).unwrap(), key.time as f32)?;
            Ok(channel.compose(base, key.value))
        } else {
            Ok(key.value)
        }
    }

    fn bone_base(&self, channel: &TimelineChannel, time: f32) -> Result<f32> {
        match (&channel.id, &self.bone_preview) {
            (TimelineChannelId::Bone { bone_id, channel }, Some(preview)) => {
                Ok(channel.value(preview.local(bone_id, time)?))
            }
            _ => Ok(channel.default_value),
        }
    }

    pub fn bone_contribution(
        &self,
        channel: &TimelineChannel,
        time: f32,
        value: f32,
    ) -> Result<f32> {
        let TimelineChannelId::Bone {
            channel: component, ..
        } = channel.id
        else {
            return Ok(value);
        };
        component
            .contribution(self.bone_base(channel, time)?, value)
            .ok_or_else(|| anyhow::anyhow!("Cannot express this value relative to the bone pose"))
    }
    pub fn raw_value(
        &self,
        channel_id: &TimelineChannelId,
        track_id: Option<&str>,
        time: f64,
    ) -> Result<f32> {
        ensure!(
            time.is_finite() && (time as f32).is_finite(),
            "Invalid sample time"
        );
        let channel = self
            .channel(channel_id)
            .ok_or_else(|| anyhow::anyhow!("Missing channel"))?;
        let track_id = match track_id {
            Some(id) => {
                ensure!(
                    channel.tracks.iter().any(|track| track == id),
                    "Track belongs to another channel"
                );
                Some(id)
            }
            None => {
                ensure!(
                    channel.tracks.len() <= 1,
                    "Select a concrete track for a duplicate target"
                );
                channel.tracks.first().map(String::as_str)
            }
        };
        match track_id {
            None => self.bone_base(channel, time as f32),
            Some(id) => {
                if let TimelineChannelId::Bone {
                    channel: component, ..
                } = channel.id
                {
                    let curve = self.tracks[id]
                        .bone_curve
                        .as_ref()
                        .expect("bone channel curve");
                    let sampled = zipzi_animation::skeletal::sample_scalar_curve(
                        curve,
                        time as f32,
                        component.neutral(),
                    );
                    return Ok(component.compose(self.bone_base(channel, time as f32)?, sampled));
                }
                let curve = self.tracks[id]
                    .curve
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("This track has no scalar graph"))?;
                Ok(sample_motion_curve(
                    curve,
                    time as f32,
                    self.restricted_beziers,
                ))
            }
        }
    }
    pub fn visible_rows(&self, view: &TimelineViewState) -> Vec<TimelineRow> {
        let search = view.search.trim().to_lowercase();
        let empty = self.tracks.is_empty();
        let matches: HashSet<_> = self
            .channels
            .iter()
            .filter(|channel| channel.id.visible_in(view.mode))
            .filter(|channel| {
                if !search.is_empty() {
                    channel.name.to_lowercase().contains(&search)
                        || channel.runtime_id.to_lowercase().contains(&search)
                } else {
                    empty || view.filter == TimelineFilter::All || !channel.tracks.is_empty()
                }
            })
            .map(|channel| &channel.id)
            .collect();
        let mut included: Vec<_> = self
            .rows
            .iter()
            .map(|row| {
                row.id == TimelineRowId::Events
                    || row.channel.as_ref().is_some_and(|id| matches.contains(id))
            })
            .collect();
        let mut parents: Vec<usize> = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            while parents
                .last()
                .is_some_and(|&p| self.rows[p].depth >= row.depth)
            {
                parents.pop();
            }
            if included[i] {
                for &p in &parents {
                    included[p] = true;
                }
            }
            parents.push(i);
        }
        let mut result = Vec::new();
        let mut hidden_depth = None;
        for (i, row) in self.rows.iter().enumerate() {
            if !included[i] {
                continue;
            }
            if hidden_depth.is_some_and(|depth| row.depth > depth) {
                continue;
            }
            hidden_depth = None;
            let mut row = row.clone();
            if search.is_empty() && view.collapsed.contains(&row.id) {
                hidden_depth = Some(row.depth);
                let mut points: Vec<_> = self.rows[i + 1..]
                    .iter()
                    .enumerate()
                    .take_while(|(_, child)| child.depth > row.depth)
                    .filter(|(offset, _)| included[i + 1 + offset])
                    .flat_map(|(_, child)| &child.keys)
                    .filter_map(|key| self.key(key))
                    .collect();
                points.sort_by(|a, b| a.time.total_cmp(&b.time));
                for point in points {
                    if let Some(last) = row
                        .summary
                        .last_mut()
                        .filter(|last| last.time == point.time)
                    {
                        last.keys.push(point.reference.clone());
                    } else {
                        row.summary.push(TimelineSummary {
                            time: point.time,
                            keys: vec![point.reference.clone()],
                        });
                    }
                }
            }
            result.push(row);
        }
        result
    }
}

fn skeletal_channel_label(channel: zipzi_core::skeleton::Channel) -> String {
    use zipzi_core::skeleton::{BoneChannel as Bone, Channel};
    match channel {
        Channel::Bone(Bone::X) => "Position X".into(),
        Channel::Bone(Bone::Y) => "Position Y".into(),
        Channel::Bone(Bone::Rotation) => "Rotation".into(),
        Channel::Bone(Bone::ScaleX) => "Scale X".into(),
        Channel::Bone(Bone::ScaleY) => "Scale Y".into(),
        Channel::Bone(Bone::ShearX) => "Shear X".into(),
        Channel::Bone(Bone::ShearY) => "Shear Y".into(),
        Channel::Constraint(channel) => format!("{channel:?}"),
        Channel::SlotRed => "Red".into(),
        Channel::SlotGreen => "Green".into(),
        Channel::SlotBlue => "Blue".into(),
        Channel::SlotAlpha => "Opacity".into(),
    }
}

fn curve_interpolation(curve: &MotionCurve) -> MotionInterpolation {
    match curve {
        MotionCurve::Linear {} => MotionInterpolation::Linear,
        MotionCurve::AutoSmooth {} => MotionInterpolation::AutoSmooth,
        MotionCurve::Bezier { .. } => MotionInterpolation::Bezier,
        MotionCurve::Stepped {} => MotionInterpolation::Stepped,
        MotionCurve::InverseStepped {} => MotionInterpolation::InverseStepped,
    }
}
