//! Stateless raw-clip inspection on a default model baseline. Pose is resolved
//! immediately for the sampled controls. An explicit expression is applied
//! once before controls. No fades, model physics or fired-event state. Skeletal
//! springs replay on a clip-local grid independent of the display cadence.
use crate::motion_tracks::apply_motion_tracks;
use crate::pose::PoseRuntime;
use crate::skeletal::SkeletalState;
use crate::{
    sample_motion_curve, AnimationError, CompiledCurve, MotionPlaybackPosition, MotionSnapshot,
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};
use zipzi_core::skeleton::{BoneLocal, CharacterInputs};
use zipzi_core::{
    document::{MotionClipView, MotionTrack},
    state::DocumentState,
    DrawableFrame, FrameEvaluator, PreviewValues,
};

pub struct MotionEditingPreview {
    document: Arc<DocumentState>,
    selected: Option<Arc<crate::ClipFilter>>,
    trace: Option<crate::FunctionTrace>,
    curves: BTreeMap<String, (MotionTrack, CompiledCurve)>,
    #[cfg(test)]
    curve_compilations: usize,
    snapshot: MotionSnapshot,
    controls: Option<Arc<zipzi_core::function::ControlFrame>>,
    geometry: Mutex<Geometry>,
    skeletal: Option<crate::skeletal::SkeletalClip>,
    template_locals: Option<Vec<zipzi_core::skeleton::BoneLocal>>,
    base_parameters: BTreeMap<String, f32>,
    base_controls: BTreeMap<String, f32>,
    base_opacities: BTreeMap<String, f32>,
    pose: PoseRuntime,
}

#[derive(Default)]
struct Geometry {
    values: PreviewValues,
    evaluator: FrameEvaluator,
    replay: Option<EditingReplay>,
    // Raw editing uses the frozen document defaults for the spring solver.
    drivers: std::sync::OnceLock<Result<Option<CharacterInputs>, zipzi_core::Status>>,
}

/// Retain full steps across loops and backward seeks. Thin the entire range
/// uniformly as it grows so the start of a long clip also stays reachable.
struct SpringCache {
    states: Vec<SkeletalState>,
    stride: usize,
    bytes: usize,
}

impl SpringCache {
    const BUDGET: usize = 4 * 1024 * 1024;

    fn new() -> Self {
        Self {
            states: Vec::new(),
            stride: 1,
            bytes: 0,
        }
    }

    fn resume(&self, state: &mut SkeletalState, end: f64) {
        if state.time.is_some_and(|t| t > end) {
            *state = Default::default();
        }
        if state.next_tick() > end {
            return;
        }
        let n = self.states.partition_point(|s| s.time.unwrap() <= end);
        if let Some(saved) = self.states[..n].last().filter(|s| s.time > state.time) {
            state.clone_from(saved);
        }
    }

    fn remember(&mut self, state: &SkeletalState, budget: usize) {
        if self.states.last().is_some_and(|s| s.time >= state.time) {
            return;
        }
        // The rounded index only chooses retention. Resume compares the exact
        // integrated f64 time, including samples adjacent to a tick boundary.
        let tick = (state.time.unwrap() * 60.).round() as usize;
        if !tick.is_multiple_of(self.stride) {
            return;
        }
        let cost = state.estimated_bytes();
        if cost > budget {
            return;
        }
        while self.bytes + cost > budget {
            if self.states.len() <= 1 {
                return;
            }
            self.stride *= 2;
            self.bytes = 0;
            self.states.retain(|s| {
                let keep = ((s.time.unwrap() * 60.).round() as usize).is_multiple_of(self.stride);
                if keep {
                    self.bytes += s.estimated_bytes();
                }
                keep
            });
            if !tick.is_multiple_of(self.stride) {
                return;
            }
        }
        self.states.push(state.clone());
        self.bytes += cost;
    }
}

/// The scratch sampler only reads controls and bone inputs. It never
/// evaluates geometry or constructs a replay of its own.
struct EditingReplay {
    motion: MotionClipView,
    expression: Option<String>,
    filter: Option<Arc<crate::ClipFilter>>,
    sampler: Option<Box<MotionEditingPreview>>,
    state: SkeletalState,
    cache: SpringCache,
    #[cfg(test)]
    steps: usize,
}

impl EditingReplay {
    fn matches(
        &self,
        clip: &MotionClipView,
        expression: Option<&str>,
        filter: Option<&crate::ClipFilter>,
    ) -> bool {
        let old = &self.motion;
        old.id == clip.id
            && old.duration == clip.duration
            && old.fps == clip.fps
            && old.restricted_beziers == clip.restricted_beziers
            && self.expression.as_deref() == expression
            && self.filter.as_ref().map(|f| f.selection()) == filter.map(|f| f.selection())
            && std::ptr::eq(old.tracks.as_slice(), clip.tracks.as_slice())
            && std::ptr::eq(old.events.as_slice(), clip.events.as_slice())
            && match (&old.skeletal, &clip.skeletal) {
                (Some(a), Some(b)) => Arc::ptr_eq(&a.channels, &b.channels),
                (None, None) => true,
                _ => false,
            }
    }

