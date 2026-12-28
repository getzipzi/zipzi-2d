use super::{document_fixture, setup_with_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, point, px};
use zipzi_core::function::PropertyKey as StateProperty;

fn show_keyforms(harness: &super::Harness, cx: &mut TestAppContext) {
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.show_panel(zipzi_editor_core::PanelKind::Keyforms, window, cx)
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn parameter_legend_opens_and_dismisses_without_editing(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;

    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameters = document.parameters();
    let history = document.history_lengths();
    let selected = document.context().selections.clone();
    let harness = setup_with_document(cx, document, assets);
    let button = "parameter-legend-button";
    let content = "parameter-legend-content";
    let toolbar = "parameters-panel-toolbar";

    harness.in_window(cx, |window, cx| {
        let trigger = window.find(button);
        assert_eq!(trigger.label(), Some("Slider legend"));
        let trigger_bounds = trigger.bounds();
        let toolbar_bounds = window.find(toolbar).bounds();
        assert!((trigger_bounds.right() - toolbar_bounds.right()).abs() <= px(1.));
        let focus = window.find("parameters-current").bounds();
        assert!(focus.right() < trigger_bounds.left());
        assert_eq!(focus.center().y, trigger_bounds.center().y);
        assert!(window.try_find(content).is_none());

        window.click(button, cx);
        let legend = window.find(content);
        assert!(legend.visible());
        assert!(window.find("parameter-legend-cursor-ring").visible());
        let legend_bounds = legend.bounds();
        assert!(
            legend_bounds.bottom() <= trigger_bounds.top()
                || trigger_bounds.bottom() <= legend_bounds.top(),
            "legend {legend_bounds:?} overlaps trigger {trigger_bounds:?}",
        );
        assert!(!window.has_active_dialog(cx));
        window.click(button, cx);
        assert!(window.try_find(content).is_none());

        window.click(button, cx);
        window.press("escape", cx);
        assert!(window.try_find(content).is_none());

        window.click(button, cx);
        let outside = point(trigger_bounds.left() - px(3.), trigger_bounds.center().y);
        window.click_at(toolbar, outside - toolbar_bounds.origin, cx);
        assert!(window.try_find(content).is_none());
    });

    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.parameters(), parameters);
        assert_eq!(document.history_lengths(), history);
        assert_eq!(document.context().selections, selected);
    });
}

#[gpui_kit::test]
fn parameter_legend_fits_directly_in_a_220_pixel_header(cx: &mut TestAppContext) {
    use gpui_kit::component::dock::{DockLayout, panel_handle};

    let harness = super::setup(cx);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let layout = DockLayout::h_split()
                .child(
                    DockLayout::tabs().panel_view(panel_handle(dock.parameters.clone()), cx),
                    Some(px(220.)),
                )
                .child(
                    DockLayout::tabs().panel_view(dock.viewport_panel(), cx),
                    None,
                );
            dock.area
                .clone()
                .update(cx, |area, cx| area.set_center(layout, window, cx));
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        assert!(window.try_find("panel-header-tools").is_none());
        assert!(window.find("parameter-legend-button").visible());
        window.click("parameter-legend-button", cx);
        assert!(window.find("parameter-legend-content").visible());
        window.press("escape", cx);
        assert!(window.try_find("parameter-legend-content").is_none());
        assert!(window.find("parameter-legend-button").visible());
    });
}

#[gpui_kit::test]
fn animation_parameter_legend_and_model_keys_share_the_motion_slider(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release};
    use zipzi_editor_core::{PanelKind, TimelineChannelId};

    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let channel = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: parameter.clone(),
    });
    let harness = setup_with_document(cx, document, assets);

    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        let history = harness.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor.create_timeline_motion(document).unwrap();
            view.editor.seek_timeline(document, 0.5).unwrap();
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Parameters, None, window, cx);
            view.redraw(cx);
            view.editor.document().unwrap().history_lengths()
        });
        window.render_frame(cx);

        window.click("parameter-legend-button", cx);
        assert!(window.find("parameter-legend-motion-keys").visible());
        assert!(window.find("parameter-legend-cursor-ring").visible());
        window.press("escape", cx);
        assert!(window.try_find("parameter-legend-content").is_none());

        assert!(window.try_find("parameter-add-keyform").is_none());
        for tool in ["parameters-reset-defaults"] {
            assert_eq!(window.find(tool).disabled(), Some(true));
            window.click(tool, cx);
        }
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
        let model_key = format!("parameter-key-{parameter}-1");
        assert!(
            window
                .find(format!("parameter-key-{parameter}-0"))
                .visible()
        );
        let position = window.find(model_key.clone()).bounds().center() - point(px(1.), px(0.));
        press(window, position, cx);
        let editor = &harness.view.read(cx).editor;
        assert!(editor.timeline_edit().is_some());
        assert_eq!(editor.motion_field_value(&channel).unwrap(), 1.);
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        window.press("escape", cx);
        release(window, position, cx);
        window.render_frame(cx);
        let editor = &harness.view.read(cx).editor;
        assert!(editor.timeline_edit().is_none());
        assert_eq!(editor.motion_field_key_at_head(&channel), None);
        assert_eq!(editor.document().unwrap().history_lengths(), history);

        window.click(format!("parameter-motion-key-{parameter}"), cx);
        window.render_frame(cx);
        let editor = &harness.view.read(cx).editor;
        assert_eq!(editor.motion_field_key_at_head(&channel), Some(true));
        assert!(window.find(model_key).visible());
    });
}

#[gpui_kit::test]
fn animation_parameter_click_locates_keyed_and_unkeyed_channels(cx: &mut TestAppContext) {
    use zipzi_editor_core::{PanelKind, TimelineChannelId, TimelineRowId};

    let (document, assets) = document_fixture::sample_document_with_parameters(2).unwrap();
    let parameters = document.parameters();
    let keyed = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: parameters[0].id.clone(),
    });
    let unkeyed = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: parameters[1].id.clone(),
    });
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        let history = harness.view.update(cx, |view, cx| {
            let editor = &mut view.editor;
            let document = editor.active_id().unwrap();
            editor.create_timeline_motion(document).unwrap();
            editor.seek_timeline(document, 0.5).unwrap();
            let command = editor.toggle_motion_key(&keyed, None).unwrap();
            editor.execute_timeline(document, command).unwrap();
            editor
                .update_timeline_view(document, |state| {
                    state.collapsed.insert(TimelineRowId::Parameters);
                    state.reveal_row = None;
                })
                .unwrap();
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Parameters, None, window, cx);
            view.redraw(cx);
            view.editor.document().unwrap().history_lengths()
        });
        window.render_frame(cx);
        let row_id = |channel| format!("timeline-row-{:?}", TimelineRowId::Channel(channel));
        assert!(window.try_find(row_id(keyed.clone())).is_none());
        window.click(format!("parameter-name-{}", parameters[0].id), cx);
        window.render_frame(cx);
        assert!(window.find(row_id(keyed)).visible());

        let temporary = row_id(unkeyed.clone());
        assert!(window.try_find(temporary.clone()).is_none());
        window.click(format!("parameter-name-{}", parameters[1].id), cx);
        window.render_frame(cx);
        assert!(window.find(temporary.clone()).visible());
        let editor = &harness.view.read(cx).editor;
        assert_eq!(
            editor.timeline_rows().unwrap()[0].id,
            TimelineRowId::Parameters
        );
        assert_eq!(editor.motion_field_key_at_head(&unkeyed), None);
        assert_eq!(editor.document().unwrap().history_lengths(), history);

        window.click(format!("parameter-motion-key-{}", parameters[1].id), cx);
        window.render_frame(cx);
        assert!(window.find(temporary).visible());
        let editor = &harness.view.read(cx).editor;
        assert_eq!(editor.motion_field_key_at_head(&unkeyed), Some(true));
        assert_eq!(editor.animation().unwrap().edit_time, 0.5);
        let projection = editor.timeline_projection().unwrap();
        let track = &projection.channel(&unkeyed).unwrap().tracks[0];
        assert!(
            editor
                .timeline_view()
                .unwrap()
                .keys
                .iter()
                .any(|key| &key.track_id == track)
        );
        assert_eq!(
            editor.document().unwrap().history_lengths().0,
            history.0 + 1
        );
    });
}

