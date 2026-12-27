use super::*;
use zipzi_editor_core::{EditorCommand, PropertyValue};

fn press(h: &super::super::Harness, id: &str, cx: &mut TestAppContext) {
    show(h, id, cx);
    h.in_window(cx, |window, cx| {
        window.click(id.to_owned(), cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
}
#[gpui_kit::test]
fn deformer_properties_original_actions_and_auto_toggle_are_persistent_and_undoable(
    cx: &mut TestAppContext,
) {
    let (document, assets, object) = warp_grid_document();
    let h = setup_with_document(cx, document, assets);
    press(&h, "property-original-update", cx);
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.deformer_original_info(&object).unwrap().source,
            Some(zipzi_core::DeformerOriginalSource::Manual)
        );
        assert_eq!(
            doc.property_values(&object).unwrap()[&schema::deformer::ORIGINAL_AUTO.key],
            PropertyValue::Bool(false)
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
    press(&h, "property-toggle-original_auto_update", cx);
    h.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&object)
                .unwrap()[&schema::deformer::ORIGINAL_AUTO.key],
            PropertyValue::Bool(true)
        );
    });
    h.view.update(cx, |view, cx| {
        view.editor.execute(EditorCommand::Undo).unwrap();
        view.redraw(cx);
    });
    h.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .property_values(&object)
                .unwrap()[&schema::deformer::ORIGINAL_AUTO.key],
            PropertyValue::Bool(false)
        );
    });
}
#[gpui_kit::test]
fn deformer_properties_original_restore_reviews_shared_density_and_cancel_is_unchanged(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (mut document, assets, object) = warp_grid_document();
    document
        .set_object_property(&object, "warp.rows", serde_json::json!(3))
        .unwrap();
    let saved = document
        .save(&assets.path().join("original-density"))
        .unwrap();
    let mut document = zipzi_editor_core::Document::open(&saved.path).unwrap();
    document.navigate(object.clone()).unwrap();
    let h = setup_with_document(cx, document, assets);
    for cancel in [true, false] {
        press(&h, "property-original-restore", cx);
        h.in_window(cx, |window, cx| {
            assert!(window.try_find("original-restore-review").is_some());
            window.click(
                if cancel {
                    "original-restore-cancel"
                } else {
                    "original-restore-apply"
                },
                cx,
            );
        });
        cx.run_until_parked();
        h.in_window(cx, |window, cx| {
            window.render_frame(cx);
            if !cancel {
                assert!(
                    window.try_find("original-restore-error").is_none(),
                    "{:?}",
                    window
                        .try_find("original-restore-error")
                        .and_then(|n| n.label().map(str::to_owned))
                );
                assert!(
                    window.try_find("original-restore-review").is_none(),
                    "Restore dialog did not submit"
                );
            }
        });
        h.view.read_with(cx, |view, _| {
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            let doc = view.editor.document().unwrap();
            assert_eq!(
                doc.property_values(&object).unwrap()[&schema::deformer::ROWS.key],
                PropertyValue::Integer(if cancel { 3 } else { 1 })
            );
            assert_eq!(doc.history_lengths(), (usize::from(!cancel), 0));
        });
    }
}

#[gpui_kit::test]
fn bone_original_actions_restore_setup_and_undo_without_changing_length(cx: &mut TestAppContext) {
    let (mut document, assets, object) = bone_document();
    document.navigate(object.clone()).unwrap();
    let h = setup_with_document(cx, document, assets);
    let pose = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            let model = view.editor.document().unwrap().skeletal_document();
            let bone = model.bone(&object.id).unwrap();
            (bone.setup, bone.length)
        })
    };
    let original = pose(cx);
    press(&h, "property-original-update", cx);
    assert_eq!(
        h.view.read_with(cx, |view, _| view
            .editor
            .document()
            .unwrap()
            .deformer_original_info(&object)
            .unwrap()
            .source),
        Some(zipzi_core::DeformerOriginalSource::Manual)
    );
    let automatic = |cx: &TestAppContext| {
        h.view.read_with(cx, |view, _| {
            view.editor
                .document()
                .unwrap()
                .property_values(&object)
                .unwrap()[&schema::bone::ORIGINAL_AUTO.key]
                .clone()
        })
    };
    assert_eq!(automatic(cx), PropertyValue::Bool(false));
    press(&h, "property-toggle-original_auto_update", cx);
    assert_eq!(automatic(cx), PropertyValue::Bool(true));
    h.view.update(cx, |view, cx| {
        view.editor.execute(EditorCommand::Undo).unwrap();
        view.redraw(cx);
    });
    assert_eq!(automatic(cx), PropertyValue::Bool(false));
    super::super::scene_creation_commands::expand_bone_section(
        &h,
        crate::properties::bone::TRANSFORM_SECTION,
        cx,
    );
    fill(&h, "property-input-rotation", "37", cx);
    h.in_window(cx, |window, cx| window.press("enter", cx));
    cx.run_until_parked();
    let changed = pose(cx);
    assert_eq!(changed.0.rotation, 37.);
    press(&h, "property-original-restore", cx);
    assert_eq!(pose(cx), original);
    h.view
        .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
    assert_eq!(pose(cx), changed);
}
