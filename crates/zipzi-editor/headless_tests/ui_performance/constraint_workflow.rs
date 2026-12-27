use super::super::{
    Harness,
    canvas::common::present_canvas,
    setup_with_document,
    slide_number_input::{press, press_with_modifiers, release, slide},
};
use gpui_kit::{TestAppContext, point, px, test::TestWindowExt};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{Document, EditorCommand, ObjectKind, ObjectRef, PanelKind};

fn arm(cx: &mut TestAppContext, imported_ik: bool) -> (Harness, Vec<String>, String) {
    arm_with(cx, |json| {
        if imported_ik {
            json["constraints"] = serde_json::json!([{"type":"ik","name":"arm IK","bones":["upper","forearm"],"target":"control","mix":0.65}]);
        }
    })
}
fn arm_with(
    cx: &mut TestAppContext,
    tweak: impl FnOnce(&mut serde_json::Value),
) -> (Harness, Vec<String>, String) {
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
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    tweak(&mut json);
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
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
    let slot = model.slot_order().first().cloned().unwrap_or_default();
    (setup_with_document(cx, doc, dir), bones, slot)
}

#[gpui_kit::test]
fn constraint_checkbox_keeps_its_position_when_the_motion_key_button_appears(
    cx: &mut TestAppContext,
) {
    use zipzi_core::skeleton::ConstraintChannel;
    use zipzi_editor_core::TimelineChannelId;

    let (h, _, _) = arm(cx, true);
    h.in_window(cx, |w, cx| {
        crate::workspace::choose_layout(w, "layout-default", cx);
        let channel = h.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            let model = view.editor.document().unwrap().skeletal_document();
            let id = model.skeletal_constraint_order()[0].clone();
            view.editor
                .select_workspace_objects(
                    document,
                    vec![ObjectRef::new(ObjectKind::RigConstraint, &id)],
                )
                .unwrap();
            view.redraw(cx);
            TimelineChannelId::Property(StateProperty::Constraint {
                constraint: id,
                channel: ConstraintChannel::BendPositive,
            })
        });
        w.render_frame(cx);
        let checkbox = "property-toggle-bend_positive";
        let button = "motion-key-bend_positive";
        super::super::properties::reveal(w, checkbox, cx);
        let original = w.find(checkbox).bounds();
        assert!(w.try_find(button).is_none());

        h.view.update(cx, |view, cx| {
            let document = view.editor.active_id().unwrap();
            view.editor.create_timeline_motion(document).unwrap();
            view.editor
                .select_workspace_objects(document, vec![channel.object().unwrap()])
                .unwrap();
            view.redraw(cx);
        });
        w.render_frame(cx);
        super::super::properties::reveal(w, checkbox, cx);
        let bounds = w.find(checkbox).bounds();
        assert_eq!(bounds.left(), original.left());
        assert_eq!(bounds.size, original.size);
        assert!(w.find(button).bounds().right() <= bounds.left());
        for expected in [Some(true), None] {
            w.click(button, cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.motion_field_key_at_head(&channel), expected);
        }
    });
}

#[gpui_kit::test]
fn constraint_workflow_skin_and_referenced_delete_are_undoable(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let model = doc.skeletal_document();
    let id = model.skeletal_constraint_order()[0].clone();
    let skin = model.skin_order()[0].clone();
    let motion = model.motion_order()[0].clone();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    show(&h, PanelKind::Constraints, cx);
    let model = h.in_window(cx, |w, cx| {
        w.click(format!("Constraints-{id}"), cx);
        w.click("constraint-skins", cx);
        w.within("popup-menu").click(1usize, cx);
        let model = h.document(cx).skeletal_document();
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
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        model
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| w.click(format!("delete-constraint-{id}"), cx));
    cx.run_until_parked();
    h.in_window(cx, |w, cx| w.click("ok", cx));
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        let edited = h.document(cx).skeletal_document();
        assert!(
            edited.skeletal_constraint(&id).is_none(),
            "delete confirmation: {:?}",
            h.view.read(cx).feedback.error
        );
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
        assert_eq!(h.document(cx).history_lengths(), (2, 0));
        h.view.update(cx, |view, cx| {
            view.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
        });
        let restored = h.document(cx).skeletal_document();
        assert_eq!(restored.motion(&motion), model.motion(&motion));
        assert_eq!(restored.skin_record(&skin), model.skin_record(&skin));
        assert_eq!(
            restored.skeletal_constraint(&id),
            model.skeletal_constraint(&id)
        );
    });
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
        h.in_window(cx, |w, cx| {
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
                    .authoring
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
        });
        cx.run_until_parked();
        h.view.read_with(cx, |view, _| {
            assert!(view.authoring.constraint_order.is_none());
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
    scrub_constraint(cx, false)
}

#[gpui_kit::test]
fn constraint_workflow_slider_time_previews_pose_and_keeps_one_undo(cx: &mut TestAppContext) {
    scrub_constraint(cx, true)
}

fn scrub_constraint(cx: &mut TestAppContext, slider: bool) {
    use zipzi_core::skeleton::ConstraintChannel;
    let (h, bones, _) = if slider {
        arm_with(cx, |s| {
            s["constraints"] =
                serde_json::json!([{"type":"slider","name":"turn","animation":"lift","time":0.2}]);
            s["animations"] = serde_json::json!({"lift":{"bones":{"upper":{"rotate":[{},{"time":100,"value":150}]}}}});
        })
    } else {
        arm(cx, true)
    };
    let channel = if slider {
        ConstraintChannel::Time
    } else {
        ConstraintChannel::Mix
    };
    let field = if slider {
        "property-input-slider_time"
    } else {
        "property-input-mix"
    };
    let id = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()[0]
            .clone()
    });
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| w.click(format!("Constraints-{id}"), cx));
    super::super::properties::show(&h, field, cx);
    let sample = |cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            let m = doc.skeletal_document();
            (
                m.skeletal_constraint(&id).unwrap().setup[&channel],
                zipzi_core::evaluation::bone_world_at(&m, &bones[1], &Default::default())
                    .unwrap()
                    .unwrap()
                    .origin,
                doc.history_lengths(),
            )
        })
    };
    h.view.update(cx, |v, _| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
    });
    let initial = sample(cx);
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    present_canvas(&h, cx);
    for cancel in [true, false] {
        let start = h.in_window(cx, |w, cx| {
            let start = w.within(field).find("slide-number-input").bounds().center();
            w.render_frame(cx);
            press(w, start, cx);
            start
        });
        let mut prev = initial;
        for delta in [8., 16., 24.] {
            let before_move = notifications.get();
            h.in_window(cx, |w, cx| {
                slide(w, start + point(px(delta), px(0.)), false, cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
            let next = sample(cx);
            let observed = notifications.get();
            if delta > 8. {
                assert_eq!(
                    observed, before_move,
                    "a scalar move notified the whole editor"
                );
            }
            h.in_window(cx, |w, cx| {
                h.view.update(cx, |v, cx| {
                    let r = v
                        .presentation
                        .requests
                        .as_ref()
                        .unwrap()
                        .take_pending()
                        .expect("constraint pose frame");
                    v.receive_viewport_frame_in(
                        crate::preview::Frame {
                            binding: Some(r.binding),
                            trace_id: r.trace_id,
                            revision: r.revision,
                            canvas: r.canvas,
                            animation: None,
                            stats: (0, 0, 0),
                            image: Ok(crate::preview::test_image()),
                        },
                        Some(w),
                        cx,
                    );
                });
                let v = h.view.read(cx);
                let f = v
                    .modeling_frame_for(v.presentation.viewport_slots[0])
                    .unwrap();
                let actual = f.canvas.constraint_bone_world(&bones[1]).unwrap().origin;
                assert!((actual[0] - next.1[0]).hypot(actual[1] - next.1[1]) < 1e-5);
            });
            assert_eq!(notifications.get(), observed);
            assert_ne!(
                prev.0,
                next.0,
                "{channel:?} at delta {delta}: {:?}",
                h.view.read_with(cx, |v, _| (
                    v.feedback.error.clone(),
                    v.editor.document().unwrap().has_pending_edit()
                ))
            );
            assert_ne!(prev.1, next.1);
            assert_eq!(next.2, (0, 0));
            prev = next;
        }
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, start + point(px(24.), px(0.)), cx);
        });
        cx.run_until_parked();
        if cancel {
            assert_eq!(sample(cx), initial);
        } else {
            assert_eq!(sample(cx).2, (1, 0));
        }
    }
    h.update_view(cx, |v, w, cx| {
        v.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
    });
    assert_eq!(sample(cx).0, initial.0);
}

fn show(h: &Harness, panel: PanelKind, cx: &mut TestAppContext) {
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.dock.as_ref().unwrap().show(panel, None, w, cx)
        });
        w.render_frame(cx);
    });
}

fn shift() -> gpui_kit::Modifiers {
    gpui_kit::Modifiers {
        shift: true,
        ..Default::default()
    }
}

fn menu(h: &Harness, solver: usize, cx: &mut TestAppContext) {
    show(h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| {
        w.click("constraints-create", cx);
        w.render_frame(cx);
        let row = w.within("popup-menu").find(solver).bounds();
        let expected = crate::ui::compact::scaled(20., cx);
        assert!((row.size.height - expected).abs() <= px(0.5));
        w.within("popup-menu").click(solver, cx);
        w.render_frame(cx);
        assert!(w.try_find("constraint-draft").is_none());
        assert!(w.try_find("constraint-next").is_none());
        assert!(w.try_find("constraint-cancel").is_none());
    });
}

