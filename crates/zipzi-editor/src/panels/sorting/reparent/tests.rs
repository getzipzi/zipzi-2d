use super::{
    AuthoringContext, DropPosition, Duration, ObjectKind, ObjectRef, PaletteMove,
    PaletteProjection, ReparentReview, Scope,
};
use crate::headless_tests::{Harness, document_fixture, setup_with_document};
use gpui_kit::component::WindowExt;
use gpui_kit::{AppContext as _, Entity};
use gpui_kit::{
    MouseButton, TestAppContext,
    test::{ClickOptions, TestWindowExt},
};
fn object(n: u128) -> ObjectRef {
    ObjectRef::new(ObjectKind::Bone, uuid::Uuid::from_u128(n).to_string())
}
fn setup(cx: &mut TestAppContext, driven: bool) -> (Harness, Vec<ObjectRef>) {
    let (d, assets) = document_fixture::sample_document_for_reparent(driven).unwrap();
    let sources = d
        .layers()
        .iter()
        .map(|l| ObjectRef::new(ObjectKind::Mesh, &l.id))
        .collect();
    let h = setup_with_document(cx, d, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update_window(h.window, |_, window, cx| {
        h.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().show(
                zipzi_editor_core::PanelKind::Deformers,
                None,
                window,
                cx,
            )
        });
    })
    .unwrap();
    cx.run_until_parked();
    (h, sources)
}
fn open(
    h: &Harness,
    sources: Vec<ObjectRef>,
    fixed: Option<PaletteMove>,
    cx: &mut TestAppContext,
) -> Entity<ReparentReview> {
    let v = cx
        .update_window(h.window, |_, window, cx| {
            let state = h.view.read(cx);
            ReparentReview::open(
                h.view.downgrade(),
                state.editor.active_id().unwrap(),
                AuthoringContext::capture(&state.editor).unwrap(),
                sources,
                fixed,
                window,
                cx,
            )
            .unwrap()
        })
        .unwrap();
    cx.update_window(h.window, |_, window, cx| {
        assert_eq!(v.read(cx).scope, Scope::ParameterDomain);
        assert_eq!(v.read(cx).tolerance[0].read(cx).value(), "0.001");
        window.render_frame(cx);
        window.click("reparent-absolute", cx);
        window.press("cmd-a", cx);
        window.input("0.001", cx);
    })
    .unwrap();
    settle(cx);
    v
}
fn request(source: ObjectRef, target: Option<ObjectRef>, position: DropPosition) -> PaletteMove {
    PaletteMove {
        projection: PaletteProjection::Deformation,
        sources: vec![source],
        target,
        position,
    }
}
fn settle(cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(160));
    cx.run_until_parked();
}
#[gpui_kit::test]
fn fine_tolerance_values_stay_visible_and_keyboard_steps_refresh_the_plan(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    let source = objects[0].clone();
    let review = open(
        &h,
        vec![source.clone()],
        Some(request(
            source,
            Some(objects[1].clone()),
            DropPosition::Before,
        )),
        cx,
    );
    cx.update_window(h.window, |_, window, cx| {
        window.blur(cx);
        window.render_frame(cx);
        for (field, label, value) in [
            ("reparent-absolute", "reparent.absolute", "0.001"),
            ("reparent-relative", "reparent.relative", "0.000001"),
        ] {
            assert_eq!(
                window
                    .within(field)
                    .find_by_label(crate::t!(label).as_ref())
                    .value(),
                Some(value)
            );
        }
        window.click("reparent-relative", cx);
        window.press("up", cx);
    })
    .unwrap();
    settle(cx);
    review.read_with(cx, |review, cx| {
        assert_eq!(review.tolerance[1].read(cx).value(), "0.0000011");
        let conversion = review
            .plan
            .as_ref()
            .unwrap()
            .scene()
            .outcome
            .conversion
            .as_ref()
            .unwrap();
        assert_eq!(
            conversion
                .report
                .reparent_guarantee
                .as_ref()
                .unwrap()
                .relative_tolerance,
            0.0000011
        );
    });
}

