use super::{Harness, document_fixture, setup_with_document};
use gpui_kit::{
    AppContext as _, MouseButton, TestAppContext,
    test::{ClickOptions, TestWindowExt},
};
use zipzi_editor_core::{CommandId, Document, EditorCommand, ObjectKind, ObjectRef};

pub(super) fn choose(h: &Harness, label: &str, cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let index = (0..24usize)
            .find(|index| {
                window
                    .within("popup-menu")
                    .try_find(*index)
                    .is_some_and(|item| item.label() == Some(label))
            })
            .expect(label);
        assert_ne!(
            window.within("popup-menu").find(index).disabled(),
            Some(true)
        );
        window.within("popup-menu").click(index, cx);
    })
    .unwrap();
    cx.run_until_parked();
    super::settle_object_deletion(h, cx);
}
pub(super) fn find_node<'a>(
    nodes: &'a [zipzi_editor_core::TreeNode],
    object: &ObjectRef,
) -> Option<&'a zipzi_editor_core::TreeNode> {
    nodes.iter().find_map(|node| {
        if node.reference().as_ref() == Some(object) {
            Some(node)
        } else {
            find_node(&node.children, object)
        }
    })
}
fn inspected(h: &Harness, cx: &TestAppContext) -> ObjectRef {
    h.view.read_with(cx, |view, _| {
        view.editor
            .document()
            .unwrap()
            .context()
            .inspected
            .clone()
            .unwrap()
    })
}
fn id(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

#[gpui_kit::test]
fn row_creation_captures_the_existing_multi_selection(cx: &mut TestAppContext) {
    let mut document = Document::new_blank().unwrap();
    let mut meshes = Vec::new();
    for name in ["First", "Middle", "Last", "Tail"] {
        let plan = document
            .plan_scene_object_creation(zipzi_editor_core::SceneObjectType::Mesh, name.into(), &[])
            .unwrap();
        meshes.push(
            document
                .execute_scene_object_creation(&plan)
                .unwrap()
                .suggested_selection[0]
                .clone(),
        );
    }
    document
        .select_objects(vec![meshes[2].clone(), meshes[0].clone()])
        .unwrap();
    let h = setup_with_document(cx, document, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_options(
            format!("parts-item-Mesh:{}", meshes[0].id),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .context()
                .selections,
            [meshes[2].clone(), meshes[0].clone()]
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        // Changing selection while the menu is open must not change its sources.
        h.view.update(cx, |view, _| {
            view.editor
                .execute(EditorCommand::SelectObject(meshes[1].clone()))
                .unwrap();
        });
    })
    .unwrap();
    choose(&h, "New Mesh", cx);
    let created = inspected(&h, cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let children = &doc.part_tree()[0].children;
        assert_eq!(
            children.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            [
                &meshes[0].id,
                &meshes[1].id,
                &meshes[2].id,
                &created.id,
                &meshes[3].id
            ]
        );
        assert_eq!(doc.history_lengths(), (5, 0));
    });
}

