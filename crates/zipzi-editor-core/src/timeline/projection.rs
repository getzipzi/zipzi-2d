use zipzi_contract::document::NumericBinding;
use zipzi_core::function::PropertyKey as StateProperty;
mod call_fields;
pub use call_fields::FunctionContribution;
mod curves;
mod skeletal;
pub(super) use skeletal::skeletal_channel_label;

use super::*;
use anyhow::{Result, ensure};
use zipzi_animation::sample_motion_curve;
use zipzi_animation::{CompiledCurve, MotionEditingPreview};
use zipzi_contract::kernel_tasks::ClipSelectionItem;
use zipzi_core::document::MotionTrackView;
use zipzi_core::document::{
    MOTION_EFFECT_GROUPS, MotionClipView, MotionEvent, supported_model_motion_channel,
};
use zipzi_core::evaluation::EvaluationModel;
use zipzi_core::skeleton::{Channel, NumericCurve};
use zipzi_sdk::{MotionInterpolation, MotionIntervalCapabilities};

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

impl TimelineChannel {
    /// Physical input limits also apply to channels with no authored display range.
    pub fn input_range(&self) -> Option<(f32, f32)> {
        match self.id {
            TimelineChannelId::Property(StateProperty::Constraint { channel, .. }) => {
                channel.minimum_key_value().map(|min| (min, f32::MAX))
            }
            _ => self.range,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineKey {
    pub reference: TimelineKeyRef,
    pub time: f64,
    pub value: f32,
    pub outgoing: Option<MotionInterpolation>,
    pub outgoing_sampled: bool,
    pub preset: Option<zipzi_core::document::MotionEasingPreset>,
    pub frame_step: zipzi_core::document::MotionFrameStep,
    pub outgoing_locked: bool,
    pub locked: bool,
    pub time_editable: bool,
    pub outgoing_split_editable: bool,
    pub(super) interval_capabilities: MotionIntervalCapabilities,
}

impl TimelineKey {
    fn new(reference: TimelineKeyRef, time: f32, value: f32) -> Self {
        Self {
            reference,
            time: f64::from(time),
            value,
            outgoing: None,
            outgoing_sampled: false,
            preset: None,
            frame_step: Default::default(),
            outgoing_locked: false,
            locked: false,
            time_editable: false,
            outgoing_split_editable: false,
            interval_capabilities: MotionIntervalCapabilities::ReadOnly,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TimelineBezierHandles {
    pub control1: zipzi_core::document::MotionPoint,
    pub control2: zipzi_core::document::MotionPoint,
    pub horizontal_editable: bool,
    pub value_editable: bool,
    pub supports_alignment: bool,
}
#[derive(Debug, Clone)]
enum TimelineTrackData {
    Timed,
    Sequence,
    Curve(CompiledCurve),
    Skeletal {
        curve: NumericCurve,
        before_first: zipzi_contract::function::BeforeFirst,
        handle_range: Option<(f32, f32)>,
    },
}

#[derive(Debug, Clone)]
pub struct TimelineTrack {
    pub id: String,
    pub channel: TimelineChannelId,
    pub keys: Vec<TimelineKey>,
    pub editable: bool,
    data: TimelineTrackData,
    key_indices: Arc<HashMap<String, usize>>,
}
impl TimelineTrack {
    fn index_keys(keys: &[TimelineKey]) -> Arc<HashMap<String, usize>> {
        Arc::new(
            keys.iter()
                .enumerate()
                .map(|(index, key)| (key.reference.key_id.clone(), index))
                .collect(),
        )
    }

    fn has_key_layout<'a>(&self, points: impl Iterator<Item = (&'a str, f32)>) -> bool {
        points.map(|(id, time)| (id, f64::from(time))).eq(self
            .keys
            .iter()
            .map(|key| (key.reference.key_id.as_str(), key.time)))
    }

    pub(crate) fn copyable(&self) -> bool {
        matches!(
            self.data,
            TimelineTrackData::Curve(_) | TimelineTrackData::Sequence
        )
    }

    pub fn curve(&self) -> Option<&CompiledCurve> {
        match &self.data {
            TimelineTrackData::Curve(curve) => Some(curve),
            _ => None,
        }
    }

    pub fn bone_curve(&self) -> Option<&NumericCurve> {
        match &self.data {
            TimelineTrackData::Skeletal { curve, .. } => Some(curve),
            _ => None,
        }
    }

    pub fn value_before_first(&self, neutral: f32) -> f32 {
        match &self.data {
            TimelineTrackData::Skeletal {
                curve,
                before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                ..
            } => curve.initial.value,
            _ => neutral,
        }
    }

    pub fn bone_handle_range(&self) -> Option<(f32, f32)> {
        match self.data {
            TimelineTrackData::Skeletal { handle_range, .. } => handle_range,
            _ => None,
        }
    }

    pub fn visible_keys(&self, start: f64, end: f64) -> &[TimelineKey] {
        let left = self.keys.partition_point(|key| key.time < start);
        let right = self.keys.partition_point(|key| key.time <= end);
        &self.keys[left.min(right)..right]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineSummary {
    pub time: f64,
    pub keys: Vec<TimelineKeyRef>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineRow {
    pub id: TimelineRowId,
    pub name: String,
    pub depth: usize,
    pub channel: Option<TimelineChannelId>,
    pub track_id: Option<String>,
    pub keys: Vec<TimelineKeyRef>,
    pub summary: Arc<[TimelineSummary]>,
}
impl TimelineRow {
    pub(super) fn group(id: TimelineRowId, name: String, depth: usize) -> Self {
        Self {
            id,
            name,
            depth,
            channel: None,
            track_id: None,
            keys: vec![],
            summary: Arc::from([]),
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
    pub context: FunctionView,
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
    preview_items: Arc<HashMap<TimelineRowId, Arc<[ClipSelectionItem]>>>,
    call_fields: Option<Arc<call_fields::CallFields>>,
    bone_preview: Option<Arc<TimelineBonePreview>>,
    object_summaries: Arc<HashMap<usize, [Arc<[TimelineSummary]>; 2]>>,
}

struct TimelineBonePreview {
    model: zipzi_core::state::DocumentState,
    bone_slots: HashMap<String, usize>,
    clip: MotionClipView,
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
    fn new(model: &zipzi_core::state::DocumentState, clip: &MotionClipView) -> Option<Self> {
        let rig = model.rig()?;
        if !rig.bones.iter().any(|b| b.surface_anchor.is_some())
            && !model.has_character_bone_calls()
            && !model.scene_binding_order().iter().any(|id| {
                let binding = model.scene_binding(id).expect("ordered scene binding");
                matches!(binding.track, zipzi_core::SceneTrack::Bone { .. })
                    && !binding.track.is_empty()
            })
        {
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
            sample.preview.sample_clip(Some(&self.clip), time)?;
            sample.locals = zipzi_core::evaluation::sample_bone_base_with_controls(
                &self.model,
                |id| sample.preview.snapshot().parameters.get(id).copied(),
                sample.preview.control_frame(),
            )?;
            sample.time = Some(time);
        }
        Ok(sample.locals[self.bone_slots[bone]])
    }
}

impl TimelineProjection {
    pub fn new(document: &crate::Document, clip_id: &str) -> Result<Self> {
        let view = document.view();
        let clip = view
            .model()
            .motion(clip_id)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        Ok(Self::from_clip(&view, clip))
    }
    pub(super) fn from_clip(view: &crate::DocumentView, clip: &MotionClipView) -> Self {
        Self::from_motion(view.model(), clip, &view.object_index())
    }

    pub(super) fn from_motion(
        model: &zipzi_core::state::DocumentState,
        clip: &MotionClipView,
        names: &crate::ObjectIndex,
    ) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.timeline_full_projection");
        let source = model
            .motion_source(&clip.id)
            .expect("projected motion has a source");
        let mut axis = source.time.clone();
        axis.domain = zipzi_core::function::Domain::Seconds {
            duration: clip.duration,
            fps: clip.fps,
            restricted_beziers: clip.restricted_beziers,
        };
        let mut result = Self {
            context: FunctionView {
                instance: Some(source.id.clone()),
                path: vec![],
                definition: source.function_id.clone(),
                axis,
                fixed: Default::default(),
            },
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
            preview_items: Arc::default(),
            call_fields: None,
            bone_preview: TimelineBonePreview::new(model, clip).map(Arc::new),
            object_summaries: Arc::default(),
        };
        // Preserve execution order within a channel while grouping targets once.
        let mut tracks_by_channel = HashMap::<_, Vec<_>>::new();
        let mut bone_tracks = HashMap::new();
        let mut mesh_deforms = HashMap::new();
        let mut skeletal_rows = Vec::new();
        let mut selectable = HashSet::new();
        for track in clip.all_tracks() {
            if zipzi_animation::ClipFilter::supports_track(track) {
                selectable.insert(track.id());
            }
            match track {
                MotionTrackView::Numeric(NumericBinding::Motion(curve)) => tracks_by_channel
                    .entry(TimelineChannelId::from_target(&curve.target))
                    .or_default()
                    .push(curve.id.clone()),
                MotionTrackView::MeshDeform(id, deform) => {
                    mesh_deforms.insert(id, deform);
                }
                MotionTrackView::Numeric(NumericBinding::Rig(scalar)) => {
                    if let Channel::Bone(channel) = scalar.channel {
                        bone_tracks.insert((scalar.target.as_str(), channel), scalar);
                    } else {
                        skeletal_rows.push(track);
                    }
                }
                _ => skeletal_rows.push(track),
            }
        }
        use zipzi_core::{function::PropertyKey, state::PropertyHost};
        let properties = model
            .properties(PropertyHost::Motion(&clip.id))
            .expect("projected motion");
        for descriptor in &properties {
            let PropertyKey::Parameter { parameter: id } = &descriptor.key else {
                continue;
            };

            let parameter = model.parameter(id).expect("ordered parameter");
            let mode = descriptor
                .contribution
                .mix_mode()
                .expect("continuous control");
            let (range, _, neutral) = mode.parameter_domain(
                parameter.minimum,
                parameter.maximum,
                parameter.default_value,
            );
            result.add_channel(
                &mut tracks_by_channel,
                TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: id.clone(),
                }),
                if parameter.name.is_empty() {
                    parameter.runtime_id.clone()
                } else {
                    parameter.name.clone()
                },
                parameter.runtime_id.clone(),
                (mode != zipzi_core::function::MixMode::Multiply).then_some(range),
                neutral,
                vec![],
            );
        }
        result.add_channel(
            &mut tracks_by_channel,
            TimelineChannelId::Property(StateProperty::ModelOpacity),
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
        for d in &properties {
            let PropertyKey::PartOpacity { part: id } = &d.key else {
                continue;
            };
            let part = model.part(id).unwrap();
            result.add_channel(
                &mut tracks_by_channel,
                TimelineChannelId::Property(StateProperty::PartOpacity { part: id.clone() }),
                part.name.clone(),
                part.runtime_id.clone(),
                Some((0., 1.)),
                d.neutral.unwrap_or(1.),
                if d.diagnostic.is_some() {
                    vec![TimelineDiagnostic::PartOpacityWithoutPose]
                } else {
                    vec![]
                },
            );
        }
        for descriptor in &properties {
            if let Some((name, runtime, range)) =
                super::parameter_properties::scene_property(model, &descriptor.key)
            {
                result.add_channel(
                    &mut tracks_by_channel,
                    descriptor.key.clone().into(),
                    name,
                    runtime,
                    range,
                    descriptor.neutral.unwrap(),
                    vec![],
                );
                continue;
            }
            let PropertyKey::MeshAppearance { mesh: id, channel } = &descriptor.key else {
                continue;
            };
            let mesh = model.mesh(id).unwrap();
            result.add_channel(
                &mut tracks_by_channel,
                descriptor.key.clone().into(),
                format!("{} · Δ {}", mesh.name, channel.label()),
                mesh.runtime_id.clone(),
                None,
                descriptor.neutral.expect("appearance neutral"),
                vec![],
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
        for property in &properties {
            if let Some(index) = result.channel_index(&property.key.clone().into()) {
                if property.unavailable == Some("OBJECT_LOCKED")
                    || (property.unavailable == Some("BINDING_CONFLICT")
                        && result.channels[index].tracks.is_empty())
                {
                    Arc::make_mut(&mut result.channels)
                        .update(index, |channel| channel.editable = false);
                }
            }
        }
        for track in clip.display_tracks() {
            result.append_curve_track(model, track);
        }
        skeletal_rows.retain(|track| {
            let MotionTrackView::Sequence(id, _) = *track else {
                return true;
            };
            if model.slot_member(id).is_some() {
                return true;
            }
            if let Some(mesh) = model.mesh(id) {
                result.append_skeletal_track(
                    model,
                    Some(crate::ObjectRef::new(crate::ObjectKind::Mesh, id)),
                    track.id(),
                    format!("{} · Sequence", mesh.name),
                    track.protects_adjacent_intervals(),
                    track
                        .keys()
                        .map(|key| (key.id, key.time, key.value.unwrap_or_default())),
                );
            }
            false
        });
        if model.rig().is_some() {
            result.append_skeletal_tracks(model, &properties, &bone_tracks, skeletal_rows);
        } else if let Some(track @ MotionTrackView::DrawOrder(_)) = skeletal_rows
            .into_iter()
            .find(|t| matches!(t, MotionTrackView::DrawOrder(_)) && t.keys().len() != 0)
        {
            result.append_skeletal_track(
                model,
                None,
                track.id(),
                "Draw order".into(),
                false,
                track.keys().map(|k| (k.id, k.time, 0.)),
            );
        }
        result.append_mesh_deforms(model, clip, &properties, &mesh_deforms);
        result.bind_call_fields(model);
        result.build_authored_rows(names, &selectable);
        if !result.events.is_empty() {
            Arc::make_mut(&mut result.rows).push(TimelineRow::group(
                TimelineRowId::Events,
                "Events".into(),
                0,
            ));
        }
        result.events.sort_by(|a, b| a.time.total_cmp(&b.time));
        result.object_summaries = Arc::new(
            result
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| {
                    matches!(row.id, TimelineRowId::Object(_))
                        .then(|| (i, result.object_summary(i)))
                })
                .collect(),
        );
        result
    }

    /// Group membership stays independent of search, folding and curve view.
    pub fn preview_items(&self, row: &TimelineRowId) -> Option<&Arc<[ClipSelectionItem]>> {
        self.preview_items.get(row)
    }

    fn build_authored_rows(&mut self, index: &crate::ObjectIndex, selectable: &HashSet<&str>) {
        let mut groups: Vec<(TimelineRowId, String, Vec<TimelineChannelId>)> = Vec::new();
        let mut positions = HashMap::new();
        for channel in self
            .channels
            .iter()
            .filter(|c| c.tracks.iter().any(|t| !self.tracks[t].keys.is_empty()))
        {
            let (id, label) = match &channel.id {
                id if let Some(object) = id.object() => {
                    let group = TimelineRowId::property_group(&object);
                    let label = if group == TimelineRowId::Parameters {
                        "Parameters".into()
                    } else {
                        index.name(&object).to_owned()
                    };
                    (group, label)
                }
                TimelineChannelId::Unresolved { .. } => (
                    TimelineRowId::Category(TimelineCategory::Unresolved),
                    "Unresolved channels".into(),
                ),
                TimelineChannelId::Property(StateProperty::ModelOpacity)
                | TimelineChannelId::Model(_) => (
                    TimelineRowId::Category(TimelineCategory::Model),
                    "Model channels".into(),
                ),
                _ => (
                    TimelineRowId::Category(TimelineCategory::Skeletal),
                    "Skeleton".into(),
                ),
            };
            let position = *positions.entry(id.clone()).or_insert_with(|| {
                groups.push((id, label, vec![]));
                groups.len() - 1
            });
            groups[position].2.push(channel.id.clone());
        }
        let mut preview = HashMap::new();
        for (id, label, channels) in groups {
            let mut group = Vec::new();
            let mut complete = true;
            Arc::make_mut(&mut self.rows).push(TimelineRow::group(id.clone(), label, 0));
            for channel in channels {
                let tracks = &self.channel(&channel).unwrap().tracks;
                let mut items = vec![];
                for track in tracks {
                    if selectable.contains(track.as_str()) {
                        let item = ClipSelectionItem::Track {
                            track: track.clone(),
                        };
                        if tracks.len() > 1 {
                            preview.insert(
                                TimelineRowId::Track(track.clone()),
                                Arc::from([item.clone()]),
                            );
                        }
                        items.push(item);
                    }
                }
                if items.len() == tracks.len() {
                    group.extend_from_slice(&items);
                    preview.insert(TimelineRowId::Channel(channel.clone()), Arc::from(items));
                } else {
                    complete = false;
                }
                self.append_channel(&channel, 1);
            }
            if complete && !group.is_empty() {
                preview.insert(id, Arc::from(group));
            }
        }
        self.preview_items = Arc::new(preview);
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
        let name = match id {
            TimelineChannelId::Property(StateProperty::MeshGeometry { .. }) => "Mesh deform".into(),
            TimelineChannelId::Property(StateProperty::PartOpacity { .. }) => "Opacity".into(),
            TimelineChannelId::Property(StateProperty::MeshAppearance { channel, .. }) => {
                format!("Δ {}", channel.label())
            }
            TimelineChannelId::Property(StateProperty::Bone { .. })
            | TimelineChannelId::Property(StateProperty::SlotColor { .. })
            | TimelineChannelId::Property(StateProperty::Constraint { .. })
            | TimelineChannelId::ObjectTrack { .. }
            | TimelineChannelId::PhysicsReset(_) => channel
                .name
                .rsplit_once(" · ")
                .map_or(&channel.name[..], |(_, field)| field)
                .to_owned(),
            _ => channel.name.clone(),
        };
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
            summary: Arc::from([]),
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
                    summary: Arc::from([]),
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
        let start = &track.keys[index];
        if let TimelineChannelId::Property(StateProperty::Bone { .. }) = track.channel {
            let segment = &track.bone_curve()?.segments[index];
            let [control1, control2] = segment.handles()?;
            let value_editable = track.editable
                && !start.outgoing_locked
                && start.interval_capabilities == MotionIntervalCapabilities::ManualBezier;
            return Some(TimelineBezierHandles {
                control1,
                control2,
                horizontal_editable: value_editable
                    && zipzi_sdk::bezier_time_editable(start.time as f32, segment),
                value_editable,
                supports_alignment: false,
            });
        }
        let CompiledCurve { segments, .. } = track.curve()?;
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
            let span = f64::from(point.time) - start.time;
            control1.time = (start.time + span / 3.) as f32;
            control2.time = (f64::from(point.time) - span / 3.) as f32;
        }
        let value_editable = start.outgoing_split_editable && !start.outgoing_locked;
        Some(TimelineBezierHandles {
            control1,
            control2,
            horizontal_editable: !self.restricted_beziers && value_editable,
            value_editable,
            supports_alignment: start.interval_capabilities.supports_handle_tools(),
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
        if let TimelineChannelId::Property(StateProperty::Bone { channel, .. }) = track.channel {
            let base = self.bone_base(self.channel(&track.channel).unwrap(), key.time as f32)?;
            Ok(channel.compose(base, key.value))
        } else {
            Ok(key.value)
        }
    }

    fn bone_base(&self, channel: &TimelineChannel, time: f32) -> Result<f32> {
        match (&channel.id, &self.bone_preview) {
            (
                TimelineChannelId::Property(StateProperty::Bone {
                    bone: bone_id,
                    channel,
                }),
                Some(preview),
            ) => Ok(channel.value(preview.local(bone_id, time)?)),
            _ => Ok(channel.default_value),
        }
    }

    pub fn bone_contribution(
        &self,
        channel: &TimelineChannel,
        time: f32,
        value: f32,
    ) -> Result<f32> {
        let TimelineChannelId::Property(StateProperty::Bone {
            channel: component, ..
        }) = channel.id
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
                if let TimelineChannelId::Property(StateProperty::Bone {
                    channel: component, ..
                }) = channel.id
                {
                    let curve = self.tracks[id].bone_curve().expect("bone channel curve");
                    let sampled = zipzi_animation::skeletal::sample_scalar_curve(
                        curve,
                        time as f32,
                        component.neutral(),
                    );
                    return Ok(component.compose(self.bone_base(channel, time as f32)?, sampled));
                }
                if matches!(
                    channel.id,
                    TimelineChannelId::Property(StateProperty::SlotColor { .. })
                        | TimelineChannelId::Property(StateProperty::Constraint { .. })
                ) {
                    let curve = self.tracks[id]
                        .bone_curve()
                        .ok_or_else(|| anyhow::anyhow!("Missing constraint curve"))?;
                    return Ok(zipzi_animation::skeletal::sample_scalar_curve(
                        curve,
                        time as f32,
                        channel.default_value,
                    ));
                }
                let curve = self.tracks[id]
                    .curve()
                    .ok_or_else(|| anyhow::anyhow!("This track has no scalar graph"))?;
                Ok(sample_motion_curve(
                    curve,
                    time as f32,
                    self.restricted_beziers,
                ))
            }
        }
    }
    fn object_summary(&self, i: usize) -> [Arc<[TimelineSummary]>; 2] {
        [TimelineDisplayMode::Overview, TimelineDisplayMode::Curves].map(|mode| {
            self.summarize_row(i, |_, child| {
                child.channel.as_ref().is_some_and(|id| id.visible_in(mode))
            })
        })
    }

    fn refresh_key_rows(&mut self, before: &Self) {
        // An object group may have several changed child tracks. Refresh its
        // summary once, after all row key references are up to date.
        let mut groups = Vec::new();
        let mut group = None;
        for (i, row) in before.rows.iter().enumerate() {
            if row.depth == 0 {
                group = self.object_summaries.contains_key(&i).then_some(i);
            }
            let Some(track) = &row.track_id else { continue };
            let current = &self.tracks[track];
            if Arc::ptr_eq(current, &before.tracks[track]) {
                continue;
            }
            Arc::make_mut(&mut self.rows)[i].keys =
                current.keys.iter().map(|k| k.reference.clone()).collect();
            if let Some(i) = group.take() {
                groups.push(i);
            }
        }
        for i in groups {
            let summary = self.object_summary(i);
            Arc::make_mut(&mut self.object_summaries).insert(i, summary);
        }
    }

    fn summarize_row(
        &self,
        index: usize,
        include: impl Fn(usize, &TimelineRow) -> bool,
    ) -> Arc<[TimelineSummary]> {
        let row = &self.rows[index];
        let mut points: Vec<_> = self.rows[index + 1..]
            .iter()
            .enumerate()
            .take_while(|(_, child)| child.depth > row.depth)
            .filter(|(offset, child)| include(index + 1 + offset, child))
            .flat_map(|(_, child)| &child.keys)
            .filter_map(|key| self.key(key))
            .collect();
        points.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut summaries: Vec<TimelineSummary> = Vec::new();
        for point in points {
            if let Some(last) = summaries.last_mut().filter(|last| last.time == point.time) {
                last.keys.push(point.reference.clone());
            } else {
                summaries.push(TimelineSummary {
                    time: point.time,
                    keys: vec![point.reference.clone()],
                });
            }
        }
        summaries.into()
    }

    pub fn visible_rows(&self, view: &TimelineViewState) -> Vec<TimelineRow> {
        let search = view.search.trim().to_lowercase();
        let mut included: Vec<_> = self
            .rows
            .iter()
            .map(|row| {
                row.id == TimelineRowId::Events
                    || row.channel.as_ref().is_some_and(|id| {
                        id.visible_in(view.mode)
                            && (search.is_empty()
                                || self.channel(id).is_some_and(|channel| {
                                    channel.name.to_lowercase().contains(&search)
                                        || channel.runtime_id.to_lowercase().contains(&search)
                                }))
                    })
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
            }
            if let Some(summary) = self.object_summaries.get(&i).filter(|_| search.is_empty()) {
                let mode = usize::from(view.mode == TimelineDisplayMode::Curves);
                row.summary = summary[mode].clone();
            } else if matches!(row.id, TimelineRowId::Object(_))
                || (hidden_depth.is_some() && row.id != TimelineRowId::Parameters)
            {
                row.summary = self.summarize_row(i, |index, _| included[index]);
            }
            result.push(row);
        }
        result
    }
}
