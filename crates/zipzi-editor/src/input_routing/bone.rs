//! A held arrow owns a single pose preview until release, cancellation or blur.
use super::*;
use zipzi_editor_core::{BoneNudge, NudgeDirection, ViewportBinding, ViewportKind};

pub(super) struct HeldBone {
    key: String,
    focus: FocusHandle,
    nudge: BoneNudge,
    _blur: Subscription,
}

impl EditorView {
    pub(super) fn route_bone_nudge(
        &mut self,
        event: &KeyDownEvent,
        facts: &policy::KeyFacts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let direction = match key {
            "left" => Some(NudgeDirection::Left),
            "right" => Some(NudgeDirection::Right),
            "up" => Some(NudgeDirection::Up),
            "down" => Some(NudgeDirection::Down),
            _ => None,
        };
        let modifiers = event.keystroke.modifiers;
        let focus = window.focused(cx);
        let step = self
            .editor
            .shortcut_preset
            .nudge_step(modifiers.shift, modifiers.alt);
        let allowed = !facts.focus.blocked
            && !facts.focus.text_focused
            && facts.focus.editor_focused
            && facts.capture.is_none()
            && !facts.prefer_character_input
            && self.constraint_draft().is_none();
        if let Some(held) = &mut self.input_router.bone {
            if !allowed || focus.as_ref() != Some(&held.focus) {
                self.end_bone_nudge(false, cx);
                return false;
            }
            if key == "escape" {
                self.end_bone_nudge(false, cx);
            } else if event.is_held && held.key == key && !modifiers.control && !modifiers.platform
            {
                let binding = held.nudge.binding();
                match held.nudge.advance(&mut self.editor, step) {
                    Ok(()) => self.refresh_bone_nudge(binding, window, cx),
                    Err(error) => {
                        self.end_bone_nudge(false, cx);
                        self.set_edit_error(error.to_string(), cx);
                    }
                }
            }
            return true;
        }
        let (Some(direction), Some(focus), Some(LocalTarget::Viewport(binding))) =
            (direction, focus, facts.focused.map(|t| t.local))
        else {
            return false;
        };
        if !allowed
            || modifiers.control
            || modifiers.platform
            || self.editor.bone_transform(binding).is_none()
        {
            return false;
        }
        if !event.is_held {
            match self.editor.begin_bone_nudge(binding, direction, step) {
                Ok(nudge) => {
                    let blur =
                        cx.on_blur(&focus, window, |view, _, cx| view.end_bone_nudge(false, cx));
                    self.input_router.bone = Some(HeldBone {
                        key: key.to_owned(),
                        focus,
                        nudge,
                        _blur: blur,
                    });
                    self.refresh_bone_nudge(binding, window, cx);
                }
                Err(error) => self.set_edit_error(error.to_string(), cx),
            }
        }
        true
    }

    fn refresh_bone_nudge(
        &mut self,
        binding: ViewportBinding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = frame_trace::current_input();
        match binding.kind {
            ViewportKind::Modeling => self.refresh_modeling_pose_preview(input, Some(window), cx),
            ViewportKind::Animation => self.refresh_motion_candidate(input, cx),
        }
    }

    pub(crate) fn release_bone_nudge(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(held) = &self.input_router.bone
            && held.key == key
        {
            let commit = window.focused(cx).as_ref() == Some(&held.focus)
                && !self.modal
                && !window.has_active_dialog(cx)
                && !window.has_active_sheet(cx);
            self.end_bone_nudge(commit, cx);
        }
    }

    pub(super) fn end_bone_nudge(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(held) = self.input_router.bone.take() else {
            return;
        };
        if commit {
            let result = held.nudge.finish(&mut self.editor);
            self.complete_edit(result, cx);
        } else {
            held.nudge.cancel(&mut self.editor);
            self.redraw(cx);
        }
    }
}