#[gpui_kit::test]
fn toolbar_creation_leaves_name_unfocused_and_rename_has_separate_history(cx: &mut TestAppContext) {
    let h = setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    cx.update_window(h.window, |_, window, cx| {
        window.click("parts-tree-create", cx)
    })
    .unwrap();
    choose(&h, "New Part", cx);
    let part = inspected(&h, cx);
    assert_eq!(part.kind, ObjectKind::Part);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(format!("parts-item-Part:{}", part.id))
                .visible()
        );
        assert!(window.find("property-input-name").visible());
        window.input("Ignored", cx);
        window.press("enter", cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .object_index()
                .name(&part),
            "Part"
        );
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("Character", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.object_index().name(&part), "Character");
        assert_eq!(doc.history_lengths(), (2, 0));
    });
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            window.focus(&view.focus, cx);
            view.run_command(CommandId::Undo, window, cx);
            assert_eq!(
                view.editor.document().unwrap().object_index().name(&part),
                "Part"
            );
            view.run_command(CommandId::Undo, window, cx);
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .object_index()
                    .get(&part)
                    .is_none()
            );
            view.run_command(CommandId::Redo, window, cx);
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .object_index()
                    .get(&part)
                    .is_some()
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn row_creation_uses_clicked_container_instead_of_current_selection(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    document
        .navigate(ObjectRef::new(ObjectKind::Part, id(101)))
        .unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_options(
            format!("parts-item-Part:{}", id(102)),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    choose(&h, "New Mesh", cx);
    let object = inspected(&h, cx);
    assert_eq!(object.kind, ObjectKind::Mesh);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let tree = doc.part_tree();
        let body = tree.iter().find(|node| node.id == id(102)).unwrap();
        assert_eq!(body.children[0].id, object.id);
        assert_eq!(doc.history_lengths(), (1, 0));
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(format!("parts-item-Mesh:{}", object.id))
                .visible()
        );
        assert!(window.find("property-input-name").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn filtered_creation_reveals_new_item_and_ancestors_without_clearing_conditions(
    cx: &mut TestAppContext,
) {
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    document
        .navigate(ObjectRef::new(ObjectKind::Part, id(103)))
        .unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update_window(h.window, |_, window, cx| {
        window.click("parts-tree-search", cx);
        window.input("no existing match", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.click("parts-tree-filter", cx);
        window.click("tree-kind-Mesh", cx);
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.find("parts-tree-empty").visible());
        window.click("parts-tree-create", cx);
    })
    .unwrap();
    choose(&h, "New Mesh", cx);
    let object = inspected(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("parts-tree-search").value(),
            Some("no existing match")
        );
        assert!(
            window
                .find(format!("parts-item-Part:{}", id(101)))
                .visible()
        );
        assert!(
            window
                .find(format!("parts-item-Part:{}", id(103)))
                .visible()
        );
        assert!(
            window
                .find(format!("parts-item-Mesh:{}", object.id))
                .visible()
        );
        assert!(window.find("tree-created-item").visible());
        window.click("parts-tree-filter", cx);
        assert_eq!(window.find("tree-kind-Mesh").checked(), Some(false));
        window.press("escape", cx);
        window.click(format!("parts-item-Part:{}", id(103)), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.try_find("tree-created-item").is_none());
        assert!(window.find("parts-tree-empty").visible());
        assert_eq!(
            window.find("parts-tree-search").value(),
            Some("no existing match")
        );
        window.click("parts-tree-clear", cx);
        assert!(
            window
                .find(format!("parts-item-Mesh:{}", object.id))
                .visible()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn menu_feedback_explains_locked_creation_without_publication(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    document
        .set_objects_locked(&[ObjectRef::new(ObjectKind::Part, id(101))], true)
        .unwrap();
    let history = document.history_lengths();
    let h = setup_with_document(cx, document, assets);
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_options(
            format!("parts-item-Part:{}", id(103)),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let index = (0..24usize)
            .find(|index| {
                window
                    .within("popup-menu")
                    .try_find(*index)
                    .is_some_and(|item| item.label().is_some_and(|label| label == "New Mesh"))
            })
            .expect("locked creation reason");

        window.within("popup-menu").click(index, cx);
        assert!(h.view.read(cx).feedback.message.starts_with("Unlock"));
        assert!(h.view.read(cx).feedback.error.is_none());
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), history)
    });
}

#[gpui_kit::test]
fn open_creation_menu_cannot_execute_after_document_version_changes(cx: &mut TestAppContext) {
    let h = setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    cx.update_window(h.window, |_, window, cx| {
        window.click("parts-tree-create", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::CreateParameter(
                zipzi_editor_core::NewParameter::default(),
            ));
            view.complete_edit(result, cx);
        });
    })
    .unwrap();
    choose(&h, "New Part", cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert!(
            doc.part_tree()
                .iter()
                .all(|node| node.kind != zipzi_editor_core::TreeNodeKind::Part)
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn offscreen_is_absent_from_creation_menu_and_toolbar_dispatches_scene_types(
    cx: &mut TestAppContext,
) {
    let h = setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_options(
            "parts-tree-root-drop",
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        assert!(!(0..8usize).any(|index| {
            window
                .within("popup-menu")
                .try_find(index)
                .is_some_and(|item| item.label().is_some_and(|label| label == "New Offscreen"))
        }));
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            (0, 0)
        );
    })
    .unwrap();
    choose(&h, "New Part", cx);
    let part = inspected(&h, cx);
    use zipzi_editor_core::TreeNodeKind as K;
    for (offset, (label, kind)) in [
        ("New Mesh", K::Mesh),
        ("New Warp", K::WarpDeformer),
        ("New Rotation", K::RotationDeformer),
        ("New Bone", K::Skeletal(zipzi_editor_core::ObjectKind::Bone)),
    ]
    .into_iter()
    .enumerate()
    {
        cx.update_window(h.window, |_, window, cx| {
            h.view.update(cx, |view, cx| {
                let result = view.editor.execute(EditorCommand::Navigate(part.clone()));
                view.complete_edit(result, cx);
            });
            window.click("parts-tree-create", cx);
        })
        .unwrap();
        choose(&h, label, cx);
        let created = inspected(&h, cx);
        h.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            let tree = doc.part_tree();
            let owner = tree.iter().find(|node| node.id == part.id).unwrap();
            assert_eq!(find_node(&owner.children, &created).unwrap().kind, kind);
            assert_eq!(doc.history_lengths(), (offset + 2, 0));
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        });
    }
}

