use super::super::{document_fixture, setup_with_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ScrollDelta, ScrollEvent, TestAppContext, point, px,
};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{ParameterDraft, TimelineChannelId, TimelineCommand, TimelineDisplayMode};

#[gpui_kit::test]
fn parameter_ranges_normalize_independently_and_axis_ticks_pan_and_zoom_with_curves(
    cx: &mut TestAppContext,
) {
    let (mut document, assets) = document_fixture::animation_document().unwrap();
    let parameter = document.parameters()[0].id.clone();
    let mut draft = document.parameter_draft(&parameter).unwrap();
    draft.minimum = -30.;
    draft.maximum = 30.;
    document
        .update_parameter(&parameter, draft, document.parameter_model_revision())
        .unwrap();
    let second = document
        .create_parameter(ParameterDraft {
            name: "Wide range".into(),
            runtime_id: "ParamWide".into(),
            minimum: 0.,
            maximum: 100.,
            ..Default::default()
        })
        .unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        harness.view.update(cx, |view, cx| {
            use gpui_kit::component::dock::DockPlacement;
            view.dock.as_ref().unwrap().area.update(cx, |area, cx| {
                area.set_dock_size(DockPlacement::Bottom, px(320.), window, cx);
            });
            let document = view.editor.active_id().unwrap();
            let projection = view.editor.timeline_projection().unwrap();
            let track = projection.tracks.values().next().unwrap();
            for (key, value) in [
                (track.keys[0].reference.clone(), -30.),
                (track.keys[1].reference.clone(), 30.),
            ] {
                let time = projection.key(&key).unwrap().time;
                view.editor
                    .execute_timeline(document, TimelineCommand::SetKey { key, time, value })
                    .unwrap();
            }
            let channel = TimelineChannelId::Property(StateProperty::Parameter {
                parameter: second.clone(),
            });
            for (time, value) in [(0., 0.), (1., 100.)] {
                view.editor.seek_timeline(document, time).unwrap();
                view.editor
                    .execute_timeline(
                        document,
                        TimelineCommand::WriteValue {
                            channel: channel.clone(),
                            track_id: None,
                            selected_key: None,
                            value,
                        },
                    )
                    .unwrap();
            }
            let projection = view.editor.timeline_projection().unwrap();
            let rows: Vec<_> = projection
                .rows
                .iter()
                .filter(|row| row.track_id.is_some())
                .map(|row| row.id.clone())
                .collect();
            view.editor
                .update_timeline_view(document, |state| {
                    state.channels = rows.into_iter().collect();
                    state.mode = TimelineDisplayMode::Curves;
                    state.time_range = (0., 2.5);
                })
                .unwrap();
            view.redraw(cx);
        });
    });
    cx.run_until_parked();
    let (keys, original, history) = harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let dock = harness.view.read(cx).dock.as_ref().unwrap();
        let timeline = dock.timeline.read(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let keys: Vec<_> = projection
            .tracks
            .values()
            .map(|track| {
                (
                    track.keys[0].reference.clone(),
                    track.keys[1].reference.clone(),
                )
            })
            .collect();
        assert_eq!(keys.len(), 2);
        for index in [0, 1] {
            let (a, b) = if index == 0 {
                (&keys[0].0, &keys[1].0)
            } else {
                (&keys[0].1, &keys[1].1)
            };
            assert!(
                (timeline.key_position(a).unwrap().y - timeline.key_position(b).unwrap().y).abs()
                    < px(0.001)
            );
        }
        let ticks = timeline.axis_ticks();
        assert!(
            ticks
                .iter()
                .find(|tick| tick.0 == 0.)
                .unwrap()
                .1
                .starts_with("0%")
        );
        assert!(
            ticks
                .iter()
                .find(|tick| tick.0 == 1.)
                .unwrap()
                .1
                .starts_with("100%")
        );
        let document = harness.document(cx);
        (
            keys,
            document
                .motion_definition(&projection.clip_id)
                .unwrap()
                .as_ref()
                .clone(),
            document.history_lengths(),
        )
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        super::tool(window, "timeline-normalized", cx);
        window.render_frame(cx);
        let timeline = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx);
        assert!(
            (timeline.key_position(&keys[0].1).unwrap().y
                - timeline.key_position(&keys[1].1).unwrap().y)
                .abs()
                > px(20.)
        );
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        super::tool(window, "timeline-normalized", cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    // Focusing a selected row changes ruler units, never the peer curves/camera.
    for (channel, bound) in [
        (
            TimelineChannelId::Property(StateProperty::Parameter {
                parameter: parameter.clone(),
            }),
            "30",
        ),
        (
            TimelineChannelId::Property(StateProperty::Parameter {
                parameter: second.clone(),
            }),
            "100",
        ),
    ] {
        harness.in_window(cx, |window, cx| {
            let projection = harness.editor(cx).timeline_projection().unwrap();
            let row = projection
                .rows
                .iter()
                .find(|row| row.channel.as_ref() == Some(&channel) && row.track_id.is_some())
                .unwrap();
            let timeline = harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .timeline
                .read(cx);
            let before = timeline.key_position(&keys[0].1).unwrap();
            let grid = timeline.axis_ticks();
            window.click(format!("timeline-row-{:?}", row.id), cx);
            window.render_frame(cx);
            let view = harness.view.read(cx);
            let state = view.editor.timeline_view().unwrap();
            assert_eq!(state.channels.len(), 2);
            assert_eq!(state.curve_focus.as_ref(), Some(&channel));
            let timeline = view.dock.as_ref().unwrap().timeline.read(cx);
            assert_eq!(timeline.key_position(&keys[0].1).unwrap(), before);
            let ticks = timeline.axis_ticks();
            assert_ne!(
                ticks.iter().map(|tick| &tick.1).collect::<Vec<_>>(),
                grid.iter().map(|tick| &tick.1).collect::<Vec<_>>()
            );
            assert!(ticks.iter().all(|tick| !tick.1.contains('%')));
            assert!(
                ticks
                    .iter()
                    .find(|tick| tick.0 == 1.)
                    .unwrap()
                    .1
                    .starts_with(bound)
            );
            assert!(ticks.iter().filter(|tick| !tick.1.is_empty()).count() >= 5);
        });
        cx.run_until_parked();
    }
    // Curve and key clicks focus the corresponding ruler without hiding peers.
    harness.in_window(cx, |window, cx| {
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let first = keys
            .iter()
            .find(|keys| {
                projection.tracks[&keys.0.track_id].channel
                    == TimelineChannelId::Property(StateProperty::Parameter {
                        parameter: parameter.clone(),
                    })
            })
            .unwrap();
        let second_keys = keys
            .iter()
            .find(|keys| {
                projection.tracks[&keys.0.track_id].channel
                    == TimelineChannelId::Property(StateProperty::Parameter {
                        parameter: second.clone(),
                    })
            })
            .unwrap();
        let timeline = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx);
        let a = timeline.key_position(&first.0).unwrap();
        let b = timeline.key_position(&first.1).unwrap();
        let on_curve = a + (b - a) * 0.4;
        let on_key = timeline.key_position(&second_keys.1).unwrap();
        for (position, channel) in [
            (
                on_curve,
                TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: parameter.clone(),
                }),
            ),
            (
                on_key,
                TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: second.clone(),
                }),
            ),
        ] {
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let view = harness.view.read(cx);
            let state = view.editor.timeline_view().unwrap();
            assert_eq!(state.curve_focus.as_ref(), Some(&channel));
            assert_eq!(state.channels.len(), 2);
            assert_eq!(
                view.dock
                    .as_ref()
                    .unwrap()
                    .timeline
                    .read(cx)
                    .key_position(&first.1)
                    .unwrap(),
                b
            );
        }
    });
    cx.run_until_parked();
    // Clearing focus restores a common percentage ruler, including after a pan.
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| state.curve_focus = None)
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    for button in [MouseButton::Left, MouseButton::Middle] {
        if button == MouseButton::Left {
            harness.in_window(cx, |window, cx| {
                super::toggle_pan_tool(&harness, window, cx)
            });
        }
        for dy in [8., -8.] {
            harness.in_window(cx, |window, cx| {
                window.render_frame(cx);
                let timeline = harness
                    .view
                    .read(cx)
                    .dock
                    .as_ref()
                    .unwrap()
                    .timeline
                    .read(cx);
                let before = timeline.key_position(&keys[0].1).unwrap();
                let tick = timeline
                    .axis_ticks()
                    .into_iter()
                    .find(|tick| tick.0 > 0. && tick.0 < 1. && !tick.1.is_empty())
                    .unwrap();
                let origin = window.find("timeline-graph").bounds().center();
                let end = origin + point(px(0.), px(dy));
                window.dispatch_event(
                    MouseDownEvent {
                        button,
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
                        position: end,
                        pressed_button: Some(button),
                        modifiers: Modifiers::default(),
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        button,
                        position: end,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
                let timeline = harness
                    .view
                    .read(cx)
                    .dock
                    .as_ref()
                    .unwrap()
                    .timeline
                    .read(cx);
                let after = timeline.key_position(&keys[0].1).unwrap();
                let next = timeline
                    .axis_ticks()
                    .into_iter()
                    .find(|candidate| candidate.0 == tick.0)
                    .unwrap();
                assert!((after.y - before.y - px(dy)).abs() < px(0.01));
                assert!((next.2 - tick.2 - dy).abs() < 0.01);
                assert_eq!(
                    tick.1, next.1,
                    "panning must move a tick, rather than change its value"
                );
            });
        }
        if button == MouseButton::Left {
            harness.in_window(cx, |window, cx| {
                super::toggle_pan_tool(&harness, window, cx)
            });
        }
    }
    harness.in_window(cx, |window, cx| {
        let position = window.find("timeline-graph").bounds().center();
        let timeline = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .clone();
        let key_positions = |cx: &gpui_kit::App| {
            let timeline = timeline.read(cx);
            [&keys[0].0, &keys[0].1].map(|key| timeline.key_position(key).unwrap())
        };
        let state = harness.editor(cx).timeline_view().unwrap();
        let time_range = state.time_range;
        let scroll = state.scroll;
        let mut before = key_positions(cx);
        for (delta, zoom_in) in [
            (ScrollDelta::Lines(point(0., 1.)), true),
            (ScrollDelta::Lines(point(0., -1.)), false),
            (ScrollDelta::Pixels(point(px(0.), px(8.))), true),
        ] {
            window.dispatch_event(
                ScrollEvent {
                    position,
                    delta,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let after = key_positions(cx);
            let scale = (after[0].y - after[1].y) / (before[0].y - before[1].y);
            assert_eq!(scale > 1., zoom_in);
            assert_ne!(scale, 1.);
            for (before, after) in before.into_iter().zip(after) {
                assert_eq!(before.x, after.x);
                assert!((after.y - position.y - (before.y - position.y) * scale).abs() < px(0.01));
            }
            before = after;
        }
        let view = harness.view.read(cx);
        let state = view.editor.timeline_view().unwrap();
        assert_eq!(state.time_range, time_range);
        assert_eq!(state.scroll, scroll);
        assert!(view.editor.timeline_edit().is_none());
        assert_eq!(view.editor.document().unwrap().history_lengths(), history);
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .motion_definition(&original.id)
                .unwrap()
                .as_ref(),
            &original
        );
    });
    // A single channel automatically has an actual-value ruler, with no focus.
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            let projection = view.editor.timeline_projection().unwrap();
            let row = projection
                .rows
                .iter()
                .find(|row| {
                    row.channel.as_ref()
                        == Some(&TimelineChannelId::Property(StateProperty::Parameter {
                            parameter: parameter.clone(),
                        }))
                        && row.track_id.is_some()
                })
                .unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.channels = [row.id.clone()].into_iter().collect();
                    state.curve_focus = None;
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        let ticks = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .axis_ticks();
        assert!(ticks.iter().all(|tick| !tick.1.contains('%')));
        assert!(ticks.iter().any(|tick| tick.1.starts_with("-30")));
        assert!(ticks.iter().any(|tick| tick.1.starts_with("30")));
        assert!(ticks.iter().filter(|tick| !tick.1.is_empty()).count() >= 5);
    });
}
