//! Framework-compatible fixed-step physics state for detached previews.

mod stage;
pub(crate) use stage::PhysicsStage;
pub use stage::{CallState, StateAddress};

use crate::{diagnostics::AnimationIssue, AnimationError};

use std::{collections::BTreeMap, sync::Arc};
use zipzi_core::state::{DocumentState, PhysicsProjection};

use zipzi_eval::particles::{Observer, Source, System};
struct Read<'a>(&'a DocumentState);
impl Source for Read<'_> {
    fn parameter(&self, id: &str) -> Option<&zipzi_core::Parameter> {
        self.0.parameter(id)
    }
}
struct Trace<'a> {
    trace: Option<&'a mut crate::FunctionTrace>,
    projection: &'a PhysicsProjection,
}
impl Observer for Trace<'_> {
    fn input(&mut self, group: usize, index: usize, substep: u32, value: f32, weight: f32) {
        if let Some(t) = &mut self.trace {
            let slots = &self.projection.groups[group];
            t.write(
                zipzi_core::function::SourceKind::PhysicsInput,
                &slots.group_id,
                &slots.inputs.runtime_to_native[index],
                crate::Contribution {
                    substep: Some(substep),
                    value: Some(value),
                    weight: Some(weight),
                    ..Default::default()
                },
            );
        }
    }
    fn output(
        &mut self,
        group: usize,
        index: usize,
        substep: Option<u32>,
        weight: f32,
        result: &PhysicsOutputSnapshot,
    ) {
        if let Some(t) = &mut self.trace {
            t.physics_output(
                &self.projection.groups[group],
                index,
                substep,
                weight,
                result,
            );
        }
    }
}
pub use zipzi_contract::animation::{PhysicsOutputSnapshot, PhysicsRigSnapshot};

#[derive(Clone)]
pub(crate) struct PhysicsRuntime {
    projection: Option<Arc<PhysicsProjection>>,
    solver: System,
}

/// Detached Physics-only state for rig editing and reference traces.
pub struct PhysicsPreview {
    document: DocumentState,
    state: PhysicsRuntime,
    parameters: BTreeMap<String, f32>,
    diagnostics: Vec<AnimationIssue>,
}

impl PhysicsPreview {
    /// Capture an independent document snapshot at time zero. Later document edits are not observed.
    pub fn new(document: &DocumentState) -> Self {
        let parameters = document
            .parameter_order()
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    document.parameter(id).expect("parameter").default_value,
                )
            })
            .collect();
        Self {
            document: document.clone(),
            state: PhysicsRuntime::new(document),
            parameters,
            diagnostics: Vec::new(),
        }
    }
    /// Borrow current values keyed by parameter UUID without advancing physics.
    pub fn parameters(&self) -> &BTreeMap<String, f32> {
        &self.parameters
    }
    /// Borrow issues from the last advance; reset clears them.
    pub fn diagnostics(&self) -> &[AnimationIssue] {
        &self.diagnostics
    }
    /// Return the immutable content captured by this preview.
    pub fn content_id(&self) -> zipzi_core::state::ContentId {
        self.document.content_id()
    }
    /// Set a parameter UUID value, clamped to its range, without resetting particles.
    /// Missing UUIDs return `Evaluation`; nonfinite values return `InvalidTime`, with no
    /// mutation. Reset discards these inputs and restores document-default parameters.
    pub fn set_parameter(&mut self, id: &str, value: f32) -> Result<(), AnimationError> {
        let parameter = self
            .document
            .parameter(id)
            .ok_or_else(|| AnimationError::Evaluation(format!("missing parameter {id}")))?;
        if !value.is_finite() {
            return Err(AnimationError::InvalidTime);
        }
        self.parameters
            .insert(id.into(), value.clamp(parameter.minimum, parameter.maximum));
        Ok(())
    }
    /// Advance physics by finite, nonnegative seconds and refresh diagnostics.
    /// Uses the asset FPS when present, otherwise the supplied delta. Returns current
    /// parameter values; missing Physics assets leave them unchanged. Invalid deltas
    /// return [`AnimationError::InvalidTime`] before changing state.
    pub fn advance(&mut self, dt: f32) -> Result<&BTreeMap<String, f32>, AnimationError> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(AnimationError::InvalidTime);
        }
        self.diagnostics.clear();
        self.state.evaluate(
            &self.document,
            &mut self.parameters,
            dt,
            &mut self.diagnostics,
            None,
        );
        Ok(&self.parameters)
    }
    /// Initialize particles and physics outputs from current parameters without advancing time.
    /// Returns current parameter values. Does not refresh diagnostics or run other animation stages.
    pub fn stabilize(&mut self) -> &BTreeMap<String, f32> {
        self.state.stabilize(&self.document, &mut self.parameters);
        &self.parameters
    }
    /// Restore document-default parameters and initial physics particles/caches; clear diagnostics.
    /// Previously set parameter inputs are discarded; the captured document remains unchanged.
    pub fn reset(&mut self) {
        self.state.reset(&self.document);
        self.parameters = self
            .document
            .parameter_order()
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    self.document
                        .parameter(id)
                        .expect("parameter")
                        .default_value,
                )
            })
            .collect();
        self.diagnostics.clear();
    }
}

