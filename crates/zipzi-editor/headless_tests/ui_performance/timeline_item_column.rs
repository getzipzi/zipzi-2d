use super::super::{
    document_fixture, setup_with_document,
    slide_number_input::{press, release, slide},
};
use crate::{EditorView, docking::LayoutConfig, settings::Settings};
use gpui_kit::{
    AppContext as _, Bounds, TestAppContext, Window, WindowBounds, WindowOptions, point, px, size,
    test::TestWindowExt,
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use zipzi_editor_core::{CommandId, Editor, LayoutTemplate};

fn item_width(window: &Window) -> gpui_kit::Pixels {
    window.find("timeline-rows").bounds().size.width
}

#[gpui_kit::test]
fn timeline_item_column_reflows_locally_and_cancels_without_editing(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    let store = cx.update(|cx| cx.global::<Settings>().store.clone());
    let saved_width = || {
        store
            .read::<LayoutConfig>("layout-function-animation.json")
            .unwrap()
            .unwrap()
            .timeline_item_width
    };
    assert_eq!(saved_width(), None);
    let (projection, rows, history, time_range) = harness.view.read_with(cx, |view, _| {
        (
            view.editor.timeline_projection().unwrap(),
            view.editor.timeline_visible_rows().unwrap(),
            view.editor.document().unwrap().history_lengths(),
            view.editor.timeline_view().unwrap().time_range,
        )
    });
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe =
        cx.update(|cx| cx.observe(&harness.view, move |_, _| observed.set(observed.get() + 1)));
    let (committed, scale) = cx
        .update_window(harness.window, |_, window, cx| {
            let before = item_width(window);
            let origin = window.find("timeline-item-divider").bounds().center();
            let motion_time = harness.view.read(cx).editor.animation().unwrap().edit_time;

            press(window, origin, cx);
            window.draw(cx).clear(cx);
            assert_eq!(item_width(window), before);
            for delta in [32., 72.] {
                slide(window, origin + point(px(delta), px(0.)), false, cx);
                window.draw(cx).clear(cx);
                assert!((item_width(window) - before - px(delta)).abs() < px(1.5));
                let graph = window.find("timeline-graph").bounds();
                let ruler = window.find("timeline-ruler").bounds();
                assert_eq!(graph.left(), ruler.left());
                assert_eq!(graph.left(), window.find("timeline-rows").bounds().right());
                let editor = &harness.view.read(cx).editor;
                assert!(Arc::ptr_eq(
                    &projection,
                    &editor.timeline_projection().unwrap()
                ));
                assert!(Arc::ptr_eq(&rows, &editor.timeline_visible_rows().unwrap()));
                assert_eq!(editor.timeline_view().unwrap().time_range, time_range);
                assert_eq!(editor.animation().unwrap().edit_time, motion_time);
                assert_eq!(saved_width(), None);
            }
            release(window, origin + point(px(52.), px(0.)), cx);
            window.draw(cx).clear(cx);
            let committed = item_width(window);
            assert!((committed - before - px(52.)).abs() < px(1.5));
            (committed, crate::ui::compact::scale(cx))
        })
        .unwrap();
    let saved = saved_width().unwrap();
    assert!((px(saved * scale) - committed).abs() < px(1.));

    cx.update_window(harness.window, |_, window, cx| {
        let origin = window.find("timeline-item-divider").bounds().center();
        press(window, origin, cx);
        slide(window, origin + point(px(1000.), px(0.)), false, cx);
        window.draw(cx).clear(cx);
        let graph = window.find("timeline-graph").bounds();
        assert!(item_width(window) > committed);
        assert!(
            graph.size.width
                >= window.find("animation-timeline").bounds().size.width * 0.35 - px(1.)
        );
        window.press("escape", cx);
        window.draw(cx).clear(cx);
        assert_eq!(item_width(window), committed);
        release(window, origin + point(px(1000.), px(0.)), cx);
        window.draw(cx).clear(cx);
        assert_eq!(item_width(window), committed);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            history
        );
    })
    .unwrap();
    assert_eq!(saved_width(), Some(saved));
    assert_eq!(
        notifications.get(),
        0,
        "column resizing notified the Editor"
    );
}

#[gpui_kit::test]
fn timeline_item_column_restores_in_a_new_window_and_resets_with_both_presets(
    cx: &mut TestAppContext,
) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    let (default, resized) = cx
        .update_window(harness.window, |_, window, cx| {
            window.activate_window();
            crate::workspace::choose_layout(window, "layout-default", cx);
            window.render_frame(cx);
            window.click(("animation-motion", 0usize), cx);
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            let default = item_width(window);
            let origin = window.find("timeline-item-divider").bounds().center();
            let target = origin + point(px(64.), px(0.));
            press(window, origin, cx);
            slide(window, target, false, cx);
            release(window, target, cx);
            window.render_frame(cx);
            let resized = item_width(window);
            assert!(resized > default);

            crate::workspace::choose_layout(window, "layout-modeling", cx);
            window.render_frame(cx);
            crate::workspace::choose_layout(window, "layout-default", cx);
            window.render_frame(cx);
            window.simulate_next_frame(cx);
            assert_eq!(item_width(window), resized);
            window.remove_window();
            (default, resized)
        })
        .unwrap();

    let store = cx.update(|cx| cx.global::<Settings>().store.clone());
    let (window, view) = cx.update(|cx| {
        cx.set_global(Settings::from_store(
            store.clone(),
            cx.keyboard_mapper().as_ref(),
        ));
        crate::host::open_test_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1100.), px(740.)),
                ))),
                ..crate::workspace::title_bar::window_options()
            },
            cx,
            |window, cx| cx.new(|cx| EditorView::new(window, cx)),
        )
        .unwrap()
    });
    let (document, _assets) = document_fixture::animation_document().unwrap();
    cx.update_window(window, |_, window, cx| {
        window.activate_window();
        let mut editor = Editor::from_document(document);
        editor.set_workspace(LayoutTemplate::Animation).unwrap();
        view.update(cx, |view, cx| {
            view.replace_editor(editor, cx);
            view.dismiss_welcome(window, cx);
            cx.notify();
        });
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        assert_eq!(item_width(window), resized);
    })
    .unwrap();

    for (command, reset_from_modeling) in [
        (CommandId::ApplySpineLayout, true),
        (CommandId::ApplyLive2dLayout, false),
    ] {
        if reset_from_modeling {
            cx.update_window(window, |_, window, cx| {
                crate::workspace::choose_layout(window, "layout-modeling", cx);
                window.render_frame(cx);
            })
            .unwrap();
        }
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |view, cx| view.run_command(command, window, cx));
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            if reset_from_modeling {
                crate::workspace::choose_layout(window, "layout-default", cx);
                window.render_frame(cx);
            }
            window.simulate_next_frame(cx);
            assert_eq!(item_width(window), default);
            let config = store
                .read::<LayoutConfig>("layout-function-animation.json")
                .unwrap()
                .unwrap();
            assert_eq!(config.timeline_item_width, None);
            crate::docking::validate_layout(&config.layout, LayoutTemplate::Animation).unwrap();

            let origin = window.find("timeline-item-divider").bounds().center();
            press(window, origin, cx);
            release(window, origin + point(px(64.), px(0.)), cx);
            window.render_frame(cx);
            assert_eq!(item_width(window), resized);
        })
        .unwrap();
    }
}
