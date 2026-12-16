use super::{Harness, properties::fill, setup_with_document};
use crate::actions::RunCommand;
use gpui_kit::{
    AppContext as _, InputEvent as _, KeyDownEvent, Keystroke, OwnedMenuItem, TestAppContext,
    test::TestWindowExt,
};
use zipzi_editor_core::{
    CommandId as C, CommandSource, Document, EditorCommand, ObjectKind as K, ObjectRef,
    ShortcutOverride, ShortcutOverrides,
};

fn blank(cx: &mut TestAppContext) -> Harness {
    setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    )
}

#[gpui_kit::test]
fn scene_creation_retains_invalid_input_feedback(cx: &mut TestAppContext) {
    let h = blank(cx);
    invoke(&h, C::CreateMesh, CommandSource::Direct, cx);
    let mesh = inspected(&h, cx);
    fill(&h, "property-input-name", "   ", cx);
    invoke(&h, C::CreateMesh, CommandSource::Direct, cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.layers().len(), 2);
        assert_eq!(doc.history_lengths(), (2, 0));
        assert_eq!(doc.object_index().name(&mesh), "Mesh");
        assert!(
            view.feedback.error.is_some(),
            "invalid text must be explained after creating"
        );
    });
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
fn invoke(h: &Harness, id: C, source: CommandSource, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            let command = view.editor.command(id).with_source(source);
            view.run_invocation(command, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
}
fn select(h: &Harness, object: ObjectRef, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::SelectObject(object));
            view.complete_edit(result, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
}
fn native_action(h: &Harness, id: C, cx: &mut TestAppContext) -> (RunCommand, String, bool) {
    cx.update_window(h.window, |_, window, cx| {
        h.view
            .update(cx, |view, cx| view.refresh_menus(false, window, cx));
        let menus = cx.get_menus().unwrap();
        let edit = menus.iter().find(|menu| menu.name == "Edit").unwrap();
        let create = edit
            .items
            .iter()
            .find_map(|item| match item {
                OwnedMenuItem::Submenu(menu) if menu.name == "Create" => Some(menu),
                _ => None,
            })
            .unwrap();
        create
            .items
            .iter()
            .find_map(|item| match item {
                OwnedMenuItem::Action {
                    name,
                    action,
                    disabled,
                    ..
                } => action
                    .as_any()
                    .downcast_ref::<RunCommand>()
                    .filter(|action| action.id == id)
                    .map(|action| (action.clone(), name.clone(), *disabled)),
                _ => None,
            })
            .expect("native create action")
    })
    .unwrap()
}

#[gpui_kit::test]
fn bone_tree_mesh_uses_native_action_and_shortcut_with_one_undo(cx: &mut TestAppContext) {
    let h = blank(cx);
    let command = C::CreateBoneTreeMesh;
    assert!(native_action(&h, command, cx).2);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    let bone = inspected(&h, cx);
    assert_eq!(bone.kind, K::Bone);
    let initial = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().history_lengths().0
    });
    let (action, _, disabled) = native_action(&h, command, cx);
    assert!(!disabled);
    assert_eq!(action.invocation.unwrap().source, CommandSource::NativeMenu);
    cx.update_window(h.window, |_, window, cx| {
        window.focus(&h.view.read(cx).focus.clone(), cx);
        window.dispatch_action(Box::new(action), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let assert_created = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            let mesh = doc
                .layers()
                .into_iter()
                .next()
                .expect("one mesh was created");
            assert_eq!(doc.layers().len(), 1);
            assert_eq!(doc.history_lengths().0, initial + 1);
            let model = doc.skeletal_document();
            assert_eq!(model.mesh_attachment(&mesh.id), Some(bone.id.as_str()));
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        });
    };
    assert_created(cx);
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    h.view.read_with(cx, |view, _| {
        assert!(view.editor.document().unwrap().layers().is_empty())
    });
    select(&h, bone.clone(), cx);

    cx.update_window(h.window, |_, window, cx| {
        cx.global::<crate::settings::Settings>()
            .store
            .write(
                "keybindings.json",
                &ShortcutOverrides {
                    bindings: vec![ShortcutOverride {
                        command,
                        keys: vec!["ctrl-alt-m".into()],
                        platform: None,
                    }],
                },
            )
            .unwrap();
        crate::keybindings::reload(cx);
        window.focus(&h.view.read(cx).focus.clone(), cx);
        window.press("ctrl-alt-m", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_created(cx);
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    select(&h, bone.clone(), cx);
    h.view.update(cx, |view, _| {
        view.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![bone.clone()],
                locked: true,
            })
            .unwrap();
    });
    assert!(native_action(&h, command, cx).2);
    h.view.update(cx, |view, _| {
        view.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![bone],
                locked: false,
            })
            .unwrap();
        assert!(view.editor.command_available(view.editor.command(command)));
        view.editor.request_exit().unwrap();
        assert!(!view.editor.command_available(view.editor.command(command)));
    });
    assert!(native_action(&h, command, cx).2);
}