#[gpui_kit::test]
fn constraint_workflow_horizontal_tree_scroll_keeps_row_tools_in_place(cx: &mut TestAppContext) {
    use gpui_kit::{
        ScrollDelta,
        component::{
            Theme,
            scroll::{ScrollbarHandle, ScrollbarMode},
        },
    };
    let long_name = "长骨骼名称_Wrist_control_".repeat(12);
    let (h, bones, _) = arm_with(cx, |json| {
        json["constraints"] = serde_json::json!([
            {"type":"ik","name":"Aim","bones":["upper"],"target":"control"},
            {"type":"physics","name":"Swing","bone":"upper"}
        ]);
        json["bones"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "name":long_name, "parent":"forearm"
            }));
    });
    show(&h, PanelKind::BoneTree, cx);
    let scroll = h.view.read_with(cx, |v, cx| {
        let panel = &v.dock.as_ref().unwrap().bone_tree;
        panel.read(cx).sorting_scroll_handle()
    });
    h.in_window(cx, |w, cx| {
        cx.set_reduce_motion(true);
        Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
        w.render_frame(cx);
        let v = h.view.read(cx);
        let model = v.editor.document().unwrap().skeletal_document();
        let constraint = &model.skeletal_constraint_order()[0];
        let bone = &bones[0];
        let link = format!("tree-constraint-{bone}-{constraint}");
        let lock = format!("bone-lock-{bone}");
        let tools = [&link, &lock, &format!("bone-vis-{bone}")];
        let positions = tools.map(|id| w.find(id.clone()).bounds());
        let label = format!("bone-label-{bone}");
        let start = w.find(label.clone()).bounds().left();
        let frame = w.find("bone-tree-scroll-frame").bounds();
        assert!(
            scroll.content_size().width > frame.size.width + px(80.),
            "{:?} vs {frame:?}",
            scroll.content_size()
        );
        w.scroll(
            label.clone(),
            ScrollDelta::Pixels(point(px(-64.), px(0.))),
            cx,
        );
        w.render_frame(cx);
        assert!(scroll.offset().x < px(-20.));
        assert!(w.find(label).bounds().left() < start - px(20.));
        assert_eq!(tools.map(|id| w.find(id.clone()).bounds()), positions);
        w.scroll(
            lock.clone(),
            ScrollDelta::Pixels(point(px(80.), px(0.))),
            cx,
        );
        w.render_frame(cx);
        w.drag(
            point(frame.left() + px(12.), frame.bottom() - px(6.)),
            point(frame.right() - px(20.), frame.bottom() - px(6.)),
            cx,
        );
        w.render_frame(cx);
        assert!(
            -scroll.offset().x >= scroll.content_size().width - frame.size.width - px(2.),
            "offset {:?}, size {:?}, frame {frame:?}",
            scroll.offset(),
            scroll.content_size()
        );
        assert_eq!(tools.map(|id| w.find(id.clone()).bounds()), positions);
        let long_bone = model
            .bone_order()
            .iter()
            .find(|id| model.bone(id).unwrap().name == long_name)
            .unwrap();
        let last_label = w.find(format!("bone-label-{long_bone}")).bounds();
        let text = w.text_system().layout_line(
            &long_name,
            w.rem_size() * 0.75,
            &[w.text_style().to_run(long_name.len())],
            None,
        );
        assert!(last_label.size.width + px(1.) >= text.width);
        assert!(last_label.right() <= w.find(format!("bone-vis-{long_bone}")).bounds().left());
        w.click(lock, cx);
        let doc = h.document(cx);
        assert!(
            doc.object_state(&ObjectRef::new(ObjectKind::Bone, bone))
                .explicit
                .locked
        );
        w.click(link, cx);
        let doc = h.document(cx);
        assert_eq!(
            doc.context().inspected,
            Some(ObjectRef::new(ObjectKind::RigConstraint, constraint))
        );
    });
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click("bone-tree-toggle-expansion", cx);
        w.render_frame(cx);
        assert_eq!(scroll.offset().x, px(0.));
        assert_eq!(
            scroll.content_size().width,
            scroll.viewport_bounds().size.width
        );
        w.click("bone-tree-toggle-expansion", cx);
        let area = h.view.read(cx).dock.as_ref().unwrap().area.clone();
        area.update(cx, |area, cx| {
            let root = area
                .layout(gpui_kit::component::dock::DockPlacement::Center)
                .unwrap()
                .root()
                .id();
            area.set_split_sizes(
                root,
                vec![px(110.), w.viewport_size().width - px(410.), px(300.)],
                w,
                cx,
            );
        });
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let frame = w.find("bone-tree-scroll-frame").bounds();
        let more = format!("tree-constraints-more-{}", bones[0]);
        assert!(w.find(more.clone()).bounds().left() >= frame.left());
        assert!(w.find(format!("bone-lock-{}", bones[0])).bounds().right() <= frame.right());
        w.click(more, cx);
        w.within("popup-menu").click(1usize, cx);
        let doc = h.document(cx);
        let model = doc.skeletal_document();
        assert_eq!(
            doc.context().inspected,
            Some(ObjectRef::new(
                ObjectKind::RigConstraint,
                &model.skeletal_constraint_order()[1]
            ))
        );
    });
}

#[gpui_kit::test]
fn constraint_workflow_row_click_preserves_panel_scroll(cx: &mut TestAppContext) {
    let (h, _, _) = arm_with(cx, |json| {
        json["constraints"] = (0..40)
            .map(|i| {
                serde_json::json!({"type":"physics","name":format!("Physics {i}"),"bone":"forearm"})
            })
            .collect();
    });
    show(&h, PanelKind::Constraints, cx);
    let id = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()[5]
            .clone()
    });
    let row_id = format!("Constraints-{id}");
    let before = h.in_window(cx, |w, cx| {
        let initial = w.find(row_id.clone()).bounds().top();
        w.scroll(
            "Constraints-body",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-60.))),
            cx,
        );
        w.render_frame(cx);
        let row = w.find(row_id.clone());
        let top = row.bounds().top();
        assert!(top < initial);
        assert!(top > w.find("Constraints-body").bounds().top());
        assert!(row.visible());
        w.click(row_id.clone(), cx);
        top
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let row = w.find(row_id);
        assert_eq!(row.selected(), Some(true));
        assert_eq!(row.bounds().top(), before);
        let view = h.view.read(cx);
        assert_eq!(
            view.editor.document().unwrap().context().inspected,
            Some(ObjectRef::new(ObjectKind::RigConstraint, id))
        );
        assert!(
            view.dock
                .as_ref()
                .unwrap()
                .displayed(PanelKind::Properties, cx)
        );
    });
}

#[gpui_kit::test]
fn constraint_workflow_tree_icons_reveal_the_matching_constraint(cx: &mut TestAppContext) {
    let (h, bones, slot) = arm_with(cx, |json| {
        let mut constraints = vec![
            serde_json::json!({"type":"ik","name":"Aim","bones":["upper"],"target":"control","mix":0}),
            serde_json::json!({"type":"transform","name":"Follow","bones":["upper"],"source":"control",
                "properties":{"rotate":{"to":{"rotate":{}}}}}),
            serde_json::json!({"type":"path","name":"Guide","bones":["upper"],"slot":"track"}),
            serde_json::json!({"type":"physics","name":"Swing","bone":"upper"}),
        ];
        for i in 0..24 {
            constraints.push(
                serde_json::json!({"type":"physics","name":format!("Other {i}"),"bone":"forearm"}),
            );
        }
        constraints.push(serde_json::json!({"type":"ik","name":"Second aim","bones":["upper"],"target":"control"}));
        json["constraints"] = constraints.into();
    });
    let ids = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()
            .to_vec()
    });
    menu(&h, 0, cx);
    assert!(h.view.read_with(cx, |v, _| v.constraint_draft().is_some()));
    h.update_view(cx, |v, w, cx| {
        let dock = v.dock.as_ref().unwrap();
        if dock.contains(PanelKind::Constraints, cx) {
            dock.toggle(PanelKind::Constraints, w, cx);
        }
    });
    let verify = |id: &str, cx: &mut TestAppContext| {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let view = h.view.read(cx);
            assert!(view.constraint_draft().is_none());
            assert!(
                view.dock
                    .as_ref()
                    .unwrap()
                    .displayed(PanelKind::Constraints, cx)
            );
            let doc = view.editor.document().unwrap();
            assert_eq!(
                doc.context().inspected,
                Some(ObjectRef::new(ObjectKind::RigConstraint, id))
            );
            let row = w.find(format!("Constraints-{id}"));
            assert_eq!(row.selected(), Some(true));
            assert!(row.visible());
            let icon = w.find(format!("constraint-type-{id}"));
            assert!(icon.visible());
            let side = crate::ui::compact::rem(12.).to_pixels(w.rem_size());
            assert_eq!(icon.bounds().size, gpui_kit::size(side, side));
            assert_eq!(doc.history_lengths(), (0, 0));
        });
    };
    for (object, i) in [
        (&bones[0], 0),
        (&bones[0], 1),
        (&bones[0], 2),
        (&bones[0], 3),
        (&bones[2], 0),
        (&bones[2], 1),
        (&slot, 2),
    ] {
        show(&h, PanelKind::BoneTree, cx);
        h.in_window(cx, |w, cx| {
            let id = format!("tree-constraint-{object}-{}", ids[i]);
            w.click(id, cx);
            assert!(w.try_find("popup-menu").is_none());
        });
        verify(&ids[i], cx);
    }
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("tree-constraints-more-{}", bones[0]), cx);
        w.within("popup-menu").click(0usize, cx);
    });
    verify(ids.last().unwrap(), cx);
}

