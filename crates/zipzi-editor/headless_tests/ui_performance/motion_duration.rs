use super::super::{
    Harness,
    canvas::common::present_motion,
    document_fixture, setup_with_document,
    slide_number_input::{press, release, slide},
};
use gpui_kit::{
    AppContext as _, Bounds, Rgba, TestAppContext, component::ActiveTheme, point, px, size,
    solid_background, test::TestWindowExt,
};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};
use zipzi_editor_core::{AnimationEvaluator, Document, EditorCommand};

fn timeline(cx: &mut TestAppContext, span: f64, snap: bool) -> Harness {
    let (document, assets) = document_fixture::animation_document().unwrap();
    timeline_with_document(cx, document, assets, span, snap)
}

fn timeline_with_document(
    cx: &mut TestAppContext,
    document: Document,
    assets: tempfile::TempDir,
    span: f64,
    snap: bool,
) -> Harness {
    let h = setup_with_document(cx, document, assets);
    h.view.update(cx, |v, _| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
    });
    cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        window.resize(size(px(1440.), px(900.)));
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        h.view.update(cx, |view, cx| {
            let projection = view.editor.timeline_projection().unwrap();
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.time_range = (0., projection.duration * span);
                    state.snap = snap;
                })
                .unwrap();
            view.redraw(cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    h
}