impl PhysicsRuntime {
    pub(crate) fn capture(&mut self, live: &Self) {
        self.projection.clone_from(&live.projection);
        let (a, b) = (&mut self.solver, &live.solver);
        a.solved = b.solved;
        a.remaining = b.remaining;
        a.initialized_inputs = b.initialized_inputs;
        crate::parameter_values::copy_values(&mut a.parameter_cache, &b.parameter_cache);
        crate::parameter_values::copy_values(&mut a.input_cache, &b.input_cache);
        a.rigs.clone_from(&b.rigs);
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        use crate::seek_cache::{map_bytes, vec_bytes};
        self.projection.as_ref().map_or(0, |p| p.estimated_bytes())
            + map_bytes(&self.solver.parameter_cache)
            + map_bytes(&self.solver.input_cache)
            + vec_bytes(&self.solver.rigs)
            + self
                .solver
                .rigs
                .iter()
                .map(|v| {
                    vec_bytes(&v.particles)
                        + vec_bytes(&v.current)
                        + vec_bytes(&v.previous)
                        + vec_bytes(&v.inputs)
                        + vec_bytes(&v.outputs)
                })
                .sum::<usize>()
    }
    pub(crate) fn new(document: &DocumentState) -> Self {
        let projection = document
            .physics_projection()
            .expect("validated physics topology")
            .filter(|projection| !projection.groups.is_empty())
            .map(Arc::new);
        let parameter_cache = if projection.is_none() {
            BTreeMap::new()
        } else {
            document
                .parameter_order()
                .iter()
                .map(|id| {
                    (
                        id.clone(),
                        document.parameter(id).expect("parameter").default_value,
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        let solver = System::new(projection.as_ref().map(|p| &p.executable), parameter_cache);
        Self { projection, solver }
    }

    pub(crate) fn reset(&mut self, document: &DocumentState) {
        *self = Self::new(document);
    }

    pub(crate) fn update_enabled_groups(&mut self, document: &DocumentState) {
        let mut next = Self::new(document);
        if let (Some(old), Some(new)) = (&self.projection, &next.projection) {
            let mut rigs: std::collections::HashMap<_, _> = old
                .groups
                .iter()
                .map(|slots| slots.group_id.as_str())
                .zip(std::mem::take(&mut self.solver.rigs))
                .collect();
            for (slots, rig) in new.groups.iter().zip(&mut next.solver.rigs) {
                if let Some(previous) = rigs.remove(slots.group_id.as_str()) {
                    *rig = previous;
                    next.solver.solved = self.solver.solved;
                }
            }
            next.solver.remaining = self.solver.remaining;
            next.solver.initialized_inputs = self.solver.initialized_inputs;
            std::mem::swap(
                &mut next.solver.parameter_cache,
                &mut self.solver.parameter_cache,
            );
            std::mem::swap(&mut next.solver.input_cache, &mut self.solver.input_cache);
        }
        *self = next;
    }

    fn reapply_outputs(
        &mut self,
        document: &DocumentState,
        parameters: &mut BTreeMap<String, f32>,
        trace: Option<&mut crate::FunctionTrace>,
    ) {
        let Some(projection) = &self.projection else {
            return;
        };
        self.solver.reapply(
            &Read(document),
            &projection.executable,
            parameters,
            &mut Trace { trace, projection },
        );
    }

    pub(crate) fn snapshot(&self, _document: &DocumentState) -> Vec<PhysicsRigSnapshot> {
        if !self.solver.solved {
            return Vec::new();
        }
        let Some(projection) = &self.projection else {
            return Vec::new();
        };
        let asset = &projection.executable;
        asset
            .data
            .settings
            .iter()
            .zip(&self.solver.rigs)
            .zip(&projection.groups)
            .map(|((_setting, rig), slots)| PhysicsRigSnapshot {
                id: slots.group_id.clone(),
                input_ids: slots.inputs.runtime_to_native.clone(),
                output_ids: slots.outputs.runtime_to_native.clone(),
                node_ids: slots.nodes.clone(),
                input_angle: rig.input_angle,
                particles: rig
                    .particles
                    .iter()
                    .map(|p| [p.position.x, p.position.y])
                    .collect(),
                inputs: rig.inputs.clone(),
                outputs: rig.outputs.clone(),
            })
            .collect()
    }

    pub(crate) fn evaluate(
        &mut self,
        document: &DocumentState,
        parameters: &mut BTreeMap<String, f32>,
        dt: f32,
        diagnostics: &mut Vec<AnimationIssue>,
        trace: Option<&mut crate::FunctionTrace>,
    ) {
        let Some(projection) = &self.projection else {
            return;
        };
        let asset = &projection.executable;
        let owner = &document.physics().as_ref().expect("prepared physics").id;
        for disabled in &projection.disabled {
            diagnostics.push(crate::diagnostics::physics_issue(
                owner,
                &disabled.id,
                &disabled.reason,
            ));
        }
        if !self.solver.evaluate(
            &Read(document),
            asset,
            parameters,
            dt,
            &mut Trace { trace, projection },
        ) {
            diagnostics.push(crate::diagnostics::step_limit(owner));
        }
    }

    pub(crate) fn stabilize(
        &mut self,
        document: &DocumentState,
        parameters: &mut BTreeMap<String, f32>,
    ) {
        if let Some(p) = &self.projection {
            self.solver
                .stabilize(&Read(document), &p.executable, parameters);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_core::{Canvas, Parameter, Vec2};
    use zipzi_project::import_physics3;

    const DOC: &str = "00000000-0000-4000-8000-000000000f01";
    const X: &str = "00000000-0000-4000-8000-000000000f02";
    const Y: &str = "00000000-0000-4000-8000-000000000f03";
    const PHYSICS: &str = "00000000-0000-4000-8000-000000000f04";

    fn document(source: &str) -> DocumentState {
        let mut doc =
            DocumentState::new(DOC, Canvas::new(100.0, 100.0, Vec2::default(), 10.0).into())
                .unwrap()
                .builder();
        for (id, runtime) in [(X, "ParamX"), (Y, "ParamY")] {
            assert!(doc
                .create_parameter(Parameter {
                    id: id.into(),
                    runtime_id: runtime.into(),
                    name: runtime.into(),
                    minimum: -1.0,
                    maximum: 1.0,
                    default_value: 0.0,
                    ..Default::default()
                })
                .is_ok());
        }
        import_physics3(&doc.freeze().unwrap().state, PHYSICS, source)
            .unwrap()
            .candidate
    }

    #[test]
    fn observations_keep_the_normalized_angle_of_the_solved_particles() {
        for (reflect, weight, expected) in [(true, 100., 90.), (false, 50., -45.)] {
            let mut source: serde_json::Value = serde_json::from_str(include_str!(
                "../../../fixtures/animation_cpu/thirty.physics3.json"
            ))
            .unwrap();
            let setting = &mut source["PhysicsSettings"][0];
            setting["Input"][0]["Type"] = "Angle".into();
            setting["Input"][0]["Reflect"] = reflect.into();
            setting["Input"][0]["Weight"] = weight.into();
            setting["Normalization"]["Angle"]["Minimum"] = (-90.).into();
            setting["Normalization"]["Angle"]["Maximum"] = 90.into();
            let doc = document(&source.to_string());
            let mut preview = PhysicsPreview::new(&doc);
            preview.set_parameter(X, 1.).unwrap();
            preview.stabilize();
            let stable = preview.state.snapshot(&doc);
            assert_eq!(stable[0].input_angle, expected);
            let tip = stable[0].particles[1];
            assert!((tip[0] - expected.to_radians().sin()).abs() < 1e-5);
            assert!((tip[1] - expected.to_radians().cos()).abs() < 1e-5);

            preview.set_parameter(X, -1.).unwrap();
            // Input changes between fixed steps must not rotate older particles.
            preview.advance(1. / 60.).unwrap();
            let pending = preview.state.snapshot(&doc);
            assert_eq!(pending[0].input_angle, stable[0].input_angle);
            assert_eq!(pending[0].particles, stable[0].particles);
            assert_eq!(pending[0].inputs, stable[0].inputs);
            preview.advance(1. / 60.).unwrap();
            assert_eq!(preview.state.snapshot(&doc)[0].input_angle, -expected);
            // Observation copies retain their original frame after later steps.
            assert_eq!(stable[0].input_angle, expected);
        }
    }

    #[test]
    fn observations_reuse_storage_and_remain_independent() {
        let doc = document(include_str!(
            "../../../fixtures/animation_cpu/thirty.physics3.json"
        ));
        let mut preview = PhysicsPreview::new(&doc);
        preview.set_parameter(X, 1.).unwrap();
        preview.stabilize();
        let pointer = preview.state.solver.rigs[0].inputs.as_ptr();
        let initial = preview.state.snapshot(&doc);
        for _ in 0..100 {
            preview.advance(1. / 30.).unwrap();
            assert_eq!(preview.state.solver.rigs[0].inputs.as_ptr(), pointer);
        }
        preview.set_parameter(X, -1.).unwrap();
        preview.stabilize();
        assert_eq!(preview.state.solver.rigs[0].inputs.as_ptr(), pointer);
        assert_ne!(preview.state.snapshot(&doc)[0].inputs, initial[0].inputs);
        preview.reset();
        assert!(preview.state.snapshot(&doc).is_empty());
        assert_eq!(initial[0].inputs, vec![1.]);
    }

    #[test]
    fn preview_bypass_and_stabilized_baseline_survive_cold_seek() {
        let doc = document(include_str!(
            "../../../fixtures/animation_cpu/thirty.physics3.json"
        ));
        let mut preview = crate::MotionPreview::new(&doc);
        preview.set_base_parameter(X, 1.).unwrap();
        preview.set_physics_stabilized_start(true);
        preview.seek(0.).unwrap();
        let initial = preview.physics_snapshot();
        assert_eq!(initial[0].particles.len(), 2);
        assert_eq!(initial[0].particles[0][0], initial[0].particles[1][0]);
        preview.advance_to_with_progress(0.5, |_, _| true).unwrap();
        preview.seek(0.).unwrap();
        assert_eq!(initial, preview.physics_snapshot());
        preview.set_physics_enabled(false);
        preview.seek(0.5).unwrap();
        assert!(preview.physics_snapshot().is_empty());
        assert_eq!(preview.snapshot().parameters[Y], 0.);
        preview.set_physics_enabled(true);
        preview.seek(0.).unwrap();
        assert_eq!(initial, preview.physics_snapshot());
    }

    #[test]
    fn disabled_middle_group_matches_evaluation_without_that_group() {
        use zipzi_core::document::{PhysicsPatch, PhysicsProperty, PhysicsRigPatch};

        let mut source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../fixtures/animation_cpu/multi.physics3.json"
        ))
        .unwrap();
        let mut tail = source["PhysicsSettings"][0].clone();
        tail["Id"] = "PhysicsTail".into();
        source["PhysicsSettings"].as_array_mut().unwrap().push(tail);
        let meta = &mut source["Meta"];
        meta["PhysicsDictionary"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"Id": "PhysicsTail", "Name": "Tail"}));
        meta["PhysicsSettingCount"] = 3.into();
        meta["TotalInputCount"] = 3.into();
        meta["TotalOutputCount"] = 3.into();
        meta["VertexCount"] = 6.into();

        let doc = document(&source.to_string());
        let asset = doc.physics().as_deref().unwrap();
        let middle = &asset.data.settings[1];
        let mut builder = doc.builder();
        builder
            .patch_physics(&PhysicsPatch {
                asset_id: asset.id.clone(),
                asset_changes: vec![],
                rig: Some(PhysicsRigPatch {
                    group_id: middle.id.clone(),
                    changes: vec![PhysicsProperty::Enabled(false)],
                }),
            })
            .unwrap();
        let disabled = builder.freeze().unwrap().state;

        let mut filtered = asset.clone();
        filtered.data.settings.remove(1);
        filtered
            .data
            .meta
            .dictionary
            .retain(|entry| entry.id != middle.id);
        let mut builder = doc.builder();
        builder.replace_physics(Some(filtered)).unwrap();
        let removed = builder.freeze().unwrap().state;
        let evaluate = |state| {
            let mut preview = crate::MotionPreview::new(state);
            preview.set_base_parameter(X, 0.7).unwrap();
            preview.set_physics_stabilized_start(true);
            preview.seek(0.3).unwrap();
            (
                preview.physics_snapshot(),
                preview.snapshot().parameters.clone(),
            )
        };

        assert_eq!(evaluate(&doc).0.len(), 3);
        let actual = evaluate(&disabled);
        assert_eq!(actual, evaluate(&removed));
        assert_eq!(actual.0[1].id, asset.data.settings[2].id);
        assert_eq!(
            actual.0[1].output_ids,
            [asset.data.settings[2].outputs[0].id.clone()]
        );
    }

    #[test]
    #[allow(clippy::excessive_precision)] // Expected values are copied from the official trace.
    fn official_physics_fps_traces() {
        let cases: [(&str, [f32; 6]); 4] = [
            (
                include_str!("../../../fixtures/animation_cpu/missing.physics3.json"),
                [
                    0.0,
                    0.0,
                    -0.654304147,
                    -0.307027221,
                    0.951560616,
                    -0.46348238,
                ],
            ),
            (
                include_str!("../../../fixtures/animation_cpu/zero.physics3.json"),
                [
                    0.0,
                    0.0,
                    -0.654304147,
                    -0.307027221,
                    0.951560616,
                    -0.46348238,
                ],
            ),
            (
                include_str!("../../../fixtures/animation_cpu/thirty.physics3.json"),
                [
                    0.0,
                    0.0,
                    -0.212036729,
                    -0.424073458,
                    0.786318183,
                    -0.315223336,
                ],
            ),
            (
                include_str!("../../../fixtures/animation_cpu/multi.physics3.json"),
                [
                    0.0,
                    0.0,
                    -0.0833962262,
                    -0.166792452,
                    0.311171353,
                    -0.122322865,
                ],
            ),
        ];
        for (source, expected) in cases {
            let doc = document(source);
            let mut physics = PhysicsRuntime::new(&doc);
            for (index, (dt, input)) in [
                (1.0 / 60.0, 0.0),
                (1.0 / 60.0, 1.0),
                (1.0 / 60.0, 1.0),
                (1.0 / 60.0, -1.0),
                (1.0 / 30.0, -1.0),
                (0.1, 0.0),
            ]
            .into_iter()
            .enumerate()
            {
                let mut values = BTreeMap::from([(X.into(), input), (Y.into(), 0.0)]);
                physics.evaluate(&doc, &mut values, dt, &mut Vec::new(), None);
                assert!(
                    (values[Y] - expected[index]).abs() < 0.0001,
                    "fps={:?} frame={index} actual={} expected={}",
                    doc.physics().as_deref().unwrap().data.meta.fps,
                    values[Y],
                    expected[index]
                );
            }
        }
    }
}