#[gpui_kit::test]
fn parts_header_creates_a_part_through_new_object_and_reports_a_locked_parent(
    cx: &mut TestAppContext,
) {
    let (mut document, assets) = document_fixture::sample_document_with_parts().unwrap();
    let parent = ObjectRef::new(ObjectKind::Part, id(101));
    document.navigate(parent.clone()).unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.try_find("parts-tree-new-part").is_none());
        let toolbar = window.find("parts-panel-toolbar").bounds();
        let button = window.find("parts-tree-create").bounds();
        assert!(button.top() >= toolbar.top() && button.bottom() <= toolbar.bottom());
        super::create_panel_object(window, "parts-tree-create", 0, cx);
    })
    .unwrap();
    cx.run_until_parked();
    let created = inspected(&h, cx);
    assert_eq!(created.kind, ObjectKind::Part);
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        let tree = d.part_tree();
        let parent = tree.iter().find(|node| node.id == parent.id).unwrap();
        assert!(parent.children.iter().any(|node| node.id == created.id));
        assert_eq!(d.history_lengths(), (1, 0));
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("Header part", cx);
        window.press("enter", cx);
        h.view.update(cx, |v, cx| {
            assert_eq!(
                v.editor.document().unwrap().object_index().name(&created),
                "Header part"
            );
            v.editor
                .execute(EditorCommand::SetObjectsLocked {
                    objects: vec![created.clone()],
                    locked: true,
                })
                .unwrap();
            v.redraw(cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        super::create_panel_object(window, "parts-tree-create", 0, cx);
        h.view.read_with(cx, |v, _| {
            assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0));
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn tree_deletion_uses_captured_multi_selection_and_can_cancel_review(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut d = Document::new_blank().unwrap();
    let mut objects = vec![];
    for name in ["First", "Second", "Retained"] {
        let plan = d
            .plan_scene_object_creation(zipzi_editor_core::SceneObjectType::Mesh, name.into(), &[])
            .unwrap();
        objects.push(
            d.execute_scene_object_creation(&plan)
                .unwrap()
                .suggested_selection[0]
                .clone(),
        );
    }
    d.select_objects(objects[..2].to_vec()).unwrap();
    let h = setup_with_document(cx, d, tempfile::tempdir().unwrap());
    for cancel in [true, false] {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.click_with_options(
                format!("parts-item-Mesh:{}", objects[0].id),
                ClickOptions::new().with_button(MouseButton::Right),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.window, |_, _, cx| {
            h.view.update(cx, |view, _| {
                view.editor
                    .execute(EditorCommand::SelectObject(objects[2].clone()))
                    .unwrap();
            });
        })
        .unwrap();
        choose(&h, "Delete Object", cx);
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("tree-deletion-dialog").visible());
            window.click(
                if cancel {
                    "tree-deletion-cancel"
                } else {
                    "tree-deletion-submit"
                },
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        h.view.read_with(cx, |view, _| {
            let d = view.editor.document().unwrap();
            for object in &objects[..2] {
                assert_eq!(d.object_index().get(object).is_some(), cancel);
            }
            assert!(d.object_index().get(&objects[2]).is_some());
            assert_eq!(d.history_lengths(), (if cancel { 3 } else { 4 }, 0));
        });
        if cancel {
            cx.update_window(h.window, |_, _, cx| {
                h.view.update(cx, |view, _| {
                    view.editor
                        .execute(EditorCommand::SelectObjects(objects[..2].to_vec()))
                        .unwrap();
                });
            })
            .unwrap();
        }
    }
}

fn deletion_fixture(cx: &mut TestAppContext) -> (Harness, ObjectRef) {
    let mut d = Document::new_blank().unwrap();
    let plan = d
        .plan_scene_object_creation(
            zipzi_editor_core::SceneObjectType::Mesh,
            "Delete me".into(),
            &[],
        )
        .unwrap();
    let mesh = d
        .execute_scene_object_creation(&plan)
        .unwrap()
        .suggested_selection[0]
        .clone();
    d.select_object(mesh.clone()).unwrap();
    (
        setup_with_document(cx, d, tempfile::tempdir().unwrap()),
        mesh,
    )
}

#[gpui_kit::test]
fn object_deletion_shortcut_protects_text_and_uses_tree_focus(cx: &mut TestAppContext) {
    let (h, mesh) = deletion_fixture(cx);
    cx.update_window(h.window, |_, window, cx| {
        window.click("parts-tree-search", cx);
        window.hover("canvas-body", cx);
        window.press("backspace", cx);
        assert!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .object_index()
                .get(&mesh)
                .is_some()
        );
        window.click(format!("parts-item-Mesh:{}", mesh.id), cx);
        window.hover("canvas-body", cx);
        window.press("delete", cx);
    })
    .unwrap();
    cx.run_until_parked();
    super::settle_object_deletion(&h, cx);
    h.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(document.object_index().get(&mesh).is_some());
        assert_eq!(document.history_lengths(), (1, 0));
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("tree-deletion-dialog").visible());
        window.click("tree-deletion-submit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        assert!(
            view.editor
                .document()
                .unwrap()
                .object_index()
                .get(&mesh)
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn object_deletion_viewport_shortcuts_and_context_menu_share_behavior(cx: &mut TestAppContext) {
    for key in [Some("backspace"), Some("delete"), None] {
        let (h, mesh) = deletion_fixture(cx);
        cx.update_window(h.window, |_, window, cx| {
            window.click("canvas-body", cx);
            h.view.update(cx, |view, _| {
                view.editor
                    .execute(EditorCommand::SelectObject(mesh.clone()))
                    .unwrap();
            });
            window.render_frame(cx);
            if let Some(key) = key {
                window.press(key, cx);
            } else {
                window.click_with_options(
                    "canvas-body",
                    ClickOptions::new().with_button(MouseButton::Right),
                    cx,
                );
            }
        })
        .unwrap();
        if key.is_none() {
            choose(&h, "Delete Object", cx);
        }
        cx.run_until_parked();
        super::settle_object_deletion(&h, cx);
        h.view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            assert!(document.object_index().get(&mesh).is_some());
            assert_eq!(document.history_lengths(), (1, 0));
        });
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("tree-deletion-dialog").visible());
            window.click("tree-deletion-submit", cx);
        })
        .unwrap();
        cx.run_until_parked();
        h.view.read_with(cx, |view, _| {
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .object_index()
                    .get(&mesh)
                    .is_none()
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), (2, 0));
        });
    }
}

