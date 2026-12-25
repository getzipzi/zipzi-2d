//! Canvas object picking menu and document-scoped actions.
use super::*;
use gpui_kit::{
    assets::IconName,
    component::{Icon, menu::PopupMenu},
};
use zipzi_editor_core::{Command, CommandSource, ControlKind, ObjectKind, ViewportBinding};

const INLINE_CANDIDATE_LIMIT: usize = 3;

fn candidate_icon(kind: ObjectKind, rotation: bool) -> Icon {
    match kind {
        ObjectKind::Mesh => Icon::new(IconName::Grid2x2),
        ObjectKind::Part => Icon::new(IconName::Folder),
        ObjectKind::Offscreen => Icon::new(IconName::Layers),
        ObjectKind::Deformer if rotation => {
            Icon::default().data(include_bytes!("../../assets/icons/rotation-visible.svg"))
        }
        ObjectKind::Deformer => {
            Icon::default().data(include_bytes!("../../assets/icons/warp-visible.svg"))
        }
        _ => Icon::new(IconName::Layers),
    }
}

fn append_object_choices(
    mut menu: PopupMenu,
    items: Vec<PopupMenuItem>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut items = items.into_iter();
    for item in items.by_ref().take(INLINE_CANDIDATE_LIMIT) {
        menu = menu.item(item);
    }
    if items.as_slice().is_empty() {
        return menu;
    }
    let more = PopupMenu::build(window, cx, |menu, _, _| {
        items.fold(menu.scrollable(true), |menu, item| menu.item(item))
    });
    menu.item(PopupMenuItem::submenu(
        t!("editor.more_canvas_objects"),
        more,
    ))
}

