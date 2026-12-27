use super::support;
use std::sync::Arc;
use zipzi_editor_core::*;

fn pair(editor: &mut Editor) -> [ViewportBinding; 2] {
    let ids = [ViewportId::new(), ViewportId::new()];
    for (index, id) in ids.into_iter().enumerate() {
        editor.register_viewport(id);
        editor.set_viewport_metrics(
            id,
            ViewportMetrics {
                width: 512. + index as f32 * 100.,
                height: 512.,
                scale_factor: 2.,
            },
        );
    }
    ids.map(|id| editor.viewport_binding(id).unwrap())
}

#[test]
fn cancel_command_only_releases_its_target_viewport() -> anyhow::Result<()> {
    let (document, _assets) = support::sample_document()?;
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [a, b] = pair(&mut editor);
    let frame = editor.preview_for(a)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let original = editor.document().unwrap().selected_vertex_positions();
    let point = editor.overlay_for_viewport(a).vertices[0].position;
    let token = editor
        .begin_canvas_gesture(a, point, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ViewportPoint {
                x: point.x + 20.,
                y: point.y,
            },
            left_down: true,
        },
    )?;
    let candidate = editor.document().unwrap().selected_vertex_positions();
    assert_ne!(candidate, original);
    editor.dispatch(editor.command_for_viewport(
        CommandId::CancelGesture,
        b,
        CommandSource::Shortcut,
    ))?;
    assert!(editor.viewport_interaction_valid(token));
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        candidate
    );
    editor.dispatch(editor.command_for_viewport(
        CommandId::CancelGesture,
        a,
        CommandSource::Shortcut,
    ))?;
    assert!(!editor.viewport_interaction_active());
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        original
    );

    // Core dispatch must also release navigation without depending on UI cleanup.
    let pan = editor.begin_viewport_navigation(a)?;
    editor.dispatch(editor.command_for_viewport(
        CommandId::CancelGesture,
        b,
        CommandSource::Direct,
    ))?;
    assert!(editor.viewport_interaction_valid(pan));
    editor.dispatch(editor.command_for_viewport(
        CommandId::CancelGesture,
        a,
        CommandSource::Direct,
    ))?;
    assert!(!editor.viewport_interaction_active());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn modeling_instances_share_content_but_keep_requests_images_and_hit_geometry_independent()
