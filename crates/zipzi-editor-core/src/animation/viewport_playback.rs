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
                    && self.regular_deformers_visible(binding, crate::ControlKind::Rotation)
                || deformers && self.regular_deformers_visible(binding, crate::ControlKind::Warp)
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
            && Arc::ptr_eq(&self.recipe.object_states, &r.object_states)
            && self.recipe.motion == r.motion
            && self.recipe.identity.preview_mode == r.identity.preview_mode
            && self.recipe.motion_fades == r.motion_fades
    }

    fn prepare(request: &AnimationRequest) -> Result<Option<AnimationPlayback>> {
        use zipzi_contract::function::{PropertyKey, Target};
        let motion = request.motion.as_ref().unwrap();
        let model = request.source.document();
        let clip = model
            .motion(&motion.clip_id)
            .ok_or_else(|| anyhow::anyhow!("Missing motion {}", motion.clip_id))?;
        // These inputs have additional inspector observations, diagnostics or
        // local offset channels. Request the complete authoring projection.
        if request.object_states.hides_artwork()
            || model.pose().is_some()
            || request.identity.preview_mode == AnimationPreviewMode::Result
                && model.physics().is_some()
            // Both authored warps and mapped child outputs write fields read
            // by the running inspector. The root applications already name
            // the final destination, even for a chain of nested calls.
            || clip.skeletal.as_ref().is_some_and(|s| !s.channels.warps.is_empty())
            || model.function_applications(&motion.clip_id).any(|app| {
                matches!(&app.target, Target::Property { key, .. }
                    if key.scene_scalar().is_some() || matches!(key,
                        PropertyKey::WarpPoints { .. } | PropertyKey::PartOpacity { .. } | PropertyKey::MeshAppearance { .. }))
            })
            || clip.tracks.iter().any(|t| {
                use zipzi_contract::document::MotionTrackTarget;
                !matches!(
                    &t.target,
                    MotionTrackTarget::Property {
                        key: PropertyKey::Parameter { .. } | PropertyKey::ModelOpacity
                    } | MotionTrackTarget::Unspecified
                        | MotionTrackTarget::Unresolved { .. }
                )
            })
        {
            return Ok(None);
        }
        request
            .source
            .playback(motion, request.identity.preview_mode, request.motion_fades)
            .map(Some)
            .map_err(|error| error.context(format!("Compile viewport motion {}", motion.clip_id)))
    }
}

impl AnimationPlayback {
    fn present(
        &mut self,
        request: &AnimationRequest,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<AnimationEvaluated<ViewportScene>> {
        let time = request.identity.time;
        let model = request.source.document();
        let id = &request.motion.as_ref().unwrap().clip_id;
        let clip = model.motion(id).unwrap();
        self.sample_with_progress(time, progress)
            .map_err(|error| error.context(format!("Sample viewport motion {id} at {time}")))?;
        let (view, position, active) = match &self.clock {
            PlaybackClock::Local(actor) => (
                actor.frame(),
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
                let active = p
                    .as_ref()
                    .is_some_and(|p| clip.looping || p.local_time < clip.duration);
                (timeline.frame(), p, active)
            }
        };
        let diagnostics = if position.is_some() {
            self.issues.clone()
        } else {
            vec![]
        };
        let snapshot = MotionSnapshot {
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
        Ok(AnimationEvaluated {
            identity: request.identity,
            scene: ViewportScene::Playback {
                frame: Arc::new(view.retain()),
                textures: request.source.textures.clone(),
            },
            model: model.clone(),
            snapshot: Arc::new(snapshot),
            geometry: None,
        })
    }
}

impl AnimationEvaluator {
    pub fn evaluate_viewport(
        &mut self,
        request: &AnimationRequest,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<AnimationEvaluated<ViewportScene>> {
        if !request.capture_pose && !request.capture_meshes && request.is_plain_motion() {
            if !progress(0, 1) {
                anyhow::bail!(zipzi_animation::AnimationError::SeekCancelled);
            }
            if self.playback.as_ref().is_none_or(|s| !s.matches(request)) {
                let playback = Session::prepare(request)?;
                self.playback = Some(Box::new(Session {
                    recipe: request.clone(),
                    playback,
                }));
            }
            if let Some(playback) = self.playback.as_mut().and_then(|s| s.playback.as_mut()) {
                return playback.present(request, progress);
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