#[gpui_kit::test]
fn fixed_review_reports_native_proof_and_commits_once_with_selection_and_undo(
    cx: &mut TestAppContext,
) {
    let (h, objects) = setup(cx, false);
    let (history, selection, inspected, organization) = h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        (
            d.history_lengths(),
            d.context().selections.clone(),
            d.context().inspected.clone(),
            d.part_tree(),
        )
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("deformer-tree-search", cx);
        window.input("Source bone", cx);
    })
    .unwrap();
    settle(cx);
    let v = open(
        &h,
        vec![objects[0].clone()],
        Some(request(
            objects[0].clone(),
            Some(objects[1].clone()),
            DropPosition::Before,
        )),
        cx,
    );
    v.read_with(cx, |v, _| {
        assert!(v.plan.is_some(), "{:?}", v.reason);
        assert_eq!(v.plans_built.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(v.scope, Scope::ParameterDomain);
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-domain", cx)
    })
    .unwrap();
    settle(cx);
    v.read_with(cx, |v, _| {
        assert_eq!(
            v.plan
                .as_ref()
                .unwrap()
                .scene()
                .outcome
                .conversion
                .as_ref()
                .map(|outcome| &outcome.report)
                .unwrap()
                .reparent_guarantee
                .as_ref()
                .unwrap()
                .strategy,
            zipzi_contract::document::ReparentStrategy::PreserveParameterDomain
        );
    });
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.find("reparent-report").visible());
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            history
        );
        window.click("reparent-submit", cx);
    })
    .unwrap();
    settle(cx);
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (history.0 + 1, 0));
        assert_eq!(d.context().selections, selection);
        assert_eq!(d.context().inspected, inspected);
        assert_eq!(d.part_tree(), organization);
        assert_eq!(
            d.deformer_tree()
                .iter()
                .find(|n| n.id == object(502).id)
                .unwrap()
                .children
                .iter()
                .map(|n| n.id.clone())
                .collect::<Vec<_>>(),
            objects.iter().map(|o| o.id.clone()).collect::<Vec<_>>()
        );
    });
    cx.update_window(h.window, |_, window, cx| {
        assert_eq!(
            window.find("deformer-tree-search").value(),
            Some("Source bone")
        );
        assert_eq!(
            v.read(cx)
                .plans_built
                .load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        assert!(!window.has_active_dialog(cx));
        assert!(
            window
                .find(format!("deformer-item-Mesh:{}", objects[0].id))
                .visible()
        );
        h.view.update(cx, |v, cx| {
            let r = v.editor.execute(zipzi_editor_core::EditorCommand::Undo);
            v.complete_edit(r, cx);
        });
    })
    .unwrap();
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        (history.0, 1)
    );
}
#[gpui_kit::test]
fn full_domain_failure_requires_explicit_scope_change_before_submit(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, true);
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    let v = open(
        &h,
        vec![objects[0].clone()],
        Some(request(
            objects[0].clone(),
            Some(object(502)),
            DropPosition::Inside,
        )),
        cx,
    );
    v.read_with(cx, |v, _| {
        assert!(v.plan.is_none());
        assert!(v.reason.as_ref().unwrap().contains("full parameter range"));
        assert_eq!(v.scope, Scope::ParameterDomain);
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-submit", cx);
        assert!(window.has_active_dialog(cx));
        window.click("reparent-state", cx);
    })
    .unwrap();
    settle(cx);
    v.read_with(cx, |v, _| {
        assert!(v.plan.is_some(), "{:?}", v.reason);
        assert_eq!(v.scope, Scope::EditState);
        assert_eq!(v.plans_built.load(std::sync::atomic::Ordering::Relaxed), 2);
        assert_eq!(
            v.plan
                .as_ref()
                .unwrap()
                .scene()
                .outcome
                .conversion
                .as_ref()
                .map(|outcome| &outcome.report)
                .unwrap()
                .reparent_guarantee
                .as_ref()
                .unwrap()
                .strategy,
            zipzi_contract::document::ReparentStrategy::PreserveEditState
        );
    });
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        history
    );
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-submit", cx)
    })
    .unwrap();
    settle(cx);
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        (history.0 + 1, 0)
    );
}
#[gpui_kit::test]
fn destination_search_and_paint_never_plan_until_chosen_and_stale_preview_cancels(
    cx: &mut TestAppContext,
) {
    let (h, objects) = setup(cx, false);
    let v = open(&h, vec![objects[0].clone()], None, cx);
    assert_eq!(
        v.read_with(cx, |v, _| v
            .plans_built
            .load(std::sync::atomic::Ordering::Relaxed)),
        0
    );
    cx.update_window(h.window, |_, window, cx| {
        window.within("reparent-destination").click("input", cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        window.input("Destination bone", cx);
    })
    .unwrap();
    settle(cx);
    assert_eq!(
        v.read_with(cx, |v, _| v
            .plans_built
            .load(std::sync::atomic::Ordering::Relaxed)),
        0
    );
    cx.update_window(h.window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    settle(cx);
    let control = v.read_with(cx, |v, _| {
        assert!(v.plan.is_some(), "{:?}", v.reason);
        assert_eq!(v.plans_built.load(std::sync::atomic::Ordering::Relaxed), 1);
        v.control.clone()
    });
    for _ in 0..5 {
        cx.update_window(h.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        settle(cx);
    }
    assert_eq!(
        v.read_with(cx, |v, _| v
            .plans_built
            .load(std::sync::atomic::Ordering::Relaxed)),
        1
    );
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    h.view.update(cx, |v, cx| {
        v.editor
            .execute(zipzi_editor_core::EditorCommand::SetPreviewParameter {
                parameter_id: uuid::Uuid::from_u128(701).to_string(),
                value: 0.8,
            })
            .unwrap();
        v.redraw(cx);
    });
    settle(cx);
    assert!(control.is_cancelled());
    v.read_with(cx, |v, _| {
        assert!(v.plan.is_none());
        assert!(!v.working);
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-submit", cx);
        assert!(window.has_active_dialog(cx));
        window.click("reparent-cancel", cx);
    })
    .unwrap();
    settle(cx);
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        history
    );
}
#[gpui_kit::test]
fn cancelling_pending_conversion_preserves_redo_and_discards_result(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    h.view.update(cx, |v, cx| {
        let p = v
            .editor
            .document()
            .unwrap()
            .plan_palette_steps(PaletteProjection::Deformation, &[object(502)], false)
            .unwrap();
        v.editor
            .execute_palette_move(v.editor.active_id().unwrap(), &p)
            .unwrap();
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        v.redraw(cx);
    });
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    assert_eq!(history.1, 1);
    let v = cx
        .update_window(h.window, |_, window, cx| {
            let state = h.view.read(cx);
            let v = ReparentReview::open(
                h.view.downgrade(),
                state.editor.active_id().unwrap(),
                AuthoringContext::capture(&state.editor).unwrap(),
                vec![objects[0].clone()],
                Some(request(objects[0].clone(), None, DropPosition::Inside)),
                window,
                cx,
            )
            .unwrap();
            assert!(v.read(cx).working);
            window.render_frame(cx);
            window.click("reparent-cancel", cx);
            v
        })
        .unwrap();
    settle(cx);
    v.read_with(cx, |v, _| {
        assert!(v.control.is_cancelled());
        assert!(v.dialog.closed());
        assert!(v.plan.is_none());
    });
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        history
    );
}
#[gpui_kit::test]
fn deformation_root_drag_moves_immediately_and_supports_undo(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    cx.update_window(h.window, |_, window, cx| {
        let from = window
            .find(format!("deformer-item-Mesh:{}", objects[0].id))
            .bounds()
            .center();
        let to = window.find("deformer-tree-root-drop").bounds().center();
        window.drag(from, to, cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
    settle(cx);
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (history.0 + 1, 0));
        assert_eq!(
            d.object_details_json(&objects[0]).unwrap()["deformer_id"],
            ""
        );
    });
    h.view.update(cx, |v, cx| {
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        v.redraw(cx);
    });
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (history.0, 1));
        assert_eq!(
            d.object_details_json(&objects[0]).unwrap()["deformer_id"],
            object(501).id
        );
    });
    h.view.update(cx, |v, cx| {
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Redo)
            .unwrap();
        v.redraw(cx);
    });
    h.view.read_with(cx, |v, _| {
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .object_details_json(&objects[0])
                .unwrap()["deformer_id"],
            ""
        );
    });
}
#[gpui_kit::test]
fn mesh_drag_into_warp_preserves_rendered_positions_and_undo(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    let (warp, before, organization, history) = h.view.update(cx, |v, cx| {
        let document = v.editor.active_id().unwrap();
        let plan = v
            .editor
            .document()
            .unwrap()
            .plan_scene_object_creation(
                zipzi_editor_core::SceneObjectType::Warp,
                "Warp destination".into(),
                &[],
            )
            .unwrap();
        let warp = v
            .editor
            .execute_scene_object_creation(document, &plan)
            .unwrap()
            .suggested_selection[0]
            .clone();
        let before = v.editor.preview().unwrap().scene.runtime_frame;
        let d = v.editor.document().unwrap();
        let result = (warp, before, d.part_tree(), d.history_lengths());
        v.redraw(cx);
        result
    });
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        let from = window
            .find(format!("deformer-item-Mesh:{}", objects[0].id))
            .bounds()
            .center();
        let to = window
            .find(format!("deformer-item-WarpDeformer:{}", warp.id))
            .bounds()
            .center();
        window.drag(from, to, cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(!window.has_active_dialog(cx))
    })
    .unwrap();
    h.view.update(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (history.0 + 1, 0));
        assert_eq!(d.part_tree(), organization);
        assert_eq!(
            d.object_details_json(&objects[0]).unwrap()["deformer_id"],
            warp.id
        );
        let after = v.editor.preview().unwrap().scene.runtime_frame;
        for before in &before.drawables {
            let after = after.drawables.iter().find(|a| a.id == before.id).unwrap();
            assert_eq!(before.visible, after.visible);
            assert_eq!(before.uvs, after.uvs);
            for (a, b) in before.positions.iter().zip(&after.positions) {
                assert!((a.x - b.x).hypot(a.y - b.y) < 0.001, "{a:?} != {b:?}");
            }
        }
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .object_details_json(&objects[0])
                .unwrap()["deformer_id"],
            object(501).id
        );
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Redo)
            .unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .object_details_json(&objects[0])
                .unwrap()["deformer_id"],
            warp.id
        );
    });
}

