use crate::support;
use zipzi_core::skeleton::BoneLocal;
use zipzi_core::{
    BindingAxis, BindingAxisEditing, BoneKeyform, Parameter, SceneBinding, SceneTrack,
    SpaceParentId, Transform, TransformData, Vec2, WarpTransform,
};
use zipzi_editor_core::*;

fn id(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}

fn grip(origin: ViewportPoint, angle: f32) -> ViewportPoint {
    let (sin, cos) = angle.to_radians().sin_cos();
    ViewportPoint {
        x: origin.x + 24. * cos,
        y: origin.y - 24. * sin,
    }
}

fn press(
    editor: &mut Editor,
    binding: ViewportBinding,
    point: ViewportPoint,
) -> anyhow::Result<ViewportInputUpdate> {
    editor.begin_canvas_gesture(binding, point, false, false, false)
}

fn release(
    editor: &mut Editor,
    token: ViewportInteractionToken,
    point: ViewportPoint,
) -> anyhow::Result<()> {
    editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
    Ok(())
}

fn present_animation(
    editor: &mut Editor,
    evaluator: &mut AnimationEvaluator,
    viewports: &[ViewportBinding],
) -> anyhow::Result<(
    AnimationViewportIdentity,
    ViewportTransform,
    std::sync::Arc<zipzi_core::DrawableFrame>,
)> {
    let request = editor.animation_request().unwrap();
    let evaluated = evaluator.evaluate(&request, |_, _| true)?;
    let mut first = None;
    for &binding in viewports {
        let (identity, transform) = editor
            .animation_viewport_request(binding, evaluated.identity)
            .unwrap();
        assert!(
            editor.present_animation_canvas(
                identity,
                evaluated.snapshot.clone(),
                evaluated
                    .geometry
                    .clone()
                    .map(|geometry| (geometry, transform)),
            )
        );
        std::hint::black_box(editor.animation_pose_overlay(identity));
        first.get_or_insert((identity, transform, evaluated.scene.viewport_frame.clone()));
    }
    assert!(
        editor.animation_request().is_none(),
        "each projection shares the sampled pose"
    );
    Ok(first.unwrap())
}