#[gpui_kit::test]
fn parameter_reset_defaults_includes_filtered_parameters(cx: &mut TestAppContext) {
    use gpui_kit::component::{WindowExt, input::AnyInputState};
    use zipzi_editor_core::ParameterDraft;

    let (mut document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let precise = document
        .create_parameter(ParameterDraft {
            runtime_id: "PreciseDefault".into(),
            default_value: 0.375,
            ..Default::default()
        })
        .unwrap();
    for parameter in document.parameters() {
        document
            .set_preview_parameter(&parameter.id, parameter.maximum)
            .unwrap();
    }
    let history = document.history_lengths();
    let modified = document.modified();
    let focus = document.context().parameter_focus.clone();
    let harness = setup_with_document(cx, document, assets);

    harness.in_window(cx, |window, cx| {
        window.click("parameters-filter-related", cx);
        window.render_frame(cx);
        assert!(
            window
                .try_find(format!("parameter-row-{precise}"))
                .is_none()
        );
        window.click("parameters-reset-defaults", cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        for parameter in document.parameters() {
            assert_eq!(parameter.value, parameter.default_value);
        }
        assert_eq!(document.history_lengths(), history);
        assert_eq!(document.modified(), modified);
        assert_eq!(document.context().parameter_focus, focus);
    });
    harness.in_window(cx, |window, cx| {
        window.click("parameters-filter-related", cx);
        window.click(format!("parameter-value-{precise}"), cx);
        let Some(AnyInputState::Input(input)) = window.focused_input(cx) else {
            panic!("numeric input not focused")
        };
        assert_eq!(input.read(cx).value().as_ref(), "0.375");
        window.blur(cx);
        window.click("parameters-reset-defaults", cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.history_lengths(), history);
        assert!(
            document
                .parameters()
                .iter()
                .all(|p| p.value == p.default_value)
        );
    });
}

#[gpui_kit::test]
fn parameter_reset_defaults_is_blocked_by_modal(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let parameter = document.parameters()[0].id.clone();
    document.set_preview_parameter(&parameter, 0.75).unwrap();
    let before = document.parameters();
    let harness = setup_with_document(cx, document, assets);
    harness.view.update(cx, |view, cx| {
        view.modal = true;
        cx.notify();
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("parameters-reset-defaults", cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters(), before);
    });
}

fn indirect_selection_document(
    bind_child: bool,
) -> (zipzi_editor_core::Document, tempfile::TempDir, String) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, ParameterDraft, ParameterKeyformAction};
    let (mut document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let parameter = document
        .create_parameter(ParameterDraft {
            name: "Ancestor driver".into(),
            runtime_id: "AncestorDriver".into(),
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
        .unwrap();
    for id in if bind_child {
        vec![501, 502]
    } else {
        vec![501]
    } {
        document
            .select_object(ObjectRef::new(
                ObjectKind::Deformer,
                uuid::Uuid::from_u128(id).to_string(),
            ))
            .unwrap();
        document
            .edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddEndpoints)
            .unwrap();
    }
    let index = document.object_index();
    let child = ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(502).to_string());
    let mesh = index
        .parameter(&parameter)
        .indirect
        .iter()
        .find(|path| path.target.kind == ObjectKind::Mesh && path.path.contains(&child))
        .unwrap()
        .target
        .clone();
    document.select_object(mesh).unwrap();
    document.focus_parameter(&parameter).unwrap();
    (document, assets, parameter)
}

#[gpui_kit::test]
fn parameter_indirect_button_selects_the_nearest_bound_ancestor(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, ParameterDraft};
    let (mut document, assets, parameter) = indirect_selection_document(true);
    let partner = document
        .create_parameter(ParameterDraft {
            name: "Linked driver".into(),
            runtime_id: "LinkedDriver".into(),
            ..Default::default()
        })
        .unwrap();
    document.toggle_parameter_link(&parameter).unwrap();
    document.focus_parameter(&parameter).unwrap();
    let history = document.history_lengths();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        assert!(
            window
                .find(format!("parameter-pad-top-{parameter}-{partner}"))
                .visible()
        );
        window.click(format!("parameter-indirect-{parameter}"), cx);
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        let nearest = ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(502).to_string());
        assert_eq!(document.context().selections, vec![nearest.clone()]);
        assert_eq!(
            document.context().inspected.as_ref(),
            Some(&nearest),
            "the name click must not overwrite object inspection"
        );
        assert_eq!(
            document.context().parameter_focus.as_ref(),
            Some(&ObjectRef::new(ObjectKind::Parameter, &parameter))
        );
        assert_eq!(document.history_lengths(), history);
    });
}

#[gpui_kit::test]
fn parameter_indirect_button_prefers_the_primary_selected_object(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut document, assets, parameter) = indirect_selection_document(true);
    let secondary = document.context().selection.clone().unwrap();
    let index = document.object_index();
    let primary = index
        .parameter(&parameter)
        .indirect
        .iter()
        .find(|path| path.target.kind == ObjectKind::Mesh && path.target != secondary)
        .unwrap()
        .target
        .clone();
    document.select_objects(vec![secondary, primary]).unwrap();
    document.focus_parameter(&parameter).unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-indirect-{parameter}"), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor.document().unwrap().context().selections,
            vec![ObjectRef::new(
                ObjectKind::Deformer,
                uuid::Uuid::from_u128(501).to_string()
            )]
        );
    });
}

