use super::super::canvas::common::present_motion;
use super::super::{document_fixture, setup_with_document};
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{AppContext as _, Focusable as _, Modifiers, TestAppContext, point, px};
use zipzi_core::document::{MotionContainer, MotionEdit};
use zipzi_core::skeleton::{Bone, BoneChannel, BoneLocal};
use zipzi_editor_core::{
    AnimationEvaluator, Document, ModelPoint, ObjectKind, PanelKind, TimelineChannelId,
    TimelineRowId,
};

#[gpui_kit::test]
fn canvas_object_selection_reveals_its_timeline_row_without_changing_the_timeline_selection(
    cx: &mut TestAppContext,
) {
    let (mut document, assets) = document_fixture::rectangle_document(false).unwrap();
    let path = document
        .save(&assets.path().join("canvas-selection.zipzi"))
        .unwrap()
        .path;
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let mut session = document_fixture::open_fixture(&path).unwrap();
    document_fixture::publish_fixture(&mut session, "Animated bones", |edit| {
        edit.edit_motion(MotionEdit::Create {
            id: id(3),
            name: "Motion".into(),
            registration_id: id(4),
            destination: MotionContainer::Root,
        })?;
        for n in 0..10 {
            let bone = id(10 + n);
            edit.create_bone(
                id(903).into(),
                Bone {
                    id: bone.clone(),
                    name: if n == 9 {
                        "Canvas target".into()
                    } else {
                        format!("Other bone {n}")
                    },
                    parent_id: None,
                    length: 48.,
                    inherit: Default::default(),
                    setup: BoneLocal {
                        x: 64.,
                        y: if n == 9 { 128. } else { 32. },
                        ..Default::default()
                    },
                },
            )?;
            edit.edit_motion_curve(
                &id(3),
                zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                    bone,
                    channel: BoneChannel::Rotation,
                    track_id: id(20 + n),
                    key_id: id(30 + n),
                    time: 0.,
                    value: Some(0.),
                },
            )?;
        }
        Ok(())
    })
    .unwrap();
    document_fixture::save_fixture(&mut session, &path).unwrap();
    let h = setup_with_document(cx, Document::open(&path).unwrap(), assets);
    let target = document_fixture::object(ObjectKind::Bone, 19);
    let row = format!("timeline-row-{:?}", TimelineRowId::Object(target.clone()));
    let mut evaluator = AnimationEvaluator::default();
    let (click, mesh_click, selected) = cx
        .update_window(h.window, |_, window, cx| {
            window.activate_window();
            window.click("workspace-animation", cx);
            window.render_frame(cx);
            window.click(("animation-motion", 0usize), cx);
            window.render_frame(cx);
            let (click, mesh_click, selected) = h.view.update(cx, |view, cx| {
                let editor = &mut view.editor;
                let document = editor.active_id().unwrap();
                let initial_row = editor
                    .timeline_rows()
                    .unwrap()
                    .iter()
                    .find(|row| !row.keys.is_empty())
                    .unwrap();
                let selected = (initial_row.id.clone(), initial_row.keys[0].clone());
                editor.seek_timeline(document, 0.5).unwrap();
                editor
                    .update_timeline_view(document, |state| {
                        state.channels.insert(selected.0.clone());
                        state.keys.insert(selected.1.clone());
                        state.time_range = (0.25, 0.75);
                    })
                    .unwrap();
                let (_, transform, _) = present_motion(view, cx, &mut evaluator);
                let joint = transform.to_viewport(ModelPoint { x: 64., y: 128. });
                let mesh = transform.to_viewport(ModelPoint { x: 156., y: 138. });
                (
                    point(px(joint.x), px(joint.y)),
                    point(px(mesh.x), px(mesh.y)),
                    selected,
                )
            });
            window.render_frame(cx);
            assert!(window.try_find(row.clone()).is_none());
            window.click_at("canvas-body", click, cx);
            window.render_frame(cx);
            (click, mesh_click, selected)
        })
        .unwrap();
    cx.run_until_parked();

    let scroll = cx
        .update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            let view = h.view.read(cx);
            assert_eq!(
                view.editor.workspace_selection(),
                std::slice::from_ref(&target)
            );
            let state = view.editor.timeline_view().unwrap();
            let graph = window.find("timeline-rows").bounds();
            let located = window.find(row.clone()).bounds();
            assert!((located.bottom() - graph.bottom()).abs() <= px(1.));
            assert_eq!(state.channels, [selected.0].into());
            assert_eq!(state.keys, [selected.1].into());
            assert_eq!(state.time_range, (0.25, 0.75));
            assert_eq!(view.editor.animation().unwrap().edit_time, 0.5);
            assert!(
                view.dock
                    .as_ref()
                    .unwrap()
                    .active_viewport()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
            assert!(state.reveal_row.is_none());
            assert!(state.scroll > 0.);
            let scroll = state.scroll;
            window.click_at("canvas-body", click, cx);
            window.render_frame(cx);
            scroll
        })
        .unwrap();
    cx.run_until_parked();

    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            let editor = &mut view.editor;
            assert_eq!(editor.timeline_view().unwrap().scroll, scroll);
            let document = editor.active_id().unwrap();
            editor.select_workspace_objects(document, vec![]).unwrap();
            editor
                .update_timeline_view(document, |state| {
                    state.search = "other bone".into();
                    state.scroll = 30.;
                })
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.click_with_options(
            "canvas-body",
            ClickOptions::new()
                .with_offset(click)
                .with_modifiers(Modifiers {
                    shift: true,
                    ..Default::default()
                }),
            cx,
        );
        window.render_frame(cx);
        assert!(window.try_find(row.clone()).is_none());
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.workspace_selection(), std::slice::from_ref(&target));
        let state = editor.timeline_view().unwrap();
        assert_eq!(state.search, "other bone");
        assert_eq!(state.scroll, 30.);
        assert!(state.reveal_row.is_none());
    })
    .unwrap();

    let mesh = document_fixture::object(ObjectKind::Mesh, 902);
    let mesh_row = TimelineRowId::Object(mesh.clone());
    let mesh_element = format!("timeline-row-{mesh_row:?}");
    for from_tree in [false, true] {
        cx.update_window(h.window, |_, window, cx| {
            h.view.update(cx, |view, cx| {
                let document = view.editor.active_id().unwrap();
                view.editor
                    .select_workspace_objects(document, vec![])
                    .unwrap();
                view.editor
                    .update_timeline_view(document, |state| {
                        state.search.clear();
                        state.scroll = 0.;
                    })
                    .unwrap();
                if from_tree {
                    view.dock
                        .as_ref()
                        .unwrap()
                        .show(PanelKind::PartsTree, None, window, cx);
                }
                view.redraw(cx);
            });
            window.render_frame(cx);
            assert!(window.try_find(mesh_element.clone()).is_none());
            if from_tree {
                let view = h.view.read(cx);
                let document = view.editor.active_id().unwrap();
                let parts = view.dock.as_ref().unwrap().part_tree.clone();
                parts.update(cx, |tree, cx| {
                    tree.locate_object(
                        document,
                        mesh.clone(),
                        crate::panels::RevealKind::Moved,
                        window,
                        cx,
                    );
                });
                window.render_frame(cx);
                window.click(format!("parts-label-{}", mesh.id), cx);
            } else {
                window.click_at("canvas-body", mesh_click, cx);
            }
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.workspace_selection(), std::slice::from_ref(&mesh));
            assert_eq!(editor.timeline_rows().unwrap().last().unwrap().id, mesh_row);
            assert!(
                !editor
                    .timeline_projection()
                    .unwrap()
                    .rows
                    .iter()
                    .any(|row| row.id == mesh_row)
            );
            assert!(editor.timeline_view().unwrap().scroll > 0.);
            assert!(window.find(mesh_element.clone()).visible());
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        })
        .unwrap();
    }

    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            let editor = &mut view.editor;
            let document = editor.active_id().unwrap();
            editor
                .navigate_timeline_view(document, (1., 1.5), 0.)
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        assert!(window.try_find(mesh_element.clone()).is_none());
        window.click("motion-key-mesh_local_x", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(mesh_element).visible());
        let editor = &h.view.read(cx).editor;
        let projection = editor.timeline_projection().unwrap();
        let channel = TimelineChannelId::MeshDeform(mesh.id);
        assert!(
            window
                .find(format!(
                    "timeline-row-{:?}",
                    TimelineRowId::Channel(channel.clone())
                ))
                .visible()
        );
        let track = &projection.tracks[&projection.channel(&channel).unwrap().tracks[0]];
        let key = &track.keys[0];
        let state = editor.timeline_view().unwrap();
        assert!(state.keys.contains(&key.reference));
        assert!((state.time_range.0..=state.time_range.1).contains(&key.time));
        assert_eq!(editor.animation().unwrap().edit_time, 0.5);
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    })
    .unwrap();
}