#[gpui_kit::test]
fn object_deletion_ready_review_can_recalculate_and_cancel_without_mutation(
    cx: &mut TestAppContext,
) {
    for cancel_with_enter in [false, true] {
        let (h, mesh) = deletion_fixture(cx);
        cx.update_window(h.window, |_, window, cx| {
            window.click(format!("parts-item-Mesh:{}", mesh.id), cx);
            window.press("delete", cx);
        })
        .unwrap();
        cx.run_until_parked();
        super::settle_object_deletion(&h, cx);
        h.view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            assert!(document.object_index().get(&mesh).is_some());
            assert_eq!(document.history_lengths(), (1, 0));
        });
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("tree-deletion-dialog").visible());
            window.press("delete", cx);
            window.press("backspace", cx);
            if cancel_with_enter {
                // A ready single-object plan still starts with Cancel focused.
                window.press("enter", cx);
            } else {
                window.click("deletion-details", cx);
                window.render_frame(cx);
                window.click("deletion-review", cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
        if !cancel_with_enter {
            super::settle_object_deletion(&h, cx);
            h.view.read_with(cx, |view, _| {
                let document = view.editor.document().unwrap();
                assert!(document.object_index().get(&mesh).is_some());
                assert_eq!(document.history_lengths(), (1, 0));
            });
            cx.update_window(h.window, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.find("tree-deletion-dialog").visible());
                window.click("tree-deletion-cancel", cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("tree-deletion-dialog").is_none());
        })
        .unwrap();
        h.view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            assert!(document.object_index().get(&mesh).is_some());
            assert_eq!(document.history_lengths(), (1, 0));
        });
    }
}

