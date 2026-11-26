//! Animation presentation, navigation and the pose tool.
use super::*;
use gpui_kit::component::{Disableable, Sizable, button::Button};
use zipzi_editor_core::ViewportInteractionKind;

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
            Self::content,
            ViewportSurface::animation_input,
            toolbar::ToolbarRegistry::navigation(),
            window,
            cx,
        );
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
    fn content(owner: &EditorView, viewport: zipzi_editor_core::ViewportId) -> SurfaceContent {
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
        if owner.editor.animation_pose_active() {
            content.hand_tool = false;
            content.overlay = frame
                .map(|frame| owner.editor.animation_pose_overlay(frame.state.viewport))
                .unwrap_or_default();
        }
        if owner.editor.cursor_physics_active() {
            content.hand_tool = false;
            content.controls = Some(Self::cursor_preview_hint);
        } else if owner.editor.animation().is_some_and(|a| a.motion.is_some()) {
            content.controls = Some(Self::pose_tool_button);
        }
        content
    }

    fn pose_tool_button(
        surface: &ViewportSurface,
        modal: bool,
        cx: &mut Context<ViewportSurface>,
    ) -> AnyElement {
        let owner = surface.owner.clone();
        let enabled = owner
            .upgrade()
            .is_some_and(|owner| owner.read(cx).editor.animation_pose_active());
        let focus = surface.focus.clone();
        div()
            .absolute()
            .top_2()
            .left_2()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .child(toolbar::button_style(
                crate::ui::compact::toggle(Button::new("animation-pose-tool"), enabled)
                    .xsmall()
                    .label(t!("editor.pose_tool"))
                    .disabled(modal)
                    .on_click(move |_, window, cx| {
                        window.focus(&focus, cx);
                        let _ = owner.update(cx, |owner, cx| {
                            if let Some(document) = owner.editor.active_id() {
                                match owner.editor.set_animation_pose_enabled(document, !enabled) {
                                    Ok(()) => owner.clear_edit_error(cx),
                                    Err(err) => owner.set_edit_error(err.to_string(), cx),
                                }
                                owner.redraw(cx);
                            }
                        });
                    }),
                cx,
            ))
            .into_any_element()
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
    fn animation_input(&mut self, input: CanvasInput, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            self.cancel(cx);
            return;
        }
        let owner = self.owner.clone();
        let _ = owner.update(cx, |owner, cx| {
            if owner.modal || owner.editor.is_busy() {
                return;
            }
            let Some(binding) = self.binding(&owner.editor) else {
                return;
            };
            let result = match input {
                CanvasInput::Down {
                    point,
                    shift,
                    alt,
                    primary,
                } if owner.editor.animation_pose_active() => {
                    self.navigation.wheel_zoom = None;
                    owner.clear_edit_error(cx);
                    owner
                        .editor
                        .begin_canvas_gesture(binding, point, shift, alt, primary)
                }
                input
                    if self
                        .interaction
                        .is_some_and(|token| token.kind == ViewportInteractionKind::Pose) =>
                {
                    owner
                        .editor
                        .update_canvas_gesture(self.interaction.unwrap(), input)
                }
                _ => return,
            };
            match result {
                Ok(update) => self.interaction = update.capture,
                Err(error) => {
                    self.interaction = None;
                    owner.set_edit_error(error.to_string(), cx);
                }
            }
            owner.redraw(cx);
        });
    }
}
viewport_panel!(AnimationViewport, "dock.animation_viewport", 204.);