    fn advance(
        &mut self,
        clip: &crate::skeletal::SkeletalClip,
        time: f32,
        displayed_base: &[BoneLocal],
        drivers: Option<&CharacterInputs>,
    ) -> Result<(), AnimationError> {
        let end = time.min(clip.duration());
        crate::replay::steps(end)?;
        let end = f64::from(end);
        self.cache.resume(&mut self.state, end);
        let doc = clip.document();
        let error = |s: zipzi_core::Status| AnimationError::Evaluation(s.message);
        use zipzi_eval::time::{editing_steps, EditingTail};
        for (_, next) in editing_steps(self.state.time, end, EditingTail::RetainWhole) {
            // Only an exact match can share the display's sampled controls.
            let result = if next as f32 == time {
                self.state.step(clip, next, displayed_base, None, drivers)
            } else {
                let sampler = self
                    .sampler
                    .get_or_insert_with(|| Box::new(MotionEditingPreview::new(doc)));
                sampler.set_clip_filter(clip.filter.clone());
                sampler.sample_inputs(
                    Some(&self.motion),
                    next as f32,
                    None,
                    self.expression.as_deref(),
                )?;
                let base = zipzi_core::evaluation::sample_bone_base_with_controls(
                    doc,
                    |id| sampler.snapshot.parameters.get(id).copied(),
                    sampler.control_frame(),
                )
                .map_err(error)?;
                self.state.step(
                    sampler.skeletal.as_ref().unwrap(),
                    next,
                    &base,
                    None,
                    drivers,
                )
            };
            if let Err(status) = result {
                self.state = Default::default();
                return Err(error(status));
            }
            self.cache.remember(&self.state, SpringCache::BUDGET);
            #[cfg(test)]
            {
                self.steps += 1;
            }
        }
        Ok(())
    }
}

impl MotionEditingPreview {
    pub fn new(document: &DocumentState) -> Self {
        let mut parameters: BTreeMap<_, _> = document
            .parameter_order()
            .iter()
            .map(|id| (id.clone(), document.parameter(id).unwrap().default_value))
            .collect();
        let mut controls = BTreeMap::new();
        let pose = PoseRuntime::new(document, &mut parameters, &mut controls);
        let opacities = pose.opacities.clone();
        let (model_opacity, diagnostics) = crate::model_opacity::initial(document, &parameters);
        Self {
            base_parameters: parameters.clone(),
            base_controls: controls.clone(),
            base_opacities: pose.opacities.clone(),
            pose,
            document: Arc::new(document.clone()),
            selected: None,
            trace: None,
            curves: BTreeMap::new(),
            #[cfg(test)]
            curve_compilations: 0,
            controls: None,
            snapshot: MotionSnapshot {
                scene_offsets: Default::default(),
                mesh_offsets: Default::default(),
                physics: Vec::new(),
                time: 0.,
                parameters,
                part_opacity_channels: controls,
                part_opacities: opacities,
                model_opacity,
                active_motions: vec![],
                active_expressions: vec![],
                fired_events: vec![],
                diagnostics,
                motion_positions: vec![],
            },
            geometry: Mutex::default(),
            skeletal: None,
            template_locals: None,
        }
    }

    /// Resolve the request once, before evaluating any frames.
    pub fn for_clip(
        document: &DocumentState,
        id: &str,
        selection: Option<&zipzi_contract::kernel_tasks::ClipSelection>,
    ) -> Result<Self, zipzi_core::Status> {
        let mut preview = Self::new(document);
        if let Some(selection) = selection {
            preview.selected = Some(Arc::new(crate::ClipFilter::new(document, id, selection)?));
        }
        Ok(preview)
    }

    /// The filter is independent of the playhead and live curve revisions.
    pub fn set_clip_filter(&mut self, filter: Option<Arc<crate::ClipFilter>>) {
        self.selected = filter;
    }

    pub fn control_frame(&self) -> Option<&zipzi_core::function::ControlFrame> {
        self.controls.as_deref()
    }

    pub fn snapshot(&self) -> &MotionSnapshot {
        &self.snapshot
    }

    pub fn matches_document(&self, document: &DocumentState) -> bool {
        self.document.content_id() == document.content_id()
    }

    /// Read the raw clip's parameters for an authoring calculation that only
    /// needs the parameter-driven shape.
    pub fn sample_parameters(
        document: &DocumentState,
        clip: &MotionClipView,
        time: f32,
    ) -> Result<PreviewValues, AnimationError> {
        let mut preview = Self::new(document);
        let snapshot = preview.sample_controls(Some(clip), time, false, None, None)?;
        Ok(snapshot
            .parameters
            .iter()
            .map(|(id, &value)| (id.clone(), value))
            .collect())
    }

    pub fn sample(
        &mut self,
        clip_id: Option<&str>,
        time: f32,
    ) -> Result<&MotionSnapshot, AnimationError> {
        if !time.is_finite() || time < 0. {
            return Err(AnimationError::InvalidTime);
        }
        let document = self.document.clone();
        let clip = clip_id
            .map(|id| {
                document
                    .motion(id)
                    .ok_or_else(|| AnimationError::MissingMotion(id.into()))
            })
            .transpose()?;
        self.sample_clip(clip, time)
    }

    /// Seek directly on the authored clip. A loop repeats on a half-open cycle
    /// and holds its last authored frame in the FPS tail.
    pub fn sample_elapsed(
        &mut self,
        id: &str,
        seconds: f32,
    ) -> Result<&MotionSnapshot, AnimationError> {
        if !seconds.is_finite() || seconds < 0. {
            return Err(AnimationError::InvalidTime);
        }
        let document = self.document.clone();
        let clip = document
            .motion(id)
            .ok_or_else(|| AnimationError::MissingMotion(id.into()))?;
        let period = clip.playback_period();
        let (cycle, local) = if clip.looping && period > 0. {
            (
                (f64::from(seconds) / f64::from(period)).floor() as u64,
                seconds % period,
            )
        } else {
            (0, seconds.min(clip.duration))
        };
        let time = local.min(clip.duration);
        self.sample_clip(Some(clip), time)?;
        let position = &mut self.snapshot.motion_positions[0];
        position.local_time = local;
        position.period = period;
        position.loop_index = cycle;
        position.cycle_origin = (cycle as f64 * f64::from(period)) as f32;
        Ok(&self.snapshot)
    }

