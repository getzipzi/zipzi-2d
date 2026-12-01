use super::*;

pub(crate) fn open_resource_destination(
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    context: AuthoringContext,
    source: ObjectRef,
    window: &mut Window,
    cx: &mut App,
) {
    destination::open(
        owner,
        document,
        context,
        PaletteProjection::Parameters,
        vec![source],
        window,
        cx,
    );
}

impl EditorView {
    /// Palette commands are resolved from exact list focus, independently of
    /// the hovered viewport. Inputs and popup controls retain their own keys.
    pub(crate) fn handle_palette_command(
        &mut self,
        command: zipzi_editor_core::Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_focused_input(window, cx) || cx.has_active_drag() {
            return;
        }
        let Some(dock) = &self.dock else {
            return;
        };
        let Some(document) = command
            .document()
            .filter(|id| Some(*id) == self.editor.active_id())
        else {
            return;
        };
        for kind in [
            zipzi_editor_core::PanelKind::AnimationPose,
            zipzi_editor_core::PanelKind::AnimationPhysics,
        ] {
            if dock.displayed(kind, cx)
                && dock.animation_inspectors[&kind]
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            {
                let object = if kind == zipzi_editor_core::PanelKind::AnimationPose {
                    dock.animation_inspectors[&kind]
                        .read(cx)
                        .business_movement_object()
                        .or_else(|| self.editor.active_inspection().and_then(|i| i.object()))
                } else {
                    self.editor.active_inspection().and_then(|i| i.object())
                };
                if let (Some(object), Some(context)) =
                    (object, AuthoringContext::capture(&self.editor))
                {
                    if command.id == zipzi_editor_core::CommandId::PaletteMoveTo {
                        if matches!(
                            object.kind,
                            zipzi_editor_core::ObjectKind::PoseEntry
                                | zipzi_editor_core::ObjectKind::PoseLink
                                | zipzi_editor_core::ObjectKind::PhysicsInput
                                | zipzi_editor_core::ObjectKind::PhysicsOutput
                        ) {
                            self.open_business_destination(context, object, false, window, cx);
                        }
                    } else {
                        let action = zipzi_editor_core::BusinessAction::Step(
                            object,
                            command.id == zipzi_editor_core::CommandId::PaletteMoveDown,
                        );
                        if crate::authoring::business::availability(&self.editor, &action)
                            .is_some_and(|a| a.enabled)
                        {
                            self.run_business_action(context, action, window, cx);
                        }
                    }
                }
                return;
            }
        }
        let mut resource_focus = None;
        for (kind, panel) in [
            (
                zipzi_editor_core::PanelKind::AnimationMotions,
                &dock.animation_motions,
            ),
            (
                zipzi_editor_core::PanelKind::AnimationExpressions,
                &dock.animation_expressions,
            ),
        ] {
            if dock.displayed(kind, cx) && panel.read(cx).focus_handle(cx).is_focused(window) {
                let object = panel.read(cx).movement_object();
                resource_focus = Some(object);
                break;
            }
        }
        if let Some(object) = resource_focus {
            if let (Some(object), Some(context)) = (object, AuthoringContext::capture(&self.editor))
            {
                if command.id == zipzi_editor_core::CommandId::PaletteMoveTo {
                    self.run_animation_action(
                        context,
                        crate::authoring::animation::AnimationAction::MoveTo(object),
                        window,
                        cx,
                    );
                } else {
                    self.run_animation_action(
                        context,
                        crate::authoring::animation::AnimationAction::Step(
                            object,
                            command.id == zipzi_editor_core::CommandId::PaletteMoveDown,
                        ),
                        window,
                        cx,
                    );
                }
            }
            return;
        }
        let doc = self.editor.document().unwrap();
        let (projection, object) = if dock.displayed(zipzi_editor_core::PanelKind::PartsTree, cx)
            && dock.part_tree.read(cx).focus_handle(cx).is_focused(window)
        {
            (
                PaletteProjection::Organization,
                dock.part_tree.read(cx).movement_object(),
            )
        } else if dock.displayed(zipzi_editor_core::PanelKind::Deformers, cx)
            && dock
                .deformer_tree
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        {
            (
                PaletteProjection::Deformation,
                dock.deformer_tree.read(cx).movement_object(),
            )
        } else if dock.displayed(zipzi_editor_core::PanelKind::BoneTree, cx)
            && dock.bone_tree.read(cx).focus_handle(cx).is_focused(window)
        {
            (
                PaletteProjection::Skeleton,
                dock.bone_tree.read(cx).movement_object(),
            )
        } else if dock.displayed(zipzi_editor_core::PanelKind::Parameters, cx)
            && dock.parameters.read(cx).focus_handle(cx).is_focused(window)
        {
            (
                PaletteProjection::Parameters,
                dock.parameters.read(cx).movement_object(),
            )
        } else {
            return;
        };
        let Some(object) = object else {
            return;
        };
        let locate = object.clone();
        let sources = if doc.context().selections.contains(&object) {
            doc.context().selections.clone()
        } else {
            vec![object]
        };
        if command.id == zipzi_editor_core::CommandId::PaletteMoveTo {
            if !self.prepare_property_inputs(document, window, cx) {
                return;
            }
            let Some(context) = AuthoringContext::capture(&self.editor) else {
                return;
            };
            let owner = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                destination::open(owner, document, context, projection, sources, window, cx)
            });
            return;
        }
        if !self.prepare_property_inputs(document, window, cx) {
            return;
        }
        let Some(context) = AuthoringContext::capture(&self.editor) else {
            return;
        };
        let result = self.execute_authoring(context, window, cx, |editor, document| {
            let plan = editor.document().unwrap().plan_palette_steps(
                projection,
                &sources,
                command.id == zipzi_editor_core::CommandId::PaletteMoveDown,
            )?;
            editor.execute_palette_move(document, &plan)
        });
        match result {
            Ok(result) => {
                self.clear_edit_error(cx);
                self.redraw(cx);
                if result.receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
                    self.locate_palette_step(document, projection, locate, window, cx);
                }
            }
            Err(error) => self.set_edit_error(move_error(&error), cx),
        }
    }

    fn locate_palette_step(
        &self,
        document: DocumentId,
        projection: PaletteProjection,
        object: ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.defer_authoring_location(document, object, Some(projection), false, false, window, cx);
    }
}