#[gpui_kit::test]
fn mesh_drag_into_bone_preserves_rendered_positions_and_undo(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    let (before, organization, history) = h.view.update(cx, |v, _| {
        (
            v.editor.preview().unwrap().scene.runtime_frame,
            v.editor.part_tree(),
            v.editor.document().unwrap().history_lengths(),
        )
    });
    cx.update_window(h.window, |_, window, cx| {
        let from = window
            .find(format!("deformer-item-Mesh:{}", objects[0].id))
            .bounds()
            .center();
        let to = window
            .find(format!("deformer-item-Skeletal(Bone):{}", object(502).id))
            .bounds()
            .center();
        window.drag(from, to, cx);
    })
    .unwrap();
    settle(cx);
    h.view.update(cx, |v, cx| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (history.0 + 1, 0));
        assert_eq!(d.part_tree(), organization);
        assert_eq!(
            d.object_details_json(&objects[0]).unwrap()["deformer_id"],
            object(502).id
        );
        let after = v.editor.preview().unwrap().scene.runtime_frame;
        for before in &before.drawables {
            let after = after.drawables.iter().find(|a| a.id == before.id).unwrap();
            assert_eq!(before.visible, after.visible);
            assert_eq!(before.uvs, after.uvs);
            for (a, b) in before.positions.iter().zip(&after.positions) {
                assert!((a.x - b.x).hypot(a.y - b.y) < 0.001, "{a:?} != {b:?}");
            }
        }
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .object_details_json(&objects[0])
                .unwrap()["deformer_id"],
            object(501).id
        );
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Redo)
            .unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .object_details_json(&objects[0])
                .unwrap()["deformer_id"],
            object(502).id
        );
        v.redraw(cx);
    });
}

