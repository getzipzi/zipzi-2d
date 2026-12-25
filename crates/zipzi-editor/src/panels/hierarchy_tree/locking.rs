use super::StateColumn;
use crate::{EditorView, editing::InputBoundary, t};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, WindowExt,
    button::{Button, ButtonVariants},
    menu::{ContextMenuExt, PopupMenuItem},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashSet;
use zipzi_editor_core::{
    DocumentChange, DocumentId, EditingContext, EditorCommand, ObjectKind, ObjectRef, PanelKind,
    TreeNode,
};

pub(super) fn execute(
    owner: &WeakEntity<EditorView>,
    document: DocumentId,
    command: EditorCommand,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    if let Some(owner) = owner.upgrade() {
        owner.update(cx, |owner, cx| {
            if owner.modal || owner.editor.is_busy() || owner.editor.active_id() != Some(document) {
                return;
            }
            let tree_state = matches!(
                &command,
                EditorCommand::SetObjectVisible { .. }
                    | EditorCommand::SetObjectsVisible { .. }
                    | EditorCommand::SetObjectsLocked { .. }
            );
            owner.clear_edit_error(cx);
            let boundary = if tree_state {
                InputBoundary::CommitTreeState
            } else {
                InputBoundary::CommitText
            };
            if !owner.settle_property_inputs(document, boundary, window, cx) {
                return;
            }
            let modified = owner.editor.document().is_some_and(|doc| doc.modified());
            let revision = owner.editor.document().map(|doc| doc.model_generation());
            let history = (owner.editor.can_undo(), owner.editor.can_redo());
            let inspector = match &command {
                EditorCommand::SetObjectsLocked { objects, .. } => {
                    inspected_lock(owner, cx).map(|(target, locked)| {
                        use ObjectKind as K;
                        let options_changed = objects.iter().any(|source| match target.kind {
                            K::Mesh | K::Deformer => {
                                matches!(source.kind, K::Part | K::Deformer | K::Bone)
                            }
                            K::Bone | K::RigConstraint => matches!(source.kind, K::Part | K::Bone),
                            K::Slot | K::Skin => {
                                matches!(source.kind, K::Part | K::Slot | K::Placeholder)
                            }
                            _ => false,
                        });
                        (locked, options_changed)
                    })
                }
                _ => None,
            };
            let lock_affects_viewport = owner.editor.lock_edit_affects_viewport();
            let result = match command {
                EditorCommand::SelectObject(source)
                    if owner.editor.editing_context() == Some(EditingContext::Animation) =>
                {
                    owner
                        .editor
                        .select_workspace_objects(document, vec![source])
                }
                command => owner.editor.execute_for(document, command),
            };
            let changed = owner
                .editor
                .document()
                .filter(|doc| Some(doc.model_generation()) != revision);
            let locking =
                changed.is_some_and(|doc| doc.document_effect_is_only(DocumentChange::Locks));
            let visibility =
                changed.is_some_and(|doc| doc.document_effect_is_only(DocumentChange::Visibility));
            // In particular, commit text before applying a lock that would make
            // its queued blur read-only. Keep any input-recovery explanation.
            match result {
                Ok(())
                    if (locking || visibility)
                        && modified
                            == owner.editor.document().is_some_and(|doc| doc.modified())
                        && history == (owner.editor.can_undo(), owner.editor.can_redo())
                        && owner.authoring.constraint_draft.is_none()
                        && owner.authoring.constraint_audition.is_none() =>
                {
                    let inspector_changed = inspector.is_some_and(|(before, options_changed)| {
                        options_changed
                            || inspected_lock(owner, cx).is_some_and(|(_, after)| before != after)
                    });
                    if locking {
                        // Native menu availability can change with the resolved locks.
                        owner.refresh_native_menus_after_draw(window, cx);
                    }
                    owner.sync_runtime_editor_context();
                    if !locking || lock_affects_viewport {
                        owner.refresh_canvas_preview(frame_trace::current_input(), cx);
                    }
                    owner.invalidate_panels(
                        crate::invalidation::ScopedChange::TreeState {
                            locking,
                            inspector_changed,
                        },
                        cx,
                    );
                }
                Ok(()) => owner.redraw(cx),
                Err(error) => owner.set_edit_error(error.to_string(), cx),
            }
        });
    }
}

