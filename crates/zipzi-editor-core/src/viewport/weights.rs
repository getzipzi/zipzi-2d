//! Animation supplies the posed hit geometry. The shared weight tool edits the setup mesh.
use crate::*;
use anyhow::{Result, anyhow, ensure};

impl Editor {
    pub(crate) fn cancel_animation_weight_stroke(&mut self) {
        if let Some(token) = self
            .viewport_interaction
            .filter(|t| t.kind == ViewportInteractionKind::AnimationWeights)
        {
            self.cancel_viewport_interaction(token);
        }
    }

    pub(super) fn release_animation_weights(&mut self, binding: ViewportBinding) {
        if self.active_id() == Some(binding.document)
            && let Some(session) = self.active_session_mut()
            && session.animation.weight_frame.take().is_some()
            && session.animation.tools.cancel(&mut session.document)
        {
            session.animation.playback.property_preview_changed();
        }
    }

    pub(super) fn begin_animation_weights(
        &mut self,
        binding: ViewportBinding,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        self.ensure_animation_target(binding.document)?;
        ensure!(
            !self.function_editor_enabled() || self.edit_target() == EditTarget::SetupWeights,
            "Enter Setup to edit weights"
        );
        let frame = self
            .animation_selection_frame(binding)
            .ok_or_else(|| anyhow!("Wait for the current animation frame"))?;
        let playback = self.animation().unwrap();
        ensure!(
            !playback.is_scrubbing()
                && !playback.physics_preview.manual
                && self.timeline_edit().is_none()
                && !self.document().unwrap().has_pending_edit(),
            "Finish the active edit before painting setup weights"
        );
        let token =
            self.acquire_viewport_interaction(binding, ViewportInteractionKind::AnimationWeights)?;
        let animation = &mut self.active_session_mut().unwrap().animation;
        if animation.playback.playing {
            animation.playback.pause();
        }
        animation
            .tools
            .sync_weight_selection(&animation.playback.selection.selected_objects);
        animation.weight_frame = Some(frame);
        self.update_animation_weights(token, input)
    }

    pub(super) fn update_animation_weights(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        ensure!(
            self.viewport_interaction_valid(token),
            "Weight stroke ended"
        );
        let session = self.active_session_mut().unwrap();
        let frame = session.animation.weight_frame.as_ref().unwrap();
        let tools = &mut session.animation.tools;
        let was_editing = session.document.has_bone_weight_edit();
        let result = tools.input(&mut session.document, frame, input);
        let captured = result.is_ok() && tools.dragging();
        let switch = if !captured && result.is_ok() && matches!(input, CanvasInput::Up { .. }) {
            tools
                .weight_mesh(&session.document)
                .filter(|object| {
                    session
                        .animation
                        .playback
                        .selection
                        .selected_objects
                        .as_slice()
                        != std::slice::from_ref(*object)
                })
                .cloned()
        } else {
            None
        };
        if result.as_ref().is_ok_and(|changed| *changed)
            || (was_editing && !session.document.has_bone_weight_edit())
        {
            session
                .animation
                .playback
                .weight_preview_changed(was_editing && captured);
            if !captured {
                session.invalidate_scene();
                session.reconcile_animation();
            }
        }
        if !captured {
            self.viewport_interaction = None;
            self.active_session_mut().unwrap().animation.weight_frame = None;
        }
        if let Some(mesh) = switch {
            self.set_animation_workspace_selection(vec![mesh], true);
        }
        Ok(ViewportInputUpdate {
            model_changed: result?,
            capture: captured.then_some(token),
        })
    }

    pub(super) fn hover_animation_weights(
        &mut self,
        binding: ViewportBinding,
        input: CanvasInput,
    ) -> Result<()> {
        if self.viewport_interaction_active() {
            return Ok(());
        }
        let Some(frame) = self.animation_selection_frame(binding) else {
            return Ok(());
        };
        let session = self.active_session_mut().unwrap();
        session
            .animation
            .tools
            .input(&mut session.document, &frame, input)?;
        Ok(())
    }
}
