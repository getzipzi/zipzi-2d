use super::{
    Harness, document_fixture,
    properties::{fill, show},
    setup_with_document,
};
use crate::authoring::{AuthoringContext, texture::Control};
use gpui_kit::{AppContext as _, TestAppContext, px, size, test::TestWindowExt};
use zipzi_core::state::AssetContent;
use zipzi_editor_core::{EditorCommand, ObjectKind as K, ObjectRef as R, PanelKind};

fn setup(cx: &mut TestAppContext) -> Harness {
    let (doc, assets) = document_fixture::sample_document_with_two_layers().unwrap();
    let h = setup_with_document(cx, doc, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update_window(h.window, |_, window, cx| {
        window.resize(size(px(1200.), px(1000.)));
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Resources, None, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    h
}
fn click(h: &Harness, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx)
    })
    .unwrap();
    cx.run_until_parked();
    super::settle_object_deletion(h, cx);
}
fn selected(h: &Harness, cx: &mut TestAppContext) -> R {
    h.view.read_with(cx, |v, _| {
        v.editor.active_inspection().unwrap().object().unwrap()
    })
}
fn run(h: &Harness, asset: Option<String>, control: Control, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            let context = AuthoringContext::capture(&v.editor).unwrap();
            v.run_texture_control(context, asset, control, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    super::settle_object_deletion(h, cx);
}
fn inspect(h: &Harness, object: R, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |v, cx| {
            v.inspect_authoring_object(v.editor.active_id().unwrap(), object, false, window, cx)
                .unwrap();
            v.redraw(cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
}
fn png(h: &Harness) -> std::path::PathBuf {
    let path = h._assets.path().join("replacement-image.png");
    std::fs::write(
        &path,
        include_bytes!("../../zipzi-editor-core/tests/fixtures/accent.png"),
    )
    .unwrap();
    path
}
fn choose(h: &Harness, id: &str, query: &str, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, window, cx| {
        window.within(id.to_owned()).click("input", cx);
        window.input(query, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(160));
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
}
#[gpui_kit::test]
fn new_texture_inspects_immediately_and_cancelled_chooser_keeps_empty_resource(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    cx.update_window(h.window, |_, window, cx| {
        let body = window.find("Resources-body").bounds();
        for id in ["texture-new", "texture-import"] {
            let button = window.within("resources-panel-toolbar").find(id).bounds();
            assert!(button.bottom() <= body.top());
            assert!((button.size.height - crate::ui::compact::scaled(20., cx)).abs() <= px(0.5));
        }
    })
    .unwrap();
    click(&h, "texture-new", cx);
    let asset = selected(&h, cx);
    assert_eq!(asset.kind, K::Texture);
    show(&h, "texture-status", cx);
    click(&h, format!("texture-load-{}", asset.id), cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        None
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(!v.modal);
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (1, 0));
        let info = d.texture_info(&asset.id).unwrap();
        assert!(matches!(info.asset.content, AssetContent::Empty));
        assert!(v.authoring.texture_loads.is_empty());
    });
    run(&h, Some(asset.id.clone()), Control::Delete, cx);
    h.view.read_with(cx, |v, _| {
        let document = v.editor.document().unwrap();
        assert!(document.texture_info(&asset.id).is_ok());
        assert_eq!(document.history_lengths(), (1, 0));
    });
    click(&h, "tree-deletion-submit", cx);
    h.view.update(cx, |v, _| {
        assert!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&asset.id)
                .is_err()
        );
        assert_eq!(v.editor.document().unwrap().history_lengths(), (2, 0));
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert!(matches!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&asset.id)
                .unwrap()
                .asset
                .content,
            AssetContent::Empty
        ));
    });
}
#[gpui_kit::test]
fn direct_import_cancel_invalid_png_and_success_have_atomic_history(cx: &mut TestAppContext) {
    let h = setup(cx);
    let count = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .resource_collection()
            .unwrap()
            .len()
    });
    click(&h, "texture-import", cx);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    let invalid = h._assets.path().join("invalid.png");
    std::fs::write(&invalid, b"not a PNG").unwrap();
    run(&h, None, Control::Import, cx);
    cx.simulate_path_prompt_response(|_| Some(vec![invalid]));
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_some());
        assert_eq!(v.editor.document().unwrap().history_lengths(), (0, 0));
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .resource_collection()
                .unwrap()
                .len(),
            count
        );
    });
    run(&h, None, Control::Import, cx);
    let path = png(&h);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    let asset = selected(&h, cx);
    h.view.update(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (1, 0));
        assert!(matches!(
            d.texture_info(&asset.id).unwrap().asset.content,
            AssetContent::Image { .. }
        ));
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .resource_collection()
                .unwrap()
                .len(),
            count
        );
        v.editor.execute(EditorCommand::Redo).unwrap();
        assert!(matches!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&asset.id)
                .unwrap()
                .asset
                .content,
            zipzi_core::state::AssetContent::Image { .. }
        ));
    });
}
#[gpui_kit::test]
fn mesh_properties_omit_texture_and_replacement_refreshes_existing_resource_users(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    let mesh = h.view.read_with(cx, |v, _| {
        R::new(K::Mesh, &v.editor.document().unwrap().layers()[0].id)
    });
    run(&h, None, Control::New, cx);
    let asset = selected(&h, cx);
    fill(&h, "property-input-name", "TextureSearchTarget", cx);
    cx.update_window(h.window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    h.view.update(cx, |v, cx| {
        let d = v.editor.document().unwrap();
        let patch = zipzi_editor_core::PropertyPatch {
            scope: d.property_scope(&mesh),
            expected: d.property_values(&mesh).unwrap(),
            changes: [(
                zipzi_editor_core::property::mesh::TEXTURE.key,
                zipzi_editor_core::PropertyValue::Text(asset.id.clone()),
            )]
            .into(),
        };
        v.editor
            .execute(EditorCommand::SetObjectProperties {
                object: mesh.clone(),
                patch,
            })
            .unwrap();
        v.redraw(cx);
    });
    inspect(&h, mesh.clone(), cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("property-input-name").visible());
        assert!(window.try_find("property-select-texture").is_none());
    })
    .unwrap();
    h.view.read_with(cx, |v, _| {
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&asset.id)
                .unwrap()
                .users,
            [mesh.clone()]
        )
    });
    inspect(&h, asset.clone(), cx);
    click(&h, format!("texture-load-{}", asset.id), cx);
    let path = png(&h);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert_eq!(d.texture_info(&asset.id).unwrap().users, [mesh.clone()]);
        assert!(
            matches!(
                d.texture_info(&asset.id).unwrap().asset.content,
                AssetContent::Image { .. }
            ),
            "loaded content missing"
        );
        assert!(
            v.editor
                .preview()
                .unwrap()
                .scene
                .textures
                .iter()
                .any(|t| t.asset_id == asset.id)
        );
        assert!(
            v.editor
                .preview()
                .unwrap()
                .scene
                .runtime_frame
                .drawables
                .iter()
                .find(|m| m.id == mesh.id)
                .unwrap()
                .renderable
        );
    });
}
#[gpui_kit::test]
fn delete_reviews_real_users_requires_replacement_and_can_cancel(cx: &mut TestAppContext) {
    let h = setup(cx);
    let source = h.view.read_with(cx, |v, _| {
        v.editor.document().unwrap().resource_collection().unwrap()[0].clone()
    });
    run(&h, None, Control::New, cx);
    let replacement = selected(&h, cx);
    fill(&h, "property-input-name", "DeleteReplacement", cx);
    cx.update_window(h.window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    run(&h, Some(source.id.clone()), Control::Delete, cx);
    click(&h, "deletion-choice-0-0", cx);
    cx.update_window(h.window, |_, window, _| {
        assert!(window.try_find("deletion-texture").is_some());
    })
    .unwrap();
    click(&h, "tree-deletion-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), history)
    });
    click(&h, "tree-deletion-cancel", cx);
    run(&h, Some(source.id.clone()), Control::Delete, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..32 {
            if window.find(("deletion-section", 4usize)).focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(
            window.find(("deletion-section", 4usize)).focused(),
            Some(true)
        );
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(window.try_find("deletion-texture").is_some());
    })
    .unwrap();
    choose(&h, "deletion-texture", "DeleteReplacement", cx);

    click(&h, "deletion-choice-0-0", cx);
    click(&h, "tree-deletion-submit", cx);
    h.view.update(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert!(d.texture_info(&source.id).is_err());
        assert_eq!(d.texture_info(&replacement.id).unwrap().users.len(), 2);
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&source.id)
                .unwrap()
                .users
                .len(),
            2
        );
    });
}