#[gpui_kit::test]
fn parameter_indirect_button_skips_an_unbound_ancestor(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (document, assets, parameter) = indirect_selection_document(false);
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-indirect-{parameter}"), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor.document().unwrap().context().selections,
            vec![ObjectRef::new(
                ObjectKind::Deformer,
                uuid::Uuid::from_u128(501).to_string()
            )]
        );
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(format!("parameter-indirect-{parameter}"))
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn parameter_drag_tracks_outside_the_row_without_a_window_drag(cx: &mut TestAppContext) {
    use gpui_kit::{
        InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, px,
    };

    let (document, assets) = document_fixture::sample_document_with_parameters(2).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    let track = harness.in_window(cx, |window, _| {
        window
            .within(format!("parameter-row-{id}"))
            .find("slider-bar-container")
            .bounds()
    });
    let revision = harness
        .view
        .read_with(cx, |view, _| view.editor.tree_revision());
    harness.in_window(cx, |window, cx| {
        // Press the thumb at its default value. Pressing alone must not jump it.
        let position = point(track.left() + px(1.), track.center().y);
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        assert!(!cx.has_active_drag());
    });
    assert_eq!(
        harness
            .view
            .read_with(cx, |view, _| view.editor.tree_revision()),
        revision
    );

    // Move beyond both the row and the track; the value must clamp to max.
    let outside = point(track.right() + px(40.), track.bottom() + px(100.));
    harness.in_window(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: outside,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert!(!cx.has_active_drag());
    });
    harness.view.read_with(cx, |view, _| {
        let parameters = view.editor.document().unwrap().parameters();
        assert_eq!(parameters[0].value, 1.);
        assert_eq!(parameters[1].value, 0.);
    });
    let revision = harness
        .view
        .read_with(cx, |view, _| view.editor.tree_revision());
    harness.in_window(cx, |window, cx| {
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: outside,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
    });
    assert_eq!(
        harness
            .view
            .read_with(cx, |view, _| view.editor.tree_revision()),
        revision
    );

    // A move with a pressed button cannot resume a released slider.
    harness.in_window(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: point(track.left() - px(20.), track.center().y),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    });
    assert_eq!(
        harness
            .view
            .read_with(cx, |view, _| view.editor.tree_revision()),
        revision
    );
}

#[gpui_kit::test]
fn parameter_drag_is_cancelled_when_the_window_loses_focus(cx: &mut TestAppContext) {
    use gpui_kit::{
        InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, VisualTestContext, px,
    };
    let (document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    let mut visual = VisualTestContext::from_window(harness.window, cx);
    let track = visual.update(|window, cx| {
        window.activate_window();
        let track = window
            .within(format!("parameter-row-{id}"))
            .find("slider-bar-container")
            .bounds();
        let position = point(track.left() + track.size.width * 0.55, track.center().y);
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        track
    });
    let revision = harness
        .view
        .read_with(cx, |view, _| view.editor.tree_revision());
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.document().unwrap().parameters()[0].value > 0.4);
    });
    visual.deactivate_window();
    visual.update(|window, cx| {
        window.activate_window();
        window.dispatch_event(
            MouseMoveEvent {
                position: point(track.left() - px(20.), track.center().y),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    });
    assert_eq!(
        harness
            .view
            .read_with(cx, |view, _| view.editor.tree_revision()),
        revision
    );
}

#[gpui_kit::test]
fn parameter_track_and_pad_schedule_complete_targets_and_settle_release(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::px;

    for pad in [false, true] {
        let (mut document, assets) = document_fixture::sample_document_with_parameters(2).unwrap();
        let ids: Vec<_> = document.parameters().into_iter().map(|p| p.id).collect();
        if pad {
            document.toggle_parameter_link(&ids[0]).unwrap();
        }
        let history = document.history_lengths();
        let harness = setup_with_document(cx, document, assets);
        let panel = harness
            .view
            .read_with(cx, |view, _| view.dock.as_ref().unwrap().parameters.clone());
        let read = |cx: &gpui_kit::App| {
            let document = harness.document(cx);
            let values: Vec<_> = document.parameters().into_iter().map(|p| p.value).collect();
            (values, document.preview_revision())
        };
        let (right_top, left_bottom, release_position, before) =
            harness.in_window(cx, |window, cx| {
                window.render_frame(cx);
                let bounds = if pad {
                    window
                        .find(format!("parameter-pad-top-{}-{}", ids[0], ids[1]))
                        .bounds()
                } else {
                    window
                        .within(format!("parameter-row-{}", ids[0]))
                        .find("slider-bar-container")
                        .bounds()
                };
                let right_top = point(bounds.right() + px(10.), bounds.top() - px(10.));
                let left_bottom = point(bounds.left() - px(10.), bounds.bottom() + px(100.));
                let release_position = if pad {
                    point(left_bottom.x, right_top.y)
                } else {
                    left_bottom
                };
                let start = point(
                    bounds.left() + px(2.),
                    if pad {
                        bounds.bottom() + bounds.size.height - px(2.)
                    } else {
                        bounds.center().y
                    },
                );
                press(window, start, cx);
                assert!(panel.read(cx).benchmark_slider_dragging());
                let before = read(cx).1;
                slide(window, right_top, false, cx);
                assert_eq!(read(cx), (vec![1., if pad { 1. } else { 0. }], before + 1));
                slide(window, point(left_bottom.x, right_top.y), false, cx);
                slide(window, left_bottom, false, cx);
                assert_eq!(read(cx), (vec![1., if pad { 1. } else { 0. }], before + 1));
                // Exercise an owner notification while a newer target awaits its frame.
                harness.view.update(cx, |_, cx| cx.notify());
                (right_top, left_bottom, release_position, before)
            });
        harness.in_window(cx, |window, cx| {
            for id in &ids {
                assert_eq!(
                    panel.read(cx).parameter_display_in_test(id, cx),
                    (0., "0.0".into())
                );
            }
            window.simulate_next_frame(cx);
            assert_eq!(read(cx).0, vec![0., 0.]);
            assert_eq!(
                read(cx).1,
                before + 2,
                "one setter for the tail; Pad axes apply together"
            );
            slide(window, right_top, false, cx);
            let before_release = read(cx).1;
            slide(window, left_bottom, false, cx);
            release(window, release_position, cx);
            let final_state = read(cx);
            assert_eq!(final_state.0, vec![0., if pad { 1. } else { 0. }]);
            assert_eq!(final_state.1, before_release + 1);
            assert!(!panel.read(cx).benchmark_slider_dragging());
            window.simulate_next_frame(cx);
            assert_eq!(read(cx), final_state);
            assert_eq!(harness.document(cx).history_lengths(), history);
        });
    }
}

#[gpui_kit::test]
fn pending_parameter_target_cannot_write_after_cancel_or_another_edit(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::px;
    use zipzi_editor_core::EditorCommand;

    for boundary in ["escape", "blur", "undo", "modal", "draft", "publication"] {
        let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
        let id = document.parameters()[0].id.clone();
        let harness = setup_with_document(cx, document, assets);
        let panel = harness
            .view
            .read_with(cx, |view, _| view.dock.as_ref().unwrap().parameters.clone());
        harness.in_window(cx, |window, cx| {
            window.render_frame(cx);
            let track = window
                .within(format!("parameter-row-{id}"))
                .find("slider-bar-container")
                .bounds();
            let latest = track.center();
            press(window, point(track.left() + px(2.), track.center().y), cx);
            slide(
                window,
                point(track.right() + px(20.), track.center().y),
                false,
                cx,
            );
            slide(window, latest, false, cx);
            assert_eq!(harness.document(cx).parameters()[0].value, 1.);
            assert_eq!(panel.read(cx).parameter_display_in_test(&id, cx).0, 0.5);
            match boundary {
                "escape" => window.press("escape", cx),
                "blur" => window.blur(cx),
                "undo" => window.press("secondary-z", cx),
                "modal" => harness.view.update(cx, |view, cx| {
                    view.modal = true;
                    cx.notify();
                }),
                "draft" => harness.view.update(cx, |view, cx| {
                    // Starting a base edit requires leaving the read-only audition.
                    view.editor
                        .enter_setup(view.editor.active_id().unwrap())
                        .unwrap();
                    view.redraw(cx);
                    view.editor
                        .execute(EditorCommand::PreviewOpacity(0.5))
                        .unwrap();
                    assert!(view.editor.document().unwrap().has_pending_edit());
                }),
                "publication" => {
                    let document = harness.document(cx);
                    let runtime = document.runtime_host();
                    let session = document.runtime_session_id();
                    let mesh = document.layers()[0].id.clone();
                    let peer = runtime.write().register_client().unwrap();
                    document_fixture::publish_host(
                        &runtime,
                        peer,
                        session,
                        "Peer rename",
                        |edit| edit.rename(zipzi_sdk::NameTarget::Mesh(&mesh), "Published".into()),
                    )
                    .unwrap();
                }
                _ => unreachable!(),
            }
            window.simulate_next_frame(cx);
            release(window, latest, cx);
        });
        // Returning to Setup restores inputs through the document panel observer.
        cx.run_until_parked();
        harness.in_window(cx, |window, cx| {
            window.render_frame(cx);
            let document = harness.document(cx);
            let expected = if matches!(boundary, "escape" | "draft") {
                0.
            } else {
                1.
            };
            assert_eq!(document.parameters()[0].value, expected, "{boundary}");
            assert_eq!(document.has_pending_edit(), boundary == "draft");
            assert_eq!(
                panel.read(cx).parameter_display_in_test(&id, cx).0,
                expected,
                "{boundary}"
            );
            assert!(!panel.read(cx).benchmark_slider_dragging());
        });
    }
}

#[gpui_kit::test]
fn scheduled_parameter_evaluation_recovers_from_a_rejected_target(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::px;
    use uuid::Uuid;
    use zipzi_core::{
        BindingAxis, BindingAxisEditing, SceneBinding, Transform, Vec2, WarpTransform,
    };

    let (mut document, assets) = document_fixture::sample_document_with_parameters(0).unwrap();
    let id = document
        .create_parameter(zipzi_editor_core::ParameterDraft {
            runtime_id: "PreviewConstraint".into(),
            decimal_places: 2,
            minimum: 0.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
        .unwrap();
    let path = assets.path().join("preview-constraint.zipzi");
    let saved = document.save(&path).unwrap();
    let mut fixture = document_fixture::open_fixture(&saved.path).unwrap();
    let parent = Uuid::new_v4().to_string();
    let warp = Uuid::new_v4().to_string();
    let points = vec![
        Vec2::new(0., 0.),
        Vec2::new(1., 0.),
        Vec2::new(0., 1.),
        Vec2::new(1., 1.),
    ];
    let mut overflow = points.clone();
    // The authored coordinate is finite, but its parent transform doubles it.
    overflow[0].x = f32::MAX;
    document_fixture::publish_fixture(&mut fixture, "Preview constraint", |edit| {
        edit.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: parent.clone(),
                setup: zipzi_core::skeleton::BoneLocal {
                    scale_x: 2.,
                    scale_y: 2.,
                    ..Default::default()
                },
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
        )?;
        document_fixture::insert_transform(
            edit,
            Transform {
                id: warp.clone(),
                parent_id: zipzi_core::SpaceParentId::bone(parent.clone()),
                warp: WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: true,
                    points: points.clone(),
                    bezier: None,
                },
                ..Default::default()
            },
        )?;
        edit.create_scene_binding(SceneBinding {
            id: Uuid::new_v4().to_string(),
            axes: vec![BindingAxis::new(id.clone(), vec![0., 1.])],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                warp.clone(),
                1,
                1,
                [(0., points), (1., overflow)]
                    .into_iter()
                    .map(|(_, positions)| {
                        (
                            zipzi_core::WarpShape {
                                positions,
                                bezier: None,
                            },
                            Default::default(),
                        )
                    }),
            )),
        })
    })
    .unwrap();
    let saved = document_fixture::save_fixture(&mut fixture, &path).unwrap();
    let harness = super::setup_character_document(
        cx,
        zipzi_editor_core::Document::open(&saved.path).unwrap(),
        assets,
    );
    let panel = harness
        .view
        .read_with(cx, |view, _| view.dock.as_ref().unwrap().parameters.clone());
    harness.in_window(cx, |window, cx| {
        let track = window
            .within(format!("parameter-row-{id}"))
            .find("slider-bar-container")
            .bounds();
        let good = point(track.left() - px(10.), track.center().y);
        let good_changed = point(track.left() + track.size.width * 0.25, track.center().y);
        let bad = point(track.right() + px(10.), track.center().y);
        press(window, point(track.left(), track.center().y), cx);
        slide(window, good, false, cx);
        slide(window, good_changed, false, cx);
        assert_eq!(
            harness.document(cx).parameters()[0].value,
            0.25,
            "an unchanged move must leave the first setter immediate"
        );
        slide(window, bad, false, cx);
        slide(window, good, false, cx);
        window.simulate_next_frame(cx);
        assert!(
            harness.view.read(cx).feedback.error.is_none(),
            "superseded targets are skipped"
        );

        slide(window, good_changed, false, cx);
        slide(window, bad, false, cx);
        assert_eq!(panel.read(cx).parameter_display_in_test(&id, cx).0, 1.);
        window.simulate_next_frame(cx);
        let view = harness.view.read(cx);
        assert!(
            view.feedback
                .error
                .as_ref()
                .is_some_and(|error| error.contains("NON_FINITE"))
        );
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.25);
        assert_eq!(panel.read(cx).parameter_display_in_test(&id, cx).0, 0.25);
        slide(window, good_changed, false, cx);
        release(window, good_changed, cx);
        assert!(harness.view.read(cx).feedback.error.is_none());
    });
}

