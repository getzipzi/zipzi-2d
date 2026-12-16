//! Regressions for asset scrubbing, paste targets, selection and narrow docks.
use super::slide_number_input::{press, release, slide};
use super::{Harness, document_fixture, setup_with_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, Focusable, TestAppContext, VisualTestContext, point, px};
use zipzi_editor_core::{CommandId, TimelineChannelId, TimelineCommand};

fn animation(cx: &mut TestAppContext) -> Harness {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_with_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    harness
}

#[gpui_kit::test]
fn seek_cancel_releases_capture_on_escape_or_window_deactivation(cx: &mut TestAppContext) {
    let harness = animation(cx);
    let mut visual = VisualTestContext::from_window(harness.window, cx);
    let (timeline, applied) = visual.update(|window, cx| {
        window.activate_window();
        let position = window.find("timeline-ruler").bounds().center();
        let timeline = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .clone();
        press(window, position, cx);
        slide(window, position - point(px(60.), px(0.)), false, cx);
        let first = harness.view.read(cx).editor.animation().unwrap().edit_time;
        slide(window, position + point(px(60.), px(0.)), false, cx);
        let applied = harness.view.read(cx).editor.animation().unwrap().edit_time;
        assert_ne!(applied, first);
        let binding = harness
            .view
            .read(cx)
            .editor
            .timeline_binding(timeline.read(cx).id)
            .unwrap();
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .active_timeline_scrub(binding)
                .is_some()
        );
        window.press("escape", cx);
        assert!(!timeline.read(cx).pointer_active());
        assert!(
            !harness
                .view
                .read(cx)
                .editor
                .active_timeline_scrub(binding)
                .is_some()
        );
        window.simulate_next_frame(cx);
        assert_eq!(
            harness.view.read(cx).editor.animation().unwrap().edit_time,
            applied
        );

        press(window, position, cx);
        slide(window, position + point(px(30.), px(0.)), false, cx);
        slide(window, position - point(px(30.), px(0.)), false, cx);
        let applied = harness.view.read(cx).editor.animation().unwrap().edit_time;
        (timeline, applied)
    });
    visual.deactivate_window();
    harness.view.read_with(cx, |view, cx| {
        assert!(!timeline.read(cx).pointer_active());
        assert!(!view.editor.editing_input_active());
        assert_eq!(view.editor.animation().unwrap().edit_time, applied);
    });
}

#[gpui_kit::test]
fn deferred_scrub_deactivation_is_idempotent_and_preserves_new_playback(cx: &mut TestAppContext) {
    for restart in [false, true] {
        let harness = animation(cx);
        let binding = cx
            .update_window(harness.window, |_, window, cx| {
                let position = window.find("timeline-ruler").bounds().center();
                press(window, position, cx);
                let timeline = harness
                    .view
                    .read(cx)
                    .dock
                    .as_ref()
                    .unwrap()
                    .timeline
                    .clone();
                harness.view.update(cx, |view, cx| {
                    let binding = view.editor.timeline_binding(timeline.read(cx).id).unwrap();
                    assert!(view.editor.active_timeline_scrub(binding).is_some());
                    timeline.update(cx, |timeline, cx| timeline.deactivate(window, cx));
                    timeline.update(cx, |timeline, cx| timeline.deactivate(window, cx));
                    if restart {
                        view.editor.toggle_animation().unwrap();
                    }
                    binding
                })
            })
            .unwrap();
        cx.run_until_parked();
        harness.view.read_with(cx, |view, _| {
            assert!(!view.editor.active_timeline_scrub(binding).is_some());
            assert_eq!(view.editor.animation().unwrap().playing, restart);
        });
    }
}

