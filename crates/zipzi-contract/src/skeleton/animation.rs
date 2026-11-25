//! Serializable animation channels. Targets retain their authoring IDs after reordering.
use super::*;
use crate::document::MotionPoint;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScalarCurve {
    pub initial: MotionPoint,
    pub segments: Arc<Vec<ScalarSegment>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScalarTrack {
    pub target: String,
    pub channel: Channel,
    pub curve: ScalarCurve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Channel {
    Bone(BoneChannel),
    Constraint(ConstraintChannel),
    SlotRed,
    SlotGreen,
    SlotBlue,
    SlotAlpha,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachmentTrack {
    pub slot: String,
    pub keys: Vec<AttachmentKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawOrderKey {
    pub time: f32,
    /// Slot IDs back to front. An empty list restores setup order.
    pub slots: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeformKey {
    pub time: f32,
    /// Sparse range in the flattened XY array, in bind-point order.
    pub offset: usize,
    pub values: Vec<f32>,
    pub interpolation: Option<ScalarCurve>,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct RigClip {
    /// Optional native Motion library registration.
    #[serde(default)]
    pub motion_id: Option<String>,
    #[serde(default)]
    pub physics_resets: std::collections::BTreeMap<String, Vec<f32>>,
    pub scalars: Vec<ScalarTrack>,
    pub attachments: Vec<AttachmentTrack>,
    pub events: Vec<SkeletalEvent>,
    #[serde(default)]
    pub draw_order: Vec<DrawOrderKey>,
    #[serde(default)]
    pub sequences: std::collections::BTreeMap<String, Vec<SequenceKey>>,
    #[serde(default)]
    pub deforms: std::collections::BTreeMap<String, Vec<DeformKey>>,
}

/// Interior time coordinates can reverse on exported cubic curves. Keep their source order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScalarSegment {
    pub end: MotionPoint,
    pub stepped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interior: Vec<MotionPoint>,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Eq, Hash, PartialEq)]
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

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AttachmentKey {
    pub time: f32,
    pub placeholder_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SequenceKey {
    pub time: f32,
    pub mode: SequenceMode,
    pub index: usize,
    pub delay: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

impl RigClip {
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
            .chain(self.events.last().map(|e| e.time))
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
