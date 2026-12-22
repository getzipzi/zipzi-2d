use super::{Harness, document_fixture, setup_function_document};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{ObjectKind as K, PanelKind};

fn setup(cx: &mut TestAppContext) -> Harness {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_function_document(cx, document, assets);
    h.in_window(cx, |window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
    });
    h
}

fn menu(h: &Harness, row: (&'static str, usize), label: &str, cx: &mut TestAppContext) {
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.right_click(row, cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let index = (0..40usize)
            .find(|i| {
                w.within("popup-menu")
                    .try_find(*i)
                    .is_some_and(|entry| entry.label() == Some(label))
            })
            .expect(label);
        assert_ne!(w.within("popup-menu").find(index).disabled(), Some(true));
        w.within("popup-menu").click(index, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn motion_clipboard_shortcut_uses_the_selected_registration_and_keeps_playback(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    h.in_window(cx, |w, cx| {
        w.click(("animation-motion", 1usize), cx);
        w.press("secondary-c", cx);
        assert_eq!(
            h.editor(cx).object_clipboard_kind(),
            Some(K::MotionRegistration)
        );
        w.click(("animation-motion", 0usize), cx);
        w.press("secondary-v", cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let doc = v.editor.document().unwrap();
        let state = doc.skeletal_document();
        let entries = &state.motion_groups()[0].entries;
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[2].fade_in, Some(1.));
        assert_eq!(entries[2].clip_id, entries[0].clip_id);
        assert_eq!(v.editor.workspace_selection()[0].id, entries[2].id);
        assert_eq!(
            v.editor
                .animation()
                .unwrap()
                .motion
                .as_ref()
                .unwrap()
                .entry
                .as_ref(),
            Some(&entries[0].id)
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn motion_clipboard_content_menu_creates_a_separate_clip_in_the_named_group(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    menu(
        &h,
        ("animation-motion", 1),
        "Copy Animation to Clipboard",
        cx,
    );
    menu(
        &h,
        ("animation-motion-group-name", 0),
        "Paste into “Idle”",
        cx,
    );
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let state = v.editor.document().unwrap().skeletal_document();
        let entries = &state.motion_groups()[0].entries;
        assert_eq!(entries.len(), 3);
        assert_ne!(entries[2].clip_id, entries[1].clip_id);
        assert_eq!(entries[2].sound, entries[1].sound);
        assert_eq!(entries[2].fade_in, entries[1].fade_in);
        assert_eq!(state.motion_order().len(), 3);
        assert!(v.editor.animation().unwrap().motion.is_none());
    });
}

#[gpui_kit::test]
fn expression_clipboard_range_copies_one_batch_without_switching_preview(cx: &mut TestAppContext) {
    let h = setup(cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Expressions, w, cx)
        });
        w.render_frame(cx);
        let expr = h.document(cx).expression_resources()[2].id.clone();
        w.click(format!("asset-preview-{expr}"), cx);
        w.render_frame(cx);
        assert!(h.editor(cx).expression_target().is_none());
        w.click_with_modifiers(
            ("animation-expression", 2usize),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        let active = h
            .editor(cx)
            .animation()
            .unwrap()
            .preview_expression()
            .unwrap()
            .to_owned();
        w.click_with_modifiers(
            ("animation-expression", 0usize),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        w.press("secondary-c", cx);
        assert_eq!(h.editor(cx).object_clipboard_count(), 3);
        w.press("secondary-v", cx);
        let v = h.view.read(cx);
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let state = v.editor.document().unwrap().skeletal_document();
        assert_eq!(state.expression_order().len(), 6);
        assert_eq!(
            v.editor.workspace_selection().last().unwrap().id,
            state.expression_order()[3]
        );
        assert_eq!(
            v.editor.animation().unwrap().preview_expression(),
            Some(active.as_str())
        );
        w.press("secondary-z", cx);
        assert_eq!(
            h.document(cx).skeletal_document().expression_order().len(),
            3
        );
    });
}

#[gpui_kit::test]
fn physics_clipboard_warns_before_shared_writes_and_cancel_keeps_the_clipboard(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let h = super::setup_with_document(cx, document, assets);
    h.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Physics, w, cx)
        });
        w.render_frame(cx);
        w.click(("physics-group-row", 0usize), cx);
        w.press("secondary-c", cx);
        assert_eq!(h.editor(cx).object_clipboard_kind(), Some(K::PhysicsGroup));
        w.press("secondary-v", cx);
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (0, 0));
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .physics_definition()
                .unwrap()
                .data
                .settings
                .len(),
            1
        );
        assert_eq!(v.editor.object_clipboard_kind(), Some(K::PhysicsGroup));
    });
    menu(&h, ("physics-group-row", 0), "Paste in Place", cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Continue Paste");
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (1, 0));
        let asset = doc.physics_definition().unwrap();
        let copy = &asset.data.settings[1];
        assert_eq!(v.editor.workspace_selection()[0].id, copy.id);
        assert_eq!(copy.outputs[0].node_id, copy.vertices[1].id);
    });
}