fn command_item(
    command: Command,
    owner: &WeakEntity<EditorView>,
    canvas: &WeakEntity<ViewportSurface>,
) -> PopupMenuItem {
    let owner = owner.clone();
    let canvas = canvas.clone();
    PopupMenuItem::new(t!(command.id.spec().label).into_owned()).on_click(move |_, window, cx| {
        _ = owner.update(cx, |view, cx| view.run_invocation(command, window, cx));
        if let Some(canvas) = canvas.upgrade() {
            let focus = canvas.read(cx).focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    })
}

fn visibility_menu(
    mut menu: PopupMenu,
    owner: &Entity<EditorView>,
    canvas: &WeakEntity<ViewportSurface>,
    binding: ViewportBinding,
    cx: &App,
) -> PopupMenu {
    let editor = &owner.read(cx).editor;
    let has_bones = editor
        .document()
        .is_some_and(|d| !d.skeletal_document().bone_order().is_empty())
        || editor
            .displayed_modeling_frame(binding)
            .is_some_and(|frame| {
                frame
                    .geometry
                    .controls
                    .iter()
                    .any(|c| c.kind == ControlKind::Rotation)
            });
    for id in [
        CommandId::ToggleBones,
        CommandId::ToggleAncestorDeformers,
        CommandId::ToggleDeformers,
    ] {
        if id == CommandId::ToggleBones && !has_bones {
            continue;
        }
        let command = editor.command_for_viewport(id, binding, CommandSource::ContextMenu);
        menu = menu.item(
            command_item(command, &owner.downgrade(), canvas)
                .checked(editor.command_state(command).checked),
        );
    }
    menu
}

impl ViewportSurface {
    pub(super) fn object_menu(
        menu_owner: &WeakEntity<EditorView>,
        menu_canvas: &WeakEntity<Self>,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        menu = crate::ui::compact::menu(menu).scrollable(true);
        let Some(owner) = menu_owner.upgrade() else {
            return menu;
        };
        let Some(canvas) = menu_canvas.upgrade() else {
            return menu;
        };
        if window.has_active_dialog(cx) {
            return menu;
        }
        let Some(document) = owner.read(cx).editor.active_id() else {
            return menu;
        };
        if !owner.read(cx).editor.manual_active()
            && !owner.update(cx, |view, cx| {
                view.prepare_property_inputs(document, window, cx)
            })
        {
            return menu;
        }
        let point = canvas.read(cx).local(window.mouse_position());
        let viewport = canvas.read(cx).viewport;
        let state = owner.read(cx);
        let Some(binding) = canvas.read(cx).binding(&state.editor) else {
            return menu;
        };
        let animation = binding.kind == zipzi_editor_core::ViewportKind::Animation;
        let identity = state
            .animation_frame_for(viewport)
            .map(|f| f.state.viewport);
        let frame = if animation {
            identity.and_then(|id| state.editor.animation_object_frame(id))
        } else {
            state.modeling_frame_for(viewport).map(|f| f.canvas.clone())
        };
        if !animation && let Some(draft) = owner.read(cx).constraint_draft() {
            let Some(frame) = frame else { return menu };
            let Some(context) = crate::authoring::AuthoringContext::capture(&owner.read(cx).editor)
            else {
                return menu;
            };
            let draft_id = draft.id().to_owned();
            let candidates = draft.canvas_picks(&owner.read(cx).editor, &frame, point, false);
            let mut items = Vec::with_capacity(candidates.len());
            for object in candidates {
                let owner = menu_owner.clone();
                let draft_id = draft_id.clone();
                items.push(
                    PopupMenuItem::new(frame.geometry.index.name(&object).to_owned()).on_click(
                        move |_, window, cx| {
                            _ = owner.update(cx, |view, cx| {
                                if crate::authoring::AuthoringContext::capture(&view.editor)
                                    == Some(context)
                                    && view.constraint_draft().is_some_and(|d| d.id() == draft_id)
                                {
                                    view.pick_constraint_object(
                                        Some(&object),
                                        None,
                                        false,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        },
                    ),
                );
            }
            return append_object_choices(menu, items, window, cx);
        }
        if !animation && let Some(frame) = &frame {
            owner.update(cx, |view, cx| {
                if !view.modal
                    && !view.editor.is_busy()
                    && view.editor.activate_manual_target(frame, point)
                {
                    view.redraw(cx);
                }
            });
        }
        let state = owner.read(cx);
        if state.modal || state.editor.is_busy() {
            return menu;
        }
        let candidates = if animation {
            frame
                .as_ref()
                .map(|f| state.editor.animation_object_candidates(f, point))
                .unwrap_or_default()
        } else {
            state
                .editor
                .pick_candidates(point, frame.as_ref().map(|f| f.version))
        };
        if !animation && state.editor.manual_active() {
            let edge = state
                .modeling_frame_for(canvas.read(cx).viewport)
                .and_then(|frame| state.editor.manual_edge_at(&frame.canvas, point));
            let target = state
                .modeling_frame_for(canvas.read(cx).viewport)
                .and_then(|frame| state.editor.manual_target_at(&frame.canvas, point));
            let reconnect = state.editor.command_for_viewport(
                CommandId::ManualReconnect,
                binding,
                CommandSource::ContextMenu,
            );
            let edge_owner = menu_owner.clone();
            let edge_canvas = menu_canvas.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(if edge.is_some_and(|edge| !edge.constrained) {
                        t!("editor.manual_constrain_edge")
                    } else {
                        t!("editor.manual_release_constraint")
                    })
                    .disabled(edge.is_none() || target.is_none())
                    .on_click(move |_, window, cx| {
                        let (Some(owner), Some(target), Some(edge)) =
                            (edge_owner.upgrade(), target.clone(), edge)
                        else {
                            return;
                        };
                        owner.update(cx, |owner, cx| {
                            if !owner.editor.viewport_binding_valid(binding)
                                || owner.editor.editing_context()
                                    != Some(zipzi_editor_core::EditingContext::Modeling)
                                || owner.modal
                                || owner.editor.is_busy()
                            {
                                return;
                            }
                            let result = owner.editor.execute(EditorCommand::SetMeshConstraint {
                                target,
                                endpoints: edge.endpoints,
                                constrained: !edge.constrained,
                            });
                            owner.complete_edit(result, cx);
                        });
                        if let Some(canvas) = edge_canvas.upgrade() {
                            let focus = canvas.read(cx).focus.clone();
                            window.defer(cx, move |window, cx| window.focus(&focus, cx));
                        }
                    }),
                )
                .item(
                    command_item(reconnect, menu_owner, menu_canvas)
                        .disabled(!state.editor.command_available(reconnect)),
                )
                .separator();
        }
        let bone = candidates
            .iter()
            .find(|hit| hit.object.kind == ObjectKind::Bone)
            .map(|hit| hit.object.clone());
        if candidates.is_empty() {
            menu = menu.item(PopupMenuItem::new(t!("editor.no_canvas_objects")).disabled(true));
        }
        let target = candidates
            .iter()
            .find(|c| matches!(c.object.kind, ObjectKind::Mesh | ObjectKind::Deformer))
            .map(|c| c.object.clone());
        let mut candidate_items = Vec::new();
        for candidate in candidates {
            let label = frame.as_ref().map_or_else(
                || candidate.object.id.clone(),
                |f| f.geometry.index.name(&candidate.object).to_owned(),
            );
            let rotation = frame.as_ref().is_some_and(|f| {
                f.geometry
                    .controls
                    .iter()
                    .any(|c| c.object == candidate.object && c.kind == ControlKind::Rotation)
            });
            let owner = owner.downgrade();
            let canvas = canvas.downgrade();
            candidate_items.push(
                PopupMenuItem::new(label)
                    .icon(candidate_icon(candidate.object.kind, rotation))
                    .on_click(move |_, window, cx| {
                        let Some(owner) = owner.upgrade() else {
                            return;
                        };
                        owner.update(cx, |owner, cx| {
                            if !owner.editor.viewport_binding_valid(binding)
                                || (animation
                                    && !identity.is_some_and(|id| {
                                        owner.editor.animation_content_valid(id.content)
                                    }))
                                || owner.modal
                                || owner.editor.is_busy()
                            {
                                return;
                            }
                            let objects = vec![candidate.object.clone()];
                            let result = if animation {
                                owner.editor.select_workspace_objects(document, objects)
                            } else {
                                owner
                                    .editor
                                    .execute(EditorCommand::SelectCanvasObjects(objects))
                            };
                            owner.complete_edit(result, cx);
                        });
                        if let Some(canvas) = canvas.upgrade() {
                            let focus = canvas.read(cx).focus.clone();
                            // Let menu dismissal finish before returning keyboard input.
                            window.defer(cx, move |window, cx| window.focus(&focus, cx));
                        }
                    }),
            );
        }
        menu = append_object_choices(menu, candidate_items, window, cx);
        if animation {
            return menu;
        }
        menu = menu.separator();
        let state = owner.read(cx);
        if let Some(object) = target {
            menu = crate::panels::bone_binding::menu(menu, &owner, &object, cx);
        }
        if state.editor.original_points()
            || state.editor.document().is_some_and(|d| {
                d.context()
                    .selections
                    .iter()
                    .any(|r| r.kind == zipzi_editor_core::ObjectKind::Mesh)
            })
        {
            let checked = state.editor.original_points();
            let owner = owner.downgrade();
            let canvas = canvas.downgrade();
            menu = menu.item(
                PopupMenuItem::new(t!("editor.edit_original_points"))
                    .checked(checked)
                    .on_click(move |_, window, cx| {
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |owner, cx| {
                                if !owner.editor.viewport_binding_valid(binding) {
                                    return;
                                }
                                let result =
                                    owner.editor.execute(EditorCommand::ToggleOriginalPoints);
                                owner.complete_edit(result, cx);
                            });
                        }
                        if let Some(canvas) = canvas.upgrade() {
                            let focus = canvas.read(cx).focus.clone();
                            window.defer(cx, move |window, cx| window.focus(&focus, cx));
                        }
                    }),
            );
        }
        if let Some(bone) = bone
            && let Some(context) = crate::authoring::AuthoringContext::capture(&state.editor)
        {
            let selected = &state.editor.document().unwrap().context().selections;
            let selection = if selected.contains(&bone) {
                selected.clone()
            } else {
                vec![bone]
            };
            menu = crate::authoring::constraints::add_constraint_submenu(
                menu,
                menu_owner.clone(),
                context,
                selection,
                window,
                cx,
            );
        }
        let visibility = PopupMenu::build(window, cx, |menu, _, cx| {
            visibility_menu(menu, &owner, menu_canvas, binding, cx)
        });
        menu = menu.separator().item(PopupMenuItem::submenu(
            t!("menu.deformer_visibility"),
            visibility,
        ));

        let state = owner.read(cx);
        let deletion = state.editor.command_for_viewport(
            CommandId::DeleteObject,
            binding,
            CommandSource::ContextMenu,
        );
        if state.editor.manual_active() {
            let delete_owner = menu_owner.clone();
            menu = menu.separator().item(
                PopupMenuItem::new(t!(CommandId::ManualRemoveSelection.spec().label).into_owned())
                    .action(Box::new(crate::actions::RunCommand::targeted(deletion)))
                    .disabled(!state.editor.command_available(deletion))
                    .on_click(move |_, window, cx| {
                        let _ = delete_owner
                            .update(cx, |view, cx| view.run_invocation(deletion, window, cx));
                    }),
            );
        } else {
            menu = crate::authoring::object_deletion::append_menu(
                menu,
                menu_owner.clone(),
                deletion,
                &state.editor.document().unwrap().context().selections,
                cx,
            );
        }
        menu
    }
}