#[gpui_kit::test]
fn dependency_review_virtualizes_large_lists_and_keeps_the_last_user_reachable(
    cx: &mut TestAppContext,
) {
    use zipzi_sdk::rectangle_mesh;
    const USERS: usize = 256;
    let assets = tempfile::tempdir().unwrap();
    let path = assets.path().join("texture.png");
    std::fs::write(
        &path,
        include_bytes!("../../zipzi-editor-core/tests/fixtures/accent.png"),
    )
    .unwrap();
    let asset_id = uuid::Uuid::new_v4().to_string();
    let asset = crate::test_fixture::image_fixture(&asset_id, "Shared", &path).unwrap();
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::default(),
    )
    .unwrap();
    crate::test_fixture::publish_fixture(&mut session, "Many texture users", |edit| {
        crate::test_fixture::insert_image(edit, asset)?;
        for i in 0..USERS {
            crate::test_fixture::insert_fixture_mesh(
                edit,
                rectangle_mesh(
                    &uuid::Uuid::new_v4().to_string(),
                    &format!("Mesh {i}"),
                    &asset_id,
                    zipzi_core::Vec2::new(0., 0.),
                    zipzi_core::Vec2::new(1., 1.),
                )?,
            )?;
        }
        Ok(())
    })
    .unwrap();
    let saved =
        crate::test_fixture::save_fixture(&mut session, &assets.path().join("many-users.zipzi"))
            .unwrap();
    let document = zipzi_editor_core::Document::open(&saved.path).unwrap();
    let h = setup_with_document(cx, document, assets);
    run(&h, Some(asset_id), Control::Delete, cx);
    click(&h, "deletion-details", cx);
    click(&h, ("deletion-section", 2usize), cx);
    for page in 0..16 {
        cx.update_window(h.window, |_, window, cx| {
            window.resize(size(px(1100.), px(1000.)));
            window.render_frame(cx);
            assert_eq!(
                window.find("deletion-page").label(),
                Some(format!("{}–{} of {USERS}", page * 16 + 1, (page + 1) * 16).as_str())
            );
            assert!((0..16usize).all(|i| window.try_find(("deletion-row", i)).is_some()));
            assert!(window.try_find(("deletion-row", 16usize)).is_none());
            if page == 15 {
                assert_ne!(window.find("deletion-next").disabled(), Some(false));
            }
        })
        .unwrap();
        if page < 15 {
            click(&h, "deletion-next", cx);
        }
    }
    click(&h, "tree-deletion-cancel", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (0, 0))
    });
}
#[gpui_kit::test]
fn image_result_after_document_switch_back_is_discarded(cx: &mut TestAppContext) {
    let h = setup(cx);
    run(&h, None, Control::New, cx);
    let asset = selected(&h, cx);
    run(&h, Some(asset.id.clone()), Control::Load, cx);
    h.view.update(cx, |v, _| {
        let document = v.editor.active_id().unwrap();
        v.editor.new_document().unwrap();
        v.editor.activate(document).unwrap();
    });
    let path = png(&h);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(matches!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&asset.id)
                .unwrap()
                .asset
                .content,
            AssetContent::Empty
        ));
        assert_eq!(v.editor.document().unwrap().history_lengths(), (1, 0));
        assert!(v.authoring.texture_loads.is_empty());
    });
}
#[gpui_kit::test]
fn image_result_after_undo_does_not_publish(cx: &mut TestAppContext) {
    let h = setup(cx);
    run(&h, None, Control::New, cx);
    let asset = selected(&h, cx);
    run(&h, Some(asset.id.clone()), Control::Load, cx);
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
        v.editor.execute(EditorCommand::Redo).unwrap();
    });
    let path = png(&h);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(matches!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&asset.id)
                .unwrap()
                .asset
                .content,
            AssetContent::Empty
        ));
        assert_eq!(v.editor.document().unwrap().history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn missing_source_can_be_repaired_without_replacing_the_resource_or_meshes(
    cx: &mut TestAppContext,
) {
    let (mut doc, assets) = document_fixture::sample_document_with_two_layers().unwrap();
    let asset = doc.resource_collection().unwrap()[0].clone();
    let saved = doc
        .save(&assets.path().join("missing-source.zipzi"))
        .unwrap();
    let mut session = crate::test_fixture::open_fixture(&saved.path).unwrap();
    let mut missing = session
        .snapshot()
        .document()
        .asset(&asset.id)
        .unwrap()
        .clone();
    missing.content = AssetContent::Unresolved {
        source: "lost-image.png".into(),
    };
    crate::test_fixture::publish_fixture(&mut session, "Missing source fixture", |e| {
        e.replace_asset(missing)
    })
    .unwrap();
    let saved = crate::test_fixture::save_fixture(&mut session, &saved.path).unwrap();
    let mut doc = zipzi_editor_core::Document::open(&saved.path).unwrap();
    doc.navigate(asset.clone()).unwrap();
    let h = setup_with_document(cx, doc, assets);
    show(&h, "texture-status", cx);
    click(&h, format!("texture-load-{}", asset.id), cx);
    let path = png(&h);
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let info = v
            .editor
            .document()
            .unwrap()
            .texture_info(&asset.id)
            .unwrap();
        assert!(matches!(info.asset.content, AssetContent::Image { .. }));
        assert_eq!(info.users.len(), 2);
        v.editor.execute(EditorCommand::Undo).unwrap();
        let info = v
            .editor
            .document()
            .unwrap()
            .texture_info(&asset.id)
            .unwrap();
        assert_eq!(
            info.asset.content,
            AssetContent::Unresolved {
                source: "lost-image.png".into()
            }
        );
        v.editor.execute(EditorCommand::Redo).unwrap();
        let frame = v.editor.preview().unwrap();
        assert!(
            frame
                .scene
                .runtime_frame
                .drawables
                .iter()
                .all(|d| d.renderable)
        );
        assert!(frame.scene.textures.iter().any(|t| t.asset_id == asset.id));
    });
}

