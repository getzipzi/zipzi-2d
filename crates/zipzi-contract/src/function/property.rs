//! State property identity is independent of the clock, host and source.
use super::*;
use crate::document::MeshAppearanceChannel;
use crate::skeleton::{BoneChannel, Channel, ConstraintChannel, SlotColorChannel};

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PropertyKey {
    Parameter {
        parameter: String,
    },
    MeshAppearance {
        mesh: String,
        channel: MeshAppearanceChannel,
    },
    MeshOrder {
        mesh: String,
    },
    MeshGeometry {
        mesh: String,
    },
    Bone {
        bone: String,
        channel: BoneChannel,
    },
    SlotColor {
        slot: String,
        channel: SlotColorChannel,
    },
    Constraint {
        constraint: String,
        channel: ConstraintChannel,
    },
    PartOpacity {
        part: String,
    },
    ModelOpacity,
    Selection {
        member: StepTarget,
    },
}

impl PropertyKey {
    pub fn object(&self) -> Option<&str> {
        Some(match self {
            Self::Parameter { parameter } => parameter,
            Self::MeshAppearance { mesh, .. }
            | Self::MeshGeometry { mesh }
            | Self::MeshOrder { mesh } => mesh,
            Self::Bone { bone, .. } => bone,
            Self::SlotColor { slot, .. } => slot,
            Self::Constraint { constraint, .. } => constraint,
            Self::PartOpacity { part } => part,
            Self::Selection { member } => member.object(),
            Self::ModelOpacity => return None,
        })
    }
}

impl Target {
    pub fn mesh_absolute(&self) -> Option<&PropertyKey> {
        match self {
            Self::Property {
                key:
                    key @ (PropertyKey::MeshGeometry { .. }
                    | PropertyKey::MeshAppearance { .. }
                    | PropertyKey::MeshOrder { .. }),
                contribution: Contribution::Absolute,
            } => Some(key),
            _ => None,
        }
    }

    pub fn selection(&self) -> Option<&StepTarget> {
        match self {
            Self::Property {
                key: PropertyKey::Selection { member },
                contribution: Contribution::Selection,
            } => Some(member),
            _ => None,
        }
    }

    pub fn property_key(&self) -> Option<PropertyKey> {
        use PropertyKey as K;
        Some(match self {
            Self::Property { key, .. } => key.clone(),
            Self::Control { input_id, .. }
            | Self::Motion {
                channel:
                    MotionTrackTarget::Parameter {
                        parameter_id: input_id,
                    },
            } => K::Parameter {
                parameter: input_id.clone(),
            },
            Self::Motion {
                channel: MotionTrackTarget::MeshAppearance { mesh_id, channel },
            } => K::MeshAppearance {
                mesh: mesh_id.clone(),
                channel: *channel,
            },
            Self::Motion {
                channel: MotionTrackTarget::PartOpacity { part_id },
            } => K::PartOpacity {
                part: part_id.clone(),
            },
            Self::Motion {
                channel: MotionTrackTarget::Model { runtime_id },
            } if runtime_id == "Opacity" => K::ModelOpacity,
            Self::Timeline { channel } => match channel {
                TimelineTarget::Scalar { target, channel } => match channel {
                    Channel::Bone(channel) => K::Bone {
                        bone: target.clone(),
                        channel: *channel,
                    },
                    Channel::Constraint(channel) => K::Constraint {
                        constraint: target.clone(),
                        channel: *channel,
                    },
                    other => K::SlotColor {
                        slot: target.clone(),
                        channel: SlotColorChannel::from_channel(*other)?,
                    },
                },
                _ => return None,
            },
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Contribution {
    Absolute,
    Offset,
    Factor,
    Selection,
}
