//! Pointer ownership, tool dispatch and canvas input bindings.
use super::*;
use zipzi_editor_core::ViewportInteractionKind;

impl ViewportSurface {
    pub(super) fn key_pose(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "k"
            || event.keystroke.modifiers != gpui_kit::Modifiers::default()
            || !self.focus.is_focused(window)
            || !self.interaction_allowed(window, cx)
            || event.is_held
        {
            return;
        }
        let _ = self.owner.update(cx, |owner, cx| {
            let Some(binding) = self.binding(&owner.editor) else {
                return;
            };
            if !matches!(
                owner.editor.edit_target(),
                zipzi_editor_core::EditTarget::Character | zipzi_editor_core::EditTarget::Motion
            ) || owner.editor.viewport_interaction_active()
                || owner.editor.gesture_active()
            {
                return;
            }
            cx.stop_propagation();
            let result = owner.editor.key_viewport_selection(binding);
            owner.complete_edit(result, cx);
        });
    }

    pub(super) fn input_target(
        editor: &Editor,
        viewport: zipzi_editor_core::ViewportId,
    ) -> Option<crate::input_routing::InputTarget> {
        use crate::input_routing::{InputTarget, LocalTarget};
        let binding = editor.viewport_binding(viewport)?;
        let mut target = InputTarget::new(LocalTarget::Viewport(binding));
        if !editor.gesture_active_for(binding)
            && editor.viewport_interaction_binding() != Some(binding)
        {
            target.bone_transform = editor.bone_transform(binding).is_some();
            target.idle_escape = if editor.cursor_physics_active() {
                None
            } else if target.bone_transform
                || editor.bone_chain_active_for(binding)
                || editor.picking_weight_bones()
            {
                Some(CommandId::CancelGesture)
            } else {
                editor.active_tool().idle_escape_command()
            };
        }
        Some(target)
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        let token = self.cancel_pointer();
        let _ = self.owner.update(cx, |owner, cx| {
            if token.is_some_and(|token| owner.editor.cancel_viewport_interaction(token)) {
                owner.redraw(cx);
            }
        });
    }
    pub(super) fn local(&self, p: Point<Pixels>) -> ViewportPoint {
        ViewportPoint {
            x: (p.x - self.bounds.origin.x).as_f32(),
            y: (p.y - self.bounds.origin.y).as_f32(),
        }
    }
    pub(super) fn input(
        &mut self,
        input: CanvasInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            input,
            CanvasInput::Down { .. } | CanvasInput::BrushResizeDown { .. }
        ) {
            self.navigation.wheel_zoom = None;
        }
        if window.has_active_dialog(cx) {
            self.cancel(cx);
            return;
        }
        if self.interaction.is_some_and(|token| {
            self.owner
                .upgrade()
                .is_none_or(|owner| !owner.read(cx).editor.viewport_interaction_valid(token))
        }) {
            self.cancel_pointer();
            if !matches!(
                input,
                CanvasInput::Down { .. } | CanvasInput::BrushResizeDown { .. }
            ) {
                return;
            }
        }
        if !matches!(input, CanvasInput::BrushTick { .. } | CanvasInput::Cancel) {
            // Account for the old center/direction before applying a pointer or key change.
            self.advance_brush(window, cx);
        }
        match self.mode {
            SurfaceMode::Modeling(_) => self.modeling_input(input, window, cx),
            SurfaceMode::Animation(_) => self.animation_input(input, window, cx),
        }
        self.schedule_brush_frame(window, cx);
    }
    // Both edit targets use the same capture, modifier, resize and release path.
    // Idle hit testing uses the geometry of the presented frame.
    pub(super) fn dispatch_canvas_gesture(
        &self,
        owner: &mut EditorView,
        binding: zipzi_editor_core::ViewportBinding,
        input: CanvasInput,
        modifiers: Modifiers,
    ) -> Option<anyhow::Result<zipzi_editor_core::ViewportInputUpdate>> {
        Some(match input {
            CanvasInput::BrushResizeDown { point }
                if binding.kind == zipzi_editor_core::ViewportKind::Animation =>
            {
                owner.editor.begin_brush_size_gesture(binding, point)
            }
            CanvasInput::BrushResizeDown { point } => owner
                .editor
                .update_canvas_modifiers(
                    binding,
                    modifiers.shift,
                    modifiers.alt,
                    crate::settings::primary_modifier(modifiers),
                )
                .and_then(|_| owner.editor.begin_brush_size_gesture(binding, point)),
            CanvasInput::Down {
                point,
                shift,
                alt,
                primary,
            } => owner
                .editor
                .begin_canvas_gesture(binding, point, shift, alt, primary),
            input @ (CanvasInput::Move { .. } | CanvasInput::Up { .. })
                if self.interaction.is_some() =>
            {
                owner.editor.update_canvas_gesture_with_modifiers(
                    self.interaction.unwrap(),
                    input,
                    modifiers.shift,
                    modifiers.alt,
                )
            }
            input if self.interaction.is_some() => owner
                .editor
                .update_canvas_gesture(self.interaction.unwrap(), input),
            _ if binding.kind == zipzi_editor_core::ViewportKind::Animation => return None,
            CanvasInput::Move { point, .. } => {
                // The pointer may enter this window with Alt already held.
                // Synchronize access feedback before picking its hovered handle.
                owner
                    .editor
                    .update_canvas_modifiers(
                        binding,
                        modifiers.shift,
                        modifiers.alt,
                        crate::settings::primary_modifier(modifiers),
                    )
                    .and_then(|_| owner.editor.hover_canvas(binding, Some(point)))
                    .map(|_| Default::default())
            }
            CanvasInput::Leave => owner
                .editor
                .hover_canvas(binding, None)
                .map(|_| Default::default()),
            CanvasInput::ModifiersChanged { shift, alt } => owner
                .editor
                .update_canvas_modifiers(
                    binding,
                    shift,
                    alt,
                    crate::settings::primary_modifier(modifiers),
                )
                .map(|_| Default::default()),
            _ => return None,
        })
    }

    pub(super) fn moved(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if benchmark::ignore_native_pointer_event() {
            return;
        }
        if window.has_active_dialog(cx) {
            self.cancel(cx);
            return;
        }
        if let Some(token) = self
            .interaction
            .filter(|token| token.kind == ViewportInteractionKind::CursorPreview)
        {
            if event.pressed_button == self.cursor_preview_button() {
                let point = self.local(event.position);
                let _ = self.owner.update(cx, |owner, cx| {
                    if owner
                        .editor
                        .update_cursor_preview_drag(token, point)
                        .is_ok()
                    {
                        owner.sync_animation_clock(cx);
                    }
                });
            } else {
                self.cancel(cx);
            }
            return;
        }
        // A secondary drag event does not release a left-button capture.
        if self.interaction.is_some_and(|t| {
            matches!(
                t.kind,
                ViewportInteractionKind::Pose
                    | ViewportInteractionKind::AnimationSelection
                    | ViewportInteractionKind::AnimationWeights
            )
        }) && event
            .pressed_button
            .is_some_and(|button| button != MouseButton::Left)
        {
            return;
        }
        if let Some(PanGesture {
            position,
            button,
            token,
        }) = self.navigation.pan
        {
            if self.owner.upgrade().is_none_or(|o| {
                let editor = &o.read(cx).editor;
                !editor.viewport_interaction_valid(token)
            }) {
                self.navigation.pan = None;
                self.sync_status_bar(cx);
                cx.notify();
                return;
            }
            if event.pressed_button != Some(button) {
                let _ = self.owner.update(cx, |owner, _| {
                    owner.editor.cancel_viewport_interaction(token)
                });
                self.navigation.pan = None;
                self.sync_status_bar(cx);
                cx.notify();
                return;
            }
            let delta = ViewportPoint {
                x: (event.position.x - position.x).as_f32(),
                y: (event.position.y - position.y).as_f32(),
            };
            if delta.x == 0. && delta.y == 0. {
                return;
            }
            self.navigation.pan = Some(PanGesture {
                position: event.position,
                button,
                token,
            });
            let _ = self.owner.update(cx, |owner, cx| {
                if !owner.modal {
                    let _ = owner.editor.pan_viewport(token.binding, delta);
                    owner.redraw_canvas(cx);
                }
            });
        } else {
            self.input(
                CanvasInput::Move {
                    point: self.local(event.position),
                    left_down: event.pressed_button == Some(MouseButton::Left),
                },
                window,
                cx,
            );
        }
    }
    pub(super) fn pointer_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .navigation
            .pan
            .is_some_and(|pan| pan.button == event.button)
        {
            if let Some(pan) = self.navigation.pan.take() {
                let _ = self.owner.update(cx, |owner, _| {
                    owner.editor.cancel_viewport_interaction(pan.token)
                });
            }
            self.sync_status_bar(cx);
            cx.notify();
        } else if Some(event.button) == self.cursor_preview_button()
            && self
                .interaction
                .is_some_and(|token| token.kind == ViewportInteractionKind::CursorPreview)
        {
            self.cancel(cx);
        } else if self.navigation.pan.is_none() && event.button == MouseButton::Left {
            self.input(
                CanvasInput::Up {
                    point: self.local(event.position),
                },
                window,
                cx,
            );
        }
    }
    fn interaction_allowed(&self, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx)
            && self.owner.upgrade().is_some_and(|owner| {
                let state = owner.read(cx);
                !state.modal && !state.editor.is_busy()
            })
    }
    fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.interaction_allowed(window, cx) {
            return;
        }
        let cursor_preview = matches!(event.button, MouseButton::Left | MouseButton::Right)
            && self.kind() == zipzi_editor_core::ViewportKind::Animation
            && self
                .owner
                .upgrade()
                .is_some_and(|owner| owner.read(cx).editor.cursor_physics_active());
        if event.button == MouseButton::Right && !cursor_preview {
            return;
        }
        window.focus(&self.focus, cx);
        if cursor_preview {
            self.cancel(cx);
            let point = self.local(event.position);
            self.interaction = self
                .owner
                .update(cx, |owner, cx| {
                    let binding = self.binding(&owner.editor)?;
                    let token = owner
                        .editor
                        .begin_cursor_preview_drag(
                            binding,
                            point,
                            event.button == MouseButton::Right,
                        )
                        .ok()?;
                    owner.sync_animation_clock(cx);
                    Some(token)
                })
                .ok()
                .flatten();
            if let SurfaceMode::Animation(state) = &mut self.mode {
                state.cursor_preview_button = self.interaction.map(|_| event.button);
            }
            cx.notify();
            return;
        }
        if event.button == MouseButton::Middle || self.hand_tool(cx) {
            let previous = self.pointer_token();
            let token = self
                .owner
                .update(cx, |owner, cx| {
                    let binding = self.binding(&owner.editor)?;
                    let token = owner.editor.begin_viewport_navigation(binding).ok()?;
                    if previous.is_some() {
                        owner.redraw(cx);
                    }
                    Some(token)
                })
                .ok()
                .flatten();
            let Some(token) = token else { return };
            self.cancel_pointer();
            self.navigation.pan = Some(PanGesture {
                position: event.position,
                button: event.button,
                token,
            });
            self.sync_status_bar(cx);
            cx.notify();
        } else {
            if event.button == MouseButton::Left
                && event.click_count == 2
                && event.modifiers == gpui_kit::Modifiers::default()
                && self.kind() == zipzi_editor_core::ViewportKind::Modeling
            {
                let point = self.local(event.position);
                let owner = self.owner.clone();
                let handled = owner
                    .update(cx, |owner, cx| {
                        if owner.authoring.mesh_generation.is_some() {
                            return false;
                        }
                        if !owner.editor.has_presented_frame(
                            owner
                                .modeling_frame_for(self.viewport)
                                .map(|f| f.canvas.version),
                        ) {
                            return false;
                        }
                        let Some(binding) = self.binding(&owner.editor) else {
                            return false;
                        };
                        match owner.editor.try_enter_mesh_edit_at(binding, point) {
                            Ok(false) => false,
                            Ok(true) => {
                                self.cancel_pointer();
                                owner.clear_edit_error(cx);
                                owner.redraw(cx);
                                true
                            }
                            Err(error) => {
                                owner.set_edit_error(error.to_string(), cx);
                                owner.redraw(cx);
                                true
                            }
                        }
                    })
                    .unwrap_or(false);
                if handled {
                    return;
                }
            }
            let resize_brush = self.owner.upgrade().is_some_and(|owner| {
                let state = owner.read(cx);
                state.editor.active_tool().uses_brush()
                    && !state.editor.manual_active()
                    && !crate::settings::primary_modifier(event.modifiers)
                    && self.binding(&state.editor).is_some_and(|binding| {
                        state.input_router.brush_size_key.get() == Some(binding)
                    })
            });
            self.input(
                if resize_brush {
                    CanvasInput::BrushResizeDown {
                        point: self.local(event.position),
                    }
                } else {
                    CanvasInput::Down {
                        primary: crate::settings::primary_modifier(event.modifiers),
                        point: self.local(event.position),
                        shift: event.modifiers.shift,
                        alt: event.modifiers.alt,
                    }
                },
                window,
                cx,
            );
        }
    }
    pub(super) fn bind_input<E: StatefulInteractiveElement>(
        &self,
        element: E,
        capture: bool,
        cx: &mut Context<Self>,
    ) -> E {
        let element = if self.kind() == zipzi_editor_core::ViewportKind::Animation {
            element
                .on_mouse_down(MouseButton::Right, cx.listener(Self::pointer_down))
                .on_mouse_up(MouseButton::Right, cx.listener(Self::pointer_up))
        } else {
            element
        };
        element
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pointer_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::pointer_down))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.pointer_up(event, window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.pointer_up(event, window, cx);
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                this.scroll(event, window, cx);
            }))
            .on_pinch(cx.listener(|this, event: &PinchEvent, window, cx| {
                this.pinch(event, window, cx);
            }))
            .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                if !hovered && this.navigation.pan.is_none() {
                    this.input(CanvasInput::Leave, window, cx);
                }
            }))
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    if !capture {
                        this.moved(event, window, cx);
                    }
                }),
            )
    }

    pub(super) fn modifiers_changed(
        &mut self,
        event: &gpui_kit::ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation.pan.is_none()
            && (self.interaction.is_some()
                || self.kind() == zipzi_editor_core::ViewportKind::Animation
                    && self
                        .owner
                        .upgrade()
                        .is_some_and(|v| v.read(cx).editor.active_tool() == ToolId::BoneWeights))
        {
            self.input(
                CanvasInput::ModifiersChanged {
                    shift: event.modifiers.shift,
                    alt: event.modifiers.alt,
                },
                window,
                cx,
            );
        }
    }
}
