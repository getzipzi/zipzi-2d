use super::super::{
    document_fixture, setup_with_document,
    slide_number_input::{press, release, slide},
};
use gpui_kit::{
    AppContext as _, TestAppContext, Window, component::WindowExt, point, px, test::TestWindowExt,
};
use zipzi_editor_core::CommandId;

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[gpui_kit::test]
#[ignore = "requires a usable native GPU"]
fn animation_export_can_cancel_and_retry_from_editor(cx: &mut TestAppContext) {
    use zipzi_editor_core::WorkspaceKind;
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
                        "size": {"kind":"pixels","width":32,"height":32},
                        "output": {"kind":"frames","background":null},
                    }),
                )
                .unwrap();
            window.activate_window();
            harness.view.update(cx, |view, _| {
                view.editor.set_workspace(WorkspaceKind::Animation).unwrap();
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
    open_export(cx);
    // Changing a dimension invalidates the old plan immediately and replans
    // after typing settles. The exported file must use the new dimensions.
    cx.update_window(harness.window, |_, window, cx| {
        window.click("render-width", cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        window.input("48", cx);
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
                        assert!(window.try_find("app-status-task-running").is_some());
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
    let manifest = |directory: &std::path::Path| -> [f32; 4] {
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(value["plan"]["scene"]["clip"], export_clip);
        serde_json::from_value(value["plan"]["view"]["roi"].clone()).unwrap()
    };
    let before_roi = manifest(&destination);
    let original_png = std::fs::read(destination.join("frame-000000.png")).unwrap();
    open_export(cx);
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = notifications.clone();
    let _observer =
        cx.update(|cx| cx.observe(&harness.view, move |_, _| observed.set(observed.get() + 1)));
    let builds = harness.view.read_with(cx, |v, cx| {
        v.dock.as_ref().unwrap().timeline.read(cx).scene_builds()
    });
    let (original, resized) = cx
        .update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let frame = |w: &Window| w.find("render-frame-body").bounds();
            let original = frame(window);
            let origin = original.center();
            press(window, origin, cx);
            let before_move = notifications.get();
            for step in [5., 10.] {
                slide(window, origin + point(px(step), px(-step)), false, cx);
                window.render_frame(cx);
                let candidate = frame(window);
                assert!((candidate.origin.x - original.origin.x - px(step)).abs() < px(1.));
                assert!((candidate.origin.y - original.origin.y + px(step)).abs() < px(1.));
            }
            assert_eq!(notifications.get(), before_move);
            window.press("escape", cx);
            release(window, origin + point(px(10.), px(-10.)), cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(frame(window), original);
            // Resize from the lower right, keeping the upper left stationary.
            let corner = window
                .find(("render-frame-corner", 3usize))
                .bounds()
                .center();
            press(window, corner, cx);
            let mut resized = original;
            for factor in [0.85, 0.7] {
                let pointer =
                    corner - point(original.size.width, original.size.height) * (1. - factor);
                slide(window, pointer, false, cx);
                window.render_frame(cx);
                resized = frame(window);
                assert!((resized.size.width - original.size.width * factor).abs() < px(1.));
                assert!((resized.size.height - original.size.height * factor).abs() < px(1.));
                assert!((resized.origin.x - original.origin.x).abs() < px(1.));
                assert!((resized.origin.y - original.origin.y).abs() < px(1.));
            }
            release(
                window,
                corner - point(original.size.width, original.size.height) * 0.3,
                cx,
            );
            (original, resized)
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
            assert_eq!(manifest(&destination), before_roi);
        }
    }
    let after_roi = manifest(&destination);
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

    // The icon restores automatic framing at the original fixed pixel size.
    open_export(cx);
    move_frame(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("render-fit", cx);
    })
    .unwrap();
    settle(cx);
    assert_eq!(manifest(&export_to(cx, "restored")), before_roi);

    // The motion bounds preset ignores a manual crop and uses 1× by default.
    open_export(cx);
    move_frame(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("render-size", cx);
        window.render_frame(cx);
        window.within("popup-menu").click(3, cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("render-scale").is_some());
        assert!(window.try_find("render-fit").is_none());
        assert!(window.try_find("render-frame-body").is_some());
        assert!(window.try_find(("render-frame-corner", 3usize)).is_none());
    })
    .unwrap();
    let fitted = export_to(cx, "motion-bounds");
    let fitted_manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fitted.join("manifest.json")).unwrap()).unwrap();
    assert!(
        (fitted_manifest["plan"]["view"]["pixels_per_unit"]
            .as_f64()
            .unwrap()
            - 1.)
            .abs()
            < 1e-5
    );
    assert_ne!(manifest(&fitted), after_roi);
    let png = std::fs::read(destination.join("frame-000000.png")).unwrap();
    assert_eq!(zipzi_core::image::png_dimensions(&png).unwrap(), (48, 32));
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
        assert!(window.try_find("app-status-task-running").is_some());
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
                window.try_find("app-status-task-running").is_some(),
                index == 0
            );
            assert!(window.try_find("app-status-tasks").is_some());
        })
        .unwrap();
    }
}
