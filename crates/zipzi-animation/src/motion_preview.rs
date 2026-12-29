//! Detached MotionBehavior V2 preview for typed project clips.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use zipzi_core::{
    evaluation::{EvaluatedRigPose, EvaluationTimings},
    state::DocumentState,
    DrawableFrame, FrameEvaluator, PreviewValues,
};

use crate::expression::{ExpressionRuntime, ExpressionTransition};
use crate::motion_runtime::MotionRuntime;
use crate::physics::PhysicsStage;
use crate::pose::PoseRuntime;
use crate::seek_cache::{CachedStep, Checkpoint, SeekCache};
use crate::{AnimationError, SeekCacheStats};

pub use zipzi_contract::animation::{MotionEventFired, MotionPlaybackPosition, MotionSnapshot};

/// Identity of the last successful preview operation. This is evidence of
/// provenance, not a serialized simulation state or a replay recipe.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MotionOperation {
    pub preview_id: String,
    pub sequence: u64,
    pub kind: MotionOperationKind,
    pub actual_time: f32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum MotionOperationKind {
    SetMotionFadesEnabled {
        enabled: bool,
    },
    SetPhysicsEnabled {
        enabled: bool,
    },
    SetPhysicsStabilizedStart {
        enabled: bool,
    },
    Created,
    Reset,
    SetBaseParameter {
        parameter_id: String,
        value: f32,
    },
    ScheduleMotion {
        motion_id: String,
        time: f32,
    },
    ScheduleMotionRegistration {
        registration_id: String,
        motion_id: String,
        time: f32,
    },
    ScheduleMotionEntry {
        group: String,
        index: usize,
        motion_id: String,
        time: f32,
    },
    ScheduleExpression {
        expression_id: String,
        time: f32,
    },
    ReplaceExpressionSchedule {
        activations: Vec<(String, f32, ExpressionTransition)>,
    },
    ScheduleParameterInput {
        parameter_id: String,
        time: f32,
        value: f32,
    },
    ReleaseParameterInput {
        parameter_id: String,
        time: f32,
    },
    Advance {
        dt: f32,
    },
    Seek {
        requested_time: f32,
    },
    StabilizePhysics,
}

#[derive(Default)]
struct GeometryWorkspace {
    integrated: Option<crate::skeletal::SkeletalSample<'static>>,
    skeletal: crate::skeletal::SkeletalLibrary,
    values: PreviewValues,
    evaluator: FrameEvaluator,
}

/// Additional work around the core evaluator during a timed preview query.
#[derive(Clone, Copy, Debug, Default)]
pub struct PreviewGeometryTimings {
    pub workspace_setup: Duration,
    pub core: EvaluationTimings,
    pub part_opacity: Duration,
}

/// Detached combined preview with immutable assets and bounded canonical seek checkpoints.
/// Create a new preview after authoring edits; playback never edits the source document.
pub struct MotionPreview {
    document: Arc<DocumentState>,
    source_identity: Option<zipzi_contract::kernel::QuerySource>,
    base: BTreeMap<String, f32>,
    snapshot: MotionSnapshot,
    // Private storage for rollback. Published trace predecessors and seek
    // cache entries are immutable until their last reader releases them.
    spare: Option<Box<Checkpoint>>,
    controls: Option<Arc<zipzi_core::function::ControlFrame>>,
    control_workspace: zipzi_core::function::ControlWorkspace,
    pose: PoseRuntime,
    physics: PhysicsStage,
    physics_enabled: bool,
    motion_fades_enabled: bool,
    skeletal_physics: bool,
    physics_stabilized_start: bool,
    expressions: ExpressionRuntime,
    motion: MotionRuntime,
    breath_targets: Arc<[String]>,
    cache: SeekCache,
    operation: MotionOperation,
    // Scratch only, not simulation state. A mutex preserves the shared-reference
    // API and Send + Sync while independent previews use independent workspaces.
    geometry: Mutex<GeometryWorkspace>,
    canonical_step: Option<u32>,
    // Full simulation state before a presentation-only fractional tail.
    fractional_base: Option<Checkpoint>,
    // A trace can repeat only the last solve on an isolated predecessor.
    before_display: Option<Arc<Checkpoint>>,
    // Realtime frames may end with a substep shorter than the requested dt.
    realtime_delta: Option<f32>,
    // These checkpoints inherit live state and cannot follow a cold rewind.
    live_physics: bool,
}

/// Optional automatic inputs for live preview. The blink seed makes seeks repeatable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutomaticEffects {
    pub blink_seed: Option<u32>,
    pub breath: bool,
}

impl AutomaticEffects {
    pub fn enabled(self) -> bool {
        self.blink_seed.is_some() || self.breath
    }
}

impl MotionPreview {
    /// Capture an independent document snapshot at time zero. Later document edits are not observed.
    pub fn new(document: &DocumentState) -> Self {
        Self::from_shared(Arc::new(document.clone()))
    }

    /// Create an interactive preview with automatic blinking and breathing.
    /// The seed fixes the blink schedule across seeks and replay checkpoints.
    pub fn interactive(document: &DocumentState, seed: u32) -> Self {
        Self::with_automatic_effects(
            document,
            AutomaticEffects {
                blink_seed: Some(seed),
                breath: true,
            },
        )
    }

    pub fn with_automatic_effects(document: &DocumentState, effects: AutomaticEffects) -> Self {
        let mut preview = Self::new(document);
        if let Some(seed) = effects.blink_seed {
            preview.motion.enable_auto_eye_blink(
                seed,
                document
                    .editor_state()
                    .blink_timing
                    .unwrap_or(zipzi_core::function::AutoEyeBlinkDef::STANDARD),
            );
        }
        if effects.breath {
            preview.breath_targets = document.breath_preview_parameters().into();
        }
        preview
    }

