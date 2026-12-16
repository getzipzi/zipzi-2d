use super::{document_fixture, setup_function_document};
use gpui_kit::{
    AppContext as _, TestAppContext, component::WindowExt, prelude::*, test::TestWindowExt,
};
use zipzi_editor_core::{AnimationEvaluator, CommandId};

#[gpui_kit::test]
fn animation_export_opens_through_document_command_without_editing(cx: &mut TestAppContext) {
    use zipzi_editor_core::LayoutTemplate;
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_function_document(cx, document, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update_window(h.window, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
        h.view.update(cx, |view, cx| {
            assert_eq!(view.editor.workspace(), LayoutTemplate::Modeling);
            let before = view.editor.document().unwrap().view().source();
            view.run_command(CommandId::ExportAnimation, window, cx);
            view.run_command(CommandId::ExportAnimation, window, cx);
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            assert_eq!(view.editor.workspace(), LayoutTemplate::Modeling);
            assert_eq!(view.editor.document().unwrap().view().source(), before);
        });
        assert!(window.has_active_dialog(cx));
        window.render_frame(cx);
        assert!(window.try_find("animation-render-export").is_some());
        assert!(window.try_find("render-size").is_some());
        assert!(window.try_find("render-bitrate").is_none());
        window.click("render-advanced", cx);
        window.render_frame(cx);
        assert!(window.try_find("render-padding").is_none());
        assert_eq!(window.find("render-content-zoom").value(), Some("100.0"));
    })
    .unwrap();
    for (id, index, visible) in [
        ("render-quality", 2, "render-bitrate"),
        ("render-format", 2, "render-transparent"),
        ("render-size", 2, "render-width"),
        ("render-range", 1, "render-end"),
    ] {
        cx.update_window(h.window, |_, window, cx| {
            window.click(id, cx);
            window.render_frame(cx);
            window.within("popup-menu").click(index, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(160));
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(visible).is_some());
            if id == "render-format" {
                assert!(window.try_find("render-quality").is_none());
                assert!(window.try_find("render-bitrate").is_none());
            }
        })
        .unwrap();
    }
    cx.update_window(h.window, |_, window, cx| {
        window.click("render-advanced", cx);
        window.render_frame(cx);
        assert!(window.try_find("render-padding").is_none());
        assert!(window.try_find("render-write").is_some());
        window.press("enter", cx);
        assert!(window.has_active_dialog(cx));
        window.press("escape", cx);
        assert!(!window.has_active_dialog(cx));
        window.render_frame(cx);
        assert!(window.try_find("animation-render-export").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_slot_lock_is_inherited_by_its_mesh(cx: &mut TestAppContext) {
    use zipzi_editor_core::{Document, ObjectKind, ObjectRef, PanelKind};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/neutral-tint.json");
    let (document, _) = Document::import_spine(&path).unwrap();
    let model = document.skeletal_document();
    let slot = &model.rig().unwrap().slots[0];
    let mesh = ObjectRef::new(ObjectKind::Mesh, slot.members[0].mesh_id().unwrap());
    let slot = ObjectRef::new(ObjectKind::Slot, &slot.id);
    let h = super::setup_with_document(cx, document, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        h.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::BoneTree, None, window, cx);
        });
        window.render_frame(cx);
        window.click(format!("bone-lock-{}", slot.id), cx);
        let doc = h.view.read(cx).editor.document().unwrap();
        assert_eq!(doc.object_state(&mesh).locked_by, [slot.clone()]);
        window.click(format!("bone-lock-{}", mesh.id), cx);
        window.click(format!("change-state-source-{}", slot.id), cx);
        let doc = h.view.read(cx).editor.document().unwrap();
        assert!(!doc.object_state(&slot).locked());
        assert!(!doc.object_state(&mesh).locked());
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_slot_properties_expose_sampled_color_dark_color_and_write_keys(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{
        Document, EditorCommand, ObjectKind, ObjectRef, PanelKind, TimelineCommand,
    };

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/animated-dark.json");
    let (document, _) = Document::import_spine(&path).unwrap();
    let slot_id = document.skeletal_document().rig().unwrap().slots[0]
        .id
        .clone();
    let slot = ObjectRef::new(ObjectKind::Slot, &slot_id);
    let h = setup_function_document(cx, document, tempfile::tempdir().unwrap());
    cx.update_window(h.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        h.view.update(cx, |view, cx| {
            let doc_id = view.editor.active_id().unwrap();
            let clip_id = view
                .editor
                .document()
                .unwrap()
                .skeletal_document()
                .motion_order()[0]
                .clone();
            view.editor
                .select_motion(
                    doc_id,
                    zipzi_editor_core::MotionSelection {
                        clip_id,
                        entry: None,
                    },
                )
                .unwrap();
            view.editor
                .select_workspace_objects(doc_id, vec![slot.clone()])
                .unwrap();
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Properties, None, window, cx);
        });
        window.render_frame(cx);
        assert!(
            window.find(format!("slot-color-{slot_id}")).visible(),
            "Animation Properties panel should expose Slot color"
        );
        assert!(
            window.find(format!("slot-dark-color-{slot_id}")).visible(),
            "Animation Properties panel should expose Slot dark color"
        );

        let dark_t0 = h
            .view
            .read(cx)
            .editor
            .motion_slot_dark_color(&slot_id)
            .unwrap();
        assert!((dark_t0[0] - 0x6a as f32 / 255.).abs() < 1e-4);

        // Seek to t = 1.0 where dark tint becomes black, then write new light/dark/attachment keys.
        h.view.update(cx, |view, _| {
            let doc_id = view.editor.active_id().unwrap();
            view.editor
                .execute_timeline(
                    doc_id,
                    TimelineCommand::Timing {
                        duration: 1.,
                        fps: 30.,
                        looping: true,
                        fade_in: None,
                        fade_out: None,
                    },
                )
                .unwrap();
            view.editor.seek_animation(doc_id, 1.0).unwrap();
            let dark_t1 = view.editor.motion_slot_dark_color(&slot_id).unwrap();
            assert_eq!(dark_t1, [0., 0., 0.]);

            view.editor
                .execute_timeline(
                    doc_id,
                    TimelineCommand::WriteSlotColor {
                        slot: slot_id.clone(),
                        color: [0.25, 0.5, 0.75, 0.5],
                    },
                )
                .unwrap();
            view.editor
                .execute_timeline(
                    doc_id,
                    TimelineCommand::WriteSlotDarkColor {
                        slot: slot_id.clone(),
                        color: [0.2, 0.4, 0.8],
                    },
                )
                .unwrap();
            view.editor
                .execute_timeline(
                    doc_id,
                    TimelineCommand::WriteSlotAttachment {
                        slot: slot_id.clone(),
                        placeholder_id: None,
                    },
                )
                .unwrap();

            assert_eq!(
                view.editor.motion_slot_color(&slot_id),
                Some([0.25, 0.5, 0.75, 0.5])
            );
            assert_eq!(
                view.editor.motion_slot_dark_color(&slot_id),
                Some([0.2, 0.4, 0.8])
            );
            assert_eq!(view.editor.motion_slot_placeholder(&slot_id), Some(None));

            view.editor.seek_animation(doc_id, 0.).unwrap();
            view.editor
                .set_animation_preview_mode(doc_id, zipzi_editor_core::AnimationPreviewMode::Result)
                .unwrap();
            view.editor
                .set_animation_preview_loop(doc_id, true)
                .unwrap();
            view.editor.toggle_animation().unwrap();
            view.editor.advance_animation_clock(1.25);
            let request = view.editor.animation_request().unwrap();
            let content = AnimationEvaluator::default()
                .evaluate(&request, |_, _| true)
                .unwrap();
            let position = &content.snapshot.motion_positions[0];
            assert_eq!(position.loop_index, 1);
            assert!(position.local_time < 1. && content.snapshot.time > 1.);
            assert!(
                view.editor
                    .present_animation(content.identity, content.snapshot)
            );
            assert_eq!(view.editor.motion_slot_color(&slot_id), Some([1.; 4]));
            assert_eq!(view.editor.motion_slot_dark_color(&slot_id), Some(dark_t0));
            assert!(
                view.editor
                    .motion_slot_placeholder(&slot_id)
                    .unwrap()
                    .is_some()
            );
            view.editor.pause_animation();
            view.editor
                .set_animation_preview_mode(
                    doc_id,
                    zipzi_editor_core::AnimationPreviewMode::Editing,
                )
                .unwrap();
            view.editor.seek_animation(doc_id, 1.).unwrap();

            // Undo clears attachment, then dark color back to black at t=1.0.
            view.editor
                .execute_for(doc_id, EditorCommand::Undo)
                .unwrap();
            assert!(
                view.editor
                    .motion_slot_placeholder(&slot_id)
                    .unwrap()
                    .is_some()
            );
            view.editor
                .execute_for(doc_id, EditorCommand::Undo)
                .unwrap();
            assert_eq!(
                view.editor.motion_slot_dark_color(&slot_id),
                Some([0., 0., 0.])
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_hierarchy_visibility_and_locks_update_the_viewport(cx: &mut TestAppContext) {
    use super::canvas::common::present_motion;
    use zipzi_editor_core::{
        ControlKind, EditorCommand, ObjectKind, ObjectRef, PaletteProjection, PanelKind,
        SceneObjectType,
    };

    let (document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let part = document_fixture::object(ObjectKind::Part, 101);
    let deformer = document_fixture::object(ObjectKind::Deformer, 501);
    let mesh = ObjectRef::new(ObjectKind::Mesh, &document.layers()[0].id);
    let h = super::setup_with_document(cx, document, assets);
    let (bone, child) = h.view.update(cx, |view, _| {
        let document = view.editor.active_id().unwrap();
        let mut create = |projection, name: &str, parents: &[ObjectRef]| {
            let plan = view
                .editor
                .plan_scene_object_creation_in(
                    projection,
                    SceneObjectType::Bone,
                    name.into(),
                    parents,
                )
                .unwrap();
            view.editor
                .execute_scene_object_creation(document, &plan)
                .unwrap()
                .suggested_selection[0]
                .clone()
        };
        let bone = create(PaletteProjection::Organization, "Forearm", &[]);
        let child = create(
            PaletteProjection::Skeleton,
            "Hand",
            std::slice::from_ref(&bone),
        );
        (bone, child)
    });
    let mut evaluator = AnimationEvaluator::default();
    cx.update_window(h.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        h.view.update(cx, |view, cx| {
            view.editor
                .create_timeline_motion(view.editor.active_id().unwrap())
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);

        let mut present = |cx: &mut gpui_kit::App| {
            h.view.update(cx, |view, cx| {
                let (viewport, _, frame) = present_motion(view, cx, &mut evaluator);
                (
                    viewport,
                    frame,
                    view.editor.animation_object_overlay(viewport),
                )
            })
        };
        // Visibility and locks are document properties. Explicitly enter Setup
        // for each change, then check the same motion's newly presented frame.
        let set_state = |button: String, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            window.click("edit-setup", cx);
            window.render_frame(cx);
            window.click(button, cx);
            window.render_frame(cx);
            window.click("edit-function", cx);
            window.render_frame(cx);
            assert_eq!(
                h.view.read(cx).editor.edit_target(),
                zipzi_editor_core::EditTarget::Motion
            );
        };
        for (panel, prefix, object) in [
            (PanelKind::PartsTree, "parts", &part),
            (PanelKind::Deformers, "deformer", &deformer),
            (PanelKind::BoneTree, "bone", &bone),
        ] {
            h.view.update(cx, |view, cx| {
                view.dock.as_ref().unwrap().show(panel, None, window, cx);
            });
            window.render_frame(cx);
            window.click(format!("{prefix}-label-{}", object.id), cx);
            window.render_frame(cx);
            let selection = h.view.read(cx).editor.workspace_selection().to_vec();
            assert_eq!(selection, [object.clone()]);
            let (initial, _, _) = present(cx);
            let eye = format!("{prefix}-vis-{}", object.id);
            let lock = format!("{prefix}-lock-{}", object.id);
            set_state(eye.clone(), window, cx);
            assert!(
                !h.view
                    .read(cx)
                    .editor
                    .animation_content_valid(initial.content)
            );
            let (_, frame, overlay) = present(cx);
            if panel == PanelKind::BoneTree {
                assert!(overlay.bones.is_empty());
            } else {
                assert!(
                    !frame
                        .drawables
                        .iter()
                        .find(|d| d.id == mesh.id)
                        .unwrap()
                        .visible
                );
                assert!(
                    overlay
                        .deformers
                        .iter()
                        .all(|d| d.kind != ControlKind::Rotation)
                );
            }
            window.render_frame(cx);
            set_state(eye, window, cx);
            let (_, frame, overlay) = present(cx);
            assert!(
                frame
                    .drawables
                    .iter()
                    .find(|d| d.id == mesh.id)
                    .unwrap()
                    .visible
            );
            assert!(
                overlay
                    .deformers
                    .iter()
                    .any(|d| d.kind == ControlKind::Rotation)
            );
            assert_eq!(overlay.bones.len(), 2);
            if panel == PanelKind::BoneTree {
                assert!(overlay.feedback.bone_handle_restrictions.rotate.is_none());
            }
            window.render_frame(cx);

            set_state(lock.clone(), window, cx);
            let editor = &h.view.read(cx).editor;
            let doc = editor.document().unwrap();
            assert!(doc.object_state(object).explicit.locked);
            if panel == PanelKind::BoneTree {
                assert_eq!(doc.object_state(&child).locked_by, [bone.clone()]);
                let (visible, _, _) = present(cx);
                window.render_frame(cx);
                window.click(format!("bone-label-{}", child.id), cx);
                assert_eq!(
                    h.view
                        .read(cx)
                        .editor
                        .animation_object_overlay(visible)
                        .feedback
                        .bone_handle_restrictions
                        .rotate
                        .as_deref(),
                    Some("Hand is locked")
                );
                window.click(format!("bone-lock-{}", child.id), cx);
                window.click(format!("locate-state-source-{}", bone.id), cx);
            } else {
                assert!(doc.object_state(&mesh).locked());
            }
            window.render_frame(cx);
            set_state(lock, window, cx);
            h.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                let doc = view.editor.document().unwrap();
                assert!(doc.object_state(object).visible());
                assert!(!doc.object_state(object).locked());
                assert_eq!(view.editor.workspace_selection(), selection);
            });
        }
        h.view.update(cx, |view, cx| {
            view.editor.execute(EditorCommand::Undo).unwrap();
            assert!(view.editor.document().unwrap().object_state(&bone).locked());
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .object_state(&child)
                    .locked()
            );
            view.editor.execute(EditorCommand::Redo).unwrap();
            assert!(!view.editor.document().unwrap().object_state(&bone).locked());
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .object_state(&child)
                    .locked()
            );
            view.redraw(cx);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn motion_and_expression_rows_share_compact_height_at_every_ui_scale(cx: &mut TestAppContext) {
    use crate::settings::{Settings, UiScale};
    use gpui_kit::component::ThemeMode;
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    for scale in UiScale::ALL {
        cx.update_window(harness.window, |_, window, cx| {
            cx.update_global::<Settings, _>(|settings, _| settings.set_ui_scale(scale).unwrap());
            crate::theme::change(ThemeMode::Dark, cx);
            harness.view.update(cx, |view, cx| {
                view.run_command(CommandId::AnimationWorkspace, window, cx);
                cx.notify();
            });
            window.refresh();
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            for (kind, panel) in [
                (
                    "animation-motion",
                    zipzi_editor_core::PanelKind::AnimationMotions,
                ),
                (
                    "animation-expression",
                    zipzi_editor_core::PanelKind::AnimationExpressions,
                ),
            ] {
                super::animation::show_resource_panel(&harness, panel, window, cx);
                let height = window.find((kind, 0usize)).bounds().size.height.as_f32();
                assert!(
                    (height - 22. * scale.factor()).abs() <= 1.,
                    "{kind}: {height}"
                );
            }
        })
        .unwrap();
    }
}

fn reveal_property(
    window: &mut gpui_kit::Window,
    id: impl Into<gpui_kit::ElementId>,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::{InputEvent as _, ScrollDelta, ScrollEvent, point, px};
    let id = id.into();
    for _ in 0..30 {
        if window.try_find(id.clone()).is_some() {
            return;
        }
        window.dispatch_event(
            ScrollEvent {
                position: window.find("object-properties").bounds().center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-32.))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    }
    panic!("property was not reachable by scrolling: {id:?}");
}

#[gpui_kit::test]
fn double_click_play_restart_and_keyboard_browsing_preserve_transport_contract(
    cx: &mut TestAppContext,
) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        assert!(window.try_find(("animation-motion-play", 0usize)).is_none());
        window.click(("animation-motion", 0usize), cx);
        assert!(!harness.view.read(cx).editor.animation().unwrap().playing);
        window.double_click(("animation-motion", 0usize), cx);
        assert!(harness.view.read(cx).editor.animation().unwrap().playing);
        harness
            .view
            .update(cx, |view, _| view.editor.advance_animation_clock(0.75));
        let anchor = harness.view.read(cx).presentation.animation_anchor;
        window.click(("animation-motion", 0usize), cx);
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert!(animation.playing);
        assert_eq!(animation.time, 0.75);
        assert_eq!(harness.view.read(cx).presentation.animation_anchor, anchor);
        window.double_click(("animation-motion", 0usize), cx);
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert!(animation.playing, "double click restarts a playing motion");
        assert_eq!(animation.time, 0.);
        harness
            .view
            .update(cx, |view, _| view.editor.advance_animation_clock(0.5));
        window.press("space", cx);
        assert!(!harness.view.read(cx).editor.animation().unwrap().playing);
        window.click(("animation-motion", 0usize), cx);
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert!(!animation.playing);
        assert_eq!(animation.time, 0.5);
        window.double_click(("animation-motion", 0usize), cx);
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert!(animation.playing);
        assert_eq!(animation.time, 0.);
        window.press("down", cx);
        assert!(
            harness.view.read(cx).editor.animation().unwrap().playing,
            "browsing must not select"
        );
        window.press("enter", cx);
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert!(!animation.playing);
        assert_eq!(
            animation.motion.as_ref().unwrap().entry.clone(),
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .motion_resources()[1]
                .selection
                .entry
                .clone()
        );
        window.press("space", cx);
        assert!(harness.view.read(cx).editor.animation().unwrap().playing);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (0, 0)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn motion_groups_collapse_without_changing_selection(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        assert!(window.try_find("animation-motion-search").is_none());
        assert!(window.find("animation-motion-toolbar").visible());
        assert!(window.find("animation-motion-create").visible());
        assert!(window.try_find("animation-expression-search").is_none());
        window.click(("animation-motion", 0usize), cx);
        window.click(("animation-motion-group", 0usize), cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .find(("animation-motion-group-header", 0usize))
                .expanded(),
            Some(false)
        );
        assert!(
            window
                .try_find(("animation-motion-group-count", 0usize))
                .is_none()
        );
        assert!(window.try_find(("animation-motion", 0usize)).is_none());
        assert!(window.try_find(("animation-motion", 1usize)).is_none());
        assert!(window.find(("animation-motion", 2usize)).visible());
        let group_count = harness
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .motion_groups()
            .len();
        assert!(
            window
                .try_find(("animation-motion-group-header", group_count))
                .is_none()
        );
        assert!(window.find("animation-motion-root-drop").visible());
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert_eq!(
            animation.motion.as_ref().unwrap().entry.clone(),
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .motion_resources()[0]
                .selection
                .entry
                .clone()
        );
        assert!(!animation.playing);
        window.click(("animation-motion-group", 0usize), cx);
        window.render_frame(cx);
        assert!(window.find(("animation-motion", 0usize)).visible());
        assert!(window.find(("animation-motion", 1usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn expression_rows_show_active_icon_at_the_end_and_clear_without_editing(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        super::animation::click_expression(&harness, window, 0, cx);
        window.render_frame(cx);
        assert!(
            window
                .try_find(("animation-expression-status", 0usize))
                .is_none()
        );
        assert!(window.try_find("animation-expression-feedback").is_none());
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::PlayPause, window, cx);
        });
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.editor.advance_animation_clock(0.5);
            let request = view.editor.animation_request().unwrap();
            let frame = AnimationEvaluator::default()
                .evaluate(&request, |_, _| true)
                .unwrap();
            assert!(
                view.editor
                    .present_animation(frame.identity, frame.snapshot)
            );
            view.notify_animation(cx);
        });
        window.render_frame(cx);
        assert!(
            window
                .try_find(("animation-expression-status", 0usize))
                .is_none()
        );
        assert!(window.try_find("animation-expression-feedback").is_none());
        assert_eq!(
            harness
                .view
                .read(cx)
                .displayed_animation()
                .unwrap()
                .active_expressions
                .len(),
            1
        );
        let row = window.find(("animation-expression", 0usize)).bounds();
        let active = window
            .find(("animation-expression-active", 0usize))
            .bounds();
        assert!(active.center().x > row.center().x);
        assert!(active.right() <= row.right());
        assert!(window.find("animation-clear-expression").visible());
        window.click("animation-clear-expression", cx);
        let animation = harness.view.read(cx).editor.animation().unwrap();
        assert!(animation.playing);
        assert_eq!(animation.time, 0.5);
        assert!(animation.expressions.is_empty());
        assert!(animation.expression.is_none());
        assert!(!harness.view.read(cx).editor.document().unwrap().modified());
    })
    .unwrap();
}

#[gpui_kit::test]
fn motion_group_folding_is_restored_per_document(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    let original = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion-group", 0usize), cx);
        harness.view.update(cx, |view, cx| {
            view.editor.new_document().unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(
            window
                .try_find(("animation-motion-group", 0usize))
                .is_none()
        );
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor.activate(original).unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window
                .find(("animation-motion-group-header", 0usize))
                .expanded(),
            Some(false)
        );
        assert!(window.try_find(("animation-motion", 0usize)).is_none());
        assert!(window.find(("animation-motion", 2usize)).visible());
        super::animation::show_resource_panel(
            &harness,
            zipzi_editor_core::PanelKind::AnimationExpressions,
            window,
            cx,
        );
        assert!(window.find(("animation-expression", 0usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn properties_follow_registration_and_expression_without_authoring_edits(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        window.resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(1500.)));
        crate::workspace::choose_layout(window, "layout-default", cx);
        harness.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().show(
                zipzi_editor_core::PanelKind::Properties,
                None,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        reveal_property(window, "property-group-$details", cx);
        window.click("property-group-$details", cx);
        window.render_frame(cx);
        assert_eq!(window.find("property-title-name").label(), Some("Once"));
        reveal_property(window, "animation-property-registration", cx);
        assert_eq!(
            window.find("animation-property-registration").label(),
            Some("Idle [1]")
        );

        window.click(("animation-motion", 1usize), cx);
        window.render_frame(cx);
        reveal_property(window, "animation-property-registration", cx);
        assert_eq!(
            window.find("animation-property-registration").label(),
            Some("Idle [2]")
        );

        super::animation::click_expression(&harness, window, 0, cx);
        window.render_frame(cx);
        reveal_property(window, "animation-property-expression", cx);
        assert_eq!(
            window.find("animation-property-expression").label(),
            Some("Add")
        );
        reveal_property(window, ("animation-property-expression-entry", 0usize), cx);
        assert_eq!(
            window
                .find(("animation-property-expression-entry", 0usize))
                .label(),
            Some("Add · 0.3000")
        );
        window.click("animation-clear-expression", cx);
        window.render_frame(cx);
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .animation()
                .unwrap()
                .expression
                .is_none()
        );
        let document = harness.view.read(cx).editor.document().unwrap();
        assert_eq!(document.history_lengths(), (0, 0));
        assert!(!document.modified());
    })
    .unwrap();
}

#[gpui_kit::test]
fn physics_and_pose_inspect_presented_values_and_clear_on_document_switch(cx: &mut TestAppContext) {
    use zipzi_editor_core::PanelKind;
    let (document, assets) = document_fixture::combined_animation_document().unwrap();
    let catalog = document.animation_catalog();
    let output = catalog
        .parameters
        .iter()
        .find(|p| p.runtime_id == "ParamY")
        .unwrap()
        .id
        .clone();
    let zipzi_core::document::PosePartRef::Resolved { part_id } =
        &document.pose_definition().unwrap().groups[0].entries[0].part
    else {
        panic!("fixture must bind pose")
    };
    let part_id = part_id.clone();
    let pose_entry_id = document.pose_definition().unwrap().groups[0].entries[0]
        .id
        .clone();
    let pose_row = format!("animation-pose-part-{pose_entry_id}");
    let harness = setup_function_document(cx, document, assets);
    let original = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        harness.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().show(
                zipzi_editor_core::PanelKind::Properties,
                None,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        harness.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::AnimationPhysics, None, window, cx);
        });
        window.render_frame(cx);
        window.click(("physics-group-row", 0usize), cx);
        let (input_value, output_value, opacity) = harness.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::AnimationPhysics, None, window, cx);
            view.editor.seek_animation(original, 0.25).unwrap();
            view.editor
                .set_animation_preview_mode(
                    original,
                    zipzi_editor_core::AnimationPreviewMode::Result,
                )
                .unwrap();
            let request = view.editor.animation_request().unwrap();
            let frame = AnimationEvaluator::default()
                .evaluate(&request, |_, _| true)
                .unwrap();
            let values = (
                frame.snapshot.physics[0].inputs[0],
                frame.snapshot.parameters[&output],
                frame.snapshot.part_opacities[&part_id],
            );
            assert!(
                view.editor
                    .present_animation(frame.identity, frame.snapshot)
            );
            view.notify_animation(cx);
            values
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("animation-physics-fps").label(),
            Some("30.0 fps")
        );
        assert_eq!(
            window.find("animation-physics-input-0-0").label(),
            Some(crate::ui::slide_number_input::format_one_decimal(input_value as f64).as_str())
        );
        assert_eq!(
            window.find("animation-physics-output-0-0").label(),
            Some(crate::ui::slide_number_input::format_one_decimal(output_value as f64).as_str())
        );
        harness.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::AnimationPose, None, window, cx);
            view.run_command(CommandId::PlayPause, window, cx);
            view.editor.advance_animation_clock(0.5);
            view.notify_animation(cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("animation-pose-fade").label(), Some("0.500 s"));
        assert_eq!(
            window.find(pose_row.clone()).label(),
            Some(format!("{opacity:.4}").as_str()),
            "must retain presented frame while next frame is pending"
        );
        assert!(!harness.view.read(cx).editor.document().unwrap().modified());
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor.new_document().unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("animation-pose-empty").is_some());
        assert!(window.try_find(pose_row.clone()).is_none());
        harness.view.update(cx, |view, cx| {
            view.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::AnimationPhysics, None, window, cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("animation-physics-empty").is_some());
        assert!(window.try_find("animation-physics-input-0-0").is_none());
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .active_inspection()
                .unwrap()
                .object()
                .is_none()
        );
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor.activate(original).unwrap();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("animation-physics-empty").is_none());
        assert!(window.try_find("animation-physics-input-0-0").is_some());
        let view = harness.view.read(cx);
        let asset = view
            .editor
            .document()
            .unwrap()
            .physics_definition()
            .unwrap();
        assert_eq!(
            view.editor.active_inspection().unwrap().object().unwrap(),
            zipzi_editor_core::ObjectRef::new(
                zipzi_editor_core::ObjectKind::PhysicsGroup,
                asset.data.settings[0].id.clone()
            )
        );
        assert!(view.editor.animation().unwrap().motion.is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn inspector_commands_restore_separate_workspace_layouts(cx: &mut TestAppContext) {
    use zipzi_editor_core::PanelKind;
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::Pose, window, cx);
            let dock = view.dock.as_ref().unwrap();
            for kind in [
                PanelKind::Properties,
                PanelKind::AnimationPhysics,
                PanelKind::AnimationPose,
            ] {
                assert!(dock.contains(kind, cx));
            }
            for kind in [PanelKind::Pose] {
                assert!(!dock.contains(kind, cx));
            }
            view.run_command(CommandId::Properties, window, cx);
            assert!(
                !view
                    .dock
                    .as_ref()
                    .unwrap()
                    .contains(PanelKind::Properties, cx)
            );
        });
        window.render_frame(cx);
        crate::workspace::choose_layout(window, "layout-modeling", cx);
        window.render_frame(cx);
        let view = harness.view.read(cx);
        let dock = view.dock.as_ref().unwrap();
        assert!(dock.contains(PanelKind::Properties, cx));
        assert!(!dock.contains(PanelKind::AnimationPhysics, cx));
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            assert!(dock.contains(PanelKind::AnimationPhysics, cx));
            assert!(dock.contains(PanelKind::AnimationPose, cx));
            assert!(!dock.contains(PanelKind::Properties, cx));
            view.reset_layout(window, cx);
            let dock = view.dock.as_ref().unwrap();
            assert!(dock.contains(PanelKind::Properties, cx));
            assert!(dock.contains(PanelKind::AnimationPhysics, cx));
            assert!(!dock.contains(PanelKind::AnimationPose, cx));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn paused_expression_clicks_show_only_the_latest_expression_as_active(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    let mut evaluator = AnimationEvaluator::default();
    cx.update_window(harness.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        for selected in [0usize, 2, 1, 2] {
            super::animation::click_expression(&harness, window, selected, cx);
            harness.view.update(cx, |view, cx| {
                view.editor.invalidate_animation();
                let frame = evaluator
                    .evaluate(&view.editor.animation_request().unwrap(), |_, _| true)
                    .unwrap();
                assert!(
                    view.editor
                        .present_animation(frame.identity, frame.snapshot)
                );
                view.notify_animation(cx);
            });
            window.render_frame(cx);
            for index in 0..3usize {
                assert!(
                    window
                        .try_find(("animation-expression-status", index))
                        .is_none()
                );
                assert_eq!(
                    window
                        .try_find(("animation-expression-active", index))
                        .is_some(),
                    index == selected
                );
            }
            let view = harness.view.read(cx);
            let animation = view.editor.animation().unwrap();
            assert!(!animation.playing);
            assert_eq!(animation.time, 0.);
            assert_eq!(animation.expressions.len(), 1);
            assert_eq!(
                view.displayed_animation()
                    .unwrap()
                    .active_expressions
                    .as_slice(),
                std::slice::from_ref(animation.expression.as_ref().unwrap())
            );
            if selected == 2 {
                let parameter = &view.editor.document().unwrap().parameters()[0].id;
                assert!(
                    (view.displayed_animation().unwrap().parameters[parameter] - 0.8).abs() < 1e-6
                );
            }
        }
        window.click("animation-clear-expression", cx);
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .animation()
                .unwrap()
                .expressions
                .is_empty()
        );
        assert!(!harness.view.read(cx).editor.document().unwrap().modified());
    })
    .unwrap();
}