    /// Sample a validated clip overlay against this preview's immutable model.
    /// The model and geometry workspace survive candidate revisions; only changed
    /// tracks are compiled. The caller must validate the clip against this model.
    pub fn sample_clip(
        &mut self,
        clip: Option<&MotionClipView>,
        time: f32,
    ) -> Result<&MotionSnapshot, AnimationError> {
        self.sample_editing(clip, time, None, None)
    }

    /// A selected expression resource can be edited against the raw pose.
    /// Reconstruct one immediate application for each sample, without replay.
    pub fn sample_with_expression(
        &mut self,
        clip: Option<&MotionClipView>,
        time: f32,
        expression: &str,
    ) -> Result<&MotionSnapshot, AnimationError> {
        self.sample_editing(clip, time, None, Some(expression))
    }

    /// Keep all other calls and direct tracks at the frozen parent time.
    /// The override is scoped to one call path, including repeated uses of
    /// the same definition. Sampling never touches the playback clock.
    pub fn sample_occurrence(
        &mut self,
        motion: &str,
        seconds: f32,
        path: &[String],
        local: &zipzi_core::function::Arguments,
    ) -> Result<&MotionSnapshot, AnimationError> {
        let document = self.document.clone();
        let missing = || AnimationError::MissingMotion(motion.into());
        let clip = document.motion(motion).ok_or_else(missing)?;
        let root = document.motion_source(motion).ok_or_else(missing)?;
        let program = document.function_program().ok_or_else(missing)?;
        let outputs = document
            .function_applications(motion)
            .map(|app| app.output_id.as_str())
            .collect::<Vec<_>>();
        let time = seconds.clamp(0., clip.duration);
        let input = zipzi_core::function::Arguments::from([(root.time.id.clone(), time)]);
        let samples = program
            .sample_in_context(&root.function_id, &input, &outputs, path, local)
            .map_err(|status| AnimationError::Evaluation(status.message))?;
        self.sample_editing(Some(clip), time, Some(Arc::new(samples)), None)
    }

    pub fn sample_template(
        &mut self,
        definition: &str,
        inputs: &zipzi_core::function::Arguments,
    ) -> Result<&MotionSnapshot, AnimationError> {
        let locals =
            zipzi_core::evaluation::sample_template_bones(&self.document, definition, inputs)
                .map_err(|s| AnimationError::Evaluation(s.message))?;
        self.sample_editing(None, 0., None, None)?;
        self.template_locals = Some(locals);
        Ok(&self.snapshot)
    }

    /// Apply the caller's entry values, then override just this occurrence.
    /// The same control frame is consumed by geometry and the skeleton.
    pub fn sample_character_call(
        &mut self,
        parent: &zipzi_core::function::Arguments,
        path: &[String],
        local: &zipzi_core::function::Arguments,
    ) -> Result<&MotionSnapshot, AnimationError> {
        let mut parameters = parent.clone();
        let program = self
            .document
            .function_program()
            .ok_or_else(|| AnimationError::Evaluation("Missing character".into()))?;
        let frame = program
            .preview_control_call(&mut parameters, path, local)
            .map_err(|s| AnimationError::Evaluation(s.message))?;
        self.skeletal = None;
        self.template_locals = None;
        self.sample_controls(None, 0., false, None, None)?;
        self.snapshot.parameters = parameters;
        self.controls = Some(Arc::new(frame));
        self.snapshot.model_opacity = self
            .document
            .character_model_opacity(&self.snapshot.parameters, self.controls.as_deref())
            .map_err(|s| AnimationError::Evaluation(s.message))?;
        self.resolve_pose();
        Ok(&self.snapshot)
    }

    fn sample_editing(
        &mut self,
        clip: Option<&MotionClipView>,
        time: f32,
        overrides: Option<Arc<zipzi_core::function::Samples>>,
        expression: Option<&str>,
    ) -> Result<&MotionSnapshot, AnimationError> {
        let occurrence = overrides.is_some();
        self.sample_inputs(clip, time, overrides, expression)?;
        let geometry = self
            .geometry
            .get_mut()
            .map_err(|_| AnimationError::Evaluation("Geometry lock poisoned".into()))?;
        // An occurrence pins its parent inputs and supplies a one-off override.
        // It cannot share the ordinary authored clip's simulation.
        if let Some(motion) =
            clip.filter(|_| !occurrence && self.skeletal.as_ref().is_some_and(|r| r.physics))
        {
            if !geometry
                .replay
                .as_ref()
                .is_some_and(|r| r.matches(motion, expression, self.selected.as_deref()))
            {
                geometry.replay = Some(EditingReplay {
                    motion: motion.clone(),
                    expression: expression.map(str::to_owned),
                    filter: self.selected.clone(),
                    sampler: None,
                    state: Default::default(),
                    cache: SpringCache::new(),
                    #[cfg(test)]
                    steps: 0,
                });
            }
        } else {
            geometry.replay = None;
        }
        Ok(&self.snapshot)
    }