#[gpui_kit::test]
fn object_deletion_preview_uses_names_and_keeps_technical_details_optional(
    cx: &mut TestAppContext,
) {
    let (h, mesh) = deletion_fixture(cx);
    cx.update_window(h.window, |_, window, cx| {
        window.click(format!("parts-item-Mesh:{}", mesh.id), cx);
        window.press("delete", cx);
    })
    .unwrap();
    cx.run_until_parked();
    super::settle_object_deletion(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("deletion-summary-title").label(),
            Some("Delete “Delete me”?")
        );
        assert_eq!(window.find("tree-deletion-submit").label(), Some("Delete"));
        assert!(window.try_find(("deletion-row", 0usize)).is_none());
        assert!(window.try_find(("deletion-row-id", 0usize)).is_none());
        assert!(window.try_find("deletion-technical-tabs").is_none());
        assert!(window.try_find("deletion-review").is_none());
        assert!(window.try_find("deletion-next").is_none());
        window.click("deletion-details", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("deletion-row-id", 0usize)).label(),
            Some(mesh.id.as_str())
        );
        assert!(window.find(("deletion-row-id", 0usize)).visible());
        assert_eq!(
            window.find("deletion-review").label(),
            Some("Recheck impact")
        );
        window.click("deletion-details", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("deletion-row-id", 0usize)).is_none());
        assert!(window.try_find("deletion-review").is_none());
        window.click("tree-deletion-cancel", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(document.object_index().get(&mesh).is_some());
        assert_eq!(document.history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn object_deletion_scope_choice_preserves_children_until_confirmed(cx: &mut TestAppContext) {
    let mut document = Document::new_blank().unwrap();
    let plan = document
        .plan_scene_object_creation(
            zipzi_editor_core::SceneObjectType::Part,
            "Eye group".into(),
            &[],
        )
        .unwrap();
    let part = document
        .execute_scene_object_creation(&plan)
        .unwrap()
        .suggested_selection[0]
        .clone();
    let plan = document
        .plan_scene_object_creation(
            zipzi_editor_core::SceneObjectType::Mesh,
            "Highlight".into(),
            &[part.clone()],
        )
        .unwrap();
    let mesh = document
        .execute_scene_object_creation(&plan)
        .unwrap()
        .suggested_selection[0]
        .clone();
    let h = setup_with_document(cx, document, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_options(
            format!("parts-item-Part:{}", part.id),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    choose(&h, "Delete Object", cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("deletion-scope", 0usize)).label(),
            Some("Keep child objects")
        );
        // Scope choices remain reachable from the initial Cancel focus and
        // activate through the same button keyboard behavior as other controls.
        for _ in 0..32 {
            if window.find(("deletion-scope", 0usize)).focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(
            window.find(("deletion-scope", 0usize)).focused(),
            Some(true)
        );
        window.press("space", cx);
    })
    .unwrap();
    cx.run_until_parked();
    super::settle_object_deletion(&h, cx);
    h.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(document.object_index().get(&part).is_some());
        assert!(document.object_index().get(&mesh).is_some());
        assert_eq!(document.history_lengths(), (2, 0));
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("deletion-scope-current", 0usize)).label(),
            Some("Keep child objects")
        );
        window.click("tree-deletion-submit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.update(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(document.object_index().get(&part).is_none());
        assert!(document.object_index().get(&mesh).is_some());
        assert_eq!(document.history_lengths(), (3, 0));
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert!(
            view.editor
                .document()
                .unwrap()
                .object_index()
                .get(&part)
                .is_some()
        );
    });
}

