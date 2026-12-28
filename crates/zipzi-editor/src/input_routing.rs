//! Window input orchestration: collect facts, decide without mutation, then execute.
mod bone;
mod drawing;
mod facts;
mod pointer;
mod policy;
mod region;
mod target;

use crate::*;
use gpui_kit::component::WindowExt;
use policy::{KeyDecision, decide};
pub(crate) use region::{CaptureCancelKey, CapturedInput, CoreCleanup, InputRegion};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
pub(crate) use target::command_at;
pub(crate) use target::{InputTarget, LocalTarget};
use zipzi_editor_core::CommandId;

#[derive(Default)]
pub(crate) struct InputRouter {
    inside: Rc<Cell<bool>>,
    pub menu_target: Rc<Cell<Option<LocalTarget>>>,
    pub brush_size_key: Cell<Option<zipzi_editor_core::ViewportBinding>>,
    brush_size_trigger: RefCell<Option<String>>,
    bone: Option<bone::HeldBone>,
    pub(crate) draw_order: Option<drawing::HeldDrawOrder>,
}
impl InputRouter {
    pub fn deactivate(&self) {
        self.inside.set(false);
        self.menu_target.set(None);
        self.brush_size_key.set(None);
        self.brush_size_trigger.replace(None);
    }

    pub fn release_brush_size_key(&self, key: &str) {
        if self.brush_size_trigger.borrow().as_deref() == Some(key) {
            self.brush_size_key.set(None);
            self.brush_size_trigger.replace(None);
        }
    }
}

impl EditorView {
    pub(crate) fn key_listener(
        cx: &Context<Self>,
    ) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + use<> {
        let owner = cx.weak_entity();
        move |event, window, cx| {
            // Release the editor borrow before entering the focused panel.
            // Keep sampling synchronous with KeyDown for frame tracing and paired KeyUp.
            if let Ok(Some((panel, command))) =
                owner.update(cx, |view, cx| view.route_key(event, window, cx))
            {
                panel.update(cx, |panel, cx| panel.key_selection(command, window, cx));
            }
        }
    }

