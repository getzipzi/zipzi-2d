use super::{
    Harness,
    manual_mesh::{pointer_gesture, present},
    setup_with_document,
};
use gpui_kit::{AppContext as _, TestAppContext, test::TestWindowExt};
use zipzi_editor_core::{Document, ModelPoint, ObjectKind, ObjectRef};
#[path = "../../../fixtures/multi-mesh-edit.rs"]
mod fixture;

fn enter(cx: &mut TestAppContext) -> Harness {
    let assets = tempfile::tempdir().unwrap();
    let mut session = fixture::create(
        assets.path(),
        include_bytes!("../../zipzi-editor-core/tests/fixtures/alpha-asymmetric.png"),
    )
    .unwrap();
    let saved = crate::test_fixture::save_fixture(&mut session, &assets.path().join("multi.zipzi"))
        .unwrap();
    let mut document = Document::open(&saved.path).unwrap();
    document
        .select_objects(
            [2, 4]
                .map(|n| ObjectRef::new(ObjectKind::Mesh, fixture::id(n)))
                .into(),
        )
        .unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        window.click("tool_manual_mesh", cx);
    })
    .unwrap();
    present(&h, cx);
    assert!(h.view.read_with(cx, |view, _| view.editor.manual_active()));
    h
}
fn meshes(h: &Harness, cx: &TestAppContext) -> Vec<zipzi_core::Mesh> {
    h.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        let host = document.runtime_host();
        let captured =
            crate::test_fixture::published_snapshot(&host, document.runtime_session_id()).unwrap();
        let model = captured.document();
        [2, 4]
            .map(|n| model.mesh(&fixture::id(n)).unwrap().clone())
            .into()
    })
}