#[gpui_kit::test]
fn pose_clipboard_range_includes_owner_and_children_once_and_restores_selection(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let original = document.pose_definition().unwrap();
    let group = &original.groups[0];
    let h = super::setup_with_document(cx, document, assets);
    h.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::AnimationPose, None, w, cx)
        });
        w.render_frame(cx);
        w.click(format!("pose-row-{}", group.entries[1].id), cx);
        w.click_with_modifiers(
            format!("pose-row-{}", group.id),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        w.press("secondary-c", cx);
        assert_eq!(h.editor(cx).object_clipboard_count(), 3);
        let selection = h.editor(cx).workspace_selection().to_vec();
        w.press("secondary-v", cx);
        let v = h.view.read(cx);
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let pose = v.editor.document().unwrap().pose_definition().unwrap();
        assert_eq!(pose.groups.len(), 2);
        assert_eq!(pose.groups[1].entries.len(), 2);
        assert_eq!(
            v.editor.workspace_selection().last().unwrap().id,
            pose.groups[1].id
        );
        w.press("secondary-z", cx);
        assert_eq!(h.editor(cx).workspace_selection(), selection);
    });
}

#[gpui_kit::test]
fn motion_clipboard_timeline_context_copies_the_entire_track(cx: &mut TestAppContext) {
    let h = setup(cx);
    h.in_window(cx, |w, cx| {
        w.click(("animation-motion", 0usize), cx);
        w.render_frame(cx);
        let row = {
            let editor = &h.view.read(cx).editor;
            let parameter = editor
                .document()
                .unwrap()
                .skeletal_document()
                .parameter_order()[0]
                .clone();
            format!(
                "timeline-row-{:?}",
                zipzi_editor_core::TimelineRowId::Channel(
                    zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter {
                        parameter
                    })
                )
            )
        };
        w.right_click(row, cx);
    });
    super::scene_creation::choose(&h, "Copy Entire Track", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.object_clipboard_kind(), Some(K::MotionTrack));
        assert_eq!(v.editor.object_clipboard_count(), 1);
    });
    // Both registrations point at the source clip, so a paste would conflict.
    menu(
        &h,
        ("animation-motion", 1),
        "Paste Entire Track into This Clip",
        cx,
    );
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_some());
        assert_eq!(v.editor.document().unwrap().history_lengths(), (0, 0));
        assert_eq!(v.editor.object_clipboard_kind(), Some(K::MotionTrack));
    });
}

#[gpui_kit::test]
fn asset_tree_keeps_group_folds_and_clipboard_across_type_filters(cx: &mut TestAppContext) {
    let h = setup(cx);
    h.in_window(cx, |w, cx| {
        let group = ("animation-motion-group", 0usize);
        let row = ("animation-motion", 0usize);
        w.click(group, cx);
        w.render_frame(cx);
        assert!(w.try_find(row).is_none());
        w.click("assets-filter", cx);
        w.render_frame(cx);
        w.click("assets-none", cx);
        w.render_frame(cx);
        w.click("assets-kind-Motions", cx);
        w.render_frame(cx);
        w.click("assets-filter", cx);
        w.render_frame(cx);
        assert!(w.find("assets-list").visible());
        assert!(w.try_find(row).is_none());
        w.click(group, cx);
        w.render_frame(cx);
        w.click(row, cx);
        w.press("secondary-c", cx);
        assert_eq!(
            h.editor(cx).object_clipboard_kind(),
            Some(K::MotionRegistration)
        );
        w.click("assets-clear", cx);
        w.render_frame(cx);
        assert!(w.find(row).visible());
        assert!(w.find("assets-create").visible());
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}