    fn route_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(
        Entity<crate::panels::timeline::FunctionEditor>,
        zipzi_editor_core::Command,
    )> {
        if event.keystroke.key == "escape" && self.input_router.draw_order.is_some() {
            self.end_draw_order_key(false, cx);
            cx.stop_propagation();
            return None;
        }
        if event.keystroke.key == "escape"
            && !window.has_active_dialog(cx)
            && (self.audition_active().is_some() || self.authoring.path_position.is_some())
        {
            self.stop_audition(cx);
            self.finish_path_position(false, cx);
            cx.stop_propagation();
            return None;
        }
        // Escape dismisses the query both in the header input and after
        // Enter moves focus to the results. It takes priority over canvas keys.
        if event.keystroke.key == "escape"
            && !window.has_active_dialog(cx)
            && let Some(dock) = &self.dock
            && dock.assets.read(cx).search_active(window, cx)
        {
            dock.assets
                .update(cx, |panel, cx| panel.cancel_search(window, cx));
            cx.stop_propagation();
            return None;
        }
        let snapshot = self.collect_key_facts(event, window, cx);
        if event.keystroke.key == "escape"
            && !event.keystroke.modifiers.modified()
            && !event.is_held
            && !snapshot.facts.focus.blocked
            && !snapshot.facts.focus.text_focused
            && snapshot.facts.focus.editor_focused
            && self.editor.edit_target() == zipzi_editor_core::EditTarget::SetupPreview
            && snapshot.capture.as_ref().is_none_or(|c| {
                matches!(
                    c.target,
                    LocalTarget::Panel(zipzi_editor_core::PanelKind::Parameters)
                )
            })
            && let Some(id) = self.editor.active_id()
        {
            if let Some(capture) = snapshot.capture {
                capture.cancel(self, window, cx);
            }
            let result = self.editor.enter_setup(id);
            self.complete_edit(result, cx);
            cx.stop_propagation();
            return None;
        }
        if self.route_bone_nudge(event, &snapshot.facts, window, cx) {
            cx.stop_propagation();
            return None;
        }
        if self.constraint_draft().is_some()
            && !snapshot.facts.focus.blocked
            && !snapshot.facts.focus.text_focused
            && !event.prefer_character_input
        {
            match event.keystroke.key.as_str() {
                "escape" => {
                    self.cancel_constraint(cx);
                    cx.stop_propagation();
                    return None;
                }
                "enter" if self.constraint_draft().is_some_and(|d| d.drawing_path()) => {
                    self.finish_constraint_path(window, cx);
                    cx.stop_propagation();
                    return None;
                }
                _ => {}
            }
        }
        // Canvas nudges must not consume text caret movement, tree navigation,
        // timeline stepping, modal input or an active pointer capture.
        if !snapshot.facts.focus.blocked
            && !snapshot.facts.focus.text_focused
            && snapshot.facts.focus.editor_focused
            && snapshot.capture.is_none()
            && !event.prefer_character_input
        {
            if self.editor.picking_weight_bones()
                && !event.keystroke.modifiers.modified()
                && matches!(event.keystroke.key.as_str(), "enter" | "escape")
            {
                if event.keystroke.key == "escape" {
                    let result = self.editor.execute(EditorCommand::CancelBoneBinding);
                    self.complete_edit(result, cx);
                } else {
                    self.confirm_binding(window, cx);
                }
                cx.stop_propagation();
                return None;
            }
            let target = snapshot.facts.focused.or(snapshot.facts.hovered);
            if let Some(LocalTarget::Viewport(binding)) = target.map(|t| t.local) {
                let modifiers = event.keystroke.modifiers;
                if event.keystroke.key == "space"
                    && !modifiers.modified()
                    && self.editor.picking_weight_bones()
                    && !self.editor.cursor_physics_active()
                    && !self.editor.manual_for_viewport(binding.viewport)
                {
                    self.confirm_binding(window, cx);
                    cx.stop_propagation();
                    return None;
                }
                if binding.kind == zipzi_editor_core::ViewportKind::Modeling
                    && self.editor.bone_transform(binding).is_none()
                    && !modifiers.control
                    && !modifiers.platform
                    && !self.editor.manual_for_viewport(binding.viewport)
                {
                    use zipzi_editor_core::NudgeDirection;
                    if let Some(direction) = NudgeDirection::from_key(&event.keystroke.key) {
                        let (x, y) = match direction {
                            NudgeDirection::Left => (-1., 0.),
                            NudgeDirection::Right => (1., 0.),
                            NudgeDirection::Up => (0., 1.),
                            NudgeDirection::Down => (0., -1.),
                        };
                        let step = zipzi_editor_core::ShortcutPreset::Zipzi
                            .nudge_step(modifiers.shift, modifiers.alt)
                            as f32;
                        let result = self.editor.nudge_selection(
                            binding,
                            zipzi_editor_core::ModelVector {
                                x: x * step,
                                y: y * step,
                            },
                        );
                        self.complete_edit(result, cx);
                        cx.stop_propagation();
                        return None;
                    }
                }
            }
        }
        let draw_key = drawing::priority_keystroke(&event.keystroke, window.modifiers().shift);
        let decision = decide(
            &snapshot.facts,
            &cx.global::<settings::Settings>().bindings,
            |binding| {
                let key = KeybindingKeystroke::new_with_mapper(
                    Keystroke::parse_with_os(&binding.key, cx.platform_info().os)
                        .expect("validated binding"),
                    false,
                    cx.keyboard_mapper().as_ref(),
                );
                if binding.command.draw_order_step().is_some() {
                    let shifted =
                        key.modifiers().shift || matches!(key.inner().key.as_str(), "+" | "_");
                    let bound = drawing::priority_keystroke(key.inner(), shifted);
                    draw_key.should_match(&KeybindingKeystroke::from_keystroke(bound))
                } else {
                    event.keystroke.should_match(&key)
                }
            },
        );
        if let KeyDecision::Invoke { id, .. } = &decision
            && let Some(step) = id.draw_order_step()
        {
            self.press_draw_order_key(event, step, window, cx);
            cx.stop_propagation();
            return None;
        }
        // Holding the configured unmodified brush shortcut arms brush sizing.
        if let KeyDecision::Invoke {
            id: id @ (CommandId::BrushSelectTool | CommandId::GlueTool | CommandId::BoneWeightsTool),
            target: Some(LocalTarget::Viewport(binding)),
        } = &decision
            && (binding.kind == zipzi_editor_core::ViewportKind::Modeling
                || (*id == CommandId::BrushSelectTool && !self.editor.cursor_physics_active()))
        {
            if !event.keystroke.modifiers.modified() {
                self.input_router.brush_size_key.set(Some(*binding));
                self.input_router
                    .brush_size_trigger
                    .replace(Some(event.keystroke.key.to_string()));
            }
            if matches!(
                (*id, self.editor.active_tool()),
                (
                    CommandId::BrushSelectTool,
                    zipzi_editor_core::ToolId::BrushSelect | zipzi_editor_core::ToolId::BoneWeights
                ) | (CommandId::GlueTool, zipzi_editor_core::ToolId::Glue)
                    | (
                        CommandId::BoneWeightsTool,
                        zipzi_editor_core::ToolId::BoneWeights
                    )
            ) {
                cx.stop_propagation();
                return None;
            }
        }
        if let KeyDecision::Invoke {
            id: CommandId::TimelineKeySelection,
            target,
        } = decision
        {
            cx.stop_propagation();
            let command = target::command_at(self, cx, CommandId::TimelineKeySelection, target);
            return Some((self.dock.as_ref()?.timeline.clone(), command));
        }
        self.execute_key_decision(decision, snapshot.capture, window, cx);
        None
    }