-> anyhow::Result<()> {
    let (document, _assets) = support::sample_document()?;
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [a, b] = pair(&mut editor);
    let first = editor.preview_for(a)?.canvas.unwrap();
    let second = editor.preview_for(b)?.canvas.unwrap();
    assert_eq!(first.version.request, second.version.request);
    assert!(Arc::ptr_eq(&first.geometry, &second.geometry));
    assert_ne!(first.transform, second.transform);
    assert_eq!(editor.evaluation_count(), 1);
    assert!(editor.present_frame(second.clone()));
    assert!(editor.present_frame(first.clone()));
    editor.pan_viewport(a, ViewportPoint { x: 20., y: 10. })?;
    let moved = editor.preview_for_if_needed(a)?.unwrap().canvas.unwrap();
    assert!(editor.preview_for_if_needed(b)?.is_none());
    assert!(Arc::ptr_eq(&first.geometry, &moved.geometry));
    assert!(editor.present_frame(moved.clone()));
    assert!(editor.has_presented_frame(Some(second.version)));
    assert!(!editor.has_presented_frame(Some(first.version)));
    assert!(editor.has_presented_frame(Some(moved.version)));
    let original = editor.document().unwrap().selected_vertex_positions();
    let point = editor.overlay_for_viewport(b).vertices[0].position;
    let token = editor
        .begin_canvas_gesture(b, point, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ViewportPoint {
                x: point.x + 20.,
                y: point.y,
            },
            left_down: true,
        },
    )?;
    assert_ne!(
        editor.document().unwrap().selected_vertex_positions(),
        original
    );
    assert!(!crate::support::pointer_input_for(
        &mut editor,
        a,
        CanvasInput::Move {
            point,
            left_down: false
        }
    )?);
    assert!(editor.viewport_interaction_valid(token));
    let candidate_a = editor.preview_for(a)?.canvas.unwrap();
    let candidate_b = editor.preview_for(b)?.canvas.unwrap();
    assert!(editor.present_frame(candidate_a.clone()));
    assert!(editor.present_frame(candidate_b.clone()));
    editor.set_viewport_visible(a.viewport, false);
    assert!(editor.viewport_interaction_valid(token));
    assert!(editor.has_presented_frame(Some(candidate_b.version)));
    assert!(!editor.present_frame(candidate_a));
    editor.cancel_viewport_interaction(token);
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        original
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn animation_instances_reuse_one_content_evaluation_and_accept_independent_intermediate_views()
-> anyhow::Result<()> {
    let (document, _assets) = support::animation_document()?;
    let mut editor = Editor::from_document(document);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let [a, b] = pair(&mut editor);
    let motion = editor.document().unwrap().motion_resources()[0]
        .selection
        .clone();
    editor.select_motion(a.document, motion)?;
    let [a, b] = [a, b].map(|binding| editor.viewport_binding(binding.viewport).unwrap());
    let mut evaluator = AnimationEvaluator::default();
    let content = evaluator.evaluate(&editor.animation_request().unwrap(), |_, _| true)?;

    let (first, _) = editor
        .animation_viewport_request(a, content.identity)
        .unwrap();
    let (second, _) = editor
        .animation_viewport_request(b, content.identity)
        .unwrap();
    for binding in [a, b] {
        assert!(
            !editor
                .viewport_state(binding.document, binding.viewport)
                .unwrap()
                .default_fit
        );
    }
    assert_eq!(first.content, second.content);
    assert_ne!(first.metrics, second.metrics);
    editor.pan_viewport(a, ViewportPoint { x: 10., y: -5. })?;
    assert!(editor.animation_request().is_none());
    let (newer, _) = editor
        .animation_viewport_request(a, content.identity)
        .unwrap();
    assert!(
        editor
            .animation_viewport_request(b, content.identity)
            .is_none()
    );
    assert!(editor.present_animation_viewport(first, content.snapshot.clone()));
    assert!(editor.present_animation_viewport(newer, content.snapshot.clone()));
    // Another viewport may complete this same content after the first has advanced.
    assert!(editor.present_animation_viewport(second, content.snapshot.clone()));
    assert!(editor.can_display_animation_viewport(second));
    editor.set_viewport_metrics(
        a.viewport,
        ViewportMetrics {
            width: 900.,
            height: 400.,
            scale_factor: 1.,
        },
    );
    assert!(editor.can_display_animation_viewport(second));
    assert!(editor.animation_request().is_none());
    let (resized, _) = editor
        .animation_viewport_request(a, content.identity)
        .unwrap();
    editor.set_viewport_visible(a.viewport, false);
    editor.set_viewport_visible(a.viewport, true);
    assert!(!editor.present_animation_viewport(resized, content.snapshot.clone()));
    assert!(editor.can_display_animation_viewport(second));
    let rebound = editor.viewport_binding(a.viewport).unwrap();
    let (replacement, _) = editor
        .animation_viewport_request(rebound, content.identity)
        .unwrap();
    assert!(editor.present_animation_viewport(replacement, content.snapshot));
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn hover_and_marquee_overlays_belong_to_their_instance_and_binding() -> anyhow::Result<()> {
    let (document, _assets) = support::sample_document()?;
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [a, b] = pair(&mut editor);
    for binding in [a, b] {
        let frame = editor.preview_for(binding)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
    }
    let point = editor.overlay_for_viewport(b).vertices[0].position;
    crate::support::pointer_input_for(
        &mut editor,
        b,
        CanvasInput::Move {
            point,
            left_down: false,
        },
    )?;
    assert!(
        editor
            .overlay_for_viewport(b)
            .vertices
            .iter()
            .any(|vertex| vertex.hovered)
    );
    assert!(
        !editor
            .overlay_for_viewport(a)
            .vertices
            .iter()
            .any(|vertex| vertex.hovered)
    );
    crate::support::pointer_input_for(&mut editor, a, CanvasInput::Leave)?;
    assert!(
        editor
            .overlay_for_viewport(b)
            .vertices
            .iter()
            .any(|vertex| vertex.hovered)
    );
    editor.set_viewport_visible(b.viewport, false);
    editor.set_viewport_visible(b.viewport, true);
    let rebound = editor.viewport_binding(b.viewport).unwrap();
    let frame = editor.preview_for(rebound)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    assert!(
        !editor
            .overlay_for_viewport(rebound)
            .vertices
            .iter()
            .any(|vertex| vertex.hovered)
    );
    let token = editor
        .begin_canvas_gesture(a, ViewportPoint { x: 5., y: 5. }, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ViewportPoint { x: 60., y: 50. },
            left_down: true,
        },
    )?;
    assert!(editor.overlay_for_viewport(a).marquee.is_some());
    assert!(editor.overlay_for_viewport(rebound).marquee.is_none());
    editor.cancel_viewport_interaction(token);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn hiding_or_destroying_a_domain_input_owner_cancels_its_candidate_without_a_ui_token()
-> anyhow::Result<()> {
    for destroy in [false, true] {
        let (document, _assets) = support::sample_document()?;
        let mut editor = Editor::from_document(document);
        editor.enter_setup(editor.active_id().unwrap())?;
        let [a, b] = pair(&mut editor);
        let frame = editor.preview_for(a)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        let original = editor.document().unwrap().selected_vertex_positions();
        let point = editor.overlay_for_viewport(a).vertices[0].position;
        crate::support::pointer_input_for(
            &mut editor,
            a,
            CanvasInput::Down {
                primary: false,
                point,
                shift: false,
                alt: false,
            },
        )?;
        crate::support::pointer_input_for(
            &mut editor,
            a,
            CanvasInput::Move {
                point: ViewportPoint {
                    x: point.x + 30.,
                    y: point.y,
                },
                left_down: true,
            },
        )?;
        assert!(editor.gesture_active());
        if destroy {
            editor.unregister_viewport(a.viewport);
        } else {
            editor.set_viewport_visible(a.viewport, false);
        }
        assert!(!editor.gesture_active());
        assert_eq!(
            editor.document().unwrap().selected_vertex_positions(),
            original
        );
        assert!(editor.viewport_binding_valid(b));
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn skeletal_motion_import_edit_skin_and_undo_in_animation_workspace() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    std::fs::write(
        tmp.path().join("page.png"),
        include_bytes!("../fixtures/accent.png"),
    )?;
    std::fs::write(
        tmp.path().join("rig.atlas"),
        "page.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
    )?;
    let json = tmp.path().join("rig.json");
    std::fs::write(
        &json,
        r#"{"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"}],"slots":[{"name":"face","bone":"root","attachment":"tile"}],"skins":[{"name":"default","attachments":{"face":{"tile":{"width":2,"height":2}}}},{"name":"wide","attachments":{"face":{"tile":{"width":8,"height":2}}}}],"animations":{"wave":{"bones":{"root":{"translatex":[{},{"time":1,"value":10}]}}}}}"#,
    )?;
    let (doc, _) = Document::import_spine(&json)?;
    let mut editor = Editor::from_document(doc);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let [viewport, _] = pair(&mut editor);
    let id = viewport.document;
    let motion = editor.document().unwrap().motion_resources()[0]
        .selection
        .clone();
    editor.select_motion(id, motion)?;
    let mut eval = AnimationEvaluator::default();
    let sample = |editor: &mut Editor, evaluator: &mut AnimationEvaluator| -> anyhow::Result<f32> {
        editor.seek_timeline(id, 0.5)?;
        let request = editor.animation_request().unwrap();
        let frame = evaluator.evaluate(&request, |_, _| true)?.scene;
        let active = frame
            .viewport_frame
            .drawables
            .iter()
            .find(|d| d.visible)
            .unwrap();
        Ok(active.positions[0].x)
    };
    assert!((sample(&mut editor, &mut eval)? - 4.).abs() < 1e-5);
    editor.enter_setup(id)?;
    let doc = editor.document().unwrap();
    let state = doc.skeletal_document();
    let rig = state.rig().unwrap();
    let bone = &rig.bones[0];
    let mut local = bone.setup;
    local.x = 2.;
    editor.execute_for(
        id,
        EditorCommand::SetBoneSetup {
            bone: zipzi_core::skeleton::Bone {
                setup: local,
                ..bone.clone()
            },
            expected_revision: doc.model_generation(),
        },
    )?;
    editor.resume_function(id)?;
    assert!((sample(&mut editor, &mut eval)? - 6.).abs() < 1e-5);
    editor.enter_setup(id)?;
    editor.execute_for(
        id,
        EditorCommand::SetSetupSkins {
            skins: vec![rig.skins[1].id.clone()],
            expected_revision: editor.document().unwrap().model_generation(),
        },
    )?;
    editor.resume_function(id)?;
    assert!((sample(&mut editor, &mut eval)? - 3.).abs() < 1e-5);
    editor.execute_for(id, EditorCommand::Undo)?;
    assert!((sample(&mut editor, &mut eval)? - 6.).abs() < 1e-5);
    Ok(())
}

#[test]
fn modeling_imported_skin_mapping_slot_selection_and_signed_bone_picking() -> anyhow::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/neutral-tint.json");
    let (doc, _) = Document::import_spine(&path)?;
    let model = doc.skeletal_document();
    let rig = model.rig().unwrap();
    let tip = rig.bones.iter().find(|b| b.length < 0.).unwrap();
    let root = rig.bones.iter().find(|b| b.parent_id.is_none()).unwrap();
    let r = |kind, id: &str| ObjectRef::new(kind, id);
    let slot = &rig.slots[0];
    let tree = doc.bone_tree();
    fn node<'a>(tree: &'a [TreeNode], id: &str) -> Option<&'a TreeNode> {
        tree.iter().find_map(|n| {
            if n.id == id {
                Some(n)
            } else {
                node(&n.children, id)
            }
        })
    }
    let skin = &rig.skins[0];
    assert!(node(&tree, &skin.id).is_none());
    let mesh = &skin.entries[0].target_id;
    let bone_node = node(&tree, &tip.id).unwrap();
    assert!(bone_node.children.iter().any(|n| n.id == slot.id));
    let slot_row = node(&tree, &slot.id).unwrap();
    assert!(
        slot_row
            .children
            .iter()
            .any(|row| row.id == *mesh && row.region)
    );
    assert_eq!(
        slot_row
            .children
            .iter()
            .filter(|row| row.id == *mesh)
            .count(),
        1
    );
    assert!(node(&tree, &slot.placeholders[0].id).is_none());

    let mut editor = Editor::from_document(doc);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [view, _] = pair(&mut editor);
    editor.set_viewport_zoom(view, 1., None)?;
    let frame = editor.preview_for(view)?.canvas.unwrap();
    let t = frame.transform;
    let tool = ToolId::Select;
    let hit = |x: f32| {
        frame.geometry.hit(
            t.to_viewport(ModelPoint { x, y: 0. }),
            t,
            &[],
            tool,
            Default::default(),
        )
    };
    assert_eq!(
        hit(root.setup.x as f32),
        Some(HitTarget::Object(r(ObjectKind::Bone, &root.id)))
    );
    assert_eq!(
        hit(tip.setup.x as f32 + tip.length * 0.5),
        Some(HitTarget::Object(r(ObjectKind::Bone, &tip.id)))
    );
    assert!(editor.present_frame(frame));
    let point = t.to_viewport(ModelPoint {
        x: tip.setup.x as f32 + tip.length * 0.5,
        y: 0.,
    });
    let token = editor
        .begin_canvas_gesture(view, point, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
    assert_eq!(
        editor.document().unwrap().context().inspected,
        Some(r(ObjectKind::Bone, &tip.id))
    );
    editor.execute(EditorCommand::SelectObject(r(ObjectKind::Slot, &slot.id)))?;
    let overlay = editor.overlay_for_viewport(view);
    assert!(
        overlay
            .bones
            .iter()
            .any(|b| b.selected && b.tip.x < b.origin.x)
    );
    assert!(!overlay.accent_lines.is_empty());
    let toggle = editor.command_for_viewport(CommandId::ToggleBones, view, CommandSource::Toolbar);
    assert!(editor.command_state(toggle).checked);
    editor.dispatch(toggle)?;
    assert!(!editor.command_state(toggle).checked);
    assert_eq!(editor.overlay_for_viewport(view).bones.len(), 1);
    assert!(editor.overlay_for_viewport(view).bones[0].selected);
    editor.execute(EditorCommand::SelectObjects(Vec::new()))?;
    assert!(editor.overlay_for_viewport(view).bones.is_empty());
    assert!(editor.document().unwrap().history_lengths().0 == 0);
    Ok(())
}