#[gpui_kit::test]
fn motion_duration_handle_previews_cancels_and_commits(cx: &mut TestAppContext) {
    let h = timeline(cx, 2., true);
    let baseline = h.view.update(cx, |view, cx| {
        let binding = view
            .editor
            .timeline_binding(view.dock.as_ref().unwrap().timeline.read(cx).id)
            .unwrap();
        view.editor
            .set_timeline_loop_range(binding, 0.5, 1.9)
            .unwrap();
        view.redraw(cx);
        view.editor.timeline_projection().unwrap().duration as f32
    });
    super::super::properties::show(&h, "property-input-duration", cx);
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observer =
        cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
    let mut evaluator = AnimationEvaluator::default();
    for (direction, commit) in [(0., false), (-1., false), (1., true), (-1., true)] {
        let (projection, history, range) = h.view.read_with(cx, |view, _| {
            (
                view.editor.timeline_projection().unwrap(),
                view.editor.document().unwrap().history_lengths(),
                view.editor.timeline_view().unwrap().loop_range().unwrap(),
            )
        });
        let duration = |view: &crate::EditorView| {
            view.editor
                .document()
                .unwrap()
                .motion_duration(&projection.clip_id)
                .unwrap()
        };
        let (origin, width, builds) = cx
            .update_window(h.window, |_, window, cx| {
                window.render_frame(cx);
                let handle = window.find("timeline-duration-handle").bounds();
                let ruler = window.find("timeline-ruler").bounds();
                assert!((handle.center().x - ruler.center().x).abs() <= px(1.));
                press(window, handle.center(), cx);
                let view = h.view.read(cx);
                assert!(view.editor.document().unwrap().has_pending_edit());
                assert_eq!(duration(view), baseline);
                let builds = view.dock.as_ref().unwrap().timeline.read(cx).scene_builds();
                (handle.center(), ruler.size.width, builds)
            })
            .unwrap();
        cx.run_until_parked();
        let before = notifications.get();
        let mut last = baseline;
        let mut end = origin;
        if direction != 0. {
            for fraction in [direction * 0.10, direction * 0.20] {
                end = origin + point(width * fraction, px(0.));
                cx.update_window(h.window, |_, window, cx| slide(window, end, false, cx))
                    .unwrap();
                cx.run_until_parked();
                cx.update_window(h.window, |_, window, cx| {
                    last = h.view.update(cx, |view, cx| {
                        let now = duration(view);
                        assert!((now - last) * direction > 0.);
                        let expected = projection.duration * (1. + 2. * f64::from(fraction));
                        assert_eq!(
                            now,
                            zipzi_editor_core::timeline_time(expected, projection.fps, true)
                                .unwrap()
                        );
                        assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                        assert!(Arc::ptr_eq(
                            &projection,
                            &view.editor.timeline_projection().unwrap()
                        ));
                        present_motion(view, cx, &mut evaluator);
                        assert_eq!(
                            view.editor.timeline_view().unwrap().loop_range(),
                            Some(range)
                        );
                        assert_eq!(
                            view.animation_frame()
                                .unwrap()
                                .state
                                .drawing_model
                                .motion(&projection.clip_id)
                                .unwrap()
                                .duration,
                            now
                        );
                        now
                    });
                    window.render_frame(cx);
                    let dock = h.view.read(cx).dock.as_ref().unwrap();
                    let field = dock
                        .properties
                        .read(cx)
                        .field_input(zipzi_editor_core::property::motion::DURATION.key);
                    assert_eq!(field.read(cx).value().parse::<f32>().unwrap(), baseline);
                    let handle = window.find("timeline-duration-handle").bounds();
                    let expected = origin.x + width * ((last - baseline) / (2. * baseline));
                    assert!((handle.center().x - expected).abs() <= px(1.));
                    assert_eq!(
                        h.view
                            .read(cx)
                            .dock
                            .as_ref()
                            .unwrap()
                            .timeline
                            .read(cx)
                            .scene_builds(),
                        builds
                    );
                })
                .unwrap();
            }
        }
        assert_eq!(notifications.get(), before);
        cx.update_window(h.window, |_, window, cx| {
            if direction != 0. && !commit {
                window.press("escape", cx);
            }
            release(window, end, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        h.view.update(cx, |view, cx| {
            let doc = view.editor.document().unwrap();
            assert!(!doc.has_pending_edit());
            assert!(
                view.feedback
                    .bar
                    .read(cx)
                    .problems
                    .read(cx)
                    .reports()
                    .is_empty(),
                "{:?}",
                view.feedback.bar.read(cx).problems.read(cx).reports()
            );
            if commit {
                assert_eq!(doc.history_lengths().0, history.0 + 1);
                assert_eq!(duration(view), last);
                let committed = view.editor.timeline_projection().unwrap();
                assert_eq!(committed.duration, f64::from(last));
                assert_eq!(
                    view.editor
                        .timeline_view()
                        .unwrap()
                        .loop_range()
                        .unwrap()
                        .end,
                    range.end.min(f64::from(last))
                );
                for before in projection.tracks.values() {
                    let after = &committed.tracks[before.id.as_str()];
                    assert_eq!(before.keys.len(), after.keys.len());
                    assert!(
                        before
                            .keys
                            .iter()
                            .zip(&after.keys)
                            .all(|(a, b)| a.time == b.time)
                    );
                }
                view.editor.execute(EditorCommand::Undo).unwrap();
                view.redraw(cx);
            } else {
                assert_eq!(doc.history_lengths(), history);
                assert_eq!(
                    view.editor.timeline_view().unwrap().loop_range(),
                    Some(range)
                );
            }
            assert_eq!(duration(view), baseline);
        });
    }
}

#[gpui_kit::test]
fn motion_duration_handle_extends_past_the_fitted_ruler(cx: &mut TestAppContext) {
    let h = timeline(cx, 1., false);
    let (projection, edge) = cx
        .update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            let ruler = window.find("timeline-ruler").bounds();
            let handle = window.find("timeline-duration-handle").bounds();
            let start = point(ruler.right() - px(5.), handle.center().y);
            let edge = start + point(px(4.), px(0.));
            press(window, start, cx);
            slide(window, edge, false, cx);
            (h.view.read(cx).editor.timeline_projection().unwrap(), edge)
        })
        .unwrap();
    let mut last = projection.duration as f32;
    for _ in 0..2 {
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        last = h.view.read_with(cx, |view, _| {
            let duration = view
                .editor
                .document()
                .unwrap()
                .motion_duration(&projection.clip_id)
                .unwrap();
            let (_, right) = view.editor.timeline_view().unwrap().time_range;
            assert!(duration > last);
            assert!(f64::from(duration) < right);
            duration
        });
    }
    cx.update_window(h.window, |_, window, cx| {
        release(window, edge, cx);
        window.render_frame(cx);
        assert!(window.find("timeline-duration-handle").visible());
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .timeline_projection()
                .unwrap()
                .duration,
            f64::from(last)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn motion_duration_tints_the_outside_of_the_ruler_and_graph_in_both_themes(
    cx: &mut TestAppContext,
) {
    use crate::theme::ColorTheme;
    let h = timeline(cx, 2., true);
    for (theme, opacity) in [(ColorTheme::Dark, 0.12), (ColorTheme::Light, 0.16)] {
        cx.update_window(h.window, |_, window, cx| {
            crate::theme::change(theme, cx);
            window.render_frame(cx);
            let colors = cx.theme();
            let tint = colors.foreground.opacity(opacity);
            let before = Rgba::from(colors.background);
            let after = Rgba::from(colors.background.blend(tint));
            assert!((after.r - before.r).abs() >= 0.08);
            for id in ["timeline-ruler", "timeline-graph"] {
                let bounds = window.find(id).bounds();
                let outside = Bounds::from_corners(
                    point(bounds.center().x, bounds.top()),
                    bounds.bottom_right(),
                )
                .scale(window.scale_factor());
                assert!(
                    window.painted_quads().iter().any(|quad| {
                        quad.bounds == outside && quad.background == solid_background(tint)
                    }),
                    "Missing outside fill in {theme:?} for {id}"
                );
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn motion_duration_local_project_round_trip(cx: &mut TestAppContext) {
    let Some(path) = std::env::var_os("ZIPZI_MOTION_DURATION_PROJECT") else {
        eprintln!("SKIP: set ZIPZI_MOTION_DURATION_PROJECT to check a local project");
        return;
    };
    let assets = tempfile::tempdir().unwrap();
    let copy = assets.path().join("resized-motion.zipzi");
    let document = Document::open(std::path::Path::new(&path)).unwrap();
    let h = timeline_with_document(cx, document, assets, 2., false);
    super::super::properties::show(&h, "property-input-duration", cx);
    let original = h.view.read_with(cx, |view, _| {
        let id = &view.editor.timeline_projection().unwrap().clip_id;
        view.editor
            .document()
            .unwrap()
            .motion_definition(id)
            .unwrap()
    });

    for fraction in [0.1, -0.2] {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            let start = window.find("timeline-duration-handle").bounds().center();
            let width = window.find("timeline-ruler").bounds().size.width;
            press(window, start, cx);
            let end = start + point(width * fraction, px(0.));
            slide(window, end, false, cx);
            window.render_frame(cx);
            release(window, end, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        h.view.read_with(cx, |view, cx| {
            let problems = view.feedback.bar.read(cx).problems.read(cx).reports();
            assert!(problems.is_empty(), "{problems:?}");
            let duration = view
                .editor
                .document()
                .unwrap()
                .motion_duration(&original.id)
                .unwrap();
            assert!((duration - original.duration) * fraction > 0.);
        });
    }

    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let ruler = window.find("timeline-ruler").bounds();
        let start = point(ruler.left() + ruler.size.width * 0.1, ruler.center().y);
        let end = point(ruler.right() - px(2.), ruler.center().y);
        press(window, start, cx);
        slide(window, end, false, cx);
        let view = h.view.read(cx);
        let problems = view.feedback.bar.read(cx).problems.read(cx).reports();
        assert!(problems.is_empty(), "{problems:?}");
        release(window, end, cx);
        let view = h.view.read(cx);
        let clip = view
            .editor
            .document()
            .unwrap()
            .motion_definition(&original.id)
            .unwrap();
        assert_eq!(
            view.editor.animation().unwrap().edit_time,
            view.editor.timeline_projection().unwrap().display_end as f32
        );
        let problems = view.feedback.bar.read(cx).problems.read(cx).reports();
        assert!(problems.is_empty(), "{problems:?}");
        h.view.update(cx, |view, cx| {
            present_motion(view, cx, &mut AnimationEvaluator::default());
            let position = view
                .editor
                .animation()
                .unwrap()
                .result_playback_position()
                .unwrap();
            assert!((position.local_time - clip.playback_period()).abs() < 0.00001);
        });
    })
    .unwrap();

    let shortened = h.view.update(cx, |view, _| {
        let clip = view
            .editor
            .document()
            .unwrap()
            .motion_definition(&original.id)
            .unwrap();
        let id = view.editor.active_id().unwrap();
        let mut completion = view.editor.prepare_save(id, &copy, false).unwrap().run();
        view.editor.finish_save(&mut completion).unwrap();
        clip
    });
    let reopened = Document::open(&copy)
        .unwrap()
        .motion_definition(&original.id)
        .unwrap();
    assert_eq!(reopened.duration, shortened.duration);
    assert_eq!(reopened.tracks, original.tracks);
    assert_eq!(reopened.meta_extensions, shortened.meta_extensions);
}
