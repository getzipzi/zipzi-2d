//! Animation presentation, navigation and object selection.
use super::*;
impl ViewportSurface {
    pub(super) fn animation_content(
        owner: &EditorView,
        viewport: zipzi_editor_core::ViewportId,
    ) -> SurfaceContent {
        // The shared image accessor also admits this document's frozen image
        // while saving, when core deliberately has no live viewport binding.
        let frame = owner.animation_frame_for(viewport);
        let mut content = SurfaceContent::navigation(
            frame.map(|f| (f.image.clone(), f.state.transform.metrics)),
            owner.viewport_error(viewport).cloned().or_else(|| {
                owner.editor.animation().and_then(|a| {
                    a.error
                        .as_ref()
                        .map(crate::panels::animation_feedback::failure_text)
                })
            }),
        );
        if let Some(frame) = frame {
            content.overlay = owner.editor.animation_object_overlay(frame.state.viewport);
        }
        if owner.editor.cursor_physics_active() {
            content.controls = Some(Self::cursor_preview_hint);
        } else if owner.editor.active_tool().uses_brush() {
            content.controls = Some(modeling_toolbar::render_secondary);
        }
        content
    }

    fn cursor_preview_hint(
        surface: &ViewportSurface,
        modal: bool,
        cx: &mut Context<ViewportSurface>,
    ) -> AnyElement {
        let has_bindings = surface.owner.upgrade().is_some_and(|owner| {
            owner
                .read(cx)
                .editor
                .animation()
                .is_some_and(|a| a.has_cursor_preview_bindings())
        });
        div()
            .id("cursor-preview-hint")
            .test_support()
            .absolute()
            .bottom_2()
            .left_2()
            .right_2()
            .flex()
            .justify_center()
            .when(!modal, |hint| {
                hint.child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().background)
                        .text_color(cx.theme().foreground)
                        .text_xs()
                        .child(if has_bindings {
                            t!("physics.cursor_hint")
                        } else {
                            t!("physics.cursor_no_mapping")
                        }),
                )
            })
            .into_any_element()
    }
}

impl ViewportSurface {
    pub(super) fn animation_input(
        &mut self,
        input: CanvasInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hover_changed = self
            .owner
            .clone()
            .update(cx, |owner, cx| {
                if owner.modal || owner.editor.is_busy() || owner.editor.cursor_physics_active() {
                    return false;
                }
                let Some(binding) = self.binding(&owner.editor) else {
                    return false;
                };
                use zipzi_editor_core::ViewportInteractionKind::AnimationSelection;
                let weights = owner.editor.active_tool() == ToolId::BoneWeights;
                let selecting = self
                    .interaction
                    .is_some_and(|t| t.kind == AnimationSelection);
                let continuing = matches!(
                    input,
                    CanvasInput::Move {
                        left_down: true,
                        ..
                    }
                ) && self.interaction.is_some()
                    && owner.editor.timeline_edit().is_some();
                if matches!(input, CanvasInput::Down { .. }) {
                    let Some(id) = owner
                        .animation_frame_for(self.viewport)
                        .map(|f| f.state.viewport)
                    else {
                        return false;
                    };
                    if owner.editor.animation_object_frame(id).is_none() {
                        return false;
                    }
                    owner.clear_edit_error(cx);
                }
                let Some(result) =
                    self.dispatch_canvas_gesture(owner, binding, input, window.modifiers())
                else {
                    match input {
                        CanvasInput::ModifiersChanged { shift, alt } if weights => {
                            let _ = owner
                                .editor
                                .update_canvas_modifiers(binding, shift, alt, false);
                            if let Some(bar) = &self.brush_bar {
                                App::notify(cx, bar.entity_id());
                            }
                            return true;
                        }
                        CanvasInput::Move {
                            left_down: false, ..
                        }
                        | CanvasInput::Leave => {
                            let point = match input {
                                CanvasInput::Move { point, .. } => Some(point),
                                _ => None,
                            };
                            if weights {
                                let _ = owner.editor.hover_canvas(binding, point);
                                return true;
                            }
                            let changed = owner.editor.hover_animation_object(binding, point);
                            if changed {
                                crate::workspace::status_bar::StatusBar::sync(
                                    &owner.feedback.bar,
                                    owner,
                                    cx,
                                );
                            }
                            return changed;
                        }
                        _ => return false,
                    }
                };
                match result {
                    Ok(update) => {
                        self.interaction = update.capture;
                        if weights {
                            if let Some(bar) = &self.brush_bar {
                                App::notify(cx, bar.entity_id());
                            }
                            if update.capture.is_some() {
                                if update.model_changed {
                                    owner.request_animation_candidate(frame_trace::current_input());
                                }
                                return true;
                            }
                            if matches!(input, CanvasInput::Up { .. }) && !update.model_changed {
                                owner.reveal_canvas_selection(window, cx);
                            }
                            owner.redraw(cx);
                            return false;
                        }
                        if update.capture.is_some_and(|t| t.kind == AnimationSelection) {
                            // A press or drag only changes the viewport overlay. Wait
                            // for release before refreshing the document panels.
                            return true;
                        }
                        if matches!(input, CanvasInput::Down { .. })
                            || selecting && matches!(input, CanvasInput::Up { .. })
                        {
                            owner.reveal_canvas_selection(window, cx);
                        }
                        if continuing
                            && update.capture.is_some()
                            && owner.editor.timeline_edit().is_some()
                        {
                            owner.refresh_motion_candidate(frame_trace::current_input(), cx);
                            return false;
                        }
                    }
                    Err(error) => {
                        self.interaction = None;
                        owner.set_edit_error(error.to_string(), cx);
                    }
                }
                owner.redraw(cx);
                false
            })
            .unwrap_or(false);
        if hover_changed {
            cx.notify();
        }
    }
}