#[gpui_kit::test]
fn parameter_slider_and_input_update_the_live_preview(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters().remove(0);
    let id = parameter.id.clone();
    let harness = setup_with_document(cx, document, assets);

    let revision = harness
        .view
        .read_with(cx, |view, _| view.editor.tree_revision().unwrap());

    harness.in_window(cx, |window, cx| {
        let mut row = window.within(format!("parameter-row-{id}"));
        let track = row.find("slider-bar-container").bounds();
        row.click_at(
            "slider-bar-container",
            point(track.size.width * 0.55, track.size.height / 2.),
            cx,
        );
    });

    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor.tree_revision(),
            Some(revision),
            "mouse-up must not evaluate the same parameter value again"
        );
        let value = view.editor.document().unwrap().parameters()[0].value;
        assert!((0.4..0.7).contains(&value), "parameter value = {value}");
    });

    // Clicking the same quantized slider step is also a no-op for the model.
    harness.in_window(cx, |window, cx| {
        let mut row = window.within(format!("parameter-row-{id}"));
        let track = row.find("slider-bar-container").bounds();
        row.click_at(
            "slider-bar-container",
            point(track.size.width * 0.55, track.size.height / 2.),
            cx,
        );
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.tree_revision(), Some(revision));
    });

    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-value-{id}"), cx);
        window.press("cmd-a", cx);
        window.input("0", cx);
    });
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
    });

    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor.document().unwrap().parameters()[0].value,
            parameter.default_value
        );
    });
}