fn inspected_lock(owner: &EditorView, cx: &App) -> Option<(ObjectRef, bool)> {
    let dock = owner.dock.as_ref()?;
    if !dock.displayed(PanelKind::Properties, cx) {
        return None;
    }
    let target = &dock.properties.read(cx).current_target()?.object;
    let doc = owner.editor.document()?;
    Some((
        target.clone(),
        doc.ensure_editable(std::slice::from_ref(target)).is_err(),
    ))
}

pub(super) fn button(
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    object: ObjectRef,
    id: SharedString,
    disabled: bool,
    preview: Option<bool>,
    cx: &App,
) -> impl IntoElement {
    let entity = owner.upgrade().unwrap();
    let editor = &entity.read(cx).editor;
    let (mut state, names) = editor
        .document()
        .map(|doc| {
            let state = doc.object_state_index().state(&object).clone();
            let names = state
                .locked_by
                .iter()
                .map(|r| doc.object_index().name(r).to_owned())
                .collect::<Vec<_>>()
                .join(", ");
            (state, names)
        })
        .unwrap_or_default();
    if let Some(locked) = preview {
        state.explicit.locked = locked;
    }
    let explicit = state.explicit.locked;
    let locked = state.locked();
    let tooltip = if !names.is_empty() {
        if explicit {
            t!("editor.lock_self_and_inherited", sources = names).into_owned()
        } else {
            t!("editor.lock_inherited", sources = names).into_owned()
        }
    } else if explicit {
        t!("editor.unlock_object").into_owned()
    } else {
        t!("editor.lock_object").into_owned()
    };
    let color = if explicit {
        cx.theme().foreground
    } else if locked {
        cx.theme().muted_foreground.opacity(0.4)
    } else {
        cx.theme().muted_foreground
    };
    let sources = state.locked_by.clone();
    let source_owner = owner.clone();
    let source_id = id.clone();
    let trigger = crate::ui::compact::header_button(Button::new(id))
        .ghost()
        .w(crate::ui::compact::rem(crate::ui::compact::HEADER_CONTROL));
    div()
        .w(crate::ui::compact::rem(crate::ui::compact::HEADER_CONTROL))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            trigger
                // Keep inherited locks dim even when the ghost button is hovered.
                .icon(
                    Icon::new(if locked {
                        IconName::Lock
                    } else {
                        IconName::LockOpen
                    })
                    .text_color(color),
                )
                .disabled(disabled)
                .tooltip(tooltip)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    // Resolve current state again: menus/buttons may outlive their render.
                    let Some(entity) = owner.upgrade() else {
                        return;
                    };
                    let Some(doc) = entity.read(cx).editor.document() else {
                        return;
                    };
                    let locks = doc.object_state_index();
                    let state = locks.state(&object);
                    let command = if !state.explicit.locked && !state.locked_by.is_empty() {
                        return;
                    } else {
                        EditorCommand::SetObjectsLocked {
                            objects: vec![object.clone()],
                            locked: !state.explicit.locked,
                        }
                    };
                    execute(&owner, document, command, window, cx);
                })
                .map(|button| {
                    if !explicit && !sources.is_empty() {
                        super::visibility::source_menu(
                            button,
                            source_id,
                            source_owner,
                            document,
                            sources,
                            false,
                        )
                        .into_any_element()
                    } else {
                        button.into_any_element()
                    }
                }),
        )
}