    fn from_shared(document: Arc<DocumentState>) -> Self {
        let base: BTreeMap<String, f32> = document
            .parameter_order()
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    document
                        .parameter(id)
                        .expect("ordered parameter")
                        .default_value,
                )
            })
            .collect();
        let mut parameters = base.clone();
        let mut virtual_controls = BTreeMap::new();
        let pose = PoseRuntime::new(&document, &mut parameters, &mut virtual_controls);
        let (model_opacity, diagnostics) = crate::model_opacity::initial(&document, &parameters);
        Self {
            document: Arc::clone(&document),
            source_identity: None,
            geometry: Mutex::default(),
            spare: None,
            canonical_step: None,
            fractional_base: None,
            before_display: None,
            realtime_delta: None,
            live_physics: false,
            cache: SeekCache::default(),
            operation: MotionOperation {
                preview_id: uuid::Uuid::new_v4().to_string(),
                sequence: 0,
                kind: MotionOperationKind::Created,
                actual_time: 0.0,
            },
            motion: MotionRuntime::new(parameters.clone()),
            physics: PhysicsStage::new(&document),
            skeletal_physics: document.rig().is_some_and(|r| {
                r.constraints
                    .iter()
                    .any(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_)))
            }),
            physics_enabled: true,
            motion_fades_enabled: true,
            physics_stabilized_start: false,
            expressions: ExpressionRuntime::default(),
            breath_targets: Arc::default(),
            base,
            controls: None,
            control_workspace: Default::default(),
            snapshot: MotionSnapshot {
                scene_offsets: Default::default(),
                mesh_offsets: Default::default(),
                physics: Vec::new(),
                time: 0.0,
                parameters,
                part_opacity_channels: virtual_controls,
                part_opacities: pose.opacities.clone(),
                model_opacity,
                active_motions: Vec::new(),
                active_expressions: Vec::new(),
                fired_events: Vec::new(),
                diagnostics,
                motion_positions: Vec::new(),
            },
            pose,
        }
    }
    /// Return the immutable content captured by this preview.
    pub fn content_id(&self) -> zipzi_core::state::ContentId {
        self.document.content_id()
    }

    /// Check immutable document identity, including branches whose local
    /// revision counters coincide. This never evaluates or copies payloads.
    pub fn matches_document(&self, document: &DocumentState) -> bool {
        self.document.content_id() == document.content_id()
    }

    /// Rebuild this detached preview when comparing with physics bypassed.
    /// Schedules are retained; the authoring document is untouched.
    pub fn set_physics_enabled(&mut self, enabled: bool) {
        if self.physics_enabled != enabled {
            self.physics_enabled = enabled;
            self.reset_state();
            self.commit_operation(MotionOperationKind::SetPhysicsEnabled { enabled });
        }
    }

    /// Replay with or without the authored clip and track fades.
    pub fn set_motion_fades_enabled(&mut self, enabled: bool) {
        if self.motion_fades_enabled != enabled {
            self.motion_fades_enabled = enabled;
            self.reset_state();
            self.commit_operation(MotionOperationKind::SetMotionFadesEnabled { enabled });
        }
    }

    /// Start replay at equilibrium for the configured baseline parameters.
    /// Intended for detached rig audition; schedules and the document are retained.
    pub fn set_physics_stabilized_start(&mut self, enabled: bool) {
        if self.physics_stabilized_start != enabled {
            self.physics_stabilized_start = enabled;
            self.reset_state();
            self.commit_operation(MotionOperationKind::SetPhysicsStabilizedStart { enabled });
        }
    }

    /// Copy observations without advancing simulation. Inputs are from the latest
    /// solved step; outputs reflect the latest application to model parameters.
    /// Returns empty when disabled, unresolved, or no step has been solved.
    /// Reset clears observations unless stabilized start initializes equilibrium.
    /// Returned data is owned and remains unchanged after later advances or resets.
    pub fn physics_snapshot(&self) -> Vec<crate::PhysicsRigSnapshot> {
        if self.physics_enabled {
            self.physics.runtime.snapshot(&self.document)
        } else {
            Vec::new()
        }
    }
    /// Inspect the current published step without sampling or advancing a solver.
    pub fn function_states(&self) -> Vec<crate::CallState> {
        if !self.physics_enabled {
            return Vec::new();
        }
        let session = &self.operation.preview_id;
        let mut states = self.physics.states(&self.document, session);
        if self.skeletal_physics {
            for id in self.document.skeletal_constraint_order() {
                let Some(spring) = self.motion.springs.state(id) else {
                    continue;
                };
                let Some(binding) = self.document.constraint_binding(id) else {
                    continue;
                };
                states.push(crate::CallState {
                    address: crate::StateAddress {
                        session: session.clone(),
                        instance: binding.instance_id,
                        activation: None,
                        path: vec!["solve".into()],
                    },
                    steps: spring.steps,
                    integrations: spring.integrations,
                    last_substeps: spring.last_substeps,
                    stabilizations: 0,
                    remainder: spring.remainder as f32,
                    slots: vec![id.clone()],
                    spring: Some(Box::new(spring.clone())),
                });
            }
        }
        states
    }

    /// A borrowed port is valid until the next mutable operation on this session.
    pub fn physics_output(
        &self,
        address: &crate::StateAddress,
        port: &str,
    ) -> Option<&crate::PhysicsOutputSnapshot> {
        if !self.physics_enabled || address.session != self.operation.preview_id {
            return None;
        }
        self.physics.output(&self.document, address, port)
    }

    /// Bind the exact published or candidate source, including candidate sequence.
    /// Playback controls do not change this source or the frozen document.
    pub fn bind_source(&mut self, source: zipzi_contract::kernel::QuerySource) {
        self.source_identity = Some(source);
    }
    pub fn source_identity(&self) -> Option<zipzi_contract::kernel::QuerySource> {
        self.source_identity
    }
    /// Return the captured document UUID.
    pub fn document_id(&self) -> &str {
        self.document.id()
    }
    /// Borrow the current snapshot without advancing playback.
    pub fn snapshot(&self) -> &MotionSnapshot {
        &self.snapshot
    }

    /// Conservative scheduled Motion output/adapter expansion for one canonical seek or
    /// advance-to frame, including events, diagnostics, repeated activations and short looping clips.
    /// Hosts must also reserve live/transactional state and each returned frame;
    /// this excludes other snapshot fields, geometry and the bounded seek cache.
    pub fn canonical_motion_output_bytes(&self) -> usize {
        use zipzi_core::binary_wire::WireWrite;
        self.motion
            .canonical_motion_output_bytes(&self.document)
            .max(
                self.snapshot
                    .fired_events
                    .expansion_bytes()
                    .saturating_add(self.snapshot.diagnostics.expansion_bytes())
                    .saturating_add(self.snapshot.motion_positions.expansion_bytes()),
            )
    }

    pub fn operation(&self) -> &MotionOperation {
        &self.operation
    }

    fn commit_operation(&mut self, kind: MotionOperationKind) {
        if matches!(kind, MotionOperationKind::Advance { .. }) {
            self.fractional_base = None;
        }
        self.realtime_delta = None;
        self.operation.sequence += 1;
        self.operation.kind = kind;
        self.operation.actual_time = self.snapshot.time;
    }

    /// Schedule a clip UUID using clip fades (no model3 registration overrides).
    /// Time is finite, nonnegative absolute seconds and cannot precede current time.
    /// Equal-time calls retain order; activation starts on the first update at or after time.
    /// Returns `InvalidTime`, `PastActivation` or `MissingMotion` on invalid input.
    /// Unresolved imported tracks are skipped and reported in snapshot diagnostics.
    /// Success invalidates checkpoints from that time; failure changes nothing.
    pub fn schedule_motion(&mut self, id: &str, time: f32) -> Result<(), AnimationError> {
        self.motion
            .schedule_motion(&self.document, self.snapshot.time, id, time, (None, None))?;
        self.cache.retain_before(time);
        if time == self.snapshot.time {
            self.canonical_step = None;
        }
        self.commit_operation(MotionOperationKind::ScheduleMotion {
            motion_id: id.into(),
            time,
        });
        Ok(())
    }

    /// Schedule a model3 group entry at an absolute preview time in seconds.
    ///
    /// `group` is an exact group name and `index` is zero-based. Parameter-curve
    /// fades override registration fades, which override clip fades (default:
    /// one second). Each activation retains its own fades. Sound is not played.
    /// Success invalidates checkpoints at and after the activation.
    ///
    /// # Errors
    /// Returns [`AnimationError::MissingMotionEntry`] for an unknown group/index,
    /// [`AnimationError::InvalidTime`] for nonfinite or negative time,
    /// or [`AnimationError::PastActivation`] for time before the current preview.
    /// Unresolved MOC targets remain in the clip and are reported as
    /// diagnostics when sampled, since Cubism permits virtual parameters.
    /// Failure leaves playback, schedules and the cache unchanged.
    pub fn schedule_motion_entry(
        &mut self,
        group: &str,
        index: usize,
        time: f32,
    ) -> Result<(), AnimationError> {
        let entry = self
            .document
            .motion_groups()
            .iter()
            .find(|item| item.name == group)
            .and_then(|item| item.entries.get(index))
            .ok_or_else(|| AnimationError::MissingMotionEntry {
                group: group.into(),
                index,
            })?;
        self.motion.schedule_motion(
            &self.document,
            self.snapshot.time,
            &entry.clip_id,
            time,
            (entry.fade_in, entry.fade_out),
        )?;
        self.cache.retain_before(time);
        if time == self.snapshot.time {
            self.canonical_step = None;
        }
        self.commit_operation(MotionOperationKind::ScheduleMotionEntry {
            group: group.into(),
            index,
            motion_id: entry.clip_id.clone(),
            time,
        });
        Ok(())
    }

    /// Stable registration activation, including root registration overrides.
    pub fn schedule_motion_registration(
        &mut self,
        id: &str,
        time: f32,
    ) -> Result<(), AnimationError> {
        let (_, entry) = self
            .document
            .motion_registration(id)
            .ok_or_else(|| AnimationError::MissingMotion(id.into()))?;
        self.motion.schedule_motion(
            &self.document,
            self.snapshot.time,
            &entry.clip_id,
            time,
            (entry.fade_in, entry.fade_out),
        )?;
        let motion_id = entry.clip_id.clone();
        self.cache.retain_before(time);
        if time == self.snapshot.time {
            self.canonical_step = None;
        }
        self.commit_operation(MotionOperationKind::ScheduleMotionRegistration {
            registration_id: id.into(),
            motion_id,
            time,
        });
        Ok(())
    }
    /// Set the retained checkpoint budget in bytes (default: 16 MiB).
    ///
    /// Every call clears checkpoints and seek statistics, even if the budget is
    /// unchanged; zero disables caching. Playback and schedules are preserved.
    /// The budget uses conservative allocation estimates, excluding shared
    /// document/curve data and temporary transactional seek state. Oldest inserted
    /// checkpoints are evicted first; a checkpoint larger than the budget is skipped.
    pub fn set_seek_cache_budget(&mut self, bytes: usize) {
        self.cache.set_budget(bytes);
    }
    /// Discard all checkpoints and zero seek statistics, retaining the budget.
    /// Playback, baseline values and schedules are unchanged.
    pub fn clear_seek_cache(&mut self) {
        self.cache.clear();
    }
    /// Return a detached copy of cache usage and last successful seek statistics.
    /// Reading statistics does not mutate playback or the cache.
    pub fn seek_cache_stats(&self) -> SeekCacheStats {
        self.cache.stats
    }

    /// Schedule an expression UUID at an absolute time in seconds; equal-time calls retain order.
    /// Activation starts on the first update at or after the scheduled time.
    /// Returns `InvalidTime` for nonfinite/negative time, `PastActivation` for past time,
    /// `MissingExpression` for an unknown UUID, or `UnresolvedParameter` for unresolved
    /// targets. Failure preserves state; only earlier checkpoints survive.
    pub fn schedule_expression(&mut self, id: &str, time: f32) -> Result<(), AnimationError> {
        self.expressions
            .schedule(&self.document, self.snapshot.time, id, time)?;
        self.cache.retain_before(time);
        if time == self.snapshot.time {
            self.canonical_step = None;
        }
        self.commit_operation(MotionOperationKind::ScheduleExpression {
            expression_id: id.into(),
            time,
        });
        Ok(())
    }

    /// Replace the complete expression schedule, preserving unchanged simulation history.
    /// Times are absolute, finite and nonnegative; equal-time entries retain input order.
    /// Unlike `schedule_expression`, past activations can be edited or removed.
    /// Invalid entries leave playback, schedules and cache unchanged.
    ///
    /// Checkpoints at or after the first changed activation are discarded. If the
    /// current frame is affected, playback rewinds to the last unaffected checkpoint
    /// (or the initial state). Call `advance_to_with_progress` to evaluate the desired
    /// time before presenting it. Identical schedules leave all state unchanged.
    pub fn replace_expression_schedule<'a>(
        &mut self,
        schedule: impl IntoIterator<Item = (&'a str, f32)>,
    ) -> Result<(), AnimationError> {
        self.replace_expression_schedule_with_transitions(
            schedule
                .into_iter()
                .map(|(id, time)| (id, time, ExpressionTransition::Fade)),
        )
    }

    /// Replace a schedule with per-activation transitions. Immediate activations
    /// discard the previous expression queue and apply at full weight without
    /// advancing time. Faded activations retain authored fade-in/out behavior.
    /// Validation, replay and cache invalidation match `replace_expression_schedule`.
    pub fn replace_expression_schedule_with_transitions<'a>(
        &mut self,
        schedule: impl IntoIterator<Item = (&'a str, f32, ExpressionTransition)>,
    ) -> Result<(), AnimationError> {
        let mut replacement = self.expressions.empty_schedule();
        let mut activations = Vec::new();
        for (id, time, transition) in schedule {
            replacement.schedule_with_transition(&self.document, 0.0, id, time, transition)?;
            activations.push((id.to_owned(), time, transition));
        }
        let Some(changed_at) = self.expressions.first_schedule_difference(&replacement) else {
            return Ok(());
        };
        self.cache.retain_before(changed_at);
        if self.snapshot.time >= changed_at {
            self.fractional_base = None;
            if let Some(state) = self.cache.nearest(changed_at) {
                self.restore_checkpoint(state.state.clone());
                self.before_display = state.before.clone();
            } else {
                self.reset_state();
            }
        }
        self.expressions.copy_schedule_from(&replacement);
        self.commit_operation(MotionOperationKind::ReplaceExpressionSchedule { activations });
        Ok(())
    }

    /// Set a parameter UUID baseline, clamp it to its range, then reset playback.
    /// Retains schedules. Missing UUIDs/nonfinite values return [`AnimationError::Evaluation`]
    /// without changing state. Motion preview also clears seek checkpoints/statistics.
    pub fn set_base_parameter(&mut self, id: &str, value: f32) -> Result<(), AnimationError> {
        let parameter = self
            .document
            .parameter(id)
            .ok_or_else(|| AnimationError::Evaluation(format!("missing parameter {id}")))?;
        if !value.is_finite() {
            return Err(AnimationError::Evaluation(format!(
                "nonfinite parameter {id}"
            )));
        }
        let value = value.clamp(parameter.minimum, parameter.maximum);
        self.base.insert(id.into(), value);
        self.reset_state();
        self.commit_operation(MotionOperationKind::SetBaseParameter {
            parameter_id: id.into(),
            value,
        });
        Ok(())
    }

    /// Schedule a parameter UUID override retained by reset and seek.
    /// Time is absolute seconds, finite, nonnegative and no earlier than current time.
    /// Equal-time inputs retain call order and apply before Motion on the first due update.
    /// Values must be finite and are clamped to the parameter range. Invalid time/value
    /// returns `InvalidTime`, past time `PastActivation`, and missing UUID `Evaluation`.
    /// Success retains simulation history before the input time and resets seek
    /// statistics. Future inputs preserve continuous playback progress. An input
    /// at the current time is included when that sample is evaluated again.
    /// Failure preserves state.
    pub fn schedule_parameter_input(
        &mut self,
        id: &str,
        time: f32,
        value: f32,
    ) -> Result<(), AnimationError> {
        self.queue_parameter_input(id, time, Some(value), false)
    }

    /// Return a parameter to its authored default and let automatic blinking resume.
    /// Uses the same clock and replay ordering as scheduling an input.
    pub fn release_parameter_input(&mut self, id: &str, time: f32) -> Result<(), AnimationError> {
        self.queue_parameter_input(id, time, None, false)
    }

    /// Replay the mapped value captured by the editor, including a release.
    /// A remapped axis must not reinterpret a previously recorded override.
    pub fn schedule_cursor_input(
        &mut self,
        id: &str,
        time: f32,
        value: Option<f32>,
    ) -> Result<(), AnimationError> {
        self.queue_parameter_input(id, time, value, true)
    }

    fn queue_parameter_input(
        &mut self,
        id: &str,
        time: f32,
        value: Option<f32>,
        cursor: bool,
    ) -> Result<(), AnimationError> {
        self.motion.schedule_parameter_input(
            &self.document,
            self.snapshot.time,
            id,
            time,
            value,
            cursor,
        )?;
        self.cache.retain_before(time);
        if time == self.snapshot.time {
            self.canonical_step = None;
        }
        self.commit_operation(match value {
            Some(value) => MotionOperationKind::ScheduleParameterInput {
                parameter_id: id.into(),
                time,
                value,
            },
            None => MotionOperationKind::ReleaseParameterInput {
                parameter_id: id.into(),
                time,
            },
        });
        Ok(())
    }

    /// Restore time zero and initial Motion/Expression/Physics/Pose state from the baseline.
    /// Retains activation/input schedules and cache budget; clears checkpoints/statistics
    /// and fired events. Time-zero activations require `advance(0)` or `seek(0)`.
    pub fn reset(&mut self) {
        self.reset_state();
        self.commit_operation(MotionOperationKind::Reset);
    }

    fn reset_state(&mut self) {
        if let Ok(workspace) = self.geometry.get_mut() {
            workspace.integrated = None;
        }
        self.canonical_step = None;
        self.fractional_base = None;
        self.live_physics = false;
        self.before_display = None;
        self.realtime_delta = None;
        self.cache.clear();
        let mut parameters = self.base.clone();
        let mut virtual_controls = BTreeMap::new();
        self.pose
            .reset(&self.document, &mut parameters, &mut virtual_controls);
        // Motion retains its output between frames. Equilibrium belongs to the
        // physics stage and must disappear when its group is switched off.
        self.motion.reset(parameters.clone());
        self.physics = PhysicsStage::new(&self.document);
        self.expressions.reset();
        self.controls = None;
        let (model_opacity, diagnostics) =
            crate::model_opacity::initial(&self.document, &parameters);
        self.snapshot = MotionSnapshot {
            scene_offsets: Default::default(),
            mesh_offsets: Default::default(),
            physics: Vec::new(),
            time: 0.0,
            parameters,
            part_opacity_channels: virtual_controls,
            part_opacities: self.pose.opacities.clone(),
            model_opacity,
            active_motions: Vec::new(),
            active_expressions: Vec::new(),
            fired_events: Vec::new(),
            diagnostics,
            motion_positions: Vec::new(),
        };
        if self.physics_enabled && self.physics_stabilized_start {
            self.stabilize_snapshot();
        }
    }

    /// Advance Motion → Expression → Physics → Pose by finite, nonnegative seconds.
    /// Zero evaluates activations due now. Invalid delta/clock overflow returns
    /// `InvalidTime`; an estimated event batch over one million returns `EventLimit`.
    /// These failures preserve playback. Arbitrary advances do not populate seek checkpoints.
    pub fn advance(&mut self, dt: f32) -> Result<&MotionSnapshot, AnimationError> {
        self.advance_checked(dt, |_| Ok(()))?;
        Ok(&self.snapshot)
    }

    fn capture_advance(&mut self, step: u32) -> Box<Checkpoint> {
        let Some(mut before) = self.spare.take() else {
            let saved = Box::new(self.checkpoint(step));
            self.motion.spring_pose.clear();
            return saved;
        };
        before.step = step;
        // Only virtual Part inputs and time carry over. All other snapshot
        // fields and the compact control output are rewritten by the pass.
        before.snapshot.time = self.snapshot.time;
        crate::parameter_values::copy_values(
            &mut before.snapshot.part_opacity_channels,
            &self.snapshot.part_opacity_channels,
        );
        std::mem::swap(&mut self.snapshot, &mut before.snapshot);
        std::mem::swap(&mut self.controls, &mut before.controls);
        before.motion.capture(&mut self.motion);
        before.expressions.clone_from(&self.expressions);
        before.physics.capture(&self.physics);
        before.pose.capture(&self.pose);
        before
    }

    fn advance_checked(
        &mut self,
        dt: f32,
        finish: impl FnOnce(&Self) -> Result<(), AnimationError>,
    ) -> Result<(), AnimationError> {
        if !dt.is_finite() || dt < 0. || !(self.snapshot.time + dt).is_finite() {
            return Err(AnimationError::InvalidTime);
        }
        let canonical = self.canonical_step;
        let mut before = self.capture_advance(canonical.unwrap_or_default());
        let result = if self.skeletal_physics && dt > 1. / 60. {
            crate::replay::steps(dt)
                .and_then(|steps| self.advance_skeletal_steps(steps))
                .map(Some)
        } else {
            self.advance_frame(dt, false).map(|_| None)
        }
        .and_then(|last| finish(self).map(|_| last));
        match result {
            Ok(last) => {
                let delta = if let Some((predecessor, delta)) = last {
                    self.before_display = Some(predecessor);
                    delta
                } else {
                    before.step = 0;
                    // Realtime traces replay the whole final step, including
                    // character controls. Keep the old output buffer for the
                    // next transaction, priming it on the first publication.
                    let controls = before
                        .controls
                        .take()
                        .or_else(|| self.controls.as_deref().cloned().map(Arc::new));
                    if let Some(previous) = self.before_display.as_mut().and_then(Arc::get_mut) {
                        std::mem::swap(previous, &mut *before);
                    } else {
                        let spare = self.checkpoint(0);
                        self.before_display =
                            Some(Arc::new(std::mem::replace(&mut *before, spare)));
                    }
                    before.controls = controls;
                    dt
                };
                self.spare = Some(before);
                self.commit_operation(MotionOperationKind::Advance { dt });
                self.realtime_delta = Some(delta);
                Ok(())
            }
            Err(error) => {
                self.restore_checkpoint(*before);
                self.canonical_step = canonical;
                Err(error)
            }
        }
    }

    /// Composite playback requests publish only after geometry and opacity succeed.
    pub fn advance_drawables(
        &mut self,
        dt: f32,
        frame: &mut DrawableFrame,
    ) -> Result<(), AnimationError> {
        self.advance_checked(dt, |p| p.draw_composed(frame))
    }
    pub fn seek_drawables(
        &mut self,
        time: f32,
        frame: &mut DrawableFrame,
    ) -> Result<(), AnimationError> {
        let candidate = self.prepare_seek(time, &mut |_, _| true, None)?;
        candidate.draw_composed(frame)?;
        *self = candidate;
        Ok(())
    }
    fn draw_composed(&self, frame: &mut DrawableFrame) -> Result<(), AnimationError> {
        let mut next = self.evaluate_drawables()?;
        crate::apply_model_opacity(&mut next, self.snapshot.model_opacity)?;
        *frame = next;
        Ok(())
    }
    fn advance_skeletal_steps(
        &mut self,
        steps: zipzi_eval::time::ReplaySteps,
    ) -> Result<(Arc<Checkpoint>, f32), AnimationError> {
        let origin = self.snapshot.time;
        let initial = (origin == 0.).then_some((0., false));
        let mut events = Vec::new();
        let mut last = None;
        for (offset, final_step) in initial
            .into_iter()
            .chain(steps.after(0).map(|s| (s.time as f32, s.last)))
        {
            let target = origin + offset;
            let dt = (target - self.snapshot.time).max(0.);
            if final_step {
                last = Some((Arc::new(self.checkpoint(steps.total() - 1)), dt));
            }
            self.advance_frame(dt, false)?;
            if self.snapshot.fired_events.len()
                > crate::motion_runtime::MAX_FIRED_EVENTS - events.len()
            {
                return Err(AnimationError::EventLimit);
            }
            events.append(&mut self.snapshot.fired_events);
        }
        self.snapshot.fired_events = events;
        Ok(last.expect("positive skeletal delta has a final step"))
    }

    fn advance_frame(&mut self, dt: f32, reapply_physics: bool) -> Result<(), AnimationError> {
        self.advance_observed(dt, reapply_physics, None)
    }

    fn advance_observed(
        &mut self,
        dt: f32,
        reapply_physics: bool,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        let mut state = (self, trace, false);
        zipzi_eval::executor::frame(
            &mut state,
            zipzi_eval::executor::Output::Display,
            |(p, trace, written)| {
                *written = p.update_controls(dt, reapply_physics, trace.as_deref_mut())?;
                Ok(())
            },
            |(p, trace, written), _| p.solve_frame(dt, *written, trace.take()),
            |(p, _, _)| p.canonical_step = None,
        )
    }
    fn update_controls(
        &mut self,
        dt: f32,
        reapply_physics: bool,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<bool, AnimationError> {
        let time = self.snapshot.time + dt;
        let skeletal_physics = self.physics_enabled && self.skeletal_physics;
        use zipzi_eval::executor::Stage;
        let mut model_written = false;
        zipzi_eval::executor::controls(|stage| {
            match stage {
                Stage::Overrides => {}
                Stage::Motions => {
                    self.snapshot.scene_offsets.clear();
                    self.snapshot.mesh_offsets.clear();
                    model_written = self.motion.evaluate(
                        &self.document,
                        time,
                        skeletal_physics,
                        self.motion_fades_enabled,
                        &mut self.snapshot,
                        trace.as_deref_mut(),
                    )?;
                }
                Stage::Expressions => {
                    self.expressions.evaluate(
                        &self.document,
                        time,
                        &mut self.snapshot.parameters,
                        trace.as_deref_mut(),
                    )?;
                    self.snapshot.active_expressions = self.expressions.active_ids();
                }
                Stage::Breath => {
                    if !self.breath_targets.is_empty() {
                        // Cubism Native R5 OpenGL demo's ParamBreath settings. Apply to the
                        // current frame after expressions and before physics, as in the SDK.
                        let delta = self.document.breath_mapping().sample(|_| time);
                        for id in self.breath_targets.iter() {
                            let parameter = self
                                .document
                                .parameter(id)
                                .expect("validated breath target");
                            let value = self
                                .snapshot
                                .parameters
                                .get_mut(id)
                                .expect("sampled parameter");
                            let before = *value;
                            *value =
                                crate::parameter_values::repeat_value(parameter, *value + delta)
                                    .clamp(parameter.minimum, parameter.maximum);
                            if let Some(t) = trace.as_deref_mut() {
                                t.write(
                                    zipzi_core::function::SourceKind::Breath,
                                    "interactive/breath",
                                    id,
                                    crate::Contribution {
                                        before: Some(before),
                                        value: Some(delta),
                                        after: Some(*value),
                                        ..Default::default()
                                    },
                                );
                            }
                        }
                    }
                }
                Stage::Character => {
                    if let Some(t) = trace.as_deref_mut() {
                        self.controls = self
                            .document
                            .apply_character_controls(&mut self.snapshot.parameters)
                            .map_err(|s| AnimationError::Evaluation(s.message))?;
                        if let Some(frame) = &self.controls {
                            t.controls(frame);
                        }
                    } else if let Some(program) = self.document.function_program() {
                        self.control_workspace
                            .advance(program, &mut self.snapshot.parameters, &mut self.controls)
                            .map_err(|s| AnimationError::Evaluation(s.message))?;
                    } else {
                        self.controls = None;
                    }
                }
                Stage::Physics => {
                    if self.physics_enabled {
                        self.physics.step(
                            &self.document,
                            &mut self.snapshot,
                            dt,
                            reapply_physics,
                            self.physics_stabilized_start,
                            trace.as_deref_mut(),
                        );
                    }
                }
                Stage::Pose => {
                    self.pose.update(
                        &self.document,
                        &self.snapshot.parameters,
                        &self.snapshot.part_opacity_channels,
                        dt,
                        &mut self.snapshot.diagnostics,
                        trace.as_deref_mut(),
                    );
                    crate::parameter_values::copy_values(
                        &mut self.snapshot.part_opacities,
                        &self.pose.opacities,
                    );
                }
            }
            Ok::<_, AnimationError>(())
        })?;
        Ok(model_written)
    }
    fn solve_frame(
        &mut self,
        dt: f32,
        model_written: bool,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        let time = self.snapshot.time + dt;
        let skeletal_physics = self.physics_enabled && self.skeletal_physics;
        if skeletal_physics {
            let workspace = self.geometry.get_mut().map_err(|_| {
                AnimationError::Evaluation("Geometry workspace lock poisoned".into())
            })?;
            let library = &mut workspace.skeletal;
            let base = zipzi_core::evaluation::sample_bone_base_with_controls(
                self.document.as_ref(),
                |id| self.snapshot.parameters.get(id).copied(),
                self.controls.as_deref(),
            )
            .map_err(|s| AnimationError::Evaluation(s.message))?;
            let sample = library
                .sample(
                    &self.document,
                    &self.snapshot.motion_positions,
                    &self.motion.pose_envelopes,
                    &base,
                    None,
                )
                .map_err(|s| AnimationError::Evaluation(s.message))?;
            let sample = sample.unwrap_or_else(|| crate::skeletal::SkeletalSample::from_base(base));
            let prepared = self
                .document
                .prepared_rig()
                .map_err(|s| AnimationError::Evaluation(s.message.clone()))?
                .expect("physics rig");
            let drivers = zipzi_core::evaluation::sample_character_inputs(
                self.document.as_ref(),
                |id| self.snapshot.parameters.get(id).copied(),
                self.controls.as_deref(),
            )
            .map_err(|s| AnimationError::Evaluation(s.message))?;
            self.motion.spring_clock += f64::from(dt);
            let simulation = trace
                .as_deref_mut()
                .filter(|t| t.needs_rig())
                .map(|t| t.simulation.insert(Default::default()));
            self.motion.spring_pose = prepared
                .advance_physics_in_transaction(
                    zipzi_core::skeleton::RigPoseInput {
                        character_inputs: drivers.as_ref(),
                        ..sample.pose(None)
                    },
                    self.motion.spring_clock,
                    &mut self.motion.springs,
                    simulation,
                )
                .map_err(|s| AnimationError::Evaluation(s.message))?;
            workspace.integrated = sample.into_unborrowed();
        }
        if !model_written {
            self.snapshot.model_opacity = self
                .document
                .character_model_opacity(&self.snapshot.parameters, self.controls.as_deref())
                .map_err(|s| AnimationError::Evaluation(s.message))?;
        }
        if let Some(t) = trace.as_deref_mut() {
            t.model_opacity(model_written, self.snapshot.model_opacity);
        }
        self.snapshot.time = time;
        self.snapshot.diagnostics.sort();
        self.snapshot.diagnostics.dedup();
        if let Some(t) = trace {
            if !t.defer_rig && t.needs_rig() {
                let mut capture = EvaluatedRigPose {
                    function_trace: Some(Default::default()),
                    ..Default::default()
                };
                let frame = self.evaluate_drawables_with_hidden_geometry(
                    false,
                    None,
                    Some(&mut capture),
                    None,
                    Some(t),
                )?;
                t.local_appearance(&frame);
                if let Some(trace) = capture.function_trace {
                    t.rig_writes(trace);
                }
            }
            t.finish(&self.document, &self.snapshot)?;
        }
        Ok(())
    }

    /// Switch physics groups on a running interactive preview. Retain its
    /// canonical step and unchanged rigs. Seeking before the switch rebuilds
    /// from the new authored definition.
    pub fn retarget_interactive_physics(
        &mut self,
        document: &DocumentState,
        target_time: f32,
    ) -> Result<bool, AnimationError> {
        if self.source_identity.is_some()
            || !target_time.is_finite()
            || self.snapshot.time > target_time
            || (self.canonical_step.is_none() && self.fractional_base.is_none())
            || !document.can_retarget_physics_enablement(&self.document)
        {
            return Ok(false);
        }
        let original = Arc::clone(&self.document);
        let result = self.guarded(|p| p.apply_physics_groups(document), false);
        if result.is_err() {
            self.document = original;
        }
        result
    }

    fn apply_physics_groups(&mut self, document: &DocumentState) -> Result<bool, AnimationError> {
        // Re-evaluate a fractional display sample from its full step, with
        // the new group mask. Never carry fractional solver steps forward.
        if let Some(base) = self.fractional_base.take() {
            self.restore_checkpoint(base);
        }
        self.physics.runtime.update_enabled_groups(document);
        self.document = Arc::new(document.clone());
        self.cache.clear();
        // Recompose the boundary frame before keeping it as a resume point.
        // Its parameters must no longer include any disabled rig's output.
        self.before_display = None;
        let step = self.canonical_step.expect("canonical step");
        self.advance_frame(0., true)?;
        self.canonical_step = Some(step);
        self.live_physics = true;
        self.remember_checkpoint(step);
        Ok(true)
    }

    /// Initialize particles and physics outputs using current snapshot parameters.
    /// Does not advance time or run Motion/Expression/Pose. Does not seed checkpoints;
    /// subsequent seek still replays the original baseline and scheduled inputs.
    pub fn stabilize_physics(&mut self) {
        if !self.physics_enabled {
            return;
        }
        self.canonical_step = None;
        self.fractional_base = None;
        self.stabilize_snapshot();
        self.commit_operation(MotionOperationKind::StabilizePhysics);
    }

    fn stabilize_snapshot(&mut self) {
        if let Ok(workspace) = self.geometry.get_mut() {
            workspace.integrated = None;
        }
        // Before the first advance only the motion baseline is available.
        // Keep that baseline untouched and reuse an already resolved snapshot.
        if self.controls.is_none() {
            match self
                .document
                .apply_character_controls(&mut self.snapshot.parameters)
            {
                Ok(frame) => self.controls = frame,
                Err(error) => {
                    // Reset is infallible. Leave the solver unseeded and report
                    // the error on this snapshot instead of using raw inputs.
                    self.snapshot
                        .diagnostics
                        .push(crate::diagnostics::control_error(self.document.id(), error));
                    return;
                }
            }
        }
        self.physics
            .runtime
            .stabilize(&self.document, &mut self.snapshot.parameters);
    }

    /// Seek to absolute seconds using canonical checkpoints or the initial state.
    /// Uses an absolute 60 Hz grid and a partial final step. Time zero evaluates a
    /// zero-length step. Nonfinite/negative time returns `InvalidTime`; time * 60
    /// above one million returns `SeekLimit`, even with cached state. Failure preserves
    /// playback and cache. Returned events are data, with no playback side effects.
    pub fn seek(&mut self, time: f32) -> Result<&MotionSnapshot, AnimationError> {
        self.seek_with_progress(time, |_, _| true)
    }

    /// Replay from a canonical checkpoint, reporting remaining completed/total steps.
    /// An exact cache hit reports (0, 0).
    /// Returning false produces `SeekCancelled`, preserving playback and cache/statistics.
    /// The initial callback runs before replay, followed by one per replay step.
    /// Time constraints and other errors are the same as [`Self::seek`].
    pub fn seek_with_progress(
        &mut self,
        time: f32,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<&MotionSnapshot, AnimationError> {
        *self = self.prepare_seek(time, &mut progress, None)?;
        Ok(&self.snapshot)
    }

    /// Inspect exactly the last canonical update, including a fractional tail.
    /// An exact cache hit must replay that update to recover the individual writes.
    pub fn seek_with_trace(
        &mut self,
        time: f32,
        object: &str,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<crate::FunctionTrace, AnimationError> {
        let (candidate, trace) = self.traced_seek(time, object, progress, false)?;
        *self = candidate;
        Ok(trace)
    }

    /// Evaluate geometry and trace the same solve, including slot selection
    /// and the pose already requested by the spatial observation.
    pub fn observe_with_trace(
        &mut self,
        time: f32,
        object: &str,
        progress: impl FnMut(u32, u32) -> bool,
        capture: Option<&mut EvaluatedRigPose>,
        vertex_trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
    ) -> Result<(DrawableFrame, crate::FunctionTrace), AnimationError> {
        let (candidate, mut trace) = self.traced_seek(time, object, progress, true)?;
        let frame = if trace.needs_rig() {
            let mut tmp = EvaluatedRigPose::default();
            let pose = capture.unwrap_or(&mut tmp);
            pose.function_trace = Some(Default::default());
            let frame = candidate.evaluate_drawables_with_hidden_geometry(
                true,
                None,
                Some(pose),
                vertex_trace,
                Some(&mut trace),
            )?;
            trace.local_appearance(&frame);
            if let Some(rig) = pose.function_trace.take() {
                trace.rig_writes(rig);
            }
            if trace.contributions.len() > 100_000 {
                return Err(AnimationError::Evaluation(
                    "Function trace limit exceeded".into(),
                ));
            }
            frame
        } else {
            candidate.evaluate_observation(capture, vertex_trace)?
        };
        if self.realtime_display(time).is_some() || self.same_canonical_display(time) {
            trace.operation = self.operation.clone();
        } else {
            *self = candidate;
        }
        Ok((frame, trace))
    }

    fn realtime_display(&self, time: f32) -> Option<(&Checkpoint, f32)> {
        self.before_display
            .as_deref()
            .zip(self.realtime_delta)
            .filter(|_| time == self.snapshot.time)
    }

    fn same_canonical_display(&self, time: f32) -> bool {
        time == self.snapshot.time
            && matches!(
                self.operation.kind,
                MotionOperationKind::Seek { .. } | MotionOperationKind::Advance { .. }
            )
            && (self.canonical_step.is_some()
                || self.fractional_base.is_some()
                || time == 0. && matches!(self.operation.kind, MotionOperationKind::Seek { .. }))
    }

    fn traced_seek(
        &self,
        time: f32,
        object: &str,
        mut progress: impl FnMut(u32, u32) -> bool,
        observe: bool,
    ) -> Result<(Self, crate::FunctionTrace), AnimationError> {
        let sources = self
            .document
            .function_sources(object)
            .map_err(|s| AnimationError::Evaluation(s.message))?;
        let mut trace =
            crate::FunctionTrace::new(sources, self.operation.clone(), self.physics_enabled);
        if !self.physics_enabled {
            for (source, status) in trace.sources.iter().zip(&mut trace.participation) {
                if source.kind == zipzi_core::function::SourceKind::RigConstraint
                    && self
                        .document
                        .skeletal_constraint(&source.owner)
                        .is_some_and(|c| {
                            matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_))
                        })
                {
                    *status = crate::Participation::Bypassed;
                }
            }
        }
        trace.defer_rig = observe && trace.needs_rig();
        // Explicit seeks still use the absolute grid. Only a read of the
        // displayed realtime frame may replay its actual final delta.
        let candidate = if let Some((before, dt)) = self.realtime_display(time).filter(|_| observe)
        {
            if !progress(0, 1) {
                return Err(AnimationError::SeekCancelled);
            }
            let mut candidate = self.replay_candidate();
            candidate.restore_checkpoint(before.clone());
            trace.step = before.step + 1;
            candidate.advance_observed(dt, false, Some(&mut trace))?;
            if !progress(1, 1) {
                return Err(AnimationError::SeekCancelled);
            }
            candidate
        } else {
            self.prepare_seek(time, &mut progress, Some(&mut trace))?
        };
        trace.operation = candidate.operation.clone();
        trace.states = candidate
            .function_states()
            .into_iter()
            .filter(|s| {
                trace.sources.iter().any(|r| {
                    r.instance.as_ref() == Some(&s.address.instance) && r.path == s.address.path
                })
            })
            .collect();
        Ok((candidate, trace))
    }

    fn replay_candidate(&self) -> Self {
        let mut candidate = Self::from_shared(Arc::clone(&self.document));
        candidate.breath_targets = Arc::clone(&self.breath_targets);
        candidate.physics_enabled = self.physics_enabled;
        candidate.motion_fades_enabled = self.motion_fades_enabled;
        candidate.physics_stabilized_start = self.physics_stabilized_start;
        candidate.source_identity = self.source_identity;
        candidate
            .operation
            .preview_id
            .clone_from(&self.operation.preview_id);
        candidate.base.clone_from(&self.base);
        candidate.motion.copy_schedule_from(&self.motion);
        candidate.expressions.clone_from(&self.expressions);
        candidate.reset_state();
        candidate
    }

    fn prepare_seek(
        &self,
        time: f32,
        progress: &mut impl FnMut(u32, u32) -> bool,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<Self, AnimationError> {
        let steps = crate::replay::steps(time)?;
        let mut candidate = self.replay_candidate();
        let mut cache = self.cache.clone();
        let tracing = trace.is_some();
        let predecessor = (tracing && self.same_canonical_display(time))
            .then(|| {
                self.fractional_base
                    .as_ref()
                    .or(self.before_display.as_deref())
            })
            .flatten();
        // An exact hit can serve either its result or the state immediately
        // before it. A live physics retarget only has the recomposed result.
        let mut cached = cache.nearest(time);
        if tracing
            && cached
                .as_ref()
                .is_some_and(|c| c.state.snapshot.time == time && c.before.is_none())
        {
            cached = cache.nearest(time.next_down());
        }
        let checkpoint = predecessor.or_else(|| {
            let entry = cached.as_deref()?;
            if tracing && entry.state.snapshot.time == time {
                return entry.before.as_deref();
            }
            candidate.before_display = entry.before.clone();
            Some(&entry.state)
        });
        if self.live_physics && checkpoint.is_none() {
            cache.clear();
        }
        let start = checkpoint.as_ref().map_or(0, |state| state.step);
        if let Some(state) = checkpoint {
            candidate.live_physics = self.live_physics;
            candidate.restore_checkpoint((*state).clone());
        }
        let total = steps.total() - start;
        cache.stats.last_restored_time = candidate.snapshot.time;
        cache.stats.last_replayed_steps = total;
        candidate.cache = cache;
        candidate.replay(steps, start, progress, trace.take(), false)?;
        candidate.operation.sequence = self.operation.sequence;
        candidate.commit_operation(MotionOperationKind::Seek {
            requested_time: time,
        });
        Ok(candidate)
    }

    /// Advance on the same absolute 60 Hz grid as canonical seek, reusing the
    /// current simulation or the full step retained before a fractional sample.
    /// Fractional tails never feed into subsequent simulation steps. Backward
    /// targets fall back to transactional seek. No UI frame delta enters physics.
    /// Cancellation retains completed canonical steps; callers should discard
    /// the cancelled result and may resume toward a newer target.
    pub fn advance_to_with_progress(
        &mut self,
        time: f32,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<&MotionSnapshot, AnimationError> {
        let steps = crate::replay::steps(time)?;
        if self.same_canonical_display(time) {
            if !progress(0, 0) {
                return Err(AnimationError::SeekCancelled);
            }
            return Ok(&self.snapshot);
        }
        let Some(start) = self
            .canonical_step
            .or_else(|| self.fractional_base.as_ref().map(|base| base.step))
            .filter(|_| time >= self.snapshot.time)
        else {
            return self.seek_with_progress(time, progress);
        };
        self.guarded(|p| p.replay(steps, start, &mut progress, None, true), true)?;
        Ok(&self.snapshot)
    }

    fn replay(
        &mut self,
        steps: zipzi_eval::time::ReplaySteps,
        start: u32,
        progress: &mut impl FnMut(u32, u32) -> bool,
        mut trace: Option<&mut crate::FunctionTrace>,
        continuous: bool,
    ) -> Result<(), AnimationError> {
        let total = steps.total() - start;
        if !progress(0, total) {
            return Err(AnimationError::SeekCancelled);
        }
        if let Some(base) = self.fractional_base.take() {
            self.restore_checkpoint(base);
        }
        let tracing = trace.is_some();
        zipzi_eval::executor::replay(
            self,
            steps,
            start,
            |p, n| p.checkpoint(n),
            |p, u| {
                let mut observer = if u.last { trace.take() } else { None };
                if let Some(t) = observer.as_deref_mut() {
                    t.step = u.index;
                }
                let dt = u.delta(p.snapshot.time);
                let cacheable =
                    !tracing && u.index.is_multiple_of(60) && p.cache.stats.budget_bytes > 0;
                p.before_display =
                    (u.whole && (u.last || cacheable)).then(|| Arc::new(p.checkpoint(u.index - 1)));
                p.advance_observed(dt, false, observer)?;
                if continuous && u.whole {
                    p.commit_operation(MotionOperationKind::Advance { dt });
                }
                Ok(())
            },
            |p, u, base| {
                p.canonical_step = u.whole.then_some(u.index);
                if !tracing && u.whole && u.index.is_multiple_of(60) {
                    p.remember_checkpoint(u.index);
                }
                if !progress(u.index - start, total) {
                    if let Some(base) = base {
                        p.restore_checkpoint(base);
                    }
                    return Err(AnimationError::SeekCancelled);
                }
                if let Some(origin) = base.as_ref().filter(|_| continuous) {
                    let dt = u.delta(origin.snapshot.time);
                    p.commit_operation(MotionOperationKind::Advance { dt });
                }
                p.fractional_base = base.filter(|_| u.time > 0.);
                Ok(())
            },
        )
    }

    // Snapshot mutable history once per transaction. The frozen source, bound
    // curves, cached checkpoints and geometry workspace stay shared or in place.
    fn guarded<R>(
        &mut self,
        run: impl FnOnce(&mut Self) -> Result<R, AnimationError>,
        keep_cancelled_steps: bool,
    ) -> Result<R, AnimationError> {
        let canonical = self.canonical_step;
        let before = self.checkpoint(canonical.unwrap_or_default());
        let operation = self.operation.clone();
        let cache = self.cache.clone();
        let live = self.live_physics;
        let fractional = self.fractional_base.clone();
        let previous = self.before_display.clone();
        let realtime = self.realtime_delta;
        match run(self) {
            // Step zero is the unplayed origin. A cancelled first tail has
            // no completed tick to keep, so retain the prior display instead.
            Err(err)
                if !keep_cancelled_steps
                    || self.canonical_step == Some(0)
                    || !matches!(err, AnimationError::SeekCancelled) =>
            {
                self.restore_checkpoint(before);
                self.canonical_step = canonical;
                self.fractional_base = fractional;
                self.before_display = previous;
                self.realtime_delta = realtime;
                self.operation = operation;
                self.cache = cache;
                self.live_physics = live;
                Err(err)
            }
            result => result,
        }
    }

    fn checkpoint(&self, step: u32) -> Checkpoint {
        Checkpoint {
            step,
            snapshot: self.snapshot.clone(),
            controls: self.controls.clone(),
            motion: self.motion.clone(),
            expressions: self.expressions.clone(),
            physics: self.physics.clone(),
            pose: self.pose.clone(),
        }
    }

    fn remember_checkpoint(&mut self, step: u32) {
        if self.cache.stats.budget_bytes == 0 {
            return;
        }
        let state = self.checkpoint(step);
        let before = self.before_display.clone();
        let bytes =
            state.estimated_bytes() + before.as_deref().map_or(0, Checkpoint::estimated_bytes);
        self.cache.insert(bytes, || CachedStep { state, before });
    }

    fn restore_checkpoint(&mut self, mut state: Checkpoint) {
        if let Ok(workspace) = self.geometry.get_mut() {
            workspace.integrated = None;
        }
        // A full-step checkpoint can predate inputs appended while displaying
        // its fractional tail. Keep the live schedule and the saved cursors.
        state.motion.copy_schedule_from(&self.motion);
        state.expressions.copy_schedule_from(&self.expressions);
        self.snapshot = state.snapshot;
        self.controls = state.controls;
        self.motion = state.motion;
        self.expressions = state.expressions;
        self.physics = state.physics;
        self.pose = state.pose;
        self.canonical_step = Some(state.step);
        self.operation.actual_time = self.snapshot.time;
    }

    /// Evaluate geometry and multiply each drawable by its ancestor Part opacities.
    /// Model opacity remains separate in [`MotionSnapshot::model_opacity`].
    /// Does not advance playback. Returns [`AnimationError::Evaluation`] on failure.
    pub fn evaluate_drawables(&self) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_drawables_with_hidden_geometry(false, None, None, None, None)
    }

    /// Capture the skeletal result from the same evaluation as the visible geometry.
    pub fn evaluate_drawables_with_pose(
        &self,
        pose: &mut EvaluatedRigPose,
    ) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_drawables_with_hidden_geometry(false, None, Some(pose), None, None)
    }

    /// Evaluate the same frame while measuring its CPU stages.
    pub fn evaluate_drawables_timed(
        &self,
    ) -> Result<(DrawableFrame, PreviewGeometryTimings), AnimationError> {
        let mut timings = PreviewGeometryTimings::default();
        let frame = self.evaluate_drawables_with_hidden_geometry(
            false,
            Some(&mut timings),
            None,
            None,
            None,
        )?;
        Ok((frame, timings))
    }

    /// Preserve hidden mesh positions for frozen observation queries.
    pub fn evaluate_drawables_including_hidden(&self) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_observation(None, None)
    }

    /// Sample drawables and optionally the exact skeletal solution from the replay clock.
    pub fn evaluate_observation(
        &self,
        capture: Option<&mut EvaluatedRigPose>,
        vertex_trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
    ) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_drawables_with_hidden_geometry(true, None, capture, vertex_trace, None)
    }

    fn evaluate_drawables_with_hidden_geometry(
        &self,
        include_hidden: bool,
        timings: Option<&mut PreviewGeometryTimings>,
        capture: Option<&mut EvaluatedRigPose>,
        vertex_trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<DrawableFrame, AnimationError> {
        let mut frame = DrawableFrame::default();
        self.evaluate_into(
            &mut frame,
            include_hidden,
            timings,
            capture,
            vertex_trace,
            trace,
        )?;
        Ok(frame)
    }

    /// Recycle a caller-owned frame across evaluations. On failure the previous
    /// frame stays intact. Model opacity is separate, as in evaluate_drawables.
    pub fn evaluate_drawables_into(&self, frame: &mut DrawableFrame) -> Result<(), AnimationError> {
        self.evaluate_into(frame, false, None, None, None, None)
    }

    fn evaluate_into(
        &self,
        frame: &mut DrawableFrame,
        include_hidden: bool,
        timings: Option<&mut PreviewGeometryTimings>,
        capture: Option<&mut EvaluatedRigPose>,
        vertex_trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        let mut workspace = self
            .geometry
            .lock()
            .map_err(|_| AnimationError::Evaluation("Geometry workspace lock poisoned".into()))?;
        Projection {
            document: &self.document,
            snapshot: &self.snapshot,
            controls: self.controls.as_deref(),
            envelopes: &self.motion.pose_envelopes,
            offsets: (self.physics_enabled && self.skeletal_physics)
                .then_some(&self.motion.spring_pose),
        }
        .project(
            &mut workspace,
            frame,
            include_hidden,
            timings,
            capture,
            vertex_trace,
            trace,
        )
    }
}