#[gpui_kit::test]
fn parameter_slider_remains_editable_after_scrolling_cached_rows(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, px};
    use uuid::Uuid;
    use zipzi_core::{Canvas, Parameter, Vec2};
    use zipzi_editor_core::Document;

    let assets = tempfile::tempdir().unwrap();
    let mut session = crate::test_fixture::fixture_session(
        &Uuid::new_v4().to_string(),
        Canvas::new(256., 256., Vec2::new(0., 0.), 1.),
    )
    .unwrap();
    let ids: Vec<_> = (0..128).map(|_| Uuid::new_v4().to_string()).collect();
    crate::test_fixture::publish_fixture(&mut session, "Parameters", |edit| {
        for (index, id) in ids.iter().enumerate() {
            edit.create_parameter(Parameter {
                id: id.clone(),
                name: format!("Pose {index}"),
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                ..Default::default()
            })?;
        }
        Ok(())
    })
    .unwrap();
    let receipt =
        crate::test_fixture::save_fixture(&mut session, &assets.path().join("parameters.zipzi"))
            .unwrap();
    let harness = setup_with_document(cx, Document::open(&receipt.path).unwrap(), assets);
    let last = ids.last().unwrap();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let controls = || {
            harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .parameters
                .read(cx)
                .active_controls_in_test()
        };
        let rows = ids
            .iter()
            .filter(|id| window.try_find(format!("parameter-row-{id}")).is_some())
            .count();
        assert!(rows > 0);
        assert!((rows..=rows + 3).contains(&controls()));
        assert!(window.try_find(format!("parameter-value-{last}")).is_none());
        window.scroll(
            "parameters-panel",
            ScrollDelta::Pixels(point(px(0.), px(-10000.))),
            cx,
        );
        let mut row = window.within(format!("parameter-row-{last}"));
        let track = row.find("slider-bar-container").bounds();
        row.click_at(
            "slider-bar-container",
            point(track.size.width * 0.75, track.size.height / 2.),
            cx,
        );
    });
    harness.view.read_with(cx, |view, _| {
        let parameters = view.editor.document().unwrap().parameters();
        assert!(parameters.last().unwrap().value > 0.5);
        assert!(parameters[..127].iter().all(|p| p.value == 0.));
    });
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-value-{last}"), cx);
        window.press("cmd-a", cx);
        window.input("0", cx);
    });
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        window.scroll(
            "parameters-panel",
            ScrollDelta::Pixels(point(px(0.), px(10000.))),
            cx,
        );
        let mut row = window.within(format!("parameter-row-{}", ids[0]));
        let track = row.find("slider-bar-container").bounds();
        row.click_at(
            "slider-bar-container",
            point(track.size.width * 0.55, track.size.height / 2.),
            cx,
        );
    });
    harness.view.read_with(cx, |view, _| {
        let parameters = view.editor.document().unwrap().parameters();
        assert!(parameters[0].value > 0.4);
        assert!(parameters[1..].iter().all(|p| p.value == 0.));
    });
}

#[gpui_kit::test]
fn unrelated_parameters_never_create_a_shared_keyform_grid(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parameters(2).unwrap();
    let first_id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-name-{first_id}"), cx);
        assert!(
            window
                .try_find(format!("parameter-link-{first_id}"))
                .is_none()
        );
        assert!(window.try_find("binding-keyform-pad").is_none());
    });
    harness.view.read_with(cx, |view, _| {
        let d = view.editor.document().unwrap();
        assert_eq!(d.context().parameter_focus.as_ref().unwrap().id, first_id);
        assert!(d.context().active_binding.is_none());
        assert!(d.parameters().iter().all(|p| p.value == 0.));
    });
}

#[gpui_kit::test]
fn parameter_blur_applies_exact_values_and_invalid_drafts_restore_display(cx: &mut TestAppContext) {
    use gpui_kit::component::{WindowExt, input::AnyInputState};
    let (document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let id = document.parameters()[0].id.clone();
    let label = document.parameters()[0].name.clone();
    let harness = setup_with_document(cx, document, assets);

    harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.click(format!("parameter-value-{id}"), cx);
        window.press("cmd-a", cx);
        window.input("0.375", cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.375);
    });

    // An unedited value must not overwrite the exact preview on blur.
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window
                .within(format!("parameter-value-{id}"))
                .find_by_label(&label)
                .value(),
            Some("0.3")
        );
        window.click(format!("parameter-value-{id}"), cx);
        let Some(AnyInputState::Input(input)) = window.focused_input(cx) else {
            panic!("numeric input not focused")
        };
        assert_eq!(input.read(cx).value().as_ref(), "0.375");
        window.blur(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.375);
    });

    for (index, draft) in ["1.25", "-0.25", "NaN", "inf", "-inf", "bad", ""]
        .into_iter()
        .enumerate()
    {
        harness.in_window(cx, |window, cx| {
            window.click(format!("parameter-value-{id}"), cx);
            window.press("cmd-a", cx);
            window.press("backspace", cx);
            if !draft.is_empty() {
                window.input(draft, cx);
            }
        });
        cx.run_until_parked();
        harness.in_window(cx, |window, cx| {
            if index % 2 == 0 {
                window.press("enter", cx);
            } else {
                window.blur(cx);
                window.render_frame(cx);
            }
        });
        cx.run_until_parked();
        harness.in_window(cx, |window, cx| {
            window.click(format!("parameter-value-{id}"), cx);
            let Some(AnyInputState::Input(input)) = window.focused_input(cx) else {
                panic!("numeric input not focused")
            };
            assert_eq!(input.read(cx).value().as_ref(), "0.375", "draft = {draft}");
        });
        cx.run_until_parked();
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.375);
            assert!(!view.editor.document().unwrap().modified());
        });
    }
}

#[gpui_kit::test]
fn key_click_keeps_numeric_input_synchronized(cx: &mut TestAppContext) {
    use gpui_kit::component::{WindowExt, input::AnyInputState};
    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    for (key, expected) in [(1, "1.0"), (0, "0.0")] {
        harness.in_window(cx, |window, cx| {
            window.click(format!("parameter-key-{id}-{key}"), cx);
            window.click(format!("parameter-value-{id}"), cx);
            let Some(AnyInputState::Input(input)) = window.focused_input(cx) else {
                panic!("numeric input not focused")
            };
            assert_eq!(input.read(cx).value().as_ref(), expected);
            window.press("enter", cx);
        });
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.document().unwrap().parameters()[0].value,
                key as f32
            );
        });
    }
}

#[gpui_kit::test]
fn parameter_escape_discards_draft_before_blur(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-value-{id}"), cx);
        window.press("cmd-a", cx);
        window.input("0.75", cx);
        window.press("escape", cx);
        window.blur(cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.);
    });
}

#[gpui_kit::test]
fn active_binding_survives_document_switch_without_changing_other_document(
    cx: &mut TestAppContext,
) {
    let (mut document, assets) =
        document_fixture::sample_document_with_nonuniform_parameter_keys().unwrap();
    let binding = document.object_index().bindings[0].reference.clone();
    document.open_binding(binding.clone()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    show_keyforms(&harness, cx);
    let original = harness
        .view
        .read_with(cx, |v, _| v.editor.active_id().unwrap());
    harness.in_window(cx, |window, cx| {
        assert!(window.try_find("binding-keyform-pad").is_some());
        harness.view.update(cx, |v, cx| {
            v.editor.new_document().unwrap();
            cx.notify();
        });
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("binding-keyform-pad").is_none());
        harness.view.update(cx, |v, cx| {
            assert!(
                v.editor
                    .document()
                    .unwrap()
                    .context()
                    .active_binding
                    .is_none()
            );
            v.editor.activate(original).unwrap();
            cx.notify();
        });
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("binding-keyform-pad").is_some());
    });
    harness.view.read_with(cx, |v, _| {
        assert_eq!(
            v.editor.document().unwrap().context().active_binding,
            Some(binding)
        )
    });
}