#[gpui_kit::test]
fn creation_menu_cache_reuses_pose_previews_and_tracks_structural_changes(cx: &mut TestAppContext) {
    let (document, assets) = super::document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let mesh = document.layers()[0].id.clone();
    let h = setup_with_document(cx, document, assets);
    invoke(&h, C::CreatePart, CommandSource::Direct, cx);
    let part = inspected(&h, cx);
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    let builds = |cx: &TestAppContext| {
        h.view
            .read_with(cx, |view, _| view.menus.scene_creation.builds)
    };
    let initial = builds(cx);
    for value in [0.25, 0.5, 0.75] {
        h.view.update(cx, |view, _| {
            view.editor
                .execute(EditorCommand::SetPreviewParameter {
                    parameter_id: parameter.clone(),
                    value,
                })
                .unwrap()
        });
        assert!(!native_action(&h, C::CreateMesh, cx).2);
        assert_eq!(
            builds(cx),
            initial,
            "pose-only updates rebuilt structural capabilities"
        );
    }
    for visible in [false, true] {
        h.view.update(cx, |view, _| {
            view.editor
                .execute(EditorCommand::SetObjectVisible {
                    object: part.clone(),
                    visible,
                })
                .unwrap()
        });
        assert!(!native_action(&h, C::CreateMesh, cx).2);
        assert_eq!(
            builds(cx),
            initial,
            "visibility rebuilt creation capabilities"
        );
    }
    h.view.update(cx, |view, _| {
        view.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![part.clone()],
                locked: true,
            })
            .unwrap()
    });
    let (_, reason, disabled) = native_action(&h, C::CreateMesh, cx);
    assert!(disabled && reason.contains("Unlock"));
    assert_eq!(builds(cx), initial + 1);
    h.view.update(cx, |view, _| {
        view.editor.execute(EditorCommand::Undo).unwrap()
    });
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    assert_eq!(builds(cx), initial + 2);
    h.view.update(cx, |view, _| {
        view.editor.execute(EditorCommand::Select(mesh)).unwrap()
    });
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    assert_eq!(builds(cx), initial + 3, "selection changes must invalidate");
    h.view.update(cx, |view, _| {
        view.editor
            .execute(EditorCommand::PreviewName("Renamed".into()))
            .unwrap()
    });
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    assert_eq!(builds(cx), initial + 4, "candidate changes must invalidate");
    h.view.update(cx, |view, _| {
        view.editor.execute(EditorCommand::CancelEdit).unwrap()
    });
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    assert_eq!(builds(cx), initial + 5);
    h.view.update(cx, |view, _| {
        view.editor
            .execute(EditorCommand::SelectObjects(vec![]))
            .unwrap()
    });
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    assert_eq!(builds(cx), initial + 6);
    h.view
        .update(cx, |view, _| view.editor.new_document().unwrap());
    assert!(native_action(&h, C::CreateMesh, cx).2);
    h.view.update(cx, |v, _| {
        v.editor.enter_setup(v.editor.active_id().unwrap()).unwrap()
    });
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    assert_eq!(
        builds(cx),
        initial + 7,
        "a new document must invalidate even with the same revision"
    );
}

#[gpui_kit::test]
fn native_create_menu_exposes_scene_and_parameter_commands_and_dispatches_targeted_actions(
    cx: &mut TestAppContext,
) {
    let h = blank(cx);
    assert!(!crate::authoring::scene_creation::COMMANDS.contains(&C::CreateOffscreen));
    let (action, label, disabled) = native_action(&h, C::CreatePart, cx);
    assert_eq!(label, "New Part");
    assert!(!disabled);
    assert_eq!(action.invocation.unwrap().source, CommandSource::NativeMenu);
    cx.update_window(h.window, |_, window, cx| {
        window.dispatch_action(Box::new(action), cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(inspected(&h, cx).kind, K::Part);
    for id in [C::CreateParameter, C::CreateParameterGroup] {
        assert!(!native_action(&h, id, cx).2);
    }
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0))
    });
}

#[gpui_kit::test]
fn every_scene_command_source_uses_the_same_owner_defaults_and_single_history(
    cx: &mut TestAppContext,
) {
    let h = blank(cx);
    invoke(&h, C::CreatePart, CommandSource::Direct, cx);
    let part = inspected(&h, cx);
    let mut history = 1;
    for source in [
        CommandSource::Direct,
        CommandSource::NativeMenu,
        CommandSource::Shortcut,
    ] {
        for id in [
            C::CreateMesh,
            C::CreateWarp,
            C::CreateRotation,
            C::CreateBone,
        ] {
            select(&h, part.clone(), cx);
            invoke(&h, id, source, cx);
            history += 1;
            let created = inspected(&h, cx);
            assert_eq!(
                created.kind,
                id.scene_creation_type().unwrap().object_kind()
            );
            h.view.read_with(cx, |view, _| {
                let doc = view.editor.document().unwrap();
                let tree = doc.part_tree();
                let owner = tree.iter().find(|n| n.id == part.id).unwrap();
                assert!(super::scene_creation::find_node(&owner.children, &created).is_some());
                assert_eq!(doc.history_lengths(), (history, 0));
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            });
        }
    }
}

#[gpui_kit::test]
fn configured_creation_shortcut_ignores_text_and_repeat_but_creates_from_editor_focus(
    cx: &mut TestAppContext,
) {
    let h = blank(cx);
    cx.update_window(h.window, |_, window, cx| {
        cx.global::<crate::settings::Settings>()
            .store
            .write(
                "keybindings.json",
                &ShortcutOverrides {
                    bindings: vec![ShortcutOverride {
                        command: C::CreateMesh,
                        keys: vec!["ctrl-alt-m".into()],
                        platform: None,
                    }],
                },
            )
            .unwrap();
        crate::keybindings::reload(cx);
        window.click("parts-tree-search", cx);
        window.press("ctrl-alt-m", cx);
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0))
    });
    cx.update_window(h.window, |_, window, cx| {
        window.focus(&h.view.read(cx).focus.clone(), cx);
        window.press("ctrl-alt-m", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let mesh = inspected(&h, cx);
    assert_eq!(mesh.kind, K::Mesh);
    cx.update_window(h.window, |_, window, cx| {
        window.focus(&h.view.read(cx).focus.clone(), cx);
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("ctrl-alt-m").unwrap(),
                is_held: true,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0))
    });
}

