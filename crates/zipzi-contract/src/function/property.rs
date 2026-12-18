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
    zipzi_api_derive::BinaryWire,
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

impl Contribution {
    pub fn bone(channel: BoneChannel) -> Self {
        match channel {
            BoneChannel::ScaleX | BoneChannel::ScaleY => Self::Factor,
            _ => Self::Offset,
        }
    }
}
impl Target {
    pub fn parameter(parameter: String, blend: crate::document::ExpressionBlend) -> Self {
        use crate::document::ExpressionBlend as B;
        let contribution = match blend {
            B::Add => Contribution::Offset,
            B::Multiply => Contribution::Factor,
            B::Overwrite => Contribution::Absolute,
        };
        Self::Property {
            key: PropertyKey::Parameter { parameter },
            contribution,
        }
    }

    pub fn control_id(&self) -> Option<&String> {
        match self {
            Self::Property {
                key: PropertyKey::Parameter { parameter },
                contribution: Contribution::Absolute | Contribution::Offset | Contribution::Factor,
            } => Some(parameter),
            _ => None,
        }
    }

    pub fn skeletal(object: String, channel: Channel) -> Self {
        let (key, contribution) = match channel {
            Channel::Bone(channel) => (
                PropertyKey::Bone {
                    bone: object,
                    channel,
                },
                Contribution::bone(channel),
            ),
            Channel::Constraint(channel) => (
                PropertyKey::Constraint {
                    constraint: object,
                    channel,
                },
                Contribution::Absolute,
            ),
            color => (
                PropertyKey::SlotColor {
                    slot: object,
                    channel: SlotColorChannel::from_channel(color).expect("slot color"),
                },
                Contribution::Absolute,
            ),
        };
        Self::Property { key, contribution }
    }

    pub fn skeletal_channel(&self) -> Option<(&String, Channel)> {
        let Self::Property { key, contribution } = self else {
            return None;
        };
        match key {
            PropertyKey::Bone { bone, channel }
                if *contribution == Contribution::bone(*channel) =>
            {
                Some((bone, Channel::Bone(*channel)))
            }
            PropertyKey::Constraint {
                constraint,
                channel,
            } if *contribution == Contribution::Absolute => {
                Some((constraint, Channel::Constraint(*channel)))
            }
            PropertyKey::SlotColor { slot, channel } if *contribution == Contribution::Absolute => {
                Some((slot, channel.into_channel()))
            }
            _ => None,
        }
    }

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
        match self {
            Self::Property { key, .. } => Some(key.clone()),
            _ => None,
        }
    }

    pub fn from_motion(channel: MotionTrackTarget) -> Self {
        use MotionTrackTarget as M;
        match channel {
            M::Unspecified => Self::Unspecified,
            M::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category,
                runtime_id,
            },
            M::Model { runtime_id } => Self::ModelEffect { runtime_id },
            M::Property { key } => Self::Property {
                contribution: key.motion_contribution().unwrap_or(Contribution::Absolute),
                key,
            },
        }
    }

    pub fn motion_channel(&self) -> Option<MotionTrackTarget> {
        use MotionTrackTarget as M;
        Some(match self {
            Self::Unspecified => M::Unspecified,
            Self::Unresolved {
                category,
                runtime_id,
            } => M::Unresolved {
                category: category.clone(),
                runtime_id: runtime_id.clone(),
            },
            Self::ModelEffect { runtime_id } if runtime_id != "Opacity" => M::Model {
                runtime_id: runtime_id.clone(),
            },
            Self::Property { key, contribution }
                if key.motion_contribution() == Some(*contribution) =>
            {
                M::Property { key: key.clone() }
            }
            _ => return None,
        })
    }
}

impl PropertyKey {
    /// Only properties using a scalar motion curve. Skeletal, selection and
    /// geometry properties keep their own dedicated key payloads.
    pub fn motion_contribution(&self) -> Option<Contribution> {
        match self {
            Self::ModelOpacity | Self::Parameter { .. } | Self::PartOpacity { .. } => {
                Some(Contribution::Absolute)
            }
            Self::MeshAppearance { .. } => Some(Contribution::Offset),
            _ => None,
        }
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