    fn sample_inputs(
        &mut self,
        clip: Option<&MotionClipView>,
        time: f32,
        overrides: Option<Arc<zipzi_core::function::Samples>>,
        expression: Option<&str>,
    ) -> Result<&MotionSnapshot, AnimationError> {
        if !time.is_finite() || time < 0. {
            return Err(AnimationError::InvalidTime);
        }
        let document = &self.document;
        let overrides = if let Some(filter) = &self.selected {
            if clip.is_none_or(|c| c.id != filter.id) || overrides.is_some() {
                return Err(AnimationError::Evaluation(
                    "Clip filter does not match preview context".into(),
                ));
            }
            Some(Arc::new(
                filter
                    .samples(document, time)
                    .map_err(|s| AnimationError::Evaluation(s.message))?,
            ))
        } else {
            overrides
        };
        self.template_locals = None;
        if let Some(motion) = clip.filter(|motion| {
            motion.skeletal.is_some() || crate::skeletal::has_rig_calls(document, &motion.id)
        }) {
            if self
                .skeletal
                .as_mut()
                .is_none_or(|bound| !bound.update_clip(document, motion))
            {
                self.skeletal = Some(
                    crate::skeletal::SkeletalClip::bind_clip(document, motion)
                        .map_err(|status| AnimationError::Evaluation(status.message))?,
                );
            }
        } else {
            self.skeletal = None;
        }
        let overrides = if let Some(motion) = clip.filter(|motion| {
            overrides.is_none()
                && (self.trace.is_some() || crate::skeletal::has_rig_calls(document, &motion.id))
        }) {
            let samples = document
                .sample_motion_calls(&motion.id, time)
                .map_err(|s| AnimationError::Evaluation(s.message))?;
            Some(Arc::new(
                samples
                    .into_iter()
                    .map(|(app, s)| (app.output_id.clone(), s))
                    .collect(),
            ))
        } else {
            overrides
        };
        if let (Some(t), Some(motion), Some(samples)) = (&mut self.trace, clip, &overrides) {
            for app in document.function_applications(&motion.id) {
                if let Some(&seconds) = samples
                    .get(&app.output_id)
                    .and_then(|sample| sample.arguments.get("t"))
                {
                    t.clip_times.insert(app.id.clone(), seconds);
                }
            }
        }
        if let Some(rig) = self.skeletal.as_mut() {
            rig.filter.clone_from(&self.selected);
            rig.editing_samples.clone_from(&overrides);
        }
        self.sample_controls(clip, time, true, overrides.as_deref(), expression)
    }

    fn sample_controls(
        &mut self,
        clip: Option<&MotionClipView>,
        time: f32,
        apply: bool,
        overrides: Option<&zipzi_core::function::Samples>,
        expression: Option<&str>,
    ) -> Result<&MotionSnapshot, AnimationError> {
        if !time.is_finite() || time < 0. {
            return Err(AnimationError::InvalidTime);
        }
        let document = &self.document;
        let mut active = HashSet::new();
        if let Some(clip) = clip {
            for track in &clip.tracks {
                active.insert(track.id.as_str());
                let changed = self.curves.get(&track.id).is_none_or(|cached| {
                    cached.1.fps() != clip.fps
                        || cached.0.before_first != track.before_first
                        || cached.0.initial != track.initial
                        || !Arc::ptr_eq(&cached.0.segments, &track.segments)
                });
                if changed {
                    self.curves.insert(
                        track.id.clone(),
                        (track.clone(), CompiledCurve::from_track(track, clip.fps)),
                    );
                    #[cfg(test)]
                    {
                        self.curve_compilations += 1;
                    }
                }
            }
        }
        self.curves.retain(|id, _| active.contains(id.as_str()));
        let snapshot = &mut self.snapshot;
        crate::parameter_values::copy_values(&mut snapshot.parameters, &self.base_parameters);
        crate::parameter_values::copy_values(
            &mut snapshot.part_opacity_channels,
            &self.base_controls,
        );
        crate::parameter_values::copy_values(&mut self.pose.opacities, &self.base_opacities);
        snapshot.time = time;
        snapshot.scene_offsets.clear();
        snapshot.mesh_offsets.clear();
        snapshot.model_opacity = 1.;
        snapshot.active_motions.clear();
        snapshot.active_expressions.clear();
        snapshot.fired_events.clear();
        snapshot.diagnostics.clear();
        snapshot.motion_positions.clear();
        let mut model_written = false;
        if let Some(clip) = clip {
            let id = clip.id.as_str();
            model_written = apply_motion_tracks(
                document,
                clip,
                time,
                overrides,
                self.selected.as_deref(),
                |track| {
                    sample_motion_curve(&self.curves[&track.id].1, time, clip.restricted_beziers)
                },
                1.,
                |_| 1.,
                snapshot,
                None,
                self.trace.as_mut().map(|t| (t, 0)),
            )?;
            snapshot.active_motions.push(id.into());
            snapshot.motion_positions.push(MotionPlaybackPosition {
                motion_id: id.into(),
                local_time: time,
                period: clip.duration,
                loop_index: 0,
                cycle_origin: 0.,
            });
        }
        if let Some(id) = expression {
            let mut runtime = crate::expression::ExpressionRuntime::default();
            runtime.schedule_with_transition(
                document,
                0.,
                id,
                0.,
                crate::ExpressionTransition::Immediate,
            )?;
            runtime.evaluate(document, time, &mut snapshot.parameters, None)?;
            snapshot.active_expressions = runtime.active_ids();
        }
        self.controls = if apply {
            document
                .apply_character_controls(&mut snapshot.parameters)
                .map_err(|s| AnimationError::Evaluation(s.message))?
        } else {
            None
        };
        if let (Some(trace), Some(controls)) = (&mut self.trace, &self.controls) {
            trace.controls(controls);
        }
        if apply {
            if !model_written {
                self.snapshot.model_opacity = self
                    .document
                    .character_model_opacity(&self.snapshot.parameters, self.controls.as_deref())
                    .map_err(|s| AnimationError::Evaluation(s.message))?;
            }
            if let Some(t) = &mut self.trace {
                t.model_opacity(model_written, self.snapshot.model_opacity);
            }
            self.resolve_pose();
        }
        Ok(&self.snapshot)
    }

