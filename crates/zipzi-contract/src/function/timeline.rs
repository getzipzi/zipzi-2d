//! Timelines consume local seconds. Retain each channel's original key type:
//! sparse offsets, sampled interiors and event payloads have different semantics.
use crate::{document::MotionEvent, skeleton::*, SharedVec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Timeline {
    Scalar {
        initial_key_id: String,
        curve: ScalarCurve,
    },
    Attachment(Vec<AttachmentKey>),
    DrawOrder(SharedVec<DrawOrderKey>),
    PhysicsReset(SharedVec<PhysicsResetKey>),
    Sequence(SharedVec<SequenceKey>),
    MeshDeform(SharedVec<DeformKey>),
    SourceDeform(SharedVec<DeformKey>),
    Events(SharedVec<MotionEvent>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TimelineTarget {
    Scalar { target: String, channel: Channel },
    Attachment { slot: String },
    DrawOrder,
    PhysicsReset { constraint: String },
    Sequence { attachment: String },
    MeshDeform { mesh: String },
    SourceDeform { attachment: String },
    Events,
}

impl Timeline {
    pub const INPUT: &'static str = "t";
    pub const OUTPUT: &'static str = "value";
}
