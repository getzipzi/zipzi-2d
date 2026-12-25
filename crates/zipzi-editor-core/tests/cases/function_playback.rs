use zipzi_core::function::SourceKind as K;
use zipzi_editor_core::*;

fn open() -> anyhow::Result<(Editor, tempfile::TempDir, ObjectRef)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hair.zipzi");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/function/playback/hair-v53.zipzi"),
        &path,
    )?;
    let doc = Document::open(&path)?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.skeletal_document().mesh_order()[0]);
    Ok((super::support::editor_from_document(doc), dir, mesh))
}

fn start(e: &mut Editor, mesh: &ObjectRef) -> anyhow::Result<DocumentId> {
    e.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 540.,
        scale_factor: 1.,
    });
    let id = e.active_id().unwrap();
    let model = e.document().unwrap().skeletal_document();
    e.select_motion(
        id,
        MotionSelection {
            clip_id: model.motion_order()[0].clone(),
            entry: None,
        },
    )?;
    if let Some(expression) = model.expression_order().first() {
        e.select_expression(id, expression.clone())?;
    }
    e.set_animation_preview_mode(id, AnimationPreviewMode::Result)?;
    e.seek_timeline(id, 1.)?;
    e.inspect_animation_resource(id, mesh.clone())?;
    Ok(id)
}

fn present(e: &mut Editor) -> anyhow::Result<AnimationIdentity> {
    let request = e.animation_request().unwrap();
    let result = AnimationEvaluator::default().evaluate(&request, |_, _| true)?;
    assert!(e.present_animation(result.identity, result.snapshot));
    Ok(request.identity)
}