#[test]
fn canvas_arm_cuff_and_wave_roundtrip_and_continue_editing() -> anyhow::Result<()> {
    let mut blank = Document::new_blank()?;
    let part = blank.plan_scene_object_creation(SceneObjectType::Part, "Arm".into(), &[])?;
    let part = blank
        .execute_scene_object_creation(&part)?
        .suggested_selection[0]
        .clone();
    let mut editor = support::editor_from_document(blank);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 600.,
        scale_factor: 1.,
    });
    let modeling = editor.primary_viewport_binding().unwrap();
    let document = modeling.document;
    editor.set_viewport_zoom(modeling, 1., None)?;
    editor.execute(EditorCommand::SelectObject(part.clone()))?;
    let texture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/mesh-generation/opaque32.png");
    let image = support::image_fixture(&id(103), "Cuff", &texture)?;
    let mesh_id = id(104);
    let mut mesh = zipzi_sdk::rectangle_mesh(
        &mesh_id,
        "Cuff",
        &id(103),
        Vec2::new(0.5, 0.2),
        Vec2::new(0.75, 0.7),
    )?;
    mesh.part_id = part.id;
    editor.set_bone_chain_tool(modeling, true)?;
    for segment in [
        ModelPoint { x: -50., y: -10. },
        ModelPoint { x: -10., y: -10. },
        ModelPoint { x: 40., y: -10. },
    ]
    .windows(2)
    {
        let frame = editor.preview_for(modeling)?.canvas.unwrap();
        let start = frame.transform.to_viewport(segment[0]);
        let end = frame.transform.to_viewport(segment[1]);
        assert!(editor.present_frame(frame));
        let token = press(&mut editor, modeling, start)?.capture.unwrap();
        release(&mut editor, token, end)?;
    }
    editor.set_bone_chain_tool(modeling, false)?;
    let forearm = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let session = editor.document().unwrap().runtime_session_id();
    support::publish_host(
        &host,
        client,
        session,
        "Bind cuff and forearm angle",
        |commands| {
            commands.create_parameter(Parameter {
                id: id(100),
                name: "Cuff angle".into(),
                minimum: 0.,
                maximum: 1.,
                default_value: 1.,
                ..Default::default()
            })?;
            let axis = BindingAxis::new(id(100), vec![0., 1.]);
            let model = commands.read_document()?;
            let setup = model.bone(&forearm.id).unwrap().setup;
            commands.create_scene_binding(SceneBinding {
                id: id(101),
                track: SceneTrack::Bone {
                    target_id: forearm.id.clone(),
                    keyforms: axis
                        .samples
                        .iter()
                        .map(|sample| BoneKeyform {
                            samples: vec![sample.id.clone()],
                            local: BoneLocal {
                                rotation: 20. + 10. * sample.value,
                                ..setup
                            },
                            ..Default::default()
                        })
                        .collect(),
                },
                axes: vec![axis],
            })?;
            support::insert_transform(
                commands,
                Transform {
                    id: id(102),
                    name: "Cuff Warp".into(),
                    part_id: Some(mesh.part_id.clone().into()),
                    parent_id: Some(SpaceParentId::Bone(forearm.id.clone())),
                    data: TransformData::Warp(WarpTransform {
                        rows: 1,
                        columns: 1,
                        quad: false,
                        points: vec![
                            Vec2::new(0., -18.),
                            Vec2::new(62., -18.),
                            Vec2::new(0., 18.),
                            Vec2::new(62., 18.),
                        ],
                        bezier: None,
                    }),
                    ..Default::default()
                },
            )?;
            mesh.parent_id = SpaceParentId::transform(id(102));
            support::insert_image(commands, image)?;
            commands.create_mesh(mesh.clone())
        },
    )?;
    editor.sync_runtime()?;
    editor.set_viewport_zoom(modeling, 2.1, None)?;
    let frame = editor.preview_for(modeling)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let origin = editor.overlay_for_viewport(modeling).bones[1].origin;
    let token = press(&mut editor, modeling, grip(origin, 30.))?
        .capture
        .unwrap();
    release(&mut editor, token, grip(origin, 45.))?;

    editor.set_workspace(WorkspaceKind::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 760.,
        height: 600.,
        scale_factor: 1.,
    });
    let animation = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(animation, 2., None)?;
    let peer = ViewportId::new();
    editor.register_viewport(peer, ViewportKind::Animation)?;
    editor.set_viewport_metrics(
        peer,
        ViewportMetrics {
            width: 620.,
            height: 580.,
            scale_factor: 1.,
        },
    );
    let peer = editor.viewport_binding(peer).unwrap();
    editor.set_viewport_zoom(peer, 1.4, None)?;
    let clip = editor.create_timeline_motion(document)?;
    editor.set_animation_pose_enabled(document, true)?;
    let mut evaluator = AnimationEvaluator::default();
    for (time, degrees) in [(0., 12.), (12. / 30., -20.)] {
        editor.seek_timeline(document, time)?;
        let (identity, _, _) = present_animation(&mut editor, &mut evaluator, &[animation, peer])?;
        let origin = editor.animation_pose_overlay(identity).bones[1].origin;
        if let Some(token) = press(&mut editor, animation, origin)?.capture {
            release(&mut editor, token, origin)?;
        }
        let token = press(&mut editor, animation, grip(origin, 0.))?
            .capture
            .unwrap();
        release(&mut editor, token, grip(origin, degrees))?;
    }
    editor.set_animation_canvas_tool(document, AnimationCanvasTool::Vertices)?;
    let (identity, transform, frame) =
        present_animation(&mut editor, &mut evaluator, &[animation, peer])?;
    let drawable = frame
        .drawables
        .iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    let (a, b, c) = (
        drawable.positions[0],
        drawable.positions[1],
        drawable.positions[2],
    );
    press(
        &mut editor,
        animation,
        transform.to_viewport(ModelPoint {
            x: (a.x + b.x + c.x) / 3.,
            y: (a.y + b.y + c.y) / 3.,
        }),
    )?;
    let grip = editor.animation_pose_overlay(identity).vertices[0].position;
    #[cfg(feature = "bench-instrumentation")]
    let capture = zipzi_core::benchmark::Capture::start();
    let token = press(&mut editor, animation, grip)?.capture.unwrap();
    let mut input_to_present = Vec::new();
    for i in 1..=8 {
        let start = std::time::Instant::now();
        editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point: ViewportPoint {
                    x: grip.x + i as f32 * 3.,
                    y: grip.y - 2.,
                },
                left_down: true,
            },
        )?;
        present_animation(&mut editor, &mut evaluator, &[animation, peer])?;
        input_to_present.push(start.elapsed());
    }
    #[cfg(feature = "bench-instrumentation")]
    {
        let stages = capture.finish();
        assert_eq!(stages["core.evaluate"].calls, 8);
        assert_eq!(stages["editor.animation_geometry"].calls, 8);
        assert_eq!(stages["editor.animation_pose_overlay"].calls, 16);
        eprintln!("rig canvas two-view input-to-presentation {input_to_present:?}; {stages:?}");
    }
    release(
        &mut editor,
        token,
        ViewportPoint {
            x: grip.x + 26.,
            y: grip.y - 2.,
        },
    )?;
    let baseline = editor.document().unwrap().skeletal_document();
    let before = baseline.motion(&clip).unwrap();
    let channels = &before.skeletal.as_ref().unwrap().channels;
    assert_eq!(channels.scalars[0].keys().count(), 2);
    assert_eq!(channels.deforms[&mesh_id].keys.len(), 1);
    let saved_key = channels.deforms[&mesh_id].keys[0].id.clone();

    let temp = tempfile::tempdir()?;
    let path = temp.path().join("arm-cuff-wave.zipzi");
    let mut done = editor.prepare_save(document, &path, false)?.run();
    editor.finish_save(&mut done)?;
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path)?)?;
    let payload: serde_json::Value = serde_json::from_reader(archive.by_name("project.json")?)?;
    assert_eq!(
        payload["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert_eq!(
        payload["document"]["transforms"][0]["geometry_parent"],
        serde_json::json!({"kind": "bone", "id": forearm.id})
    );
    assert_eq!(
        payload["document"]["meshes"][0]["geometry_parent"],
        serde_json::json!({"kind": "transform", "id": id(102)})
    );

    let reopened = Document::open(&path)?;
    let reconnect = reopened.skeletal_document();
    assert_eq!(
        reconnect.rig().unwrap().bones,
        baseline.rig().unwrap().bones
    );
    assert_eq!(
        reconnect.scene_binding(&id(101)),
        baseline.scene_binding(&id(101))
    );
    assert_eq!(reconnect.motion(&clip), Some(before));
    let samples = |model: &zipzi_core::state::DocumentState| -> anyhow::Result<Vec<_>> {
        let mut preview = zipzi_animation::MotionEditingPreview::new(model);
        [0., 6. / 30., 12. / 30.]
            .into_iter()
            .map(|time| {
                preview.sample(Some(&clip), time)?;
                let (frame, pose) = preview.evaluate_drawables_with_pose()?;
                let positions = frame
                    .drawables
                    .into_iter()
                    .find(|d| d.id == mesh_id)
                    .unwrap()
                    .positions;
                Ok((pose.worlds, positions))
            })
            .collect()
    };
    assert_eq!(samples(&reconnect)?, samples(&baseline)?);

    let mut editor = support::editor_from_document(reopened);
    let document = editor.active_id().unwrap();
    editor.set_workspace(WorkspaceKind::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 760.,
        height: 600.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(binding, 2., None)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: clip.clone(),
            entry: None,
        },
    )?;
    editor.set_animation_canvas_tool(document, AnimationCanvasTool::Vertices)?;
    editor.seek_timeline(document, 12. / 30.)?;
    let (identity, transform, frame) = present_animation(&mut editor, &mut evaluator, &[binding])?;
    let drawable = frame
        .drawables
        .iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    let (a, b, c) = (
        drawable.positions[0],
        drawable.positions[1],
        drawable.positions[2],
    );
    press(
        &mut editor,
        binding,
        transform.to_viewport(ModelPoint {
            x: (a.x + b.x + c.x) / 3.,
            y: (a.y + b.y + c.y) / 3.,
        }),
    )?;
    let grip = editor.animation_pose_overlay(identity).vertices[0].position;
    let token = press(&mut editor, binding, grip)?.capture.unwrap();
    release(
        &mut editor,
        token,
        ViewportPoint {
            x: grip.x + 4.,
            y: grip.y - 3.,
        },
    )?;
    let edited = editor.document().unwrap().skeletal_document();
    let keys = &edited
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&mesh_id]
        .keys;
    assert_eq!(keys[0].id, saved_key);
    assert_ne!(keys[0], channels.deforms[&mesh_id].keys[0]);
    Ok(())
}
