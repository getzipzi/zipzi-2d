//! Observation during the original ordered solve. Never retained by a solver.
use crate::Status;
use serde::Serialize;

#[derive(Default, Clone, Debug, Serialize)]
pub struct RigFunctionTrace {
    pub solvers: Vec<SolverStep>,
    #[serde(skip)]
    pub(super) bone_count: usize,
    #[serde(skip)]
    pub(super) path_points: usize,
    pub sliders: Vec<SliderStep>,
    pub writes: Vec<SliderWrite>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoneSample {
    pub local: super::BoneLocal,
    pub world: super::BoneWorld,
}

#[derive(Clone, Debug, Serialize)]
pub struct SolverStep {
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
}

#[derive(Clone, Debug, Serialize)]
pub struct SliderWrite {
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
        before: Option<f32>,
        value: f32,
        after: f32,
    ) -> Result<(), Status> {
        if self.writes.len() >= 100_000 {
            return Err(Status::error("RESOURCE_LIMIT", "Too many slider writes"));
        }
        self.writes.push(SliderWrite {
            step: self.sliders.len() - 1,
            application: application.into(),
            before,
            value,
            after,
        });
        Ok(())
    }
}