#[gpui_kit::test]
fn deferred_deactivation_preserves_a_newer_edit(cx: &mut TestAppContext) {
    let harness = animation(cx);
    let (document, replacement, key) = cx
        .update_window(harness.window, |_, window, cx| {
            let timeline = harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .timeline
                .clone();
            let projection = harness.view.read(cx).editor.timeline_projection().unwrap();
            let key = projection.tracks.values().next().unwrap().keys[0]
                .reference
                .clone();
            let time = projection.key(&key).unwrap().time;
            let origin = timeline.read(cx).key_position(&key).unwrap() + point(px(2.), px(0.));
            press(window, origin, cx);
            slide(window, origin + point(px(40.), px(0.)), false, cx);

            // Dock callbacks run while the owner is borrowed. A replacement
            // edit can arrive before their deferred cancellation is delivered.
            harness.view.update(cx, |view, cx| {
                let original = view.editor.timeline_edit().unwrap().identity;
                timeline.update(cx, |timeline, cx| timeline.deactivate(window, cx));
                view.editor.cancel_timeline_edit();
                let document = view.editor.active_id().unwrap();
                let replacement = view
                    .editor
                    .begin_timeline_edit(document, "Replacement")
                    .unwrap();
                assert_ne!(original.edit, replacement.edit);
                view.editor
                    .update_timeline_edit(
                        document,
                        replacement,
                        TimelineCommand::SetKey {
                            key: key.clone(),
                            time,
                            value: 0.75,
                        },
                    )
                    .unwrap();
                (document, replacement, key)
            })
        })
        .unwrap();
    cx.run_until_parked();
    harness.view.update(cx, |view, cx| {
        assert_eq!(
            view.editor.timeline_edit().unwrap().identity.edit,
            replacement.edit
        );
        assert_eq!(
            view.editor
                .timeline_projection()
                .unwrap()
                .key(&key)
                .unwrap()
                .value,
            0.75
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        assert!(
            !view
                .dock
                .as_ref()
                .unwrap()
                .timeline
                .read(cx)
                .pointer_active()
        );
        view.editor
            .finish_timeline_edit(document, replacement)
            .unwrap();
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
        assert_eq!(
            view.editor
                .timeline_projection()
                .unwrap()
                .key(&key)
                .unwrap()
                .value,
            0.75
        );
    });
}

#[gpui_kit::test]
fn motion_property_scrubs_use_unit_steps_and_commit_once(cx: &mut TestAppContext) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    for (field, expected) in [
        ("duration", 2.01_f32),
        ("fps", 61.),
        ("fade_in", 0.1),
        ("fade_out", 0.1),
    ] {
        let end = cx
            .update_window(harness.window, |_, window, cx| {
                window.render_frame(cx);
                let origin = window
                    .find(format!("property-input-{field}"))
                    .bounds()
                    .center();
                let end = origin + point(px(8.), px(0.));
                press(window, origin, cx);
                slide(window, end, false, cx);
                end
            })
            .unwrap();
        harness.view.read_with(cx, |view, _| {
            let target = crate::properties::target(&view.editor).unwrap();
            let form = &view.authoring.property_forms.entries[&target];
            let spec = target
                .definition(&view.editor)
                .fields
                .into_iter()
                .find(|spec| spec.binding.key.name() == field)
                .unwrap();
            let actual = form.fields[&spec.binding.key]
                .parsed
                .as_ref()
                .unwrap()
                .number()
                .unwrap() as f32;
            assert!((actual - expected).abs() < 0.00001, "{field}: {actual}");
            assert_eq!(view.editor.document().unwrap().history_lengths().0, 0);
        });
        cx.update_window(harness.window, |_, window, cx| {
            release(window, end, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            assert!(harness.view.read(cx).editor.timeline_edit().is_none());
            assert_eq!(
                harness
                    .view
                    .read(cx)
                    .editor
                    .document()
                    .unwrap()
                    .history_lengths(),
                (1, 0)
            );
            harness
                .view
                .update(cx, |view, cx| view.run_command(CommandId::Undo, window, cx));
            window.render_frame(cx);
            let p = harness.view.read(cx).editor.timeline_projection().unwrap();
            assert_eq!(p.duration, 2.);
            assert_eq!(p.fps, 60.);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn selected_keys_never_expose_edit_head_value_controls(cx: &mut TestAppContext) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        let projection = harness.view.read(cx).editor.timeline_projection().unwrap();
        let row = projection
            .rows
            .iter()
            .find(|r| r.track_id.is_some())
            .unwrap();
        for key in &row.keys {
            harness.view.update(cx, |view, cx| {
                let d = view.editor.active_id().unwrap();
                view.editor
                    .update_timeline_view(d, |s| {
                        s.channels.clear();
                        s.keys.clear();
                        s.channels.insert(row.id.clone());
                        s.keys.insert(key.clone());
                    })
                    .unwrap();
                view.redraw(cx);
            });
            window.render_frame(cx);
            let inspector = window.within("properties-panel");
            assert!(
                inspector
                    .try_find("property-input-selection_value")
                    .is_some()
            );
            assert!(
                inspector
                    .try_find(format!("timeline-number-RowValue({:?})", row.id))
                    .is_none()
            );
        }
        harness.view.update(cx, |view, cx| {
            let d = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(d, |s| s.keys.clear())
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert!(
            window
                .within("properties-panel")
                .try_find("property-input-selection_value")
                .is_some()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn multi_track_shortcut_paste_ignores_single_channel_target(cx: &mut TestAppContext) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let d = view.editor.active_id().unwrap();
            view.editor
                .execute_timeline(
                    d,
                    TimelineCommand::WriteValue {
                        channel: TimelineChannelId::Model("Opacity".into()),
                        track_id: None,
                        selected_key: None,
                        value: 1.,
                    },
                )
                .unwrap();
            let p = view.editor.timeline_projection().unwrap();
            let keys: Vec<_> = p
                .tracks
                .values()
                .map(|t| t.keys[0].reference.clone())
                .collect();
            assert_eq!(keys.len(), 2);
            view.editor.reveal_timeline_keys(d, &keys).unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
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
        window.press("secondary-c", cx);
        assert!(
            !harness
                .view
                .read(cx)
                .editor
                .timeline_clipboard_can_retarget()
        );
        harness.view.update(cx, |view, cx| {
            let d = view.editor.active_id().unwrap();
            let p = view.editor.timeline_projection().unwrap();
            let row = p
                .rows
                .iter()
                .find(|r| r.track_id.is_some())
                .unwrap()
                .id
                .clone();
            view.editor
                .update_timeline_view(d, |s| {
                    s.keys.clear();
                    s.channels.clear();
                    s.channels.insert(row);
                })
                .unwrap();
            view.editor.seek_timeline(d, 0.5).unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.press("secondary-v", cx);
        let view = harness.view.read(cx);
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        let p = view.editor.timeline_projection().unwrap();
        assert!(
            p.tracks
                .values()
                .all(|t| t.keys.iter().any(|k| k.time == 0.5))
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (2, 0));
        harness
            .view
            .update(cx, |view, cx| view.run_command(CommandId::Undo, window, cx));
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .timeline_projection()
                .unwrap()
                .tracks
                .values()
                .all(|t| t.keys.iter().all(|k| k.time != 0.5))
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn side_dock_keeps_graph_and_tools_accessible(cx: &mut TestAppContext) {
    use gpui_kit::component::dock::{DockPlacement, InsertTarget, PanelId};
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        let dock = harness.view.read(cx).dock.as_ref().unwrap();
        let panel = PanelId::from(dock.timeline.entity_id());
        let info = PanelId::from(dock.properties.entity_id());
        let area = dock.area.clone();
        let node = area
            .read(cx)
            .layout(DockPlacement::Center)
            .unwrap()
            .find_panel_node(info)
            .unwrap();
        area.update(cx, |area, cx| {
            area.move_panel(
                panel,
                InsertTarget::Tabs {
                    node,
                    ix: None,
                    activate: true,
                },
                window,
                cx,
            )
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("timeline-graph").bounds().size.width >= px(150.));
        assert!(window.find("timeline-graph").bounds().size.height >= px(50.));
        assert!(
            window
                .within("canvas-zoom-toolbar")
                .find("animation-preview-effects")
                .visible()
        );
        assert!(window.try_find("animation-preview-mode").is_none());
        assert!(window.find("timeline-more").visible());
        assert!(window.try_find("timeline-inspector").is_none());
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let key = harness
            .view
            .read(cx)
            .editor
            .timeline_projection()
            .unwrap()
            .tracks
            .values()
            .next()
            .unwrap()
            .keys[0]
            .reference
            .clone();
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
        press(window, origin, cx);
        slide(window, origin + point(px(12.), px(0.)), false, cx);
        assert!(harness.view.read(cx).editor.timeline_edit().is_some());
        release(window, origin + point(px(12.), px(0.)), cx);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (1, 0)
        );
        harness
            .view
            .update(cx, |view, cx| view.run_command(CommandId::Undo, window, cx));
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(document, |state| {
                    state.mode = zipzi_editor_core::TimelineDisplayMode::Curves;
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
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
        press(window, origin, cx);
        slide(window, origin - point(px(0.), px(8.)), false, cx);
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .timeline_edit()
                .unwrap()
                .candidate
                .tracks[0]
                .initial
                .value
                > 0.
        );
        release(window, origin - point(px(0.), px(8.)), cx);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (1, 0)
        );
        harness
            .view
            .update(cx, |view, cx| view.run_command(CommandId::Undo, window, cx));
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        let dock = harness.view.read(cx).dock.as_ref().unwrap();
        let area = dock.area.clone();
        let properties = PanelId::from(dock.properties.entity_id());
        area.update(cx, |area, cx| area.select_panel(properties, window, cx));
        window.render_frame(cx);
        assert!(window.find("property-input-duration").visible());
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let panel = gpui_kit::component::dock::PanelId::from(
            harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .timeline
                .entity_id(),
        );
        let area = harness.view.read(cx).dock.as_ref().unwrap().area.clone();
        area.update(cx, |area, cx| area.select_panel(panel, window, cx));
        window.render_frame(cx);
        assert!(window.try_find("timeline-inspector").is_none());
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (0, 1)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn keyboard_navigation_reveals_hidden_keys_and_preserves_zoom(cx: &mut TestAppContext) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let d = view.editor.active_id().unwrap();
            view.editor
                .update_timeline_view(d, |s| {
                    s.time_range = (0., 0.1);
                    s.search = "no matching channel".into();
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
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
        window.press("secondary-right", cx);
        let view = harness.view.read(cx);
        assert_eq!(view.editor.animation().unwrap().edit_time, 2.);
        let s = view.editor.timeline_view().unwrap();
        assert!(s.search.is_empty());
        assert_eq!(s.keys.len(), 1);
        assert!(s.time_range.0 < 2. && s.time_range.1 > 2.);
        assert!((s.time_range.1 - s.time_range.0 - 0.1).abs() < 1e-9);
        harness.view.update(cx, |view, cx| {
            let d = view.editor.active_id().unwrap();
            view.editor.seek_timeline(d, 0.5).unwrap();
            view.editor
                .update_timeline_view(d, |s| s.time_range = (0., 0.1))
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.press("right", cx);
        let view = harness.view.read(cx);
        let time = f64::from(view.editor.animation().unwrap().edit_time);
        let range = view.editor.timeline_view().unwrap().time_range;
        assert!(range.0 < time && range.1 > time);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    })
    .unwrap();
}

#[gpui_kit::test]
fn shared_header_preserves_control_focus_without_an_implicit_timeline_target(
    cx: &mut TestAppContext,
) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.blur(cx);
        let mut visited = Vec::new();
        let found = loop {
            window.focus_next(cx);
            window.render_frame(cx);
            if window.find("animation-preview-loop").focused() == Some(true) {
                break true;
            }
            let focus = window.focused(cx);
            if visited.contains(&focus) {
                break false;
            }
            visited.push(focus);
        };
        assert!(
            found,
            "transport remains reachable by keyboard in the shared header"
        );
        window.hover("animation-preview-loop", cx);
        let before = harness.view.read(cx).editor.animation().unwrap().edit_time;
        window.press("right", cx);
        let after = harness.view.read(cx).editor.animation().unwrap().edit_time;
        assert_eq!(after, before);
        assert_eq!(window.find("animation-preview-loop").focused(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn deferred_deactivation_preserves_a_new_scrub_in_the_same_panel(cx: &mut TestAppContext) {
    let harness = animation(cx);
    let replacement = cx
        .update_window(harness.window, |_, window, cx| {
            let position = window.find("timeline-ruler").bounds().center();
            press(window, position, cx);
            let timeline = harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .timeline
                .clone();
            harness.view.update(cx, |view, cx| {
                let binding = view.editor.timeline_binding(timeline.read(cx).id).unwrap();
                timeline.update(cx, |timeline, cx| timeline.deactivate(window, cx));
                let token = view.editor.begin_timeline_scrub(binding, 0.5).unwrap();
                (token, view.editor.animation().unwrap().time)
            })
        })
        .unwrap();
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.timeline_scrub_valid(replacement.0));
        assert_eq!(view.editor.animation().unwrap().time, replacement.1);
    });
}

#[gpui_kit::test]
fn blocking_ui_releases_stale_capture_without_invalidating_its_dialog_context(
    cx: &mut TestAppContext,
) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        let position = window.find("timeline-ruler").bounds().center();
        press(window, position, cx);
        let timeline = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .clone();
        harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .end_editing(document, zipzi_editor_core::EditingLifecycle::BlockingUi)
                .unwrap();
            let dialog = view.editor.editing_context_token().unwrap();
            assert!(timeline.read(cx).pointer_active());
            assert!(!view.suspend_input(
                zipzi_editor_core::EditingLifecycle::BlockingUi,
                window,
                cx
            ));
            assert!(!timeline.read(cx).pointer_active());
            assert!(view.editor.editing_context_token_valid(dialog));
            assert!(!view.suspend_input(
                zipzi_editor_core::EditingLifecycle::BlockingUi,
                window,
                cx
            ));
            assert!(view.editor.editing_context_token_valid(dialog));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn blocking_ui_ends_domain_scrub_without_a_local_pointer_owner(cx: &mut TestAppContext) {
    let harness = animation(cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let panel = view.dock.as_ref().unwrap().timeline.read(cx).id;
            let binding = view.editor.timeline_binding(panel).unwrap();
            let scrub = view.editor.begin_timeline_scrub(binding, 0.5).unwrap();
            assert!(view.suspend_input(
                zipzi_editor_core::EditingLifecycle::BlockingUi,
                window,
                cx
            ));
            assert!(!view.editor.timeline_scrub_valid(scrub));
            assert!(!view.editor.editing_active());
        });
    })
    .unwrap();
}