#[test]
fn pending_request_never_explains_an_older_frame() -> anyhow::Result<()> {
    let (mut e, _dir, mesh) = open()?;
    let static_rows = e.function_contributions(&mesh)?;
    assert!(static_rows.iter().all(|r| r.after.is_none()));
    // The domain and the other four upstream sources remain visible.
    // Each ordinary member also has its own address, even before playback.
    let members = static_rows
        .iter()
        .filter_map(|r| {
            let source = &r.route.as_ref()?.source;
            (source.kind == K::Shape)
                .then_some(source.property.as_ref()?)
                .filter(|key| key.object() == Some(mesh.id.as_str()))
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(members.len(), 9);
    assert_eq!(static_rows.len() - members.len(), 5);
    let id = start(&mut e, &mesh)?;
    let shown = present(&mut e)?;
    let rows = e.function_contributions(&mesh)?;
    let add = rows
        .iter()
        .find(|r| r.route.as_ref().unwrap().source.kind == K::Expression)
        .unwrap();
    let route = add.route.as_ref().unwrap();
    assert_eq!(route.request, Some(shown.request));
    assert!((add.after.unwrap() - 0.7).abs() < 1e-6);
    e.scrub_timeline(id, 0.5)?;
    let next = e.animation_request().unwrap();
    assert_eq!(e.function_contributions(&mesh)?, rows);
    let result = AnimationEvaluator::default().evaluate(&next, |_, _| true)?;
    assert!(e.present_animation(result.identity, result.snapshot));
    assert_ne!(e.function_contributions(&mesh)?, rows);
    assert!(e.open_function_source(id, route).is_err());
    assert_eq!(e.edit_target(), EditTarget::Result);
    assert!(e.execute(EditorCommand::Undo).is_err());
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn navigate_from_result_to_each_writable_source_and_back() -> anyhow::Result<()> {
    let (mut e, _dir, mesh) = open()?;
    let id = start(&mut e, &mesh)?;
    for (kind, target) in [
        (K::Expression, EditTarget::Expression),
        (K::PhysicsOutput, EditTarget::Setup),
        (K::PhysicsInput, EditTarget::Setup),
        (K::Shape, EditTarget::Character),
        (K::Motion, EditTarget::Motion),
    ] {
        let shown = present(&mut e)?;
        let route = e
            .function_contributions(&mesh)?
            .into_iter()
            .filter_map(|r| r.route)
            .find(|r| r.source.kind == kind)
            .unwrap();
        let before = e.animation().unwrap().edit_time;
        e.open_function_source(id, &route)?;
        assert_eq!(e.edit_target(), target);
        if kind == K::Expression {
            assert_eq!(e.animation().unwrap().edit_time, before);
            assert_eq!(e.expression_target(), Some(route.source.owner.as_str()));
            assert!(e.function_projection().unwrap().axis.is_none());
            assert_eq!(
                e.active_inspection().unwrap().object().unwrap().id,
                route.source.record
            );
        }
        if target == EditTarget::Setup {
            assert_eq!(
                e.active_inspection().unwrap().object().unwrap().id,
                route.source.record
            );
        }
        assert!(e.can_return_to_function_source());
        e.return_to_function_source(id)?;
        assert_eq!(e.edit_target(), EditTarget::Result);
        assert_eq!(e.animation().unwrap().time, shown.time);
        assert_eq!(e.active_inspection().unwrap().object(), Some(mesh.clone()));
        assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn physics_output_links_to_the_bound_node_and_input() -> anyhow::Result<()> {
    let (mut e, _dir, mesh) = open()?;
    let id = start(&mut e, &mesh)?;
    present(&mut e)?;
    let route = e
        .function_contributions(&mesh)?
        .into_iter()
        .filter_map(|r| r.route)
        .find(|r| r.source.kind == K::PhysicsOutput)
        .unwrap();
    e.open_function_source(id, &route)?;
    let output = ObjectRef::new(ObjectKind::PhysicsOutput, &route.source.record);
    let routes: Vec<_> = e
        .function_contributions(&output)?
        .into_iter()
        .filter_map(|r| r.route)
        .collect();
    assert!(routes.iter().any(|r| r.source.kind == K::PhysicsInput));
    let node = routes.iter().find(|r| r.open_node).unwrap();
    e.open_function_source(id, node)?;
    assert_eq!(
        e.active_inspection().unwrap().object(),
        Some(ObjectRef::new(
            ObjectKind::PhysicsNode,
            route.source.node.unwrap()
        ))
    );
    assert!(e.can_return_to_function_source());
    e.return_to_function_source(id)?;
    assert_eq!(e.edit_target(), EditTarget::Setup);
    assert_eq!(e.active_inspection().unwrap().object(), Some(output));
    assert!(e.can_return_to_function_source());
    e.return_to_function_source(id)?;
    assert_eq!(e.edit_target(), EditTarget::Result);
    Ok(())
}

#[test]
fn a_delayed_preview_cannot_replace_the_current_trace() -> anyhow::Result<()> {
    let (mut editor, _dir, mesh) = open()?;
    let doc = start(&mut editor, &mesh)?;
    let first = editor.animation_request().unwrap();
    let delayed = AnimationEvaluator::default().evaluate(&first, |_, _| true)?;
    editor.seek_timeline(doc, 1.6)?;
    let current = present(&mut editor)?;
    assert_ne!(first.identity, current);
    let position = editor.function_trace_position();
    let rows = editor.function_contributions(&mesh)?;
    assert!(!editor.present_animation(delayed.identity, delayed.snapshot));
    assert_eq!(position, editor.function_trace_position());
    assert_eq!(rows, editor.function_contributions(&mesh)?);
    Ok(())
}

#[test]
fn ordered_function_route_reports_the_solved_input_and_returns_to_result() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("look.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/properties/look-at-v53.zipzi"),
    )?;
    let mut e = super::support::editor_from_document(Document::open(&path)?);
    let eye = ObjectRef::new(ObjectKind::Bone, "61000000-0000-4000-8000-000000000004");
    let key = "61000000-0000-4000-8000-000000000011";
    let id = start(&mut e, &eye)?;
    let shown = present(&mut e)?;
    let rows = e.function_contributions(&eye)?;
    let row = rows
        .iter()
        .find(|r| r.route.as_ref().is_some_and(|r| r.source.owner == key))
        .unwrap();
    let route = row.route.as_ref().unwrap();
    assert_eq!(route.solver_position, Some(1));
    assert!((row.after.unwrap() - 10.).abs() < 1e-5);
    assert!(
        route
            .solver_inputs
            .iter()
            .any(|(label, v)| label.contains("Head") && v.is_some_and(|d| (d - 15.).abs() < 1e-5))
    );
    e.open_function_source(id, route)?;
    assert_eq!(e.edit_target(), EditTarget::Setup);
    assert_eq!(e.active_inspection().unwrap().object().unwrap().id, key);
    e.return_to_function_source(id)?;
    assert_eq!(e.edit_target(), EditTarget::Result);
    assert_eq!(e.animation().unwrap().time, shown.time);
    assert_eq!(e.active_inspection().unwrap().object(), Some(eye));
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn result_physics_switch_updates_captured_and_compact_frames() -> anyhow::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json")
        .canonicalize()?;
    let (doc, _) = Document::import_spine(&path)?;
    let clip_id = doc.skeletal_document().motion_order()[0].clone();
    let mut editor = super::support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 540.,
        scale_factor: 1.,
    });
    editor.select_motion(
        id,
        MotionSelection {
            clip_id,
            entry: None,
        },
    )?;
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Result)?;
    editor.set_animation_preview_effects(
        id,
        AnimationPreviewEffects {
            expressions: true,
            motion_fades: false,
            physics: true,
        },
    )?;
    editor.seek_timeline(id, 0.35)?;

    let mut worker = AnimationEvaluator::default();
    let mut previous = None;
    for bypass in [false, true, false] {
        editor.set_physics_bypass(id, bypass)?;
        let mut request = editor.animation_request().unwrap();
        let full = AnimationEvaluator::default().evaluate(&request, |_, _| true)?;
        let expected = &full.scene.runtime_frame.drawables[0].positions;
        assert_ne!(previous.replace(expected[0]), Some(expected[0]));
        let captured = worker.evaluate_viewport(&request, |_, _| true)?;
        assert_eq!(
            &captured.scene.runtime_frame().unwrap().drawables[0].positions,
            expected
        );

        request.capture_pose = false;
        request.capture_meshes = false;
        let compact = worker.evaluate_viewport(&request, |_, _| true)?;
        let ViewportScene::Playback { frame, .. } = compact.scene else {
            panic!("switching physics should retain compact playback");
        };
        assert_eq!(
            frame.view().draws().next().unwrap().positions,
            expected.as_slice()
        );
    }
    Ok(())
}

