#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Motion curve control point in clip-local seconds and channel-value units; it has no stable key identity.
pub struct MotionPoint {
    /// Absolute time in seconds within the owning motion clip.
    pub time: f32,
    /// Curve control-point value in the owning track's channel units.
    pub value: f32,
}

/// Persistent identity belongs to keys, never to Bezier control points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub struct MotionKey {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Absolute time in seconds within the owning motion clip.
    pub time: f32,
    /// Key value in the owning track's channel units.
    pub value: f32,
}

impl MotionKey {
    pub fn point(&self) -> MotionPoint {
        MotionPoint {
            time: self.time,
            value: self.value,
        }
    }
}

/// Persistent interpolation mode. Auto Smooth controls are derived from its
/// uninterrupted group and are never a second persisted source of authority.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub enum MotionCurve {
    /// Linear interpolation in clip-local time.
    Linear {},
    /// Monotone cubic Hermite interpolation with automatic group tangents.
    AutoSmooth {},
    /// Explicit cubic Bezier controls, optionally carrying a validated preset source.
    Bezier {
        /// First control in seconds and channel-value units.
        control1: MotionPoint,
        /// Second control in seconds and channel-value units.
        control2: MotionPoint,
        /// None means Custom; hand edits and curve splits clear this source.
        preset: Option<crate::motion_curve::MotionEasingPreset>,
    },
    /// Hold the preceding key value until the endpoint.
    Stepped {},
    /// Use the endpoint value until the next outgoing segment takes over.
    InverseStepped {},
    /// Ten equal parameter steps, retaining only the two source controls.
    UniformCubic {
        control1: MotionPoint,
        control2: MotionPoint,
    },
    /// Ordered interior points of a sampled interval. A stepped interval keeps
    /// its source samples even though playback holds the preceding value.
    Sampled {
        interior: Vec<MotionPoint>,
        stepped: bool,
    },
}

/// An interval from the preceding key to its stable endpoint. Settings belong to
/// the outgoing interval of the preceding key, not to the endpoint identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub struct MotionSegment {
    /// Persistent endpoint key.
    pub end: MotionKey,
    /// Authored base interpolation, preserving automatic mode and preset source.
    pub curve: MotionCurve,
    /// Segment-local sample-and-hold at the owning clip's FPS.
    pub frame_step: crate::motion_curve::MotionFrameStep,
}

