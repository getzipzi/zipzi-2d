use super::super::{
    Harness,
    canvas::common::present_canvas,
    setup_with_document,
    slide_number_input::{press, release, slide},
};
use gpui_kit::{AppContext as _, TestAppContext, point, px, test::TestWindowExt};
use zipzi_editor_core::{Document, EditorCommand, ObjectKind, ObjectRef, PanelKind};

fn arm(cx: &mut TestAppContext, imported_ik: bool) -> (Harness, Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arm.json");
    let assets =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat/dating");
    std::fs::copy(
        assets.join("timed-tracks.atlas"),
        dir.path().join("arm.atlas"),
    )
    .unwrap();
    std::fs::copy(assets.join("tile.png"), dir.path().join("tile.png")).unwrap();
    std::fs::write(
        &path,
        r#"{
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"},{"name":"upper","parent":"root","length":40},
            {"name":"forearm","parent":"upper","x":40,"length":30,"rotation":-25},
            {"name":"control","parent":"root","x":10,"y":30}],
        "slots":[{"name":"track","bone":"root"}]
    }"#,
    )
    .unwrap();
    if imported_ik {
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        json["constraints"] = serde_json::json!([{"type":"ik","name":"arm IK","bones":["upper","forearm"],"target":"control","mix":0.65}]);
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    }
    let (doc, _) = Document::import_spine(&path).unwrap();
    let model = doc.skeletal_document();
    let bones = ["upper", "forearm", "control"]
        .iter()
        .map(|name| {
            model
                .bone_order()
                .iter()
                .find(|id| model.bone(id).unwrap().name == *name)
                .unwrap()
                .clone()
        })
        .collect();
    let slot = model.slot_order()[0].clone();
    (setup_with_document(cx, doc, dir), bones, slot)
}

