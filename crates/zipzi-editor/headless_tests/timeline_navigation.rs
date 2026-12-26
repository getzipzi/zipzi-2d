use super::slide_number_input::{press, release, slide};
use super::{Harness, document_fixture, setup_function_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Focusable, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ScrollDelta, ScrollEvent, TestAppContext, point, px,
};
use std::time::Duration;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{AnimationPreviewMode, CommandId, TimelineCommand};

fn animation(cx: &mut TestAppContext) -> Harness {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.editor
                .set_animation_preview_mode(
                    view.editor.active_id().unwrap(),
                    AnimationPreviewMode::Editing,
                )
                .unwrap();
            view.redraw(cx);
        });
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
    });
    harness
}

#[gpui_kit::test]
fn timeline_time_hint_tracks_the_playhead_while_hovered(cx: &mut TestAppContext) {
    let harness = animation(cx);
    for seconds in [false, true] {
        harness.in_window(cx, |window, cx| {
            if seconds {
                crate::headless_tests::timeline::tool(window, "timeline-seconds", cx);
            }
            window.hover("timeline-time", cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        for time in [0.5, 1.5] {
            harness.in_window(cx, |window, cx| {
                harness.view.update(cx, |view, cx| {
                    view.editor
                        .seek_animation(view.editor.active_id().unwrap(), time)
                        .unwrap();
                    view.redraw(cx);
                });
                window.render_frame(cx);
                let unit = crate::t!("timeline.frames_label");
                let frame = (time * 60.).round();
                let expected_hint = if seconds {
                    format!("{frame} / 120 {unit}")
                } else {
                    format!("{time:.3} / 2.000 s")
                };
                assert_eq!(
                    window.find("timeline-time-hint").label(),
                    Some(expected_hint.as_str())
                );
                let current = window.find("timeline-time");
                let label = current.label().unwrap();
                if seconds {
                    assert!(label.starts_with(&format!("{time:.3} ")) && label.ends_with(" s"));
                } else {
                    assert!(
                        label.starts_with(&format!("{frame} ")) && label.ends_with(unit.as_ref())
                    );
                }
            });
        }
    }
}

#[gpui_kit::test]
fn seek_applies_press_move_and_release_against_the_current_ruler(cx: &mut TestAppContext) {
    let harness = animation(cx);
    harness.in_window(cx, |window, cx| {
        let view = harness.view.read(cx);
        let timeline = view.dock.as_ref().unwrap().timeline.clone();
        let history = view.editor.document().unwrap().history_lengths();
        harness.view.update(cx, |view, _| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.time_range = (0., 2.);
                    state.snap = true;
                })
                .unwrap();
            view.editor.toggle_animation().unwrap();
        });
        window.render_frame(cx);
        let bounds = window.find("timeline-ruler").bounds();
        let at = |fraction| {
            point(
                bounds.left() + bounds.size.width * fraction,
                bounds.center().y,
            )
        };
        let time = |cx: &gpui_kit::App| harness.editor(cx).animation().unwrap().edit_time;
        press(window, at(0.25), cx);
        assert_eq!(time(cx), 0.5);
        assert!(!harness.editor(cx).animation().unwrap().playing);
        slide(window, at(0.375), false, cx);
        assert_eq!(time(cx), 0.75);
        slide(window, at(0.625), false, cx);
        assert_eq!(time(cx), 1.25);

        harness.view.update(cx, |view, _| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .navigate_timeline_view(document, (0.25, 1.25), 0.)
                .unwrap();
        });
        let view = harness.view.read(cx);
        let fps = view.editor.timeline_projection().unwrap().fps;
        let range = view.editor.timeline_view().unwrap().time_range;
        let mapped = |fraction: f64| {
            zipzi_editor_core::timeline_time(range.0 + (range.1 - range.0) * fraction, fps, true)
                .unwrap()
        };
        slide(window, at(0.75), false, cx);
        assert_eq!(time(cx), mapped(0.75));
        release(window, at(0.313), cx);
        assert_eq!(time(cx), mapped(0.313));
        assert!(!timeline.read(cx).pointer_active());
        assert!(!harness.editor(cx).editing_input_active());
        assert_eq!(harness.document(cx).history_lengths(), history);
    });
}