type SpringOffsets = std::collections::HashMap<String, zipzi_core::skeleton::BonePhysicsOffset>;
/// Immutable output of a completed step. No clock, schedule or solver history
/// is available to geometry or to observers.
struct Projection<'a> {
    document: &'a DocumentState,
    snapshot: &'a MotionSnapshot,
    controls: Option<&'a zipzi_core::function::ControlFrame>,
    envelopes: &'a [zipzi_eval::mixing::Envelope],
    offsets: Option<&'a SpringOffsets>,
}

/// Authoring projection workspace pinned to a single frozen source.
pub struct PlaybackInspector {
    document: DocumentState,
    geometry: GeometryWorkspace,
}
impl PlaybackInspector {
    pub fn new(document: &DocumentState) -> Self {
        Self {
            document: document.clone(),
            geometry: Default::default(),
        }
    }
    /// Expand a compact sample without advancing time, re-running physics
    /// or reading back clipped vertices.
    pub fn inspect(
        &mut self,
        snapshot: &MotionSnapshot,
        envelopes: &[zipzi_eval::mixing::Envelope],
        view: zipzi_eval::model::RenderFrameView<'_>,
        pose: &mut EvaluatedRigPose,
    ) -> Result<DrawableFrame, AnimationError> {
        let document = &self.document;
        let mut parameters = snapshot.parameters.clone();
        for (id, value) in view.character_inputs() {
            if let Some(p) = parameters.get_mut(id) {
                *p = value;
            }
        }
        let controls = document
            .apply_character_controls(&mut parameters)
            .map_err(|s| AnimationError::Evaluation(s.message))?;
        let offsets: SpringOffsets = view
            .spring_offsets()
            .map(|(id, value)| (id.to_owned(), value))
            .collect();
        let mut frame = DrawableFrame::default();
        let projection = Projection {
            document,
            snapshot,
            envelopes,
            controls: controls.as_deref(),
            offsets: (!offsets.is_empty()).then_some(&offsets),
        };
        zipzi_eval::executor::frame(
            &mut frame,
            zipzi_eval::executor::Output::Observe,
            |_| unreachable!(),
            |frame, _| {
                projection.project(
                    &mut self.geometry,
                    frame,
                    false,
                    None,
                    Some(pose),
                    None,
                    None,
                )
            },
            |_| unreachable!(),
        )?;
        Ok(frame)
    }
}