#[gpui_kit::test]
fn object_deletion_reviews_mask_cleanup_and_undo_restores_the_reference(cx: &mut TestAppContext) {
    use zipzi_sdk::{SceneField as F, SceneFieldValue as V};
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut document = Document::new_blank().unwrap();
    let mut objects = vec![];
    for name in ["Mask source", "Retained consumer"] {
        let plan = document
            .plan_scene_object_creation(zipzi_editor_core::SceneObjectType::Mesh, name.into(), &[])
            .unwrap();
        objects.push(
            document
                .execute_scene_object_creation(&plan)
                .unwrap()
                .suggested_selection[0]
                .clone(),
        );
    }
    let address = document
        .scene_field_address(&objects[1].id, F::Masks)
        .unwrap();
    let plan = document
        .plan_scene_field_patch(&address, V::Masks(vec![objects[0].id.clone()]), false)
        .unwrap();
    document.execute_scene_authoring(&plan).unwrap();
    let h = setup_with_document(cx, document, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click_with_options(
            format!("parts-item-Mesh:{}", objects[0].id),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    choose(&h, "Delete Object", cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("tree-deletion-dialog").visible());
        assert_ne!(window.find("tree-deletion-submit").disabled(), Some(true));
        window.click("tree-deletion-submit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(document.object_index().get(&objects[0]).is_none());
        assert!(document.object_index().get(&objects[1]).is_some());
        assert_eq!(
            document
                .scene_field_address(&objects[1].id, F::Masks)
                .unwrap()
                .value,
            V::Masks(vec![])
        );
        assert_eq!(document.history_lengths(), (4, 0));
        assert!(view.feedback.error.is_none());
    });
    h.view.update(cx, |view, cx| {
        view.editor.execute(EditorCommand::Undo).unwrap();
        let document = view.editor.document().unwrap();
        assert_eq!(
            document
                .scene_field_address(&objects[1].id, F::Masks)
                .unwrap()
                .value,
            V::Masks(vec![objects[0].id.clone()])
        );
        view.redraw(cx);
    });
}

#[gpui_kit::test]
fn object_clipboard_shortcuts_preserve_text_focus_and_select_the_pasted_row(
    cx: &mut TestAppContext,
) {
    let (h, mesh) = deletion_fixture(cx);
    cx.update_window(h.window, |_, window, cx| {
        crate::keybindings::reset(cx).unwrap();
        window.click("parts-tree-search", cx);
        window.hover("canvas-body", cx);
        window.press("secondary-c", cx);
        assert_eq!(h.view.read(cx).editor.object_clipboard_count(), 0);
        window.click(format!("parts-item-Mesh:{}", mesh.id), cx);
        window.hover("canvas-body", cx);
        window.press("secondary-c", cx);
        assert_eq!(h.view.read(cx).editor.object_clipboard_count(), 1);
        window.press("secondary-v", cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.document().unwrap().history_lengths(), (2, 0));
        let copy = editor.workspace_selection()[0].clone();
        assert_ne!(copy, mesh);
        assert_eq!(copy.kind, ObjectKind::Mesh);
        assert!(
            window
                .find(format!("parts-item-Mesh:{}", copy.id))
                .visible()
        );
        window.press("secondary-z", cx);
        assert_eq!(h.view.read(cx).editor.workspace_selection(), [mesh]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn object_clipboard_row_menu_keeps_the_explicit_multi_selection(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut doc = Document::new_blank().unwrap();
    let mut objects = vec![];
    for name in ["A", "B", "C"] {
        let plan = doc
            .plan_scene_object_creation(zipzi_editor_core::SceneObjectType::Mesh, name.into(), &[])
            .unwrap();
        objects.push(
            doc.execute_scene_object_creation(&plan)
                .unwrap()
                .suggested_selection[0]
                .clone(),
        );
    }
    doc.select_objects(objects[0..2].to_vec()).unwrap();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    for (row, label, count) in [(0, "Copy Selection (2)", 2), (2, "Copy Selection (1)", 1)] {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.click_with_options(
                format!("parts-item-Mesh:{}", objects[row].id),
                ClickOptions::new().with_button(MouseButton::Right),
                cx,
            );
        })
        .unwrap();
        choose(&h, label, cx);
        h.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.object_clipboard_count(), count);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (3, 0));
            assert_eq!(view.editor.workspace_selection(), &objects[..2]);
        });
    }
}

#[gpui_kit::test]
fn object_clipboard_skin_menu_preserves_default_and_reuses_candidates(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let original = doc.skeletal_document();
    let skin = &original.skin_order()[0];
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::Skins, None, window, cx);
        });
        window.render_frame(cx);
        window.right_click(format!("Skins-{skin}"), cx);
    })
    .unwrap();
    choose(&h, "Duplicate", cx);
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let state = view.editor.document().unwrap().skeletal_document();
        assert_eq!(state.skin_order().len(), original.skin_order().len() + 1);
        let copy = &state.skin_order()[1];
        assert_eq!(
            state.skin(copy).unwrap().entries,
            original.skin(skin).unwrap().entries
        );
        assert_eq!(state.skin_settings(), original.skin_settings());
        assert_eq!(
            view.editor.workspace_selection(),
            &[ObjectRef::new(ObjectKind::Skin, copy)]
        );
        assert_eq!(view.editor.object_clipboard_count(), 0);
    });
}

