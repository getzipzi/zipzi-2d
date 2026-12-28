//! Rendering a running animation can omit authored slots when no canvas
//! consumer needs them. A queued packet pins its exact texture and mesh revision.
use super::*;
use evaluation::PlaybackClock;
use zipzi_animation::{MotionPlaybackPosition, playback::RetainedFrame};

#[derive(Clone)]
pub enum ViewportScene {
    Full(SceneSnapshot),
    Playback {
        frame: Arc<RetainedFrame>,
        textures: Arc<[SceneTexture]>,
    },
}

impl ViewportScene {
    pub fn runtime_frame(&self) -> Option<&Arc<zipzi_core::DrawableFrame>> {
        match self {
            Self::Full(scene) => Some(&scene.runtime_frame),
            Self::Playback { .. } => None,
        }
    }
}

impl AnimationRequest {
    fn is_plain_motion(&self) -> bool {
        !(self.motion.is_none()
            || self.identity.candidate.is_some()
            || self.source.candidate.is_some()
            || self.source.physics_edit.is_some()
            || self.physics.manual
            || !self.physics.baseline.is_empty()
            || self.physics.inputs.iter().next().is_some()
            || self.eye_blink_seed.is_some()
            || self.function.is_some()
            || self.clip_filter.is_some()
            || self.editing_expression.is_some()
            || !self.expressions.is_empty())
    }
}

impl Editor {
    /// The transport clock calls this only when the drawing order panel is closed.
    /// Keep canvas capture for every visible viewport if any one needs a pose.
    pub fn configure_playback_capture(&self, request: &mut AnimationRequest) {
        if !self
            .animation()
            .is_some_and(|a| a.playing && !a.is_scrubbing())
            || self.active_tool() != crate::ToolId::Select
            || !self.workspace_selection().is_empty()
            || self.viewport_interaction_active()
            || !request.is_plain_motion()
        {
            return;
        }
        let model = request.source.document();
        let bones = model.rig().is_some_and(|r| !r.bones.is_empty());
        let deformers = !model.transform_order().is_empty();
        for binding in self
            .visible_viewport_bindings()
            .into_iter()
            .filter(|b| b.kind == crate::ViewportKind::Animation)
        {
            if self.viewport_isolated(binding)
                || self.animation_pointer_present(binding)
                || (bones || deformers)
                    && self.regular_deformers_visible(binding, crate::ControlLayer::Bones)
                || deformers && self.regular_deformers_visible(binding, crate::ControlLayer::Warps)
            {
                return;
            }
        }
        request.capture_pose = false;
        request.capture_meshes = false;
    }
}

pub(super) struct Session {
    recipe: AnimationRequest,
    playback: Option<AnimationPlayback>,
}
impl Session {
    fn matches(&self, r: &AnimationRequest) -> bool {
        Arc::ptr_eq(&self.recipe.source, &r.source)
            && self.recipe.motion == r.motion
            && self.recipe.identity.preview_mode == r.identity.preview_mode
            && self.recipe.motion_fades == r.motion_fades
            && self.recipe.physics.bypass == r.physics.bypass
    }

    fn prepare(request: &AnimationRequest) -> Result<Option<AnimationPlayback>> {
        let motion = request.motion.as_ref().unwrap();
        let model = request.source.document();
        // Pose and particle inspectors require authoring diagnostics. Keep
        // those sessions on the full projection for the entire recipe.
        if model.pose().is_some()
            || (request.identity.preview_mode == AnimationPreviewMode::Result
                && model.physics().is_some())
        {
            return Ok(None);
        }
        let mut playback = request
            .source
            .prepare_playback(
                motion,
                request.identity.preview_mode,
                request.motion_fades,
                !request.physics.bypass,
            )
            .map_err(|error| {
                error.context(format!("Compile viewport motion {}", motion.clip_id))
            })?;
        match &mut playback.clock {
            PlaybackClock::Local(actor) => actor.capture_motion_fields(true),
            PlaybackClock::Scheduled(timeline) => timeline.capture_motion_fields(true),
        }
        Ok(Some(playback))
    }
}