impl Projection<'_> {
    fn project(
        &self,
        workspace: &mut GeometryWorkspace,
        frame: &mut DrawableFrame,
        include_hidden: bool,
        mut timings: Option<&mut PreviewGeometryTimings>,
        capture: Option<&mut EvaluatedRigPose>,
        vertex_trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        let setup_start = timings.as_ref().map(|_| Instant::now());
        let GeometryWorkspace {
            integrated,
            values,
            evaluator,
            skeletal,
        } = workspace;
        // The captured document has an immutable parameter set. Reuse the
        // UUID keys instead of allocating a HashMap and strings on every call.
        for (id, value) in &self.snapshot.parameters {
            if let Some(slot) = values.get_mut(id) {
                *slot = *value;
            } else {
                values.insert(id.clone(), *value);
            }
        }
        if let Some(timings) = timings.as_deref_mut() {
            timings.workspace_setup = setup_start.unwrap().elapsed();
        }
        // A write trace needs the source callbacks. Normal drawing can
        // consume the precise sample used for the last integration.
        let mut sampled = if let Some(sample) = integrated.take().filter(|_| trace.is_none()) {
            Some(sample)
        } else {
            let mut trace = trace;
            let mut observer = trace.as_deref_mut().map(|t| {
                move |id: &str, before, value, weight, after| {
                    t.write(
                        zipzi_core::function::SourceKind::Bone,
                        zipzi_core::function::CHARACTER_INSTANCE,
                        id,
                        crate::Contribution {
                            before: Some(before),
                            weight: Some(weight),
                            value: Some(value),
                            after: Some(after),
                            ..Default::default()
                        },
                    );
                }
            });
            let base = zipzi_core::evaluation::sample_bone_base_observed(
                self.document,
                |id| values.get(id).copied(),
                self.controls,
                observer
                    .as_mut()
                    .map(|f| f as zipzi_core::evaluation::BoneObserver<'_>),
            )
            .map_err(|s| AnimationError::Evaluation(s.message))?;
            let mut sampled = skeletal
                .sample(
                    self.document,
                    &self.snapshot.motion_positions,
                    self.envelopes,
                    &base,
                    trace,
                )
                .map_err(|s| AnimationError::Evaluation(s.message))?;
            if self.offsets.is_some() && sampled.is_none() {
                sampled = Some(crate::skeletal::SkeletalSample::from_base(base));
            }
            sampled
        };
        if let (Some(offsets), Some(sample)) = (self.offsets, sampled.as_mut()) {
            sample.channels.physics.clone_from(offsets);
        }
        let mut pose = sampled.as_ref().map(|s| s.pose(None)).unwrap_or_default();
        pose.controls = self.controls;
        pose.separate_model_opacity = true;
        pose.scene_offsets = Some(&self.snapshot.scene_offsets);
        pose.mesh_offsets = Some(&self.snapshot.mesh_offsets);
        let status = if include_hidden {
            evaluator.evaluate_observation_pose(
                self.document,
                values,
                frame,
                pose,
                capture,
                vertex_trace,
            )
        } else if self.document.has_character_model_opacity()
            || !self.snapshot.scene_offsets.is_empty()
            || !self.snapshot.mesh_offsets.is_empty()
            || sampled.is_some()
            || capture.is_some()
            || self.controls.is_some()
        {
            evaluator.evaluate_with_pose_capture(
                self.document,
                values,
                frame,
                include_hidden,
                pose,
                timings.as_deref_mut().map(|t| &mut t.core),
                capture,
                vertex_trace,
            )
        } else if let Some(timings) = timings.as_deref_mut() {
            evaluator.evaluate_timed(self.document, values, frame, &mut timings.core)
        } else {
            evaluator.evaluate(self.document, values, frame)
        };
        if status.is_ok() {
            // Core evaluation does not carry runtime Part opacity. Apply it to
            // each drawable once; Offscreen opacity is an independent factor.
            let opacity_start = timings.as_ref().map(|_| Instant::now());
            for drawable in &mut frame.drawables {
                let mut part_id = drawable.part_id.as_str();
                let mut opacity = 1.0;
                while !part_id.is_empty() {
                    opacity *= self
                        .snapshot
                        .part_opacities
                        .get(part_id)
                        .copied()
                        .unwrap_or(1.0);
                    part_id = self
                        .document
                        .part(part_id)
                        .map_or("", |part| part.parent_id.as_str());
                }
                drawable.opacity *= opacity;
            }
            if let Some(timings) = timings {
                timings.part_opacity = opacity_start.unwrap().elapsed();
            }
            Ok(())
        } else {
            Err(AnimationError::Evaluation(format!(
                "{}: {}",
                status.code, status.message
            )))
        }
    }
}