pub(super) fn menu<E: ContextMenuExt + IntoElement + 'static>(
    element: E,
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    object: ObjectRef,
    panel: WeakEntity<super::HierarchyTreePanel>,
) -> impl IntoElement {
    element.context_menu(move |mut menu, window, cx| {
        menu = crate::ui::compact::menu(menu);
        let Some(entity) = owner.upgrade() else {
            return menu;
        };
        if window.has_active_dialog(cx) {
            return menu;
        }
        if !entity.update(cx, |owner, cx| {
            owner.prepare_property_inputs(document, window, cx)
        }) {
            return menu;
        }
        let state = entity.read(cx);
        if state.modal || state.editor.is_busy() || state.editor.active_id() != Some(document) {
            return menu;
        }
        let Some(doc) = state.editor.document() else {
            return menu;
        };
        let states = doc.object_state_index();
        let selection = state.editor.workspace_selection();
        let objects = if selection.contains(&object) {
            selection.to_vec()
        } else {
            vec![object.clone()]
        };
        let state_objects: Vec<_> = objects
            .iter()
            .filter(|r| r.kind.supports_tree_state() && states.contains(r))
            .cloned()
            .collect();
        let Some(panel_entity) = panel.upgrade() else {
            return menu;
        };
        let hierarchy = panel_entity.read(cx).kind;
        let nodes = doc.structure_tree(hierarchy);
        let selected: HashSet<_> = state_objects.iter().cloned().collect();
        let mut others = Vec::new();
        for node in &nodes {
            collect_other_objects(node, &selected, &mut others);
        }
        for (column, toggle, restrict_others, restore_others) in [
            (
                StateColumn::Visibility,
                t!("editor.toggle_visibility"),
                t!("editor.hide_others"),
                t!("editor.show_others"),
            ),
            (
                StateColumn::Lock,
                t!("editor.toggle_lock"),
                t!("editor.lock_others"),
                t!("editor.unlock_others"),
            ),
        ] {
            for (label, targets, restricted) in [
                (
                    toggle,
                    &state_objects,
                    !column.restricted(states.state(&object)),
                ),
                (restrict_others, &others, true),
                (restore_others, &others, false),
            ] {
                let targets: Vec<_> = targets
                    .iter()
                    .filter(|r| column.restricted(states.state(r)) != restricted)
                    .cloned()
                    .collect();
                let owner = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .disabled(targets.is_empty() || !state.editor.can_edit_tree_state())
                        .on_click(move |_, window, cx| {
                            execute(
                                &owner,
                                document,
                                column.command(targets.clone(), restricted),
                                window,
                                cx,
                            );
                        }),
                );
            }
        }
        for source in &states.state(&object).locked_by {
            let label = t!(
                "editor.locate_lock_source",
                name = doc.object_index().name(source)
            )
            .into_owned();
            let owner = owner.clone();
            let source = source.clone();
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                execute(
                    &owner,
                    document,
                    EditorCommand::SelectObject(source.clone()),
                    window,
                    cx,
                );
            }));
        }
        if state.editor.editing_context() != Some(EditingContext::Modeling) {
            return menu;
        }
        menu = crate::authoring::object_clipboard::append_menu(
            menu.separator(),
            &entity,
            document,
            &object,
            cx,
        );
        if object.kind == ObjectKind::Bone {
            let host = owner.clone();
            let bone = object.id.clone();
            menu = menu.submenu(
                t!("timeline.property_source").into_owned(),
                window,
                cx,
                move |m, w, cx| {
                    crate::panels::timeline::source_picker::bone_sources(
                        m,
                        host.clone(),
                        &bone,
                        w,
                        cx,
                    )
                },
            );
        }
        let creation_selection = if object.kind == zipzi_editor_core::ObjectKind::Slot {
            vec![object.clone()]
        } else {
            objects.clone()
        };
        let menu = super::management::creation_menu(
            menu.separator(),
            panel.clone(),
            Some(document),
            Some(creation_selection),
            window,
            cx,
        );
        let menu = if hierarchy == zipzi_editor_core::HierarchyKind::Bone
            && object.kind != zipzi_editor_core::ObjectKind::Bone
        {
            menu
        } else {
            super::sorting::move_menu(
                menu.separator(),
                owner.clone(),
                document,
                hierarchy.projection(),
                object.clone(),
                cx,
            )
        };
        crate::authoring::object_deletion::append_menu(
            menu,
            owner.clone(),
            zipzi_editor_core::Command {
                id: zipzi_editor_core::CommandId::DeleteObject,
                source: zipzi_editor_core::CommandSource::ContextMenu,
                target: zipzi_editor_core::CommandTarget::Hierarchy {
                    document,
                    projection: hierarchy.projection(),
                },
            },
            &objects,
            cx,
        )
    })
}

fn collect_other_objects(
    node: &TreeNode,
    selected: &HashSet<ObjectRef>,
    others: &mut Vec<ObjectRef>,
) -> bool {
    let object = node.reference();
    let mut contains_selected = object
        .as_ref()
        .is_some_and(|object| selected.contains(object));
    for child in &node.children {
        contains_selected |= collect_other_objects(child, selected, others);
    }
    if !contains_selected
        && node.visible.is_some()
        && let Some(object) = object
    {
        others.push(object);
    }
    contains_selected
}