#[gpui_kit::test]
fn constraint_workflow_preselected_physics_creates_from_the_menu(cx: &mut TestAppContext) {
    let (h, bones, _) = arm(cx, false);
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| w.click(format!("bone-label-{}", bones[0]), cx));
    menu(&h, 3, cx);
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        let v = h.view.read(cx);
        let doc = v.editor.document().unwrap();
        assert!(v.constraint_draft().is_none());
        let model = doc.skeletal_document();
        let c = model
            .skeletal_constraint(doc.context().inspected.as_ref().unwrap().id.as_str())
            .unwrap();
        assert_eq!(c.bones, [bones[0].clone()]);
        assert_eq!(doc.history_lengths(), (1, 0));
        assert!(w.find("constraint-bone-0").visible());
    });
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| w.click(format!("bone-label-{}", bones[0]), cx));
    for cancel in [true, false] {
        present_canvas(&h, cx);
        h.in_window(cx, |w, cx| {
            let root = h.editor(cx).overlay().bone_ring.unwrap().origin;
            let origin = w.find("canvas-body").bounds().origin + point(px(root.x), px(root.y));
            let rotation = |cx: &gpui_kit::App| {
                h.document(cx)
                    .skeletal_document()
                    .bone(&bones[0])
                    .unwrap()
                    .setup
                    .rotation
            };
            press(w, origin + point(px(22.), px(0.)), cx);
            for (dx, dy, expected) in [(16., -16., 45.), (0., -22., 90.)] {
                slide(w, origin + point(px(dx), px(dy)), false, cx);
                assert!((rotation(cx) - expected).abs() < 0.01);
            }
            if cancel {
                w.press("escape", cx);
            }
            release(w, origin + point(px(0.), px(-22.)), cx);
            if !cancel {
                assert_eq!(h.document(cx).history_lengths().0, 2);
                w.press("secondary-z", cx);
            }
            assert_eq!(rotation(cx), 0.);
        });
    }
    h.in_window(cx, |w, cx| {
        w.press("secondary-z", cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .skeletal_constraint_order()
                .is_empty()
        );
    });
}

#[gpui_kit::test]
fn constraint_workflow_ik_hint_fits_beside_primary_toolbar(cx: &mut TestAppContext) {
    let (h, bones, _) = arm(cx, false);
    menu(&h, 0, cx);
    show(&h, PanelKind::BoneTree, cx);
    cx.simulate_window_resize(h.window, gpui_kit::size(px(760.), px(740.)));
    h.in_window(cx, |w, cx| {
        let assert_hint = |w: &gpui_kit::Window, cx: &gpui_kit::App, instruction: &str| {
            let view = h.view.read(cx);
            assert_eq!(
                view.constraint_draft().unwrap().hint().as_deref(),
                Some(instruction)
            );
            let canvas = w.find("canvas-body").bounds();
            let primary = w.find("canvas-toolbar").bounds();
            let hint = w.find("constraint-workflow-bar").bounds();
            assert!(
                hint.left() >= primary.right(),
                "{hint:?} overlaps {primary:?}"
            );
            assert!(
                hint.right() <= canvas.right(),
                "{hint:?} exceeds {canvas:?}"
            );
            assert!(hint.size.width > px(0.) && hint.size.height > px(0.));
        };
        w.render_frame(cx);
        assert_hint(w, cx, crate::t!("skeletal.pick_bones").as_ref());
        w.click(format!("bone-label-{}", bones[0]), cx);
        w.render_frame(cx);
        assert_hint(w, cx, crate::t!("skeletal.pick_ik").as_ref());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("constraint-workflow-bar").is_none());
    });
}

#[gpui_kit::test]
fn constraint_workflow_ik_picks_create_immediately_and_undo_target_together(
    cx: &mut TestAppContext,
) {
    let (h, bones, _) = arm(cx, false);
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-label-{}", bones[1]), cx);
        assert_eq!(
            h.document(cx).context().selections,
            [ObjectRef::new(ObjectKind::Bone, &bones[1])]
        );
    });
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
        show(&h, PanelKind::BoneTree, cx);
        h.in_window(cx, |w, cx| {
            w.click_with_modifiers(format!("bone-label-{}", bones[0]), shift(), cx);
            w.render_frame(cx);
        });
        present_canvas(&h, cx);
        h.in_window(cx, |w, cx| {
            let view = h.view.read(cx);
            let frame = view
                .modeling_frame_for(view.presentation.viewport_slots[0])
                .unwrap();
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
            assert_eq!(doc.history_lengths(), (0, 0));
            assert_eq!(doc.context().selection.as_ref().unwrap().id, bones[1]);
            if commit {
                press(w, position, cx);
                release(w, position, cx);
            } else {
                w.press("escape", cx);
            }
        });
        cx.run_until_parked();
        assert!(h.view.read_with(cx, |v, _| v.constraint_draft().is_none()));
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert!(w.try_find("constraint-workflow-bar").is_none());
        });
    }
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        let doc = h.document(cx);
        let model = doc.skeletal_document();
        assert_eq!(doc.history_lengths(), (1, 0));
        let c = model
            .skeletal_constraint(&model.skeletal_constraint_order()[0])
            .unwrap();
        assert_eq!(c.bones, bones[..2]);
        let target = c.target.clone();
        assert_eq!(model.bone(&target).unwrap().length, 0.);
        let display = model
            .bone_record(&target)
            .unwrap()
            .display
            .as_ref()
            .unwrap();
        assert_eq!(display.icon, "ik");
        assert_eq!(display.color, Some(0xff00_00ff));
        let frame = &h
            .view
            .read(cx)
            .modeling_frame_for(h.view.read(cx).presentation.viewport_slots[0])
            .unwrap()
            .canvas;
        let overlay = doc.constraint_overlay(frame, None, c, None);
        let reticle = overlay.bones.iter().find(|b| b.icon == "ik").unwrap();
        assert!(reticle.foreground && !reticle.selected);
        assert_eq!(reticle.color, display.color);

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
        let model = h.document(cx).skeletal_document();
        assert!(model.skeletal_constraint_order().is_empty() && model.bone(&target).is_none());
        w.press("secondary-shift-z", cx);
        assert_eq!(
            h.document(cx)
                .skeletal_document()
                .bone_record(&target)
                .unwrap()
                .display
                .as_ref(),
            Some(display)
        );
    });
}

#[gpui_kit::test]
fn constraint_workflow_retarget_imported_ik_and_undo_keeps_setup_and_identity(
    cx: &mut TestAppContext,
) {
    let (h, _, _) = arm(cx, true);
    let before = h.view.read_with(cx, |v, _| {
        let model = v.editor.document().unwrap().skeletal_document();
        model
            .skeletal_constraint(&model.skeletal_constraint_order()[0])
            .unwrap()
            .clone()
    });
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click("bone-tree-search", cx);
        w.input("missing", cx);
    });
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("Constraints-{}", before.id), cx);
        assert!(w.try_find("edit-constraint-references").is_none());
        w.click("constraint-target", cx);
        w.press("escape", cx);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
    super::super::properties::choose_reference(&h, "constraint-target", "root", cx);
    h.in_window(cx, |w, cx| {
        let v = h.view.read(cx);
        let doc = v.editor.document().unwrap();
        let model = doc.skeletal_document();
        let after = model.skeletal_constraint(&before.id).unwrap();
        assert_eq!(model.bone(&after.target).unwrap().name, "root");
        assert_eq!(after.setup, before.setup);
        assert!(v.constraint_draft().is_none());
        assert_eq!(doc.history_lengths(), (1, 0));
        w.click("constraint-target-locate", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        let doc = h.document(cx);
        assert_eq!(doc.context().inspected.as_ref().unwrap().id, before.id);
        assert_eq!(doc.history_lengths(), (1, 0));
        let model = doc.skeletal_document();
        let target = &model.skeletal_constraint(&before.id).unwrap().target;
        assert_eq!(w.find("bone-tree-search").value(), Some("missing"));
        assert!(w.find(format!("bone-label-{target}")).visible());
        assert!(w.try_find("tree-moved-item").is_none());
        h.view.update(cx, |v, cx| {
            v.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
        });
        let model = h.document(cx).skeletal_document();
        assert_eq!(model.skeletal_constraint(&before.id), Some(&before));
    });
}

#[gpui_kit::test]
fn driven_bone_menu_scrolls_to_the_last_candidate(cx: &mut TestAppContext) {
    let (h, _, _) = arm_with(cx, |json| {
        json["bones"].as_array_mut().unwrap().extend(
            (0..40).map(|i| serde_json::json!({"name": format!("extra-{i}"), "parent": "root"})),
        );
        json["constraints"] = serde_json::json!([{"type":"transform","name":"Hair","source":"control","bones":["upper"],
            "properties":{"rotate":{"to":{"rotate":{}}}}}]);
    });
    let (id, last, index) = h.view.read_with(cx, |v, _| {
        let model = v.editor.document().unwrap().skeletal_document();
        let order = model.bone_order();
        (
            model.skeletal_constraint_order()[0].clone(),
            order.last().unwrap().clone(),
            order.len() - 2,
        )
    });
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("Constraints-{id}"), cx);
        w.click("constraint-bone-0-add", cx);
        let menu = w.find("popup-menu").bounds();
        assert!(menu.size.height < w.viewport_size().height);
        w.scroll(
            "popup-menu",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
            cx,
        );
        w.render_frame(cx);
        assert!(menu.contains(&w.within("popup-menu").find(index).bounds().center()));
        w.within("popup-menu").click(index, cx);
    });
    h.view.read_with(cx, |v, _| {
        let model = v.editor.document().unwrap().skeletal_document();
        assert_eq!(
            model.skeletal_constraint(&id).unwrap().bones.last(),
            Some(&last)
        );
    });
}