    fn resolve_pose(&mut self) {
        let document = &self.document;
        let snapshot = &mut self.snapshot;
        // Editing resolves the currently sampled pose rather than replaying its fade.
        self.pose.update(
            document,
            &snapshot.parameters,
            &snapshot.part_opacity_channels,
            f32::MAX,
            &mut snapshot.diagnostics,
            None,
        );
        crate::parameter_values::copy_values(&mut snapshot.part_opacities, &self.pose.opacities);
    }

    pub fn evaluate_drawables(&self) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_geometry(None, false, None, None)
    }

    pub fn evaluate_drawables_with_pose(
        &self,
    ) -> Result<(DrawableFrame, zipzi_core::evaluation::EvaluatedRigPose), AnimationError> {
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            paths: Some(Vec::new()),
            ..Default::default()
        };
        let frame = self.evaluate_geometry(Some(&mut pose), false, None, None)?;
        Ok((frame, pose))
    }

    /// Capture the authored pose, including hidden geometry for vertex inspection.
    pub fn evaluate_observation(
        &self,
        capture: Option<&mut zipzi_core::evaluation::EvaluatedRigPose>,
        trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
    ) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_geometry(capture, true, trace, None)
    }

    /// Capture switches and contributions from the same solve as the geometry.
    pub fn observe_elapsed(
        &mut self,
        id: &str,
        seconds: f32,
        target: Option<&str>,
        capture: Option<&mut zipzi_core::evaluation::EvaluatedRigPose>,
        vertex_trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
    ) -> Result<(DrawableFrame, Option<crate::FunctionTrace>), AnimationError> {
        use zipzi_core::skeleton::{BoneChannel, Channel};
        if let Some(target) = target {
            let channel = if self.document.parameter(target).is_some()
                || self.document.slot(target).is_some()
                || self.document.mesh(target).is_some()
            {
                None
            } else if self
                .document
                .rig()
                .is_some_and(|r| r.bones.iter().any(|b| b.id == target))
            {
                Some(Channel::Bone(BoneChannel::Rotation))
            } else {
                return Err(AnimationError::Evaluation(format!(
                    "Expected bone, parameter, slot or mesh: {target}"
                )));
            };
            let mut sources = self
                .document
                .function_sources_for(target, channel)
                .map_err(|s| AnimationError::Evaluation(s.message))?;
            sources.retain(|s| s.kind != zipzi_core::function::SourceKind::Motion || s.owner == id);
            self.trace = Some(crate::FunctionTrace::new(
                sources,
                crate::MotionOperation {
                    preview_id: id.into(),
                    sequence: 0,
                    kind: crate::MotionOperationKind::Seek {
                        requested_time: seconds,
                    },
                    actual_time: seconds,
                },
                false,
            ));
        }
        let sampled = self.sample_elapsed(id, seconds).map(|_| ());
        let mut trace = self.trace.take();
        sampled?;
        let mut tmp = Default::default();
        let mut capture = capture;
        if trace.is_some() {
            capture.get_or_insert(&mut tmp).function_trace = Some(Default::default());
        }
        let frame =
            self.evaluate_geometry(capture.as_deref_mut(), true, vertex_trace, trace.as_mut())?;
        if let Some(t) = &mut trace {
            if let Some(rig) = capture.and_then(|c| c.function_trace.take()) {
                t.rig_writes(rig);
            }
            t.local_appearance(&frame);
            t.finish(&self.document, &self.snapshot)?;
            t.operation.actual_time = self.snapshot.time;
            t.clip_reads(&self.base_parameters)?;
            // Bone offsets within a group all compose from the same incoming
            // pose. Only a subsequent effective write supersedes a prior one.
            let mut written = HashSet::new();
            for write in t.contributions.iter().rev() {
                let source = &t.sources[write.source];
                if matches!(
                    source.kind,
                    zipzi_core::function::SourceKind::Motion
                        | zipzi_core::function::SourceKind::Bone
                ) && matches!(source.channel, Some(Channel::Bone(BoneChannel::Rotation)))
                    && write.weight != Some(0.)
                    && write.value.is_some()
                    && !written.insert((&source.owner, &source.target))
                {
                    t.participation[write.source] = crate::Participation::Overridden;
                }
            }
            if let Some(selection) = &self.selected {
                for (src, state) in t.sources.iter().zip(&mut t.participation) {
                    if src.owner == id && selection.excluded.contains(&src.record) {
                        *state = crate::Participation::Excluded;
                    }
                }
            }
        }
        Ok((frame, trace))
    }

    fn evaluate_geometry(
        &self,
        capture: Option<&mut zipzi_core::evaluation::EvaluatedRigPose>,
        include_hidden: bool,
        trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
        mut writes: Option<&mut crate::FunctionTrace>,
    ) -> Result<DrawableFrame, AnimationError> {
        let mut workspace = self
            .geometry
            .lock()
            .map_err(|_| AnimationError::Evaluation("Geometry lock poisoned".into()))?;
        let Geometry {
            values,
            evaluator,
            replay,
            drivers,
        } = &mut *workspace;
        for (id, value) in &self.snapshot.parameters {
            if let Some(slot) = values.get_mut(id) {
                *slot = *value;
            } else {
                values.insert(id.clone(), *value);
            }
        }
        let mut frame = DrawableFrame::default();
        let mut sampled = None;
        if self.skeletal.is_some() || writes.is_some() {
            let mut observer = writes.as_deref_mut().map(|t| {
                move |id: &str, before, value, weight, after| {
                    t.write(
                        zipzi_core::function::SourceKind::Bone,
                        zipzi_core::function::CHARACTER_INSTANCE,
                        id,
                        crate::Contribution {
                            before: Some(before),
                            value: Some(value),
                            weight: Some(weight),
                            after: Some(after),
                            ..Default::default()
                        },
                    );
                }
            });
            let base = zipzi_core::evaluation::sample_bone_base_observed(
                self.document.as_ref(),
                |id| values.get(id).copied(),
                self.controls.as_deref(),
                observer
                    .as_mut()
                    .map(|f| f as zipzi_core::evaluation::BoneObserver<'_>),
            )
            .map_err(|s| AnimationError::Evaluation(s.message))?;
            sampled = Some(if let Some(clip) = &self.skeletal {
                let mut player = clip.player();
                if let Some(replay) = replay {
                    let drivers = drivers
                        .get_or_init(|| {
                            zipzi_core::evaluation::sample_character_inputs(
                                clip.document(),
                                |_| None,
                                None,
                            )
                        })
                        .as_ref()
                        .map_err(|s| AnimationError::Evaluation(s.message.clone()))?
                        .as_ref();
                    replay.advance(clip, self.snapshot.time, &base, drivers)?;
                    // A fractional display sample must never seed the next tick.
                    player.state = replay.state.clone();
                    player.advance_physics(self.snapshot.time, None, &base, drivers, writes)
                } else {
                    player.advance_on_base(self.snapshot.time, None, &base, |_| None, writes)
                }
                .map_err(|s| AnimationError::Evaluation(s.message))?
            } else {
                crate::skeletal::SkeletalSample::from_base(base)
            });
        }
        let mut pose = sampled.as_ref().map(|p| p.pose(None)).unwrap_or_default();
        if let Some(locals) = &self.template_locals {
            pose.locals = Some(locals);
        }
        pose.controls = self.controls.as_deref();
        pose.separate_model_opacity = true;
        pose.scene_offsets = Some(&self.snapshot.scene_offsets);
        pose.mesh_offsets = Some(&self.snapshot.mesh_offsets);
        let status = if include_hidden {
            evaluator.evaluate_observation_pose(
                &self.document,
                values,
                &mut frame,
                pose,
                capture,
                trace,
            )
        } else if let Some(capture) = capture {
            evaluator.evaluate_rig_with_pose(&self.document, values, pose, &mut frame, capture)
        } else {
            evaluator.evaluate_rig(&self.document, values, pose, &mut frame)
        };
        if !status.is_ok() {
            return Err(AnimationError::Evaluation(status.message));
        }
        for drawable in &mut frame.drawables {
            let mut id = drawable.part_id.as_str();
            while !id.is_empty() {
                drawable.opacity *= self.snapshot.part_opacities.get(id).copied().unwrap_or(1.);
                id = self
                    .document
                    .part(id)
                    .map_or("", |part| part.parent_id.as_str());
            }
        }
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_core::{Canvas, Parameter, Part, Vec2};

    fn id(n: u32) -> String {
        format!("00000000-0000-4000-8000-{n:012x}")
    }

    fn skeletal_fixture() -> (DocumentState, MotionClipView) {
        use zipzi_core::document::{MotionContainer, MotionEdit, MotionPoint};
        use zipzi_core::skeleton::{
            Bone, BoneChannel, BoundChannel, Channel, NumericCurve, SkeletalChannels,
            SkeletalMotion,
        };
        let mut builder = DocumentState::new(id(1), Default::default())
            .unwrap()
            .builder();
        builder
            .create_part(Part {
                id: id(2),
                runtime_id: "Part0".into(),
                ..Default::default()
            })
            .unwrap();
        for n in [3, 4] {
            builder
                .create_bone(
                    Some(id(2).into()),
                    Bone {
                        id: id(n),
                        name: format!("Bone {n}"),
                        parent_id: None,
                        length: 10.,
                        setup: Default::default(),
                        surface_anchor: None,
                        motion_space: None,
                        inherit: Default::default(),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        builder
            .edit_motion(MotionEdit::Create {
                id: id(5),
                name: "Turn".into(),
                registration_id: id(6),
                destination: MotionContainer::Root,
            })
            .unwrap();
        let mut clip = builder.motion(&id(5)).unwrap().clone();
        clip.skeletal = Some(SkeletalMotion {
            binding_name: "Turn".into(),
            channels: Arc::new(SkeletalChannels {
                scalars: [3, 4]
                    .map(|bone| BoundChannel {
                        before_first: zipzi_contract::function::BeforeFirst::Inactive,
                        id: id(10 + bone),
                        initial_key_id: id(20 + bone),
                        target: id(bone),
                        channel: Channel::Bone(BoneChannel::Rotation),
                        curve: NumericCurve {
                            initial: MotionPoint {
                                time: 0.,
                                value: bone as f32,
                            },
                            segments: Default::default(),
                        },
                    })
                    .into(),
                ..Default::default()
            }),
        });
        clip.events.push(
            serde_json::from_value(serde_json::json!({
                "id":id(7), "time":0.5, "value":"cue", "extensions":{},
                "skeletal":{"int":0,"float":0.0,"string":""}
            }))
            .unwrap(),
        );
        builder.replace_motion(clip.clone()).unwrap();
        let document = builder.freeze().unwrap().state;
        (document, clip)
    }

    #[test]
    fn overlapping_motions_respect_channel_presence_and_source_mode() {
        use zipzi_core::{
            function::MixMode::*,
            skeleton::{BoneChannel, Channel},
            state::PropertyHost,
        };
        let (original, mut upper) = skeletal_fixture();
        upper.id = id(30);
        upper.name = "Upper".into();
        upper.events.clear();
        let skeletal = upper.skeletal.as_mut().unwrap();
        skeletal.binding_name = upper.name.clone();
        let tracks = &mut Arc::make_mut(&mut skeletal.channels).scalars;
        tracks.truncate(1);
        tracks[0].id = id(31);
        tracks[0].initial_key_id = id(32);
        let positions = [5, 30].map(|n| MotionPlaybackPosition {
            motion_id: id(n),
            local_time: 0.,
            period: 1.,
            loop_index: 0,
            cycle_origin: 0.,
        });
        for (channel, raw, mode, w, expected) in [
            (BoneChannel::X, 5., Override, 1., 3.),
            (BoneChannel::Rotation, 0., Override, 1., 0.),
            (BoneChannel::Rotation, 0., Override, 0.5, 1.5),
            (BoneChannel::Rotation, 4., Additive, 0.5, 5.),
            (BoneChannel::Rotation, 4., Additive, 1., 7.),
        ] {
            let mut clip = upper.clone();
            let track =
                &mut Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels).scalars[0];
            track.channel = Channel::Bone(channel);
            track.curve.initial.value = raw;
            let mut b = original.builder();
            b.create_motion(clip).unwrap();
            b.set_function_mix(PropertyHost::Motion(&id(30)), Some(mode))
                .unwrap();
            let doc = b.freeze().unwrap().state;
            let mut library = crate::skeletal::SkeletalLibrary::default();
            let pose = library
                .sample(
                    &doc,
                    &positions,
                    &[1., w].map(zipzi_eval::mixing::Envelope::fixed),
                    &[BoneLocal::default(); 2],
                    None,
                )
                .unwrap()
                .unwrap();
            assert_eq!(pose.locals[0].rotation, expected);
            assert_eq!(pose.locals[1].rotation, 4.);
            if channel == BoneChannel::X {
                assert_eq!(pose.locals[0].x, 5.);
            }
        }
    }

    #[test]
    fn spring_cache_thins_to_budget_and_never_rounds_a_seek_up() {
        let mut cache = SpringCache::new();
        let mut state = SkeletalState::default();
        let bytes = state.estimated_bytes();
        let budget = 5 * bytes;
        let mut ticks = Vec::new();
        for _ in 0..65 {
            let time = state.next_tick();
            state.time = Some(time);
            ticks.push(time);
            cache.remember(&state, budget);
            assert!(cache.bytes <= budget);
        }
        assert_eq!(cache.stride, 16);
        assert_eq!(cache.states.len(), 5);
        for (end, expected) in [
            (ticks[48].next_down(), 32),
            (ticks[48], 48),
            (ticks[48].next_up(), 48),
            (ticks[0], 0),
            (ticks[64], 64),
        ] {
            cache.resume(&mut state, end);
            assert_eq!(state.time, Some(ticks[expected]));
            cache.remember(&state, budget);
            assert_eq!(cache.bytes, budget);
        }
        let mut small = SpringCache::new();
        small.remember(&state, bytes - 1);
        assert!(small.states.is_empty());
    }

    #[test]
    fn editing_springs_resume_full_steps_and_match_direct_seeks() {
        use zipzi_core::skeleton::{
            ConstraintChannel, ConstraintKind, PhysicsConfig, RigConstraint,
        };
        let (document, mut clip) = skeletal_fixture();
        let mut builder = document.builder();
        let bone = clip.skeletal.as_ref().unwrap().channels.scalars[0]
            .target
            .clone();
        builder
            .create_skeletal_constraint(RigConstraint {
                id: id(8),
                name: "Spring".into(),
                target: bone.clone(),
                bones: vec![bone],
                kind: ConstraintKind::Physics(PhysicsConfig {
                    translation: [0., 0.],
                    rotate: 1.,
                    scale: 0.,
                    shear: 0.,
                    scale_y: Default::default(),
                    fps: 60.,
                    limit: 5000.,
                    reference_scale: 100.,
                }),
                setup: [(ConstraintChannel::Gravity, 10.)].into(),
                globals: vec![],
                skin_required: false,
                legacy_spine_42: false,
            })
            .unwrap();
        let doc = builder.freeze().unwrap().state;
        let mut preview = MotionEditingPreview::new(&doc);
        let draw = |p: &mut MotionEditingPreview, clip: &MotionClipView, time| {
            p.sample_clip(Some(clip), time).unwrap();
            p.evaluate_drawables_with_pose().unwrap().1.worlds
        };
        let steps =
            |p: &MotionEditingPreview| p.geometry.lock().unwrap().replay.as_ref().unwrap().steps;
        let start = draw(&mut preview, &clip, 0.);
        for time in [0.005, 0.019, 0.22, 0.391, 0.399, 0.497] {
            let shown = draw(&mut preview, &clip, time);
            assert_eq!(
                shown,
                draw(&mut MotionEditingPreview::new(&doc), &clip, time)
            );
        }
        assert_eq!(steps(&preview), 30); // zero through 29/60, once each
        let end = draw(&mut preview, &clip, 0.5);
        assert_ne!(end, start);
        assert_eq!(steps(&preview), 31);
        assert_eq!(draw(&mut preview, &clip, 0.5), end);
        assert_eq!(steps(&preview), 31);
        for t in [0.25f32.next_down(), 0.25, 0.25f32.next_up(), 0.137, 0.41] {
            assert_eq!(
                draw(&mut preview, &clip, t),
                draw(&mut MotionEditingPreview::new(&doc), &clip, t)
            );
        }
        assert_eq!(draw(&mut preview, &clip, 0.), start);
        assert_eq!(steps(&preview), 31);
        assert_eq!(draw(&mut preview, &clip, 0.5), end);
        assert_eq!(steps(&preview), 31);
        Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels).scalars[0]
            .curve
            .initial
            .value = 25.;
        let edited = draw(&mut preview, &clip, 0.41);
        assert_ne!(edited, end);
        assert_eq!(
            edited,
            draw(&mut MotionEditingPreview::new(&doc), &clip, 0.41)
        );
        assert_eq!(steps(&preview), 25);
    }

    #[test]
    fn skeletal_curve_updates_preserve_targets_and_rebind_after_structural_edits() {
        use crate::skeletal::SkeletalClip;
        use zipzi_core::document::MotionPoint;
        let (document, mut clip) = skeletal_fixture();
        let mut bound = SkeletalClip::bind_clip(&document, &clip).unwrap();
        assert_eq!(bound.events_between(None, 1.).unwrap()[0].name, "cue");
        for (time, duration) in [(0.75, 0.75), (0.25, 0.5)] {
            let tracks = &mut Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels).scalars;
            tracks[0].curve.initial = MotionPoint { time, value: 20. };
            assert!(bound.update_clip(&document, &clip));
            assert_eq!(bound.duration(), duration);
            let fresh = SkeletalClip::bind_clip(&document, &clip).unwrap();
            assert_eq!(
                bound.sample(1.).unwrap().locals,
                fresh.sample(1.).unwrap().locals
            );
        }
        let mut added_deform = clip.clone();
        Arc::make_mut(&mut added_deform.skeletal.as_mut().unwrap().channels)
            .deforms
            .insert(id(30), Default::default());
        assert!(!bound.update_clip(&document, &added_deform));
        let mut preview = MotionEditingPreview::new(&document);
        preview.sample_clip(Some(&clip), 1.).unwrap();
        Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels)
            .scalars
            .swap(0, 1);
        assert!(!bound.update_clip(&document, &clip));
        preview.sample_clip(Some(&clip), 1.).unwrap();
        let rebound = preview.skeletal.as_ref().unwrap();
        assert_eq!(
            rebound.sample(1.).unwrap().locals,
            bound.sample(1.).unwrap().locals
        );
        clip.events[0].value = "new cue".into();
        preview.sample_clip(Some(&clip), 1.).unwrap();
        let rebound = preview.skeletal.as_ref().unwrap();
        assert_eq!(rebound.events_between(None, 1.).unwrap()[0].name, "new cue");
    }

    #[test]
    fn candidate_sampling_recompiles_only_changed_tracks_and_restores_the_base_clip() {
        let mut document =
            DocumentState::new(&id(1), Canvas::new(100., 100., Vec2::default(), 1.).into())
                .unwrap()
                .builder();
        for (n, runtime) in [(2, "ParamX"), (3, "ParamY")] {
            assert!(document
                .create_parameter(Parameter {
                    id: id(n),
                    runtime_id: runtime.into(),
                    minimum: 0.,
                    maximum: 1.,
                    ..Default::default()
                })
                .is_ok());
        }
        for (n, runtime) in [(4, "Part0"), (5, "Part1")] {
            assert!(document
                .create_part(Part {
                    id: id(n),
                    runtime_id: runtime.into(),
                    ..Default::default()
                })
                .is_ok());
        }
        let document = zipzi_project::import_motion3(
            &document.freeze().unwrap().state,
            &id(6),
            "Motion",
            include_str!("../../../fixtures/animation_cpu/minimal.motion3.json"),
        )
        .unwrap()
        .candidate;
        let original = document.motion(&id(6)).unwrap();
        let mut preview = MotionEditingPreview::new(&document);
        let model = preview.document.clone();
        let baseline = preview.sample(Some(&id(6)), 0.5).unwrap().clone();
        preview.evaluate_drawables().unwrap();
        let tracks = original.tracks.len();
        assert_eq!(preview.curve_compilations, tracks);
        preview.sample(Some(&id(6)), 0.6).unwrap();
        assert_eq!(preview.curve_compilations, tracks);
        let mut candidate = original.clone();
        candidate.tracks[0].initial.value += 0.1;
        let edited = preview.sample_clip(Some(&candidate), 0.5).unwrap().clone();
        assert_eq!(preview.curve_compilations, tracks + 1);
        let mut rebuilt = MotionEditingPreview::new(&document);
        assert_eq!(&edited, rebuilt.sample_clip(Some(&candidate), 0.5).unwrap());
        assert_eq!(
            preview.evaluate_drawables().unwrap(),
            rebuilt.evaluate_drawables().unwrap()
        );
        preview.sample_clip(Some(&candidate), 0.6).unwrap();
        assert_eq!(preview.curve_compilations, tracks + 1);
        assert_eq!(preview.sample(Some(&id(6)), 0.5).unwrap(), &baseline);
        assert_eq!(preview.curve_compilations, tracks + 2);
        assert!(Arc::ptr_eq(&model, &preview.document));
        preview.sample(None, 0.5).unwrap();
        assert!(preview.curves.is_empty());
        assert_eq!(document.motion(&id(6)).unwrap(), original);
    }
}