#[gpui_kit::test]
fn object_clipboard_relations_menu_appends_metadata_to_the_chosen_group(cx: &mut TestAppContext) {
    use zipzi_sdk::{ReferenceCollection, ReferenceEdit};
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut doc = Document::new_blank().unwrap();
    let id = || uuid::Uuid::new_v4().to_string();
    let source = id();
    let target = id();
    let member = id();
    for edit in [
        ReferenceEdit::CreateModelParameterGroup {
            id: source.clone(),
            name: "EyeBlink".into(),
            before: None,
        },
        ReferenceEdit::CreateModelParameterGroup {
            id: target.clone(),
            name: "LipSync".into(),
            before: None,
        },
        ReferenceEdit::CreateMember {
            id: member.clone(),
            collection: ReferenceCollection::ModelParameterMembers {
                group_id: source.clone(),
            },
            before: None,
        },
    ] {
        let plan = doc.plan_reference_authoring(edit).unwrap();
        doc.execute_reference_authoring(&plan).unwrap();
    }
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    let right_click = |row: ObjectRef, cx: &mut TestAppContext| {
        cx.update_window(h.window, |_, window, cx| {
            h.view.update(cx, |view, cx| {
                view.editor
                    .execute(EditorCommand::SelectObjects(vec![row]))
                    .unwrap();
                view.dock.as_ref().unwrap().show(
                    zipzi_editor_core::PanelKind::Relations,
                    None,
                    window,
                    cx,
                );
                view.redraw(cx);
            });
            window.render_frame(cx);
            window.right_click("relations-identity", cx);
        })
        .unwrap();
    };
    right_click(
        ObjectRef::new(ObjectKind::ModelParameterMember, &member),
        cx,
    );
    choose(&h, "Copy Selection (1)", cx);
    right_click(ObjectRef::new(ObjectKind::ModelParameterGroup, &target), cx);
    choose(&h, "Paste into “LipSync”", cx);
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let state = view.editor.document().unwrap().skeletal_document();
        let group = state.model_parameter_group(&target).unwrap();
        assert_eq!(group.parameters.len(), 1);
        assert_ne!(group.parameters[0].id, member);
        assert_eq!(
            view.editor.workspace_selection()[0].id,
            group.parameters[0].id
        );
        assert_eq!(
            state.model_parameter_group(&source).unwrap().parameters[0].id,
            member
        );
    });
}

#[gpui_kit::test]
fn object_clipboard_part_menu_copies_only_the_offscreen(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (doc, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let face = document_fixture::object(ObjectKind::Part, 101);
    let body = document_fixture::object(ObjectKind::Part, 102);
    let h = setup_with_document(cx, doc, assets);
    for (part, label) in [
        (&face, "Copy Offscreen Only"),
        (&body, "Paste Offscreen into “Body”"),
    ] {
        cx.update_window(h.window, |_, w, cx| {
            w.render_frame(cx);
            w.right_click(format!("parts-item-Part:{}", part.id), cx);
        })
        .unwrap();
        choose(&h, label, cx);
    }
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let doc = view.editor.document().unwrap();
        let state = doc.skeletal_document();
        assert_eq!(doc.history_lengths(), (1, 0));
        assert_eq!(state.part_order().len(), 3);
        let copy = state.offscreen_for_part(&body.id).unwrap();
        assert_ne!(state.offscreen_for_part(&face.id).unwrap().id, copy.id);
        assert_eq!(
            view.editor.workspace_selection(),
            [ObjectRef::new(ObjectKind::Offscreen, &copy.id)]
        );
    });
}

#[gpui_kit::test]
fn object_clipboard_bone_tree_pastes_under_the_named_bone(cx: &mut TestAppContext) {
    use zipzi_editor_core::{PanelKind, SceneObjectType as T};
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut doc = Document::new_blank().unwrap();
    let mut create = |kind, name: &str, parent: &[ObjectRef]| {
        let plan = doc
            .plan_scene_object_creation(kind, name.into(), parent)
            .unwrap();
        doc.execute_scene_object_creation(&plan)
            .unwrap()
            .suggested_selection[0]
            .clone()
    };
    let part = create(T::Part, "Actor", &[]);
    let source = create(T::Bone, "Source", std::slice::from_ref(&part));
    let parent = create(T::Bone, "Target", &[part]);
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::BoneTree, None, window, cx)
        });
        window.render_frame(cx);
        window.click(format!("bone-label-{}", source.id), cx);
        window.press("secondary-c", cx);
        window.render_frame(cx);
        window.right_click(format!("bone-item-Skeletal(Bone):{}", parent.id), cx);
    })
    .unwrap();
    choose(&h, "Paste as Child of “Target” (Keep Setup Pose)", cx);
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let state = view.editor.document().unwrap().skeletal_document();
        let copy = &view.editor.workspace_selection()[0];
        assert_eq!(state.bone_order().len(), 3);
        assert_eq!(
            state.bone(&copy.id).unwrap().parent_id.as_ref(),
            Some(&parent.id)
        );
        assert_eq!(state.bone(&source.id).unwrap().parent_id, None);
    });
}