#[gpui_kit::test]
fn creation_settles_text_and_reveals_filtered_command_result(cx: &mut TestAppContext) {
    let h = blank(cx);
    invoke(&h, C::CreatePart, CommandSource::Direct, cx);
    let part = inspected(&h, cx);
    fill(&h, "property-input-name", "Character", cx);
    invoke(&h, C::CreateMesh, CommandSource::NativeMenu, cx);
    let mesh = inspected(&h, cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.object_index().name(&part), "Character");
        assert_eq!(doc.history_lengths(), (3, 0));
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("parts-tree-search", cx);
        window.input("nothing matches", cx);
    })
    .unwrap();
    invoke(&h, C::CreateWarp, CommandSource::NativeMenu, cx);
    let warp = inspected(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert_eq!(
            window.find("parts-tree-search").value(),
            Some("nothing matches")
        );
        assert!(
            window
                .find(format!("parts-item-WarpDeformer:{}", warp.id))
                .visible()
        );
        assert!(window.find("tree-created-item").visible());
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("Warp renamed", cx);
        window.press("enter", cx);
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.object_index().name(&warp), "Warp renamed");
        assert_eq!(doc.object_index().name(&mesh), "Mesh");
        assert_eq!(doc.history_lengths(), (5, 0));
    });
}

#[gpui_kit::test]
fn saved_native_command_and_creation_in_animation_or_modal_do_not_publish(cx: &mut TestAppContext) {
    let h = blank(cx);
    let (saved, _, _) = native_action(&h, C::CreateMesh, cx);
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            view.editor.new_document().unwrap();
            view.refresh_document(window, cx);
        });
        window.dispatch_action(Box::new(saved), cx);
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0))
    });
    invoke(&h, C::AnimationWorkspace, CommandSource::Direct, cx);
    invoke(&h, C::CreateMesh, CommandSource::NativeMenu, cx);
    invoke(&h, C::ModelingWorkspace, CommandSource::Direct, cx);
    cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |view, cx| {
            view.modal = true;
            cx.notify();
        })
    })
    .unwrap();
    invoke(&h, C::CreateMesh, CommandSource::NativeMenu, cx);
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0))
    });
}

#[gpui_kit::test]
fn creating_from_native_menu_reopens_hidden_tree_and_properties(cx: &mut TestAppContext) {
    let h = blank(cx);
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            dock.toggle(zipzi_editor_core::PanelKind::PartsTree, window, cx);
            dock.toggle(zipzi_editor_core::PanelKind::Properties, window, cx);
            assert!(!dock.displayed(zipzi_editor_core::PanelKind::PartsTree, cx));
            assert!(!dock.displayed(zipzi_editor_core::PanelKind::Properties, cx));
        });
    })
    .unwrap();
    invoke(&h, C::CreatePart, CommandSource::NativeMenu, cx);
    let part = inspected(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(
            window
                .find(format!("parts-item-Part:{}", part.id))
                .visible()
        );
        assert!(window.find("property-input-name").visible());
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("Named after reopening", cx);
        window.press("enter", cx);
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.object_index().name(&part), "Named after reopening");
        assert_eq!(doc.history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn creation_shows_properties_when_tree_and_properties_share_a_tab_group(cx: &mut TestAppContext) {
    use gpui_kit::component::dock::{DockLayout, PanelId, panel_handle};
    let h = blank(cx);
    cx.update_window(h.window, |_, window, cx| {
        let dock = h.view.read(cx).dock.as_ref().unwrap();
        let layout = DockLayout::h_split()
            .child(
                DockLayout::tabs()
                    .panel_view(panel_handle(dock.part_tree.clone()), cx)
                    .panel_view(panel_handle(dock.properties.clone()), cx),
                Some(gpui_kit::px(300.)),
            )
            .child(
                DockLayout::tabs().panel_view(dock.viewport_panel(), cx),
                None,
            );
        let tree = PanelId::from(dock.part_tree.entity_id());
        let area = dock.area.clone();
        area.update(cx, |area, cx| {
            area.set_center(layout, window, cx);
            area.select_panel(tree, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    invoke(&h, C::CreatePart, CommandSource::NativeMenu, cx);
    let part = inspected(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.find("property-input-name").visible());
        window.click("property-input-name", cx);
        super::properties::select_all(window, cx);
        window.input("Shared tabs", cx);
        window.press("enter", cx);
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor.document().unwrap().object_index().name(&part),
            "Shared tabs"
        )
    });
}

#[gpui_kit::test]
fn creation_resets_tree_range_anchor_to_the_new_selection(cx: &mut TestAppContext) {
    let h = blank(cx);
    invoke(&h, C::CreateMesh, CommandSource::Direct, cx);
    let a = inspected(&h, cx);
    invoke(&h, C::CreateMesh, CommandSource::Direct, cx);
    let b = inspected(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.click(format!("parts-item-Mesh:{}", a.id), cx)
    })
    .unwrap();
    invoke(&h, C::CreatePart, CommandSource::NativeMenu, cx);
    let part = inspected(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_modifiers(
            format!("parts-item-Mesh:{}", b.id),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
    })
    .unwrap();
    h.view.read_with(cx, |view, _| {
        let selected = &view.editor.document().unwrap().context().selections;
        assert_eq!(selected, &[part, a, b]);
    });
}

#[gpui_kit::test]
fn native_creation_state_refreshes_after_locks_undo_redo_and_selection(cx: &mut TestAppContext) {
    let h = blank(cx);
    invoke(&h, C::CreatePart, CommandSource::Direct, cx);
    let part = inspected(&h, cx);
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::SetObjectsLocked {
                objects: vec![part.clone()],
                locked: true,
            });
            view.complete_edit(result, cx);
        });
    })
    .unwrap();
    let (_, label, disabled) = native_action(&h, C::CreateMesh, cx);
    assert!(disabled, "locked owner must disable creation: {label}");
    assert!(
        label.contains(&crate::authoring::availability_reason("OBJECT_LOCKED")),
        "{label}"
    );
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    invoke(&h, C::Redo, CommandSource::Direct, cx);
    assert!(native_action(&h, C::CreateMesh, cx).2);
    // Returning to an unlocked root changes the capability without a commit.
    cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |view, cx| {
            let result = view.editor.execute(EditorCommand::SelectObjects(vec![]));
            view.complete_edit(result, cx);
        });
    })
    .unwrap();
    assert!(!native_action(&h, C::CreateMesh, cx).2);
    select(&h, part, cx);
    assert!(native_action(&h, C::CreateMesh, cx).2);
}

