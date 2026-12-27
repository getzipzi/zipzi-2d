//! One character-level invocation per playback step. A solver may take zero
//! or many substeps. All consumers borrow the same published port values.
use super::{DocumentState, PhysicsOutputSnapshot, PhysicsRuntime};
use crate::{FunctionTrace, MotionSnapshot};
use serde::Serialize;
use zipzi_core::function::physics_instance;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct StateAddress {
    pub session: String,
    pub instance: String,
    pub activation: Option<usize>,
    pub path: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallState {
    pub address: StateAddress,
    pub steps: u64,
    pub integrations: u64,
    pub stabilizations: u64,
    pub last_substeps: u32,
    pub remainder: f32,
    pub slots: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spring: Option<Box<zipzi_core::skeleton::Spring>>,
}

#[derive(Clone)]
pub(crate) struct PhysicsStage {
    pub(crate) runtime: PhysicsRuntime,
    steps: u64,
}

impl PhysicsStage {
    pub(crate) fn capture(&mut self, live: &Self) {
        self.steps = live.steps;
        self.runtime.capture(&live.runtime);
    }

    pub(crate) fn new(document: &DocumentState) -> Self {
        Self {
            runtime: PhysicsRuntime::new(document),
            steps: 0,
        }
    }

    pub(crate) fn step(
        &mut self,
        document: &DocumentState,
        snapshot: &mut MotionSnapshot,
        dt: f32,
        reapply: bool,
        stabilized: bool,
        mut trace: Option<&mut FunctionTrace>,
    ) {
        if !reapply || dt > 0. {
            self.steps += 1;
        }
        self.runtime.evaluate(
            document,
            &mut snapshot.parameters,
            dt,
            &mut snapshot.diagnostics,
            trace.as_deref_mut(),
        );
        if reapply || (stabilized && dt == 0.) {
            self.runtime
                .reapply_outputs(document, &mut snapshot.parameters, trace);
        }
    }

    pub(crate) fn states(&self, document: &DocumentState, session: &str) -> Vec<CallState> {
        let Some(projection) = &self.runtime.projection else {
            return vec![];
        };
        let instance = physics_instance(&document.physics().as_ref().unwrap().id);
        projection
            .groups
            .iter()
            .zip(&self.runtime.solver.rigs)
            .map(|(group, rig)| CallState {
                address: StateAddress {
                    session: session.into(),
                    instance: instance.clone(),
                    activation: None,
                    path: vec![group.group_id.clone()],
                },
                steps: self.steps,
                integrations: rig.integrations,
                stabilizations: rig.stabilizations,
                last_substeps: rig.last_substeps,
                remainder: self.runtime.solver.remaining,
                slots: group.nodes.clone(),
                spring: None,
            })
            .collect()
    }

    pub(crate) fn output(
        &self,
        document: &DocumentState,
        address: &StateAddress,
        port: &str,
    ) -> Option<&PhysicsOutputSnapshot> {
        if address.activation.is_some()
            || address.instance != physics_instance(&document.physics().as_ref()?.id)
        {
            return None;
        }
        let [id] = address.path.as_slice() else {
            return None;
        };
        let groups = &self.runtime.projection.as_ref()?.groups;
        let i = groups.iter().position(|s| s.group_id == *id)?;
        let slot = groups[i]
            .outputs
            .runtime_to_native
            .iter()
            .position(|p| p == port)?;
        self.runtime.solver.rigs[i].outputs[slot].as_ref()
    }
}