impl AnimationPlayback {
    fn present(
        &mut self,
        request: &AnimationRequest,
        progress: impl FnMut(u32, u32) -> bool,
        inspect: bool,
    ) -> Result<(
        AnimationEvaluated<ViewportScene>,
        Option<zipzi_core::evaluation::EvaluatedRigPose>,
    )> {
        let time = request.identity.time;
        let model = request.source.document();
        let id = &request.motion.as_ref().unwrap().clip_id;
        let clip = model.motion(id).unwrap();
        if self.sampled != Some(time) {
            self.sample_with_progress(time, progress)
                .map_err(|error| error.context(format!("Sample viewport motion {id} at {time}")))?;
            self.sampled = Some(time);
        }
        let (view, position, active) = match &self.clock {
            PlaybackClock::Local(local) => (
                local.actor().frame(),
                Some(MotionPlaybackPosition {
                    motion_id: id.clone(),
                    local_time: time,
                    period: clip.duration,
                    loop_index: 0,
                    cycle_origin: 0.,
                }),
                true,
            ),
            PlaybackClock::Scheduled(timeline) => {
                let p = timeline.positions().next().map(|p| MotionPlaybackPosition {
                    motion_id: id.clone(),
                    local_time: p.sample_time(),
                    period: clip.playback_period(),
                    loop_index: p.cycle,
                    cycle_origin: p.origin as f32,
                });
                let active = timeline.active_motions().next().is_some();
                (timeline.frame(), p, active)
            }
        };
        let diagnostics = if position.is_some() {
            self.issues.clone()
        } else {
            vec![]
        };
        let mut snapshot = MotionSnapshot {
            time,
            parameters: view
                .parameters()
                .map(|(id, v)| (id.to_owned(), v))
                .collect(),
            part_opacity_channels: Default::default(),
            part_opacities: model
                .part_order()
                .iter()
                .map(|id| (id.clone(), 1.))
                .collect(),
            model_opacity: view.model_opacity(),
            motion_positions: position.into_iter().collect(),
            active_motions: active.then(|| id.clone()).into_iter().collect(),
            physics: vec![],
            mesh_offsets: Default::default(),
            scene_offsets: Default::default(),
            active_expressions: vec![],
            fired_events: match &self.clock {
                PlaybackClock::Local(_) => vec![],
                PlaybackClock::Scheduled(timeline) => timeline
                    .frame_events()
                    .map(|e| zipzi_animation::MotionEventFired {
                        motion_id: id.clone(),
                        event_id: e.event.id.clone(),
                        value: e.event.value.clone(),
                    })
                    .collect(),
            },
            diagnostics,
        };
        view.copy_motion_fields(&mut snapshot);
        let mut capture = None;
        let scene = if inspect {
            let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
            use zipzi_animation::playback::Envelope;
            let envelope = match &self.clock {
                PlaybackClock::Local(_) => Envelope::fixed(1.),
                PlaybackClock::Scheduled(timeline) => timeline
                    .layer_envelope(0)
                    .unwrap_or_else(|| Envelope::fixed(0.)),
            };
            let inspector = self
                .inspector
                .get_or_insert_with(|| Box::new(zipzi_animation::PlaybackInspector::new(model)));
            let frame = Arc::new(inspector.inspect(&snapshot, &[envelope], view, &mut pose)?);
            if request.capture_pose {
                capture = Some(pose);
            }
            ViewportScene::Full(SceneSnapshot {
                viewport_frame: request.object_states.viewport_frame(&frame),
                onion: None,
                modeling_rig_pose: None,
                runtime_frame: frame,
                textures: request.source.textures.clone(),
                model_opacity: snapshot.model_opacity,
            })
        } else {
            ViewportScene::Playback {
                frame: Arc::new(view.retain()),
                textures: request.source.textures.clone(),
            }
        };
        Ok((
            AnimationEvaluated {
                identity: request.identity,
                scene,
                model: model.clone(),
                snapshot: Arc::new(snapshot),
                geometry: None,
            },
            capture,
        ))
    }
}

impl AnimationEvaluator {
    pub fn evaluate_viewport(
        &mut self,
        request: &AnimationRequest,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<AnimationEvaluated<ViewportScene>> {
        if let Some(plan) = &request.onion {
            return self.evaluate_onion(request, plan, progress);
        }
        self.onion_cache = Default::default();
        let inspect =
            request.capture_pose || request.capture_meshes || request.object_states.hides_artwork();
        let same = self.playback.as_ref().is_some_and(|s| s.matches(request));
        if request.is_plain_motion() {
            if !progress(0, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            if !same {
                let playback = Session::prepare(request)?;
                self.playback = Some(Box::new(Session {
                    recipe: request.clone(),
                    playback,
                }));
            }
            if let Some(playback) = self.playback.as_mut().and_then(|s| s.playback.as_mut()) {
                let (mut result, capture) = playback.present(request, progress, inspect)?;
                if let (Some(pose), ViewportScene::Full(scene)) = (capture, &result.scene) {
                    result.geometry = Some(self.object_geometry(request, scene, pose));
                }
                return Ok(result);
            }
        } else {
            self.playback = None;
        }
        let full = self.evaluate(request, progress)?;
        Ok(AnimationEvaluated {
            identity: full.identity,
            scene: ViewportScene::Full(full.scene),
            model: full.model,
            snapshot: full.snapshot,
            geometry: full.geometry,
        })
    }
}