pub(super) fn expand_bone_section(h: &Harness, section: &str, cx: &mut TestAppContext) {
    let button = format!("property-group-{section}");
    super::properties::show(h, &button, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert_eq!(
            window
                .find(format!("property-group-state-{section}"))
                .expanded(),
            Some(false)
        );
        window.click(button, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn new_bone_opens_editable_modeling_setup_and_undo_refreshes_properties(cx: &mut TestAppContext) {
    let h = blank(cx);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    let bone = inspected(&h, cx);
    assert_eq!(bone.kind, K::Bone);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        for field in ["name", "length", "inherit", "icon"] {
            assert!(window.find(format!("object-property-{field}")).visible());
        }
        assert!(window.try_find("property-input-rotation").is_none());
        assert!(window.try_find("property-input-icon_rotation").is_none());
    })
    .unwrap();
    expand_bone_section(&h, crate::properties::bone::DISPLAY_SECTION, cx);
    super::properties::show(&h, "property-color-display_color", cx);
    cx.update_window(h.window, |_, window, _| {
        assert!(window.find("property-color-display_color").visible());
    })
    .unwrap();
    expand_bone_section(&h, crate::properties::bone::TRANSFORM_SECTION, cx);
    for (field, value) in [
        ("property-input-name", "Head"),
        ("property-input-length", "-64"),
        ("property-input-rotation", "31.5"),
    ] {
        super::properties::fill(&h, field, value, cx);
        cx.update_window(h.window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
    }
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error)
    });
    let angle = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.context().inspected.as_ref(), Some(&bone));
            doc.object_details_json(&bone).unwrap()["setup"]["rotation"]
                .as_f64()
                .unwrap()
        })
    };
    assert_eq!(angle(cx), 31.5);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let model = doc.skeletal_document();
        let root = &model.rig().unwrap().bones[0];
        assert_eq!(
            (&root.id, root.name.as_str(), root.length),
            (&bone.id, "Head", -64.)
        );
        assert_eq!(doc.history_lengths(), (4, 0));
    });
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    assert_eq!(angle(cx), 0.);
}

#[gpui_kit::test]
fn bone_inheritance_checkboxes_combine_flags_and_follow_undo(cx: &mut TestAppContext) {
    use zipzi_core::skeleton::Inherit;

    let h = blank(cx);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    let bone = inspected(&h, cx);
    let option_id = |name: &str| format!("property-inherit-{name}");
    let assert_state = |mode, flags: [bool; 3], cx: &mut TestAppContext| {
        for (name, checked) in ["rotation", "scale", "reflection"].into_iter().zip(flags) {
            let id = option_id(name);
            super::properties::show(&h, &id, cx);
            cx.update_window(h.window, |_, window, _| {
                assert_eq!(window.find(id).checked(), Some(checked), "{name}");
            })
            .unwrap();
        }
        h.view.read_with(cx, |view, _| {
            let model = view.editor.document().unwrap().skeletal_document();
            assert_eq!(model.rig().unwrap().bone(&bone.id).unwrap().inherit, mode);
        });
    };
    let click = |name: &str, cx: &mut TestAppContext| {
        let id = option_id(name);
        super::properties::show(&h, &id, cx);
        cx.update_window(h.window, |_, window, cx| window.click(id, cx))
            .unwrap();
        cx.run_until_parked();
    };

    assert_state(Inherit::Normal, [true, true, true], cx);
    click("reflection", cx);
    assert_state(Inherit::Normal, [true, true, true], cx);
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
    });
    click("rotation", cx);
    assert_state(Inherit::NoRotationOrReflection, [false, true, false], cx);
    click("reflection", cx);
    assert_state(Inherit::NoRotationOrReflection, [false, true, false], cx);
    click("scale", cx);
    assert_state(Inherit::OnlyTranslation, [false, false, false], cx);
    click("rotation", cx);
    assert_state(Inherit::NoScaleOrReflection, [true, false, false], cx);
    click("reflection", cx);
    assert_state(Inherit::NoScale, [true, false, true], cx);
    click("scale", cx);
    assert_state(Inherit::Normal, [true, true, true], cx);
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    assert_state(Inherit::NoScale, [true, false, true], cx);
    invoke(&h, C::Redo, CommandSource::Direct, cx);
    assert_state(Inherit::Normal, [true, true, true], cx);
}

