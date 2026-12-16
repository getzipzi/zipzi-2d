//! Stateless raw-clip inspection on a default model baseline. Pose is resolved
//! immediately for the sampled controls. An explicit expression is applied
//! once before controls. No fades, physics, replay clock or fired-event state.
use crate::motion_tracks::apply_motion_tracks;
use crate::pose::PoseRuntime;
use crate::{
    sample_motion_curve, AnimationError, CompiledCurve, MotionPlaybackPosition, MotionSnapshot,
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};
use zipzi_core::{
    document::{MotionClip, MotionTrack},
    state::DocumentState,
    DrawableFrame, FrameEvaluator, PreviewValues,
};

pub struct MotionEditingPreview {
    document: Arc<DocumentState>,
    curves: BTreeMap<String, (MotionTrack, CompiledCurve)>,
    #[cfg(test)]
    curve_compilations: usize,
    snapshot: MotionSnapshot,
    controls: Option<Arc<zipzi_core::function::ControlFrame>>,
    geometry: Mutex<(PreviewValues, FrameEvaluator)>,
    skeletal: Option<crate::skeletal::SkeletalClip>,
    template_locals: Option<Vec<zipzi_core::skeleton::BoneLocal>>,
    base_parameters: BTreeMap<String, f32>,
    base_controls: BTreeMap<String, f32>,
    base_opacities: BTreeMap<String, f32>,
    pose: PoseRuntime,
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
        Self {
            base_parameters: parameters.clone(),
            base_controls: controls.clone(),
            base_opacities: pose.opacities.clone(),
            pose,
            document: Arc::new(document.clone()),
            curves: BTreeMap::new(),
            #[cfg(test)]
            curve_compilations: 0,
            controls: None,
            snapshot: MotionSnapshot {
                physics: Vec::new(),
                time: 0.,
                parameters,
                part_opacity_channels: controls,
                part_opacities: opacities,
                model_opacity: 1.,
                active_motions: vec![],
                active_expressions: vec![],
                fired_events: vec![],
                coverage: vec![],
                diagnostics: vec![],
                motion_positions: vec![],
            },
            geometry: Mutex::new((PreviewValues::new(), FrameEvaluator::default())),
            skeletal: None,
            template_locals: None,
        }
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
        clip: &MotionClip,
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
        self.sample_clip(Some(clip), local.min(clip.duration))?;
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
        clip: Option<&MotionClip>,
        time: f32,
    ) -> Result<&MotionSnapshot, AnimationError> {
        self.sample_editing(clip, time, None, None)
    }

    /// A selected expression resource can be edited against the raw pose.
    /// Reconstruct one immediate application for each sample, without replay.
    pub fn sample_with_expression(
        &mut self,
        clip: Option<&MotionClip>,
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
        self.resolve_pose();
        Ok(&self.snapshot)
    }

    fn sample_editing(
        &mut self,
        clip: Option<&MotionClip>,
        time: f32,
        overrides: Option<Arc<zipzi_core::function::Samples>>,
        expression: Option<&str>,
    ) -> Result<&MotionSnapshot, AnimationError> {
        if !time.is_finite() || time < 0. {
            return Err(AnimationError::InvalidTime);
        }
        let document = &self.document;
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
        if let Some(rig) = self.skeletal.as_mut() {
            rig.editing_samples.clone_from(&overrides);
        }
        self.sample_controls(clip, time, true, overrides.as_deref(), expression)
    }

    fn sample_controls(
        &mut self,
        clip: Option<&MotionClip>,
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
        snapshot.model_opacity = 1.;
        snapshot.active_motions.clear();
        snapshot.active_expressions.clear();
        snapshot.fired_events.clear();
        snapshot.coverage.clear();
        snapshot.diagnostics.clear();
        snapshot.motion_positions.clear();
        if let Some(clip) = clip {
            let id = clip.id.as_str();
            apply_motion_tracks(
                document,
                clip,
                time,
                overrides,
                |track| {
                    sample_motion_curve(&self.curves[&track.id].1, time, clip.restricted_beziers)
                },
                1.,
                |_| 1.,
                snapshot,
                None,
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
            runtime.evaluate(document, time, &mut snapshot.parameters, None);
            snapshot.active_expressions = runtime.active_ids();
        }
        self.controls = if apply {
            document
                .apply_character_controls(&mut snapshot.parameters)
                .map_err(|s| AnimationError::Evaluation(s.message))?
        } else {
            None
        };
        if apply {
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
            &mut snapshot.coverage,
            &mut snapshot.diagnostics,
            None,
        );
        crate::parameter_values::copy_values(&mut snapshot.part_opacities, &self.pose.opacities);
    }

    pub fn evaluate_drawables(&self) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_geometry(None, false, None)
    }

    pub fn evaluate_drawables_with_pose(
        &self,
    ) -> Result<(DrawableFrame, zipzi_core::evaluation::EvaluatedRigPose), AnimationError> {
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            paths: Some(Vec::new()),
            ..Default::default()
        };
        let frame = self.evaluate_geometry(Some(&mut pose), false, None)?;
        Ok((frame, pose))
    }

    /// Capture the authored pose, including hidden geometry for vertex inspection.
    pub fn evaluate_observation(
        &self,
        capture: Option<&mut zipzi_core::evaluation::EvaluatedRigPose>,
        trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
    ) -> Result<DrawableFrame, AnimationError> {
        self.evaluate_geometry(capture, true, trace)
    }

    fn evaluate_geometry(
        &self,
        capture: Option<&mut zipzi_core::evaluation::EvaluatedRigPose>,
        include_hidden: bool,
        trace: Option<&mut zipzi_core::evaluation::VertexTrace>,
    ) -> Result<DrawableFrame, AnimationError> {
        let mut workspace = self
            .geometry
            .lock()
            .map_err(|_| AnimationError::Evaluation("Geometry lock poisoned".into()))?;
        let (values, evaluator) = &mut *workspace;
        for (id, value) in &self.snapshot.parameters {
            if let Some(slot) = values.get_mut(id) {
                *slot = *value;
            } else {
                values.insert(id.clone(), *value);
            }
        }
        let mut frame = DrawableFrame::default();
        let pose = self
            .skeletal
            .as_ref()
            .map(|clip| {
                let base = zipzi_core::evaluation::sample_bone_base_with_controls(
                    self.document.as_ref(),
                    |id| values.get(id).copied(),
                    self.controls.as_deref(),
                )?;
                clip.sample_on_base(self.snapshot.time, &base)
            })
            .transpose()
            .map_err(|s| AnimationError::Evaluation(s.message))?;
        let mut pose = pose.as_ref().map(|p| p.pose(None)).unwrap_or_default();
        if let Some(locals) = &self.template_locals {
            pose.locals = Some(locals);
        }
        pose.controls = self.controls.as_deref();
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

    #[test]
    fn skeletal_curve_updates_preserve_targets_and_rebind_after_structural_edits() {
        use crate::skeletal::SkeletalClip;
        use zipzi_core::document::{MotionContainer, MotionEdit, MotionPoint};
        use zipzi_core::skeleton::{
            Bone, BoneChannel, Channel, ScalarCurve, ScalarTrack, SkeletalChannels, SkeletalMotion,
        };
        let id = |n| format!("00000000-0000-4000-8000-{n:012x}");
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
                    id(2).into(),
                    Bone {
                        id: id(n),
                        name: format!("Bone {n}"),
                        parent_id: None,
                        length: 10.,
                        setup: Default::default(),
                        inherit: Default::default(),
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
                    .map(|bone| ScalarTrack {
                        id: id(10 + bone),
                        initial_key_id: id(20 + bone),
                        target: id(bone),
                        channel: Channel::Bone(BoneChannel::Rotation),
                        curve: ScalarCurve {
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
        let id = |n| format!("00000000-0000-4000-8000-{n:012x}");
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