#[gpui_kit::test]
fn binding_key_click_preserves_authored_precision_and_evaluates_once(cx: &mut TestAppContext) {
    let (mut document, assets) =
        document_fixture::sample_document_with_nonuniform_parameter_keys().unwrap();
    let binding = document.object_index().bindings[0].reference.clone();
    document.open_binding(binding).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    show_keyforms(&harness, cx);
    let revision = harness.view.read_with(cx, |v, _| v.editor.tree_revision());
    harness.in_window(cx, |window, cx| {
        window.click("keyform-4", cx);
    });
    harness.view.read_with(cx, |v, _| {
        assert!(
            v.editor
                .document()
                .unwrap()
                .parameters()
                .iter()
                .all(|p| p.value == 0.375)
        );
        assert_eq!(v.editor.tree_revision(), revision);
        assert!(!v.editor.document().unwrap().modified());
    });
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-value-{id}"), cx);
        window.press("enter", cx);
        window.click("keyform-4", cx);
    });
    harness.view.read_with(cx, |v, _| {
        assert!(
            v.editor
                .document()
                .unwrap()
                .parameters()
                .iter()
                .all(|p| p.value == 0.375)
        );
        assert_eq!(v.editor.tree_revision(), revision);
    });
}

#[gpui_kit::test]
fn parameter_enter_applies_drafts_and_preserves_unedited_precision(cx: &mut TestAppContext) {
    use gpui_kit::component::{WindowExt, input::AnyInputState};
    let (document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        assert!(window.try_find(format!("parameter-reset-{id}")).is_none());
        assert!(window.try_find(format!("parameter-apply-{id}")).is_none());
        window.click(format!("parameter-value-{id}"), cx);
        window.press("secondary-a", cx);
        window.input("0.625", cx);
    });
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
        let Some(AnyInputState::Input(input)) = window.focused_input(cx) else {
            panic!("numeric input not focused")
        };
        assert_eq!(input.read(cx).value().as_ref(), "0.625");
        window.press("enter", cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.625)
    });
    // Explicitly typing the same text as the truncated display still applies it.
    harness.in_window(cx, |window, cx| {
        window.press("secondary-a", cx);
        window.input("0.6", cx);
    });
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.6)
    });
}

#[gpui_kit::test]
fn parameter_number_input_steps_then_commits_on_enter_or_blur(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_parameters(1).unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.click(format!("parameter-value-{id}"), cx);
        let input = window.within(format!("parameter-value-{id}"));
        for button in ["increment", "decrement"] {
            assert!(
                input
                    .try_find(button)
                    .is_none_or(|element| element.bounds().size.width == gpui_kit::px(0.))
            );
        }
        window.press("up", cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.);
    });
    harness.in_window(cx, |window, cx| {
        window.press("enter", cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.1);
    });
    harness.in_window(cx, |window, cx| {
        window.press("down", cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.);
        assert!(!view.editor.document().unwrap().modified());
    });
}

#[gpui_kit::test]
fn modal_blocks_binding_keyform_changes(cx: &mut TestAppContext) {
    let (mut document, assets) =
        document_fixture::sample_document_with_nonuniform_parameter_keys().unwrap();
    let binding = document.object_index().bindings[0].reference.clone();
    document.open_binding(binding).unwrap();
    let before = document.parameters();
    let harness = setup_with_document(cx, document, assets);
    show_keyforms(&harness, cx);
    harness.update_view(cx, |v, _, cx| {
        v.modal = true;
        cx.notify();
    });
    harness.in_window(cx, |window, cx| {
        window.click("keyform-4", cx);
    });
    harness.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().parameters(), before)
    });
}

#[gpui_kit::test]
fn single_key_click_preserves_authored_precision(cx: &mut TestAppContext) {
    let (document, assets) =
        document_fixture::sample_document_with_nonuniform_parameter_keys().unwrap();
    let id = document.parameters()[0].id.clone();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-key-{id}-0.375"), cx);
        window.click(format!("parameter-key-{id}-0.375"), cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document().unwrap().parameters()[0].value, 0.375)
    });
}

#[gpui_kit::test]
fn parameter_click_opens_new_tabs_in_overview_and_preserves_tab_modes(cx: &mut TestAppContext) {
    use zipzi_editor_core::{PanelKind, TimelineDisplayMode};

    let (document, assets) = document_fixture::sample_document_with_parameters(2).unwrap();
    let parameters = document.parameters();
    let first = &parameters[0].id;
    let second = &parameters[1].id;
    let harness = super::setup_character_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            view.show_panel(PanelKind::FunctionEditor, window, cx)
        });
        window.render_frame(cx);
        assert_eq!(window.find("timeline-view-overview").checked(), Some(true));
        window.click("timeline-view", cx);
        window.render_frame(cx);
        assert_eq!(window.find("timeline-view").checked(), Some(true));

        window.click(format!("parameter-name-{second}"), cx);
        window.render_frame(cx);
        assert_eq!(
            harness.editor(cx).active_parameter_axis(),
            Some(second.as_str())
        );
        assert_eq!(
            harness.editor(cx).function_projection().unwrap().view.mode,
            TimelineDisplayMode::Overview
        );
        assert_eq!(window.find("timeline-view-overview").checked(), Some(true));

        window.click(format!("parameter-name-{first}"), cx);
        window.render_frame(cx);
        assert_eq!(
            harness.editor(cx).function_projection().unwrap().view.mode,
            TimelineDisplayMode::Curves
        );
        assert_eq!(window.find("timeline-view").checked(), Some(true));
    });
}

#[gpui_kit::test]
fn parameter_header_keeps_management_and_opens_sampling_on_the_axis(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let target = document.context().selection.clone().unwrap();
    let history = document.history_lengths();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        for id in [
            "parameter-add-keyform",
            "parameter-add-two-keyforms",
            "parameter-add-three-keyforms",
            "parameter-delete-keyform",
            "parameter-delete-all-keyforms",
        ] {
            assert!(window.try_find(id).is_none());
        }
        window.double_click(format!("parameter-name-{parameter}"), cx);
        window.render_frame(cx);
        window.click("function-add", cx);
        window.render_frame(cx);
        window.click("grid-add-shape", cx);
        window.render_frame(cx);
        window.click("sampling-resample", cx);
        window.render_frame(cx);
        assert_ne!(window.find("sampling-apply").disabled(), Some(true));
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("sampling-apply").is_none());
        assert_eq!(harness.document(cx).history_lengths(), history);
        window.click("function-add", cx);
        window.render_frame(cx);
        window.click("grid-add-shape", cx);
        window.render_frame(cx);
        window.click("sampling-resample", cx);
        window.render_frame(cx);
        window.click("sampling-apply", cx);
        window.render_frame(cx);
        assert!(
            harness
                .document(cx)
                .ordinary_binding(&target)
                .unwrap()
                .axes
                .is_empty()
        );
        window.click("function-add", cx);
        window.render_frame(cx);
        window.click("grid-add-shape", cx);
        window.render_frame(cx);
        window.click("sampling-three", cx);
        window.render_frame(cx);
        window.click("sampling-apply", cx);
        window.render_frame(cx);
        let doc = harness.document(cx);
        assert_eq!(doc.ordinary_binding(&target).unwrap().axes[0].keys.len(), 3);
        assert_eq!(doc.history_lengths(), (history.0 + 2, 0));
    });
}

