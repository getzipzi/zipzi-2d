//! One core lifecycle for UI captures and direct canvas input.
use crate::{CanvasInput, Editor, InteractionHint, ViewportBinding, ViewportKind};
use anyhow::{Result, ensure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportInteractionKind {
    Navigation,
    CreateBone,
    Modeling,
    AnimationSelection,
    AnimationWeights,
    Pose,
    CursorPreview,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportInteractionToken {
    pub binding: ViewportBinding,
    pub kind: ViewportInteractionKind,
    serial: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ViewportInputUpdate {
    pub model_changed: bool,
    pub capture: Option<ViewportInteractionToken>,
}

impl Editor {
    /// A native double click enters topology editing without forwarding its second press.
    pub fn try_enter_mesh_edit_at(
        &mut self,
        binding: ViewportBinding,
        point: crate::ViewportPoint,
    ) -> Result<bool> {
        if binding.kind != ViewportKind::Modeling
            || self.edit_target() != crate::EditTarget::Setup
            || self.editing_context() != Some(crate::EditingContext::Modeling)
            || self.active_tool() != crate::ToolId::Select
            || self.manual_active()
            || self.bone_chain_active_for(binding)
        {
            return Ok(false);
        }
        self.sync_runtime()?;
        self.validate_modeling_binding(binding)?;
        self.validate_modeling_press(binding)?;
        let frame = self.displayed_modeling_frame(binding).unwrap().clone();
        let session = self.active_session().unwrap();
        let tools = &session.modeling.tools;
        let object = match tools.canvas_hit(&session.document, &frame, point) {
            Some(crate::HitTarget::DeformerHandle(..)) => return Ok(false),
            Some(hit) if hit.object().kind == crate::ObjectKind::Mesh => hit.object().clone(),
            _ => return Ok(false),
        };
        self.cancel_gesture();
        let session = self.active_session_mut().unwrap();
        session.document.manual_mesh_target_for(&object)?;
        let selection = &session.document.context().selections;
        if !selection.contains(&object)
            || selection.iter().any(|o| o.kind != crate::ObjectKind::Mesh)
        {
            session.document.select_object(object.clone())?;
        }
        self.enter_manual_mesh_in_viewport(binding.document, Some(binding.viewport))?;
        // Retain a multi-mesh selection, making the clicked mesh current.
        let session = self.active_session_mut().unwrap();
        session
            .modeling
            .tools
            .activate_manual_target(&mut session.document, &frame, point);
        Ok(true)
    }

    pub fn canvas_idle_hints(&self) -> &'static [InteractionHint] {
        if self.editing_context() == Some(crate::EditingContext::Animation) {
            return self.active_tool().idle_hints();
        }
        self.active_session()
            .map_or(&[], |s| s.modeling.tools.idle_hints())
    }
    pub(crate) fn acquire_viewport_interaction(
        &mut self,
        binding: ViewportBinding,
        kind: ViewportInteractionKind,
    ) -> Result<ViewportInteractionToken> {
        ensure!(
            self.viewport_binding_valid(binding),
            "Viewport binding changed"
        );
        if let Some(previous) = self.viewport_interaction {
            self.cancel_viewport_interaction(previous);
        }
        self.next_viewport_interaction += 1;
        let token = ViewportInteractionToken {
            binding,
            kind,
            serial: self.next_viewport_interaction,
        };
        self.viewport_interaction = Some(token);
        Ok(token)
    }
    pub fn viewport_interaction_valid(&self, token: ViewportInteractionToken) -> bool {
        self.viewport_interaction == Some(token)
            && self.viewport_binding_valid(token.binding)
            && match token.kind {
                ViewportInteractionKind::Navigation => true,
                ViewportInteractionKind::CreateBone => self.bone_chain_active_for(token.binding),
                ViewportInteractionKind::Modeling => self.gesture_active_for(token.binding),
                ViewportInteractionKind::AnimationSelection => self.animation_selection.is_some(),
                ViewportInteractionKind::AnimationWeights => {
                    self.active_session().is_some_and(|s| {
                        s.animation.tools.active == crate::ToolId::BoneWeights
                            && s.animation
                                .weight_frame
                                .as_ref()
                                .is_some_and(|f| f.version.binding == token.binding)
                    })
                }
                ViewportInteractionKind::Pose => self.pose_interaction_valid(token),
                ViewportInteractionKind::CursorPreview => self.cursor_physics_active(),
            }
    }
    pub fn cancel_viewport_interaction(&mut self, token: ViewportInteractionToken) -> bool {
        if self.viewport_interaction != Some(token) {
            return false;
        }
        self.viewport_interaction = None;
        if token.kind == ViewportInteractionKind::AnimationWeights {
            self.release_animation_weights(token.binding);
        }
        if token.kind == ViewportInteractionKind::AnimationSelection {
            self.animation_selection = None;
        }
        if token.kind == ViewportInteractionKind::CreateBone {
            self.cancel_bone_stroke();
        }
        if token.kind == ViewportInteractionKind::Pose {
            self.cancel_pose_drag(token);
        }
        if token.kind == ViewportInteractionKind::CursorPreview {
            self.release_cursor_preview(token.binding.document);
        }
        if token.kind == ViewportInteractionKind::Modeling
            && self.active_id() == Some(token.binding.document)
            && self.gesture_active()
        {
            self.cancel_gesture();
        }
        true
    }
    pub fn current_viewport_interaction(&self) -> Option<ViewportInteractionToken> {
        self.viewport_interaction
            .filter(|token| self.viewport_interaction_valid(*token))
    }
    pub fn viewport_interaction_hints(
        &self,
        token: ViewportInteractionToken,
    ) -> &'static [InteractionHint] {
        if !self.viewport_interaction_valid(token) {
            return &[];
        }
        match token.kind {
            ViewportInteractionKind::Navigation => crate::tools::navigation_hints(),
            ViewportInteractionKind::AnimationSelection => self.active_tool().selection_hints(),
            ViewportInteractionKind::AnimationWeights => self
                .active_session()
                .map_or(&[], |s| s.animation.tools.interaction_hints()),
            ViewportInteractionKind::CreateBone
            | ViewportInteractionKind::CursorPreview
            | ViewportInteractionKind::Pose => &[],
            ViewportInteractionKind::Modeling => self
                .active_session()
                .map_or(&[], |s| s.modeling.tools.interaction_hints()),
        }
    }
    pub fn begin_viewport_navigation(
        &mut self,
        binding: ViewportBinding,
    ) -> Result<ViewportInteractionToken> {
        // A new pointer capture would cancel the pose draft, even in a peer viewport.
        ensure!(
            self.pose_drag.is_none(),
            "Finish the pose gesture before starting a pan"
        );
        self.acquire_viewport_interaction(binding, ViewportInteractionKind::Navigation)
    }

    /// Validate the displayed pixels before replacing the previous owner.
    pub fn begin_canvas_gesture(
        &mut self,
        binding: ViewportBinding,
        point: crate::ViewportPoint,
        shift: bool,
        alt: bool,
        primary: bool,
    ) -> Result<ViewportInputUpdate> {
        self.begin_canvas_input(
            binding,
            CanvasInput::Down {
                point,
                shift,
                alt,
                primary,
            },
        )
    }

    pub fn begin_brush_size_gesture(
        &mut self,
        binding: ViewportBinding,
        point: crate::ViewportPoint,
    ) -> Result<ViewportInputUpdate> {
        ensure!(
            matches!(
                self.active_tool(),
                crate::ToolId::BrushSelect | crate::ToolId::Glue | crate::ToolId::BoneWeights
            ) && !self.manual_active(),
            "Brush tool is not active"
        );
        self.begin_canvas_input(binding, CanvasInput::BrushResizeDown { point })
    }

    fn begin_canvas_input(
        &mut self,
        binding: ViewportBinding,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        self.sync_runtime()?;
        ensure!(
            !self.bone_nudge_active(),
            "Release the arrow key before dragging"
        );
        if binding.kind == ViewportKind::Animation
            && self.active_tool() == crate::ToolId::BoneWeights
        {
            return self.begin_animation_weights(binding, input);
        }
        if binding.kind == ViewportKind::Animation
            && let CanvasInput::BrushResizeDown { point } = input
        {
            ensure!(
                point.x.is_finite()
                    && point.y.is_finite()
                    && !self.cursor_physics_active()
                    && self.active_tool() == crate::ToolId::BrushSelect,
                "Brush resize unavailable"
            );
            let id = self
                .viewport_presentation(binding.viewport)
                .and_then(|p| p.animation)
                .filter(|id| id.binding == binding && self.animation_object_frame(*id).is_some())
                .ok_or_else(|| anyhow::anyhow!("Wait for the current animation frame"))?;
            return self.begin_animation_selection(id, point, None, false, false, true);
        }
        if let CanvasInput::Down {
            point,
            shift,
            alt,
            primary,
        } = input
        {
            ensure!(
                point.x.is_finite() && point.y.is_finite(),
                "Invalid pointer position"
            );
            if binding.kind == ViewportKind::Animation {
                let identity = self
                    .viewport_presentation(binding.viewport)
                    .and_then(|view| view.animation)
                    .filter(|id| id.binding == binding)
                    .ok_or_else(|| anyhow::anyhow!("Wait for the current animation frame"))?;
                let frame = self
                    .animation_object_frame(identity)
                    .ok_or_else(|| anyhow::anyhow!("Wait for the current animation frame"))?;
                ensure!(
                    !self.cursor_physics_active(),
                    "Finish cursor preview before selecting"
                );
                if self.active_tool() == crate::ToolId::BrushSelect {
                    return self
                        .begin_animation_selection(identity, point, None, shift, alt, false);
                }
                if !primary
                    && !alt
                    && self.bone_transform(binding).is_some()
                    && let Some(update) = self.begin_transform_press(&frame, point, shift)?
                {
                    return Ok(update);
                }
                use super::objects::AnimationPick;
                // Modifiers and Lasso pick through bone gizmos, but still hit vertices.
                let pose_handles =
                    !shift && !alt && !primary && self.active_tool() == crate::ToolId::Select;
                let hit = match self.animation_pick(&frame, point, pose_handles) {
                    Some(AnimationPick::Vertex(vertex)) => {
                        return self.begin_animation_vertex(&frame, point, &vertex, shift, alt);
                    }
                    Some(AnimationPick::Bone(bone, handle))
                        if self.animation_pose_edit_available() =>
                    {
                        return self.begin_animation_bone(&frame, point, bone, handle);
                    }
                    pick => pick.map(|hit| hit.object().clone()),
                };
                return self.begin_animation_selection(identity, point, hit, shift, alt, false);
            }
        }
        self.validate_modeling_binding(binding)?;
        self.validate_modeling_press(binding)?;
        if self.edit_target() != crate::EditTarget::Setup {
            ensure!(
                !matches!(
                    self.active_tool(),
                    crate::ToolId::BoneWeights | crate::ToolId::Glue
                ) && !self.bone_chain_active_for(binding),
                "Enter Setup before using this tool"
            );
        }
        if let CanvasInput::Down {
            point,
            shift,
            primary,
            alt,
        } = input
            && self.bone_chain_active_for(binding)
        {
            return self.begin_bone_stroke(binding, point, shift, primary, alt);
        }
        if let CanvasInput::Down {
            point,
            shift,
            alt: false,
            primary: false,
        } = input
            && self.bone_transform(binding).is_some()
        {
            let frame = self.displayed_modeling_frame(binding).unwrap().clone();
            if let Some(update) = self.begin_transform_press(&frame, point, shift)? {
                return Ok(update);
            }
        }
        if let CanvasInput::Down {
            point,
            shift: false,
            alt: false,
            primary,
        } = input
            && (!primary || self.edit_target() == crate::EditTarget::Setup)
            && let Some(update) = self.begin_modeling_pose(binding, point, primary)?
        {
            return Ok(update);
        }
        let token =
            self.acquire_viewport_interaction(binding, ViewportInteractionKind::Modeling)?;
        self.process_canvas_gesture(token, input)
    }

    /// Continue the captured gesture. A new press must acquire a new owner through begin.
    pub fn update_canvas_gesture(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        if token.kind == ViewportInteractionKind::CreateBone {
            return self.update_bone_stroke(token, input, None);
        }
        if token.kind == ViewportInteractionKind::AnimationSelection {
            return self.update_animation_selection(token, input);
        }
        if token.kind == ViewportInteractionKind::AnimationWeights {
            self.validate_canvas_gesture_update(token, input)?;
            return self.update_animation_weights(token, input);
        }
        if token.kind == ViewportInteractionKind::Pose {
            self.sync_runtime()?;
            return self.update_pose_gesture(token, input);
        }
        self.validate_canvas_gesture_update(token, input)?;
        self.process_canvas_gesture(token, input)
    }

    /// Native pointer events carry authoritative keyboard state. Update it and
    /// evaluate the new pointer position together, producing one preview.
    pub fn update_canvas_gesture_with_modifiers(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
        shift: bool,
        alt: bool,
    ) -> Result<ViewportInputUpdate> {
        if token.kind == ViewportInteractionKind::CreateBone {
            return self.update_bone_stroke(token, input, Some((shift, alt)));
        }
        if token.kind == ViewportInteractionKind::Pose {
            self.pose_shift(token, shift);
        }
        if matches!(
            token.kind,
            ViewportInteractionKind::AnimationSelection | ViewportInteractionKind::Pose
        ) {
            return self.update_canvas_gesture(token, input);
        }
        self.validate_canvas_gesture_update(token, input)?;
        ensure!(
            matches!(input, CanvasInput::Move { .. } | CanvasInput::Up { .. }),
            "Pointer modifier updates require a move or release"
        );
        if token.kind == ViewportInteractionKind::AnimationWeights {
            self.active_session_mut()
                .unwrap()
                .animation
                .tools
                .set_gesture_modifiers(shift, alt);
            return self.update_animation_weights(token, input);
        }
        self.active_session_mut()
            .unwrap()
            .modeling
            .tools
            .set_gesture_modifiers(shift, alt);
        self.process_canvas_gesture(token, input)
    }

    fn validate_canvas_gesture_update(
        &self,
        token: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<()> {
        ensure!(
            self.viewport_interaction_valid(token)
                && matches!(
                    token.kind,
                    ViewportInteractionKind::Modeling | ViewportInteractionKind::AnimationWeights
                ),
            "Interaction owner changed"
        );
        ensure!(
            !matches!(
                input,
                CanvasInput::Down { .. } | CanvasInput::BrushResizeDown { .. }
            ),
            "Begin a new canvas gesture for a pointer press"
        );
        Ok(())
    }

    /// Uncaptured hover never cancels a gesture, including one owned by a peer viewport.
    pub fn hover_canvas(
        &mut self,
        binding: ViewportBinding,
        point: Option<crate::ViewportPoint>,
    ) -> Result<()> {
        if binding.kind == ViewportKind::Animation
            && self.active_tool() == crate::ToolId::BoneWeights
        {
            return self.hover_animation_weights(
                binding,
                point.map_or(CanvasInput::Leave, |point| CanvasInput::Move {
                    point,
                    left_down: false,
                }),
            );
        }
        self.validate_modeling_binding(binding)?;
        if self.viewport_interaction_active() {
            return Ok(());
        }
        if self.bone_chain_active_for(binding) {
            self.hover_bone_chain(binding, point);
            return Ok(());
        }
        let input = point.map_or(CanvasInput::Leave, |point| CanvasInput::Move {
            point,
            left_down: false,
        });
        self.modeling_input(binding, input).map(|_| ())
    }

    /// Refresh idle modifier feedback without acquiring pointer ownership.
    pub fn update_canvas_modifiers(
        &mut self,
        binding: ViewportBinding,
        shift: bool,
        alt: bool,
        primary: bool,
    ) -> Result<()> {
        if binding.kind == ViewportKind::Animation
            && self.active_tool() == crate::ToolId::BoneWeights
        {
            return self
                .hover_animation_weights(binding, CanvasInput::ModifiersChanged { shift, alt });
        }
        self.validate_modeling_binding(binding)?;
        self.sync_bone_pick_modifier(primary);
        if self.viewport_interaction_active() {
            return Ok(());
        }
        if self.bone_chain_active_for(binding) {
            return Ok(());
        }
        self.modeling_input(binding, CanvasInput::ModifiersChanged { shift, alt })
            .map(|_| ())
    }

    fn process_canvas_gesture(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        let result = self.modeling_input(token.binding, input);
        if result.is_err() || !self.gesture_active_for(token.binding) {
            self.cancel_viewport_interaction(token);
        }
        result.map(|model_changed| ViewportInputUpdate {
            model_changed,
            capture: self
                .current_viewport_interaction()
                .filter(|current| *current == token),
        })
    }

    fn validate_modeling_binding(&self, binding: ViewportBinding) -> Result<()> {
        ensure!(
            self.viewport_binding_valid(binding),
            "Viewport binding changed"
        );
        ensure!(
            binding.kind == ViewportKind::Modeling
                && self.editing_context() == Some(crate::EditingContext::Modeling),
            "Viewport does not support Modeling input"
        );
        Ok(())
    }
    pub(crate) fn validate_modeling_press(&self, binding: ViewportBinding) -> Result<()> {
        let frame = self
            .displayed_modeling_frame(binding)
            .ok_or_else(|| anyhow::anyhow!("Wait for the current model frame"))?;
        let session = self.active_session().unwrap();
        ensure!(
            frame.version.scene == session.scene_revision
                && frame.version.viewport == session.view_state(binding.viewport).revision,
            "Wait for the current model frame"
        );
        Ok(())
    }
}