#[test]
fn transport_retains_compact_frames_until_pause() -> anyhow::Result<()> {
    let mut counts = [0, 0];
    let mut switches = [0, 0];
    for name in ["hair", "joy", "slider", "strands"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../fixtures/function/playback/{name}-v53.zipzi"))
            .canonicalize()?;
        let doc = Document::open(&path)?;
        let clip_id = doc.skeletal_document().motion_order()[0].clone();
        let mut e = super::support::editor_from_document(doc);
        let id = e.active_id().unwrap();
        e.set_canvas_metrics(ViewportMetrics {
            width: 720.,
            height: 540.,
            scale_factor: 1.,
        });
        e.select_motion(
            id,
            MotionSelection {
                clip_id,
                entry: None,
            },
        )?;
        for binding in e.visible_viewport_bindings() {
            for kind in [ControlKind::Rotation, ControlKind::Warp] {
                e.set_regular_deformers_visible(binding, kind, false);
            }
        }
        let mut worker = AnimationEvaluator::default();
        let mut reference = AnimationEvaluator::default();
        for (i, mode) in [AnimationPreviewMode::Editing, AnimationPreviewMode::Result]
            .into_iter()
            .enumerate()
        {
            e.set_animation_preview_mode(id, mode)?;
            e.seek_timeline(id, 0.)?;
            e.toggle_animation()?;
            let mut retained = None;
            for time in [0.0, 1. / 60., 0.0625, 0.1, 0.25] {
                e.advance_animation_clock(time);
                let mut request = e.animation_request().unwrap();
                let full = reference.evaluate(&request, |_, _| true)?;
                let inspect = (time == 0.0625).then(|| request.clone());
                e.configure_playback_capture(&mut request);
                assert!(
                    !request.capture_pose,
                    "{name} {mode:?} {:?} {:?}",
                    e.active_tool(),
                    e.workspace_selection()
                );
                let evaluated = worker.evaluate_viewport(&request, |_, _| true)?;
                assert_eq!(evaluated.snapshot, full.snapshot, "{name} {mode:?} {time}");
                if let ViewportScene::Playback { frame, .. } = evaluated.scene {
                    counts[i] += 1;
                    assert!(evaluated.geometry.is_none());
                    if let Some(inspect) = inspect {
                        // Switch capture on the same evaluator at a fractional
                        // time, then resume and check subsequent samples too.
                        let detail =
                            worker.evaluate_viewport(&inspect, |n, total| (n, total) == (0, 1))?;
                        assert!(detail.geometry.is_some());
                        assert_eq!(detail.snapshot, full.snapshot);
                        assert_eq!(
                            detail.scene.runtime_frame().unwrap(),
                            &full.scene.runtime_frame
                        );
                        let back =
                            worker.evaluate_viewport(&request, |n, total| (n, total) == (0, 1))?;
                        assert_eq!(back.snapshot, full.snapshot);
                        let ViewportScene::Playback { frame: resumed, .. } = back.scene else {
                            panic!("failed to resume compact playback for {name} {mode:?}");
                        };
                        assert_eq!(frame.view().positions(), resumed.view().positions());
                        assert_eq!(frame.view().generation(), resumed.view().generation());
                        switches[i] += 1;
                    }
                    retained
                        .get_or_insert_with(|| (frame.clone(), frame.view().positions().to_vec()));
                }
                assert!(e.present_animation(evaluated.identity, evaluated.snapshot));
            }
            e.pause_animation();
            let mut request = e.animation_request().unwrap();
            e.configure_playback_capture(&mut request);
            let paused = worker.evaluate_viewport(&request, |_, _| true)?;
            assert!(paused.geometry.is_some());
            assert!(paused.scene.runtime_frame().is_some());
            if let Some((prior, positions)) = retained {
                assert_eq!(prior.view().positions(), positions);
            }
        }
    }
    assert!(counts.iter().all(|&v| v > 0), "{counts:?}");
    assert!(switches.iter().all(|&v| v > 0), "{switches:?}");
    Ok(())
}