#[gpui_kit::test]
fn constraint_workflow_transform_references_are_editable_property_rows(cx: &mut TestAppContext) {
    let (h, bones, _) = arm_with(cx, |json| {
        json["constraints"] = serde_json::json!([{"type":"transform","name":"Hair","source":"control","bones":["upper"],
            "properties":{"rotate":{"to":{"rotate":{}}}}}]);
    });
    let record = |cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            let model = v.editor.document().unwrap().skeletal_document();
            model
                .skeletal_constraint(&model.skeletal_constraint_order()[0])
                .unwrap()
                .clone()
        })
    };
    let before = record(cx);
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("Constraints-{}", before.id), cx);
        w.render_frame(cx);
        assert!(w.try_find("constraint-audition").is_none());
        assert!(w.try_find("edit-constraint-references").is_none());
        let name = w.find("property-input-name").bounds();
        let driven = w.find("constraint-bone-0").bounds();
        assert!(w.try_find("constraint-target-remove").is_none());
        assert!(w.try_find("constraint-bone-0-remove").is_none());
        assert!(name.top() < driven.top());
        assert!((name.left() - driven.left()).abs() < px(3.));
        assert_eq!(
            w.find("constraint-bone-0-add").bounds().size,
            w.find("constraint-bone-0-locate").bounds().size
        );
        w.click("constraint-bone-0-add", cx);
        // Root, forearm, control are available. Upper is already a member.
        w.within("popup-menu").click(1usize, cx);
    });
    assert_eq!(record(cx).bones, [bones[0].clone(), bones[1].clone()]);
    super::super::properties::choose_reference(&h, "constraint-bone-0", "root", cx);
    assert_ne!(record(cx).bones[0], bones[0]);
    super::super::properties::choose_reference(&h, "constraint-target", "upper", cx);
    assert_eq!(record(cx).target, bones[0]);
    assert_eq!(record(cx).kind, before.kind);
    h.in_window(cx, |w, cx| {
        w.click("constraint-bone-1-remove", cx);
        let v = h.view.read(cx);
        assert!(v.constraint_draft().is_none());
        assert_eq!(v.editor.document().unwrap().history_lengths(), (4, 0));
        h.view.update(cx, |v, cx| {
            v.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
        });
    });
    assert_eq!(record(cx).bones[1], bones[1]);
    let mut reordered = record(cx).bones;
    reordered.reverse();
    h.in_window(cx, |w, cx| {
        let from = w.find("constraint-bone-1-row").bounds().origin + point(px(8.), px(7.));
        let to = w.find("constraint-bone-0-row").bounds().origin + point(px(8.), px(7.));
        press(w, from, cx);
        slide(w, from + point(px(5.), px(0.)), false, cx);
        slide(w, to, false, cx);
        release(w, to, cx);
    });
    assert_eq!(record(cx).bones, reordered);
    super::super::properties::show(&h, "constraint-mapping-add", cx);
    h.in_window(cx, |w, cx| {
        w.click("constraint-mapping-preset", cx);
        w.within("popup-menu").click(1usize, cx);
    });
    let zipzi_core::skeleton::ConstraintKind::Transform { mappings, .. } = record(cx).kind else {
        unreachable!()
    };
    use zipzi_core::skeleton::TransformProperty::{X, Y};
    assert_eq!(
        mappings.iter().map(|m| (m.from, m.to)).collect::<Vec<_>>(),
        [(X, X), (Y, Y)]
    );
}

#[gpui_kit::test]
fn constraint_workflow_ik_reuses_target_or_places_control_at_clicked_position(
    cx: &mut TestAppContext,
) {
    let (h, bones, _) = arm_with(cx, |json| {
        let control = json["bones"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|b| b["name"] == "control")
            .unwrap();
        control["icon"] = "star".into();
        control["color"] = "3288ccff".into();
    });
    for reuse in [true, false] {
        show(&h, PanelKind::BoneTree, cx);
        h.in_window(cx, |w, cx| w.click(format!("bone-label-{}", bones[1]), cx));
        menu(&h, 0, cx);
        show(&h, PanelKind::BoneTree, cx);
        present_canvas(&h, cx);
        let expected = h.in_window(cx, |w, cx| {
            if reuse {
                w.click(format!("bone-label-{}", bones[2]), cx);
                None
            } else {
                let local = zipzi_editor_core::ViewportPoint { x: 34., y: 48. };
                let view = h.view.read(cx);
                let frame = &view
                    .modeling_frame_for(view.presentation.viewport_slots[0])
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
            }
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            let doc = h.document(cx);
            let model = doc.skeletal_document();
            let record = model
                .skeletal_constraint(model.skeletal_constraint_order().last().unwrap())
                .unwrap();
            assert_eq!(record.bones, [bones[1].clone()]);
            let display = model
                .bone_record(&record.target)
                .unwrap()
                .display
                .as_ref()
                .unwrap();
            if let Some(at) = expected {
                assert_eq!(
                    (display.icon.as_str(), display.color),
                    ("ik", Some(0xff00_00ff))
                );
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
                assert_eq!(
                    (display.icon.as_str(), display.color),
                    ("star", Some(0x3288_ccff))
                );
            }
            assert_eq!(model.bone_order().len(), if reuse { 4 } else { 5 });
            w.press("secondary-z", cx);
        });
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
        h.in_window(cx, |w, cx| {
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
                let frame = view
                    .modeling_frame_for(view.presentation.viewport_slots[0])
                    .unwrap();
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
                    press_with_modifiers(w, position, shift(), cx);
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
            }
            if solver < 3 {
                w.click(
                    format!("bone-label-{}", if solver == 1 { &bones[2] } else { &slot }),
                    cx,
                );
            }
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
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
                2 => bones[..2].to_vec(),
                _ => vec![bones[0].clone()],
            };
            assert_eq!(c.bones, expected);
        });
    }
}