#[gpui_kit::test]
fn fast_seek_to_retained_tail_holds_the_composed_endpoint(cx: &mut TestAppContext) {
    use super::canvas::common::present_motion;
    use zipzi_editor_core::{
        AnimationEvaluator, EditorCommand, ObjectKind, ObjectRef, PropertyPatch,
    };

    let harness = animation(cx);
    let duration = 1.127;
    let (tail, history) = harness.view.update(cx, |view, cx| {
        let editor = &mut view.editor;
        let projection = editor.timeline_projection().unwrap();
        let object = ObjectRef::new(ObjectKind::Motion, &projection.clip_id);
        let doc = editor.document().unwrap();
        let key = zipzi_editor_core::property::motion::DURATION.key;
        let patch = PropertyPatch {
            expected: doc.property_values(&object).unwrap(),
            changes: [(key, zipzi_editor_core::PropertyValue::Float(duration))].into(),
            scope: doc.property_scope(&object),
        };
        editor
            .execute(EditorCommand::SetObjectProperties { object, patch })
            .unwrap();
        let document = editor.active_id().unwrap();
        editor
            .update_timeline_view(document, |state| {
                state.time_range = (0., projection.display_end + 0.25);
                state.snap = true;
            })
            .unwrap();
        let history = editor.document().unwrap().history_lengths();
        view.redraw(cx);
        (projection.display_end as f32, history)
    });

    for (mode, sample) in [
        (AnimationPreviewMode::Result, duration),
        (AnimationPreviewMode::Editing, tail),
    ] {
        harness.in_window(cx, |window, cx| {
            harness.view.update(cx, |view, cx| {
                let document = view.editor.active_id().unwrap();
                view.editor
                    .set_animation_preview_mode(document, mode)
                    .unwrap();
                view.redraw(cx);
            });
            window.render_frame(cx);
            let ruler = window.find("timeline-ruler").bounds();
            let left = point(ruler.left() + ruler.size.width * 0.2, ruler.center().y);
            let right = point(ruler.right() - px(2.), ruler.center().y);
            press(window, left, cx);
            slide(window, right, false, cx);
            assert_eq!(harness.editor(cx).animation().unwrap().edit_time, tail);
            slide(window, left, false, cx);
            release(window, right, cx);
            harness.view.update(cx, |view, cx| {
                assert_eq!(view.editor.animation().unwrap().edit_time, tail);
                assert!(!view.editor.editing_input_active());
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                let problems = view.feedback.bar.read(cx).problems.read(cx).reports();
                assert!(problems.is_empty(), "{problems:?}");
                present_motion(view, cx, &mut AnimationEvaluator::default());
                let shown = &view.displayed_animation().unwrap().motion_positions[0];
                assert!((shown.local_time - sample).abs() < 0.00001);
            });
        });
    }
}

#[gpui_kit::test]
fn seek_edge_scroll_updates_the_playhead_without_mouse_events(cx: &mut TestAppContext) {
    let harness = animation(cx);
    let (ruler, edge) = harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, _| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.time_range = (0.25, 1.25);
                    state.snap = false;
                })
                .unwrap();
        });
        window.render_frame(cx);
        let ruler = window.find("timeline-ruler").bounds();
        let edge = point(ruler.right() - px(4.), ruler.center().y);
        press(window, ruler.center(), cx);
        slide(window, ruler.center() + point(px(20.), px(0.)), false, cx);
        slide(window, edge, false, cx);
        (ruler, edge)
    });
    let at_edge = |range: (f64, f64)| {
        range.0
            + f64::from((edge.x - ruler.left()).as_f32()) / f64::from(ruler.size.width.as_f32())
                * (range.1 - range.0)
    };
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    let first_range = harness.in_window(cx, |_, cx| {
        let view = harness.view.read(cx);
        let range = view.editor.timeline_view().unwrap().time_range;
        assert!(range.0 > 0.25);
        assert_eq!(
            harness.editor(cx).animation().unwrap().edit_time,
            at_edge(range) as f32
        );
        range
    });
    cx.background_executor
        .advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    let final_range = harness.in_window(cx, |window, cx| {
        let view = harness.view.read(cx);
        let range = view.editor.timeline_view().unwrap().time_range;
        assert!(
            range.0 > first_range.0,
            "stationary pointer keeps scrolling"
        );
        assert_eq!(
            view.editor.animation().unwrap().edit_time,
            at_edge(range) as f32
        );
        release(window, ruler.center(), cx);
        let expected = ((range.0 + range.1) * 0.5) as f32;
        assert!((harness.editor(cx).animation().unwrap().edit_time - expected).abs() < 1e-6);
        range
    });
    cx.background_executor
        .advance_clock(Duration::from_millis(64));
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.timeline_view().unwrap().time_range, final_range);
        assert!(!view.editor.editing_input_active());
    });
}