#[gpui_kit::test]
fn constraint_workflow_skin_and_referenced_delete_are_undoable(cx: &mut TestAppContext) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let model = doc.skeletal_document();
    let id = model.skeletal_constraint_order()[0].clone();
    let skin = model.skin_order()[0].clone();
    let motion = model.motion_order()[0].clone();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    show(&h, PanelKind::Constraints, cx);
    let model = cx
        .update_window(h.window, |_, w, cx| {
            w.click(format!("Constraints-{id}"), cx);
            w.click("constraint-skins", cx);
            w.within("popup-menu").click(1usize, cx);
            let model = h
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .skeletal_document();
            assert!(model.skeletal_constraint(&id).unwrap().skin_required);
            assert!(
                model
                    .skin_record(&skin)
                    .unwrap()
                    .constraints
                    .as_ref()
                    .unwrap()
                    .contains(&id)
            );
            w.click(format!("delete-constraint-{id}"), cx);
            w.press("escape", cx);
            assert_eq!(
                h.view.read(cx).editor.document().unwrap().history_lengths(),
                (1, 0)
            );
            w.click(format!("delete-constraint-{id}"), cx);
            w.click("ok", cx);
            model
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        let edited = h
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .skeletal_document();
        assert!(edited.skeletal_constraint(&id).is_none());
        assert!(
            !edited
                .motion(&motion)
                .unwrap()
                .all_tracks()
                .any(|t| t.targets_constraint(&id))
        );
        assert!(
            !edited
                .skin_record(&skin)
                .unwrap()
                .constraints
                .iter()
                .flatten()
                .any(|c| c == &id)
        );
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            (2, 0)
        );
        h.view.update(cx, |view, cx| {
            view.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
        });
        let restored = h
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .skeletal_document();
        assert_eq!(restored.motion(&motion), model.motion(&motion));
        assert_eq!(restored.skin_record(&skin), model.skin_record(&skin));
        assert_eq!(
            restored.skeletal_constraint(&id),
            model.skeletal_constraint(&id)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn constraint_workflow_reorder_previews_hover_then_drops_once(cx: &mut TestAppContext) {
    let (h, _, _) = arm(cx, true);
    let ids = h.view.update(cx, |view, cx| {
        let doc = view.editor.document().unwrap();
        let model = doc.skeletal_document();
        let first = model.skeletal_constraint_order()[0].clone();
        let mut record = model.skeletal_constraint(&first).unwrap().clone();
        let mut ids = vec![first];
        for name in ["B", "C"] {
            record.name = name.into();
            record.id = uuid::Uuid::new_v4().to_string();
            ids.push(record.id.clone());
            view.editor
                .execute(EditorCommand::EditRig {
                    expected_revision: view.editor.document().unwrap().model_generation(),
                    edit: zipzi_sdk::RigEdit::CreateConstraint {
                        constraint: record.clone(),
                    },
                })
                .unwrap();
        }
        view.redraw(cx);
        ids
    });
    show(&h, PanelKind::Constraints, cx);
    for cancel in [true, false] {
        cx.update_window(h.window, |_, w, cx| {
            let pos = |w: &gpui_kit::Window, i: usize| {
                w.find(format!("Constraints-{}", ids[i])).bounds().center()
            };
            let start = pos(w, 0);
            press(w, start, cx);
            slide(w, start + point(px(6.), px(0.)), false, cx);
            for i in [1, 2] {
                slide(w, pos(w, i), false, cx);
                w.render_frame(cx);
                let view = h.view.read(cx);
                let draft = view
                    .constraint_order
                    .as_ref()
                    .expect("hover previews the new solve order");
                assert_eq!(draft.plan.solve_order()[i], ids[0]);
                assert_eq!(
                    view.editor
                        .document()
                        .unwrap()
                        .skeletal_document()
                        .skeletal_constraint_order(),
                    ids
                );
                assert_eq!(view.editor.document().unwrap().history_lengths(), (2, 0));
            }
            if cancel {
                w.press("escape", cx);
            }
            release(w, pos(w, 2), cx);
        })
        .unwrap();
        cx.run_until_parked();
        h.view.read_with(cx, |view, _| {
            assert!(view.constraint_order.is_none());
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (if cancel { 2 } else { 3 }, 0));
            if !cancel {
                assert_eq!(
                    doc.skeletal_document().skeletal_constraint_order()[2],
                    ids[0]
                );
            }
        });
    }
}

#[gpui_kit::test]
fn constraint_workflow_mix_scrub_previews_pose_and_keeps_one_undo(cx: &mut TestAppContext) {
    let (h, bones, _) = arm(cx, true);
    let id = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()[0]
            .clone()
    });
    show(&h, PanelKind::Constraints, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click(format!("Constraints-{id}"), cx)
    })
    .unwrap();
    super::super::properties::show(&h, "property-input-mix", cx);
    let sample = |cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            let m = doc.skeletal_document();
            (
                m.skeletal_constraint(&id).unwrap().setup
                    [&zipzi_core::skeleton::ConstraintChannel::Mix],
                zipzi_core::evaluation::bone_world_at(&m, &bones[1], &Default::default())
                    .unwrap()
                    .unwrap()
                    .origin,
                doc.history_lengths(),
            )
        })
    };
    let initial = sample(cx);
    for cancel in [true, false] {
        let start = cx
            .update_window(h.window, |_, w, cx| {
                let start = w
                    .within("property-input-mix")
                    .find("slide-number-input")
                    .bounds()
                    .center();
                w.render_frame(cx);
                press(w, start, cx);
                start
            })
            .unwrap();
        let mut prev = initial;
        for delta in [8., 16., 24.] {
            cx.update_window(h.window, |_, w, cx| {
                slide(w, start + point(px(delta), px(0.)), false, cx);
                w.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
            let next = sample(cx);
            assert_ne!(
                prev.0,
                next.0,
                "mix at delta {delta}: {:?}",
                h.view.read_with(cx, |v, _| (
                    v.edit_error.clone(),
                    v.editor.document().unwrap().has_pending_edit()
                ))
            );
            assert_ne!(prev.1, next.1);
            assert_eq!(next.2, (0, 0));
            prev = next;
        }
        cx.update_window(h.window, |_, w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, start + point(px(24.), px(0.)), cx);
        })
        .unwrap();
        cx.run_until_parked();
        if cancel {
            assert_eq!(sample(cx), initial);
        } else {
            assert_eq!(sample(cx).2, (1, 0));
        }
    }
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
        })
    })
    .unwrap();
    assert_eq!(sample(cx).0, initial.0);
}

