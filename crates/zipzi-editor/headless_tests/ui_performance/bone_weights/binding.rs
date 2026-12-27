use super::*;
use crate::headless_tests::{Harness, click_popup_item};
use zipzi_editor_core::{EditTarget, ToolId};

fn unbound_mesh(cx: &mut TestAppContext) -> (Harness, String, String) {
    let (mut doc, assets) = document_fixture::alpha_document().unwrap();
    let path = doc.save(&assets.path().join("weights.zipzi")).unwrap().path;
    let state = doc.skeletal_document();
    let mesh = state.mesh(&state.mesh_order()[0]).unwrap().clone();
    let mut session = document_fixture::open_fixture(&path).unwrap();
    let bone = uuid::Uuid::new_v4().to_string();
    document_fixture::publish_fixture(&mut session, "New bone", |c| {
        c.create_bone(
            Some(mesh.part_id.clone().into()),
            Bone {
                id: bone.clone(),
                name: "Test".into(),
                parent_id: None,
                length: 40.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: BoneLocal {
                    x: 128.,
                    y: 128.,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    })
    .unwrap();
    document_fixture::save_fixture(&mut session, &path).unwrap();
    let mut doc = zipzi_editor_core::Document::open(&path).unwrap();
    doc.navigate(ObjectRef::new(ObjectKind::Mesh, &mesh.id))
        .unwrap();
    let h = setup_with_document(cx, doc, assets);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
    });
    present_canvas(&h, cx);
    (h, mesh.id, bone)
}

fn start_preview(h: &Harness, bone: &str, cx: &mut TestAppContext) {
    h.in_window(cx, |w, cx| {
        w.click("weight-bind", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::BoneTree, None, w, cx);
        });
        w.render_frame(cx);
        w.click(format!("bone-item-Skeletal(Bone):{bone}"), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).picked_binding_bones(), &[bone]);
        w.click("binding-preview", cx);
        w.render_frame(cx);
        assert!(
            h.editor(cx).previewing_skin_binding(),
            "{:?}",
            h.view.read(cx).feedback.error
        );
    });
    present_canvas(h, cx);
}

fn lock_bone(h: &Harness, bone: &str, cx: &mut TestAppContext) {
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(EditorCommand::SetObjectsLocked {
                    objects: vec![ObjectRef::new(ObjectKind::Bone, bone)],
                    locked: true,
                })
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
    });
}