#[gpui_kit::test]
fn constraint_workflow_draw_path_edit_shape_and_drag_position(cx: &mut TestAppContext) {
    let (h, bones, slot) = arm(cx, false);
    let initial = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    let draw = |h: &Harness, cx: &mut TestAppContext| {
        menu(h, 2, cx);
        show(h, PanelKind::BoneTree, cx);
        h.in_window(cx, |w, cx| {
            w.click(format!("bone-label-{}", bones[0]), cx);
            w.click_with_modifiers(format!("bone-label-{slot}"), shift(), cx);
        });
        present_canvas(h, cx);
        h.in_window(cx, |w, cx| {
            let center = w.find("canvas-body").bounds().center();
            for d in [
                point(px(-55.), px(15.)),
                point(px(0.), px(-35.)),
                point(px(65.), px(10.)),
            ] {
                press(w, center + d, cx);
                release(w, center + d, cx);
                w.render_frame(cx);
            }
            w.render_frame(cx);
        });
    };
    draw(&h, cx);
    h.in_window(cx, |w, cx| w.press("escape", cx));
    assert_eq!(
        h.view.read_with(cx, |v, _| v
            .editor
            .document()
            .unwrap()
            .skeletal_document()
            .skin_order()
            .len()),
        initial.skin_order().len()
    );
    draw(&h, cx);
    h.in_window(cx, |w, cx| w.press("enter", cx));
    present_canvas(&h, cx);
    let model = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    let id = model.skeletal_constraint_order()[0].clone();
    assert_eq!(
        model.slot(&slot).unwrap().members.len(),
        initial.slot(&slot).unwrap().members.len() + 1
    );
    let base = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths().0);
    super::super::properties::show(&h, "property-input-position", cx);
    let position_key = zipzi_editor_core::property::constraint::POSITION.key;
    let field = h.view.read_with(cx, |v, cx| {
        v.dock
            .as_ref()
            .unwrap()
            .properties
            .read(cx)
            .field_input(position_key)
    });
    let notices = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = notices.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| count.set(count.get() + 1)));
    // Grabbing the edge of the handle without moving must preserve the authored setup.
    h.in_window(cx, |w, cx| {
        let v = h.view.read(cx);
        let f = &v
            .modeling_frame_for(v.presentation.viewport_slots[0])
            .unwrap()
            .canvas;
        let path = f.constraint_paths().find(|p| p.slot == slot).unwrap();
        let handle =
            zipzi_editor_core::constraint_paths::viewport(f.transform, path.handle(0., true));
        let at = w.find("canvas-body").bounds().origin + point(px(handle.x + 4.), px(handle.y));
        press(w, at, cx);
        release(w, at, cx);
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths().0, base);
        assert_eq!(
            doc.skeletal_document().skeletal_constraint(&id),
            model.skeletal_constraint(&id)
        );
    });
    for cancel in [true, false] {
        let start = h.in_window(cx, |w, cx| {
            let v = h.view.read(cx);
            let f = &v
                .modeling_frame_for(v.presentation.viewport_slots[0])
                .unwrap()
                .canvas;
            let path = f.constraint_paths().find(|p| p.slot == slot).unwrap();
            let handle =
                zipzi_editor_core::constraint_paths::viewport(f.transform, path.handle(0., true));
            let pos = w.find("canvas-body").bounds().origin + point(px(handle.x), px(handle.y));
            press(w, pos, cx);
            w.render_frame(cx);
            let v = h.view.read(cx);
            assert!(
                v.authoring.path_position.is_some(),
                "start {handle:?} at {pos:?}, inspection {:?}, error {:?}",
                v.editor.document().unwrap().context().inspected,
                v.feedback.error
            );
            pos
        });
        let mut prev = 0.;
        for d in [12., 24., 36.] {
            let previous_notices = notices.get();
            h.in_window(cx, |w, cx| {
                slide(w, start + point(px(d), -px(d * 0.6)), false, cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
            if d > 12. {
                assert_eq!(
                    notices.get(),
                    previous_notices,
                    "path move notified the whole editor"
                );
            }
            present_canvas(&h, cx);
            let current = h.view.read_with(cx, |v, _| {
                let doc = v.editor.document().unwrap();
                assert_eq!(doc.history_lengths().0, base);
                doc.skeletal_document()
                    .skeletal_constraint(&id)
                    .unwrap()
                    .setup[&zipzi_core::skeleton::ConstraintChannel::Position]
            });
            assert!(current > prev);
            h.view.read_with(cx, |v, cx| {
                let properties = v.dock.as_ref().unwrap().properties.read(cx);
                assert_eq!(properties.field_input(position_key), field);
                let shown = field.read(cx).value().trim().parse::<f32>().unwrap();
                assert!(
                    (shown - current).abs() < 0.001,
                    "inspector position {shown}, candidate {current}"
                );
                let frame = &v
                    .modeling_frame_for(v.presentation.viewport_slots[0])
                    .unwrap()
                    .canvas;
                let path = frame.constraint_paths().find(|p| p.slot == slot).unwrap();
                let expected = path.handle(current, true);
                let actual = frame.constraint_bone_world(&bones[0]).unwrap().origin;
                assert!((actual[0] - expected[0]).hypot(actual[1] - expected[1]) < 1e-4);
            });
            prev = current;
        }
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, start + point(px(36.), px(-21.6)), cx);
        });
        present_canvas(&h, cx);
        assert_eq!(
            h.view
                .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths().0),
            base + usize::from(!cancel)
        );
    }
    h.in_window(cx, |w, cx| {
        w.press("secondary-z", cx);
    });
    super::super::properties::show(&h, "constraint-edit-active-path", cx);
    h.in_window(cx, |w, cx| {
        w.click("constraint-edit-active-path", cx);
        assert!(
            h.view
                .read(cx)
                .constraint_draft()
                .is_some_and(|d| d.sketching()),
            "edit path must open control points"
        );
    });
    present_canvas(&h, cx);
    let shape = h.in_window(cx, |w, cx| {
        let v = h.view.read(cx);
        let f = &v
            .modeling_frame_for(v.presentation.viewport_slots[0])
            .unwrap()
            .canvas;
        let path = f.constraint_paths().next().unwrap();
        let shape = path.member.clone();
        let handle = zipzi_editor_core::constraint_paths::viewport(f.transform, path.points[4]);
        let at = w.find("canvas-body").bounds().origin + point(px(handle.x), px(handle.y));
        let source = v.constraint_draft().unwrap().preview().source();
        let index = v.editor.document().unwrap().object_index();
        press(w, at, cx);
        w.render_frame(cx);
        assert_eq!(
            h.view
                .read(cx)
                .constraint_draft()
                .unwrap()
                .preview()
                .source(),
            source
        );
        let mut last = source;
        for (dx, dy) in [(9., 3.), (16., 9.)] {
            let count = notices.get();
            slide(w, at + point(px(dx), px(dy)), false, cx);
            w.render_frame(cx);
            let v = h.view.read(cx);
            let draft = v.constraint_draft().unwrap();
            let plan = draft.preview();
            assert!(std::sync::Arc::ptr_eq(
                &index,
                &v.editor.document().unwrap().object_index()
            ));
            assert_eq!(plan.source().draft, source.draft);
            assert!(plan.source().sequence > last.sequence);
            last = plan.source();
            let frame = &v
                .modeling_frame_for(v.presentation.viewport_slots[0])
                .unwrap()
                .canvas;
            let expected = zipzi_editor_core::ViewportPoint {
                x: handle.x + dx,
                y: handle.y + dy,
            };
            let candidate = zipzi_editor_core::constraint_paths::viewport(
                frame.transform,
                plan.path().unwrap().points[4],
            );
            assert!((candidate.x - expected.x).hypot(candidate.y - expected.y) < 0.01);
            let overlay = draft.overlay(v.editor.document().unwrap(), frame);
            let control = overlay
                .vertices
                .iter()
                .find(|v| v.id == 4)
                .unwrap()
                .position;
            assert!((control.x - expected.x).hypot(control.y - expected.y) < 0.01);
            assert_eq!(notices.get(), count);
        }
        release(w, at + point(px(16.), px(9.)), cx);
        shape
    });
    cx.run_until_parked();
    assert_ne!(
        h.view.read_with(cx, |v, _| v
            .editor
            .document()
            .unwrap()
            .skeletal_document()
            .control_shape(&shape)
            .unwrap()
            .vertices
            .clone()),
        model.control_shape(&shape).unwrap().vertices
    );
    let before_direct = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    let before_shape = before_direct.control_shape(&shape).unwrap();
    for cancel in [true, false] {
        present_canvas(&h, cx);
        super::super::properties::show(&h, "constraint-edit-active-path", cx);
        h.in_window(cx, |w, cx| {
            w.click("constraint-edit-active-path", cx);
            let v = h.view.read(cx);
            let f = &v
                .modeling_frame_for(v.presentation.viewport_slots[0])
                .unwrap()
                .canvas;
            let path = f.constraint_paths().find(|p| p.member == shape).unwrap();
            let handle = zipzi_editor_core::constraint_paths::viewport(f.transform, path.points[4]);
            let at = w.find("canvas-body").bounds().origin + point(px(handle.x), px(handle.y));
            press(w, at, cx);
            slide(w, at + point(px(-5.), px(4.)), false, cx);
            slide(w, at + point(px(-12.), px(7.)), false, cx);
            if cancel {
                w.press("escape", cx);
            }
            release(w, at + point(px(-12.), px(7.)), cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            let v = h.view.read(cx);
            assert!(v.constraint_draft().is_none());
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.history_lengths().0, base + 1 + usize::from(!cancel));
            assert_eq!(
                doc.skeletal_document().control_shape(&shape) == Some(before_shape),
                cancel
            );
            if !cancel {
                w.press("secondary-z", cx);
                let restored = h.document(cx).skeletal_document();
                assert_eq!(restored.control_shape(&shape), Some(before_shape));
            }
        });
    }
}

#[gpui_kit::test]
fn constraint_workflow_auditions_restore_pose_and_replay_identical_physics(
    cx: &mut TestAppContext,
) {
    let (h, bones, _) = arm(cx, false);
    let pose = |h: &Harness, cx: &TestAppContext| {
        h.view.read_with(cx, |v, _| {
            let f = &v
                .modeling_frame_for(v.presentation.viewport_slots[0])
                .unwrap()
                .canvas;
            let doc = v.editor.document().unwrap();
            let a = v.audition_active().unwrap();
            a.overlay(doc, f)
                .bones
                .clone()
                .into_iter()
                .map(|b| (b.origin, b.tip))
                .collect::<Vec<_>>()
        })
    };
    menu(&h, 3, cx);
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-label-{}", bones[0]), cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("constraint-audition", cx);
    });
    present_canvas(&h, cx);
    let before = pose(&h, cx);
    let advance = |cx: &mut TestAppContext| {
        for _ in 0..6 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(17));
            cx.run_until_parked();
        }
    };
    advance(cx);
    let first = pose(&h, cx);
    assert_ne!(before, first);
    h.in_window(cx, |w, cx| w.click("constraint-audition", cx));
    advance(cx);
    assert_eq!(first, pose(&h, cx));
    h.in_window(cx, |w, cx| w.click("constraint-stop-audition", cx));
    h.view.read_with(cx, |v, _| {
        assert!(v.audition_active().is_none());
        assert_eq!(v.editor.document().unwrap().history_lengths().0, 1);
    });
}

