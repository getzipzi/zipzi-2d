use super::{Harness, manual_mesh::present, setup_with_document};
use gpui_kit::{
    AppContext as _, InputEvent as _, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, point,
    px,
    test::{ClickOptions, TestWindowExt},
};
use zipzi_core::{Canvas, Part, Vec2};
use zipzi_editor_core::{Document, ModelPoint, ObjectKind, ObjectRef};
use zipzi_sdk::rectangle_mesh;

fn id(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

fn fixture(cx: &mut TestAppContext, count: usize) -> Harness {
    let assets = tempfile::tempdir().unwrap();
    let texture = assets.path().join("texture.png");
    std::fs::write(
        &texture,
        include_bytes!("../../../fixtures/mesh-generation/opaque32.png"),
    )
    .unwrap();
    let mut session =
        crate::test_fixture::fixture_session(&id(1), Canvas::new(256., 256., Vec2::default(), 1.))
            .unwrap();
    let asset = crate::test_fixture::image_fixture(&id(2), "Texture", &texture).unwrap();
    crate::test_fixture::publish_fixture(&mut session, "Overlapping objects", |edit| {
        crate::test_fixture::insert_image(edit, asset)?;
        crate::test_fixture::insert_fixture_part(
            edit,
            Part {
                id: id(3),
                name: "Face · details".into(),
                ..Default::default()
            },
        )?;
        for n in 0..count {
            let mut mesh = rectangle_mesh(
                &id(100 + n as u128),
                &format!("Mesh {n}"),
                &id(2),
                Vec2::new(24., 24.),
                Vec2::new(232., 232.),
            )?;
            mesh.part_id = id(3);
            crate::test_fixture::insert_fixture_mesh(edit, mesh)?;
        }
        Ok(())
    })
    .unwrap();
    let saved =
        crate::test_fixture::save_fixture(&mut session, &assets.path().join("menu.zipzi")).unwrap();
    let mut document = Document::open(&saved.path).unwrap();
    document
        .select_object(ObjectRef::new(ObjectKind::Mesh, id(101)))
        .unwrap();
    let h = setup_with_document(cx, document, assets);
    present(&h, cx);
    h
}

fn open(h: &Harness, position: ModelPoint, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, window, cx| {
        let p = h
            .view
            .read(cx)
            .modeling_frame()
            .unwrap()
            .canvas
            .transform
            .to_viewport(position);
        window.click_with_options(
            "canvas-body",
            ClickOptions::new()
                .with_offset(point(px(p.x), px(p.y)))
                .with_button(MouseButton::Right),
            cx,
        );
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn root_labels(window: &mut gpui_kit::Window) -> Vec<String> {
    let menu = window.within("popup-menu");
    (0..12usize)
        .filter_map(|row| {
            menu.try_find(row)
                .and_then(|item| item.label().map(str::to_owned))
        })
        .collect()
}

#[gpui_kit::test]
fn animation_mesh_selection_uses_vertices_without_a_motion(cx: &mut TestAppContext) {
    use gpui_kit::{MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    use zipzi_editor_core::ToolId;
    let h = fixture(cx, 2);
    h.view.update(cx, |v, cx| {
        v.editor
            .resume_function(v.editor.active_id().unwrap())
            .unwrap();
        v.redraw(cx);
    });
    cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        let (frame, transform, _) = h.view.update(cx, |view, cx| {
            let b = view.editor.primary_viewport_binding().unwrap();
            view.editor.reset_viewport(b).unwrap();
            view.editor.set_viewport_zoom(b, 0.45, None).unwrap();
            super::canvas::common::present_motion(view, cx, &mut Default::default())
        });
        window.render_frame(cx);
        let body = window.find("canvas-body").bounds();
        let cursor = |x, y| {
            let p = transform.to_viewport(ModelPoint { x, y });
            let pos = body.origin + point(px(p.x), px(p.y));
            assert!(body.contains(&pos));
            pos
        };
        let before = h
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .context()
            .selections
            .clone();
        window.click("tool_select", cx);
        window.render_frame(cx);
        assert!(window.try_find("canvas-selection-bar").is_none());
        window.click_at("canvas-body", cursor(128., 128.) - body.origin, cx);
        window.render_frame(cx);
        assert_eq!(
            h.view.read(cx).editor.workspace_selection(),
            [ObjectRef::new(ObjectKind::Mesh, id(101))]
        );
        for _ in 0..2 {
            window.press("secondary-a", cx);
            window.render_frame(cx);
            let e = &h.view.read(cx).editor;
            assert_eq!(e.workspace_selection().len(), 1);
            assert_eq!(e.canvas_components().len(), 4);
            assert!(
                e.animation_object_overlay(frame)
                    .vertices
                    .iter()
                    .all(|v| v.selected && !v.editable)
            );
        }
        window.click_at("canvas-body", cursor(128., 128.) - body.origin, cx);
        window.render_frame(cx);
        assert_eq!(h.view.read(cx).editor.workspace_selection().len(), 1);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(h.view.read(cx).editor.workspace_selection().is_empty());

        for (button, tool, cancel) in [
            ("tool_select", ToolId::Select, true),
            ("tool_lasso", ToolId::Lasso, false),
        ] {
            window.click(button, cx);
            window.render_frame(cx);
            assert_eq!(h.view.read(cx).editor.active_tool(), tool);
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    click_count: 1,
                    position: cursor(8., 8.),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            for position in [cursor(248., 8.), cursor(248., 248.)] {
                window.dispatch_event(
                    MouseMoveEvent {
                        position,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            }
            let overlay = h.view.read(cx).editor.animation_object_overlay(frame);
            if cancel {
                assert!(overlay.marquee.is_some());
                window.press("escape", cx);
                window.render_frame(cx);
            } else {
                assert!(overlay.lasso.len() >= 3);
            }
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    click_count: 1,
                    position: cursor(8., 248.),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let e = &h.view.read(cx).editor;
            assert_eq!(e.workspace_selection().len(), if cancel { 0 } else { 2 });
            assert!(!e.viewport_interaction_active());
            assert_eq!(e.document().unwrap().context().selections, before);
            assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_context_menu_selects_one_overlapping_object(cx: &mut TestAppContext) {
    let h = fixture(cx, 2);
    h.view.update(cx, |v, cx| {
        v.editor
            .resume_function(v.editor.active_id().unwrap())
            .unwrap();
        v.redraw(cx);
    });
    let transform = cx
        .update_window(h.window, |_, window, cx| {
            crate::workspace::choose_layout(window, "layout-default", cx);
            window.render_frame(cx);
            let (frame, transform, _) = h.view.update(cx, |view, cx| {
                let binding = view.editor.primary_viewport_binding().unwrap();
                view.editor.reset_viewport(binding).unwrap();
                super::canvas::common::present_motion(view, cx, &mut Default::default())
            });
            window.render_frame(cx);
            let p = transform.to_viewport(ModelPoint { x: 128., y: 128. });
            let cursor = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: cursor,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let overlay = h.view.read(cx).editor.animation_object_overlay(frame);
            assert_eq!(
                overlay.feedback.hovered_object_label.as_deref(),
                Some("Mesh 1")
            );
            assert_eq!(overlay.hover_lines.len(), 4);
            window.hover("window-titlebar-drag-region", cx);
            window.render_frame(cx);
            let overlay = h.view.read(cx).editor.animation_object_overlay(frame);
            assert!(
                overlay.feedback.hovered_object_label.is_none() && overlay.hover_lines.is_empty()
            );
            window.click_with_options(
                "canvas-body",
                ClickOptions::new()
                    .with_offset(point(px(p.x), px(p.y)))
                    .with_button(MouseButton::Right),
                cx,
            );
            window.render_frame(cx);
            transform
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let labels = root_labels(window);
        assert_eq!(labels.len(), 3, "{labels:?}");
        let index = labels.iter().position(|name| name == "Mesh 0").unwrap();
        window.within("popup-menu").click(index, cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(
            editor.workspace_selection(),
            &[ObjectRef::new(ObjectKind::Mesh, id(100))]
        );
        assert_eq!(
            editor.document().unwrap().context().selection,
            Some(ObjectRef::new(ObjectKind::Mesh, id(101)))
        );
        let empty = transform.to_viewport(ModelPoint { x: 128., y: 10. });
        window.click_at("canvas-body", point(px(empty.x), px(empty.y)), cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.workspace_selection().is_empty());
        assert_eq!(editor.document().unwrap().history_lengths().0, 0);
    })
    .unwrap();
}

#[gpui_kit::test]
fn canvas_context_menu_keeps_three_candidates_inline(cx: &mut TestAppContext) {
    let h = fixture(cx, 2);
    open(&h, ModelPoint { x: 128., y: 128. }, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            root_labels(window),
            [
                "Mesh 1",
                "Face · details",
                "Mesh 0",
                "Edit original points",
                "Deformer Visibility",
                "Delete Object",
            ]
        );
        window.press("escape", cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn canvas_context_menu_only_puts_the_fourth_candidate_in_more_objects(cx: &mut TestAppContext) {
    let h = fixture(cx, 3);
    open(&h, ModelPoint { x: 128., y: 10. }, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            root_labels(window),
            [
                "No objects at this position",
                "Edit original points",
                "Deformer Visibility",
                "Delete Object",
            ]
        );
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    open(&h, ModelPoint { x: 128., y: 128. }, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            root_labels(window),
            [
                "Mesh 1",
                "Mesh 2",
                "Face · details",
                "More objects",
                "Edit original points",
                "Deformer Visibility",
                "Delete Object",
            ]
        );
        window.within("popup-menu").hover(3usize, cx);
        window.render_frame(cx);
        let mut submenu = window.within("submenu");
        let more = submenu.within("popup-menu");
        assert_eq!(more.find(0usize).label(), Some("Mesh 0"));
        assert!(more.try_find(1usize).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn canvas_context_menu_scrolls_long_candidates_and_keeps_actions_accessible(
    cx: &mut TestAppContext,
) {
    let h = fixture(cx, 48);
    open(&h, ModelPoint { x: 128., y: 128. }, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            root_labels(window),
            [
                "Mesh 1",
                "Mesh 47",
                "Face · details",
                "More objects",
                "Edit original points",
                "Deformer Visibility",
                "Delete Object",
            ]
        );
        let root = window.find("popup-menu").bounds();
        assert!(root.size.height < px(300.));
        window.within("popup-menu").hover(3usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .within("submenu")
                .within("popup-menu")
                .find(0usize)
                .label(),
            Some("Mesh 46")
        );
        let submenu = window.within("submenu").find("popup-menu").bounds();
        assert!(submenu.size.height < px(400.));
        assert!(submenu.top() >= px(0.));
        assert!(submenu.bottom() <= window.viewport_size().height);
        window.dispatch_event(
            ScrollEvent {
                position: submenu.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-3000.))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        let last = window.within("submenu").within("popup-menu").find(45usize);
        assert_eq!(last.label(), Some("Mesh 0"));
        assert!(last.bounds().top() >= submenu.top());
        assert!(last.bounds().bottom() <= submenu.bottom());
        window
            .within("submenu")
            .within("popup-menu")
            .click(45usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor.document().unwrap().context().selection,
            Some(ObjectRef::new(ObjectKind::Mesh, id(100)))
        );
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths()
                .0,
            0
        );
    })
    .unwrap();
}
