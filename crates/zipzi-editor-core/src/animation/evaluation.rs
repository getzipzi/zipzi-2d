//! Background-owned SDK evaluation and completed-pose reuse.
use super::*;

/// A render-only session pins its source even while another draft is published.
/// Inspection and picking use AnimationEvaluator for complete authored slots.
pub struct AnimationPlayback {
    source: Arc<AnimationSource>,
    pub(super) clock: PlaybackClock,
    pub(super) inspector: Option<Box<zipzi_animation::PlaybackInspector>>,
    pub(super) sampled: Option<f32>,
    pub(super) issues: Vec<zipzi_contract::animation::AnimationIssue>,
}

pub(super) enum PlaybackClock {
    Local(zipzi_animation::playback::EditingSession),
    Scheduled(zipzi_animation::playback::Timeline),
}

pub struct PlaybackFrame<'a> {
    pub view: zipzi_animation::playback::RenderFrameView<'a>,
    pub textures: &'a [SceneTexture],
}

impl AnimationSource {
    /// Prepare an unfiltered animation without a file round trip. Selection
    /// and registration must both refer to this exact frozen document.
    pub fn playback(
        self: &Arc<Self>,
        motion: &MotionSelection,
        mode: AnimationPreviewMode,
        fades: bool,
    ) -> Result<AnimationPlayback> {
        self.prepare_playback(motion, mode, fades, true)
    }

    pub(super) fn prepare_playback(
        self: &Arc<Self>,
        motion: &MotionSelection,
        mode: AnimationPreviewMode,
        fades: bool,
        skeletal_physics: bool,
    ) -> Result<AnimationPlayback> {
        use zipzi_animation::playback::Activation;
        let model = self
            .evaluation_snapshot()
            .compile_motion_playback(&motion.clip_id)?;
        let handle = model.motion(&motion.clip_id)?;
        let registration = motion
            .entry
            .as_ref()
            .map(|id| model.registration(id))
            .transpose()?;
        ensure!(
            registration
                .as_ref()
                .is_none_or(|entry| entry.motion == handle),
            "Motion registration changed"
        );
        let clock = match mode {
            AnimationPreviewMode::Editing => {
                let mut actor = model.instance();
                actor.select(handle)?;
                PlaybackClock::Local(actor.into_editing())
            }
            AnimationPreviewMode::Result => {
                let mut activation = registration.unwrap_or_else(|| Activation::new(handle));
                activation.fades_enabled = fades;
                let mut timeline = model.timeline_with_skeletal_physics(skeletal_physics);
                timeline.schedule(0., activation)?;
                PlaybackClock::Scheduled(timeline)
            }
        };
        Ok(AnimationPlayback {
            source: self.clone(),
            inspector: None,
            sampled: None,
            issues: model.motion_issues(handle)?.collect(),
            clock,
        })
    }
}

impl AnimationPlayback {
    /// Matrices from the last successful sample, in frozen rig order.
    pub fn worlds(&self) -> &[zipzi_core::skeleton::BoneWorld] {
        match &self.clock {
            PlaybackClock::Local(local) => local.actor().worlds(),
            PlaybackClock::Scheduled(timeline) => timeline.worlds(),
        }
    }

    /// Editing samples clip-local time. Results follow the canonical replay
    /// clock, including a held last frame and event-free backward seeks.
    pub fn sample(&mut self, time: f32) -> Result<PlaybackFrame<'_>> {
        self.sample_with_progress(time, |_, _| true)
    }
    pub(super) fn sample_with_progress(
        &mut self,
        time: f32,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<PlaybackFrame<'_>> {
        let view = match &mut self.clock {
            PlaybackClock::Local(actor) => actor.sample_editing_with_progress(time, progress),
            PlaybackClock::Scheduled(timeline) => {
                let t = zipzi_animation::playback::editor_time(time);
                timeline.advance_to_with_progress(t, progress)
            }
        }
        .map_err(|error| {
            if error.code == "PLAYBACK_CANCELLED" {
                anyhow::Error::from(zipzi_animation::AnimationError::SeekCancelled)
            } else {
                error.into()
            }
        })?;
        Ok(PlaybackFrame {
            view,
            textures: &self.source.textures,
        })
    }
}

fn expression_activations(
    expressions: &[ExpressionTrigger],
) -> impl Iterator<Item = (&str, f32, ExpressionTransition)> {
    expressions.iter().map(|trigger| {
        (
            trigger.expression_id.as_str(),
            trigger.time,
            trigger.transition,
        )
    })
}