#[gpui_kit::test]
fn constraint_workflow_canvas_pick_resolves_current_skin_path(cx: &mut TestAppContext) {
    let shape = |y: f32| serde_json::json!({"type":"path","vertexCount":6,"vertices":[-32.,y,-30.,y,-12.,y,12.,y,30.,y,32.,y]});
    let (h, bones, slot) = arm_with(cx, |j| {
        j["slots"][0]["attachment"] = "line".into();
        j["skins"] = serde_json::json!([{"name":"default","attachments":{"track":{"line":shape(0.)}}},{"name":"raised","attachments":{"track":{"line":shape(25.)}}}]);
    });
    menu(&h, 2, cx);
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-label-{}", bones[1]), cx);
    });
    present_canvas(&h, cx);
    let first = h.in_window(cx, |w, cx| {
        let v = h.view.read(cx);
        let f = &v
            .modeling_frame_for(v.presentation.viewport_slots[0])
            .unwrap()
            .canvas;
        let p = f.constraint_paths().next().unwrap();
        let at = p.handle(0.4, true);
        let pt = zipzi_editor_core::constraint_paths::viewport(f.transform, at);
        let screen = w.find("canvas-body").bounds().origin + point(px(pt.x), px(pt.y));
        press(w, screen, cx);
        release(w, screen, cx);
        at
    });
    let id = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()[0]
            .clone()
    });
    h.view.update(cx, |v, cx| {
        let doc = v.editor.document().unwrap();
        let m = doc.skeletal_document();
        assert_eq!(m.skeletal_constraint(&id).unwrap().target, slot);
        let raised = m
            .skin_order()
            .iter()
            .find(|id| m.skin(id).unwrap().name == "raised")
            .unwrap()
            .clone();
        let plan = doc
            .plan_constraint_changes(
                &id,
                "Select raised skin",
                vec![zipzi_sdk::RigEdit::SetSetupSkins {
                    skins: vec![raised],
                }],
            )
            .unwrap();
        v.editor
            .publish_skeletal_constraint(v.editor.active_id().unwrap(), &plan)
            .unwrap();
        v.redraw(cx);
    });
    present_canvas(&h, cx);
    h.view.read_with(cx, |v, _| {
        let f = &v
            .modeling_frame_for(v.presentation.viewport_slots[0])
            .unwrap()
            .canvas;
        let p = f.constraint_paths().find(|p| p.slot == slot).unwrap();
        assert!((p.handle(0.4, true)[1] - first[1]).abs() > 20.);
    });
}

#[gpui_kit::test]
fn constraint_workflow_creates_missing_slot_with_path_in_one_undo(cx: &mut TestAppContext) {
    let (h, bones, _) = arm_with(cx, |j| j["slots"] = serde_json::json!([]));
    menu(&h, 2, cx);
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-label-{}", bones[1]), cx);
    });
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.within("constraint-workflow-bar")
            .click("constraint-new-slot", cx);
        let center = w.find("canvas-body").bounds().center();
        for dx in [-26., 26.] {
            let p = center + point(px(dx), px(-11.));
            press(w, p, cx);
            release(w, p, cx);
            w.render_frame(cx);
        }
        w.within("constraint-workflow-bar")
            .click("constraint-finish-path", cx);
        let d = h.document(cx);
        assert_eq!(d.history_lengths().0, 1);
        assert_eq!(d.skeletal_document().slot_order().len(), 1);
        w.press("secondary-z", cx);
        let m = h.document(cx).skeletal_document();
        assert!(m.slot_order().is_empty() && m.skeletal_constraint_order().is_empty());
    });
}

#[gpui_kit::test]
fn constraint_workflow_keys_mix_and_locates_constraint_without_changing_target(
    cx: &mut TestAppContext,
) {
    let (h, _, _) = arm(cx, true);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.switch_workspace(zipzi_editor_core::LayoutTemplate::Animation, w, cx);
            let doc = v.editor.active_id().unwrap();
            v.editor.resume_function(doc).unwrap();
            v.editor
                .set_animation_preview_mode(doc, zipzi_editor_core::AnimationPreviewMode::Editing)
                .unwrap();
            v.editor.create_timeline_motion(doc).unwrap();
            let model = v.editor.document().unwrap().skeletal_document();
            let id = &model.skeletal_constraint_order()[0];
            v.editor
                .select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::RigConstraint, id)])
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
    });
    show(&h, PanelKind::FunctionEditor, cx);
    super::super::properties::show(&h, "motion-key-mix", cx);
    h.in_window(cx, |w, cx| {
        let header = w.find("timeline-header").bounds();
        let toolbar = w.find("timeline-toolbar").bounds();
        assert!(toolbar.right() <= header.right() + px(1.));
        assert!(w.try_find("timeline-add-constraint-channel").is_none());
        w.click("motion-key-mix", cx);
        w.render_frame(cx);
        let position = {
            let view = h.view.read(cx);
            let projection = view.editor.timeline_projection().unwrap();
            let track = projection
                .tracks
                .values()
                .find(|t| {
                    matches!(
                        t.channel,
                        zipzi_editor_core::TimelineChannelId::Property(StateProperty::Constraint {
                            channel: zipzi_core::skeleton::ConstraintChannel::Mix,
                            ..
                        })
                    )
                })
                .unwrap();
            let timeline = view.dock.as_ref().unwrap().timeline.read(cx);
            timeline.key_position(&track.keys[0].reference).unwrap()
        };
        let position = position + point(px(2.), px(0.));
        press(w, position, cx);
        release(w, position, cx);
        w.render_frame(cx);
    });
    show(&h, PanelKind::Properties, cx);
    h.in_window(cx, |w, cx| {
        w.click("timeline-locate-constraint", cx);
        let v = h.view.read(cx);
        assert_eq!(
            v.editor.workspace(),
            zipzi_editor_core::LayoutTemplate::Animation
        );
        assert_eq!(
            v.editor.edit_target(),
            zipzi_editor_core::EditTarget::Motion
        );
        assert_eq!(
            v.editor.active_inspection().unwrap().object().unwrap().kind,
            ObjectKind::RigConstraint
        );
    });
}

#[gpui_kit::test]
fn constraint_workflow_swing_presents_bound_artwork_and_returns_to_setup(cx: &mut TestAppContext) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&file).unwrap();
    let id = doc.skeletal_document().skeletal_constraint_order()[0].clone();
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    show(&h, PanelKind::Constraints, cx);
    present_canvas(&h, cx);
    h.view.update(cx, |v, _| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
    });
    let receive = |h: &Harness, cx: &mut TestAppContext| {
        h.update_view(cx, |v, w, cx| {
            let r = v
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("posed artwork");
            let zipzi_editor_core::ViewportScene::Full(scene) = r.scene else {
                panic!("modeling requires a full frame")
            };
            let points = scene
                .viewport_frame
                .drawables
                .iter()
                .flat_map(|d| d.positions.iter().copied())
                .collect::<Vec<_>>();
            v.receive_viewport_frame_in(
                crate::preview::Frame {
                    binding: Some(r.binding),
                    trace_id: r.trace_id,
                    revision: r.revision,
                    canvas: r.canvas,
                    animation: None,
                    stats: (0, 0, 0),
                    image: Ok(crate::preview::test_image()),
                },
                Some(w),
                cx,
            );
            points
        })
    };
    h.in_window(cx, |w, cx| {
        w.click(format!("Constraints-{id}"), cx);
        w.click("constraint-audition", cx);
    });
    let baseline = receive(&h, cx);
    assert!(!baseline.is_empty());
    let motion = h.view.read_with(cx, |v, _| {
        let m = v.editor.document().unwrap().skeletal_document();
        m.motion(&m.motion_order()[0]).cloned().unwrap()
    });
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(17));
        cx.run_until_parked();
    }
    assert_ne!(baseline, receive(&h, cx));
    h.in_window(cx, |w, cx| w.click("constraint-stop-audition", cx));
    assert_eq!(baseline, receive(&h, cx));
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (0, 0));
        assert_eq!(d.skeletal_document().motion(&motion.id), Some(&motion));
    });
}

#[gpui_kit::test]
fn path_handle_uses_the_input_pose_of_its_driven_bone(cx: &mut TestAppContext) {
    let (h, bones, _) = arm_with(cx, |j| {
        j["slots"][0]["bone"] = "upper".into();
        j["slots"][0]["attachment"] = "line".into();
        j["skins"] = serde_json::json!([{"name":"default","attachments":{"track":{"line":{"type":"path","vertexCount":6,"vertices":[0,0,10,0,20,0,30,0,40,0,50,0]}}}}]);
        j["constraints"] = serde_json::json!([{"type":"path","name":"follow","slot":"track","bones":["upper"]}, {"type":"path","name":"second","slot":"track","bones":["control"]}]);
    });
    present_canvas(&h, cx);
    h.view.read_with(cx, |v, _| {
        let f = &v
            .modeling_frame_for(v.presentation.viewport_slots[0])
            .unwrap()
            .canvas;
        let model = v.editor.document().unwrap().skeletal_document();
        for ((id, bone), x) in model
            .skeletal_constraint_order()
            .iter()
            .zip([&bones[0], &bones[2]])
            .zip([10., 20.])
        {
            let record = model.skeletal_constraint(id).unwrap();
            let path = f.constraint_path(record).unwrap();
            assert_eq!(path.handle(0., true), [x, 0.]);
            assert_eq!(
                f.constraint_bone_world(bone).unwrap().origin,
                path.handle(0., true)
            );
        }
    });
}

#[gpui_kit::test]
fn pinned_skin_mapping_survives_exit_redraw(cx: &mut TestAppContext) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path).unwrap();
    let m = doc.skeletal_document();
    let skin = &m.skin_order()[0];
    let key = format!(
        "skin-map-{skin}-{}",
        m.skin(skin).unwrap().entries[0].placeholder_id
    );
    let h = setup_with_document(cx, doc, tempfile::tempdir().unwrap());
    show(&h, PanelKind::Skins, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("Skins-{skin}"), cx);
        w.render_frame(cx);
        w.click("property-inspection-lock", cx);
        w.render_frame(cx);
        assert_eq!(w.find("property-inspection-lock").checked(), Some(true));
        assert!(w.find(format!("{key}-locate")).visible());
        h.view.update(cx, |v, cx| {
            v.editor.request_exit().unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find(format!("{key}-locate")).is_none());
        assert!(w.find(key).visible());
    });
}