#[test]
fn warmed_advance_rolls_back_after_drawing_and_can_replay_the_last_step() {
    for (fixture, drive, observed) in [
        ("scalar/smile-v53.zipzi", "Joy", None),
        (
            "properties/turn-v53.zipzi",
            "ParamY",
            Some("59000000-0000-4000-8000-000000000002"),
        ),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/function")
            .join(fixture);
        let loaded = zipzi_project::ProjectIo::new(std::env::temp_dir(), Default::default())
            .load(&path, || true)
            .unwrap();
        let doc = &loaded.document;
        let drive = &doc.parameter_by_runtime_id(drive).unwrap().id;
        let object =
            observed.unwrap_or_else(|| doc.parameter_by_runtime_id("EyeOpen").unwrap().id.as_str());
        let make = || {
            let mut p = MotionPreview::new(doc);
            p.schedule_parameter_input(drive, 0.5, 0.8).unwrap();
            p.schedule_parameter_input(drive, 1.2, 0.1).unwrap();
            p.seek(1.).unwrap();
            for delta in [0.011, 0.029, 0.05, 0.017] {
                p.advance(delta).unwrap();
            }
            p
        };
        let mut actual = make();
        let mut reference = make();
        let before = actual.snapshot().clone();
        let pose = actual.evaluate_drawables().unwrap();
        let physics = actual.physics_snapshot();
        let op = actual.operation().clone();
        let cache = actual.seek_cache_stats();
        let failed = actual.advance_checked(0.15, |p| {
            assert_ne!(p.snapshot().parameters, before.parameters);
            p.evaluate_drawables()?;
            Err(AnimationError::Evaluation("discard this draw".into()))
        });
        assert!(
            matches!(failed, Err(AnimationError::Evaluation(message)) if message=="discard this draw")
        );
        assert_eq!(actual.snapshot(), &before);
        assert_eq!(actual.physics_snapshot(), physics);
        assert_eq!(actual.operation(), &op);
        assert_eq!(actual.seek_cache_stats(), cache);
        for _ in 0..2 {
            let (frame, trace) = actual
                .observe_with_trace(before.time, object, |_, total| total == 1, None, None)
                .unwrap();
            assert_eq!(trace.operation, op);
            assert_eq!(frame.parameters, pose.parameters);
            assert_eq!(frame.bones, pose.bones);
            assert_eq!(actual.physics_snapshot(), physics);
        }
        for dt in [0., 0.015, 0.15, 0.021, 0.013] {
            assert_eq!(actual.advance(dt).unwrap(), reference.advance(dt).unwrap());
            assert_eq!(actual.physics_snapshot(), reference.physics_snapshot());
            assert_eq!(
                actual.evaluate_drawables().unwrap().bones,
                reference.evaluate_drawables().unwrap().bones
            );
        }
        assert_eq!(actual.seek(1.).unwrap(), reference.seek(1.).unwrap());
    }
}