#[gpui_kit::test]
fn focusing_parameter_keeps_binding_summary_hidden(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let selected = document.context().selection.clone();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-name-{parameter}"), cx);
        window.render_frame(cx);
        assert!(window.try_find("parameter-binding-summary").is_none());
        assert!(window.try_find("parameter-indirect-toggle").is_none());
        assert!(
            window
                .within(format!("parameter-row-{parameter}"))
                .try_find("slider-bar-container")
                .is_some()
        );
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.context().selection, selected);
        assert_eq!(
            document.context().parameter_focus.as_ref().unwrap().id,
            parameter
        );
    });
}

#[gpui_kit::test]
fn parameter_slider_refreshes_the_active_keyform_coordinate(cx: &mut TestAppContext) {
    let (mut document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let binding = document.object_index().bindings[0].reference.clone();
    document.open_binding(binding).unwrap();
    let harness = setup_with_document(cx, document, assets);
    show_keyforms(&harness, cx);
    let before = harness.in_window(cx, |window, _| {
        window.find("keyform-preview-coordinate").bounds().center()
    });
    harness.in_window(cx, |window, cx| {
        let mut row = window.within(format!("parameter-row-{parameter}"));
        let track = row.find("slider-bar-container").bounds();
        row.click_at(
            "slider-bar-container",
            point(track.size.width * 0.7, track.size.height / 2.),
            cx,
        );
    });
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        let after = window.find("keyform-preview-coordinate").bounds().center();
        assert!(after.x > before.x, "before {before:?}, after {after:?}");
        assert_eq!(after.y, before.y);
        harness.view.read_with(cx, |view, _| {
            assert!(!view.editor.document().unwrap().modified());
        });
    });
}

#[gpui_kit::test]
fn parameter_slider_updates_keyform_coordinate_when_panel_reopens(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use zipzi_editor_core::PanelKind;

    let (mut document, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let binding = document.object_index().bindings[0].reference.clone();
    document.open_binding(binding).unwrap();
    let harness = setup_with_document(cx, document, assets);
    let coordinate = |cx: &mut TestAppContext| {
        harness.in_window(cx, |window, _| {
            let pad = window.find("binding-keyform-pad").bounds();
            let marker = window.find("keyform-preview-coordinate").bounds();
            (marker.center().x - pad.left()) / pad.size.width
        })
    };
    show_keyforms(&harness, cx);
    let before = coordinate(cx);
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .toggle(PanelKind::Keyforms, window, cx);
        });
        window.render_frame(cx);
        assert!(window.try_find("keyform-preview-coordinate").is_none());
        let mut row = window.within(format!("parameter-row-{parameter}"));
        let track = row.find("slider-bar-container").bounds();
        row.click_at(
            "slider-bar-container",
            point(track.size.width * 0.7, track.size.height / 2.),
            cx,
        );
    });
    show_keyforms(&harness, cx);
    assert!(coordinate(cx) > before);
    harness.in_window(cx, |window, cx| {
        let panel = harness.view.read(cx).dock.as_ref().unwrap().document_panels
            [&PanelKind::Keyforms]
            .clone();
        let moves = panel.read(cx).pointer_move_updates();
        window.hover("window-titlebar-drag-region", cx);
        window.render_frame(cx);
        assert_eq!(panel.read(cx).pointer_move_updates(), moves);
        let pad = window.find("binding-keyform-pad").bounds();
        let outside = point(pad.right() + px(30.), pad.center().y);
        press(window, pad.center(), cx);
        slide(window, outside, false, cx);
        assert_eq!(panel.read(cx).pointer_move_updates(), moves + 1);
        release(window, outside, cx);
        window.hover("window-titlebar-drag-region", cx);
        assert_eq!(panel.read(cx).pointer_move_updates(), moves + 1);
    });
}

#[gpui_kit::test]
fn parameter_toolbar_links_and_unlinks_adjacent_next_row_and_persists(cx: &mut TestAppContext) {
    use zipzi_editor_core::ParameterDraft;

    let (mut document, assets) = document_fixture::sample_document_with_parameters(0).unwrap();
    let p0 = document
        .create_parameter(ParameterDraft {
            name: "Angle X".into(),
            runtime_id: "ParamAngleX".into(),
            ..Default::default()
        })
        .unwrap();
    let p1 = document
        .create_parameter(ParameterDraft {
            name: "Angle Y".into(),
            runtime_id: "ParamAngleY".into(),
            ..Default::default()
        })
        .unwrap();
    let p2 = document
        .create_parameter(ParameterDraft {
            name: "Angle Z".into(),
            runtime_id: "ParamAngleZ".into(),
            ..Default::default()
        })
        .unwrap();
    let history = document.history_lengths();
    let harness = setup_with_document(cx, document, assets);

    // Selecting the last parameter has no adjacent next row, so link button is disabled.
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-name-{p2}"), cx);
        window.render_frame(cx);
        window.click("parameter-toggle-link", cx);
        window.render_frame(cx);
    });
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.document().unwrap().parameter_links().is_empty());
    });

    // Selecting p0 and clicking link links (p0, p1) into a 2D pad.
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-name-{p0}"), cx);
        window.render_frame(cx);
        window.click("parameter-toggle-link", cx);
        window.render_frame(cx);
        assert!(
            window
                .try_find(format!("parameter-pad-top-{p0}-{p1}"))
                .is_some()
        );
        assert!(
            window
                .try_find(format!("parameter-pad-bottom-{p0}-{p1}"))
                .is_some()
        );
    });

    // Verify persistence in project document (.zipzi save/open).
    let dir = tempfile::tempdir().unwrap();
    let saved_path = dir.path().join("linked.zipzi");
    harness.view.update(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert_eq!(document.parameter_links(), vec![(p0.clone(), p1.clone())]);
        assert_eq!(document.history_lengths(), (history.0 + 1, 0));
        let id = view.editor.active_id().unwrap();
        let mut completion = view
            .editor
            .prepare_save(id, &saved_path, false)
            .unwrap()
            .run();
        view.editor.finish_save(&mut completion).unwrap();
    });
    let reopened = zipzi_editor_core::Document::open(&saved_path).unwrap();
    assert_eq!(reopened.parameter_links(), vec![(p0.clone(), p1.clone())]);

    // Selecting the bottom parameter p1 of the linked pair and clicking the button unlinks them.
    harness.in_window(cx, |window, cx| {
        window.click(format!("parameter-name-{p1}"), cx);
        window.render_frame(cx);
        window.click("parameter-toggle-link", cx);
        window.render_frame(cx);
        assert!(
            window
                .try_find(format!("parameter-pad-top-{p0}-{p1}"))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("parameter-pad-bottom-{p0}-{p1}"))
                .is_none()
        );
    });
    harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(document.parameter_links().is_empty());
        assert_eq!(document.history_lengths(), (history.0 + 2, 0));
    });
}