#[gpui_kit::test]
fn texture_deletion_explicit_clear_retains_meshes_and_undo(cx: &mut TestAppContext) {
    let h = setup(cx);
    let source = h.view.read_with(cx, |v, _| {
        v.editor.document().unwrap().resource_collection().unwrap()[0].clone()
    });
    run(&h, Some(source.id.clone()), Control::Delete, cx);
    click(&h, "deletion-choice-0-1", cx);
    click(&h, "tree-deletion-submit", cx);
    h.view.update(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert!(doc.texture_info(&source.id).is_err());
        assert_eq!(doc.layers().len(), 2);
        assert_eq!(doc.history_lengths(), (1, 0));
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&source.id)
                .unwrap()
                .users
                .len(),
            2
        );
    });
}

#[gpui_kit::test]
fn texture_delete_button_reviews_locked_consumers_and_explicit_unlock(cx: &mut TestAppContext) {
    let h = setup(cx);
    let source = h.view.read_with(cx, |v, _| {
        v.editor.document().unwrap().resource_collection().unwrap()[0].clone()
    });
    let consumer = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .texture_info(&source.id)
            .unwrap()
            .users[0]
            .clone()
    });
    h.view.update(cx, |v, cx| {
        v.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![consumer.clone()],
                locked: true,
            })
            .unwrap();
        v.redraw(cx);
    });
    inspect(&h, source.clone(), cx);
    show(&h, &format!("texture-delete-{}", source.id), cx);
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    click(&h, format!("texture-delete-{}", source.id), cx);
    click(&h, ("deletion-section", 5usize), cx);
    click(&h, "tree-deletion-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), history);
        assert!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&source.id)
                .is_ok()
        );
    });
    click(&h, ("deletion-unlock", 0usize), cx);
    h.view.read_with(cx, |v, _| {
        assert!(
            !v.editor
                .document()
                .unwrap()
                .object_state(&consumer)
                .explicit
                .locked
        );
        assert_eq!(
            v.editor.document().unwrap().history_lengths().0,
            history.0 + 1
        );
    });
    click(&h, "deletion-choice-0-1", cx);
    click(&h, "tree-deletion-submit", cx);
    h.view.update(cx, |v, _| {
        assert!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&source.id)
                .is_err()
        );
        assert_eq!(
            v.editor.document().unwrap().history_lengths().0,
            history.0 + 2
        );
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert!(
            v.editor
                .document()
                .unwrap()
                .texture_info(&source.id)
                .is_ok()
        );
        assert!(
            !v.editor
                .document()
                .unwrap()
                .object_state(&consumer)
                .explicit
                .locked
        );
    });
}