#[gpui_kit::test]
fn constraint_workflow_slider_menu_binds_motion_and_optional_driver(cx: &mut TestAppContext) {
    use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind, SliderSource};
    let (h, bones, _) = arm_with(cx, |s| {
        s["animations"] =
            serde_json::json!({"lift":{"bones":{"upper":{"rotate":[{},{"time":1,"value":90}]}}}});
    });
    show(&h, PanelKind::Constraints, cx);
    for driven in [false, true] {
        h.in_window(cx, |w, cx| {
            h.view.update(cx, |v, cx| {
                let document = v.editor.active_id().unwrap();
                v.editor
                    .select_workspace_objects(
                        document,
                        vec![ObjectRef::new(ObjectKind::Bone, &bones[2])],
                    )
                    .unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.click("constraints-create", cx);
            w.render_frame(cx);
            w.within("popup-menu").hover(4usize, cx);
            w.render_frame(cx);
            w.within("submenu")
                .within("popup-menu")
                .click(usize::from(driven), cx);
            w.render_frame(cx);
            let v = h.view.read(cx);
            let doc = v.editor.document().unwrap();
            let model = doc.skeletal_document();
            assert_eq!(
                model.skeletal_constraint_order().len(),
                1,
                "{:?}",
                v.feedback.error
            );
            let constraint = model
                .skeletal_constraint(&model.skeletal_constraint_order()[0])
                .unwrap();
            assert_eq!(model.motion(&constraint.target).unwrap().name, "lift");
            assert!(constraint.bones.is_empty());
            assert!(
                constraint
                    .setup_channels()
                    .contains(&(ConstraintChannel::Mix, 0.))
            );
            let ConstraintKind::Slider { source, .. } = &constraint.kind else {
                unreachable!()
            };
            if driven {
                assert!(matches!(source,SliderSource::Bone{bone,..} if bone==&bones[2]));
                assert!(
                    !constraint
                        .setup_channels()
                        .iter()
                        .any(|(ch, _)| *ch == ConstraintChannel::Time)
                );
            } else {
                assert_eq!(*source, SliderSource::Manual);
            }
            assert_eq!(doc.history_lengths(), (1, 0));
            h.view.update(cx, |v, cx| {
                v.run_command(zipzi_editor_core::CommandId::Undo, w, cx)
            });
            w.render_frame(cx);
            assert!(
                h.document(cx)
                    .skeletal_document()
                    .skeletal_constraint_order()
                    .is_empty()
            );
        });
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn bone_tree_channel_sources_offer_binding_and_weight(cx: &mut TestAppContext) {
    let (h, bones, _) = arm(cx, false);
    show(&h, PanelKind::BoneTree, cx);
    for channel in [0usize, 1] {
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.right_click(format!("bone-item-Skeletal(Bone):{}", bones[0]), cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let source = (0..40usize)
                .find(|i| {
                    w.within("popup-menu")
                        .try_find(*i)
                        .is_some_and(|item| item.label() == Some("Function source"))
                })
                .unwrap();
            w.within("popup-menu").hover(source, cx);
            w.render_frame(cx);
            w.within("submenu").within("popup-menu").hover(channel, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click("property-fixed", cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click("property-source-number", cx);
            w.press("cmd-a", cx);
            w.input("0.5", cx);
            w.render_frame(cx);
            w.click("property-source-apply", cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
    }
    let model = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().skeletal_document());
    let app = model
        .function_applications(zipzi_core::function::CHARACTER_INSTANCE)
        .find(|app| app.bone_channel().is_some_and(|(id, _)| id == bones[0]))
        .unwrap();
    assert!(app.weight().is_some());
}

#[gpui_kit::test]
fn constraint_properties_omit_function_sources(cx: &mut TestAppContext) {
    let (h, _, _) = arm_with(cx, |s| {
        s["constraints"] =
            serde_json::json!([{"type":"slider","name":"turn","animation":"lift","time":0.2}]);
        s["animations"] =
            serde_json::json!({"lift":{"bones":{"upper":{"rotate":[{},{"time":1,"value":15}]}}}});
    });
    let id = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()[0]
            .clone()
    });
    let button = format!("property-source-{id}-Time");
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| w.click(format!("Constraints-{id}"), cx));
    super::super::properties::show(&h, "constraint-skins", cx);
    h.in_window(cx, |w, _| {
        w.find("constraint-skins");
        assert!(w.try_find(button).is_none());
    });
}

#[gpui_kit::test]
fn constraint_property_connects_constant_without_parameter_and_disconnects(
    cx: &mut TestAppContext,
) {
    use zipzi_core::skeleton::ConstraintChannel;
    let (h, _, _) = arm_with(cx, |s| {
        s["constraints"] =
            serde_json::json!([{"type":"slider","name":"turn","animation":"lift","time":0.2}]);
        s["animations"] =
            serde_json::json!({"lift":{"bones":{"upper":{"rotate":[{},{"time":1,"value":15}]}}}});
    });
    let id = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint_order()[0]
            .clone()
    });
    let button = format!("constraint-sources-{id}");
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| w.click(format!("Constraints-{id}"), cx));

    for (choice, expected) in [("property-fixed", Some(0.4)), ("property-disconnect", None)] {
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click(button.clone(), cx);
            w.render_frame(cx);
            w.within("popup-menu").hover(0usize, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click(choice, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            if expected.is_some() {
                w.click("property-source-number", cx);
                w.press("cmd-a", cx);
                w.input("0.4", cx);
                w.render_frame(cx);
            }
            w.click("property-source-apply", cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.read_with(cx, |v, _| {
            let doc = v.editor.document().unwrap().skeletal_document();
            assert_eq!(
                doc.skeletal_constraint(&id).unwrap().setup[&ConstraintChannel::Time],
                0.2
            );
            let value = zipzi_core::evaluation::sample_character_inputs(&doc, |_| None, None)
                .unwrap()
                .and_then(|m| m.channels.get(&id)?.get(&ConstraintChannel::Time).copied());
            assert_eq!(value, expected, "{:?}", v.feedback.error);
        });
    }
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
        let doc = v.editor.document().unwrap().skeletal_document();
        let values = zipzi_core::evaluation::sample_character_inputs(&doc, |_| None, None)
            .unwrap()
            .unwrap();
        assert_eq!(values.channels[&id][&ConstraintChannel::Time], 0.4);
    });
}

#[gpui_kit::test]
fn ordered_function_insertion_commits_one_undo_and_reorder_previews_the_call(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ordered.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/properties/look-at-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let ids = doc.skeletal_document().skeletal_constraint_order().to_vec();
    let model = doc.skeletal_document();
    let bone = |n| {
        model
            .bone_order()
            .iter()
            .position(|b| b == &format!("61000000-0000-4000-8000-{n:012}"))
            .unwrap()
            + 1
    };
    let (head, eye, lid) = (bone(2), bone(4), bone(5));
    let h = setup_with_document(cx, doc, dir);
    show(&h, PanelKind::Constraints, cx);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.render_frame(cx);
        let pos = |w: &gpui_kit::Window, i: usize| {
            w.find(format!("Constraints-{}", ids[i])).bounds().center()
        };
        let start = pos(w, 1);
        press(w, start, cx);
        slide(w, start + point(px(6.), px(0.)), false, cx);
        slide(w, pos(w, 0), false, cx);
        w.render_frame(cx);
        let preview = h.view.read(cx).authoring.constraint_order.as_ref().unwrap();
        assert_eq!(preview.plan.solve_order()[0], ids[1]);
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            (0, 0)
        );
        release(w, pos(w, 0), cx);
    });
    h.view.update(cx, |v, cx| {
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .skeletal_constraint_order()[0],
            ids[1]
        );
        v.editor.execute(EditorCommand::Undo).unwrap();
        v.redraw(cx);
    });
    cx.run_until_parked();
    for cancel in [true, false] {
        menu(&h, 4, cx);
        cx.run_until_parked();
        if !cancel {
            for (key, n) in [
                ("ordered-position", 1),
                ("ordered-input-angle", head),
                ("ordered-bone-0", eye),
                ("ordered-bone-1", lid),
            ] {
                h.in_window(cx, |w, cx| {
                    w.render_frame(cx);
                    w.click(key, cx);
                });
                cx.run_until_parked();
                h.in_window(cx, |w, cx| {
                    w.render_frame(cx);
                    w.click(format!("{key}-choice-{n}"), cx);
                });
                cx.run_until_parked();
            }
        }
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click(
                if cancel {
                    "ordered-cancel"
                } else {
                    "ordered-apply"
                },
                cx,
            );
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.update(cx,|v,_|{
            let doc=v.editor.document().unwrap();
            let model=doc.skeletal_document();
            assert_eq!(doc.history_lengths().0,usize::from(!cancel),"{:?}",v.feedback.error);
            if !cancel{
                let step=model.skeletal_constraint(&model.skeletal_constraint_order()[1]).unwrap();
                assert_ne!(step.id,ids[1]);
                assert_eq!(step.bones,model.skeletal_constraint(&ids[1]).unwrap().bones);
                let zipzi_core::skeleton::ConstraintKind::Function{inputs,..}=&step.kind else{panic!()};
                assert!(matches!(&inputs["angle"],zipzi_core::skeleton::SolverSource::LocalRotation{bone} if bone==&model.bone_order()[head-1]));
                v.editor.execute(EditorCommand::Undo).unwrap();
                assert_eq!(v.editor.document().unwrap().skeletal_document().skeletal_constraint_order(),ids);
            }
        });
    }
}

