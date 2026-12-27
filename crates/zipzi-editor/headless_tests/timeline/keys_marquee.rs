use super::super::slide_number_input::{press, release, slide};
use super::super::{document_fixture, setup_function_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, point, px};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{CommandId, TimelineKeyRef};

#[gpui_kit::test]
fn first_parameter_key_enables_inline_timeline_editing(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    let (before, origin, dest) = harness.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        super::super::create_panel_object(w, "assets-create", 0, cx);
        let (channel, id) = harness.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            let p = v.editor.document().unwrap().parameters()[0].clone();
            v.editor.seek_timeline(id, 0.5).unwrap();
            assert!(v.editor.timeline_projection().unwrap().rows.is_empty());
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::Parameters, None, w, cx);
            v.redraw(cx);
            (
                zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: p.id.clone(),
                }),
                p.id,
            )
        });
        w.render_frame(cx);
        w.click(format!("parameter-motion-key-{id}"), cx);
        w.render_frame(cx);
        let row = zipzi_editor_core::TimelineRowId::Channel(channel);
        let field = format!("timeline-number-RowValue({row:?})");
        let origin = w.within(field).find("slide-number-input").bounds().center();
        let before = harness.document(cx).history_lengths();
        let dest = origin + point(px(80.), px(0.));
        press(w, origin, cx);
        slide(w, dest, false, cx);
        (before, origin, dest)
    });
    cx.run_until_parked();
    harness.in_window(cx, |w, cx| {
        let candidate = &harness.editor(cx).timeline_edit().unwrap().candidate;
        assert_eq!(candidate.tracks.len(), 1);
        assert_eq!(candidate.tracks[0].initial.time, 0.5);
        w.press("escape", cx);
        release(w, origin, cx);
        assert_eq!(harness.document(cx).history_lengths(), before);
        w.render_frame(cx);
        press(w, origin, cx);
        slide(w, dest, false, cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |w, cx| {
        assert!(harness.editor(cx).timeline_edit().is_some());
        release(w, dest, cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |_w, cx| {
        assert!(harness.editor(cx).timeline_edit().is_none());
        assert_eq!(
            harness
                .editor(cx)
                .timeline_projection()
                .unwrap()
                .tracks
                .len(),
            1
        );
        assert_eq!(harness.document(cx).history_lengths().0, before.0 + 1);
    });
}

#[gpui_kit::test]
fn select_all_stays_on_the_focused_timeline_when_the_pointer_moves_to_the_canvas(
    cx: &mut TestAppContext,
) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_function_document(cx, document, assets);
    h.in_window(cx, |window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        let view = h.view.read(cx);
        let projection = view.editor.timeline_projection().unwrap();
        let keys = &projection.tracks.values().next().unwrap().keys;
        let position = view
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .key_position(&keys[0].reference)
            .unwrap()
            + point(px(2.), px(0.));
        press(window, position, cx);
        release(window, position, cx);
        window.render_frame(cx);
        assert_eq!(h.editor(cx).timeline_view().unwrap().keys.len(), 1);
        let objects = h.editor(cx).workspace_selection().to_vec();
        window.hover("canvas-body", cx);
        window.render_frame(cx);
        window.press("secondary-a", cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.timeline_view().unwrap().keys.len(), 2);
        assert_eq!(editor.workspace_selection(), objects);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn keyboard_copy_paste_delete_is_scoped_and_number_text_has_priority(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    let (key, _pasted) = harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let key = projection.tracks.values().next().unwrap().keys[0]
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
        release(window, origin, cx);
        window.render_frame(cx);
        crate::keybindings::reset(cx).unwrap();
        window.press("secondary-c", cx);
        for _ in 0..30 {
            window.press("right", cx);
        }
        window.press("secondary-v", cx);
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let track = &projection.tracks[&key.track_id];
        assert_eq!(track.keys.len(), 3);
        assert!((track.keys[1].time - 0.5).abs() < 1e-5);
        let pasted: TimelineKeyRef = track.keys[1].reference.clone();
        (key, pasted)
    });
    harness.in_window(cx, |window, cx| {
        let field = "property-input-selection_value";
        window.click(field, cx);
        window.press("secondary-a", cx);
        window.input("0.25", cx);
        window.render_frame(cx);
    });
    harness.in_window(cx, |window, cx| {
        assert!(harness.editor(cx).timeline_edit().is_some());
        window.press("backspace", cx); // text, not a key deletion
        assert_eq!(
            harness.editor(cx).timeline_projection().unwrap().tracks[&key.track_id]
                .keys
                .len(),
            3
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(harness.editor(cx).timeline_edit().is_none());
        window.press("backspace", cx);
        window.render_frame(cx);
        assert_eq!(
            harness.editor(cx).timeline_projection().unwrap().tracks[&key.track_id]
                .keys
                .len(),
            2
        );
        assert_eq!(harness.document(cx).history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn marquee_batch_drag_preserves_spacing_and_has_one_undo_entry(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            let projection = view.editor.timeline_projection().unwrap();
            let channel = projection.tracks.values().next().unwrap().channel.clone();
            let d = view.editor.active_id().unwrap();
            for time in [0.5, 0.75] {
                view.editor.seek_timeline(d, time).unwrap();
                view.editor
                    .execute_timeline(
                        d,
                        zipzi_editor_core::TimelineCommand::InsertKey {
                            channel: channel.clone(),
                            track_id: None,
                            selected_key: None,
                        },
                    )
                    .unwrap();
            }
            view.redraw(cx);
        });
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let track = projection.tracks.values().next().unwrap();
        let a = track.keys[1].reference.clone();
        let b = track.keys[2].reference.clone();
        let start = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .key_position(&a)
            .unwrap()
            - point(px(12.), px(9.));
        let end = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .key_position(&b)
            .unwrap()
            + point(px(12.), px(9.));
        press(window, start, cx);
        slide(window, end, false, cx);
        release(window, end, cx);
        window.render_frame(cx);
        assert_eq!(harness.editor(cx).timeline_view().unwrap().keys.len(), 2);
        let origin = harness
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .key_position(&a)
            .unwrap();
        let end = origin
            + point(
                window.find("timeline-graph").bounds().size.width / 8.,
                px(0.),
            );
        press(window, origin, cx);
        slide(window, end, false, cx);
        release(window, end, cx);
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        assert_eq!(projection.key(&a).unwrap().time, 0.75);
        assert_eq!(projection.key(&b).unwrap().time, 1.);
        assert_eq!(harness.document(cx).history_lengths(), (3, 0));
        harness
            .view
            .update(cx, |view, cx| view.run_command(CommandId::Undo, window, cx));
        let projection = harness.editor(cx).timeline_projection().unwrap();
        assert_eq!(projection.key(&a).unwrap().time, 0.5);
        assert_eq!(projection.key(&b).unwrap().time, 0.75);
    });
}

#[gpui_kit::test]
fn modal_cancels_a_candidate_and_late_pointer_events_do_not_restart_it(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let key = projection.tracks.values().next().unwrap().keys[0]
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
        let end = origin
            + point(
                window.find("timeline-graph").bounds().size.width / 4.,
                px(0.),
            );
        press(window, origin, cx);
        slide(window, end, false, cx);
        assert!(harness.editor(cx).timeline_edit().is_some());
        harness.view.update(cx, |view, cx| {
            view.modal = true;
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert!(harness.editor(cx).timeline_edit().is_none());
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
        harness.view.update(cx, |view, cx| {
            view.modal = false;
            view.redraw(cx);
        });
        window.render_frame(cx);
        slide(window, end, false, cx);
        release(window, end, cx);
        assert!(harness.editor(cx).timeline_edit().is_none());
        assert_eq!(harness.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn rebound_timeline_commands_replace_defaults_and_ignore_repeated_writes(cx: &mut TestAppContext) {
    use gpui_kit::InputEvent as _;
    use zipzi_editor_core::{ShortcutOverride, ShortcutOverrides};
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    harness.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        let projection = harness.editor(cx).timeline_projection().unwrap();
        let key = projection.tracks.values().next().unwrap().keys[0]
            .reference
            .clone();
        let position = harness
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
        press(window, position, cx);
        release(window, position, cx);
        window.render_frame(cx);
        let store = cx.global::<crate::settings::Settings>().store.clone();
        store
            .write(
                "keybindings.json",
                &ShortcutOverrides {
                    preset: Default::default(),
                    bindings: [
                        (CommandId::TimelineCopy, "v"),
                        (CommandId::TimelinePaste, "p"),
                        (CommandId::TimelineNextFrame, "l"),
                        (CommandId::TimelineDelete, "shift-backspace"),
                    ]
                    .into_iter()
                    .map(|(command, key)| ShortcutOverride {
                        command,
                        keys: vec![key.into()],
                        platform: None,
                    })
                    .collect(),
                },
            )
            .unwrap();
        crate::keybindings::reload(cx);
        assert!(cx.global::<crate::settings::Settings>().notices.is_empty());
        let before = harness.editor(cx).animation().unwrap().edit_time;
        window.press("cmd-c", cx);
        assert!(
            !harness
                .editor(cx)
                .command_available(harness.editor(cx).command(CommandId::TimelinePaste))
        );
        window.press("right", cx);
        assert_eq!(harness.editor(cx).animation().unwrap().edit_time, before);
        window.press("v", cx);
        for _ in 0..30 {
            window.press("l", cx);
        }
        window.press("p", cx);
        window.render_frame(cx);
        let keys = |cx: &gpui_kit::App| {
            harness.editor(cx).timeline_projection().unwrap().tracks[&key.track_id]
                .keys
                .len()
        };
        assert_eq!(keys(cx), 3);
        let history = harness.document(cx).history_lengths();
        window.dispatch_event(
            gpui_kit::KeyDownEvent {
                keystroke: gpui_kit::Keystroke::parse("p").unwrap(),
                is_held: true,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(harness.document(cx).history_lengths(), history);
        assert_eq!(keys(cx), 3);
        window.press("backspace", cx);
        assert_eq!(keys(cx), 3);
        window.press("shift-backspace", cx);
        assert_eq!(keys(cx), 2);
    });
}