#[gpui_kit::test]
fn bone_number_inputs_truncate_at_rest_and_reopen_with_the_authored_precision(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;
    let h = blank(cx);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    let bone = inspected(&h, cx);
    expand_bone_section(&h, crate::properties::bone::TRANSFORM_SECTION, cx);
    expand_bone_section(&h, crate::properties::bone::DISPLAY_SECTION, cx);
    for (control, label, raw, readout) in [
        (
            "property-input-x",
            "properties.rotation_origin_x",
            "1.23456",
            "1.2",
        ),
        (
            "property-input-icon_rotation",
            "skeletal.icon_rotation",
            "-17.98765",
            "-17.9",
        ),
    ] {
        super::properties::fill(&h, control, raw, cx);
        cx.update_window(h.window, |_, window, cx| {
            window.press("enter", cx);
            window.blur(cx);
        })
        .unwrap();
        cx.run_until_parked();
        super::properties::show(&h, control, cx);
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window
                    .within(control)
                    .find_by_label(crate::t!(label).as_ref())
                    .value(),
                Some(readout)
            );
            window.click(control, cx);
            window.render_frame(cx);
            assert_eq!(window.focused_input(cx).unwrap().value(cx).as_ref(), raw);
            window.blur(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let model = doc.skeletal_document();
        let rig = model.rig().unwrap();
        assert_eq!(rig.bone(&bone.id).unwrap().setup.x, 1.23456);
        assert_eq!(rig.bone_display[&bone.id].icon_rotation, -17.98765);
        assert_eq!(doc.history_lengths(), (3, 0));
    });
}