#[test]
fn modeling_bone_icons_use_authored_transforms_and_pick_the_top_ik_control() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("actor.json");
    std::fs::write(
        tmp.path().join("page.png"),
        include_bytes!("../fixtures/accent.png"),
    )?;
    std::fs::write(
        tmp.path().join("actor.atlas"),
        "page.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
    )?;
    std::fs::write(
        &path,
        r#"{
        "skeleton": {"spine":"4.3.26"},
        "bones":[
            {"name":"root"},
            {"name":"goal","parent":"root","x":50,"rotation":30,"icon":"arrowRight","iconSize":2,"iconRotation":60},
            {"name":"arm","parent":"root","length":50},
            {"name":"overlap","parent":"root","x":50},
            {"name":"cross","parent":"root","x":100,"iconSize":2,"iconRotation":90},
            {"name":"visual","parent":"root","x":150,"icon":"ik"},
            {"name":"arm_r_1_idle2","parent":"root","x":200,"icon":"circle"},
            {"name":"arm_r_2_idle","parent":"arm_r_1_idle2","x":-0.03278,"y":-0.01656,"length":106.61,"rotation":-94.44},
            {"name":"sleeve","parent":"root","x":320,"length":50},
            {"name":"cloak","parent":"root","x":333,"length":25},
            {"name":"arrow","parent":"cloak","x":14,"icon":"arrowRight"},
            {"name":"wrist","parent":"sleeve","x":50,"length":10},
            {"name":"invisible","parent":"root","x":400,"length":40,"iconSize":0}
        ],
        "constraints":[
            {"type":"ik","name":"reach","bones":["arm"],"target":"goal"},
            {"type":"ik","name":"disabled","bones":["cloak"],"target":"goal","mix":0},
            {"type":"ik","name":"skin only","bones":["sleeve"],"target":"goal","skin":true}
        ],
        "slots":[{"name":"image","bone":"root","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"image":{"tile":{"width":2,"height":2}}}}]
    }"#,
    )?;
    let (doc, _) = Document::import_spine(&path)?;
    let model = doc.skeletal_document();
    let object = |name| {
        ObjectRef::new(
            ObjectKind::Bone,
            &model
                .rig()
                .unwrap()
                .bones
                .iter()
                .find(|b| b.name == name)
                .unwrap()
                .id,
        )
    };
    let goal = object("goal");
    let overlap = object("overlap");
    let mut editor = Editor::from_document(doc);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [view, _] = pair(&mut editor);
    for zoom in [0.5, 1., 4.] {
        editor.set_viewport_zoom(view, zoom, None)?;
        let frame = editor.preview_for(view)?.canvas.unwrap();
        let hit = |x, y| {
            frame.geometry.hit(
                frame.transform.to_viewport(ModelPoint { x, y }),
                frame.transform,
                std::slice::from_ref(&overlap),
                ToolId::Select,
                Default::default(),
            )
        };
        assert_eq!(hit(50., 0.), Some(HitTarget::Object(goal.clone())));
        assert_eq!(hit(50., 10.), Some(HitTarget::Object(goal.clone())));
        if zoom == 0.5 {
            // This point is inside the compensated glyph at low zoom.
            assert_eq!(hit(50., 16.), Some(HitTarget::Object(goal.clone())));
        } else if zoom == 4. {
            assert_eq!(hit(50., 13.), None);
        }
        assert_eq!(hit(50., 25.), None);
        assert_eq!(hit(100., 14.), Some(HitTarget::Object(object("cross"))));
        assert_eq!(hit(100., 50.), None);
        let parent = object("arm_r_1_idle2");
        if zoom == 4. {
            let scale =
                zipzi_editor_core::canvas_style::BoneScreenSize::new(1., zoom, 0.).glyph_scale;
            let mut p = frame.transform.to_viewport(ModelPoint { x: 200., y: 0. });
            p.x += 7.8 * scale;
            p.y += 7.8 * scale;
            assert!(
                !frame
                    .geometry
                    .candidates(p, frame.transform, &[], ToolId::Select, Default::default())
                    .iter()
                    .any(|hit| hit.object == parent),
                "circle picked outside the rim and beyond the normal hit tolerance"
            );
        }
        let child = object("arm_r_2_idle");
        let at_child = frame.transform.to_viewport(ModelPoint {
            x: 199.96722,
            y: -0.01656,
        });
        let candidates = frame.geometry.candidates(
            at_child,
            frame.transform,
            std::slice::from_ref(&child),
            ToolId::Select,
            Default::default(),
        );
        assert_eq!(candidates[0].object, parent);
        assert_eq!(candidates[1].object, child);
        assert_eq!(hit(198.4, -20.), Some(HitTarget::Object(child)));
        assert_eq!(hit(333., 0.), Some(HitTarget::Object(object("cloak"))));
        assert_eq!(hit(335., 0.), Some(HitTarget::Object(object("cloak"))));
        assert_eq!(hit(347., 0.), Some(HitTarget::Object(object("arrow"))));
        assert_eq!(hit(370., 0.), Some(HitTarget::Object(object("wrist"))));
        assert_eq!(hit(420., 0.), None);
        if zoom == 4. {
            assert_eq!(hit(14., 0.93), Some(HitTarget::Object(object("arm"))));
            assert_eq!(hit(28., 2.5), None);
        }
        assert!(editor.present_frame(frame));
        let overlay = editor.overlay_for_viewport(view);
        let parent = overlay.bones.iter().find(|b| b.icon == "circle").unwrap();
        let child = overlay.bones.iter().find(|b| b.origin == at_child).unwrap();
        assert!(parent.icon_order > child.icon_order);
        let goal = overlay
            .bones
            .iter()
            .find(|b| b.icon == "arrowRight")
            .unwrap();
        assert!(goal.foreground);
        assert!(!goal.constrained);
        assert_eq!(overlay.bones.iter().filter(|b| b.constrained).count(), 1);
        assert_eq!(goal.zoom, zoom);
        assert_eq!(goal.icon_size, 2.);
        assert!((goal.icon_angle + std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert_eq!(overlay.bones.iter().filter(|b| b.foreground).count(), 2);
    }
    Ok(())
}

#[test]
fn modeling_edits_bone_handles_when_two_bone_ik_cannot_solve() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("actor.json");
    std::fs::write(
        tmp.path().join("page.png"),
        include_bytes!("../fixtures/accent.png"),
    )?;
    std::fs::write(
        tmp.path().join("actor.atlas"),
        "page.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
    )?;
    std::fs::write(
        &path,
        r#"{
        "skeleton":{"spine":"4.3.26"},
        "bones":[
            {"name":"root"},
            {"name":"upper","parent":"root","length":50},
            {"name":"lower","parent":"upper","x":50,"length":50,"inherit":"onlyTranslation","icon":"arrowUpDown"},
            {"name":"goal","parent":"root","x":80,"y":25}
        ],
        "constraints":[{"type":"ik","name":"reach","bones":["upper","lower"],"target":"goal"}],
        "slots":[{"name":"image","bone":"upper","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"image":{"tile":{"width":2,"height":2}}}}]
    }"#,
    )?;
    let (document, _) = Document::import_spine(&path)?;
    let state = document.skeletal_document();
    let bone = state
        .rig()
        .unwrap()
        .bones
        .iter()
        .find(|bone| bone.name == "lower")
        .unwrap();
    assert_eq!(bone.inherit, zipzi_core::skeleton::Inherit::OnlyTranslation);
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [view, _] = pair(&mut editor);
    editor.execute(EditorCommand::SelectObject(ObjectRef::new(
        ObjectKind::Bone,
        &bone.id,
    )))?;
    let frame = editor.preview_for(view)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let overlay = editor.overlay_for_viewport(view);
    let shown = overlay.bones.iter().find(|bone| bone.selected).unwrap();
    assert!(!shown.constrained);
    let restrictions = &overlay.feedback.bone_handle_restrictions;
    assert!(restrictions.rotate.is_none() && restrictions.translate.is_none());
    let origin = shown.origin;
    let press = ViewportPoint {
        x: origin.x + 24.,
        y: origin.y,
    };
    let token = editor
        .begin_canvas_gesture(view, press, false, false, false)?
        .capture
        .unwrap();
    let release = ViewportPoint {
        x: origin.x,
        y: origin.y - 24.,
    };
    assert!(
        editor
            .update_canvas_gesture(token, CanvasInput::Up { point: release })?
            .model_changed
    );
    let edited = editor.document().unwrap().skeletal_document();
    assert!((edited.bone(&bone.id).unwrap().setup.rotation - 90.).abs() < 0.001);
    Ok(())
}

#[test]
fn modeling_rotates_spine_bones_with_translation_only_constraints() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("actor.json");
    std::fs::write(
        tmp.path().join("page.png"),
        include_bytes!("../fixtures/accent.png"),
    )?;
    std::fs::write(
        tmp.path().join("actor.atlas"),
        "page.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
    )?;
    std::fs::write(
        &path,
        r#"{
        "skeleton":{"spine":"4.3.26"},
        "bones":[
            {"name":"root"},
            {"name":"source","parent":"root","x":20},
            {"name":"translation","parent":"root","x":50,"y":-10,"rotation":20,"icon":"arrowUpDown"},
            {"name":"rotation","parent":"root","x":-60,"y":-10,"rotation":20,"icon":"arrowUpDown"}
        ],
        "constraints":[
            {"type":"physics","name":"spring","bone":"translation","rotate":1},
            {"type":"transform","name":"position","source":"source","bones":["translation"],
                "mixRotate":0,"mixX":-1,"mixScaleX":0,"mixShearY":0,
                "properties":{"rotate":{"to":{"rotate":{}}},"x":{"to":{"x":{}}}}},
            {"type":"transform","name":"angle","source":"source","bones":["rotation"],
                "mixRotate":1,"mixX":0,"mixScaleX":0,"mixShearY":0,
                "properties":{"rotate":{"to":{"rotate":{}}}}}
        ],
        "slots":[{"name":"image","bone":"root","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"image":{"tile":{"width":2,"height":2}}}}]
    }"#,
    )?;
    let (document, _) = Document::import_spine(&path)?;
    let model = document.skeletal_document();
    let rig = model.rig().unwrap();
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [view, _] = pair(&mut editor);
    for (name, can_rotate) in [("translation", true), ("rotation", false)] {
        let before = rig.bones.iter().find(|bone| bone.name == name).unwrap();
        let object = ObjectRef::new(ObjectKind::Bone, &before.id);
        editor.execute(EditorCommand::SelectObject(object))?;
        let frame = editor.preview_for(view)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        let overlay = editor.overlay_for_viewport(view);
        let shown = overlay.bones.iter().find(|bone| bone.selected).unwrap();
        assert!(shown.constrained);
        let access = &overlay.feedback.bone_handle_restrictions;
        assert_eq!(access.rotate.is_none(), can_rotate);
        assert_eq!(access.translate.is_some(), can_rotate);
        assert!(access.scale_x.is_none() && access.scale_y.is_none());
        // The keyboard uses the same per-channel constraint checks as the grips.
        let blocked = if can_rotate {
            CommandId::BoneTranslate
        } else {
            CommandId::BoneRotate
        };
        editor.dispatch(editor.command_for_viewport(blocked, view, CommandSource::Shortcut))?;
        let err = editor
            .begin_bone_nudge(view, NudgeDirection::Up, 1.)
            .err()
            .unwrap();
        assert!(err.to_string().contains("constraint"));
        assert!(editor.current_viewport_interaction().is_none());
        editor.dispatch(editor.command_for_viewport(
            CommandId::SelectTool,
            view,
            CommandSource::Shortcut,
        ))?;
        let origin = shown.origin;
        let press = ViewportPoint {
            x: origin.x + 24.,
            y: origin.y,
        };
        let release = ViewportPoint {
            x: origin.x,
            y: origin.y - 24.,
        };
        let history = editor.document().unwrap().history_lengths().0;
        let drag = editor.begin_canvas_gesture(view, press, false, false, false);
        if !can_rotate {
            assert!(drag.unwrap_err().to_string().contains("constraint"));
            assert_eq!(editor.document().unwrap().history_lengths().0, history);
            continue;
        }
        let token = drag?.capture.unwrap();
        assert_eq!(token.kind, ViewportInteractionKind::Pose);
        assert!(
            editor
                .update_canvas_gesture(token, CanvasInput::Up { point: release })?
                .model_changed
        );
        let document = editor.document().unwrap();
        let state = document.skeletal_document();
        let after = state.bone(&before.id).unwrap();
        assert!((after.setup.rotation - (before.setup.rotation + 90.)).abs() < 0.001);
        assert_eq!(
            [after.setup.x, after.setup.y],
            [before.setup.x, before.setup.y]
        );
        assert_eq!(state.rig().unwrap().constraints, rig.constraints);
        assert_eq!(document.history_lengths().0, history + 1);
        let frame = editor.preview_for(view)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        let overlay = editor.overlay_for_viewport(view);
        let shown = overlay.bones.iter().find(|bone| bone.selected).unwrap();
        assert_eq!(shown.origin, origin);
        assert!((shown.icon_angle - (-110_f32).to_radians()).abs() < 0.001);
        assert!(
            editor
                .begin_canvas_gesture(view, origin, false, false, false)
                .unwrap_err()
                .to_string()
                .contains("constraint")
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the local char000202 Spine evaluation sample"]
fn local_char000202_rotates_the_sword_control_with_a_translation_constraint() -> anyhow::Result<()>
{
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../models/local/spine-evaluation/character/char000202.4.3.json");
    let (document, _) = Document::import_spine(&path)?;
    let model = document.skeletal_document();
    let rig = model.rig().unwrap();
    let before = rig
        .bones
        .iter()
        .find(|bone| bone.name == "sword_touch_X_con_re")
        .unwrap();
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [view, _] = pair(&mut editor);
    editor.execute(EditorCommand::SelectObject(ObjectRef::new(
        ObjectKind::Bone,
        &before.id,
    )))?;
    let frame = editor.preview_for(view)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let overlay = editor.overlay_for_viewport(view);
    let origin = overlay
        .bones
        .iter()
        .find(|bone| bone.selected)
        .unwrap()
        .origin;
    let from = ViewportPoint {
        x: origin.x + 24.,
        y: origin.y,
    };
    let to = ViewportPoint {
        x: origin.x,
        y: origin.y - 24.,
    };
    let token = editor
        .begin_canvas_gesture(view, from, false, false, false)?
        .capture
        .unwrap();
    assert_eq!(token.kind, ViewportInteractionKind::Pose);
    assert!(
        editor
            .update_canvas_gesture(token, CanvasInput::Up { point: to })?
            .model_changed
    );
    let state = editor.document().unwrap().skeletal_document();
    let after = state.bone(&before.id).unwrap();
    assert!((after.setup.rotation - before.setup.rotation).abs() > 1.);
    assert_eq!(
        [after.setup.x, after.setup.y],
        [before.setup.x, before.setup.y]
    );
    assert_eq!(state.rig().unwrap().constraints, rig.constraints);
    let frame = editor.preview_for(view)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let overlay = editor.overlay_for_viewport(view);
    let shown = overlay.bones.iter().find(|bone| bone.selected).unwrap();
    assert!((shown.origin.x - origin.x).hypot(shown.origin.y - origin.y) < 0.001);
    Ok(())
}

#[test]
#[ignore = "requires the local char000202 Spine evaluation sample"]
fn local_char000202_picks_parent_arm_icon_above_child_joint() -> anyhow::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../models/local/spine-evaluation/character/char000202.4.3.json");
    let (doc, _) = Document::import_spine(&path)?;
    let model = doc.skeletal_document();
    let rig = model.rig().unwrap();
    let child_index = rig
        .bones
        .iter()
        .position(|b| b.name == "arm_r_2_idle")
        .unwrap();
    let child = &rig.bones[child_index];
    let parent = rig
        .bones
        .iter()
        .find(|b| b.name == "arm_r_1_idle2")
        .unwrap();
    assert_eq!(child.parent_bone(), Some(parent.id.as_str()));
    assert_eq!(rig.bone_display[&parent.id].icon, "circle");
    let parent = ObjectRef::new(ObjectKind::Bone, &parent.id);
    let child = ObjectRef::new(ObjectKind::Bone, &child.id);
    let [x, y] = model.prepared_rig().unwrap().unwrap().setup_worlds()[child_index].origin;
    let constrained = model
        .prepared_rig()
        .unwrap()
        .unwrap()
        .constrained_bones(Default::default())?;
    for (name, hollow) in [
        ("eyebrow_normal", true),
        ("eyebrow_normal2", true),
        ("hair_1", false),
        ("hair_31", false),
    ] {
        let i = rig.bones.iter().position(|b| b.name == name).unwrap();
        assert_eq!(constrained[i], hollow, "{name}");
    }
    let shoulder_controls = ["upper_con_R", "arm_r_shoulder_1_idle"].map(|name| {
        let i = rig.bones.iter().position(|bone| bone.name == name).unwrap();
        let [x, y] = model.prepared_rig().unwrap().unwrap().setup_worlds()[i].origin;
        (
            ObjectRef::new(ObjectKind::Bone, &rig.bones[i].id),
            ModelPoint {
                x: x as f32,
                y: y as f32,
            },
        )
    });
    let mut editor = Editor::from_document(doc);
    editor.enter_setup(editor.active_id().unwrap())?;
    let [view, _] = pair(&mut editor);
    let frame = editor.preview_for(view)?.canvas.unwrap();
    for (object, origin) in shoulder_controls {
        assert_eq!(
            frame.geometry.hit(
                frame.transform.to_viewport(origin),
                frame.transform,
                &[],
                ToolId::Select,
                Default::default()
            ),
            Some(HitTarget::Object(object))
        );
    }
    let point = frame.transform.to_viewport(ModelPoint {
        x: x as f32,
        y: y as f32,
    });
    let candidates = frame.geometry.candidates(
        point,
        frame.transform,
        &[],
        ToolId::Select,
        Default::default(),
    );
    let rank = |object: &ObjectRef| candidates.iter().position(|c| c.object == *object).unwrap();
    assert!(rank(&parent) < rank(&child));
    Ok(())
}

#[test]
fn bone_properties_edit_display_without_changing_other_bones_or_setup() -> anyhow::Result<()> {
    use serde_json::json;
    use zipzi_editor_core::property::bone::*;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/neutral-tint.json");
    let (mut doc, _) = Document::import_spine(&path)?;
    let original = doc.skeletal_document();
    let rig = original.rig().unwrap();
    let id = &rig.bones[1].id;
    let target = ObjectRef::new(ObjectKind::Bone, id);
    for (spec, value) in [
        (ICON, json!("star")),
        (COLOR, json!([0.2, 0.4, 0.6])),
        (OPACITY, json!(0.5)),
        (ICON_SIZE, json!(1.23456)),
        (ICON_ROTATION, json!(-17.98765)),
        (VISIBLE, json!(false)),
        (INHERIT, json!("OnlyTranslation")),
    ] {
        doc.set_object_property(&target, spec.path, value)?;
    }
    let state = doc.skeletal_document();
    let after = state.rig().unwrap();
    let display = &after.bone_display[id];
    assert_eq!(display.icon, "star");
    assert_eq!(display.color, Some(0x33669980));
    assert_eq!(
        (display.icon_size, display.icon_rotation),
        (1.23456, -17.98765)
    );
    assert!(display.hidden);
    assert_eq!(after.bones[0], rig.bones[0]);
    assert_eq!(after.bones[1].setup, rig.bones[1].setup);
    assert_eq!(
        after.bones[1].inherit,
        zipzi_core::skeleton::Inherit::OnlyTranslation
    );
    doc.undo()?;
    doc.undo()?;
    assert!(!doc.skeletal_document().rig().unwrap().bone_display[id].hidden);
    doc.redo()?;
    assert!(doc.skeletal_document().rig().unwrap().bone_display[id].hidden);
    assert!(
        doc.set_object_property(&target, ICON_SIZE.path, json!(-1.))
            .is_err()
    );
    let directory = tempfile::tempdir()?;
    let saved = doc.save(&directory.path().join("bone-properties.zipzi"))?;
    let reopened = Document::open(&saved.path)?.skeletal_document();
    assert_eq!(reopened.rig().unwrap().bone_display[id], *display);
    let mut updated = Document::open(&saved.path)?;
    use zipzi_editor_core::property::display_color;
    assert_eq!(updated.display_color(&target), Some([0x33, 0x66, 0x99]));
    updated.set_object_property(&target, display_color::PATH, json!([18, 99, 240]))?;
    assert_eq!(updated.display_color(&target), Some([18, 99, 240]));
    let model = updated.skeletal_document();
    assert_eq!(
        model.editor_state().get(id).display_color,
        Some([18, 99, 240])
    );
    let appearance = model.bone_record(id).unwrap().display.as_ref().unwrap();
    assert_eq!(appearance.color.unwrap() as u8, 0x80);
    assert_eq!(appearance.icon, "star");
    assert!(appearance.hidden);
    updated.set_object_property(&target, display_color::PATH, json!(null))?;
    assert_eq!(updated.display_color(&target), None);
    updated.undo()?;
    assert_eq!(updated.display_color(&target), Some([18, 99, 240]));
    Ok(())
}
