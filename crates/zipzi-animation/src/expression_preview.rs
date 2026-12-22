use crate::{expression::ExpressionRuntime, AnimationError};
use std::{collections::BTreeMap, sync::Arc};
use zipzi_core::{evaluate_frame, state::DocumentState, DrawableFrame, PreviewValues};

/// Detached Expression-stage values at one preview time.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeSnapshot {
    /// Absolute preview time in seconds.
    pub time: f32,
    /// Parameter UUIDs and their final, clamped values.
    pub parameters: BTreeMap<String, f32>,
    /// Active expression UUIDs in queue order, including fading-out entries.
    pub active_expressions: Vec<String>,
}

/// A deterministic Expression-stage preview. `seek` replays the same fixed
/// steps from the initial state, including activation order.
#[derive(Clone)]
pub struct ExpressionPreview {
    document: Arc<DocumentState>,
    base: BTreeMap<String, f32>,
    snapshot: RuntimeSnapshot,
    stage: ExpressionRuntime,
}

impl ExpressionPreview {
    /// Capture an independent document snapshot at time zero. Later document edits are not observed.
    pub fn new(document: &DocumentState) -> Self {
        let base = document
            .parameter_order()
            .iter()
            .map(|id| {
                let parameter = document.parameter(id).expect("ordered parameter exists");
                (id.clone(), parameter.default_value)
            })
            .collect::<BTreeMap<_, _>>();
        Self {
            document: Arc::new(document.clone()),
            snapshot: RuntimeSnapshot {
                time: 0.0,
                parameters: base.clone(),
                active_expressions: Vec::new(),
            },
            base,
            stage: ExpressionRuntime::default(),
        }
    }

    /// Return the immutable content captured by this preview.
    pub fn content_id(&self) -> zipzi_core::state::ContentId {
        self.document.content_id()
    }

    /// Borrow the current snapshot without advancing playback.
    pub fn snapshot(&self) -> &RuntimeSnapshot {
        &self.snapshot
    }

    /// Set a parameter UUID baseline, clamp it to its range, then reset playback.
    /// Retains schedules. Missing UUIDs/nonfinite values return [`AnimationError::Evaluation`]
    /// without changing state. Motion preview also clears seek checkpoints/statistics.
    pub fn set_base_parameter(&mut self, id: &str, value: f32) -> Result<(), AnimationError> {
        let parameter = self.document.parameter(id);
        if !value.is_finite() || parameter.is_none() {
            return Err(AnimationError::Evaluation(format!(
                "invalid parameter {id}"
            )));
        }
        let parameter = parameter.expect("checked above");
        self.base
            .insert(id.into(), value.clamp(parameter.minimum, parameter.maximum));
        self.reset();
        Ok(())
    }

    /// Schedule an expression UUID at an absolute time in seconds; equal-time calls retain order.
    /// Activation starts on the first update at or after the scheduled time.
    /// Returns `InvalidTime` for nonfinite/negative time, `PastActivation` for past time,
    /// or `MissingExpression` for an unknown UUID. Unconfigured and unresolved
    /// entries are skipped by the shared expression projection. Failure preserves
    /// state; Motion preview clears its cache on success.
    pub fn schedule_expression(&mut self, id: &str, time: f32) -> Result<(), AnimationError> {
        self.stage
            .schedule(&self.document, self.snapshot.time, id, time)
    }

    /// Restore time zero and baseline parameters; retain the activation schedule.
    /// Time-zero activations are evaluated by `advance(0)` or `seek(0)`, not by reset.
    pub fn reset(&mut self) {
        self.snapshot = RuntimeSnapshot {
            time: 0.0,
            parameters: self.base.clone(),
            active_expressions: Vec::new(),
        };
        self.stage.reset();
    }

    /// Advance by finite, nonnegative seconds and return the resulting snapshot.
    /// A zero delta evaluates activations due now. Invalid delta or clock overflow
    /// returns [`AnimationError::InvalidTime`] before changing playback.
    pub fn advance(&mut self, dt: f32) -> Result<&RuntimeSnapshot, AnimationError> {
        if !dt.is_finite() || dt < 0.0 || !((self.snapshot.time + dt).is_finite()) {
            return Err(AnimationError::InvalidTime);
        }
        let time = self.snapshot.time + dt;
        if self.stage.has_links() {
            let mut stage = self.stage.clone();
            let mut parameters = self.base.clone();
            stage.evaluate(&self.document, time, &mut parameters, None)?;
            self.snapshot = RuntimeSnapshot {
                time,
                parameters,
                active_expressions: stage.active_ids(),
            };
            self.stage = stage;
        } else {
            self.advance_in_place(time)?;
        }
        Ok(&self.snapshot)
    }

    fn advance_in_place(&mut self, time: f32) -> Result<(), AnimationError> {
        self.snapshot.parameters.clone_from(&self.base);
        self.stage
            .evaluate(&self.document, time, &mut self.snapshot.parameters, None)?;
        self.snapshot.time = time;
        self.snapshot.active_expressions = self.stage.active_ids();
        Ok(())
    }

    /// Replay at 60 Hz, with a final short step. The schedule and base inputs
    /// stay fixed, so repeated seeks produce identical snapshots.
    /// Time zero evaluates one zero-length step. Nonfinite/negative time returns
    /// `InvalidTime`; time * 60 above one million returns `SeekLimit` before reset.
    /// This standalone preview has no checkpoint cache.
    pub fn seek(&mut self, time: f32) -> Result<&RuntimeSnapshot, AnimationError> {
        let steps = crate::replay::steps(time)?;
        let mut candidate = self.clone();
        candidate.reset();
        zipzi_eval::executor::replay(
            &mut candidate,
            steps,
            0,
            |_, _| (),
            |c, u| c.advance_in_place(u.time as f32),
            |_, _, _| Ok(()),
        )?;
        *self = candidate;
        Ok(&self.snapshot)
    }

    /// Evaluate drawable geometry from current parameter values without advancing playback.
    /// Returns [`AnimationError::Evaluation`] when core geometry evaluation fails.
    pub fn evaluate_drawables(&self) -> Result<DrawableFrame, AnimationError> {
        let values: PreviewValues = self
            .snapshot
            .parameters
            .iter()
            .map(|(id, value)| (id.clone(), *value))
            .collect();
        let mut frame = DrawableFrame::default();
        let status = evaluate_frame(&self.document, &values, &mut frame);
        if status.is_ok() {
            Ok(frame)
        } else {
            Err(AnimationError::Evaluation(format!(
                "{}: {}",
                status.code, status.message
            )))
        }
    }
}
