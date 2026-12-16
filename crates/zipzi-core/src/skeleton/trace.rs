//! Observation during the original ordered solve. Never retained by a solver.
use crate::Status;
use serde::Serialize;

#[derive(Default, Clone, Debug, Serialize)]
pub struct RigFunctionTrace {
    pub sliders: Vec<SliderStep>,
    pub writes: Vec<SliderWrite>,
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