fn check_manual_mesh_exit(h: &Harness, mesh: &str, cx: &mut TestAppContext) {
    h.in_window(cx, |w, cx| {
        w.click("tool_manual_mesh", cx);
        w.render_frame(cx);
        assert!(h.editor(cx).manual_active());
        assert!(!h.editor(cx).picking_weight_bones());
        assert!(!h.editor(cx).previewing_skin_binding());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(h.view.read(cx).feedback.error.is_none());
        assert!(!h.editor(cx).manual_active());
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
        assert!(
            h.document(cx)
                .skeletal_document()
                .geometry_skinning(mesh)
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn manual_mesh_leaves_follow_without_intercepting_escape(cx: &mut TestAppContext) {
    let (h, mesh, _) = unbound_mesh(cx);
    h.in_window(cx, |w, cx| {
        w.click("binding-follow", cx);
        w.render_frame(cx);
        assert!(h.editor(cx).picking_bone_follow());
    });
    check_manual_mesh_exit(&h, &mesh, cx);
}

#[gpui_kit::test]
fn manual_mesh_discards_binding_preview(cx: &mut TestAppContext) {
    let (h, mesh, bone) = unbound_mesh(cx);
    start_preview(&h, &bone, cx);
    check_manual_mesh_exit(&h, &mesh, cx);
}

#[gpui_kit::test]
fn switching_documents_clears_modeling_follow_selection(cx: &mut TestAppContext) {
    let (h, _, bone) = unbound_mesh(cx);
    h.in_window(cx, |w, cx| {
        w.click("binding-follow", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, _| {
            v.editor
                .execute(EditorCommand::SelectObjects(vec![ObjectRef::new(
                    ObjectKind::Bone,
                    &bone,
                )]))
                .unwrap();
            assert!(v.editor.bone_follow_move().is_some());
            let previous = v.editor.active_id().unwrap();
            v.editor.new_document().unwrap();
            v.editor.activate(previous).unwrap();
            assert!(!v.editor.picking_weight_bones());
        });
    });
}

#[gpui_kit::test]
fn follow_without_eligible_bones_is_disabled_in_toolbar_and_tree(cx: &mut TestAppContext) {
    let (h, mesh, bone) = unbound_mesh(cx);
    lock_bone(&h, &bone, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    h.in_window(cx, |w, cx| {
        assert_eq!(w.find("binding-follow").disabled(), Some(true));
        assert_ne!(w.find("weight-bind").disabled(), Some(true));
        w.click("tool_select", cx);
        w.render_frame(cx);
        w.right_click(format!("parts-item-Mesh:{mesh}"), cx);
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(160));
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let i = (0..48usize)
            .find(|i| {
                w.within("popup-menu")
                    .try_find(*i)
                    .is_some_and(|it| it.label().is_some_and(|s| s.contains("Follow bone")))
            })
            .unwrap();
        assert_eq!(w.within("popup-menu").find(i).disabled(), Some(true));
        click_popup_item(w, i, cx);
        assert_eq!(h.editor(cx).active_tool(), ToolId::Select);
        assert!(!h.editor(cx).picking_weight_bones());
        assert!(h.view.read(cx).feedback.error.is_none());
    });
}

#[gpui_kit::test]
fn preview_and_commit_keep_the_referenced_bone_locked(cx: &mut TestAppContext) {
    let (h, mesh, bone) = unbound_mesh(cx);
    lock_bone(&h, &bone, cx);
    let before = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    start_preview(&h, &bone, cx);
    let previewed = h.in_window(cx, |w, cx| {
        let previewed = h.editor(cx).overlay().weight_pies[0].position;
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (2, 0));
        let model = h.document(cx).skeletal_document();
        assert_eq!(model.bone(&bone), before.bone(&bone));
        assert!(
            h.document(cx)
                .object_state(&ObjectRef::new(ObjectKind::Bone, &bone))
                .locked()
        );
        assert!(
            model
                .geometry_skinning(&mesh)
                .unwrap()
                .references_bone(&bone)
        );
        previewed
    });
    present_canvas(&h, cx);
    h.in_window(cx, |_, cx| {
        assert_eq!(previewed, h.editor(cx).overlay().weight_pies[0].position);
    });
}

#[gpui_kit::test]
fn original_points_use_the_binding_preview_even_without_glue(cx: &mut TestAppContext) {
    let (h, _, bone) = unbound_mesh(cx);
    start_preview(&h, &bone, cx);
    let positions = |cx: &mut TestAppContext| {
        h.in_window(cx, |_, cx| {
            h.editor(cx)
                .overlay()
                .weight_pies
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>()
        })
    };
    let previewed = positions(cx);
    assert!(!previewed.is_empty());
    h.view.update(cx, |v, _| {
        v.editor
            .execute(EditorCommand::ToggleOriginalPoints)
            .unwrap()
    });
    present_canvas(&h, cx);
    assert_eq!(positions(cx), previewed);
}

#[gpui_kit::test]
fn locking_target_rejects_late_preview_and_requests_published_frame(cx: &mut TestAppContext) {
    let (h, mesh, bone) = unbound_mesh(cx);
    let rest = h
        .view
        .update(cx, |v, _| v.editor.preview().unwrap().scene.runtime_frame);
    start_preview(&h, &bone, cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(zipzi_editor_core::PanelKind::PartsTree, None, w, cx);
        });
        w.render_frame(cx);
        let late = h.view.update(cx, |v, _| {
            v.presentation.requests = Some(crate::preview::RequestSender::deferred());
            v.editor.preview().unwrap()
        });
        assert_eq!(
            late.scene.runtime_frame.drawables[0].positions,
            rest.drawables[0].positions
        );
        w.click(format!("parts-lock-{mesh}"), cx);
        h.view.update(cx, |v, _| {
            assert!(!v.editor.picking_weight_bones());
            assert!(!v.editor.present_frame(late.canvas.unwrap()));
            let fresh = v
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("lock should queue the published frame")
                .canvas
                .unwrap();
            assert_eq!(
                fresh.geometry.source.runtime_frame.drawables[0].positions,
                rest.drawables[0].positions
            );
            assert!(v.editor.present_frame(fresh));
            assert!(v.editor.overlay().weight_pies.is_empty());
        });
    });
}

fn animation_weights(rigid: bool, cx: &mut TestAppContext) -> Harness {
    use crate::headless_tests::canvas::common::present_motion;
    let (h, mesh, _, _) = enter_with_mesh(rigid, cx);
    let mut evaluator = zipzi_editor_core::AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        let doc = h.editor(cx).active_id().unwrap();
        h.view.update(cx, |v, cx| {
            v.editor.create_timeline_motion(doc).unwrap();
            v.editor.enter_setup_weights(doc).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Mesh, &mesh.id)])
                .unwrap();
            present_motion(v, cx, &mut evaluator);
        });
        w.render_frame(cx);
        w.click("tool_bone_weights", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).edit_target(),
            zipzi_editor_core::EditTarget::SetupWeights
        );
    });
    h
}

#[gpui_kit::test]
fn switching_documents_and_resuming_motion_cancel_animation_binding(cx: &mut TestAppContext) {
    let h = animation_weights(true, cx);
    h.in_window(cx, |w, cx| {
        let doc = h.editor(cx).active_id().unwrap();
        let history = h.document(cx).history_lengths();
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        h.view.update(cx, |v, cx| {
            v.editor.new_document().unwrap();
            v.editor.activate(doc).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), history);
        assert!(!h.editor(cx).picking_weight_bones());
        w.click("weight-bind", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).weight_binding_count(), Some(1));
        h.view.update(cx, |v, cx| {
            v.editor.resume_function(doc).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::Motion);
        assert!(!h.editor(cx).picking_weight_bones());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(h.view.read(cx).feedback.error.is_none());
        assert_eq!(h.document(cx).history_lengths(), history);
    });
}

#[gpui_kit::test]
fn animation_weights_reject_unbinding_even_through_the_command(cx: &mut TestAppContext) {
    let h = animation_weights(false, cx);
    h.in_window(cx, |w, cx| {
        assert_eq!(w.find("weight-unbind").disabled(), Some(true));
        let history = h.document(cx).history_lengths();
        h.view.update(cx, |v, _| {
            assert!(v.editor.execute(EditorCommand::UnbindSkinning).is_err());
            assert!(v.editor.bone_weight_controls().is_some());
        });
        assert_eq!(h.document(cx).history_lengths(), history);
    });
}