#[test]
fn localized_move_error_preserves_the_blocked_slots_and_warp_path() -> anyhow::Result<()> {
    use zipzi_editor_core::{Document, SceneObjectType as T};
    let mut doc = Document::new_blank()?;
    let mut create = |kind, name: &str, selection: &[ObjectRef]| -> anyhow::Result<ObjectRef> {
        let plan = doc.plan_scene_object_creation(kind, name.into(), selection)?;
        Ok(doc
            .execute_scene_object_creation(&plan)?
            .suggested_selection[0]
            .clone())
    };
    let warp = create(T::Warp, "Face", &[])?;
    let root = create(T::Bone, "Head", &[])?;
    let a = create(T::Slot, "A", std::slice::from_ref(&root))?;
    let b = create(T::Slot, "B", std::slice::from_ref(&root))?;
    let history = doc.history_lengths();
    let error = doc
        .plan_bone_reparent(root.clone(), Some(warp.clone()))
        .unwrap_err();
    let message = super::move_error(&error);
    let mut lines = message.lines();
    assert_eq!(
        lines.next(),
        Some(crate::t!("reparent.blocked_by_warp").as_ref())
    );
    let paths = lines.collect::<Vec<_>>();
    assert_eq!(paths.len(), 2, "{message}");
    for slot in [a, b] {
        let path = format!("slot {} -> {} -> {}", slot.id, root.id, warp.id);
        assert!(paths.contains(&path.as_str()), "{message}");
    }
    assert_eq!(doc.history_lengths(), history);
    Ok(())
}

