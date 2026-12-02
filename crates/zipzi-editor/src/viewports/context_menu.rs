//! Canvas object picking menu and document-scoped actions.
use super::*;
use gpui_kit::{
    assets::IconName,
    component::{Icon, menu::PopupMenu},
};
use zipzi_editor_core::{ControlKind, ObjectKind};

const INLINE_CANDIDATE_LIMIT: usize = 8;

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
        let frame = owner
            .read(cx)
            .modeling_frame_for(canvas.read(cx).viewport)
            .map(|f| f.canvas.clone());
        if let Some(draft) = owner.read(cx).constraint_draft() {
            let Some(frame) = frame else { return menu };
            let Some(context) = crate::authoring::AuthoringContext::capture(&owner.read(cx).editor)
            else {
                return menu;
            };
            let draft_id = draft.id().to_owned();
            let candidates = draft.canvas_picks(&owner.read(cx).editor, &frame, point, false);
            for object in candidates {
                let owner = menu_owner.clone();
                let draft_id = draft_id.clone();
                menu = menu.item(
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
            return menu;
        }
        if let Some(frame) = &frame {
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
        if state.modal
            || state.editor.is_busy()
            || state.editor.editing_context() != Some(zipzi_editor_core::EditingContext::Modeling)
        {
            return menu;
        }
        let candidates = state.editor.pick_candidates(
            point,
            state
                .modeling_frame_for(canvas.read(cx).viewport)
                .map(|f| f.canvas.version),
        );
        let Some(binding) = canvas.read(cx).binding(&state.editor) else {
            return menu;
        };
        let visibility = state.editor.deformer_visibility();
        if state.editor.manual_active() {
            let edge = state
                .modeling_frame_for(canvas.read(cx).viewport)
                .and_then(|frame| state.editor.manual_edge_at(&frame.canvas, point));
            let target = state
                .modeling_frame_for(canvas.read(cx).viewport)
                .and_then(|frame| state.editor.manual_target_at(&frame.canvas, point));
            let deletion = state.editor.command_for_viewport(
                CommandId::DeleteObject,
                binding,
                zipzi_editor_core::CommandSource::ContextMenu,
            );
            let delete_owner = menu_owner.clone();
            menu = menu.item(
                PopupMenuItem::new(t!(CommandId::ManualRemoveSelection.spec().label).into_owned())
                    .action(Box::new(crate::actions::RunCommand::targeted(deletion)))
                    .disabled(!state.editor.command_available(deletion))
                    .on_click(move |_, window, cx| {
                        let _ = delete_owner
                            .update(cx, |view, cx| view.run_invocation(deletion, window, cx));
                    }),
            );
            let command = CommandId::ManualReconnect;
            let invocation = state.editor.command_for_viewport(
                command,
                binding,
                zipzi_editor_core::CommandSource::ContextMenu,
            );
            let enabled = state.editor.command_state(invocation).enabled;
            let owner = owner.downgrade();
            let canvas = canvas.downgrade();
            menu = menu.item(
                PopupMenuItem::new(t!(command.spec().label).into_owned())
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |owner, cx| {
                                owner.run_invocation(invocation, window, cx);
                            });
                        }
                        if let Some(canvas) = canvas.upgrade() {
                            let focus = canvas.read(cx).focus.clone();
                            window.defer(cx, move |window, cx| window.focus(&focus, cx));
                        }
                    }),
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
                .separator();
        }
        if state.constraint_draft().is_none()
            && let Some(hit) = candidates
                .iter()
                .find(|hit| hit.object.kind == ObjectKind::Bone)
            && let Some(context) = crate::authoring::AuthoringContext::capture(&state.editor)
        {
            let selected = &state.editor.document().unwrap().context().selections;
            let selection = if selected.contains(&hit.object) {
                selected.clone()
            } else {
                vec![hit.object.clone()]
            };
            menu = crate::authoring::constraints::add_constraint_submenu(
                menu,
                owner.downgrade(),
                context,
                selection,
                window,
                cx,
            );
        }
        if candidates.is_empty() {
            menu = menu.item(PopupMenuItem::new(t!("editor.no_canvas_objects")).disabled(true));
        }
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
                                || owner.editor.editing_context()
                                    != Some(zipzi_editor_core::EditingContext::Modeling)
                                || owner.modal
                                || owner.editor.is_busy()
                            {
                                return;
                            }
                            let result =
                                owner
                                    .editor
                                    .execute(EditorCommand::SelectCanvasObjects(vec![
                                        candidate.object.clone(),
                                    ]));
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
        if candidate_items.len() > INLINE_CANDIDATE_LIMIT {
            let candidates = PopupMenu::build(window, cx, |menu, _, _| {
                candidate_items
                    .into_iter()
                    .fold(menu.scrollable(true), |menu, item| menu.item(item))
            });
            menu = menu.item(PopupMenuItem::submenu(
                t!("editor.select_canvas_object"),
                candidates,
            ));
        } else {
            for item in candidate_items {
                menu = menu.item(item);
            }
        }
        menu = menu.separator();
        let state = owner.read(cx);
        for (command, checked) in [
            (
                CommandId::ToggleBones,
                state
                    .editor
                    .regular_deformers_visible(binding, zipzi_editor_core::ControlKind::Rotation),
            ),
            (CommandId::ToggleAncestorDeformers, visibility.ancestors),
            (CommandId::ToggleDeformers, visibility.all),
        ] {
            if command == CommandId::ToggleBones
                && state
                    .editor
                    .document()
                    .is_none_or(|d| d.skeletal_document().bone_order().is_empty())
                && !state
                    .editor
                    .displayed_modeling_frame(binding)
                    .is_some_and(|frame| {
                        frame
                            .geometry
                            .controls
                            .iter()
                            .any(|c| c.kind == zipzi_editor_core::ControlKind::Rotation)
                    })
            {
                continue;
            }
            let invocation = state.editor.command_for_viewport(
                command,
                binding,
                zipzi_editor_core::CommandSource::ContextMenu,
            );
            let owner = owner.downgrade();
            let canvas = canvas.downgrade();
            menu = menu.item(
                PopupMenuItem::new(t!(command.spec().label).into_owned())
                    .checked(checked)
                    .on_click(move |_, window, cx| {
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |owner, cx| {
                                owner.run_invocation(invocation, window, cx);
                            });
                        }
                        if let Some(canvas) = canvas.upgrade() {
                            let focus = canvas.read(cx).focus.clone();
                            window.defer(cx, move |window, cx| window.focus(&focus, cx));
                        }
                    }),
            );
        }
        if state.editor.original_points()
            || state.editor.document().is_some_and(|d| {
                d.context()
                    .selections
                    .iter()
                    .any(|r| r.kind == zipzi_editor_core::ObjectKind::Mesh)
            })
        {
            menu = menu.separator();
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
        if !state.editor.manual_active() {
            menu = crate::authoring::object_deletion::append_menu(
                menu,
                menu_owner.clone(),
                state.editor.command_for_viewport(
                    CommandId::DeleteObject,
                    binding,
                    zipzi_editor_core::CommandSource::ContextMenu,
                ),
                &state.editor.document().unwrap().context().selections,
                cx,
            );
        }
        menu
    }
}