#[gpui_kit::test]
fn inspection_lock_keeps_motion_registration_and_sound(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let harness = setup_function_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, cx| {
        window.resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(1500.)));
        crate::workspace::choose_layout(window, "layout-default", cx);
        harness.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().show(
                zipzi_editor_core::PanelKind::Properties,
                None,
                window,
                cx,
            );
        });
        window.render_frame(cx);
        // The second registration proves the pin stores more than the clip ID.
        window.click(("animation-motion", 1usize), cx);
        window.render_frame(cx);
        window.click("property-inspection-lock", cx);
        reveal_property(window, "property-group-$details", cx);
        window.click("property-group-$details", cx);
        window.render_frame(cx);
        reveal_property(window, "animation-property-registration", cx);
        assert_eq!(
            window.find("animation-property-registration").label(),
            Some("Idle [2]")
        );
        for index in [0, 2] {
            harness.view.update(cx, |view, cx| {
                let motion = view.editor.document().unwrap().motion_resources()[index]
                    .selection
                    .clone();
                view.editor
                    .select_motion(view.editor.active_id().unwrap(), motion)
                    .unwrap();
                view.redraw(cx);
            });
            window.render_frame(cx);
            assert_eq!(window.find("property-title-name").label(), Some("Once"));
            reveal_property(window, "animation-property-registration", cx);
            assert_eq!(
                window.find("animation-property-registration").label(),
                Some("Idle [2]")
            );
            reveal_property(window, "animation-property-sound", cx);
            assert_eq!(
                window.find("animation-property-sound").label(),
                Some("test.wav")
            );
        }
        window.click("property-inspection-lock", cx);
        window.render_frame(cx);
        assert_eq!(window.find("property-title-name").label(), Some("Loop"));
        reveal_property(window, "animation-property-registration", cx);
        assert_eq!(
            window.find("animation-property-registration").label(),
            Some("Ungrouped")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn motion_group_titles_show_unnamed_and_empty_groups_and_align_left_at_all_scales(
    cx: &mut TestAppContext,
) {
    use crate::settings::{Settings, UiScale};
    use gpui_kit::{ScrollDelta, point, px};
    use zipzi_core::document::MotionEdit;
    let (mut document, assets) = document_fixture::animation_document().unwrap();
    let plan = document
        .plan_motion_authoring(MotionEdit::RenameGroup {
            id: document.motion_groups()[0].id.clone(),
            name: "  ".into(),
        })
        .unwrap();
    document.execute_motion_authoring(&plan).unwrap();
    for i in 0..24 {
        let plan = document
            .plan_motion_authoring(MotionEdit::CreateGroup {
                id: uuid::Uuid::new_v4().to_string(),
                name: if i == 0 {
                    "Empty group with a very long name that must remain left aligned".into()
                } else {
                    format!("Empty {i}")
                },
            })
            .unwrap();
        document.execute_motion_authoring(&plan).unwrap();
    }
    let group_count = document.motion_groups().len();
    let h = setup_function_document(cx, document, assets);
    for scale in UiScale::ALL {
        cx.update_window(h.window, |_, window, cx| {
            cx.update_global::<Settings, _>(|s, _| s.set_ui_scale(scale).unwrap());
            crate::theme::change(gpui_kit::component::ThemeMode::Dark, cx);
            crate::workspace::choose_layout(window, "layout-default", cx);
            window.render_frame(cx);
            window.scroll(
                "animation-motion-list",
                ScrollDelta::Pixels(point(px(0.), px(10000.))),
                cx,
            );
            let root_drop = window.find("animation-motion-root-drop");
            assert!(root_drop.visible());
            let root_bounds = root_drop.bounds();
            assert!(window.find("animation-motion-list").bounds().bottom() <= root_bounds.top());
            assert_eq!(
                window.find(("animation-motion-group-name", 0usize)).label(),
                Some("Unnamed group")
            );
            assert!(
                window
                    .try_find(("animation-motion-group-count", 1usize))
                    .is_none()
            );
            for i in [0usize, 1] {
                let header = window.find(("animation-motion-group-header", i)).bounds();
                let button = window.find(("animation-motion-group-name", i)).bounds();
                let label = window.find(("animation-motion-group-label", i)).bounds();
                assert!((header.size.height.as_f32() - 22. * scale.factor()).abs() <= 0.5);
                assert!(label.left() - button.left() <= px(32. * scale.factor()));
                assert!(label.right() <= button.right());
                assert!(button.top() >= header.top() && button.bottom() <= header.bottom());
            }
            window.scroll(
                "animation-motion-list",
                ScrollDelta::Pixels(point(px(0.), px(-10000.))),
                cx,
            );
            let last = window.find(("animation-motion-group-header", group_count - 1));
            assert!(last.visible());
            assert!((last.bounds().size.height.as_f32() - 22. * scale.factor()).abs() <= 0.5);
            assert!(last.bounds().bottom() <= root_bounds.top());
            assert_eq!(
                window.find("animation-motion-root-drop").bounds(),
                root_bounds
            );
        })
        .unwrap();
        cx.run_until_parked();
    }
}