#[test]
fn localized_move_error_preserves_motion_target_in_a_planning_error() {
    let path = "Motion jump -> Track turn -> hand · rotation";
    let status = zipzi_core::Status::error(
        "REPARENT_MOTION_SPACE",
        format!("{path}\nKeep the local axes."),
    );
    let expected = format!("{}\n{path}", crate::t!("reparent.motion_axes"));
    assert_eq!(super::move_error(&status.clone().into()), expected);
    let wrapped = zipzi_editor_core::AuthoringPlanningError::from_status(status);
    assert_eq!(super::move_error(&wrapped.into()), expected);
}

#[gpui_kit::test]
fn whole_bone_parent_drag_preserves_rendered_mesh_and_undo(cx: &mut TestAppContext) {
    let (h, _) = setup(cx, false);
    let warp = h.view.update(cx, |v, cx| {
        let document = v.editor.active_id().unwrap();
        let plan = v
            .editor
            .document()
            .unwrap()
            .plan_scene_object_creation(
                zipzi_editor_core::SceneObjectType::Warp,
                "Warp destination".into(),
                &[],
            )
            .unwrap();
        let warp = v
            .editor
            .execute_scene_object_creation(document, &plan)
            .unwrap()
            .suggested_selection[0]
            .clone();
        v.redraw(cx);
        warp
    });
    settle(cx);
    let (tree, original, history) = h.view.update(cx, |v, _| {
        (
            v.editor.deformer_tree(),
            v.editor.preview().unwrap().scene.runtime_frame,
            v.editor.document().unwrap().history_lengths(),
        )
    });
    for (step, (kind, target)) in [("WarpDeformer", warp), ("Skeletal(Bone)", object(502))]
        .into_iter()
        .enumerate()
    {
        cx.update_window(h.window, |_, window, cx| {
            let from = window
                .find(format!("deformer-item-Skeletal(Bone):{}", object(501).id))
                .bounds()
                .center();
            let to = window
                .find(format!("deformer-item-{kind}:{}", target.id))
                .bounds()
                .center();
            window.drag(from, to, cx);
        })
        .unwrap();
        settle(cx);
        h.view.update(cx, |v, _| {
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
            assert_eq!(
                v.editor.document().unwrap().history_lengths(),
                (history.0 + step + 1, 0)
            );
            assert_eq!(
                v.editor
                    .document()
                    .unwrap()
                    .object_details_json(&object(501))
                    .unwrap()["parent_id"],
                serde_json::json!({"kind":if target.kind == ObjectKind::Bone {"bone"} else {"warp"},"value":target.id})
            );
            let after = v.editor.preview().unwrap().scene.runtime_frame;
            for before in &original.drawables {
                let after = after.drawables.iter().find(|a| a.id == before.id).unwrap();
                assert_eq!(before.uvs, after.uvs);
                assert_eq!(before.visible, after.visible);
                for (a, b) in before.positions.iter().zip(&after.positions) {
                    assert!((a.x - b.x).hypot(a.y - b.y) < 0.001, "{a:?} != {b:?}");
                }
            }
        });
    }
    h.view.update(cx, |v, cx| {
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        assert_eq!(v.editor.deformer_tree(), tree);
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Redo)
            .unwrap();
        v.redraw(cx);
    });
}

