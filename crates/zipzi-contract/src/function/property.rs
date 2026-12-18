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
        use PropertyKey as K;
        match channel {
            M::Unspecified => Self::Unspecified,
            M::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category,
                runtime_id,
            },
            M::Model { runtime_id } if runtime_id == "Opacity" => Self::Property {
                key: K::ModelOpacity,
                contribution: Contribution::Absolute,
            },
            M::Model { runtime_id } => Self::ModelEffect { runtime_id },
            M::Parameter { parameter_id } => Self::Property {
                key: K::Parameter {
                    parameter: parameter_id,
                },
                contribution: Contribution::Absolute,
            },
            M::PartOpacity { part_id } => Self::Property {
                key: K::PartOpacity { part: part_id },
                contribution: Contribution::Absolute,
            },
            M::MeshAppearance { mesh_id, channel } => Self::Property {
                key: K::MeshAppearance {
                    mesh: mesh_id,
                    channel,
                },
                contribution: Contribution::Offset,
            },
        }
    }

    pub fn motion_channel(&self) -> Option<MotionTrackTarget> {
        use MotionTrackTarget as M;
        use PropertyKey as K;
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
            Self::Property {
                key: K::ModelOpacity,
                contribution: Contribution::Absolute,
            } => M::Model {
                runtime_id: "Opacity".into(),
            },
            Self::Property {
                key: K::Parameter { parameter },
                contribution: Contribution::Absolute,
            } => M::Parameter {
                parameter_id: parameter.clone(),
            },
            Self::Property {
                key: K::PartOpacity { part },
                contribution: Contribution::Absolute,
            } => M::PartOpacity {
                part_id: part.clone(),
            },
            Self::Property {
                key: K::MeshAppearance { mesh, channel },
                contribution: Contribution::Offset,
            } => M::MeshAppearance {
                mesh_id: mesh.clone(),
                channel: *channel,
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