fn check_viewport(name: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../fixtures/function/{name}-v53.zipzi"))
        .canonicalize()
        .unwrap();
    let doc = Document::open(&path).unwrap();
    let clip_id = doc.skeletal_document().motion_order()[0].clone();
    let mut e = super::support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 540.,
        scale_factor: 1.,
    });
    e.select_motion(
        id,
        MotionSelection {
            clip_id,
            entry: None,
        },
    )
    .unwrap();
    for binding in e.visible_viewport_bindings() {
        for kind in [ControlKind::Rotation, ControlKind::Warp] {
            e.set_regular_deformers_visible(binding, kind, false);
        }
    }
    e.set_animation_preview_mode(id, AnimationPreviewMode::Editing)
        .unwrap();
    e.seek_timeline(id, 0.).unwrap();
    e.toggle_animation().unwrap();
    e.advance_animation_clock(0.1);
    let mut req = e.animation_request().unwrap();

    let reference = AnimationEvaluator::default()
        .evaluate(&req, |_, _| true)
        .unwrap();
    e.configure_playback_capture(&mut req);
    assert!(!req.capture_pose && !req.capture_meshes);
    req.source
        .playback(
            req.motion.as_ref().unwrap(),
            req.identity.preview_mode,
            req.motion_fades,
        )
        .unwrap();
    let mut worker = AnimationEvaluator::default();
    let result = worker.evaluate_viewport(&req, |_, _| true).unwrap();
    assert_eq!(result.snapshot, reference.snapshot);
    let ViewportScene::Playback { frame, .. } = result.scene else {
        panic!("expected compact playback for {name}")
    };
    let positions = frame.view().positions().to_vec();
    let clip = &req.motion.as_ref().unwrap().clip_id;
    let mut broken = req.clone();
    broken.identity.time = f32::NAN;
    let err = worker
        .evaluate_viewport(&broken, |_, _| true)
        .err()
        .unwrap();
    assert!(err.to_string().contains(clip));
    assert!(err.downcast_ref::<zipzi_core::Status>().is_some());
    let mut invalid_registration = req.clone();
    invalid_registration.motion.as_mut().unwrap().entry = Some("removed-registration".into());
    let err = worker
        .evaluate_viewport(&invalid_registration, |_, _| true)
        .err()
        .unwrap();
    assert!(err.to_string().contains(clip));
    assert!(err.downcast_ref::<zipzi_core::Status>().is_some());
    let retry = worker.evaluate_viewport(&req, |_, _| true).unwrap();
    assert_eq!(retry.snapshot, reference.snapshot);
    assert_eq!(frame.view().positions(), positions);
    let ViewportScene::Playback { frame, .. } = retry.scene else {
        panic!("expected playback after retry")
    };
    assert_eq!(frame.view().positions(), positions);
}

