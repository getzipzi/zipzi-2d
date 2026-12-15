//! Animation presentation, navigation and object selection.
use super::*;
pub struct AnimationViewport {
    pub(crate) surface: Entity<ViewportSurface>,
    _observe: Subscription,
    header: Option<zoom_bar::HeaderState>,
}
impl AnimationViewport {
    pub fn new(
        owner: WeakEntity<EditorView>,
        viewport: zipzi_editor_core::ViewportId,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let surface = ViewportSurface::new(
            owner,
            viewport,
            zipzi_editor_core::ViewportKind::Animation,
            toolbar::ToolbarRegistry::animation(),
            window,
            cx,
        );
        surface.update(cx, |surface, _| {
            surface.object_menu = Some(ViewportSurface::object_menu)
        });
        cx.new(|cx| Self {
            _observe: cx.observe_in(&surface, window, |this: &mut Self, surface, window, cx| {
                let next = ViewportSurface::header_state(&surface, window, cx);
                if this.header != next {
                    this.header = next;
                    cx.notify();
                }
            }),
            header: None,
            surface,
        })
    }
    pub(super) fn content(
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
        content.hand_tool = false;
        if let Some(frame) = frame {
            content.overlay = owner.editor.animation_object_overlay_with_onion_skin(
                frame.state.viewport,
                frame.state.onion_skin.clone(),
            );
        }
        if owner.editor.cursor_physics_active() {
            content.controls = Some(Self::cursor_preview_hint);
        } else if owner.editor.active_tool() == ToolId::BoneWeights {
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
        if window.has_active_dialog(cx) {
            self.cancel(cx);
            return;
        }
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
                use zipzi_editor_core::ViewportInteractionKind::{
                    AnimationSelection, AnimationWeights, Pose,
                };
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
                let result = match input {
                    CanvasInput::BrushResizeDown { point } if weights => {
                        owner.editor.begin_brush_size_gesture(binding, point)
                    }
                    CanvasInput::Down {
                        point,
                        shift,
                        alt,
                        primary,
                    } => {
                        let Some(id) = owner
                            .animation_frame_for(self.viewport)
                            .map(|f| f.state.viewport)
                        else {
                            return false;
                        };
                        if owner.editor.animation_object_frame(id).is_none() {
                            return false;
                        }
                        self.navigation.wheel_zoom = None;
                        owner.clear_edit_error(cx);
                        owner
                            .editor
                            .begin_canvas_gesture(binding, point, shift, alt, primary)
                    }
                    input if self.interaction.is_some_and(|t| t.kind == AnimationWeights) => {
                        let token = self.interaction.unwrap();
                        if matches!(input, CanvasInput::Move { .. } | CanvasInput::Up { .. }) {
                            let modifiers = window.modifiers();
                            owner.editor.update_canvas_gesture_with_modifiers(
                                token,
                                input,
                                modifiers.shift,
                                modifiers.alt,
                            )
                        } else {
                            owner.editor.update_canvas_gesture(token, input)
                        }
                    }
                    CanvasInput::ModifiersChanged { shift, alt } if weights => {
                        let _ = owner
                            .editor
                            .update_canvas_modifiers(binding, shift, alt, false);
                        if let Some(bar) = &self.brush_bar {
                            App::notify(cx, bar.entity_id());
                        }
                        return true;
                    }
                    input
                        if self
                            .interaction
                            .is_some_and(|t| matches!(t.kind, Pose | AnimationSelection)) =>
                    {
                        owner
                            .editor
                            .update_canvas_gesture(self.interaction.unwrap(), input)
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
viewport_panel!(AnimationViewport, "dock.animation_viewport", 204.);