#[gpui_kit::test]
fn parameter_pad_drag_updates_both_axes_with_top_max_bottom_min(cx: &mut TestAppContext) {
    use gpui_kit::{
        InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, px,
    };
    use zipzi_editor_core::ParameterDraft;

    let (mut document, assets) = document_fixture::sample_document_with_parameters(0).unwrap();
    let p0 = document
        .create_parameter(ParameterDraft {
            name: "Angle X".into(),
            runtime_id: "ParamAngleX".into(),
            minimum: -30.,
            maximum: 30.,
            default_value: 0.,
            ..Default::default()
        })
        .unwrap();
    let p1 = document
        .create_parameter(ParameterDraft {
            name: "Angle Y".into(),
            runtime_id: "ParamAngleY".into(),
            minimum: -20.,
            maximum: 20.,
            default_value: 0.,
            ..Default::default()
        })
        .unwrap();
    document.toggle_parameter_link(&p0).unwrap();
    let harness = setup_with_document(cx, document, assets);

    let (top_bounds, bottom_bounds) = harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        (
            window.find(format!("parameter-pad-top-{p0}-{p1}")).bounds(),
            window
                .find(format!("parameter-pad-bottom-{p0}-{p1}"))
                .bounds(),
        )
    });

    // Press inside the pad and drag beyond the top-right corner: X clamps to max (30), Y clamps to max (20, top=max).
    let start = top_bounds.center();
    let top_right = point(top_bounds.right() + px(10.), top_bounds.top() - px(10.));
    harness.in_window(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: start,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: start,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                position: top_right,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    });
    harness.view.read_with(cx, |view, _| {
        let parameters = view.editor.document().unwrap().parameters();
        assert_eq!(parameters[0].value, 30.);
        assert_eq!(parameters[1].value, 20.);
    });

    // Drag to bottom-left corner of the 2D pad: X should clamp to min (-30), Y should clamp to min (-20, bottom=min).
    let bottom_left = point(
        bottom_bounds.left() - px(10.),
        bottom_bounds.bottom() + px(10.),
    );
    harness.in_window(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: bottom_left,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: bottom_left,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
    });
    harness.view.read_with(cx, |view, _| {
        let parameters = view.editor.document().unwrap().parameters();
        assert_eq!(parameters[0].value, -30.);
        assert_eq!(parameters[1].value, -20.);
    });
}

#[gpui_kit::test]
fn parameter_indirect_navigation_in_motion_uses_the_workspace_selection(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, PanelKind};
    let (mut document, assets, parameter) = indirect_selection_document(true);
    let mesh = document.context().selection.clone().unwrap();
    document.select_objects(Vec::new()).unwrap();
    let harness = setup_with_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        let history = harness.view.update(cx, |view, cx| {
            let id = view.editor.active_id().unwrap();
            view.editor.create_timeline_motion(id).unwrap();
            view.editor
                .select_workspace_objects(id, vec![mesh])
                .unwrap();
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Parameters, None, window, cx);
            view.redraw(cx);
            view.editor.document().unwrap().history_lengths()
        });
        window.render_frame(cx);
        window.click(format!("parameter-indirect-{parameter}"), cx);
        window.render_frame(cx);
        let editor = &harness.view.read(cx).editor;
        let nearest = ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(502).to_string());
        assert_eq!(editor.workspace_selection(), &[nearest]);
        let doc = editor.document().unwrap();
        assert!(doc.context().selections.is_empty());
        assert_eq!(doc.history_lengths(), history);
    });
}

#[gpui_kit::test]
fn parameter_constraint_uses_the_same_relation_for_name_points_and_filter(cx: &mut TestAppContext) {
    use zipzi_core::skeleton::ConstraintChannel;
    use zipzi_editor_core::{Document, ParameterDraft, TimelineChannelId};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slider.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../fixtures/function/scalar/slider-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let constraint = model.skeletal_constraint_order()[0].clone();
    let axis = model.parameter_order()[0].clone();
    let unused = doc
        .create_parameter(ParameterDraft {
            runtime_id: "Unused".into(),
            name: "Unused".into(),
            ..Default::default()
        })
        .unwrap();
    let h = setup_with_document(cx, doc, dir);
    let x = h.update_view(cx, |v, _, cx| {
        let editor = &mut v.editor;
        let id = editor.active_id().unwrap();
        editor.open_character_axis(id, &axis).unwrap();
        let view = editor.document().unwrap().parameter_timeline().unwrap();
        editor
            .add_parameter_property(
                id,
                view.source(),
                &TimelineChannelId::Property(StateProperty::Constraint {
                    constraint: constraint.clone(),
                    channel: ConstraintChannel::Mix,
                }),
            )
            .unwrap();
        v.redraw(cx);
        view.cursor
    });
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let name = format!("parameter-name-{axis}");
        let point = format!("parameter-key-{axis}-{x}");
        let label = w.find(name.clone()).label().unwrap().to_owned();
        assert!(label.contains("Directly controls"), "{label}");
        assert_eq!(w.find(point.clone()).selected(), Some(true));
        w.click("parameters-filter-related", cx);
        w.render_frame(cx);
        assert!(w.find(name.clone()).visible());
        assert!(w.try_find(format!("parameter-name-{unused}")).is_none());
    });
    // Only Mix is explicitly selected. Time belongs to this same
    // constraint and owns the other endpoint.
    let other = format!("parameter-key-{axis}-1");
    h.in_window(cx, |w, _| {
        assert_eq!(w.find(other.clone()).selected(), Some(false));
    });
    h.update_view(cx, |v, _, cx| {
        let editor = &mut v.editor;
        editor
            .update_function_view(editor.active_id().unwrap(), |view| {
                view.search = "Time".into()
            })
            .unwrap();
        v.redraw(cx);
    });
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(other).selected(), Some(true));
    });
    h.update_view(cx, |v, _, cx| {
        let editor = &mut v.editor;
        editor
            .select_workspace_objects(editor.active_id().unwrap(), vec![])
            .unwrap();
        v.redraw(cx);
    });
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let name = format!("parameter-name-{axis}");
        let point = format!("parameter-key-{axis}-{x}");
        assert!(w.find(format!("parameter-name-{unused}")).visible());
        assert!(!w.find(name).label().unwrap().contains("Directly controls"));
        assert_eq!(w.find(point).selected(), Some(false));
    });
}

#[gpui_kit::test]
fn parameter_source_markers_align_with_the_slider_without_opening_a_definition(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../fixtures/function/controls/joy-v53.zipzi"),
    )
    .unwrap();
    let doc = zipzi_editor_core::Document::open(&path).unwrap();
    let p = doc
        .parameters()
        .into_iter()
        .find(|p| p.name == "Joy")
        .unwrap();
    let visuals = doc.parameter_visuals();
    let sources = &visuals[&p.id].function_sources;
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].definition, "HappyFace");
    let at = *sources[0].values.last().unwrap();
    let history = doc.history_lengths();
    let h = super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{}", p.id), cx);
        w.render_frame(cx);
        let marker = format!("parameter-source-{}-{at}", p.id);
        let bounds = w.find(marker.clone()).bounds();
        let track = w
            .within(format!("parameter-row-{}", p.id))
            .find("slider-bar-container")
            .bounds();
        assert!((bounds.center().y - track.center().y).abs() <= px(1.));
        // The marker is at the right endpoint. Click inside the track.
        w.click_at(
            marker,
            point(bounds.size.width / 2. - px(1.), bounds.size.height / 2.),
            cx,
        );
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.definition_view().is_none());
        let value = editor
            .document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .cursor;
        assert!((value - at).abs() < 0.05, "slider value = {value}");
        w.click("source-axis-HappyFace-x-0", cx);
        w.render_frame(cx);
        assert!(h.view.read(cx).editor.definition_view().is_none());
        w.click("source-axis-HappyFace-x", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.definition_view().unwrap().values["x"], 0.);
        assert_eq!(editor.document().unwrap().history_lengths(), history);
    });
}