#[gpui_kit::test]
fn bone_icon_palette_search_select_reset_and_undo(cx: &mut TestAppContext) {
    let h = blank(cx);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    let bone = inspected(&h, cx);
    let icon = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            let model = doc.skeletal_document();
            let icon = model
                .rig()
                .unwrap()
                .bone_display
                .get(&bone.id)
                .cloned()
                .unwrap_or_default()
                .icon;
            (icon, doc.history_lengths())
        })
    };
    let open = |cx: &mut TestAppContext| {
        super::properties::show(&h, "property-select-icon", cx);
        cx.update_window(h.window, |_, w, cx| {
            w.click("property-select-icon", cx);
            w.render_frame(cx);
            assert!(w.find("bone-icon-search").visible());
        })
        .unwrap();
    };
    open(cx);
    cx.update_window(h.window, |_, w, cx| {
        let side = crate::ui::compact::scaled(20., cx);
        let trigger = w.find("property-select-icon").bounds();
        let last_in_row = w.find("bone-icon-option-ik");
        assert!(last_in_row.visible());
        assert_eq!(trigger.size, gpui_kit::size(side, side));
        assert_eq!(last_in_row.bounds().size, trigger.size);
        assert!(last_in_row.bounds().right() <= w.find("bone-icon-grid").bounds().right());
        w.input("sTa", cx);
        w.render_frame(cx);
        assert!(w.find("bone-icon-option-star").visible());
        assert!(w.try_find("bone-icon-option-ik").is_none());
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.try_find("bone-icon-search").is_none());
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(icon(cx), ("star".into(), (2, 0)));
    open(cx);
    cx.update_window(h.window, |_, w, cx| {
        w.input("no such icon", cx);
        w.render_frame(cx);
        assert!(w.try_find("bone-icon-option-star").is_none());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("bone-icon-search").is_none());
    })
    .unwrap();
    assert_eq!(icon(cx), ("star".into(), (2, 0)));
    open(cx);
    cx.update_window(h.window, |_, w, cx| w.click("bone-icon-option-auto", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(icon(cx), (String::new(), (3, 0)));
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    assert_eq!(icon(cx), ("star".into(), (2, 1)));
}

#[gpui_kit::test]
fn bone_setup_slide_previews_and_commits_once(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    let h = blank(cx);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    let bone = inspected(&h, cx);
    expand_bone_section(&h, crate::properties::bone::TRANSFORM_SECTION, cx);
    super::properties::show(&h, "property-input-x", cx);
    let origin = cx
        .update_window(h.window, |_, w, cx| {
            let origin = w
                .within("property-input-x")
                .find("slide-number-input")
                .bounds()
                .center();
            press(w, origin, cx);
            slide(w, origin + point(px(8.), px(0.)), false, cx);
            origin
        })
        .unwrap();
    let read = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            let doc = view.editor.document().unwrap();
            let model = doc.skeletal_document();
            let x = f64::from(model.rig().unwrap().bone(&bone.id).unwrap().setup.x);
            (x, doc.history_lengths())
        })
    };
    assert_eq!(read(cx), (f64::from(0.1f32), (1, 0)));
    cx.update_window(h.window, |_, w, cx| {
        slide(w, origin + point(px(16.), px(0.)), false, cx);
        release(w, origin + point(px(16.), px(0.)), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(read(cx), (f64::from(0.2f32), (2, 0)));
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    assert_eq!(read(cx), (0., (1, 1)));
}

#[gpui_kit::test]
fn modeling_rig_panels_open_records_and_locate_skin_content_in_its_slot(cx: &mut TestAppContext) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (document, _) = Document::import_spine(&path).unwrap();
    let model = document.skeletal_document();
    let skin = &model.skin_order()[0];
    let constraint = &model.skeletal_constraint_order()[0];
    let entry = &model.skin(skin).unwrap().entries[0];
    let mesh = &entry.target_id;
    let tree = document.part_tree();
    assert!(
        tree.iter()
            .all(|node| !matches!(node.id.as_str(), "skeletal/skins" | "skeletal/constraints"))
    );
    let h = setup_with_document(cx, document, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, w, cx| {
        for id in [skin, constraint] {
            assert!(w.try_find(format!("parts-label-{id}")).is_none());
        }
        w.click("parts-tree-filter", cx);
        assert!(w.try_find("tree-kind-Skeletal(Skin)").is_none());
        assert!(w.try_find("tree-kind-Skeletal(RigConstraint)").is_none());
        w.press("escape", cx);
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx)
        });
        w.render_frame(cx);
        w.click("bone-tree-search", cx);
        w.input("missing", cx);
    })
    .unwrap();
    invoke(&h, C::Constraints, CommandSource::Direct, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click(format!("Constraints-{constraint}"), cx)
    })
    .unwrap();
    assert_eq!(
        inspected(&h, cx),
        ObjectRef::new(K::RigConstraint, constraint)
    );
    super::properties::show(&h, "constraint-bone-0", cx);
    cx.update_window(h.window, |_, w, _| {
        assert!(w.find("constraint-bone-0").visible());
        assert!(w.try_find("constraint-target").is_none());
    })
    .unwrap();
    super::properties::show(&h, "constraint-kind", cx);
    cx.update_window(h.window, |_, w, _| {
        assert_eq!(w.find("constraint-kind").label(), Some("Physics"));
    })
    .unwrap();
    super::properties::show(&h, "constraint-order", cx);
    cx.update_window(h.window, |_, w, _| {
        assert_eq!(w.find("constraint-order").label(), Some("1"));
    })
    .unwrap();
    invoke(&h, C::Skins, CommandSource::Direct, cx);
    cx.update_window(h.window, |_, w, cx| {
        let mapping = format!("skin-mapping-{skin}-{}", entry.placeholder_id);
        assert!(w.try_find(mapping.clone()).is_none());
        w.click(format!("Skins-{skin}"), cx);
        assert!(w.find(mapping.clone()).visible());
        assert!(
            w.find(format!("skin-map-{skin}-{}", entry.placeholder_id))
                .visible()
        );
        w.click(format!("skin-fold-{skin}"), cx);
        assert!(w.try_find(mapping.clone()).is_none());
        w.click(format!("skin-fold-{skin}"), cx);
        w.click(mapping, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(inspected(&h, cx), ObjectRef::new(K::Mesh, mesh));
    cx.update_window(h.window, |_, w, _| {
        assert_eq!(w.find("bone-tree-search").value(), Some("missing"));
        assert!(w.find(format!("bone-label-{mesh}")).visible());
        assert!(w.find(format!("bone-label-{}", entry.slot_id)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn named_slot_and_skin_open_their_modeling_properties(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let h = blank(cx);
    invoke(&h, C::CreateBone, CommandSource::Direct, cx);
    for (command, kind, name) in [
        (C::CreateSlot, K::Slot, "Eyes"),
        (C::CreateSkin, K::Skin, "Blue"),
    ] {
        if command == C::CreateSkin {
            invoke(&h, C::Skins, CommandSource::Direct, cx);
            cx.update_window(h.window, |_, w, cx| w.click("skins-create", cx))
                .unwrap();
        } else {
            invoke(&h, command, CommandSource::Direct, cx);
        }
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("rig-object-name", cx);
            super::properties::select_all(window, cx);
            window.input(name, cx);
            window.render_frame(cx);
            assert_eq!(window.find("rig-object-name").value(), Some(name));
            window.click("ok", cx);
        })
        .unwrap();
        cx.run_until_parked();
        let object = inspected(&h, cx);
        assert_eq!(object.kind, kind);
        let control = h.view.read_with(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.object_index().name(&object), name);
            let model = doc.skeletal_document();
            let key = &model.rig().unwrap().slots[0].placeholders[0].id;
            if kind == K::Slot {
                "property-select-setup_placeholder".to_owned()
            } else {
                format!("skin-map-{}-{key}", object.id)
            }
        });
        if kind == K::Slot {
            let placeholder = h.view.read_with(cx, |view, _| {
                view.editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .slot(&object.id)
                    .unwrap()
                    .setup_placeholder_id
                    .clone()
                    .unwrap()
            });
            super::properties::show(&h, &control, cx);
            for (key, expected) in [("up", None), ("down", Some(&placeholder))] {
                cx.update_window(h.window, |_, w, cx| {
                    w.within(control.clone()).click("input", cx);
                    w.press(key, cx);
                    w.press("enter", cx);
                })
                .unwrap();
                cx.run_until_parked();
                h.view.read_with(cx, |v, _| {
                    let model = v.editor.document().unwrap().skeletal_document();
                    assert_eq!(
                        model
                            .slot(&object.id)
                            .unwrap()
                            .setup_placeholder_id
                            .as_ref(),
                        expected
                    );
                });
            }
            fill(
                &h,
                &format!("slot-color-{}-input", object.id),
                "#80402080",
                cx,
            );
            cx.update_window(h.window, |_, w, cx| {
                w.press("enter", cx);
                w.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
            h.view.read_with(cx, |v, _| {
                let model = v.editor.document().unwrap().skeletal_document();
                let rgba = model.rig().unwrap().slots[0].color;
                assert_eq!(rgba.map(|c| (c * 255.).round() as u8), [128, 64, 32, 128]);
            });
        } else {
            cx.update_window(h.window, |_, w, cx| {
                assert!(w.find(format!("Skins-{}", object.id)).visible());
                assert!(w.try_find(control.clone()).is_none());
                w.click("property-group-skin-other-placeholders", cx);
            })
            .unwrap();
        }
        super::properties::show(&h, &control, cx);
        cx.update_window(h.window, |_, window, cx| {
            assert!(window.find(control.clone()).visible());
            window.click(control, cx);
            window.press("escape", cx);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn draw_order_panel_and_attachment_properties_edit_one_slot(cx: &mut TestAppContext) {
    // The dialog must finish opening before hit-testing its field and buttons.
    cx.update(|cx| cx.set_reduce_motion(true));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let model = doc.skeletal_document();
    let (slot, mesh) = model
        .rig()
        .unwrap()
        .slot_members()
        .find_map(|(s, m)| Some((s, m.mesh_id()?)))
        .unwrap();
    let mesh = ObjectRef::new(K::Mesh, mesh);
    let slot = slot.id.clone();
    let other = model
        .rig()
        .unwrap()
        .slots
        .iter()
        .find(|s| s.id != slot)
        .unwrap()
        .id
        .clone();
    let original = model.mesh(&mesh.id).unwrap().draw_order;
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    select(&h, mesh.clone(), cx);
    let control = format!("property-input-draw_order-{slot}");
    super::properties::show(&h, &control, cx);
    cx.update_window(h.window, |_, w, cx| {
        assert!(w.try_find("property-input-draw_order").is_none());
        w.click(control, cx);
        super::properties::select_all(w, cx);
        w.input("600", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let check = |expected, cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            let state = view.editor.document().unwrap().skeletal_document();
            assert_eq!(state.slot(&slot).unwrap().draw_order, expected);
            assert_eq!(state.mesh(&mesh.id).unwrap().draw_order, original);
        })
    };
    check(600, cx);
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().show(
                zipzi_editor_core::PanelKind::DrawOrder,
                None,
                window,
                cx,
            )
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        assert!(w.try_find(format!("draw-order-{}", mesh.id)).is_none());
        assert_eq!(w.find(format!("draw-order-{slot}")).selected(), Some(true));
        let fold = format!("draw-order-{}-fold", model.mesh(&mesh.id).unwrap().part_id);
        w.click(fold.clone(), cx);
        assert!(w.try_find(format!("draw-order-{slot}")).is_none());
        w.click(fold, cx);
        assert!(w.find(format!("draw-order-{other}")).visible());
        w.click(format!("draw-order-{slot}-value"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        w.render_frame(cx);
        w.click("draw-order-value", cx);
        super::properties::select_all(w, cx);
        w.input("450", cx);
        w.render_frame(cx);
        assert_eq!(w.find("draw-order-value").value(), Some("450"));
        w.click("ok", cx);
    })
    .unwrap();
    cx.run_until_parked();
    check(450, cx);
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    check(600, cx);
    cx.update_window(h.window, |_, w, cx| {
        let from = w.find(format!("draw-order-{slot}-name")).bounds().center();
        let to = w.find(format!("draw-order-{other}-name")).bounds().center();
        w.drag(from, to, cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let state = view.editor.document().unwrap().skeletal_document();
        assert!(state.slot(&slot).unwrap().draw_order <= state.slot(&other).unwrap().draw_order);
    });
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    check(600, cx);
    select(&h, ObjectRef::new(K::Slot, &slot), cx);
    super::properties::show(&h, "property-input-draw_order", cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("property-input-draw_order", cx);
        super::properties::select_all(w, cx);
        w.input("-100", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    check(-100, cx);
    select(&h, mesh.clone(), cx);
    // Both panels resolve the selected attachment to the same slot.
    use gpui_kit::{Focusable, Modifiers, ModifiersChangedEvent};
    use zipzi_editor_core::PanelKind;
    for (kind, key, shifted, expected) in [
        (PanelKind::DrawOrder, "+", false, -90),
        (PanelKind::PartsTree, "-", false, -100),
        (PanelKind::PartsTree, "_", true, -200),
    ] {
        cx.update_window(h.window, |_, w, cx| {
            h.view
                .update(cx, |v, cx| v.dock.as_ref().unwrap().show(kind, None, w, cx));
            let dock = h.view.read(cx).dock.as_ref().unwrap();
            let handle = if kind == PanelKind::PartsTree {
                dock.part_tree.read(cx).focus_handle(cx)
            } else {
                dock.document_panels[&kind].read(cx).focus_handle(cx)
            };
            w.focus(&handle, cx);
            w.render_frame(cx);
            if shifted {
                w.dispatch_event(
                    ModifiersChangedEvent {
                        modifiers: Modifiers::shift(),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            w.press(key, cx);
            w.dispatch_event(ModifiersChangedEvent::default().to_platform_input(), cx);
        })
        .unwrap();
        cx.run_until_parked();
        check(expected, cx);
    }
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    cx.update_window(h.window, |_, w, cx| {
        w.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("=").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .skeletal_document()
                .slot(&slot)
                .unwrap()
                .draw_order,
            -190
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        w.click("parts-tree-search", cx);
        w.render_frame(cx);
        assert_eq!(w.find("parts-tree-search").focused(), Some(true));
    })
    .unwrap();
    cx.run_until_parked();
    check(-200, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.press("=", cx);
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            history
        );
    })
    .unwrap();
    check(-200, cx);
}

#[gpui_kit::test]
fn bone_tree_draw_order_uses_the_shared_slot_across_skins_and_the_mesh_after_merge(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::PanelKind;
    use zipzi_project::{ProjectImporter, ProjectIo};

    let assets = tempfile::tempdir().unwrap();
    let source = assets.path().join("character.json");
    std::fs::write(
        assets.path().join("tile.png"),
        include_bytes!("../../../fixtures/spine_compat/dating/tile.png"),
    )
    .unwrap();
    std::fs::write(&source, r#"{
        "skeleton":{"spine":"4.3.26","images":"."},
        "bones":[{"name":"root"}],
        "slots":[{"name":"eye","bone":"root","attachment":"tile"},{"name":"hair","bone":"root","attachment":"tile"}],
        "skins":[
            {"name":"default","attachments":{"eye":{"tile":{"width":2,"height":2}},"hair":{"tile":{"width":2,"height":2}}}},
            {"name":"alternate","attachments":{"eye":{"tile":{"width":4,"height":2}}}}
        ]
    }"#).unwrap();
    let importer = ProjectImporter::default();
    let imported = importer.import_spine_with_options(&source, true).unwrap();
    let model = &imported.document;
    let rig = model.rig().unwrap();
    let [slot] = &rig.slots[..] else {
        panic!("only the two-candidate eye slot should survive merging")
    };
    let alternate = rig.skins.iter().find(|s| s.name == "alternate").unwrap();
    let eye = |skin: &zipzi_core::skeleton::Skin| {
        skin.entries
            .iter()
            .find(|entry| entry.slot_id == slot.id)
            .unwrap()
            .target_id
            .clone()
    };
    let default_eye = eye(rig.skins.iter().find(|s| s.name == "default").unwrap());
    let alternate_eye = eye(alternate);
    let hair = model
        .mesh_order()
        .iter()
        .find(|id| model.slot_for_mesh(id).is_none())
        .unwrap();
    let project = assets.path().join("character.zipzi");
    ProjectIo::new(assets.path(), importer.resources)
        .save(model, &imported.resources, &project, None, || true)
        .unwrap();
    let h = setup_with_document(cx, Document::open(&project).unwrap(), assets);

    let check = |active_eye: &str, eye_order: i32, hair_order: i32, cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            let state = v.editor.document().unwrap().skeletal_document();
            assert_eq!(state.slot(&slot.id).unwrap().draw_order, eye_order);
            for id in [&default_eye, &alternate_eye] {
                assert_eq!(
                    state.mesh(id).unwrap().draw_order,
                    model.mesh(id).unwrap().draw_order
                );
            }
            assert_eq!(
                state.mesh(hair).unwrap().draw_order,
                Some(hair_order as f32)
            );
            let mut frame = zipzi_core::DrawableFrame::default();
            assert!(zipzi_core::evaluate_frame(&state, &Default::default(), &mut frame).is_ok());
            let draw = |id: &str| frame.drawables.iter().find(|d| d.id == id).unwrap();
            assert!(!draw(active_eye).indices.is_empty());
            let hidden_eye = if active_eye == default_eye {
                &alternate_eye
            } else {
                &default_eye
            };
            assert!(draw(hidden_eye).indices.is_empty());
            assert_eq!(draw(active_eye).draw_order, eye_order);
            if eye_order != hair_order {
                assert_eq!(
                    draw(active_eye).render_order > draw(hair).render_order,
                    eye_order > hair_order
                );
            }
        });
    };
    check(&default_eye, 0, 1, cx);
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::BoneTree, None, w, cx)
        });
        w.render_frame(cx);
        w.click(format!("bone-label-{alternate_eye}"), cx);
        w.press("=", cx);
    })
    .unwrap();
    check(&default_eye, 10, 1, cx);
    assert_eq!(inspected(&h, cx), ObjectRef::new(K::Mesh, &alternate_eye));
    h.view.update(cx, |v, cx| {
        let expected_revision = v.editor.document().unwrap().model_generation();
        let result = v.editor.execute(EditorCommand::SetSetupSkins {
            skins: vec![alternate.id.clone()],
            expected_revision,
        });
        v.complete_edit(result, cx);
    });
    check(&alternate_eye, 10, 1, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.render_frame(cx);
        w.click(format!("bone-label-{}", slot.id), cx);
        w.press("-", cx);
    })
    .unwrap();
    check(&alternate_eye, 0, 1, cx);
    invoke(&h, C::Undo, CommandSource::Direct, cx);
    check(&alternate_eye, 10, 1, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click(format!("bone-label-{hair}"), cx);
        w.press("-", cx);
    })
    .unwrap();
    check(&alternate_eye, 10, -9, cx);
}
