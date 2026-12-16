use super::super::{
    document_fixture, setup_with_document,
    slide_number_input::{press, release, slide},
};
use gpui_kit::{
    App, AppContext as _, InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
    Window, component::WindowExt, point, px, test::TestWindowExt,
};
use zipzi_editor_core::CommandId;

fn wheel(
    window: &mut Window,
    position: Point<Pixels>,
    lines: f32,
    phase: TouchPhase,
    cx: &mut App,
) {
    window.dispatch_event(
        ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., lines)),
            touch_phase: phase,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

fn middle_down(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseDownEvent {
            position,
            button: MouseButton::Middle,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

fn middle_move(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Middle),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

fn middle_up(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    window.dispatch_event(
        MouseUpEvent {
            position,
            button: MouseButton::Middle,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

fn touch_scroll(
    window: &mut Window,
    position: Point<Pixels>,
    delta: Point<Pixels>,
    phase: TouchPhase,
    cx: &mut App,
) {
    window.dispatch_event(
        ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(delta),
            touch_phase: phase,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

fn pinch(
    window: &mut Window,
    position: Point<Pixels>,
    delta: f32,
    phase: TouchPhase,
    cx: &mut App,
) {
    window.dispatch_event(
        PinchEvent {
            position,
            delta,
            phase,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

fn assert_position(actual: Point<Pixels>, expected: Point<Pixels>) {
    assert!(
        (actual.x - expected.x).abs() < px(1.1) && (actual.y - expected.y).abs() < px(1.1),
        "position {actual:?}, expected {expected:?}"
    );
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[gpui_kit::test]
#[ignore = "requires a usable native GPU"]
fn animation_export_can_cancel_and_retry_from_editor(cx: &mut TestAppContext) {
    use zipzi_editor_core::LayoutTemplate;
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    let output = tempfile::tempdir().unwrap();
    let destination = output.path().canonicalize().unwrap().join("frames");
    let before = cx
        .update_window(harness.window, |_, window, cx| {
            cx.global::<crate::settings::Settings>()
                .store
                .write(
                    "animation-export.json",
                    &serde_json::json!({
                        "size": {"kind":"pixels","width":1920,"height":1080},
                        "custom_size": true,
                        "output": {"kind":"frames","background":null},
                    }),
                )
                .unwrap();
            window.activate_window();
            harness.view.update(cx, |view, _| {
                view.editor
                    .set_workspace(LayoutTemplate::Animation)
                    .unwrap();
                let motion = view.editor.document().unwrap().motion_resources()[0]
                    .selection
                    .clone();
                view.editor
                    .select_motion(view.editor.active_id().unwrap(), motion)
                    .unwrap();
                let document = view.editor.document().unwrap();
                let before = (document.view().source(), document.history_lengths());
                before
            })
        })
        .unwrap();
    cx.run_until_parked();
    let (index, export_clip) = harness.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap().view();
        let selected = &view
            .editor
            .animation()
            .unwrap()
            .motion
            .as_ref()
            .unwrap()
            .clip_id;
        let (index, id) = doc
            .model()
            .motion_order()
            .iter()
            .enumerate()
            .find(|(_, id)| *id != selected)
            .unwrap();
        (index, id.clone())
    });
    let settle = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(250));
        cx.run_until_parked();
    };
    let open_export = |cx: &mut TestAppContext| {
        cx.update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.run_command(CommandId::ExportAnimation, window, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-motion", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(index, cx);
        })
        .unwrap();
        settle(cx);
    };
    let select = |cx: &mut TestAppContext, field: &'static str, index: usize| {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(field, cx);
            window.render_frame(cx);
            window.within("popup-menu").click(index, cx);
        })
        .unwrap();
        settle(cx);
    };
    open_export(cx);
    // A large output has room to pan even at the fixed 1:1 pixel scale.
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-view-pixels", cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let native = |window: &Window| window.find("render-native-pixels").bounds();
        let original = native(window);
        let at = original.center();
        let step = point(px(8.), px(-6.));
        middle_down(window, at, cx);
        for n in [1., 2.] {
            middle_move(window, at + step * n, cx);
            window.render_frame(cx);
            assert_eq!(native(window).size, original.size);
            assert_position(native(window).origin, original.origin + step * n);
        }
        window.press("escape", cx);
        middle_up(window, at + step * 2., cx);
        window.render_frame(cx);
        assert_eq!(native(window), original);
        touch_scroll(window, at, step, TouchPhase::Started, cx);
        window.render_frame(cx);
        assert_position(native(window).origin, original.origin + step);
        touch_scroll(window, at, Point::default(), TouchPhase::Cancelled, cx);
        pinch(window, at, 0.25, TouchPhase::Ended, cx);
        window.render_frame(cx);
        assert_eq!(native(window), original);
        window.click("render-view-fit", cx);
    })
    .unwrap();
    // Changing a dimension invalidates the old plan immediately and replans
    // after typing settles. The exported file must use the new dimensions.
    cx.update_window(harness.window, |_, window, cx| {
        // Custom framing must survive reopening even at an HD preset's dimensions.
        for (field, value) in [("render-width", "48"), ("render-height", "32")] {
            window.click(field, cx);
            window.press(
                if cfg!(target_os = "macos") {
                    "cmd-a"
                } else {
                    "ctrl-a"
                },
                cx,
            );
            window.input(value, cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-write", cx);
    })
    .unwrap();
    assert!(!cx.did_prompt_for_new_path());
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(250));
    cx.run_until_parked();
    for (confirm, cancel) in [(false, false), (true, true), (true, false)] {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-write", cx);
        })
        .unwrap();
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| confirm.then(|| destination.clone()));
        if cancel {
            // Let the picker continuation enqueue the export, then cancel it
            // before the test executor runs the background worker to completion.
            loop {
                let cancelled = cx
                    .update_window(harness.window, |_, window, cx| {
                        window.render_frame(cx);
                        if window.has_active_dialog(cx) {
                            return false;
                        }
                        assert!(!window.has_active_dialog(cx));
                        assert!(window.try_find("app-status-tasks").is_some());
                        assert!(window.try_find("app-status-task-ring").is_some());
                        assert!(window.try_find("app-status-task-count").is_none());
                        window.click("app-status-tasks", cx);
                        window.render_frame(cx);
                        window.click("status-task-cancel", cx);
                        true
                    })
                    .unwrap();
                if cancelled {
                    break;
                }
                assert!(cx.background_executor.tick(), "Export did not start");
            }
        }
        cx.run_until_parked();
        assert_eq!(destination.exists(), confirm && !cancel);
        cx.update_window(harness.window, |_, window, cx| {
            assert_eq!(window.has_active_dialog(cx), !confirm);
            window.render_frame(cx);
            assert!(window.try_find("status-task-cancel").is_none());
            if cancel {
                assert!(window.try_find("status-tasks-clear").is_some());
                window.press("escape", cx);
            }
        })
        .unwrap();
        if cancel {
            harness.view.read_with(cx, |view, cx| {
                let (message, is_error) = view.feedback.bar.read(cx).displayed_message().unwrap();
                assert_eq!(message, crate::t!("render_export.cancelled").as_ref());
                assert!(!is_error);
            });
            open_export(cx);
        }
    }
    let exported_view = |directory: &std::path::Path| -> zipzi_contract::render_export::RenderView {
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(value["plan"]["scene"]["clip"], export_clip);
        serde_json::from_value(value["plan"]["view"].clone()).unwrap()
    };
    let before_view = exported_view(&destination);
    assert!((before_view.pixels_per_unit - 1.).abs() < 1e-5);
    let before_roi = before_view.roi;
    let original_png = std::fs::read(destination.join("frame-000000.png")).unwrap();
    open_export(cx);
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = notifications.clone();
    let _observer =
        cx.update(|cx| cx.observe(&harness.view, move |_, _| observed.set(observed.get() + 1)));
    let builds = harness.view.read_with(cx, |v, cx| {
        v.dock.as_ref().unwrap().timeline.read(cx).scene_builds()
    });
    let frame = |window: &Window| window.find("render-frame-body").bounds();
    let assert_size = |window: &Window, width: u32, height: u32| {
        assert_eq!(
            window.find("render-width").value(),
            Some(width.to_string().as_str())
        );
        assert_eq!(
            window.find("render-height").value(),
            Some(height.to_string().as_str())
        );
    };
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-view-fit", cx);
    })
    .unwrap();
    settle(cx);
    let (initial, anchor) = cx
        .update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let initial = frame(window);
            let anchor =
                initial.origin + point(initial.size.width * 0.7, initial.size.height * 0.7);
            for (id, key) in [
                ("render-arrange", "render_export.arrange"),
                ("render-crop", "render_export.crop"),
                ("render-fit", "render_export.auto_fit"),
                ("render-view-fit", "render_export.view_fit"),
                ("render-view-pixels", "render_export.view_pixels"),
            ] {
                assert_eq!(window.find(id).label(), Some(crate::t!(key).as_ref()));
            }
            (initial, anchor)
        })
        .unwrap();
    let before_zoom = notifications.get();
    cx.update_window(harness.window, |_, window, cx| {
        let delta = point(px(12.), px(-7.));
        let artwork = window.find("render-artwork").bounds();
        middle_down(window, anchor, cx);
        for n in [1., 2.] {
            middle_move(window, anchor + delta * n, cx);
            window.render_frame(cx);
            assert_position(frame(window).origin, initial.origin + delta * n);
            assert_position(
                window.find("render-artwork").bounds().origin,
                artwork.origin + delta * n,
            );
            assert_eq!(frame(window).size, initial.size);
            assert_size(window, 48, 32);
        }
        let outside = anchor + point(px(-500.), px(15.));
        middle_move(window, outside, cx);
        window.render_frame(cx);
        assert_position(frame(window).origin, initial.origin + (outside - anchor));
        window.press("escape", cx);
        middle_up(window, outside, cx);
        window.render_frame(cx);
        assert_eq!(frame(window), initial);

        middle_down(window, anchor, cx);
        middle_move(window, anchor + delta, cx);
        middle_up(window, anchor + delta * 2., cx);
        window.render_frame(cx);
        let released = frame(window);
        assert_position(released.origin, initial.origin + delta * 2.);
        for phase in [TouchPhase::Started, TouchPhase::Moved] {
            touch_scroll(window, anchor, point(px(-12.), px(7.)), phase, cx);
        }
        touch_scroll(window, anchor, Point::default(), TouchPhase::Ended, cx);
        window.render_frame(cx);
        assert_position(frame(window).origin, initial.origin);
        assert_eq!(frame(window).size, initial.size);
        for (phase, factor) in [(TouchPhase::Started, 1.2), (TouchPhase::Moved, 1.44)] {
            pinch(window, anchor, 0.2, phase, cx);
            window.render_frame(cx);
            let magnified = frame(window);
            assert_position(
                magnified.origin,
                anchor + (initial.origin - anchor) * factor,
            );
            assert!((magnified.size.width - initial.size.width * factor).abs() < px(1.1));
        }
        pinch(window, anchor, 0., TouchPhase::Cancelled, cx);
        window.render_frame(cx);
        assert_position(frame(window).origin, initial.origin);
        window.click("render-view-fit", cx);
        window.render_frame(cx);
    })
    .unwrap();
    for (phase, factor) in [(TouchPhase::Started, 1.1_f32), (TouchPhase::Moved, 1.21)] {
        cx.update_window(harness.window, |_, window, cx| {
            wheel(window, anchor, 1., phase, cx);
            window.render_frame(cx);
            let magnified = frame(window);
            assert!((magnified.size.width - initial.size.width * factor).abs() < px(1.2));
            assert!(
                (magnified.left() - anchor.x - (initial.left() - anchor.x) * factor).abs()
                    < px(1.2)
            );
            assert!(
                (magnified.top() - anchor.y - (initial.top() - anchor.y) * factor).abs() < px(1.2)
            );
            assert_size(window, 48, 32);
        })
        .unwrap();
    }
    assert_eq!(notifications.get(), before_zoom);
    cx.update_window(harness.window, |_, window, cx| {
        wheel(window, anchor, 0., TouchPhase::Cancelled, cx);
        window.render_frame(cx);
        assert_eq!(frame(window), initial);
    })
    .unwrap();
    let original = cx
        .update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("render-preview-scale").is_some());
            assert!(window.try_find("render-artwork").is_some());
            assert!(window.try_find(("render-frame-corner", 3usize)).is_none());
            window.click("render-crop", cx);
            window.render_frame(cx);
            wheel(window, anchor, 2., TouchPhase::Moved, cx);
            wheel(window, anchor, 0., TouchPhase::Ended, cx);
            window.render_frame(cx);
            let original = frame(window);
            assert!(original.size.width > initial.size.width);
            press(window, original.center(), cx);
            original
        })
        .unwrap();
    let before_move = notifications.get();
    let origin = original.center();
    let pitch = original.size.width / 48.;
    let mut previous: Option<gpui_kit::Point<gpui_kit::Pixels>> = None;
    for step in [1., 2.] {
        let offset = point(pitch * step, -pitch * step);
        let candidate = cx
            .update_window(harness.window, |_, window, cx| {
                slide(window, origin + offset, false, cx);
                window.render_frame(cx);
                frame(window).origin
            })
            .unwrap();
        if let Some(previous) = previous {
            let expected = previous + point(pitch, -pitch);
            assert!((candidate.x - expected.x).abs() < px(1.1));
            assert!((candidate.y - expected.y).abs() < px(1.1));
        } else {
            assert!((candidate.x - original.origin.x - offset.x).abs() <= pitch * 0.5 + px(1.));
        }
        previous = Some(candidate);
    }
    assert_eq!(notifications.get(), before_move);
    let corner = cx
        .update_window(harness.window, |_, window, cx| {
            window.press("escape", cx);
            release(window, origin + point(pitch * 2., -pitch * 2.), cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(frame(window), original);
            let corner = window
                .find(("render-frame-corner", 3usize))
                .bounds()
                .center();
            press(window, corner, cx);
            corner
        })
        .unwrap();
    for dx in [4, 8] {
        cx.update_window(harness.window, |_, window, cx| {
            slide(window, corner - point(pitch * dx as f32, px(0.)), false, cx);
        })
        .unwrap();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            assert_size(window, 48 - dx, 32);
            assert_eq!(frame(window).size.height, original.size.height);
        })
        .unwrap();
    }
    cx.update_window(harness.window, |_, window, cx| {
        window.press("escape", cx);
        release(window, corner - point(pitch * 8., px(0.)), cx);
    })
    .unwrap();
    let pointer = corner - point(pitch * 12., pitch * 6.);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_size(window, 48, 32);
        assert_eq!(frame(window), original);
        press(window, corner, cx);
        slide(window, pointer, false, cx);
    })
    .unwrap();
    let resized = cx
        .update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let resized = frame(window);
            assert_size(window, 36, 26);
            assert_eq!(resized.origin, original.origin);
            assert!((resized.size.width - pitch * 36.).abs() < px(1.));
            assert!((resized.size.height - pitch * 26.).abs() < px(1.));
            assert_eq!(notifications.get(), before_move);
            release(window, pointer, cx);
            resized
        })
        .unwrap();
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(250));
    cx.run_until_parked();
    assert_eq!(
        harness.view.read_with(cx, |v, cx| v
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .scene_builds()),
        builds
    );
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(frame(window), resized);
    })
    .unwrap();
    // The exported ROI below must still be the crop that was just committed.
    select(cx, "render-size", 3);
    select(cx, "render-size", 2);
    for replace in [false, true] {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-write", cx);
        })
        .unwrap();
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(destination.clone()));
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(
                if replace {
                    "render-write"
                } else {
                    "render-close"
                },
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        if !replace {
            assert_eq!(exported_view(&destination).roi, before_roi);
        }
    }
    let after = exported_view(&destination);
    assert!((after.pixels_per_unit / before_view.pixels_per_unit - 1.).abs() < 1e-5);
    let after_roi = after.roi;
    let unit = (before_roi[2] - before_roi[0]) / f32::from(original.size.width);
    let tolerance = unit * 1.5;
    assert!((after_roi[0] - before_roi[0]).abs() < tolerance);
    assert!((after_roi[3] - before_roi[3]).abs() < tolerance);
    assert!((after_roi[2] - after_roi[0] - f32::from(resized.size.width) * unit).abs() < tolerance);
    assert!(
        (after_roi[3] - after_roi[1] - f32::from(resized.size.height) * unit).abs() < tolerance
    );
    assert_ne!(
        original_png,
        std::fs::read(destination.join("frame-000000.png")).unwrap()
    );
    let move_frame = |cx: &mut TestAppContext| {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let origin = window.find("render-frame-body").bounds().center();
            let moved = origin + point(px(5.), px(-5.));
            press(window, origin, cx);
            slide(window, moved, false, cx);
            release(window, moved, cx);
        })
        .unwrap();
        settle(cx);
    };
    let export_to = |cx: &mut TestAppContext, name: &str| {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-write", cx);
        })
        .unwrap();
        assert!(cx.did_prompt_for_new_path());
        let path = output.path().canonicalize().unwrap().join(name);
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            assert!(!window.has_active_dialog(cx));
        })
        .unwrap();
        path
    };

    open_export(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("render-content-zoom").value(), Some("100.0"));
        let field = window.find("render-content-zoom").bounds();
        let xsmall = window.rem_size() * 1.25;
        for id in [
            "render-size",
            "render-fps",
            "render-advanced",
            "render-close",
            "render-write",
        ] {
            let height = window.find(id).bounds().size.height;
            assert!((height - xsmall).abs() < px(1.), "{id}: {height:?}");
        }
        for id in [
            "render-arrange",
            "render-crop",
            "render-fit",
            "render-unit-density",
            "render-view-fit",
            "render-view-pixels",
        ] {
            let bounds = window.find(id).bounds();
            assert!((bounds.size.height - xsmall).abs() < px(1.), "{id}");
            assert!((bounds.center().y - field.center().y).abs() < px(1.));
        }
        window.click("render-crop", cx);
        window.render_frame(cx);
        assert_eq!(window.find("render-content-zoom").bounds(), field);
        window.click("render-unit-density", cx);
    })
    .unwrap();
    settle(cx);
    for percent in ["125", "100"] {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-content-zoom", cx);
            window.press(
                if cfg!(target_os = "macos") {
                    "cmd-a"
                } else {
                    "ctrl-a"
                },
                cx,
            );
            window.input(percent, cx);
            window.press("enter", cx);
        })
        .unwrap();
        settle(cx);
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("render-content-zoom").value(),
                Some(format!("{percent}.0").as_str())
            );
            assert_size(window, 36, 26);
        })
        .unwrap();
    }
    // Typing a new canvas width only moves its edges. The chosen 100% scale persists.
    for width in ["42", "36"] {
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-width", cx);
            window.press(
                if cfg!(target_os = "macos") {
                    "cmd-a"
                } else {
                    "ctrl-a"
                },
                cx,
            );
            window.input(width, cx);
        })
        .unwrap();
        settle(cx);
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("render-content-zoom").value(), Some("100.0"));
        })
        .unwrap();
    }
    cx.update_window(harness.window, |_, window, cx| {
        window.click("render-unit-density", cx);
    })
    .unwrap();
    settle(cx);
    let aligned = exported_view(&export_to(cx, "pixel-aligned"));
    assert!((aligned.pixels_per_unit - 1.).abs() < 1e-5);
    assert!(aligned.roi.iter().all(|v| (v.round() - v).abs() < 1e-5));
    assert_eq!((aligned.width, aligned.height), (36, 26));

    // Reopening a custom size starts at native density.
    open_export(cx);
    let auto_path = export_to(cx, "automatic");
    let auto = exported_view(&auto_path);
    let auto_roi = auto.roi;

    // Inspection uses actual output pixels and leaves the composition untouched.
    open_export(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-view-pixels", cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let image = window.find("render-native-pixels").bounds();
        assert_eq!(image.size.width * window.scale_factor(), px(36.));
        assert_eq!(image.size.height * window.scale_factor(), px(26.));
        window.click("render-view-fit", cx);
        window.render_frame(cx);
        let anchor = frame(window).center();
        wheel(window, anchor, 8., TouchPhase::Moved, cx);
        middle_down(window, anchor, cx);
        middle_up(window, anchor + point(px(16.), px(-9.)), cx);
        touch_scroll(
            window,
            anchor,
            point(px(-4.), px(7.)),
            TouchPhase::Ended,
            cx,
        );
        pinch(window, anchor, 0.1, TouchPhase::Ended, cx);
    })
    .unwrap();
    settle(cx);
    let inspected = export_to(cx, "inspected");
    assert_eq!(
        std::fs::read(auto_path.join("frame-000000.png")).unwrap(),
        std::fs::read(inspected.join("frame-000000.png")).unwrap()
    );

    // Moving the artwork follows the pointer while preserving the frame. Escape
    // restores the pose. Two quick nudges in pixel view move by two output pixels.
    open_export(cx);
    let (canvas, actor) = cx
        .update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let anchor = frame(window).center();
            wheel(window, anchor, 6., TouchPhase::Moved, cx);
            window.render_frame(cx);
            let actor = window.find("render-artwork").bounds();
            press(window, actor.center(), cx);
            (frame(window), actor)
        })
        .unwrap();
    let pitch = canvas.size.width / auto.width as f32;
    for i in [1., 2.] {
        cx.update_window(harness.window, |_, window, cx| {
            slide(window, actor.center() + point(pitch * i, px(0.)), false, cx);
            window.render_frame(cx);
            assert_eq!(frame(window), canvas);
            assert!(
                (window.find("render-artwork").bounds().left() - actor.left() - pitch * i).abs()
                    < px(1.1)
            );
        })
        .unwrap();
    }
    cx.update_window(harness.window, |_, window, cx| {
        window.press("escape", cx);
        release(window, actor.center() + point(pitch * 2., px(0.)), cx);
        window.render_frame(cx);
        assert_eq!(window.find("render-artwork").bounds(), actor);
        window.click("render-view-pixels", cx);
    })
    .unwrap();
    settle(cx);
    for _ in 0..2 {
        cx.update_window(harness.window, |_, window, cx| window.press("right", cx))
            .unwrap();
    }
    settle(cx);
    let nudged = exported_view(&export_to(cx, "nudged"));
    assert_eq!((nudged.width, nudged.height), (auto.width, auto.height));
    assert!(((nudged.roi[0] - auto_roi[0]) * auto.pixels_per_unit + 2.).abs() < 1e-4);
    assert!((nudged.roi[1] - auto_roi[1]).abs() < 1e-4);

    // Direct manipulation keeps the canvas stationary and scales the artwork about its opposite corner.
    open_export(cx);
    let (fixed, image, thumb, anchor) = cx
        .update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("render-artwork", cx);
            window.render_frame(cx);
            (
                frame(window),
                window.find("render-artwork").bounds(),
                window
                    .find(("render-artwork-corner", 3usize))
                    .bounds()
                    .center(),
                window
                    .find(("render-artwork-corner", 0usize))
                    .bounds()
                    .center(),
            )
        })
        .unwrap();
    let count = notifications.get();
    let builds_before_zoom = harness.view.read_with(cx, |v, cx| {
        v.dock.as_ref().unwrap().timeline.read(cx).scene_builds()
    });
    let mut factor = 1.;
    // At native scale the fixture extends past every output edge. Shrink it
    // far enough for its alpha boundary to cross the small output canvas.
    let end = thumb - (thumb - anchor) * 0.75;
    for cancel in [true, false] {
        cx.update_window(harness.window, |_, window, cx| press(window, thumb, cx))
            .unwrap();
        let endpoint = if cancel {
            thumb + (thumb - anchor) * 0.12
        } else {
            end
        };
        for pointer in [thumb + (endpoint - thumb) * 0.5, endpoint] {
            factor = cx
                .update_window(harness.window, |_, window, cx| {
                    slide(window, pointer, false, cx);
                    window.render_frame(cx);
                    assert_size(window, 36, 26);
                    assert_eq!(frame(window), fixed);
                    assert!(
                        (window
                            .find(("render-artwork-corner", 3usize))
                            .bounds()
                            .center()
                            .x
                            - pointer.x)
                            .abs()
                            < px(1.1)
                    );
                    window.find("render-artwork").bounds().size.width / image.size.width
                })
                .unwrap();
            if cancel {
                assert!(factor > 1.);
            } else {
                assert!(factor < 1.);
            }
        }
        assert_eq!(notifications.get(), count);
        cx.update_window(harness.window, |_, window, cx| {
            if cancel {
                window.press("escape", cx);
            }
            release(window, endpoint, cx);
            window.render_frame(cx);
            if cancel {
                assert!(window.has_active_dialog(cx));
                assert_eq!(window.find("render-artwork").bounds(), image);
                assert_eq!(
                    window
                        .find(("render-artwork-corner", 3usize))
                        .bounds()
                        .center(),
                    thumb
                );
            }
        })
        .unwrap();
    }
    settle(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(frame(window), fixed);
        assert_size(window, 36, 26);
    })
    .unwrap();
    assert_eq!(
        harness.view.read_with(cx, |v, cx| v
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .scene_builds()),
        builds_before_zoom
    );
    let zoomed_path = export_to(cx, "zoomed");
    let zoomed = exported_view(&zoomed_path);
    assert_eq!((zoomed.width, zoomed.height), (auto.width, auto.height));
    assert!((zoomed.pixels_per_unit / auto.pixels_per_unit - factor).abs() < 0.01);
    let opaque_pixels = |path: &std::path::Path| {
        let png = std::fs::read(path.join("frame-000000.png")).unwrap();
        zipzi_core::image::decode_png(&png)
            .unwrap()
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] > 127)
            .count()
    };
    assert!(opaque_pixels(&zoomed_path) < opaque_pixels(&auto_path));

    open_export(cx);
    move_frame(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-fit", cx);
    })
    .unwrap();
    settle(cx);
    let restored = exported_view(&export_to(cx, "restored"));
    assert_eq!((restored.width, restored.height), (auto.width, auto.height));
    assert_ne!(restored.roi, auto_roi);

    open_export(cx);
    // Movie crops keep the dimensions even, with each axis still independent.
    select(cx, "render-format", 0);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-crop", cx);
        window.render_frame(cx);
        let pitch = frame(window).size.width / 36.;
        let corner = window
            .find(("render-frame-corner", 5usize))
            .bounds()
            .center();
        press(window, corner, cx);
        slide(window, corner - point(pitch * 3.3, pitch * 2.), false, cx);
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_size(window, 32, 26);
        window.press("escape", cx);
    })
    .unwrap();
    select(cx, "render-format", 2);
    // Presets keep their pixel dimensions and share the content scale control.
    select(cx, "render-size", 0);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("render-arrange").is_some());
        assert!(window.try_find(("render-frame-corner", 3usize)).is_none());
        assert!(window.try_find("render-width").is_none());
    })
    .unwrap();
    select(cx, "render-size", 2);

    // The motion bounds preset ignores a manual crop and uses 1× by default.
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-crop", cx);
    })
    .unwrap();
    move_frame(cx);
    select(cx, "render-size", 3);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("render-content-zoom").value(), Some("100.0"));
        assert!(window.find("render-fit").visible());
        window.click("render-crop", cx);
        window.render_frame(cx);
        assert!(window.try_find("render-width").is_none());
        assert!(window.try_find("render-frame-body").is_some());
        assert!(window.try_find(("render-frame-corner", 3usize)).is_none());
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.click("render-content-zoom", cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        window.input("150", cx);
        window.press("enter", cx);
    })
    .unwrap();
    settle(cx);
    let fitted = export_to(cx, "motion-bounds");
    let fitted_view = exported_view(&fitted);
    assert!((fitted_view.pixels_per_unit - 1.5).abs() < 1e-5);
    assert_ne!(fitted_view.roi, after_roi);
    open_export(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("render-content-zoom").value(), Some("150.0"));
    })
    .unwrap();
    let reopened = exported_view(&export_to(cx, "motion-bounds-reopened"));
    assert_eq!(reopened.roi, fitted_view.roi);
    assert_eq!(
        (reopened.width, reopened.height),
        (fitted_view.width, fitted_view.height)
    );
    assert_eq!(reopened.pixels_per_unit, fitted_view.pixels_per_unit);
    let png = std::fs::read(destination.join("frame-000000.png")).unwrap();
    assert_eq!(zipzi_core::image::png_dimensions(&png).unwrap(), (36, 26));
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_ne!(
            view.editor
                .animation()
                .unwrap()
                .motion
                .as_ref()
                .unwrap()
                .clip_id,
            export_clip
        );
        assert_eq!(
            (document.view().source(), document.history_lengths()),
            before
        );
    });
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[gpui_kit::test]
#[ignore = "requires a usable native GPU"]
fn status_task_monitor_cancels_only_the_selected_export(cx: &mut TestAppContext) {
    use zipzi_contract::render_export::*;
    use zipzi_runtime::{JobState, JobValue};
    let (doc, assets) = document_fixture::animation_document().unwrap();
    let h = setup_with_document(cx, doc, assets);
    let output = tempfile::tempdir().unwrap();
    let (host, jobs) = h.view.update(cx, |view, cx| {
        let host = view.editor.runtime_host();
        let document = view.editor.document().unwrap();
        let source = document.view().source();
        let motion_ids = document.view().model().motion_order().to_vec();
        let jobs = [0, 1].map(|index| {
            let clip = motion_ids[index].clone();
            let path = output.path().join(&clip);
            let job = host
                .write()
                .request_render_animation(
                    host.client_id(),
                    source,
                    RenderScene::Clip { clip },
                    RenderSettings {
                        fps: RenderRate { num: 30, den: 1 },
                        range: RenderRange::AuthorFrames { start: 0, end: 2 },
                        size: RenderSize::Pixels {
                            width: 16,
                            height: 16,
                        },
                        framing: RenderFraming::FixedRoi {
                            rect: [0., 0., 1., 1.],
                        },
                        textures: Default::default(),
                        exact_loop: false,
                    },
                    RenderOutput::Frames { background: None },
                    &path,
                    false,
                )
                .unwrap();
            let work = host.write().take_work(job).unwrap();
            let row = view.begin_render_status(path.clone(), host.clone(), job, cx);
            (job, work, row, path)
        });
        (host, jobs)
    });
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-status-task-count").is_some());
        assert!(window.try_find("app-status-task-ring").is_some());
        window.click("app-status-tasks", cx);
        window.render_frame(cx);
        window
            .within(format!("status-task-{}", jobs[1].2))
            .click("status-task-cancel", cx);
        let rt = host.read();
        assert_eq!(
            rt.job(host.client_id(), jobs[0].0).unwrap().state,
            JobState::Running
        );
        assert_eq!(
            rt.job(host.client_id(), jobs[1].0).unwrap().state,
            JobState::Cancelling
        );
        window.press("escape", cx);
    })
    .unwrap();
    for (index, (job, work, row, path)) in jobs.into_iter().enumerate() {
        let completion = work.run();
        let mut rt = host.write();
        rt.complete(completion).unwrap();
        let result = rt
            .job(host.client_id(), job)
            .unwrap()
            .result
            .as_ref()
            .unwrap();
        if index == 0 {
            assert!(matches!(result, Ok(JobValue::RenderFinished(_))));
            assert!(path.join("frame-000000.png").is_file());
        } else {
            assert_eq!(result.as_ref().unwrap_err().code, "CANCELLED");
            assert!(!path.exists());
        }
        rt.release_job(host.client_id(), job).unwrap();
        drop(rt);
        h.view.update(cx, |view, cx| {
            use crate::status::TaskOutcome;
            let outcome = if index == 0 {
                TaskOutcome::Completed
            } else {
                TaskOutcome::Cancelled
            };
            view.finish_task_status(row, outcome, cx);
        });
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("status-task-list").is_none());
            assert!(window.try_find("app-status-task-count").is_none());
            assert_eq!(
                window.try_find("app-status-task-ring").is_some(),
                index == 0
            );
            assert!(window.try_find("app-status-tasks").is_some());
        })
        .unwrap();
    }
}