/// Capture the clicked selection for the destination picker.
pub(in super::super) fn move_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    projection: PaletteProjection,
    object: ObjectRef,
    cx: &App,
) -> gpui_kit::component::menu::PopupMenu {
    use gpui_kit::component::menu::PopupMenuItem;
    let Some(entity) = owner.upgrade() else {
        return menu;
    };
    let state = entity.read(cx);
    if state.editor.active_id() != Some(document) {
        return menu;
    }
    let context = AuthoringContext::capture(&state.editor);
    if object.kind == ObjectKind::Bone {
        let mut menu = menu;
        for (label, duplicate) in [
            (crate::t!("authoring.duplicate_bone_chain"), true),
            (crate::t!("authoring.dissolve_bone"), false),
        ] {
            let owner = owner.clone();
            let bone = object.id.clone();
            let enabled = context.is_some()
                && state
                    .editor
                    .document()
                    .is_some_and(|doc| !doc.object_state(&object).locked());
            menu = menu.item(PopupMenuItem::new(label).disabled(!enabled).on_click(
                move |_, window, cx| {
                    if let (Some(owner), Some(context)) = (owner.upgrade(), context) {
                        owner.update(cx, |view, cx| {
                            let result = view
                                .execute_authoring(context, window, cx, |editor, document| {
                                    if duplicate {
                                        editor.duplicate_bone_subtree(document, &bone)
                                    } else {
                                        editor.dissolve_bone(document, &bone)
                                    }
                                })
                                .and_then(|result| {
                                    if let Some(copy) = result.suggested_selection.first() {
                                        view.editor.execute(
                                            zipzi_editor_core::EditorCommand::SelectObject(
                                                copy.clone(),
                                            ),
                                        )?;
                                    }
                                    Ok(())
                                });
                            view.complete_edit(result, cx);
                        });
                    }
                },
            ));
        }
        return menu.item(
            PopupMenuItem::new(crate::t!("authoring.bone_parent"))
                .disabled(context.is_none())
                .on_click(move |_, window, cx| {
                    open_bone_parent_picker(owner.clone(), object.clone(), window, cx);
                }),
        );
    }
    let sources = state
        .editor
        .document()
        .map(|doc| {
            if doc.context().selections.contains(&object) {
                doc.context().selections.clone()
            } else {
                vec![object]
            }
        })
        .unwrap_or_default();
    menu.item(
        PopupMenuItem::new(crate::t!("authoring.move_to"))
            .action(Box::new(crate::actions::RunCommand::new(
                zipzi_editor_core::CommandId::PaletteMoveTo,
            )))
            .disabled(context.is_none())
            .on_click(move |_, window, cx| {
                if let Some(context) = context {
                    let owner = owner.clone();
                    let sources = sources.clone();
                    window.defer(cx, move |window, cx| {
                        destination::open(owner, document, context, projection, sources, window, cx)
                    });
                }
            }),
    )
}

fn open_bone_parent_picker(
    owner: WeakEntity<EditorView>,
    bone: ObjectRef,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = owner.upgrade() else {
        return;
    };
    let state = entity.read(cx);
    let Some(context) = AuthoringContext::capture(&state.editor) else {
        return;
    };
    let Some(document) = state.editor.active_id() else {
        return;
    };
    window.defer(cx, move |window, cx| {
        destination::open(
            owner,
            document,
            context,
            PaletteProjection::Deformation,
            vec![bone],
            window,
            cx,
        );
    });
}
