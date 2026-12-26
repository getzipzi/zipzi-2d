//! Frame identities, monotonic request sequencing and result acceptance.
use super::*;

/// A barrier invalidates outstanding requests without reusing a sequence number.
#[derive(Default)]
pub(crate) struct AnimationFramePipeline {
    pub(crate) source: Option<Arc<AnimationSource>>,
    requested: Option<AnimationIdentity>,
    // Retain only the last accepted recipe and distinct in-flight recipes.
    // A scrub across one immutable source shares its expression and input schedule.
    recipes: std::collections::VecDeque<(u64, u64, Arc<AnimationRequest>)>,
    displayed: Option<(u64, Arc<AnimationRequest>, Arc<MotionSnapshot>)>,
    floor: u64,
    shown: u64,
    target_dirty: bool,
    // Gesture serial and first request for its current value. Earlier values
    // may still produce useful images, but their errors are obsolete.
    physics_edit: Option<(u64, u64)>,
}
impl AnimationFramePipeline {
    pub(super) fn latest(&self) -> Option<AnimationIdentity> {
        self.requested
    }
    pub(super) fn acceptance_floor(&self) -> u64 {
        self.floor
    }
    pub(super) fn record(&mut self, request: &AnimationRequest) {
        let identity = request.identity;
        if identity.preview_mode == AnimationPreviewMode::Result {
            if let Some((_, last, old)) = self.recipes.back_mut()
                && *last + 1 == identity.request
                && Arc::ptr_eq(&old.source, &request.source)
                && old.motion == request.motion
                && old.expressions == request.expressions
                && old.physics == request.physics
                && old.motion_fades == request.motion_fades
                && old.eye_blink_seed == request.eye_blink_seed
            {
                *last = identity.request;
            } else {
                self.recipes.push_back((
                    identity.request,
                    identity.request,
                    Arc::new(request.clone()),
                ));
                // Superseded asynchronous requests can be dropped by the renderer.
                if self.recipes.len() > 3 {
                    self.recipes.pop_front();
                }
            }
        }
        self.requested = Some(identity);
        self.target_dirty = false;
    }
    pub(super) fn target_dirty(&self) -> bool {
        self.target_dirty
    }
    pub(super) fn mark_target_dirty(&mut self) {
        self.target_dirty = true;
    }

    pub(super) fn next(&self) -> u64 {
        self.floor.max(
            self.requested
                .map_or(self.shown + 1, |previous| previous.request + 1),
        )
    }
    pub(super) fn barrier(&mut self) {
        self.floor = self.next();
        self.requested = None;
        self.physics_edit = None;
    }
    fn accepts(&self, request: u64) -> bool {
        request >= self.floor
            && request > self.shown
            && self
                .requested
                .is_some_and(|latest| request <= latest.request)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationIdentity {
    pub document: DocumentId,
    pub workspace: LayoutTemplate,
    pub workspace_revision: u64,
    pub model_generation: u64,
    pub preview_generation: u64,
    pub request: u64,
    pub acceptance_floor: u64,
    pub time: f32,
    pub preview_mode: AnimationPreviewMode,
    pub candidate: Option<TimelineCandidateIdentity>,
    pub range_progress: Option<AnimationRangeProgress>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FunctionPreview {
    pub definition: String,
    pub instance: Option<String>,
    pub parent_values: zipzi_core::function::Arguments,
    pub path: Vec<String>,
    pub inputs: zipzi_core::function::Arguments,
}

#[derive(Clone)]
pub struct AnimationRequest {
    pub onion: Option<Arc<crate::OnionPlan>>,
    pub clip_filter: Option<Arc<zipzi_animation::ClipFilter>>,
    pub function: Option<FunctionPreview>,
    pub editing_expression: Option<String>,
    pub capture_pose: bool,
    pub capture_meshes: bool,
    pub physics: crate::PhysicsPreviewSettings,
    pub motion_fades: bool,
    pub eye_blink_seed: Option<u32>,
    pub identity: AnimationIdentity,
    pub source: Arc<AnimationSource>,
    /// Viewport state can change independently of the cached evaluation source.
    pub object_states: Arc<crate::ObjectStateIndex>,
    pub motion: Option<MotionSelection>,
    /// Complete ordered schedule, including future events after a backward seek.
    pub expressions: Vec<ExpressionTrigger>,
}
impl AnimationRequest {
    pub(super) fn same_pose(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source) && self.same_recipe(other)
    }

    pub(super) fn same_physics_edit(&self, other: &Self) -> bool {
        self.source.physics_edit.is_some()
            && self.source.physics_edit == other.source.physics_edit
            && self.identity.acceptance_floor == other.identity.acceptance_floor
            && self.identity.preview_mode == AnimationPreviewMode::Result
            && self.eye_blink_seed.is_none()
            && self.identity.candidate.is_none()
            && self.source.candidate.is_none()
            && other.source.candidate.is_none()
            && Arc::ptr_eq(&self.source.textures, &other.source.textures)
            && self.same_recipe(other)
            // Skeletal constraints also depend on solver state outside the snapshot.
            && self.source.document().rig().is_none_or(|rig| !rig.constraints.iter()
                .any(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_))))
    }