#[test]
fn viewport_scalar_slider_plays_with_controls_hidden() {
    check_viewport("scalar/slider");
}

#[test]
fn viewport_properties_turn_plays_with_controls_hidden() {
    check_viewport("properties/turn");
}

#[test]
fn viewport_playback_slider_plays_with_controls_hidden() {
    check_viewport("playback/slider");
}

#[test]
fn viewport_keeps_linked_mesh_offsets() -> anyhow::Result<()> {
    use zipzi_core::{
        document::{
            MeshAppearanceChannel, MotionClipView, MotionKey, MotionTrack, MotionTrackTarget,
        },
        function::{FunctionArgument, FunctionEdit, FunctionValue, PropertyKey, Unit},
    };
    use zipzi_project::{ProjectIo, ResourceStore};
    let uuid = |n: u32| format!("00000000-0000-4000-8000-{n:012x}");
    let (mut fixture, dir) = super::support::sample_document()?;
    let saved = fixture.save(&dir.path().join("mesh.zipzi"))?;
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let loaded = io.load(&saved.path, || true)?;
    let source = &loaded.document;
    let mesh = source.mesh_order()[0].clone();
    let key = PropertyKey::MeshAppearance {
        mesh: mesh.clone(),
        channel: MeshAppearanceChannel::Opacity,
    };
    let parent = MotionClipView {
        id: uuid(10),
        name: "parent".into(),
        fps: 30.,
        duration: 1.,
        looping: false,
        restricted_beziers: false,
        execution_order: Vec::new(),
        track_order: vec![],
        tracks: Default::default(),
        events: Default::default(),
        fade_in: Some(0.),
        fade_out: Some(0.),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: None,
    };
    let mut child = parent.clone();
    child.id = uuid(11);
    child.name = "child".into();
    child.tracks = vec![MotionTrack {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        id: uuid(12),
        target: MotionTrackTarget::Property { key: key.clone() },
        initial: MotionKey {
            id: uuid(13),
            time: 0.,
            value: -0.25,
        },
        segments: Default::default(),
        fade_in: None,
        fade_out: None,
        extensions: Default::default(),
    }]
    .into();
    let mut b = source.builder();
    let mut parent = parent;
    // At 0.1 the scheduled clock has just crossed 0.075 locally.
    parent.events.push(zipzi_core::document::MotionEvent {
        id: uuid(14),
        time: 0.075,
        value: "inspect".into(),
        skeletal: None,
        extensions: Default::default(),
    });
    b.create_authored_motion(parent)?;
    b.create_authored_motion(child)?;
    let source = b.freeze()?.state;
    let owner = source.motion_source(&uuid(10)).unwrap().function_id.clone();
    let mut b = source.builder();
    b.edit_function_batch(vec![
        FunctionEdit::AddCall {
            owner: owner.clone(),
            id: "child".into(),
            function: source.motion_source(&uuid(11)).unwrap().function_id.clone(),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Constant {
                    unit: Unit::Seconds,
                    value: 0.,
                },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner,
            call: "child".into(),
            source_instance: Some(uuid(11)),
            presets: None,
        },
    ])?;
    let target = dir.path().join("nested.zipzi");
    io.save(&b.freeze()?.state, &loaded.resources, &target, None, || {
        true
    })?;
    let mut e = super::support::editor_from_document(Document::open(&target)?);
    let id = e.active_id().unwrap();
    e.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 540.,
        scale_factor: 1.,
    });
    e.select_motion(
        id,
        MotionSelection {
            clip_id: uuid(10),
            entry: None,
        },
    )?;
    for binding in e.visible_viewport_bindings() {
        for kind in [ControlKind::Rotation, ControlKind::Warp] {
            e.set_regular_deformers_visible(binding, kind, false);
        }
    }
    for mode in [AnimationPreviewMode::Editing, AnimationPreviewMode::Result] {
        e.set_animation_preview_mode(id, mode)?;
        e.seek_timeline(id, 0.)?;
        e.toggle_animation()?;
        e.advance_animation_clock(0.1);
        let mut request = e.animation_request().unwrap();
        let full = AnimationEvaluator::default().evaluate(&request, |_, _| true)?;
        assert_eq!(
            full.snapshot.mesh_offsets[&mesh][MeshAppearanceChannel::Opacity as usize],
            -0.25
        );
        let inspect = request.clone();
        e.configure_playback_capture(&mut request);
        let mut worker = AnimationEvaluator::default();
        let viewport = worker.evaluate_viewport(&request, |_, _| true)?;
        let ViewportScene::Playback { frame, .. } = &viewport.scene else {
            panic!("nested offsets must be available during compact playback");
        };
        assert_eq!(viewport.snapshot, full.snapshot);
        if mode == AnimationPreviewMode::Result {
            assert_eq!(viewport.snapshot.fired_events.len(), 1);
            assert_eq!(viewport.snapshot.fired_events[0].event_id, uuid(14));
        } else {
            assert!(viewport.snapshot.fired_events.is_empty());
        }
        let detail = worker.evaluate_viewport(&inspect, |n, total| (n, total) == (0, 1))?;
        assert!(detail.geometry.is_some());
        assert_eq!(detail.snapshot, full.snapshot);
        assert_eq!(
            detail.scene.runtime_frame().unwrap(),
            &full.scene.runtime_frame
        );
        let back = worker.evaluate_viewport(&request, |n, total| (n, total) == (0, 1))?;
        let ViewportScene::Playback { frame: resumed, .. } = back.scene else {
            panic!("failed to resume nested motion");
        };
        assert_eq!(frame.view().generation(), resumed.view().generation());
        assert_eq!(back.snapshot, full.snapshot);
        assert!(e.present_animation(viewport.identity, viewport.snapshot));
        assert_eq!(
            e.motion_field_value(&TimelineChannelId::Property(key.clone())),
            Some(-0.25)
        );
        e.advance_animation_clock(0.125);
        let mut next = e.animation_request().unwrap();
        let reference = AnimationEvaluator::default().evaluate(&next, |_, _| true)?;
        e.configure_playback_capture(&mut next);
        let continued = worker.evaluate_viewport(&next, |_, _| true)?;
        assert!(continued.snapshot.fired_events.is_empty());
        assert_eq!(continued.snapshot, reference.snapshot);
        e.pause_animation();
    }
    Ok(())
}
