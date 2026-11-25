//! Serializable animation channels. Targets retain their authoring IDs after reordering.
use super::*;
use crate::document::MotionPoint;
use std::sync::Arc;

/// Skeletal channels owned by one MotionClip. The binding name preserves lookup
/// of imported clips even after changing their display name.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct SkeletalMotion {
    pub binding_name: String,
    pub channels: Arc<SkeletalChannels>,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct ScalarCurve {
    pub initial: MotionPoint,
    pub segments: Arc<Vec<ScalarSegment>>,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct ScalarTrack {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub initial_key_id: String,
    pub target: String,
    pub channel: Channel,
    pub curve: ScalarCurve,
}

impl ScalarTrack {
    pub fn keys(&self) -> impl Iterator<Item = (&str, MotionPoint)> {
        std::iter::once((self.initial_key_id.as_str(), self.curve.initial)).chain(
            self.curve
                .segments
                .iter()
                .map(|segment| (segment.key_id.as_str(), segment.end)),
        )
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum Channel {
    Bone(BoneChannel),
    Constraint(ConstraintChannel),
    SlotRed,
    SlotGreen,
    SlotBlue,
    SlotAlpha,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct AttachmentTrack {
    #[serde(default)]
    pub id: String,
    pub slot: String,
    pub keys: Vec<AttachmentKey>,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct DrawOrderKey {
    pub time: f32,
    /// Slot IDs back to front. An empty list restores setup order.
    pub slots: Vec<String>,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct DeformKey {
    pub time: f32,
    /// Sparse range in the flattened XY array, in bind-point order.
    pub offset: usize,
    pub values: Vec<f32>,
    pub interpolation: Option<ScalarCurve>,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Default,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct SkeletalChannels {
    #[serde(default)]
    pub physics_resets: std::collections::BTreeMap<String, Vec<f32>>,
    pub scalars: Vec<ScalarTrack>,
    pub attachments: Vec<AttachmentTrack>,
    #[serde(default)]
    pub draw_order: Vec<DrawOrderKey>,
    #[serde(default)]
    pub sequences: std::collections::BTreeMap<String, Vec<SequenceKey>>,
    #[serde(default)]
    pub deforms: std::collections::BTreeMap<String, Vec<DeformKey>>,
}

/// The layout used by v25–v27. Admission moves its data into a MotionClip.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct LegacyRigClip {
    #[serde(default)]
    pub motion_id: Option<String>,
    pub events: Vec<SkeletalEvent>,
    #[serde(default)]
    pub physics_resets: std::collections::BTreeMap<String, Vec<f32>>,
    pub scalars: Vec<ScalarTrack>,
    pub attachments: Vec<AttachmentTrack>,
    #[serde(default)]
    pub draw_order: Vec<DrawOrderKey>,
    #[serde(default)]
    pub sequences: std::collections::BTreeMap<String, Vec<SequenceKey>>,
    #[serde(default)]
    pub deforms: std::collections::BTreeMap<String, Vec<DeformKey>>,
}

impl LegacyRigClip {
    pub fn into_channels(self) -> SkeletalChannels {
        SkeletalChannels {
            physics_resets: self.physics_resets,
            scalars: self.scalars,
            attachments: self.attachments,
            draw_order: self.draw_order,
            sequences: self.sequences,
            deforms: self.deforms,
        }
    }
}

/// Interior time coordinates can reverse on exported cubic curves. Keep their source order.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct ScalarSegment {
    /// Stable endpoint identity. Deform interpolation samples have no editable identity.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_id: String,
    pub end: MotionPoint,
    pub stepped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interior: Vec<MotionPoint>,
}
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum BoneChannel {
    X,
    Y,
    Rotation,
    ScaleX,
    ScaleY,
    ShearX,
    ShearY,
}

impl BoneChannel {
    pub fn apply(self, local: &mut BoneLocal, value: f32) {
        match self {
            Self::X => local.x += value,
            Self::Y => local.y += value,
            Self::Rotation => local.rotation += value,
            Self::ScaleX => local.scale_x *= value,
            Self::ScaleY => local.scale_y *= value,
            Self::ShearX => local.shear_x += value,
            Self::ShearY => local.shear_y += value,
        }
    }
}

#[derive(
    Serialize,
    Deserialize,
    Debug,
    Clone,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct AttachmentKey {
    #[serde(default)]
    pub id: String,
    pub time: f32,
    pub placeholder_id: Option<String>,
}

#[derive(
    Serialize,
    Deserialize,
    Debug,
    Clone,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SkeletalEvent {
    pub time: f32,
    pub name: String,
    pub int: i32,
    pub float: f32,
    pub string: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<f32>,
}

#[derive(
    Serialize,
    Deserialize,
    Debug,
    Clone,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct SkeletalEventPayload {
    pub int: i32,
    pub float: f32,
    pub string: String,
    pub audio: Option<String>,
    pub volume: Option<f32>,
    pub balance: Option<f32>,
    /// Preserve the original delivery path of an unmatched legacy rig event.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_direct_only: bool,
    /// Source order for legacy events at equal times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_order: Option<usize>,
}

impl SkeletalEvent {
    pub fn into_motion_event(
        self,
        id: String,
        legacy_direct_only: bool,
    ) -> crate::document::MotionEvent {
        crate::document::MotionEvent {
            id,
            time: self.time,
            value: self.name,
            extensions: Default::default(),
            skeletal: Some(SkeletalEventPayload {
                int: self.int,
                float: self.float,
                string: self.string,
                audio: self.audio,
                volume: self.volume,
                balance: self.balance,
                legacy_direct_only,
                legacy_order: None,
            }),
        }
    }

    pub fn from_motion_event(event: &crate::document::MotionEvent) -> Option<Self> {
        let payload = event.skeletal.as_ref()?;
        Some(Self {
            time: event.time,
            name: event.value.clone(),
            int: payload.int,
            float: payload.float,
            string: payload.string.clone(),
            audio: payload.audio.clone(),
            volume: payload.volume,
            balance: payload.balance,
        })
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum SequenceMode {
    #[default]
    Hold,
    Once,
    Loop,
    Pingpong,
    OnceReverse,
    LoopReverse,
    PingpongReverse,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SequenceKey {
    pub time: f32,
    pub mode: SequenceMode,
    pub index: usize,
    pub delay: f32,
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SequenceFrame {
    pub asset: String,
    pub uvs: Vec<Vec2>,
    pub positions: Option<Vec<Vec2>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachmentSequence {
    pub setup: usize,
    pub frames: Vec<SequenceFrame>,
}

impl SkeletalChannels {
    pub fn timeline_ids(&self) -> impl Iterator<Item = &str> {
        self.scalars
            .iter()
            .flat_map(|track| {
                std::iter::once(track.id.as_str()).chain(track.keys().map(|(id, _)| id))
            })
            .chain(self.attachments.iter().flat_map(|track| {
                std::iter::once(track.id.as_str())
                    .chain(track.keys.iter().map(|key| key.id.as_str()))
            }))
    }

    pub fn assign_timeline_ids(&mut self, renew: bool, mut allocate: impl FnMut() -> String) {
        let mut assign = |id: &mut String| {
            if renew || id.is_empty() {
                *id = allocate();
            }
        };
        for track in &mut self.scalars {
            assign(&mut track.id);
            assign(&mut track.initial_key_id);
            if renew
                || track
                    .curve
                    .segments
                    .iter()
                    .any(|segment| segment.key_id.is_empty())
            {
                for segment in Arc::make_mut(&mut track.curve.segments) {
                    assign(&mut segment.key_id);
                }
            }
        }
        for track in &mut self.attachments {
            assign(&mut track.id);
            for key in &mut track.keys {
                assign(&mut key.id);
            }
        }
    }

    pub fn has_pose_channels(&self) -> bool {
        !self.scalars.is_empty()
            || !self.attachments.is_empty()
            || !self.physics_resets.is_empty()
            || !self.draw_order.is_empty()
            || !self.sequences.is_empty()
            || !self.deforms.is_empty()
    }

    pub fn duration(&self) -> f32 {
        self.scalars
            .iter()
            .map(|t| {
                t.curve
                    .segments
                    .last()
                    .map_or(t.curve.initial.time, |v| v.end.time)
            })
            .chain(
                self.attachments
                    .iter()
                    .filter_map(|t| t.keys.last().map(|k| k.time)),
            )
            .chain(
                self.physics_resets
                    .values()
                    .filter_map(|v| v.last().copied()),
            )
            .chain(
                self.sequences
                    .values()
                    .filter_map(|v| v.last().map(|k| k.time)),
            )
            .chain(self.draw_order.last().map(|k| k.time))
            .chain(
                self.deforms
                    .values()
                    .filter_map(|k| k.last().map(|k| k.time)),
            )
            .fold(0., f32::max)
    }
}