#[gpui_kit::test]
fn deformation_move_to_menu_opens_searchable_preservation_review(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    cx.update_window(h.window, |_, window, cx| {
        window.click_with_options(
            format!("deformer-item-Mesh:{}", objects[0].id),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    })
    .unwrap();
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        let i = (0..24usize)
            .find(|i| {
                window
                    .within("popup-menu")
                    .try_find(*i)
                    .is_some_and(|e| e.label() == Some("Move to…"))
            })
            .expect("Move to menu");
        window.within("popup-menu").click(i, cx);
    })
    .unwrap();
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.has_active_dialog(cx));
        assert!(window.find("reparent-review").visible());
        window.click("reparent-cancel", cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn cross_parent_after_drag_moves_immediately_and_keeps_the_requested_anchor(
    cx: &mut TestAppContext,
) {
    let (h, objects) = setup(cx, false);
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    cx.update_window(h.window, |_, window, cx| {
        let from = window
            .find(format!("deformer-item-Mesh:{}", objects[0].id))
            .bounds()
            .center();
        let bounds = window
            .find(format!("deformer-item-Mesh:{}", objects[1].id))
            .bounds();
        window.drag(
            from,
            gpui_kit::point(bounds.center().x, bounds.bottom() - gpui_kit::px(2.)),
            cx,
        );
    })
    .unwrap();
    settle(cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
    settle(cx);
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (history.0 + 1, 0));
        assert_eq!(
            d.deformer_tree()
                .iter()
                .find(|n| n.id == object(502).id)
                .unwrap()
                .children
                .iter()
                .map(|n| n.id.clone())
                .collect::<Vec<_>>(),
            [objects[1].id.clone(), objects[0].id.clone()]
        );
    });
}

#[gpui_kit::test]
fn invalid_tolerance_cancels_the_old_worker_and_noop_move_preserves_redo(cx: &mut TestAppContext) {
    let (h, objects) = setup(cx, false);
    h.view.update(cx, |v, cx| {
        let p = v
            .editor
            .document()
            .unwrap()
            .plan_palette_steps(PaletteProjection::Deformation, &[object(502)], false)
            .unwrap();
        v.editor
            .execute_palette_move(v.editor.active_id().unwrap(), &p)
            .unwrap();
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        v.redraw(cx);
    });
    let history = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    let v = open(
        &h,
        vec![objects[0].clone()],
        Some(request(
            objects[0].clone(),
            Some(object(501)),
            DropPosition::Inside,
        )),
        cx,
    );
    v.read_with(cx, |v, _| {
        assert!(v.plan.is_none());
        assert!(v.reason.as_ref().unwrap().contains("Already"));
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-submit", cx);
        assert!(window.has_active_dialog(cx));
        window.click("reparent-cancel", cx);
    })
    .unwrap();
    settle(cx);
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        history
    );
    let v = open(
        &h,
        vec![objects[0].clone()],
        Some(request(
            objects[0].clone(),
            Some(object(502)),
            DropPosition::Inside,
        )),
        cx,
    );
    let control = v.read_with(cx, |v, _| v.control.clone());
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-absolute", cx);
        window.press("cmd-a", cx);
        window.input("NaN", cx);
    })
    .unwrap();
    settle(cx);
    assert!(control.is_cancelled());
    v.read_with(cx, |v, _| {
        assert!(v.plan.is_none());
        assert!(!v.working);
        assert!(v.reason.as_ref().unwrap().contains("finite"));
    });
    cx.update_window(h.window, |_, window, cx| {
        window.click("reparent-submit", cx);
        assert!(window.has_active_dialog(cx));
        window.press("escape", cx);
    })
    .unwrap();
    settle(cx);
    assert_eq!(
        h.view
            .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths()),
        history
    );
}
