//! Background-owned SDK evaluation and completed-pose reuse.
use super::*;

#[derive(Clone)]
pub struct AnimationEvaluated {
    pub identity: AnimationIdentity,
    pub scene: SceneSnapshot,
    pub snapshot: Arc<MotionSnapshot>,
    pub geometry: Option<Arc<AnimationCanvasGeometry>>,
}

/// Model-space controls shared by every projection of an editing frame.
pub struct AnimationCanvasGeometry {
    pub(crate) model: zipzi_core::state::DocumentState,
    pub(crate) constraint_values: std::collections::HashMap<
        String,
        std::collections::BTreeMap<zipzi_core::skeleton::ConstraintChannel, f32>,
    >,
    pub(crate) skeleton: Arc<crate::picking::CanvasSkeleton>,
    pub(crate) meshes: Option<Arc<crate::CanvasScene>>,
}

impl AnimationCanvasGeometry {
    /// Visible vertex identities and positions from the rendered editing pose.
    pub fn mesh_vertices(&self, id: &str) -> Option<&[(zipzi_core::VertexId, crate::ModelPoint)]> {
        let scene = self.meshes.as_ref()?;
        if scene.mesh_visible(id) {
            Some(&scene.mesh(id)?.vertices)
        } else {
            None
        }
    }
}