#[test]
fn failure_after_geometry_restores_operation_display_and_cache() {
    let doc = DocumentState::new(
        "60000000-0000-4000-8000-000000000001",
        zipzi_core::Canvas::new(100., 100., Default::default(), 1.).into(),
    )
    .unwrap();
    let mut p = MotionPreview::new(&doc);
    let before = p.seek(1.015).unwrap().clone();
    let operation = p.operation().clone();
    let cache = p.seek_cache_stats();
    let result = p.advance_checked(1.485, |p| {
        assert_eq!(p.snapshot().time, 2.5);
        p.evaluate_drawables()?;
        Err(AnimationError::Evaluation("after draw".into()))
    });
    assert!(matches!(result, Err(AnimationError::Evaluation(message)) if message == "after draw"));
    assert_eq!(p.snapshot(), &before);
    assert_eq!(p.operation(), &operation);
    assert_eq!(p.seek_cache_stats(), cache);
    let mut steps = vec![];
    let frame = p
        .advance_to_with_progress(1.025, |n, total| {
            steps.push((n, total));
            true
        })
        .unwrap()
        .clone();
    assert_eq!(steps, [(0, 2), (1, 2), (2, 2)]);
    assert_eq!(&frame, MotionPreview::new(&doc).seek(1.025).unwrap());
}