#[gpui_kit::test]
fn shift_wheel_and_hand_and_middle_drag_pan_without_asset_edits(cx: &mut TestAppContext) {
    let harness = animation(cx);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| state.time_range = (0.5, 1.))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        let position = window.find("timeline-graph").bounds().center();
        for delta in [point(px(24.), px(0.)), point(px(0.), px(24.))] {
            let before = harness.editor(cx).timeline_view().unwrap().time_range;
            window.dispatch_event(
                ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(delta),
                    modifiers: Modifiers {
                        shift: true,
                        ..Default::default()
                    },
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            let after = harness.editor(cx).timeline_view().unwrap().time_range;
            assert!(after.0 < before.0);
            assert!((after.1 - after.0 - 0.5).abs() < 1e-9);
        }
        super::timeline::toggle_pan_tool(&harness, window, cx);
        window.render_frame(cx);
        let before = harness.editor(cx).timeline_view().unwrap().time_range.0;
        let origin = window.find("timeline-graph").bounds().center();
        press(window, origin, cx);
        slide(window, origin - point(px(40.), px(0.)), false, cx);
        release(window, origin - point(px(40.), px(0.)), cx);
        assert!(harness.editor(cx).timeline_view().unwrap().time_range.0 > before);
        assert!(harness.editor(cx).timeline_edit().is_none());
        super::timeline::toggle_pan_tool(&harness, window, cx);
        window.render_frame(cx);
        let before = harness.editor(cx).timeline_view().unwrap().time_range.0;
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Middle,
                position: origin,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                position: origin - point(px(40.), px(0.)),
                pressed_button: Some(MouseButton::Middle),
                modifiers: Modifiers::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Middle,
                position: origin - point(px(40.), px(0.)),
                modifiers: Modifiers::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        assert!(harness.editor(cx).timeline_view().unwrap().time_range.0 > before);
        assert!(harness.editor(cx).timeline_edit().is_none());
        assert_eq!(harness.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn transport_buttons_and_shortcuts_share_endpoints_and_key_navigation(cx: &mut TestAppContext) {
    let harness = animation(cx);
    harness.in_window(cx, |window, cx| {
        let focus = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .focus_handle(cx);
        window.focus(&focus, cx);
        crate::keybindings::reset(cx).unwrap();
        window.hover("timeline-graph", cx);
        window.press("shift-right", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, 2.);
        window.press("shift-left", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, 0.);
        window.press("secondary-right", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, 2.);
        window.press("secondary-left", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, 0.);
        crate::headless_tests::timeline::tool(window, "timeline-end", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, 2.);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        crate::headless_tests::timeline::tool(window, "timeline-start", cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        crate::headless_tests::timeline::tool(window, "timeline-next-frame", cx);
        assert!((harness.editor(cx).animation().unwrap().edit_time - 1. / 60.).abs() < 1e-6);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        crate::headless_tests::timeline::tool(window, "timeline-previous-frame", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, 0.);
        assert_eq!(harness.document(cx).history_lengths(), (0, 0));
        assert!(window.try_find("timeline-motion").is_none());
        assert!(window.try_find("timeline-new-motion").is_none());
        assert!(window.find("assets-create").visible());
    });
}

#[gpui_kit::test]
fn edge_pan_keeps_key_candidate_alive_and_commits_one_undo_step(cx: &mut TestAppContext) {
    let harness = animation(cx);
    let (key, pointer, before) = harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.time_range = (0., 0.5);
                    state.snap = false;
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        let p = harness.editor(cx).timeline_projection().unwrap();
        let key = p.tracks.values().next().unwrap().keys[0].reference.clone();
        let origin = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .key_position(&key)
            .unwrap()
            + point(px(2.), px(0.));
        let bounds = window.find("timeline-graph").bounds();
        let pointer = point(bounds.right() - px(2.), origin.y);
        press(window, origin, cx);
        slide(window, pointer, false, cx);
        let edit = harness.editor(cx).timeline_edit().unwrap();
        let before = (edit.identity.edit, edit.candidate.tracks[0].initial.time);
        window.dispatch_event(
            ScrollEvent {
                position: pointer,
                delta: ScrollDelta::Pixels(point(px(-24.), px(0.))),
                modifiers: Modifiers {
                    shift: true,
                    ..Default::default()
                },
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        (key, pointer, before)
    });
    cx.run_until_parked();
    for _ in 0..8 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    harness.view.read_with(cx, |view, _| {
        let edit = view
            .editor
            .timeline_edit()
            .expect("pan must preserve the candidate");
        assert_eq!(edit.identity.edit, before.0);
        assert!(edit.candidate.tracks[0].initial.time > before.1);
        assert!(view.editor.timeline_view().unwrap().time_range.0 > 0.);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
    harness.in_window(cx, |window, cx| {
        release(window, pointer, cx);
        assert_eq!(harness.document(cx).history_lengths(), (1, 0));
        harness
            .view
            .update(cx, |view, cx| view.run_command(CommandId::Undo, window, cx));
        assert_eq!(
            harness
                .editor(cx)
                .timeline_projection()
                .unwrap()
                .key(&key)
                .unwrap()
                .time,
            0.
        );
    });
    cx.executor().advance_clock(Duration::from_millis(64));
    cx.run_until_parked();
    harness
        .view
        .read_with(cx, |view, _| assert!(view.editor.timeline_edit().is_none()));
}

#[gpui_kit::test]
fn escape_stops_edge_pan_and_restores_asset_after_late_pointer_input(cx: &mut TestAppContext) {
    let harness = animation(cx);
    let pointer = harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |view| {
                    view.time_range = (0., 0.5);
                    view.snap = false;
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        let p = harness.editor(cx).timeline_projection().unwrap();
        let key = &p.tracks.values().next().unwrap().keys[0].reference;
        let origin = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .key_position(key)
            .unwrap()
            + point(px(2.), px(0.));
        let pointer = point(
            window.find("timeline-graph").bounds().right() - px(2.),
            origin.y,
        );
        press(window, origin, cx);
        slide(window, pointer, false, cx);
        pointer
    });
    cx.run_until_parked();
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    harness.in_window(cx, |window, cx| {
        assert!(harness.editor(cx).timeline_edit().is_some());
        window.press("escape", cx);
        slide(window, pointer, false, cx);
        release(window, pointer, cx);
    });
    let range = harness.view.read_with(cx, |view, _| {
        view.editor.timeline_view().unwrap().time_range
    });
    cx.executor().advance_clock(Duration::from_millis(160));
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.timeline_view().unwrap().time_range, range);
        assert!(view.editor.timeline_edit().is_none());
        assert_eq!(
            view.editor
                .timeline_projection()
                .unwrap()
                .tracks
                .values()
                .next()
                .unwrap()
                .keys[0]
                .time,
            0.
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn marquee_edge_pan_keeps_offscreen_keys_and_scrolls_rows(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parameters(24).unwrap();
    let harness = setup_function_document(cx, document, assets);
    let pointer = harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        harness.view.update(cx, |view, cx| {
            let d = view.editor.active_id().unwrap();
            view.editor.create_timeline_motion(d).unwrap();
            view.editor.seek_timeline(d, 0.25).unwrap();
            let parameters = view.editor.document().unwrap().parameters();
            for parameter in parameters {
                view.editor
                    .execute_timeline(
                        d,
                        TimelineCommand::WriteValue {
                            channel: zipzi_editor_core::TimelineChannelId::Property(
                                StateProperty::Parameter {
                                    parameter: parameter.id,
                                },
                            ),
                            track_id: None,
                            selected_key: None,
                            value: 0.,
                        },
                    )
                    .unwrap();
            }
            view.editor
                .update_timeline_view(d, |state| {
                    state.time_range = (0., 0.5);
                    state.keys.clear();
                    state.channels.clear();
                    state.reveal_row = None;
                    state.scroll = 0.;
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        let bounds = window.find("timeline-graph").bounds();
        let origin = bounds.origin + point(px(8.), px(2.));
        let pointer = point(bounds.right() - px(2.), bounds.bottom() - px(2.));
        press(window, origin, cx);
        slide(window, pointer, false, cx);
        pointer
    });
    let (initial, history) = harness.view.read_with(cx, |view, _| {
        (
            view.editor.timeline_view().unwrap().keys.clone(),
            view.editor.document().unwrap().history_lengths(),
        )
    });
    assert!(!initial.is_empty());
    cx.run_until_parked();
    for _ in 0..60 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    harness.view.read_with(cx, |view, _| {
        let state = view.editor.timeline_view().unwrap();
        assert!(state.time_range.0 > 0.25, "{:?}", state.time_range);
        assert!(state.scroll > 0.);
        assert!(state.keys.is_superset(&initial));
        assert!(state.keys.len() > initial.len());
        assert_eq!(view.editor.document().unwrap().history_lengths(), history);
    });
    harness.in_window(cx, |window, cx| release(window, pointer, cx));
    let range = harness.view.read_with(cx, |view, _| {
        view.editor.timeline_view().unwrap().time_range
    });
    cx.executor().advance_clock(Duration::from_millis(64));
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.timeline_view().unwrap().time_range, range)
    });
}

#[gpui_kit::test]
fn search_clear_restores_channels_and_expression_selection_keeps_preview_mode(
    cx: &mut TestAppContext,
) {
    let harness = animation(cx);
    harness.in_window(cx, |window, cx| {
        window.click("timeline-search", cx);
        window.input("nothing matches", cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        let rows = harness.editor(cx).timeline_projection().unwrap().rows.len();
        assert!(harness.editor(cx).timeline_rows().unwrap().len() < rows);
        window.within("timeline-search").click("clean", cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        let rows = harness
            .editor(cx)
            .timeline_projection()
            .unwrap()
            .visible_rows(&Default::default())
            .len();
        assert!(
            harness
                .editor(cx)
                .timeline_view()
                .unwrap()
                .search
                .is_empty()
        );
        assert_eq!(harness.editor(cx).timeline_rows().unwrap().len(), rows);
        super::animation::click_expression(&harness, window, 0, cx);
        assert_eq!(
            harness.editor(cx).animation().unwrap().preview_mode,
            AnimationPreviewMode::Editing
        );
        assert!(harness.editor(cx).animation().unwrap().expression.is_some());
        super::animation::toggle_preview_effect(window, "animation-preview-expressions", cx);
        assert_eq!(
            harness.editor(cx).animation().unwrap().preview_mode,
            AnimationPreviewMode::Result
        );
        assert_eq!(harness.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn transport_slots_stay_fixed_across_frame_digits_and_subframes(cx: &mut TestAppContext) {
    let h = animation(cx);
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        for seconds in [false, true] {
            if seconds {
                super::timeline::tool(w, "timeline-seconds", cx);
            }
            let mut samples = Vec::new();
            for frame in [9., 10., 19.125, 99., 100., 110.0625] {
                h.view.update(cx, |v, cx| {
                    v.editor
                        .seek_animation(v.editor.active_id().unwrap(), frame / 60.)
                        .unwrap();
                    v.redraw(cx);
                });
                w.render_frame(cx);
                let play = w.find("animation-play-pause").bounds();
                let time = w.find("timeline-time");
                let slot = time.bounds();
                let label = time.label().unwrap().to_owned();
                let speed = w.find("timeline-playback-speed").bounds();
                let positions = [play.center().x, slot.left(), slot.right(), speed.left()];
                assert!(slot.right() <= speed.left());
                samples.push((label, positions));
            }
            for (label, positions) in &samples[1..] {
                assert_ne!(label, &samples[0].0);
                for (a, b) in positions.iter().zip(samples[0].1) {
                    assert!((*a - b).abs() <= px(0.5), "{samples:?}");
                }
            }
        }
    });
}

#[gpui_kit::test]
fn transport_stays_aligned_during_playback_and_wrap(cx: &mut TestAppContext) {
    let h = animation(cx);
    cx.run_until_parked();
    for seconds in [false, true] {
        h.in_window(cx, |w, cx| {
            if seconds {
                super::timeline::tool(w, "timeline-seconds", cx);
            }
            let bounds = |w: &gpui_kit::Window| {
                [
                    "animation-play-pause",
                    "timeline-time",
                    "timeline-playback-speed",
                    "timeline-more",
                ]
                .map(|id| w.find(id).bounds())
            };
            let initial = bounds(w);
            w.click("animation-play-pause", cx);
            let mut evaluator = zipzi_editor_core::AnimationEvaluator::default();
            let mut labels = std::collections::HashSet::new();
            for start in [0.13, 0.16, 1.64, 1.67, 1.999] {
                h.view.update(cx, |view, cx| {
                    let anchor = std::time::Instant::now() - Duration::from_millis(12);
                    view.presentation.animation_anchor = Some((anchor, start));
                    view.schedule_animation_frame(w, cx);
                });
                w.simulate_next_frame(cx);
                h.view.update(cx, |view, cx| {
                    super::canvas::common::present_motion(view, cx, &mut evaluator);
                });
                w.render_frame(cx);
                assert_eq!(bounds(w), initial);
                labels.insert(w.find("timeline-time").label().unwrap().to_owned());
            }
            assert!(labels.len() >= 3, "{labels:?}");
            assert!(h.editor(cx).animation().unwrap().playing);
            w.click("animation-play-pause", cx);
            w.render_frame(cx);
            assert_eq!(bounds(w), initial);
        });
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn transport_fits_the_visible_panel_as_dock_width_changes(cx: &mut TestAppContext) {
    let h = animation(cx);
    for width in [640., 780., 1024., 1440.] {
        cx.simulate_window_resize(h.window.into(), gpui_kit::size(px(width), px(680.)));
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let outer = w.find("timeline-toolbar").bounds();
            let mut edge = outer.left();
            for id in [
                "timeline-curve-tools",
                "animation-play-pause",
                "timeline-time",
                "timeline-more",
            ] {
                let b = w.find(id).bounds();
                assert!(
                    b.left() >= edge && b.right() <= outer.right() + px(0.5),
                    "{width} {outer:?} {id} {b:?} {edge:?}"
                );
                edge = b.right();
            }
        });
    }
}

#[gpui_kit::test]
fn transport_fits_measured_dock_widths_at_all_ui_scales(cx: &mut TestAppContext) {
    use crate::settings::{Settings, UiScale};
    use gpui_kit::BorrowAppContext;
    use gpui_kit::component::ThemeMode;
    let h = animation(cx);
    for scale in UiScale::ALL {
        h.in_window(cx, |w, cx| {
            cx.update_global::<Settings, _>(|s, _| s.set_ui_scale(scale).unwrap());
            crate::theme::change(ThemeMode::Dark, cx);
            h.view.update(cx, |_, cx| cx.notify());
            w.refresh();
        });
        cx.run_until_parked();
        for target in [1024., 780., 480., 320.] {
            let mut width = target + 320.;
            // Account for the left dock, splitters and padding in this layout.
            for _ in 0..4 {
                cx.simulate_window_resize(h.window.into(), gpui_kit::size(px(width), px(680.)));
                cx.run_until_parked();
                let measured = h.in_window(cx, |w, cx| {
                    w.render_frame(cx);
                    w.find("timeline-toolbar").bounds().size.width.as_f32()
                });
                if (measured - target).abs() <= 0.5 {
                    break;
                }
                width += target - measured;
            }
            h.in_window(cx, |w, cx| {
                w.render_frame(cx);
                let outer = w.find("timeline-toolbar").bounds();
                assert!(
                    (outer.size.width.as_f32() - target).abs() <= 0.5,
                    "{target} {scale:?} {outer:?}"
                );
                let onion = w.find("onion-toggle").bounds();
                let settings = w.find("onion-settings").bounds();
                assert_eq!(onion.top(), settings.top());
                assert_eq!(onion.bottom(), settings.bottom());
                assert_eq!(onion.right() - settings.left(), px(1.));
                if let Some(fit) = w.try_find("timeline-fit") {
                    let gap = onion.left() - fit.bounds().right();
                    let expected = crate::ui::compact::scaled(4., cx);
                    assert!(
                        (gap - expected).abs() <= px(0.5),
                        "{target} {scale:?} {gap:?}"
                    );
                }
                let mut edge = outer.left();
                for id in [
                    "timeline-curve-tools",
                    "function-add",
                    "animation-play-pause",
                    "timeline-time",
                    "timeline-more",
                ] {
                    let Some(item) = w.try_find(id) else {
                        assert_eq!(id, "function-add");
                        continue;
                    };
                    let b = item.bounds();
                    assert!(
                        b.left() >= edge - px(0.5) && b.right() <= outer.right() + px(0.5),
                        "{target} {scale:?} {id} {b:?} after {edge:?}, {outer:?}"
                    );
                    edge = b.right();
                }
            });
        }
    }
}

fn onion_frames(editor: &zipzi_editor_core::Editor) -> Vec<f32> {
    editor
        .onion_markers(&editor.function_projection().unwrap())
        .unwrap()
        .samples
        .iter()
        .map(|s| s.position)
        .collect()
}

#[gpui_kit::test]
fn onion_motion_strip_and_settings_update_references_and_preserve_pins(cx: &mut TestAppContext) {
    let h = animation(cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |view, cx| {
            let id = view.editor.active_id().unwrap();
            view.editor.seek_timeline(id, 1.).unwrap();
            view.editor
                .update_timeline_view(id, |v| v.time_range = (0.7, 1.3))
                .unwrap();
            view.redraw(cx);
        });
        w.render_frame(cx);
        w.click("onion-toggle", cx);
        w.render_frame(cx);
        w.click("onion-strip-step-up", cx);
        w.render_frame(cx);
        let editor = h.editor(cx);
        let plan = editor
            .onion_markers(&editor.function_projection().unwrap())
            .unwrap();
        assert_eq!(
            plan.samples.iter().map(|s| s.position).collect::<Vec<_>>(),
            [58., 62., 56., 64.].map(|f| f / 60.)
        );
        assert_eq!(h.document(cx).onion.settings.parameter.interval, 10);
        w.click("onion-pin-current", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.pins(&plan.axis), &[1.]);
        w.click("onion-pin-current", cx);
        w.render_frame(cx);
        let pos = plan.samples[0].position;
        w.click(format!("onion-pin-{}", pos.to_bits()), cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.pins(&plan.axis), &[pos]);
        w.click("onion-settings", cx);
        w.render_frame(cx);
        assert!(w.find("onion-clear").visible());
        w.click("onion-step-c", cx);
        w.render_frame(cx);
        assert_eq!(
            onion_frames(h.editor(cx)),
            [58., 57., 63., 54., 66.].map(|f| f / 60.)
        );
        w.click("onion-keys", cx);
        w.render_frame(cx);
        assert!(w.try_find("onion-step-c").is_none());
        assert!(w.try_find("onion-strip-step-up").is_none());
        assert_eq!(onion_frames(h.editor(cx)), [58., 0., 120.].map(|f| f / 60.));
        w.click("onion-reset", cx);
        w.render_frame(cx);
        assert_eq!(
            onion_frames(h.editor(cx)),
            [59., 61., 58., 62.].map(|f| f / 60.)
        );
        assert_eq!(h.document(cx).onion.pins(&plan.axis), &[pos]);
        w.click("onion-clear", cx);
        w.render_frame(cx);
        assert!(h.document(cx).onion.pins(&plan.axis).is_empty());
        assert_eq!(h.editor(cx).function_projection().unwrap().cursor, 1.);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn onion_motion_reference_preserves_live_frame(cx: &mut TestAppContext) {
    let h = animation(cx);
    h.in_window(cx, |window, cx| {
        window.click("onion-toggle", cx);
        window.render_frame(cx);
        let editor = h.editor(cx);
        let markers = editor
            .onion_markers(&editor.function_projection().unwrap())
            .unwrap();
        assert_eq!(markers.samples.len(), 2);
        assert_eq!(markers.samples[0].position, 1. / 60.);
        assert_eq!(markers.samples[1].position, 2. / 60.);
        window.click("onion-settings", cx);
        window.render_frame(cx);
        assert!(!h.document(cx).onion.settings.wrap_frames);
        window.click("onion-wrap", cx);
        window.render_frame(cx);
        assert_eq!(
            onion_frames(h.editor(cx)),
            [120., 1., 119., 2.].map(|f| f / 60.)
        );
        window.click("onion-wrap", cx);
        window.render_frame(cx);
        window.click("onion-all", cx);
        window.render_frame(cx);
        window.click("onion-keys", cx);
        window.render_frame(cx);
        let editor = h.editor(cx);
        let markers = editor
            .onion_markers(&editor.function_projection().unwrap())
            .unwrap();
        assert_eq!(markers.samples.len(), 1);
        assert_eq!(markers.samples[0].position, 2.);
        window.click("onion-interval", cx);
        window.render_frame(cx);
        let mut request = h.view.update(cx, |v, _| {
            v.editor.invalidate_animation_requests();
            v.editor.animation_request().unwrap()
        });
        let plan = request.onion.as_ref().unwrap();
        assert!(plan.settings.all_objects);
        assert_eq!(
            plan.settings.time.sampling,
            zipzi_editor_core::OnionSampling::Interval
        );
        let mut evaluator = zipzi_editor_core::AnimationEvaluator::default();
        let main = evaluator.evaluate(&request, |_, _| true).unwrap();
        assert!(main.scene.onion.is_none());
        let output = evaluator.evaluate_viewport(&request, |_, _| true).unwrap();
        let zipzi_editor_core::ViewportScene::Full(frame) = output.scene else {
            panic!()
        };
        assert_eq!(main.identity, output.identity);
        assert!(std::sync::Arc::ptr_eq(
            &frame.runtime_frame,
            &main.scene.runtime_frame
        ));
        assert!(std::sync::Arc::ptr_eq(
            &frame.viewport_frame,
            &main.scene.viewport_frame
        ));
        assert!(frame.onion.as_ref().unwrap().plan.settings.above);
        let mut cache = zipzi_editor_core::OnionCache::default();
        let layers = cache.layers(frame.onion.as_ref().unwrap());
        assert!(!layers.is_empty());
        let mut sample = request.clone();
        sample.onion = None;
        sample.identity.time = layers[0].sample.position;
        let expected = zipzi_editor_core::AnimationEvaluator::default()
            .evaluate(&sample, |_, _| true)
            .unwrap();
        assert_eq!(expected.scene.viewport_frame, layers[0].frame);
        std::sync::Arc::make_mut(request.onion.as_mut().unwrap())
            .settings
            .above = false;
        let behind = evaluator.evaluate_viewport(&request, |_, _| true).unwrap();
        let zipzi_editor_core::ViewportScene::Full(frame) = behind.scene else {
            panic!()
        };
        let preview = frame.onion.as_ref().unwrap();
        assert!(!preview.plan.settings.above);
        assert!(std::sync::Arc::ptr_eq(
            &cache.layers(preview)[0].frame,
            &layers[0].frame
        ));
        request.onion = None;
        let clean = evaluator.evaluate_viewport(&request, |_, _| true).unwrap();
        assert_eq!(clean.identity.time, main.identity.time);
        if let zipzi_editor_core::ViewportScene::Full(scene) = clean.scene {
            assert!(scene.onion.is_none());
            assert_eq!(
                scene.viewport_frame.drawables.len(),
                main.scene.viewport_frame.drawables.len()
            );
        }
    });
}