#[gpui_kit::test]
fn object_clipboard_distribution_waits_for_confirmation_and_undoes_once(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut doc = Document::new_blank().unwrap();
    let mut create = |kind, name: &str| {
        let plan = doc
            .plan_scene_object_creation(kind, name.into(), &[])
            .unwrap();
        doc.execute_scene_object_creation(&plan)
            .unwrap()
            .suggested_selection[0]
            .clone()
    };
    use zipzi_editor_core::SceneObjectType as T;
    let mesh = create(T::Mesh, "Mesh");
    let targets = vec![create(T::Part, "A"), create(T::Part, "B")];
    doc.select_objects(targets.clone()).unwrap();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    h.view.update(cx, |v, _| {
        v.editor
            .copy_objects(v.editor.active_id().unwrap(), &[mesh])
            .unwrap();
    });
    for answer in ["Cancel", "Continue Paste"] {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(format!("parts-item-Part:{}", targets[1].id), cx);
        })
        .unwrap();
        choose(&h, "Paste Separately into Each Target…", cx);
        h.view.read_with(cx, |v, _| {
            assert_eq!(v.editor.workspace_selection(), targets);
            assert_eq!(
                v.editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .mesh_order()
                    .len(),
                1
            );
        });
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
    }
    h.view.update(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        assert_eq!(v.editor.workspace_selection().len(), 2);
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .mesh_order()
                .len(),
            3
        );
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(v.editor.workspace_selection(), targets);
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .mesh_order()
                .len(),
            1
        );
    });
}

#[gpui_kit::test]
fn object_clipboard_drawing_menu_copies_members_in_drawing_order(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (doc, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let face = document_fixture::object(ObjectKind::Part, 101);
    let body = document_fixture::object(ObjectKind::Part, 102);
    // Organization moves left both meshes in the root drawing group.
    // Only Eyes belongs to Face's drawing list. Its own mesh follows Eyes.
    let original = doc.skeletal_document();
    let source = original
        .resolved_drawing_groups()
        .into_iter()
        .find(|g| g.owner == face.id)
        .unwrap();
    assert_eq!(
        source.items,
        [document_fixture::object(ObjectKind::Part, 103).id]
    );
    let h = setup_with_document(cx, doc, assets);
    for (row, label) in [
        (&face, "Copy Drawing Group Contents"),
        (&body, "Paste Drawing Group Contents into “Body”"),
    ] {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(format!("parts-item-Part:{}", row.id), cx);
        })
        .unwrap();
        choose(&h, label, cx);
    }
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let doc = v.editor.document().unwrap();
        let state = doc.skeletal_document();
        assert_eq!(state.part_order().len(), 4);
        assert_eq!(state.mesh_order().len(), 3);
        let groups = state.resolved_drawing_groups();
        assert_eq!(
            groups.iter().find(|g| g.owner == face.id).unwrap().items,
            source.items
        );
        let members = &groups.iter().find(|g| g.owner == body.id).unwrap().items;
        let selected = v.editor.workspace_selection();
        assert_eq!(members, &[selected[0].id.clone()]);
        assert_eq!(state.part(&members[0]).unwrap().parent_id, body.id);
        assert_eq!(
            state
                .mesh_order()
                .iter()
                .filter(|id| state.mesh(id).unwrap().part_id == members[0])
                .count(),
            1
        );
    });
}

#[gpui_kit::test]
fn object_clipboard_skin_range_keeps_the_clicked_primary(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut doc = Document::new_blank().unwrap();
    for name in ["Morning", "Evening", "Night"] {
        let plan = doc
            .plan_scene_object_creation(zipzi_editor_core::SceneObjectType::Skin, name.into(), &[])
            .unwrap();
        doc.execute_scene_object_creation(&plan).unwrap();
    }
    let skins = doc.skeletal_document().skin_order().to_vec();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::Skins, None, w, cx);
        });
        w.render_frame(cx);
        w.click(format!("Skins-{}", skins[2]), cx);
        w.click_with_modifiers(
            format!("Skins-{}", skins[0]),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        let selection = h.view.read(cx).editor.workspace_selection();
        assert_eq!(selection.len(), 3);
        assert_eq!(selection.last().unwrap().id, skins[0]);
        w.right_click(format!("Skins-{}", skins[1]), cx);
    })
    .unwrap();
    choose(&h, "Copy Selection (3)", cx);
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.object_clipboard_count(), 3);
        assert_eq!(
            view.editor.workspace_selection().last().unwrap().id,
            skins[0]
        );
    });
}