    fn same_recipe(&self, other: &Self) -> bool {
        // Navigation and acceptance barriers change frame provenance, not pose.
        // Compare the full recipe as well: detached callers may replace it
        // without going through the editor's preview-generation bookkeeping.
        AnimationIdentity {
            request: other.identity.request,
            acceptance_floor: other.identity.acceptance_floor,
            range_progress: other.identity.range_progress,
            ..self.identity
        } == other.identity
            && Arc::ptr_eq(&self.object_states, &other.object_states)
            && self.capture_pose == other.capture_pose
            && self.capture_meshes == other.capture_meshes
            && self.motion == other.motion
            && self.clip_filter.as_ref().map(|f| f.selection())
                == other.clip_filter.as_ref().map(|f| f.selection())
            && self.function == other.function
            && self.editing_expression == other.editing_expression
            && self.expressions == other.expressions
            && self.physics == other.physics
            && self.motion_fades == other.motion_fades
            && self.eye_blink_seed == other.eye_blink_seed
    }
}

impl AnimationSession {
    /// A numeric inspector edit is producing successive physics previews.
    pub fn previewing_physics_property(&self) -> bool {
        self.frames.physics_edit.is_some()
    }

    pub(crate) fn physics_property_changed(&mut self, serial: u64) {
        if self
            .frames
            .physics_edit
            .is_some_and(|(edit, _)| edit == serial)
        {
            // Keep in-flight samples from this drag eligible, as for timeline
            // edits. Rebuild the source even when the playhead has not moved.
            self.frames.source = None;
            self.physics_input_changed();
        } else {
            self.property_preview_changed();
        }
        self.frames.physics_edit = Some((serial, self.frames.next()));
    }

    fn current_edit_value(&self, id: AnimationIdentity) -> bool {
        self.candidate == id.candidate
            && self
                .frames
                .physics_edit
                .is_none_or(|(_, first)| id.request >= first)
    }

    pub(super) fn accepts_content(&self, id: AnimationIdentity) -> bool {
        id.model_generation == self.model_generation
            && (id.candidate == self.candidate
                || id
                    .candidate
                    .zip(self.candidate)
                    .is_some_and(|(frame, current)| {
                        frame.edit == current.edit && frame.revision <= current.revision
                    }))
            && id.preview_mode == self.preview_mode
            && id.preview_generation == self.preview_generation
            && match (id.range_progress, &self.range_playback) {
                (Some(progress), Some(run)) => {
                    run.shown.is_none_or(|shown| progress >= shown)
                        && progress <= run.progress
                        && id.request >= self.frames.shown
                }
                (None, None) => true,
                _ => false,
            }
            && id.request >= self.frames.floor
            && self
                .frames
                .latest()
                .is_some_and(|latest| id.request <= latest.request)
    }
    pub(super) fn accepts(&self, id: AnimationIdentity) -> bool {
        self.accepts_content(id)
            && self.frames.accepts(id.request)
            && (id.range_progress.is_some()
                || self.playing
                || self.scrubbing
                || self
                    .presented
                    .as_ref()
                    .is_none_or(|shown| id.time >= shown.time))
    }
}

impl Editor {
    fn animation_owner_matches(&self, identity: AnimationIdentity) -> bool {
        identity.workspace == self.workspace()
            && self.workspace_revision() == identity.workspace_revision
            && self.active_id() == Some(identity.document)
    }