fn show(h: &Harness, panel: PanelKind, cx: &mut TestAppContext) {
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock.as_ref().unwrap().show(panel, None, w, cx)
        });
        w.render_frame(cx);
    })
    .unwrap();
}

fn menu(h: &Harness, solver: usize, cx: &mut TestAppContext) {
    show(h, PanelKind::Constraints, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("constraints-create", cx);
        w.render_frame(cx);
        w.within("popup-menu").click(solver, cx);
        w.render_frame(cx);
        assert!(h.view.read(cx).constraint_draft().is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn constraint_workflow_ik_from_forearm_previews_cancels_and_undoes_target_together(
    cx: &mut TestAppContext,
) {
    let (h, bones, _) = arm(cx, false);
    show(&h, PanelKind::BoneTree, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click(format!("bone-label-{}", bones[1]), cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .context()
                .selections,
            [ObjectRef::new(ObjectKind::Bone, &bones[1])]
        );
    })
    .unwrap();
    let wrist = h.view.read_with(cx, |view, _| {
        let model = view.editor.document().unwrap().skeletal_document();
        let bone = model.bone(&bones[1]).unwrap();
        zipzi_core::evaluation::bone_world_at(&model, &bones[1], &Default::default())
            .unwrap()
            .unwrap()
            .point([f64::from(bone.length), 0.])
    });
    for commit in [false, true] {
        menu(&h, 0, cx);
        cx.update_window(h.window, |_, w, cx| {
            w.click("constraint-add-parent", cx);
            w.render_frame(cx);
        })
        .unwrap();
        present_canvas(&h, cx);
        cx.update_window(h.window, |_, w, cx| {
            let view = h.view.read(cx);
            let frame = view.modeling_frame_for(view.viewport_slots[0]).unwrap();
            let doc = view.editor.document().unwrap();
            let overlay = view.constraint_draft().unwrap().overlay(doc, &frame.canvas);
            let driven: Vec<_> = overlay.bones.iter().filter(|b| b.selected).collect();
            assert_eq!(driven.len(), 2);
            let lower = driven[1];
            let local = point(
                px((lower.origin.x + lower.tip.x) / 2.),
                px((lower.origin.y + lower.tip.y) / 2.),
            );
            let position = w.find("canvas-body").bounds().origin + local;
            press(w, position, cx);
            slide(w, position + point(px(8.), px(8.)), false, cx);
            release(w, position + point(px(8.), px(8.)), cx);
            w.render_frame(cx);
            let view = h.view.read(cx);
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (0, 0));
            let frame = view.modeling_frame_for(view.viewport_slots[0]).unwrap();
            let preview = view.constraint_draft().unwrap().overlay(doc, &frame.canvas);
            assert_eq!(preview.bones.len(), overlay.bones.len() + 1);
            assert_eq!(doc.context().selection.as_ref().unwrap().id, bones[1]);
            if commit {
                w.click("constraint-next", cx);
            } else {
                w.press("escape", cx);
            }
            w.render_frame(cx);
            assert!(h.view.read(cx).constraint_draft().is_none());
        })
        .unwrap();
    }
    cx.update_window(h.window, |_, w, cx| {
        let doc = h.view.read(cx).editor.document().unwrap();
        let model = doc.skeletal_document();
        assert_eq!(doc.history_lengths(), (1, 0));
        let c = model
            .skeletal_constraint(&model.skeletal_constraint_order()[0])
            .unwrap();
        assert_eq!(c.bones, bones[..2]);
        let target = c.target.clone();
        assert_eq!(model.bone(&target).unwrap().length, 0.);
        let control = zipzi_core::evaluation::bone_world_at(&model, &target, &Default::default())
            .unwrap()
            .unwrap()
            .origin;
        assert!((control[0] - wrist[0]).hypot(control[1] - wrist[1]) < 1e-4);
        assert_eq!(
            model.bone(&target).unwrap().parent_id,
            model.bone(&bones[0]).unwrap().parent_id
        );
        assert_eq!(
            c.setup[&zipzi_core::skeleton::ConstraintChannel::BendPositive],
            0.
        );
        w.press("secondary-z", cx);
        let model = h
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .skeletal_document();
        assert!(model.skeletal_constraint_order().is_empty() && model.bone(&target).is_none());
        w.press("secondary-shift-z", cx);
        assert!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .skeletal_document()
                .bone(&target)
                .is_some()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn constraint_workflow_retarget_imported_ik_and_undo_keeps_setup_and_identity(
    cx: &mut TestAppContext,
) {
    let (h, bones, _) = arm(cx, true);
    let before = h.view.read_with(cx, |view, _| {
        let model = view.editor.document().unwrap().skeletal_document();
        model
            .skeletal_constraint(&model.skeletal_constraint_order()[0])
            .unwrap()
            .clone()
    });
    for save in [false, true] {
        show(&h, PanelKind::Constraints, cx);
        cx.update_window(h.window, |_, w, cx| {
            w.click(format!("Constraints-{}", before.id), cx);
            w.render_frame(cx);
            w.click("edit-constraint-references", cx);
            w.click("constraint-target", cx);
        })
        .unwrap();
        show(&h, PanelKind::BoneTree, cx);
        cx.update_window(h.window, |_, w, cx| {
            // An IK-chain target is rejected. Choosing its final bone requests a new control.
            w.click(format!("bone-label-{}", bones[0]), cx);
            assert!(w.try_find("constraint-next").is_none());
            w.click(format!("bone-label-{}", bones[1]), cx);
            assert!(w.find("constraint-next").visible());
            if save {
                w.click("constraint-next", cx);
            } else {
                w.click("constraint-cancel", cx);
            }
            let doc = h.view.read(cx).editor.document().unwrap();
            let model = doc.skeletal_document();
            let after = model.skeletal_constraint(&before.id).unwrap();
            assert_eq!(doc.history_lengths(), (usize::from(save), 0));
            assert_eq!(after.setup, before.setup);
            assert_eq!(after.target != before.target, save);
            if save {
                assert_eq!(
                    model.skeletal_constraint_order(),
                    std::slice::from_ref(&before.id)
                );
                w.press("secondary-z", cx);
                let model = h
                    .view
                    .read(cx)
                    .editor
                    .document()
                    .unwrap()
                    .skeletal_document();
                assert_eq!(model.skeletal_constraint(&before.id).unwrap(), &before);
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn constraint_workflow_ik_reuses_target_or_places_control_at_clicked_position(
    cx: &mut TestAppContext,
) {
    let (h, bones, _) = arm(cx, false);
    for reuse in [true, false] {
        show(&h, PanelKind::BoneTree, cx);
        cx.update_window(h.window, |_, w, cx| {
            w.click(format!("bone-label-{}", bones[1]), cx)
        })
        .unwrap();
        menu(&h, 0, cx);
        show(&h, PanelKind::BoneTree, cx);
        present_canvas(&h, cx);
        cx.update_window(h.window, |_, w, cx| {
            let expected = if reuse {
                w.click(format!("bone-label-{}", bones[2]), cx);
                None
            } else {
                let local = zipzi_editor_core::ViewportPoint { x: 34., y: 48. };
                let view = h.view.read(cx);
                let frame = &view
                    .modeling_frame_for(view.viewport_slots[0])
                    .unwrap()
                    .canvas;
                assert!(
                    view.editor
                        .constraint_pick_objects(local, frame.version)
                        .is_empty()
                );
                let expected = frame.transform.to_model(local);
                let at = w.find("canvas-body").bounds().origin + point(px(local.x), px(local.y));
                press(w, at, cx);
                release(w, at, cx);
                Some(expected)
            };
            w.press("enter", cx);
            let doc = h.view.read(cx).editor.document().unwrap();
            let model = doc.skeletal_document();
            let record = model
                .skeletal_constraint(model.skeletal_constraint_order().last().unwrap())
                .unwrap();
            assert_eq!(record.bones, [bones[1].clone()]);
            if let Some(at) = expected {
                let control = zipzi_core::evaluation::bone_world_at(
                    &model,
                    &record.target,
                    &Default::default(),
                )
                .unwrap()
                .unwrap()
                .origin;
                assert!((control[0] - f64::from(at.x)).hypot(control[1] - f64::from(at.y)) < 1e-4);
            } else {
                assert_eq!(record.target, bones[2]);
            }
            assert_eq!(model.bone_order().len(), if reuse { 4 } else { 5 });
            w.press("secondary-z", cx);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn constraint_workflow_from_empty_selection_picks_ordered_bones_and_references(
    cx: &mut TestAppContext,
) {
    let (h, bones, slot) = arm(cx, false);
    for solver in 1..=3 {
        h.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::SelectObjects(vec![]))
                .unwrap();
            view.redraw(cx);
        });
        menu(&h, solver, cx);
        show(&h, PanelKind::BoneTree, cx);
        present_canvas(&h, cx);
        cx.update_window(h.window, |_, w, cx| {
            w.click(format!("bone-label-{}", bones[0]), cx);
            if solver < 3 {
                let view = h.view.read(cx);
                let model = view.editor.document().unwrap().skeletal_document();
                let before = model.bone(&bones[1]).unwrap().clone();
                let world =
                    zipzi_core::evaluation::bone_world_at(&model, &bones[1], &Default::default())
                        .unwrap()
                        .unwrap();
                let [x, y] = world.point([f64::from(before.length) / 2., 0.]);
                let frame = view.modeling_frame_for(view.viewport_slots[0]).unwrap();
                let screen = frame
                    .canvas
                    .transform
                    .to_viewport(zipzi_editor_core::ModelPoint {
                        x: x as f32,
                        y: y as f32,
                    });
                let position =
                    w.find("canvas-body").bounds().origin + point(px(screen.x), px(screen.y));
                for count in [2, 1, 2] {
                    press(w, position, cx);
                    slide(w, position + point(px(10.), px(4.)), false, cx);
                    release(w, position + point(px(10.), px(4.)), cx);
                    let view = h.view.read(cx);
                    let doc = view.editor.document().unwrap();
                    assert_eq!(
                        view.constraint_draft().unwrap().highlighted_objects().len(),
                        count
                    );
                    assert!(doc.context().selections.is_empty());
                    assert_eq!(doc.skeletal_document().bone(&bones[1]), Some(&before));
                }
                if solver == 2 {
                    w.click(format!("constraint-bone-{}--1", bones[1]), cx);
                }
            }
            w.click("constraint-next", cx);
            if solver < 3 {
                w.click(
                    format!("bone-label-{}", if solver == 1 { &bones[2] } else { &slot }),
                    cx,
                );
            }
            w.click("constraint-next", cx);
            w.render_frame(cx);
            let view = h.view.read(cx);
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (solver, 0));
            let model = doc.skeletal_document();
            let c = model
                .skeletal_constraint(model.skeletal_constraint_order().last().unwrap())
                .unwrap();
            assert_eq!(
                c.target,
                match solver {
                    1 => &bones[2],
                    2 => &slot,
                    _ => &bones[0],
                }
                .as_str()
            );
            let expected = match solver {
                1 => bones[..2].to_vec(),
                2 => vec![bones[1].clone(), bones[0].clone()],
                _ => vec![bones[0].clone()],
            };
            assert_eq!(c.bones, expected);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn constraint_workflow_adds_timeline_channel_from_toolbar_and_locates_modeling(
    cx: &mut TestAppContext,
) {
    let (h, _, _) = arm(cx, true);
    cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.switch_workspace(zipzi_editor_core::WorkspaceKind::Animation, w, cx);
            let doc = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(doc, zipzi_editor_core::AnimationPreviewMode::Editing)
                .unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
    })
    .unwrap();
    show(&h, PanelKind::AnimationTimeline, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-add-constraint-channel", cx);
        w.within("popup-menu").hover(0usize, cx);
        w.within("submenu").within("popup-menu").click(0usize, cx);
        assert!(
            h.view
                .read(cx)
                .editor
                .timeline_projection()
                .unwrap()
                .tracks
                .values()
                .any(|t| matches!(
                    t.channel,
                    zipzi_editor_core::TimelineChannelId::Constraint {
                        channel: zipzi_core::skeleton::ConstraintChannel::Mix,
                        ..
                    }
                ))
        );
    })
    .unwrap();
    show(&h, PanelKind::Properties, cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("timeline-locate-constraint", cx);
        let v = h.view.read(cx);
        assert_eq!(
            v.editor.workspace(),
            zipzi_editor_core::WorkspaceKind::Modeling
        );
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .context()
                .inspected
                .as_ref()
                .unwrap()
                .kind,
            ObjectKind::RigConstraint
        );
    })
    .unwrap();
}