#[gpui_kit::test]
fn parameter_ik_and_bone_share_one_track_without_highlighting_the_read_only_goal(
    cx: &mut TestAppContext,
) {
    use zipzi_core::skeleton::{BoneChannel, ConstraintChannel};
    use zipzi_editor_core::TimelineChannelId;
    let (h, bones, _) = arm(cx, true);
    let upper = ObjectRef::new(ObjectKind::Bone, &bones[0]);
    let forearm = ObjectRef::new(ObjectKind::Bone, &bones[1]);
    let goal = ObjectRef::new(ObjectKind::Bone, &bones[2]);
    let (axis, ik) = h.view.update(cx, |v, cx| {
        let editor = &mut v.editor;
        let id = editor.active_id().unwrap();
        editor
            .execute(EditorCommand::CreateParameter(Default::default()))
            .unwrap();
        let doc = editor.document().unwrap();
        let axis = doc.parameters()[0].id.clone();
        let constraint = doc.skeletal_document().skeletal_constraint_order()[0].clone();
        editor.open_character_axis(id, &axis).unwrap();
        for (at, key) in [
            (
                -1.,
                StateProperty::Constraint {
                    constraint: constraint.clone(),
                    channel: ConstraintChannel::Mix,
                },
            ),
            (
                0.,
                StateProperty::Bone {
                    bone: forearm.id.clone(),
                    channel: BoneChannel::Rotation,
                },
            ),
        ] {
            editor
                .execute(EditorCommand::SetPreviewParameter {
                    parameter_id: axis.clone(),
                    value: at,
                })
                .unwrap();
            let view = editor.document().unwrap().parameter_timeline().unwrap();
            editor
                .add_parameter_property(id, view.source(), &TimelineChannelId::Property(key))
                .unwrap();
            if at == -1. {
                editor
                    .execute(EditorCommand::SetPreviewParameter {
                        parameter_id: axis.clone(),
                        value: 1.,
                    })
                    .unwrap();
                editor.key_function_selection(id).unwrap();
            }
        }
        v.redraw(cx);
        (axis, ObjectRef::new(ObjectKind::RigConstraint, constraint))
    });
    show(&h, PanelKind::Parameters, cx);
    h.in_window(cx, |w, cx| w.click("parameters-filter-related", cx));
    let name = format!("parameter-name-{axis}");
    let link = format!("parameter-indirect-{axis}");
    for (selection, direct, indirect, marked) in [
        (vec![ik.clone()], true, false, vec![-1, 1]),
        (vec![upper], false, true, vec![]),
        (vec![forearm.clone()], true, true, vec![0]),
        (vec![ik, forearm], true, true, vec![-1, 0, 1]),
        (vec![goal], false, false, vec![]),
    ] {
        h.update_view(cx, |v, _, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor.select_workspace_objects(id, selection).unwrap();
            v.redraw(cx);
        });
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert_eq!(w.try_find(name.clone()).is_some(), direct || indirect);
            assert_eq!(w.try_find(link.clone()).is_some(), indirect);
            if direct || indirect {
                assert_eq!(
                    w.find(name.clone())
                        .label()
                        .unwrap()
                        .contains("Directly controls"),
                    direct
                );
                for x in [-1, 0, 1] {
                    assert_eq!(
                        w.find(format!("parameter-key-{axis}-{x}")).selected(),
                        Some(marked.contains(&x)),
                        "axis position {x}, expected keys {marked:?}"
                    );
                }
            }
        });
    }
}

#[gpui_kit::test]
fn bone_shortcuts_start_ik_from_tree_cancel_then_commit_from_canvas(cx: &mut TestAppContext) {
    use gpui_kit::{Focusable, component::WindowExt};
    let (h, bones, _) = arm(cx, false);
    show(&h, PanelKind::BoneTree, cx);
    present_canvas(&h, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-label-{}", bones[1]), cx);
        w.press("i", cx);
        w.render_frame(cx);
        assert_eq!(
            h.view
                .read(cx)
                .constraint_draft()
                .unwrap()
                .hint()
                .as_deref(),
            Some(crate::t!("skeletal.pick_ik").as_ref())
        );
        w.press("p", cx);
        assert!(!w.has_active_dialog(cx));
        w.press("escape", cx);
        assert!(h.view.read(cx).constraint_draft().is_none());
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
    h.update_view(cx, |view, w, cx| {
        view.editor
            .execute(EditorCommand::SelectObjects(
                [1, 0]
                    .map(|i| ObjectRef::new(ObjectKind::Bone, &bones[i]))
                    .to_vec(),
            ))
            .unwrap();
        let binding = view.editor.primary_viewport_binding().unwrap();
        let surface = view.viewport_surface(binding.viewport, cx).unwrap();
        w.focus(&surface.read(cx).focus_handle(cx), cx);
        view.redraw(cx);
    });
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.press("p", cx);
        assert!(!w.has_active_dialog(cx));
        w.press("i", cx);
        w.render_frame(cx);
        assert!(h.view.read(cx).constraint_draft().is_some());
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
        w.click(format!("bone-label-{}", bones[2]), cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(h.view.read(cx).constraint_draft().is_none());
        let doc = h.document(cx);
        let model = doc.skeletal_document();
        let ik = model
            .skeletal_constraint(&model.skeletal_constraint_order()[0])
            .unwrap();
        assert_eq!(ik.bones, bones[..2]);
        assert_eq!(ik.target, bones[2]);
        assert_eq!(doc.history_lengths(), (1, 0));
        w.press("secondary-z", cx);
        assert!(
            h.document(cx)
                .skeletal_document()
                .skeletal_constraint_order()
                .is_empty()
        );
    });
}

#[gpui_kit::test]
fn bone_shortcuts_parent_picker_requires_submit_and_undo_restores_parent(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let (h, bones, _) = arm(cx, false);
    cx.update(|cx| cx.set_reduce_motion(true));
    show(&h, PanelKind::BoneTree, cx);
    let parent = |cx: &gpui_kit::App| {
        h.document(cx)
            .skeletal_document()
            .bone(&bones[1])
            .unwrap()
            .parent_bone()
            .unwrap()
            .to_owned()
    };
    for submit in [false, true] {
        h.in_window(cx, |w, cx| {
            w.click(format!("bone-label-{}", bones[1]), cx);
            w.press("p", cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert!(w.find("move-destination-picker").visible());
            assert_eq!(parent(cx), bones[0]);
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            w.within("move-destination-select").click("input", cx);
            w.press("secondary-a", cx);
            w.input("control", cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| w.press("enter", cx));
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert_eq!(parent(cx), bones[0]);
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            w.click(
                if submit {
                    "move-destination-submit"
                } else {
                    "move-destination-cancel"
                },
                cx,
            );
            w.render_frame(cx);
            assert!(!w.has_active_dialog(cx));
            if submit {
                assert_eq!(parent(cx), bones[2]);
                assert_eq!(h.document(cx).history_lengths(), (1, 0));
            } else {
                assert_eq!(h.document(cx).history_lengths(), (0, 0));
            }
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert_eq!(
                h.view.read(cx).focused_input_target(w, cx),
                Some(crate::input_routing::LocalTarget::Panel(
                    PanelKind::BoneTree
                ))
            );
            if submit {
                w.press("secondary-z", cx);
            }
            assert_eq!(parent(cx), bones[0]);
        });
    }
}

#[gpui_kit::test]
fn bone_shortcuts_live2d_leaves_p_free_and_personal_keys_replace_presets(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    use zipzi_editor_core::{CommandId, ShortcutOverride, ShortcutOverrides, ShortcutPreset};
    let (h, bones, _) = arm(cx, false);
    cx.update(|cx| cx.set_reduce_motion(true));
    show(&h, PanelKind::BoneTree, cx);
    h.in_window(cx, |w, cx| {
        w.click(format!("bone-label-{}", bones[1]), cx);
        w.press("secondary-shift-k", cx);
        w.render_frame(cx);
        w.click("Live2D", cx);
        w.render_frame(cx);
        w.click("shortcut-apply", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).shortcut_preset, ShortcutPreset::Live2D);
        w.press("p", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        assert!(!w.has_active_dialog(cx));
        w.press("i", cx);
        assert!(h.view.read(cx).constraint_draft().is_some());
        w.press("escape", cx);
        let config = ShortcutOverrides {
            preset: ShortcutPreset::Live2D,
            bindings: [(CommandId::SetBoneParent, "u"), (CommandId::StartIk, "p")]
                .map(|(command, key)| ShortcutOverride {
                    platform: None,
                    command,
                    keys: vec![key.into()],
                })
                .to_vec(),
        };
        cx.global::<crate::settings::Settings>()
            .store
            .write("keybindings.json", &config)
            .unwrap();
        crate::keybindings::reload(cx);
        w.press("i", cx);
        assert!(h.view.read(cx).constraint_draft().is_none());
        w.press("p", cx);
        assert!(h.view.read(cx).constraint_draft().is_some());
        w.press("escape", cx);
        w.press("u", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.find("move-destination-picker").visible());
        w.press("escape", cx);
        assert!(!w.has_active_dialog(cx));
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}
