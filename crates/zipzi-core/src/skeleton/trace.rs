//! Observation during the original ordered solve. Never retained by a solver.
use super::ConstraintChannel;
use crate::{function::Unit, Status};
use serde::Serialize;

#[derive(Default, Clone, Debug, Serialize)]
pub struct RigFunctionTrace {
    #[serde(skip)]
    pub discrete: Vec<DiscreteWrite>,
    #[serde(skip)]
    pub shape_scalars: Vec<ShapeScalarWrite>,
    #[serde(skip)]
    pub mesh_scalars: std::collections::HashMap<String, [Option<f32>; 7]>,
    #[serde(skip)]
    pub slot_colors: Vec<SlotColorWrite>,
    #[serde(skip)]
    pub slider_frames: std::collections::BTreeMap<usize, DiscreteWrite>,
    pub solvers: Vec<SolverStep>,
    pub function_steps: Vec<FunctionStep>,
    pub candidates: Vec<ConstraintCandidate>,
    pub reads: Vec<ConstraintRead>,
    pub disabled: Vec<String>,
    #[serde(skip)]
    pub(super) position: usize,
    #[serde(skip)]
    pub(super) bone_count: usize,
    #[serde(skip)]
    pub(super) path_points: usize,
    pub sliders: Vec<SliderStep>,
    pub writes: Vec<SliderWrite>,
}

#[derive(Debug, Clone)]
pub struct ShapeScalarWrite {
    pub application: String,
    pub before: Option<f32>,
    pub value: f32,
    pub after: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct SlotColorWrite {
    pub application: String,
    pub slot: String,
    pub channel: super::SlotColorChannel,
    pub setup: f32,
    pub value: f32,
    pub motion_weight: f32,
}

/// Discrete identity stays typed. A missing placeholder explicitly clears the slot.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscreteValue {
    Attachment { placeholder_id: Option<String> },
    Sequence { frame: usize },
    SlotOrder { value: i32 },
    MeshOrder { value: i32 },
}
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum DiscretePosition {
    Time {
        seconds: f32,
        key_time: f32,
    },
    Parameter {
        coordinate: f32,
        key_coordinate: f32,
    },
}
impl DiscretePosition {
    pub fn seconds(&self) -> Option<f32> {
        match self {
            Self::Time { seconds, .. } => Some(*seconds),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiscreteWrite {
    pub application: String,
    pub target: String,
    #[serde(flatten)]
    pub position: DiscretePosition,
    pub key: String,
    pub value: DiscreteValue,
    pub overridden: bool,
}

impl DiscreteWrite {
    pub fn attachment(app: &str, slot: &str, seconds: f32, key: &super::AttachmentKey) -> Self {
        Self {
            application: app.into(),
            target: slot.into(),
            position: DiscretePosition::Time {
                seconds,
                key_time: key.time,
            },
            key: key.id.clone(),
            value: DiscreteValue::Attachment {
                placeholder_id: key.placeholder_id.clone(),
            },
            overridden: false,
        }
    }
    pub fn sequence(
        app: &str,
        mesh: &str,
        seconds: f32,
        keys: &[super::SequenceKey],
        frame: usize,
    ) -> Self {
        let key = &keys[keys.partition_point(|k| k.time <= seconds) - 1];
        Self {
            application: app.into(),
            target: mesh.into(),
            position: DiscretePosition::Time {
                seconds,
                key_time: key.time,
            },
            key: key.id.clone(),
            value: DiscreteValue::Sequence { frame },
            overridden: false,
        }
    }
}

/// Evaluation precedes constraint activation. A missing value is an inactive
/// sample, distinct from an active candidate that the solver did not consume.
#[derive(Clone, Debug, Serialize)]
pub struct ConstraintCandidate {
    pub application: String,
    pub constraint: String,
    pub channel: ConstraintChannel,
    pub unit: Unit,
    pub value: Option<f32>,
}

/// One actual channel read in the ordered solve. The track is captured before
/// pending writes. Only writes with index < preceding_writes can reach this read.
#[derive(Clone, Debug, Serialize)]
pub struct ConstraintRead {
    pub constraint: String,
    pub channel: ConstraintChannel,
    pub position: usize,
    pub preceding_writes: usize,
    pub setup: f32,
    pub track: Option<f32>,
    pub driven: Option<f32>,
    pub value: f32,
    pub consumed: bool,
    /// Wind is used once per fixed simulation step, never by pose interpolation.
    pub substeps: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoneSample {
    pub local: super::BoneLocal,
    pub world: super::BoneWorld,
}

#[derive(Clone, Debug, Serialize)]
pub struct SolverStep {
    pub position: usize,
    /// Number of Slider applications already consumed by the ordered solve.
    pub preceding_writes: usize,
    pub applied: zipzi_contract::spatial::AppliedConstraint,
    pub target: Option<BoneSample>,
    /// Deformed control points consumed by Path, in solver order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<[f64; 2]>,
    /// In applied.bone_ids order, captured at this position, before later solvers.
    pub before: Vec<BoneSample>,
    pub after: Vec<BoneSample>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SliderStep {
    pub instance: String,
    /// Manual time or the actual bone component at this position.
    pub input: f64,
    pub mapped_time: f64,
    pub sample_time: f64,
    pub mix: f32,
    pub additive: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SliderWrite {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub constraint: Option<(String, ConstraintChannel)>,
    pub step: usize,
    pub application: String,
    pub before: Option<f32>,
    pub value: f32,
    pub after: f32,
}

impl RigFunctionTrace {
    pub(super) fn slider(&mut self, step: SliderStep) -> Result<(), Status> {
        if self.sliders.len() >= 4096 {
            return Err(Status::error("RESOURCE_LIMIT", "Too many slider calls"));
        }
        self.sliders.push(step);
        Ok(())
    }
    pub(super) fn write(
        &mut self,
        application: &str,
        constraint: Option<(String, ConstraintChannel)>,
        before: Option<f32>,
        value: f32,
        after: f32,
    ) -> Result<(), Status> {
        if self.writes.len() >= 100_000 {
            return Err(Status::error("RESOURCE_LIMIT", "Too many slider writes"));
        }
        self.writes.push(SliderWrite {
            constraint,
            step: self.sliders.len() - 1,
            application: application.into(),
            before,
            value,
            after,
        });
        Ok(())
    }
}

/// Snapshot at the actual ordered read, including unavailable bone inputs.
#[derive(Clone, Debug, Serialize)]
pub struct FunctionStep {
    pub preceding_writes: usize,
    pub constraint: String,
    pub position: usize,
    pub definition: String,
    pub inputs: std::collections::BTreeMap<String, Option<f32>>,
    pub outputs: Vec<RotationWrite>,
}
#[derive(Clone, Debug, Serialize)]
pub struct RotationWrite {
    pub application: String,
    pub bone: String,
    pub port: String,
    pub before: f32,
    pub value: Option<f32>,
    pub weight: f32,
    pub after: f32,
}