    fn execute_key_decision(
        &mut self,
        decision: KeyDecision,
        capture: Option<CapturedInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match decision {
            KeyDecision::Ignore => {}
            KeyDecision::Consume => cx.stop_propagation(),
            KeyDecision::CancelCapture => {
                capture
                    .expect("cancel decision requires a capture")
                    .cancel(self, window, cx);
                self.redraw(cx);
                cx.stop_propagation();
            }
            KeyDecision::Invoke { id, target: local } => {
                let local = if id.bone_transform().is_some() || id == CommandId::BoneKeyTransform {
                    if self.constraint_draft().is_some()
                        || capture.is_some()
                        || self.authoring.mesh_generation.is_some()
                    {
                        cx.stop_propagation();
                        return;
                    }
                    if local == Some(LocalTarget::Panel(zipzi_editor_core::PanelKind::BoneTree)) {
                        let bindings = self.editor.visible_viewport_bindings();
                        let [binding] = bindings.as_slice() else {
                            cx.stop_propagation();
                            self.set_status_message(
                                t!("editor.choose_transform_viewport").into_owned(),
                                cx,
                            );
                            return;
                        };
                        Some(LocalTarget::Viewport(*binding))
                    } else {
                        local
                    }
                } else {
                    local
                };
                let command = target::command_at(self, cx, id, local);
                // Disabled local commands still consume their key.
                cx.stop_propagation();
                self.run_invocation(command, window, cx);
            }
        }
    }
    pub(crate) fn cancel_input_captures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_draw_order_key(false, cx);
        self.end_bone_nudge(false, cx);
        // Include hidden instances during lifecycle cleanup; their core bindings
        // may already be invalid, but their local pointer state still needs release.
        let regions = self.all_input_regions(cx);
        let captures: Vec<_> = regions
            .iter()
            .filter_map(|region| region.captured(&self.editor, cx))
            .collect();
        for capture in captures {
            capture.cancel(self, window, cx);
        }
    }
}