/// Background-owned SDK adapter. Immutable descriptions make latest-request
/// coalescing safe: each recipe contains the motion and full expression schedule.
#[derive(Default)]
pub struct AnimationEvaluator {
    preview: Option<MotionPreview>,
    identity: Option<AnimationIdentity>,
    motion: Option<MotionSelection>,
    source: Option<Arc<AnimationSource>>,
    editing: Option<zipzi_animation::MotionEditingPreview>,
    mesh_geometry: Option<Arc<crate::CanvasScene>>,
    completed: Option<(AnimationRequest, AnimationEvaluated)>,
    physics: crate::PhysicsPreviewSettings,
    eye_blink_seed: Option<u32>,
}
impl AnimationEvaluator {
    /// Detached SDK cache accounting for profiling; preview state is unchanged.
    pub fn seek_cache_stats(&self) -> Option<zipzi_animation::SeekCacheStats> {
        self.preview.as_ref().map(MotionPreview::seek_cache_stats)
    }
    pub fn evaluate(
        &mut self,
        request: &AnimationRequest,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<AnimationEvaluated> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.animation_evaluate");
        if let Some((previous, frame)) = &self.completed {
            if previous.same_pose(request) {
                if !progress(0, 0) {
                    anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
                }
                let mut frame = frame.clone();
                frame.identity.request = request.identity.request;
                frame.identity.acceptance_floor = request.identity.acceptance_floor;
                frame.identity.range_progress = request.identity.range_progress;
                return Ok(frame);
            }
        }
        self.completed = None;
        let frame = self.evaluate_pose(request, progress)?;
        self.completed = Some((request.clone(), frame.clone()));
        Ok(frame)
    }
    fn evaluate_pose(
        &mut self,
        request: &AnimationRequest,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<AnimationEvaluated> {
        let id = request.identity;
        if id.preview_mode == AnimationPreviewMode::Editing && !request.physics.manual {
            if self.editing.is_none()
                || self.identity.is_none_or(|previous| {
                    previous.document != id.document
                        || previous.model_generation != id.model_generation
                        || previous.preview_mode != id.preview_mode
                        || !self
                            .source
                            .as_ref()
                            .is_some_and(|source| source.same_document(&request.source))
                })
            {
                self.mesh_geometry = None;
                self.editing = Some({
                    #[cfg(feature = "bench-instrumentation")]
                    let _benchmark_preview =
                        zipzi_core::benchmark::span("editor.new_motion_editing_preview");
                    zipzi_animation::MotionEditingPreview::new(request.source.document())
                });
            }
            let mut progress = progress;
            if !progress(0, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            let preview = self.editing.as_mut().unwrap();
            let clip = request
                .motion
                .as_ref()
                .map(|motion| {
                    request
                        .source
                        .candidate
                        .as_ref()
                        .and_then(|candidate| candidate.snapshot.document().motion(&motion.clip_id))
                        .or_else(|| request.source.document().motion(&motion.clip_id))
                        .ok_or_else(|| anyhow::anyhow!("Missing motion {}", motion.clip_id))
                })
                .transpose()?;
            preview.sample_clip(clip, id.time)?;
            let (frame, pose) = if request.capture_pose && clip.is_some() {
                let (frame, pose) = preview.evaluate_drawables_with_pose()?;
                (frame, Some(pose))
            } else {
                (preview.evaluate_drawables()?, None)
            };
            let frame = Arc::new(frame);
            let snapshot = Arc::new(preview.snapshot().clone());
            let scene = SceneSnapshot {
                runtime_frame: frame.clone(),
                viewport_frame: frame,
                textures: request.source.textures.clone(),
                model_opacity: snapshot.model_opacity,
            };
            let geometry = pose.map(|mut pose| {
                #[cfg(feature = "bench-instrumentation")]
                let _span = zipzi_core::benchmark::span("editor.animation_geometry");
                let model = request.source.document();
                let constraint_values = std::mem::take(&mut pose.constraint_values);
                let skeleton =
                    Arc::new(crate::picking::CanvasSkeleton::from_evaluated(model, pose));
                let meshes = request.capture_meshes.then(|| {
                    let meshes = Arc::new(crate::CanvasScene::from_evaluated_animation(
                        model,
                        scene.clone(),
                        skeleton.clone(),
                        self.mesh_geometry.as_deref(),
                    ));
                    self.mesh_geometry = Some(meshes.clone());
                    meshes
                });
                Arc::new(AnimationCanvasGeometry {
                    model: model.clone(),
                    constraint_values,
                    skeleton,
                    meshes,
                })
            });
            if !progress(1, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            self.identity = Some(id);
            self.source = Some(request.source.clone());
            self.preview = None;
            return Ok(AnimationEvaluated {
                identity: id,
                scene,
                snapshot,
                geometry,
            });
        }
        // Runtime/manual evaluation updates the shared source identity. Any
        // editing cache retained here would no longer have its own provenance.
        self.editing = None;
        self.mesh_geometry = None;
        let same_recipe = self.identity.is_some_and(|previous| {
            self.preview.is_some()
                && previous.document == id.document
                && self.motion == request.motion
                && self.physics.manual == request.physics.manual
                && self.eye_blink_seed == request.eye_blink_seed
                && self.physics.bypass == request.physics.bypass
                && self.physics.baseline == request.physics.baseline
                && self.physics.stabilized == request.physics.stabilized
                && request.physics.inputs.starts_with(&self.physics.inputs)
                && request.physics.inputs[self.physics.inputs.len()..]
                    .iter()
                    .all(|input| {
                        self.preview
                            .as_ref()
                            .is_some_and(|preview| input.time >= preview.snapshot().time)
                    })
                && previous.candidate == id.candidate
                && previous.preview_mode == id.preview_mode
        });
        let mut reusable = false;
        if same_recipe && let (Some(previous), Some(source)) = (self.identity, &self.source) {
            reusable = previous.model_generation == id.model_generation
                && source.same_document(&request.source);
            if !reusable
                && request.eye_blink_seed.is_some()
                && request.physics.manual
                && id.candidate.is_none()
                && previous.workspace_revision == id.workspace_revision
                && let (
                    zipzi_sdk::QuerySource::Published(old),
                    zipzi_sdk::QuerySource::Published(new),
                ) = (source.snapshot.source, request.source.snapshot.source)
                && old.session == new.session
                && old.generation == new.generation
            {
                reusable = self
                    .preview
                    .as_mut()
                    .unwrap()
                    .retarget_interactive_physics(request.source.document(), id.time)?;
            }
        }
        let expressions = || {
            request.expressions.iter().map(|trigger| {
                (
                    trigger.expression_id.as_str(),
                    trigger.time,
                    trigger.transition,
                )
            })
        };
        let apply_expressions = !request.physics.manual || request.eye_blink_seed.is_some();
        if !reusable {
            let document = request.source.evaluation_snapshot().document();
            let mut preview = match request.eye_blink_seed {
                Some(seed) => MotionPreview::interactive(document, seed),
                None => MotionPreview::new(document),
            };
            preview.set_physics_enabled(!request.physics.bypass);
            for (id, value) in &request.physics.baseline {
                preview.set_base_parameter(id, *value)?;
            }
            preview.set_physics_stabilized_start(request.physics.stabilized);
            if let Some(motion) = &request.motion.as_ref().filter(|_| !request.physics.manual) {
                if let Some(id) = &motion.entry {
                    ensure!(
                        document
                            .motion_registration(id)
                            .is_some_and(|(_, e)| e.clip_id == motion.clip_id),
                        "Motion registration changed"
                    );
                    preview.schedule_motion_registration(id, 0.)?;
                } else {
                    preview.schedule_motion(&motion.clip_id, 0.)?;
                }
            }
            if apply_expressions {
                preview.replace_expression_schedule_with_transitions(expressions())?;
            }
            for input in &request.physics.inputs {
                input.schedule(&mut preview)?;
            }
            self.preview = Some(preview);
            self.motion.clone_from(&request.motion);
        } else if apply_expressions
            && self
                .identity
                .is_some_and(|previous| previous.preview_generation != id.preview_generation)
        {
            self.preview
                .as_mut()
                .unwrap()
                .replace_expression_schedule_with_transitions(expressions())?;
        }
        if reusable && request.physics.manual {
            let preview = self.preview.as_mut().unwrap();
            for input in &request.physics.inputs[self.physics.inputs.len()..] {
                input.schedule(preview)?;
            }
        }
        self.physics = request.physics.clone();
        self.eye_blink_seed = request.eye_blink_seed;
        self.identity = Some(id);
        self.source = Some(request.source.clone());
        let preview = self.preview.as_mut().unwrap();
        preview.advance_to_with_progress(id.time, progress)?;
        let mut snapshot = preview.snapshot().clone();
        snapshot.physics = preview.physics_snapshot();
        let snapshot = Arc::new(snapshot);
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let frame = Arc::new(if request.capture_pose {
            preview.evaluate_drawables_with_pose(&mut pose)?
        } else {
            preview.evaluate_drawables()?
        });
        let geometry = request.capture_pose.then(|| {
            let model = request.source.document();
            Arc::new(AnimationCanvasGeometry {
                model: model.clone(),
                constraint_values: std::mem::take(&mut pose.constraint_values),
                skeleton: Arc::new(crate::picking::CanvasSkeleton::from_evaluated(model, pose)),
                meshes: None,
            })
        });
        Ok(AnimationEvaluated {
            identity: AnimationIdentity {
                time: snapshot.time,
                ..id
            },
            scene: SceneSnapshot {
                runtime_frame: frame.clone(),
                viewport_frame: frame,
                textures: request.source.textures.clone(),
                model_opacity: snapshot.model_opacity,
            },
            snapshot,
            geometry,
        })
    }
}