fn result_preview(
    document: &zipzi_core::state::DocumentState,
    motion: Option<&MotionSelection>,
    expressions: &[ExpressionTrigger],
    physics: &crate::PhysicsPreviewSettings,
    motion_fades: bool,
    eye_blink_seed: Option<u32>,
) -> Result<MotionPreview> {
    let mut preview = match eye_blink_seed {
        Some(seed) => MotionPreview::interactive(document, seed),
        None => MotionPreview::new(document),
    };
    preview.set_physics_enabled(!physics.bypass);
    preview.set_motion_fades_enabled(motion_fades);
    for (id, value) in &physics.baseline {
        preview.set_base_parameter(id, *value)?;
    }
    preview.set_physics_stabilized_start(physics.stabilized);
    if let Some(motion) = motion.filter(|_| !physics.manual) {
        if let Some(id) = &motion.entry {
            ensure!(
                document
                    .motion_registration(id)
                    .is_some_and(|(_, entry)| entry.clip_id == motion.clip_id),
                "Motion registration changed"
            );
            preview.schedule_motion_registration(id, 0.)?;
        } else {
            preview.schedule_motion(&motion.clip_id, 0.)?;
        }
    }
    if !physics.manual || eye_blink_seed.is_some() {
        preview
            .replace_expression_schedule_with_transitions(expression_activations(expressions))?;
    }
    for input in physics.inputs.iter() {
        input.schedule(&mut preview)?;
    }
    Ok(preview)
}

/// Inputs for sampling the same parameter results as the animation viewport,
/// without evaluating drawable geometry or changing the playback clock.
pub struct TimelineEffectsSource {
    document: zipzi_core::state::DocumentState,
    motion: MotionSelection,
    expressions: Vec<ExpressionTrigger>,
    physics: crate::PhysicsPreviewSettings,
    motion_fades: bool,
    loop_index: u64,
}

impl TimelineEffectsSource {
    pub fn sample(
        self,
        local_times: impl IntoIterator<Item = f32>,
        mut running: impl FnMut() -> bool,
        mut record: impl FnMut(f32, &MotionSnapshot),
    ) -> Result<()> {
        let clip = self
            .document
            .motion(&self.motion.clip_id)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        let mut preview = result_preview(
            &self.document,
            Some(&self.motion),
            &self.expressions,
            &self.physics,
            self.motion_fades,
            None,
        )?;
        let loop_index = if clip.looping { self.loop_index } else { 0 };
        for local in local_times {
            let time = zipzi_animation::canonical_motion_seek_time(clip, loop_index, local)?;
            let frame = preview.advance_to_with_progress(time, |_, _| running())?;
            record(local, frame);
        }
        Ok(())
    }
}

impl Editor {
    pub fn timeline_effects_source(&self) -> Option<TimelineEffectsSource> {
        let animation = self.animation()?;
        if animation.preview_mode != AnimationPreviewMode::Result
            || animation.physics_preview.manual
        {
            return None;
        }
        let document = animation
            .frames
            .source
            .as_ref()
            .map(|source| source.evaluation_snapshot().document().clone())
            .or_else(|| self.document().map(Document::skeletal_document))?;
        Some(TimelineEffectsSource {
            document,
            motion: animation.motion.clone()?,
            expressions: if animation.expressions_enabled {
                animation.expression_schedule().to_vec()
            } else {
                vec![]
            },
            physics: animation.physics_preview.clone(),
            motion_fades: animation.motion_fades_enabled,
            loop_index: animation
                .result_playback_position()
                .map_or(0, |position| position.loop_index),
        })
    }
}

#[derive(Clone)]
pub struct AnimationEvaluated<S = SceneSnapshot> {
    pub identity: AnimationIdentity,
    pub scene: S,
    /// Layout and rig identities used to interpret the presented drawable frame.
    pub model: zipzi_core::state::DocumentState,
    pub snapshot: Arc<MotionSnapshot>,
    pub geometry: Option<Arc<AnimationCanvasGeometry>>,
}

