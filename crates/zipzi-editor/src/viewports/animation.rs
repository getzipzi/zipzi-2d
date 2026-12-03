//! Animation presentation, navigation and the pose tool.
use super::*;
use gpui_kit::component::{
    Disableable, Sizable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use zipzi_editor_core::{AnimationCanvasTool, ViewportInteractionKind};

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
            content.controls = Some(Self::editing_tools);
        }
        content
    }

    fn editing_tools(
        surface: &ViewportSurface,
        modal: bool,
        cx: &mut Context<ViewportSurface>,
    ) -> AnyElement {
        let owner = surface.owner.clone();
        let active = owner
            .upgrade()
            .map_or(AnimationCanvasTool::Navigate, |owner| {
                owner.read(cx).editor.animation_canvas_tool()
            });
        let influences = owner
            .upgrade()
            .map(|owner| owner.read(cx).editor.animation_mesh_influences())
            .unwrap_or_default();
        let influence_button = (influences.len() > 1).then(|| {
            let owner = owner.clone();
            let label = influences.iter().find(|i| i.selected).map_or_else(
                || t!("editor.pose_choose_influence").into_owned(),
                |i| i.bone.clone(),
            );
            toolbar::button_style(
                Button::new("animation-mesh-influence")
                    .xsmall()
                    .label(label)
                    .disabled(modal),
                cx,
            )
            .dropdown_menu(move |mut menu, _, _| {
                for influence in &influences {
                    let owner = owner.clone();
                    let influence_id = influence.id;
                    menu = menu.item(
                        PopupMenuItem::new(format!(
                            "{} · {:.1}%",
                            influence.bone,
                            influence.weight * 100.
                        ))
                        .checked(influence.selected)
                        .disabled(influence.weight == 0.)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |owner, cx| {
                                if let Some(document) = owner.editor.active_id() {
                                    match owner
                                        .editor
                                        .select_animation_mesh_influence(document, influence_id)
                                    {
                                        Ok(()) => owner.clear_edit_error(cx),
                                        Err(error) => owner.set_edit_error(error.to_string(), cx),
                                    }
                                    owner.redraw(cx);
                                }
                            });
                        }),
                    );
                }
                menu
            })
        });
        div()
            .absolute()
            .top_2()
            .left_2()
            .occlude()
            .flex()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .children(
                [
                    (
                        "animation-pose-tool",
                        t!("editor.pose_tool"),
                        AnimationCanvasTool::Bones,
                    ),
                    (
                        "animation-weights-tool",
                        t!("editor.tool_bone_weights"),
                        AnimationCanvasTool::Weights,
                    ),
                    (
                        "animation-vertices-tool",
                        t!("editor.pose_vertices"),
                        AnimationCanvasTool::Vertices,
                    ),
                ]
                .into_iter()
                .map(|(id, label, tool)| {
                    let enabled = active == tool;
                    let owner = owner.clone();
                    let focus = surface.focus.clone();
                    toolbar::button_style(
                        crate::ui::compact::toggle(Button::new(id), enabled)
                            .xsmall()
                            .label(label)
                            .disabled(modal)
                            .on_click(move |_, window, cx| {
                                window.focus(&focus, cx);
                                let _ = owner.update(cx, |owner, cx| {
                                    if let Some(document) = owner.editor.active_id() {
                                        let tool = if enabled {
                                            AnimationCanvasTool::Navigate
                                        } else {
                                            tool
                                        };
                                        match owner.editor.set_animation_canvas_tool(document, tool)
                                        {
                                            Ok(()) => owner.clear_edit_error(cx),
                                            Err(err) => owner.set_edit_error(err.to_string(), cx),
                                        }
                                        owner.redraw(cx);
                                    }
                                });
                            }),
                        cx,
                    )
                }),
            )
            .children(influence_button)
            .when(active == AnimationCanvasTool::Weights, |bar| {
                let editor_owner = surface.owner.upgrade().unwrap();
                let editor = &editor_owner.read(cx).editor;
                let mesh = editor
                    .animation_pose_selection()
                    .and_then(|r| Some(editor.document()?.object_index().name(r).to_owned()))
                    .unwrap_or_else(|| t!("editor.weight_select_mesh").into_owned());
                let controls = editor.animation_weight_controls();
                let bone = controls
                    .as_ref()
                    .and_then(|c| c.bones.iter().find(|(id, _)| id == &c.active))
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default();
                let mut bar = bar.child(
                    div()
                        .text_xs()
                        .child(format!("{} · {mesh} · {bone}", t!("editor.model_weights"))),
                );
                for (mode, label) in [
                    (
                        zipzi_editor_core::BoneWeightMode::Direct,
                        "editor.weight_direct",
                    ),
                    (zipzi_editor_core::BoneWeightMode::Add, "editor.weight_add"),
                    (
                        zipzi_editor_core::BoneWeightMode::Remove,
                        "editor.weight_remove",
                    ),
                    (
                        zipzi_editor_core::BoneWeightMode::Replace,
                        "editor.weight_replace",
                    ),
                ] {
                    let owner = surface.owner.clone();
                    bar = bar.child(
                        crate::ui::compact::toggle(
                            Button::new(SharedString::from(format!("animation-weight-{mode:?}"))),
                            controls.as_ref().is_some_and(|c| c.mode == mode),
                        )
                        .xsmall()
                        .label(t!(label).into_owned())
                        .disabled(modal)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |v, cx| {
                                if let Some(d) = v.editor.active_id() {
                                    let result = v.editor.set_animation_weight_mode(d, mode);
                                    v.complete_edit(result, cx);
                                }
                            });
                        }),
                    );
                }
                bar
            })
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
        let hover_changed = owner
            .update(cx, |owner, cx| {
                if owner.modal || owner.editor.is_busy() {
                    return false;
                }
                let Some(binding) = self.binding(&owner.editor) else {
                    return false;
                };
                let weight_move = matches!(
                    input,
                    CanvasInput::Move {
                        left_down: true,
                        ..
                    }
                ) && self
                    .interaction
                    .is_some_and(|t| t.kind == ViewportInteractionKind::Weights);
                let continuing_bone_edit = if matches!(
                    input,
                    CanvasInput::Move {
                        left_down: true,
                        ..
                    }
                ) && owner.editor.animation_canvas_tool()
                    == AnimationCanvasTool::Bones
                {
                    owner
                        .editor
                        .canvas_pose_candidate()
                        .map(|candidate| candidate.edit)
                } else {
                    None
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
                        if self.interaction.is_some_and(|token| {
                            matches!(
                                token.kind,
                                ViewportInteractionKind::Pose | ViewportInteractionKind::Weights
                            )
                        }) =>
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
                        let changed = owner.editor.hover_animation_bone(binding, point);
                        if changed {
                            crate::workspace::status_bar::StatusBar::sync(
                                &owner.status_bar,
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
                        if weight_move && update.capture.is_some() {
                            if let Some(worker) = &mut owner.animation_worker
                                && let Some(request) = owner.editor.animation_request()
                            {
                                worker.send_for_input(request, frame_trace::current_input());
                            }
                            if let Some(dock) = &owner.dock {
                                App::notify(cx, dock.properties.entity_id());
                            }
                            return true;
                        }
                        if let Some(edit) = continuing_bone_edit
                            && self.interaction.is_some()
                            && owner
                                .editor
                                .canvas_pose_candidate()
                                .is_some_and(|candidate| candidate.edit == edit)
                            && let Some(worker) = &mut owner.animation_worker
                            && let Some(request) = owner.editor.animation_request()
                        {
                            // Only the clip candidate changed within this captured drag.
                            // The worker notifies the canvas when the new pose is ready.
                            worker.send_for_input(request, frame_trace::current_input());
                            if let Some(dock) = &owner.dock {
                                App::notify(cx, dock.timeline.entity_id());
                                App::notify(cx, dock.properties.entity_id());
                            }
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