    fn animation_binding_matches(
        &self,
        binding: crate::ViewportBinding,
        content: AnimationIdentity,
    ) -> bool {
        binding.kind == crate::ViewportKind::Animation
            && binding.document == content.document
            && self.viewport_binding_valid(binding)
    }

    /// The visible frame remains the source of read-only fields while a seek is pending.
    pub fn presented_motion_sample(&self) -> Option<(u64, &MotionSnapshot)> {
        if let Some(viewport) = self
            .primary_viewport_id()
            .and_then(|id| self.viewport_presentation(id))
            && let (Some(identity), Some(snapshot)) =
                (viewport.animation, viewport.animation_snapshot.as_deref())
            && self.viewport_binding_valid(identity.binding)
        {
            return Some((identity.content.request, snapshot));
        }
        let animation = self.animation()?;
        Some((animation.frames.shown, animation.presented.as_deref()?))
    }

    /// Keep the last presented image visible while a new recipe is evaluated.
    /// Incoming CPU/GPU results must still pass `accepts_animation` / `present_animation`.
    pub fn can_display_animation_image(&self, identity: AnimationIdentity) -> bool {
        self.animation_owner_matches(identity)
            && self.viewport_context() == Some(crate::EditingContext::Animation)
            && self.animation().is_some_and(|a| {
                a.model_generation == identity.model_generation
                    && a.frames.shown != 0
                    && a.frames.shown == identity.request
            })
    }
    pub fn accepts_animation(&self, identity: AnimationIdentity) -> bool {
        self.animation_owner_matches(identity)
            && !self.is_busy()
            && !self.exiting()
            && self
                .animation()
                .is_some_and(|animation| animation.accepts(identity))
    }
    pub fn present_animation(
        &mut self,
        identity: AnimationIdentity,
        snapshot: Arc<MotionSnapshot>,
    ) -> bool {
        if !self.accepts_animation(identity) {
            return false;
        }
        self.adopt_animation_content(identity, snapshot);
        true
    }
    fn adopt_animation_content(
        &mut self,
        identity: AnimationIdentity,
        snapshot: Arc<MotionSnapshot>,
    ) {
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.frames.shown = identity.request;
        animation.frames.displayed = animation
            .frames
            .recipes
            .iter()
            .find(|(first, last, _)| (*first..=*last).contains(&identity.request))
            .map(|(_, _, recipe)| (identity.request, recipe.clone(), snapshot.clone()));
        if animation.preview_mode == AnimationPreviewMode::Result
            && !animation.physics_preview.manual
        {
            animation.result_position = animation
                .motion
                .as_ref()
                .and_then(|motion| {
                    snapshot
                        .motion_positions
                        .iter()
                        .find(|position| position.motion_id == motion.clip_id)
                })
                .cloned();
        }
        if let Some(progress) = identity.range_progress {
            animation.edit_time = progress.local;
            let run = animation.range_playback.as_mut().unwrap();
            if animation.preview_mode == AnimationPreviewMode::Result {
                animation.range_events = run.present(progress);
            } else {
                run.shown = Some(progress);
            }
        } else if (animation.playing || !animation.head_located)
            && !animation.physics_preview.manual
        {
            animation.edit_time = animation
                .motion
                .as_ref()
                .and_then(|motion| {
                    snapshot
                        .motion_positions
                        .iter()
                        .find(|position| position.motion_id == motion.clip_id)
                })
                .map_or(snapshot.time, |position| position.local_time);
        }
        animation.presented = Some(snapshot);
    }
    pub fn fail_animation(&mut self, identity: AnimationIdentity, error: AnimationFailure) {
        // Intermediate successful frames are useful, but an obsolete candidate's
        // failure must not poison a newer, potentially valid target.
        if self.accepts_animation(identity)
            && self
                .animation()
                .is_some_and(|a| a.current_edit_value(identity))
        {
            if identity.range_progress.is_some() {
                self.pause_animation();
            }
            let animation = &mut self.active_session_mut().unwrap().animation.playback;
            animation.playing = false;
            animation.error = Some(error);
        }
    }
}