impl MotionSegment {
    /// Construct a continuous interval. Imported formats retain their explicit
    /// interpolation; new authored intervals choose Auto Smooth at their caller.
    pub fn new(end: MotionKey, curve: MotionCurve) -> Self {
        Self {
            end,
            curve,
            frame_step: Default::default(),
        }
    }
    pub fn end(&self) -> &MotionKey {
        &self.end
    }
    pub fn end_mut(&mut self) -> &mut MotionKey {
        &mut self.end
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Select a scalar channel driven by a motion track.
pub enum MotionTrackTarget {
    /// No track target is specified.
    Unspecified,
    /// Target a model-level runtime channel.
    Model {
        /// Imported/exported runtime label, distinct from the document object UUID.
        runtime_id: String,
    },
    /// A state property in the document. The curve stores local seconds.
    Property { key: crate::function::PropertyKey },
    /// Preserve a source category and runtime ID that did not resolve.
    Unresolved {
        /// Imported motion target category retained with the unresolved runtime ID.
        category: String,
        /// Imported/exported runtime label, distinct from the document object UUID.
        runtime_id: String,
    },
}

impl MotionTrackTarget {
    pub fn property(&self) -> Option<&crate::function::PropertyKey> {
        match self {
            Self::Property { key } => Some(key),
            _ => None,
        }
    }

    pub fn model(runtime_id: String) -> Self {
        if runtime_id == "Opacity" {
            Self::Property {
                key: crate::function::PropertyKey::ModelOpacity,
            }
        } else {
            Self::Model { runtime_id }
        }
    }

    pub fn model_channel(&self) -> Option<&str> {
        match self {
            Self::Model { runtime_id } => Some(runtime_id),
            Self::Property {
                key: crate::function::PropertyKey::ModelOpacity,
            } => Some("Opacity"),
            _ => None,
        }
    }
}

/// Only the first 64 reference rows participate in motion effects.
/// Automatic blinking uses the complete list.
pub const MOTION_EFFECT_MEMBER_LIMIT: usize = 64;
pub const MOTION_EFFECT_GROUPS: [&str; 2] = ["EyeBlink", "LipSync"];

pub fn supported_model_motion_channel(id: &str) -> bool {
    id == "Opacity" || MOTION_EFFECT_GROUPS.contains(&id)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Ordered motion curve targeting one channel, with persistent key identities.
pub struct MotionTrack {
    pub before_first: crate::function::BeforeFirst,
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Typed target reference; unresolved imported runtime labels remain explicit.
    pub target: MotionTrackTarget,
    /// First persistent key of the track; following segment endpoints carry their own key IDs.
    pub initial: MotionKey,
    /// Ordered interpolation segments after the initial key, with stable endpoint identities.
    pub segments: std::sync::Arc<Vec<MotionSegment>>,
    /// Optional fade-in duration in seconds; None retains the format/runtime default.
    pub fade_in: Option<f32>,
    /// Optional fade-out duration in seconds; None retains the format/runtime default.
    pub fade_out: Option<f32>,
    /// Owned opaque imported fields preserved for format roundtrips; declared fields cannot be shadowed.
    pub extensions: BTreeMap<String, Value>,
}

impl MotionTrack {
    /// Ordered projection; there is only one persistent representation of a key.
    pub fn keys(&self) -> impl Iterator<Item = &MotionKey> {
        std::iter::once(&self.initial).chain(self.segments.iter().map(MotionSegment::end))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Timed string event owned by a motion clip.
pub struct MotionEvent {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Absolute time in seconds within the owning motion clip.
    pub time: f32,
    /// Event's string payload, delivered at its clip-local time.
    pub value: String,
    /// Owned opaque imported fields preserved for format roundtrips; declared fields cannot be shadowed.
    pub extensions: BTreeMap<String, Value>,
    /// Optional skeletal event payload. The event ID, time and name belong to this record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skeletal: Option<crate::skeleton::SkeletalEventPayload>,
}

impl MotionEvent {
    pub fn fires_in_motion_preview(&self) -> bool {
        self.skeletal
            .as_ref()
            .is_none_or(|event| !event.legacy_direct_only)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Authored motion asset with ordered tracks and events; playback state is separate.
pub struct MotionClip {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Human-readable display or registration name; distinct from persistent object identity.
    pub name: String,
    /// Motion playback duration in seconds; authoring keys may retain source-range provenance.
    pub duration: f32,
    /// Nominal motion frames per second, including the native loop-tail convention.
    pub fps: f32,
    /// Whether motion playback repeats after its duration.
    pub looping: bool,
    /// Whether motion Bezier export follows the restricted control-time convention.
    pub restricted_beziers: bool,
    /// Optional fade-in duration in seconds; None retains the format/runtime default.
    pub fade_in: Option<f32>,
    /// Optional fade-out duration in seconds; None retains the format/runtime default.
    pub fade_out: Option<f32>,
    /// Display order only; tracks retain their execution order. Empty uses execution order.
    pub track_order: Vec<String>,
    /// Ordered persistent motion tracks; playback state is owned separately.
    pub tracks: crate::SharedVec<TrackData>,
    /// Ordered owned events in the motion clip; reading them does not advance playback.
    pub events: crate::SharedVec<MotionEvent>,
    /// Owned opaque imported fields preserved for format roundtrips; declared fields cannot be shadowed.
    pub extensions: BTreeMap<String, Value>,
    /// Owned opaque motion metadata fields preserved for format roundtrips.
    pub meta_extensions: MotionMetadata,
    /// Original runtime-ID namespace used to validate preservation of opaque imported fields.
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Original imported-content hash used to detect unsupported changes to opaque fields.
    pub opaque_source_content_hash: Option<String>,
    /// Name used to resolve skeletal animation, retained even when the last track is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skeletal_binding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Typed sampling and validation projection. Never serialized as a command or project.
pub struct MotionClipView {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Human-readable display or registration name; distinct from persistent object identity.
    pub name: String,
    /// Motion playback duration in seconds; authoring keys may retain source-range provenance.
    pub duration: f32,
    /// Nominal motion frames per second, including the native loop-tail convention.
    pub fps: f32,
    /// Whether motion playback repeats after its duration.
    pub looping: bool,
    /// Whether motion Bezier export follows the restricted control-time convention.
    pub restricted_beziers: bool,
    /// Optional fade-in duration in seconds; None retains the format/runtime default.
    pub fade_in: Option<f32>,
    /// Optional fade-out duration in seconds; None retains the format/runtime default.
    pub fade_out: Option<f32>,
    /// Display order only; tracks retain their execution order. Empty uses execution order.
    pub track_order: Vec<String>,
    /// Ordered persistent motion tracks; playback state is owned separately.
    pub tracks: crate::SharedVec<MotionTrack>,
    /// Direct call order when the sampling tables have grouped different track kinds.
    #[serde(skip)]
    pub execution_order: Vec<String>,
    /// Ordered owned events in the motion clip; reading them does not advance playback.
    pub events: crate::SharedVec<MotionEvent>,
    /// Owned opaque imported fields preserved for format roundtrips; declared fields cannot be shadowed.
    pub extensions: BTreeMap<String, Value>,
    /// Owned opaque motion metadata fields preserved for format roundtrips.
    pub meta_extensions: MotionMetadata,
    /// Original runtime-ID namespace used to validate preservation of opaque imported fields.
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Original imported-content hash used to detect unsupported changes to opaque fields.
    pub opaque_source_content_hash: Option<String>,
    /// Skeletal animation channels owned by this clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skeletal: Option<crate::skeleton::SkeletalMotion>,
}

impl MotionClipView {
    /// One playback cycle in seconds, including a looping clip's final held frame.
    pub fn playback_period(&self) -> f32 {
        if self.looping {
            self.duration + 1. / self.fps
        } else {
            self.duration
        }
    }

    pub fn preview_events(&self) -> impl Iterator<Item = &MotionEvent> {
        self.events
            .iter()
            .filter(|event| event.fires_in_motion_preview())
    }
}

/// model3 registration is separate from a clip: one file may appear in multiple groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub struct MotionRegistration {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Stable motion clip ID referenced by this registration.
    pub clip_id: String,
    /// Optional fade-in duration in seconds; None retains the format/runtime default.
    pub fade_in: Option<f32>,
    /// Optional fade-out duration in seconds; None retains the format/runtime default.
    pub fade_out: Option<f32>,
    /// Optional attachment reference for the registered motion sound.
    pub sound: Option<AttachmentRef>,
    /// Owned opaque imported fields preserved for format roundtrips; declared fields cannot be shadowed.
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Named container of motion registrations, distinct from the referenced clips.
pub struct MotionGroup {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Human-readable display or registration name; distinct from persistent object identity.
    pub name: String,
    /// Ordered motion registrations owned by this group.
    pub entries: Vec<MotionRegistration>,
}

/// Source-authoring key storage can extend outside the scene playback range.
/// Native projects preserve this recognized provenance; runtime export splits
/// curves to the playback range and omits the source-only metadata.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub struct MotionSourceRange {
    /// Start time in seconds of the retained source-authoring range.
    pub start: f32,
    /// End time in seconds of the retained source-authoring range.
    pub end: f32,
}

const SPINE_ZERO_DURATION: &str = "ZipziSpineZeroDuration";

impl MotionClipView {
    pub fn runtime_meta_extensions(&self) -> BTreeMap<String, Value> {
        self.meta_extensions
            .opaque_fields()
            .iter()
            .filter(|(key, _)| !self.is_source_meta_extension(key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
    pub fn source_key_range(&self) -> Option<MotionSourceRange> {
        self.meta_extensions.source_key_range()
    }
    pub fn set_source_key_range(&mut self, range: MotionSourceRange) {
        self.meta_extensions.set_source_key_range(range);
    }
    /// Preserve a zero-duration Spine source when the authoring clip needs a positive duration.
    pub fn preserve_spine_zero_source_duration(&mut self) {
        self.meta_extensions
            .opaque_fields_mut()
            .insert(SPINE_ZERO_DURATION.into(), Value::Bool(true));
    }
    /// Opaque motion3 provenance identifies a user field with the same name.
    pub fn spine_zero_source_duration(&self) -> bool {
        self.opaque_source_ids.is_none()
            && self.opaque_source_content_hash.is_none()
            && self
                .meta_extensions
                .opaque_fields()
                .get(SPINE_ZERO_DURATION)
                == Some(&Value::Bool(true))
    }
    fn is_source_meta_extension(&self, key: &str) -> bool {
        key == SPINE_ZERO_DURATION && self.spine_zero_source_duration()
    }
    /// Check a freshly decoded motion3 clip before recording its opaque source provenance.
    pub fn has_motion3_import_extensions(&self) -> bool {
        self.meta_extensions
            .opaque_fields()
            .contains_key(SPINE_ZERO_DURATION)
            || self.has_extensions()
    }
    pub fn has_extensions(&self) -> bool {
        !self.extensions.is_empty()
            || self
                .meta_extensions
                .opaque_fields()
                .keys()
                .any(|key| !self.is_source_meta_extension(key))
            || self.tracks.iter().any(|track| !track.extensions.is_empty())
            || self.events.iter().any(|event| !event.extensions.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
/// Authored expression asset with ordered parameter entries and optional fades.
pub struct ExpressionAsset {
    /// Stable identity in the owning authoring domain; exported metadata IDs retain their source text.
    pub id: String,
    /// Registration name in model3; independent of parameter display names.
    pub name: String,
    /// Optional format type label retained from the imported expression asset.
    pub file_type: Option<String>,
    /// Optional fade-in duration in seconds; None retains the format/runtime default.
    pub fade_in: Option<f32>,
    /// Optional fade-out duration in seconds; None retains the format/runtime default.
    pub fade_out: Option<f32>,
    /// Ordered parameter contribution entries owned by this expression.
    pub entries: Vec<ExpressionEntry>,
    /// Owned opaque imported fields preserved for format roundtrips; declared fields cannot be shadowed.
    pub extensions: BTreeMap<String, Value>,
    /// Full Parameter UUID-to-runtime-ID namespace when opaque fields exist.
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    /// Hash of imported content when opaque fields exist; known-field edits
    /// cannot silently change the meaning of those fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opaque_source_content_hash: Option<String>,
}

/// An independently keyed local appearance component, in offset array order.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "snake_case")]
pub enum MeshAppearanceChannel {
    Opacity,
    MultiplyRed,
    MultiplyGreen,
    MultiplyBlue,
    ScreenRed,
    ScreenGreen,
    ScreenBlue,
}
impl MeshAppearanceChannel {
    pub const ALL: [Self; 7] = [
        Self::Opacity,
        Self::MultiplyRed,
        Self::MultiplyGreen,
        Self::MultiplyBlue,
        Self::ScreenRed,
        Self::ScreenGreen,
        Self::ScreenBlue,
    ];

    pub fn label(self) -> &'static str {
        [
            "Opacity",
            "Multiply R",
            "Multiply G",
            "Multiply B",
            "Screen R",
            "Screen G",
            "Screen B",
        ][self as usize]
    }
    pub fn get(self, a: crate::model::Appearance) -> f32 {
        match self as usize {
            0 => a.opacity,
            i @ 1..=3 => a.multiply[i - 1],
            i => a.screen[i - 4],
        }
    }
    pub fn get_mut(self, a: &mut crate::model::Appearance) -> &mut f32 {
        match self as usize {
            0 => &mut a.opacity,
            i @ 1..=3 => &mut a.multiply[i - 1],
            i => &mut a.screen[i - 4],
        }
    }
    pub fn set(self, a: &mut crate::model::Appearance, value: f32) {
        *self.get_mut(a) = value;
    }
}

impl MotionCurve {
    pub fn valid_samples(&self) -> bool {
        let finite = |p: &MotionPoint| p.time.is_finite() && p.value.is_finite();
        match self {
            Self::Sampled { interior, .. } => interior.iter().all(finite),
            Self::UniformCubic { control1, control2 }
            | Self::Bezier {
                control1, control2, ..
            } => finite(control1) && finite(control2),
            _ => true,
        }
    }
}

impl MotionSegment {
    pub fn handles(&self) -> Option<[MotionPoint; 2]> {
        match self.curve {
            MotionCurve::Bezier {
                control1, control2, ..
            }
            | MotionCurve::UniformCubic { control1, control2 } => Some([control1, control2]),
            _ => None,
        }
    }
    pub fn continuous(&self) -> bool {
        matches!(self.curve, MotionCurve::Bezier { .. })
    }
    pub fn stepped(&self) -> bool {
        matches!(
            self.curve,
            MotionCurve::Stepped {} | MotionCurve::Sampled { stepped: true, .. }
        )
    }
    pub fn interior(&self) -> &[MotionPoint] {
        match &self.curve {
            MotionCurve::Sampled { interior, .. } => interior,
            _ => &[],
        }
    }
    pub fn has_samples(&self) -> bool {
        self.handles().is_some() || !self.interior().is_empty()
    }
    pub fn samples(&self, start: MotionPoint) -> impl Iterator<Item = MotionPoint> + '_ {
        let end = self.end.point();
        self.handles()
            .into_iter()
            .flat_map(move |controls| crate::skeleton::spine_bezier_samples(start, controls, end))
            .chain(self.interior().iter().copied())
    }
    pub fn controls_or_samples_mut(&mut self) -> impl Iterator<Item = &mut MotionPoint> {
        let (a, b, points): (_, _, &mut [MotionPoint]) = match &mut self.curve {
            MotionCurve::Bezier {
                control1, control2, ..
            }
            | MotionCurve::UniformCubic { control1, control2 } => {
                (Some(control1), Some(control2), &mut [])
            }
            MotionCurve::Sampled { interior, .. } => (None, None, interior),
            _ => (None, None, &mut []),
        };
        a.into_iter().chain(b).chain(points)
    }
}

impl MotionSegment {
    pub fn channel_compatible(&self) -> bool {
        self.frame_step.normalized().is_some()
    }

    /// Deform progress, slot colors, constraints and legacy native rig
    /// tracks use only this subset, without presets or frame sampling.
    pub fn has_basic_interpolation(&self) -> bool {
        matches!(
            self.frame_step,
            crate::motion_curve::MotionFrameStep::Off {}
        ) && match &self.curve {
            MotionCurve::Linear {}
            | MotionCurve::Stepped {}
            | MotionCurve::Bezier { preset: None, .. }
            | MotionCurve::UniformCubic { .. } => true,
            MotionCurve::Sampled { .. } => true,
            _ => false,
        }
    }
}