#[gpui_kit::test]
fn mesh_edit_switches_target_from_tree_and_canvas_menu(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, point, px, test::ClickOptions};
    use zipzi_editor_core::ManualTool;

    let h = enter(cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click(format!("parts-item-Mesh:{}", fixture::id(2)), cx);
        assert_eq!(h.view.read(cx).editor.manual_targets().len(), 1);
    })
    .unwrap();
    present(&h, cx);
    let start = ModelPoint { x: 20., y: 20. };
    pointer_gesture(
        &h,
        cx,
        start,
        ModelPoint { x: 26., y: 24. },
        Default::default(),
    );
    present(&h, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("tool_manual_lasso", cx);
        w.click("tool_manual_source", cx);
        w.click(format!("parts-item-Mesh:{}", fixture::id(4)), cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.manual_target().unwrap().object.id, fixture::id(4));
        assert_eq!(editor.manual_tool(), Some(ManualTool::Lasso));
        assert!(
            editor
                .command_state(editor.command(zipzi_editor_core::CommandId::ManualSourceView))
                .checked
        );
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
        w.click("tool_manual_source", cx);
    })
    .unwrap();
    present(&h, cx);
    cx.update_window(h.window, |_, w, cx| {
        let view = h.view.read(cx);
        let frame = view.modeling_frame().unwrap();
        let p = frame
            .canvas
            .transform
            .to_viewport(ModelPoint { x: 33., y: 65. });
        let candidates = view.editor.pick_candidates(p, Some(frame.canvas.version));
        assert!(
            candidates.iter().any(|hit| hit.object.id == fixture::id(2)),
            "{p:?}: {candidates:?}"
        );
        w.click_with_options(
            "canvas-body",
            ClickOptions::new()
                .with_offset(point(px(p.x), px(p.y)))
                .with_button(MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        w.render_frame(cx);
        let mut menu = w.within("popup-menu");
        let item = (0usize..12)
            .find(|&i| {
                menu.try_find(i)
                    .is_some_and(|e| e.label() == Some("Mesh 2"))
            })
            .expect("Mesh 2 in the canvas picking menu");
        menu.click(item, cx);
    })
    .unwrap();
    present(&h, cx);
    cx.update_window(h.window, |_, w, cx| {
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.manual_target().unwrap().object.id, fixture::id(2));
        assert_eq!(editor.manual_tool(), Some(ManualTool::Lasso));
        assert!(!editor.overlay().vertices.iter().any(|v| v.selected));
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
        w.press("cmd-z", cx);
    })
    .unwrap();
    present(&h, cx);
    let after = meshes(&h, cx);
    assert_eq!(after[0].base_positions[0], zipzi_core::Vec2::new(20., 20.));
    assert_eq!(
        after[1].base_positions[0],
        zipzi_core::Vec2::new(140., 140.)
    );
}
#[gpui_kit::test]
fn multi_mesh_native_selection_drag_undo_and_tool_exit(cx: &mut TestAppContext) {
    let h = enter(cx);
    let original = meshes(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        let label = window.find("mesh-edit-active-target");
        assert!(label.visible());
        assert_eq!(label.label(), Some("Mesh 2"));
        assert!(label.bounds().size.width > gpui_kit::px(8.));
        assert_eq!(h.view.read(cx).editor.manual_targets().len(), 2);
    })
    .unwrap();
    let a = ModelPoint { x: 20., y: 20. };
    let b = ModelPoint { x: 140., y: 140. };
    pointer_gesture(&h, cx, a, a, Default::default());
    pointer_gesture(
        &h,
        cx,
        b,
        b,
        gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    pointer_gesture(
        &h,
        cx,
        b,
        ModelPoint { x: 146., y: 144. },
        Default::default(),
    );
    present(&h, cx);
    let moved = meshes(&h, cx);
    cx.update_window(h.window, |_, window, _| {
        assert_eq!(
            window.find("mesh-edit-active-target").label(),
            Some("Mesh 4")
        );
    })
    .unwrap();
    for (before, after) in original.iter().zip(&moved) {
        assert!((after.base_positions[0].x - before.base_positions[0].x - 6.).abs() < 1e-3);
        assert!((after.base_positions[0].y - before.base_positions[0].y - 4.).abs() < 1e-3);
    }
    h.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0))
    });
    cx.update_window(h.window, |_, window, cx| window.press("cmd-z", cx))
        .unwrap();
    present(&h, cx);
    assert_eq!(meshes(&h, cx), original);
    assert_eq!(
        h.view
            .read_with(cx, |view, _| view.editor.manual_targets().len()),
        2
    );
    cx.update_window(h.window, |_, window, cx| window.press("cmd-shift-z", cx))
        .unwrap();
    present(&h, cx);
    assert_eq!(meshes(&h, cx), moved);
    cx.update_window(h.window, |_, window, cx| window.click("tool_select", cx))
        .unwrap();
    assert!(!h.view.read_with(cx, |view, _| view.editor.manual_active()));
    assert_eq!(meshes(&h, cx), moved);
}

#[gpui_kit::test]
fn multi_mesh_native_padding_uses_current_target_and_source_view_is_disabled(
    cx: &mut TestAppContext,
) {
    let h = enter(cx);
    let originals = h.view.read_with(cx, |view, _| view.editor.manual_targets());
    let point = ModelPoint { x: 140., y: 140. };
    pointer_gesture(&h, cx, point, point, Default::default());
    present(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert_eq!(
            h.view.read(cx).editor.manual_target().unwrap().object.id,
            fixture::id(4)
        );
        assert!(
            !h.view.read(cx).editor.command_available(
                h.view
                    .read(cx)
                    .editor
                    .command(zipzi_editor_core::CommandId::ManualSourceView)
            )
        );
        window.click("tool_manual_pad_source", cx);
    })
    .unwrap();
    present(&h, cx);
    h.view.read_with(cx, |view, _| {
        for (before, after) in originals.iter().zip(view.editor.manual_targets()) {
            assert_eq!(
                after.texture.width,
                before.texture.width
                    + if after.object.id == fixture::id(4) {
                        8
                    } else {
                        0
                    }
            );
        }
        assert!(view.feedback.error.is_none());
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
    });
    cx.update_window(h.window, |_, window, cx| window.press("cmd-z", cx))
        .unwrap();
    present(&h, cx);
    h.view.read_with(cx, |view, _| {
        for (before, after) in originals.iter().zip(view.editor.manual_targets()) {
            assert_eq!(after.texture.rgba, before.texture.rgba);
        }
    });
}
