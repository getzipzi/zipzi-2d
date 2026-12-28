//! Session-owned preview evaluation. Published frames are immutable snapshots.
use std::{collections::HashSet, sync::Arc};

use crate::{
    DrawableFrame, FrameEvaluator, PreviewValues, Status, evaluation::EvaluatedRigPose,
    state::DocumentState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameKey {
    generation: u64,
    inputs: crate::state::ContentId,
    preview_revision: u64,
}

/// Session-local exclusions from the character pose. An ordinary shape is a
/// single binding even when it supplies several columns of the same table.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CharacterExclusions {
    /// Evaluate the authored base pose, including static rig constraints, without Character.
    pub setup: bool,
    pub applications: HashSet<String>,
    pub shape_targets: HashSet<String>,
}

impl CharacterExclusions {
    pub(crate) fn includes(&self, app: &crate::function::Application) -> bool {
        !self.setup && !self.applications.contains(&app.id)
    }

    pub(crate) fn includes_shape(&self, target: &str) -> bool {
        !self.setup && !self.shape_targets.contains(target)
    }
}

/// One instance per editing session. Call `reset` when replacing a document,
/// Evaluation inputs and preview values have independent cache keys.
#[derive(Debug, Default)]
pub struct PreviewState {
    values: PreviewValues,
    revision: u64,
    cached: Option<(FrameKey, Result<Arc<DrawableFrame>, Status>)>,
    evaluator: FrameEvaluator,
    output: DrawableFrame,
    evaluations: u64,
    capture_rig: bool,
    rig_pose: Option<Arc<EvaluatedRigPose>>,
}

impl PreviewState {
    pub fn with_rig_pose() -> Self {
        Self {
            capture_rig: true,
            ..Self::default()
        }
    }

    /// Rig geometry captured during the last successful frame evaluation.
    pub fn rig_pose(&self) -> Option<Arc<EvaluatedRigPose>> {
        self.rig_pose.clone()
    }

    /// Local, post-control grid coordinates. Never part of the authored inputs.
    pub fn shape_slice(&self) -> &PreviewValues {
        &self.evaluator.shape_slice
    }

    pub fn set_shape_slice(&mut self, slice: PreviewValues) {
        if self.evaluator.shape_slice != slice {
            self.evaluator.shape_slice = slice;
            self.revision += 1;
            self.invalidate();
        }
    }

    pub fn character_exclusions(&self) -> &CharacterExclusions {
        &self.evaluator.exclusions
    }

    pub fn set_setup(&mut self, setup: bool) {
        if self.evaluator.exclusions.setup != setup {
            self.evaluator.exclusions.setup = setup;
            self.revision += 1;
            self.invalidate();
        }
    }

    pub fn set_character_exclusions(&mut self, exclusions: CharacterExclusions) {
        if self.evaluator.exclusions != exclusions {
            self.evaluator.exclusions = exclusions;
            self.revision += 1;
            self.invalidate();
        }
    }

    pub fn values(&self) -> &PreviewValues {
        &self.values
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn evaluation_count(&self) -> u64 {
        self.evaluations
    }

    pub fn invalidate(&mut self) {
        self.rig_pose = None;
        if let Some((_, Ok(frame))) = self.cached.take() {
            if let Ok(frame) = Arc::try_unwrap(frame) {
                self.output = frame;
            }
        }
    }

    pub fn reset(&mut self) {
        self.evaluator.shape_slice.clear();
        self.evaluator.exclusions = Default::default();
        self.values.clear();
        self.revision += 1;
        self.invalidate();
    }

    pub fn retain_parameters(&mut self, doc: &DocumentState) {
        let before = self.values.len() + self.evaluator.shape_slice.len();
        self.evaluator
            .shape_slice
            .retain(|id, _| doc.character_input(id).is_some());
        self.values
            .retain(|id, _| doc.character_input(id).is_some());
        if before != self.values.len() + self.evaluator.shape_slice.len() {
            self.revision += 1;
            self.invalidate();
        }
    }

    fn evaluate(
        evaluator: &mut FrameEvaluator,
        output: &mut DrawableFrame,
        doc: &DocumentState,
        values: &PreviewValues,
        capture_rig: bool,
    ) -> Result<(Arc<DrawableFrame>, Option<Arc<EvaluatedRigPose>>), Status> {
        let mut pose = (capture_rig && doc.rig().is_some()).then(|| EvaluatedRigPose {
            paths: Some(Vec::new()),
            ..Default::default()
        });
        let status = if let Some(pose) = &mut pose {
            evaluator.evaluate_rig_with_pose(doc, values, Default::default(), output, pose)
        } else {
            evaluator.evaluate(doc, values, output)
        };
        if !status.is_ok() {
            return Err(status);
        }
        Ok((Arc::new(std::mem::take(output)), pose.map(Arc::new)))
    }

    pub fn frame(
        &mut self,
        doc: &DocumentState,
        generation: u64,
    ) -> Result<Arc<DrawableFrame>, Status> {
        let key = FrameKey {
            generation,
            inputs: doc.frame_input_id(),
            preview_revision: self.revision,
        };
        if let Some((cached_key, result)) = &self.cached {
            if *cached_key == key {
                return result.clone();
            }
        }
        self.evaluations += 1;
        let evaluated = Self::evaluate(
            &mut self.evaluator,
            &mut self.output,
            doc,
            &self.values,
            self.capture_rig,
        );
        self.invalidate();
        let result = evaluated.map(|(frame, pose)| {
            self.rig_pose = pose;
            frame
        });
        self.cached = Some((key, result.clone()));
        result
    }

    /// Evaluate before committing. Failure preserves parameters, version and cached frame.
    pub fn replace(
        &mut self,
        doc: &DocumentState,
        generation: u64,
        values: PreviewValues,
    ) -> Result<bool, Status> {
        let changed = self.values != values;
        if !changed {
            let key = FrameKey {
                generation,
                inputs: doc.frame_input_id(),
                preview_revision: self.revision,
            };
            if let Some((cached_key, Ok(_))) = &self.cached {
                if *cached_key == key {
                    return Ok(false);
                }
            }
        }
        self.evaluations += 1;
        let (frame, pose) = Self::evaluate(
            &mut self.evaluator,
            &mut self.output,
            doc,
            &values,
            self.capture_rig,
        )?;
        self.invalidate();
        self.rig_pose = pose;
        self.values = values;
        self.revision += u64::from(changed);
        self.cached = Some((
            FrameKey {
                generation,
                inputs: doc.frame_input_id(),
                preview_revision: self.revision,
            },
            Ok(frame),
        ));
        Ok(changed)
    }
}