impl Editor {
    /// Content may have been presented by another viewport already. Its recipe
    /// and candidate epoch still have to be valid for a new projection.
    pub fn animation_content_valid(&self, identity: AnimationIdentity) -> bool {
        self.animation_owner_matches(identity)
            && !self.is_busy()
            && !self.exiting()
            && self
                .animation()
                .is_some_and(|animation| animation.accepts_content(identity))
    }
    pub fn animation_viewport_request(
        &mut self,
        binding: crate::ViewportBinding,
        content: AnimationIdentity,
    ) -> Option<(crate::AnimationViewportIdentity, crate::ViewportTransform)> {
        if !self.animation_binding_matches(binding, content)
            || !self.animation_content_valid(content)
        {
            return None;
        }
        let metrics = self.viewport_metrics(binding.viewport)?;
        let session = self.active_session_mut()?;
        session.fit_default_view(binding.viewport, metrics).ok()?;
        let state = session.view_state(binding.viewport);
        let transform = crate::ViewportTransform::new(metrics, state.view)?;
        let presentation = self.viewport_presentation_mut(binding.viewport)?;
        if presentation.requested_animation == Some((content, state.revision)) {
            return None;
        }
        presentation.requested_animation = Some((content, state.revision));
        let identity = crate::AnimationViewportIdentity {
            binding,
            content,
            viewport_revision: state.revision,
            metrics,
            request: presentation.next(),
        };
        Some((identity, transform))
    }
    pub fn present_animation_viewport(
        &mut self,
        identity: crate::AnimationViewportIdentity,
        snapshot: Arc<MotionSnapshot>,
    ) -> bool {
        self.present_animation_canvas(identity, snapshot, None)
    }

    pub fn present_animation_canvas(
        &mut self,
        identity: crate::AnimationViewportIdentity,
        snapshot: Arc<MotionSnapshot>,
        geometry: Option<(
            Arc<super::AnimationCanvasGeometry>,
            crate::ViewportTransform,
        )>,
    ) -> bool {
        let binding = identity.binding;
        if !self.animation_binding_matches(binding, identity.content)
            || !self.animation_content_valid(identity.content)
            || self.viewport_metrics(binding.viewport) != Some(identity.metrics)
            || self
                .viewport_state(binding.document, binding.viewport)
                .is_none_or(|state| identity.viewport_revision > state.revision)
        {
            return false;
        }
        let presentation = self.viewport_presentation(binding.viewport).unwrap();
        if identity.request < presentation.floor
            || identity.request > presentation.sequence
            || presentation.animation.is_some_and(|shown| {
                shown.request >= identity.request
                    || shown.content.request > identity.content.request
            })
        {
            return false;
        }
        let presentation = self.viewport_presentation_mut(binding.viewport).unwrap();
        presentation.animation = Some(identity);
        presentation.animation_snapshot = Some(snapshot.clone());
        presentation.animation_geometry = geometry;
        // Inspectors follow the newest presented content, while each viewport
        // can continue consuming its own intermediate frame without starvation.
        if self
            .animation()
            .is_some_and(|animation| identity.content.request > animation.frames.shown)
        {
            self.adopt_animation_content(identity.content, snapshot);
        }
        true
    }
    /// Retain this viewport's last presented image across recipe and document
    /// edits until its replacement is ready. Incoming frames still require
    /// current content provenance in `present_animation_viewport`.
    pub fn can_display_animation_viewport(
        &self,
        identity: crate::AnimationViewportIdentity,
    ) -> bool {
        self.viewport_binding_valid(identity.binding)
            && self
                .viewport_presentation(identity.binding.viewport)
                .is_some_and(|state| state.animation == Some(identity))
    }
    pub fn accepts_animation_viewport_error(
        &self,
        identity: crate::AnimationViewportIdentity,
    ) -> bool {
        self.animation_binding_matches(identity.binding, identity.content)
            && self.animation_content_valid(identity.content)
            && self
                .animation()
                .is_some_and(|animation| animation.current_edit_value(identity.content))
            && self
                .viewport_presentation(identity.binding.viewport)
                .is_some_and(|state| {
                    state.sequence == identity.request
                        && state.requested_animation
                            == Some((identity.content, identity.viewport_revision))
                })
    }
}

impl Editor {
    /// Match the actual presentation, even while another request is pending.
    pub(crate) fn presented_recipe(&self) -> Option<(u64, &AnimationRequest, &MotionSnapshot)> {
        let (id, recipe, frame) = self.animation()?.frames.displayed.as_ref()?;
        if let Some((shown, snapshot)) = self.presented_motion_sample() {
            if shown != *id || snapshot != frame.as_ref() {
                return None;
            }
        }
        Some((*id, recipe, frame))
    }
}