/// Model-space controls shared by every projection of an editing frame.
#[derive(Clone)]
pub struct AnimationCanvasGeometry {
    pub(crate) model: zipzi_core::state::DocumentState,
    pub(crate) slot_placeholders: Vec<Option<String>>,
    pub(crate) slot_members: Vec<Option<usize>>,
    pub(crate) sequences: std::collections::HashMap<String, usize>,
    pub(crate) constraint_values: std::collections::HashMap<
        String,
        std::collections::BTreeMap<zipzi_core::skeleton::ConstraintChannel, f32>,
    >,
    pub(crate) skeleton: Arc<crate::picking::CanvasSkeleton>,
    pub(crate) meshes: Option<Arc<crate::CanvasScene>>,
}

impl AnimationCanvasGeometry {
    pub fn bone_world(&self, id: &str) -> Option<zipzi_core::skeleton::BoneWorld> {
        self.skeleton.worlds.get(id).copied()
    }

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
    pub(super) onion_cache: super::onion::ReferenceCache,
    pub(super) playback: Option<Box<super::viewport_playback::Session>>,
    preview: Option<MotionPreview>,
    identity: Option<AnimationIdentity>,
    motion: Option<MotionSelection>,
    source: Option<Arc<AnimationSource>>,
    editing: Option<zipzi_animation::MotionEditingPreview>,
    mesh_geometry: Option<MeshCache>,
    completed: Option<(AnimationRequest, AnimationEvaluated)>,
    physics: crate::PhysicsPreviewSettings,
    expressions: Vec<ExpressionTrigger>,
    motion_fades: bool,
    eye_blink_seed: Option<u32>,
}
// Pose evaluation and the static picking topology have different lifetimes.
// Keep exactly one previous scene, tagged at capture (not at the last seek,
// which might not have requested meshes).
struct MeshCache {
    document: DocumentId,
    topology: zipzi_core::state::ContentId,
    scene: Arc<crate::CanvasScene>,
}

impl AnimationEvaluator {
    /// Detached SDK cache accounting for profiling; preview state is unchanged.
    pub fn seek_cache_stats(&self) -> Option<zipzi_animation::SeekCacheStats> {
        self.preview.as_ref().map(MotionPreview::seek_cache_stats)
    }
    pub(super) fn object_geometry(
        &mut self,
        request: &AnimationRequest,
        scene: &SceneSnapshot,
        mut pose: zipzi_core::evaluation::EvaluatedRigPose,
    ) -> Arc<AnimationCanvasGeometry> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.animation_geometry");
        let model = request.source.document();
        let constraint_values = std::mem::take(&mut pose.constraint_values);
        let skeleton = Arc::new(crate::picking::CanvasSkeleton::from_evaluated(
            model,
            &pose,
            &scene.viewport_frame,
        ));
        let meshes = request.capture_meshes.then(|| {
            let document = request.identity.document;
            let topology = model.canvas_topology_id();
            // Motion revisions can share triangle/edge tables. CanvasScene
            // still compares each drawable's positions and builds a new
            // skeleton, visibility set and control geometry for this pose.
            let previous = self
                .mesh_geometry
                .as_ref()
                .filter(|cached| cached.document == document && cached.topology == topology);
            let meshes = Arc::new(crate::CanvasScene::from_evaluated_animation(
                model,
                &request.object_states,
                scene.clone(),
                skeleton.clone(),
                previous.map(|cached| cached.scene.as_ref()),
            ));
            self.mesh_geometry = Some(MeshCache {
                document,
                topology,
                scene: meshes.clone(),
            });
            meshes
        });
        Arc::new(AnimationCanvasGeometry {
            model: model.clone(),
            slot_placeholders: pose.slot_placeholders,
            slot_members: pose.slot_members,
            sequences: pose.sequences,
            constraint_values,
            skeleton,
            meshes,
        })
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
        let prior = self
            .completed
            .take()
            .filter(|(previous, _)| previous.same_physics_edit(request))
            .map(|(_, frame)| frame);
        let frame = self.evaluate_pose(request, progress, prior)?;
        self.completed = Some((request.clone(), frame.clone()));
        Ok(frame)
    }
    fn evaluate_pose(
        &mut self,
        request: &AnimationRequest,
        progress: impl FnMut(u32, u32) -> bool,
        prior: Option<AnimationEvaluated>,
    ) -> Result<AnimationEvaluated> {
        let id = request.identity;
        if id.preview_mode == AnimationPreviewMode::Editing && !request.physics.manual {
            let editing_model = if request.function.is_some() {
                request.source.evaluation_snapshot().document()
            } else {
                request.source.document()
            };
            if self
                .editing
                .as_ref()
                .is_none_or(|preview| !preview.matches_document(editing_model))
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
                self.editing = Some({
                    #[cfg(feature = "bench-instrumentation")]
                    let _benchmark_preview =
                        zipzi_core::benchmark::span("editor.new_motion_editing_preview");
                    zipzi_animation::MotionEditingPreview::new(editing_model)
                });
            }
            let mut progress = progress;
            if !progress(0, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            let preview = self.editing.as_mut().unwrap();
            preview.set_clip_filter(request.clip_filter.clone());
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
            if let Some(view) = &request.function {
                match view.instance.as_deref() {
                    Some(zipzi_core::function::CHARACTER_INSTANCE) => {
                        preview.sample_character_call(
                            &view.parent_values,
                            &view.path,
                            &view.inputs,
                        )?;
                    }
                    Some(motion) => {
                        let source = editing_model
                            .motion_source(motion)
                            .ok_or_else(|| anyhow::anyhow!("Missing caller {motion}"))?;
                        let time = *view
                            .parent_values
                            .get(&source.time.id)
                            .ok_or_else(|| anyhow::anyhow!("Missing caller time"))?;
                        preview.sample_occurrence(motion, time, &view.path, &view.inputs)?;
                    }
                    None => {
                        preview.sample_template(&view.definition, &view.inputs)?;
                    }
                }
            } else if let Some(expression) = &request.editing_expression {
                preview.sample_with_expression(clip, id.time, expression)?;
            } else {
                preview.sample_clip(clip, id.time)?;
            }
            let (frame, pose) = if request.capture_pose {
                let (frame, pose) = preview.evaluate_drawables_with_pose()?;
                (frame, Some(pose))
            } else {
                (preview.evaluate_drawables()?, None)
            };
            let frame = Arc::new(frame);
            // Presentation follows the local edit clock. The caller position
            // remains in motion_positions and never advances the local cursor.
            let mut snapshot = preview.snapshot().clone();
            snapshot.time = id.time;
            let snapshot = Arc::new(snapshot);
            let scene = SceneSnapshot {
                viewport_frame: request.object_states.viewport_frame(&frame),
                onion: None,
                modeling_rig_pose: None,
                runtime_frame: frame,
                textures: request.source.textures.clone(),
                model_opacity: snapshot.model_opacity,
            };
            let geometry = pose.map(|pose| self.object_geometry(request, &scene, pose));
            if !progress(1, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            self.identity = Some(id);
            self.source = Some(request.source.clone());
            self.preview = None;
            return Ok(AnimationEvaluated {
                identity: id,
                scene,
                model: request.source.document().clone(),
                snapshot,
                geometry,
            });
        }
        // Runtime/manual evaluation updates the shared source identity. Any
        // editing cache retained here would no longer have its own provenance.
        self.editing = None;
        // A numeric physics edit preserves topology. For a changed pose,
        // CanvasScene still compares each mesh before sharing its vertices.
        if prior.is_none()
            && self
                .source
                .as_ref()
                .is_none_or(|old| !old.same_document(&request.source))
        {
            self.mesh_geometry = None;
        }
        let mut append = request.physics.inputs.suffix_after(&self.physics.inputs);
        let same_recipe = self.identity.is_some_and(|previous| {
            self.preview.is_some()
                && previous.document == id.document
                && self.motion == request.motion
                && self.physics.manual == request.physics.manual
                && self.motion_fades == request.motion_fades
                && self.eye_blink_seed == request.eye_blink_seed
                && self.physics.bypass == request.physics.bypass
                && self.physics.baseline == request.physics.baseline
                && self.physics.stabilized == request.physics.stabilized
                && append.as_mut().is_some_and(|append| {
                    // Only the newly appended input timestamps can make a hot preview stale.
                    append.all(|input| {
                        self.preview
                            .as_ref()
                            .is_some_and(|preview| input.time >= preview.snapshot().time)
                    })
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
        let apply_expressions = !request.physics.manual || request.eye_blink_seed.is_some();
        if !reusable {
            let document = request.source.evaluation_snapshot().document();
            self.preview = Some(result_preview(
                document,
                request.motion.as_ref(),
                &request.expressions,
                &request.physics,
                request.motion_fades,
                request.eye_blink_seed,
            )?);
            self.motion.clone_from(&request.motion);
            self.expressions.clone_from(&request.expressions);
        } else if apply_expressions && self.expressions != request.expressions {
            self.preview
                .as_mut()
                .unwrap()
                .replace_expression_schedule_with_transitions(expression_activations(
                    &request.expressions,
                ))?;
            self.expressions.clone_from(&request.expressions);
        }
        if reusable && request.physics.manual {
            let preview = self.preview.as_mut().unwrap();
            for input in request
                .physics
                .inputs
                .suffix_after(&self.physics.inputs)
                .unwrap()
            {
                input.schedule(preview)?;
            }
        }
        self.physics = request.physics.clone();
        self.motion_fades = request.motion_fades;
        self.eye_blink_seed = request.eye_blink_seed;
        self.identity = Some(id);
        self.source = Some(request.source.clone());
        let preview = self.preview.as_mut().unwrap();
        preview.advance_to_with_progress(id.time, progress)?;
        let mut snapshot = preview.snapshot().clone();
        snapshot.physics = preview.physics_snapshot();
        let snapshot = Arc::new(snapshot);
        // Physics diagnostics can change even when the drawable pose does not.
        // Always keep the new simulation, snapshot, document and request identity.
        if let Some(mut frame) = prior
            && frame.snapshot.time == snapshot.time
            && frame.snapshot.model_opacity == snapshot.model_opacity
            && frame.snapshot.parameters == snapshot.parameters
            && frame.snapshot.part_opacities == snapshot.part_opacities
            && frame.snapshot.motion_positions == snapshot.motion_positions
        {
            frame.identity = AnimationIdentity {
                time: snapshot.time,
                ..id
            };
            frame.model = request.source.document().clone();
            frame.snapshot = snapshot;
            if let Some(geometry) = frame.geometry.take() {
                frame.geometry = Some(Arc::new(AnimationCanvasGeometry {
                    model: frame.model.clone(),
                    slot_placeholders: geometry.slot_placeholders.clone(),
                    slot_members: geometry.slot_members.clone(),
                    sequences: geometry.sequences.clone(),
                    constraint_values: geometry.constraint_values.clone(),
                    skeleton: geometry.skeleton.clone(),
                    meshes: geometry.meshes.clone(),
                }));
            }
            return Ok(frame);
        }
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let frame = Arc::new(if request.capture_pose {
            preview.evaluate_drawables_with_pose(&mut pose)?
        } else {
            preview.evaluate_drawables()?
        });
        let scene = SceneSnapshot {
            viewport_frame: request.object_states.viewport_frame(&frame),
            onion: None,
            modeling_rig_pose: None,
            runtime_frame: frame,
            textures: request.source.textures.clone(),
            model_opacity: snapshot.model_opacity,
        };
        let geometry = request
            .capture_pose
            .then(|| self.object_geometry(request, &scene, pose));
        Ok(AnimationEvaluated {
            identity: AnimationIdentity {
                time: snapshot.time,
                ..id
            },
            scene,
            model: request.source.evaluation_snapshot().document().clone(),
            snapshot,
            geometry,
        })
    }
}

/// Evidence retained only for an explicit inspection of the displayed frame.
pub struct PresentedFunctionTrace {
    pub request: u64,
    pub source: zipzi_contract::kernel::QuerySource,
    pub trace: zipzi_animation::FunctionTrace,
}

impl Editor {
    pub fn presented_function_trace(&self, object: &str) -> Result<PresentedFunctionTrace> {
        ensure!(
            self.edit_target() == crate::EditTarget::Result,
            "Select result preview"
        );
        let (request, recipe, shown) = self
            .presented_recipe()
            .ok_or_else(|| anyhow::anyhow!("Presented inputs unavailable"))?;
        let frozen = recipe
            .source
            .candidate
            .as_ref()
            .unwrap_or(&recipe.source.snapshot);
        let mut preview = result_preview(
            frozen.snapshot.document(),
            recipe.motion.as_ref(),
            &recipe.expressions,
            &recipe.physics,
            recipe.motion_fades,
            recipe.eye_blink_seed,
        )?;
        preview.bind_source(frozen.source);
        let trace = preview.seek_with_trace(shown.time, object, |_, _| true)?;
        let mut replay = preview.snapshot().clone();
        replay.physics = preview.physics_snapshot();
        ensure!(
            &replay == shown,
            "Live inputs for the presented sample are no longer available"
        );
        Ok(PresentedFunctionTrace {
            request,
            source: frozen.source,
            trace,
        })
    }
}
