use super::common::id;
use zipzi_animation::MotionEditingPreview;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::{BindingAxis, BindingAxisEditing, MeshBinding, Parameter};
use zipzi_editor_core::*;

#[test]
fn mesh_vertex_write_uses_the_exact_pose_and_preserves_the_selected_key() -> anyhow::Result<()> {
    let (doc, _asset) = crate::support::rectangle_document(false)?;
    let model = doc.skeletal_document();
    let mut mesh = model.mesh(&model.mesh_order()[0]).unwrap().clone();
    let mesh_id = mesh.id.clone();
    let vertex = mesh.vertex_ids[0];
    let shift = 10. - mesh.base_positions[0].x;
    for point in &mut mesh.base_positions {
        point.x += shift;
    }
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    let parameter = id(100);
    crate::support::publish_host(&host, client, session, "Bind Mesh position", |commands| {
        commands.replace_mesh(mesh.clone())?;
        commands.create_parameter(Parameter {
            id: parameter.clone(),
            name: "Shape".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(&parameter, vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| {
                (
                    mesh.base_positions
                        .iter()
                        .map(|point| zipzi_core::Vec2::new(point.x + sample.value * 3., point.y))
                        .collect(),
                    Default::default(),
                    None,
                )
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(101),
            mesh_id: mesh_id.clone(),
            axes: vec![axis],
            columns: keyforms,
        })
    })?;
    editor.sync_runtime()?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    let clip = editor.create_timeline_motion(document)?;
    let channel = TimelineChannelId::Property(StateProperty::MeshGeometry {
        mesh: mesh_id.clone(),
    });
    let row = TimelineRowId::Channel(channel.clone());
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .channel(&channel)
            .unwrap()
            .tracks
            .is_empty()
    );
    assert!(!editor.timeline_rows().unwrap().iter().any(|r| r.id == row));
    let parameter_key = |value| TimelineCommand::WriteValue {
        channel: TimelineChannelId::Property(StateProperty::Parameter {
            parameter: parameter.clone(),
        }),
        track_id: None,
        selected_key: None,
        value,
    };
    editor.execute_timeline(document, parameter_key(0.))?;
    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(document, parameter_key(1.))?;
    editor.seek_timeline(document, 0.51)?;
    let write = |x, key| TimelineCommand::WriteMeshDeform {
        mesh: mesh_id.clone(),
        vertex,
        influence: None,
        selected_key: key,
        x: Some(x),
        y: None,
    };
    let token = editor.begin_timeline_edit(document, "Set local X")?;
    editor.update_timeline_edit(document, token, write(15., None))?;
    let candidate = &editor.timeline_edit().unwrap().candidate;
    let track = &candidate.skeletal.as_ref().unwrap().channels.deforms[&mesh_id];
    assert_eq!(track.keys[0].time, 0.51);
    assert_eq!(
        track.keys[0].vertex_offsets.as_ref().unwrap()[0].offset.x,
        2.
    );
    let model = editor.document().unwrap().skeletal_document();
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample_clip(Some(candidate), 0.51)?;
    let draw = playback
        .evaluate_drawables()?
        .drawables
        .into_iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    assert_eq!(draw.positions[0].x, 15.);
    assert!(model.motion(&clip).unwrap().skeletal.is_none());
    editor.cancel_timeline_edit();
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.51)?.x,
        13.
    );

    editor.execute_timeline(document, write(15., None))?;
    let projection = editor.timeline_projection().unwrap();
    let track_id = &projection.channel(&channel).unwrap().tracks[0];
    let reference = projection.tracks[track_id].keys[0].reference.clone();
    editor.seek_timeline(document, 0.75)?;
    editor.execute_timeline(document, write(16., Some(reference.clone())))?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&reference)
            .unwrap()
            .time,
        f64::from(0.51f32)
    );
    assert_eq!(
        editor.timeline_projection().unwrap().tracks[track_id]
            .keys
            .len(),
        1
    );
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.51)?.x,
        16.
    );
    let baseline = editor.document().unwrap().skeletal_document();
    let pose = zipzi_animation::MeshDeformPose::sample(
        &baseline,
        baseline.motion(&clip).unwrap(),
        &mesh_id,
        0.51,
    )?;
    for &id in &mesh.vertex_ids {
        let sample = pose.get(id, None).unwrap();
        let position = editor.mesh_deform_position(&mesh_id, id, None, 0.51)?;
        assert_eq!(sample.base.x + sample.offset.x, position.x);
        assert_eq!(sample.base.y + sample.offset.y, position.y);
    }
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.51)?.x,
        15.
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.51)?.x,
        16.
    );
    editor.execute(EditorCommand::Undo)?;

    editor.seek_timeline(document, 0.51)?;
    editor.execute_timeline(document, parameter_key(0.))?;
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.51)?.x,
        12.
    );
    let other = mesh.vertex_ids[1];
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, other, None, 0.51)?,
        mesh.base_positions[1]
    );
    let assets = tempfile::tempdir()?;
    let path = assets.path().join("mesh-motion.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    let doc = Document::open(&path)?;
    let model = doc.skeletal_document();
    assert_eq!(model.mesh(&mesh_id), Some(&mesh));
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample(Some(&clip), 0.51)?;
    let draw = playback
        .evaluate_drawables()?
        .drawables
        .into_iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    assert_eq!(draw.positions[0].x, 12.);
    Ok(())
}

fn weighted_mesh_editor(
    warp: Option<[zipzi_core::Vec2; 4]>,
) -> anyhow::Result<(Editor, tempfile::TempDir)> {
    use zipzi_core::skeleton::{
        Bone, BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };

    let (doc, asset) = crate::support::rectangle_document(false)?;
    let model = doc.skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap().clone();
    let mut editor = crate::support::editor_from_document(doc);
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    crate::support::publish_host(&host, client, session, "Skin Mesh", |commands| {
        for n in [110, 111] {
            commands.create_bone(
                Some(mesh.part_id.clone().into()),
                Bone {
                    id: id(n),
                    name: format!("Bind {n}"),
                    parent_id: ((n != 110).then(|| id(110))).map(zipzi_core::SpaceParentId::Bone),
                    length: 1.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: Default::default(),
                    ..Default::default()
                },
            )?;
        }
        if let Some(points) = warp {
            use zipzi_core::{SpaceParentId, Transform, WarpTransform};
            crate::support::insert_transform(
                commands,
                Transform {
                    id: id(112),
                    part_id: Some(mesh.part_id.clone().into()),
                    warp: WarpTransform {
                        rows: 1,
                        columns: 1,
                        quad: true,
                        bezier: None,
                        points: points.to_vec(),
                    },
                    ..Default::default()
                },
            )?;
            let mut child = mesh.clone();
            child.parent_id = SpaceParentId::warp(id(112));
            for point in &mut child.base_positions {
                point.x /= 256.;
                point.y /= 256.;
            }
            commands.replace_mesh(child)?;
        }
        commands.set_mesh_skinning(
            &mesh.id,
            Some(MeshSkinning {
                reference: warp.map(|_| [0., 0., 256., 0., 0., 256.]),
                vertices: mesh
                    .vertex_ids
                    .iter()
                    .zip(&mesh.base_positions)
                    .map(|(&vertex_id, &local)| MeshSkinVertex {
                        vertex_id,
                        influences: [110, 111]
                            .into_iter()
                            .map(|n| MeshSkinInfluence {
                                id: n,
                                bind: BoneInfluence {
                                    bone_id: id(n),
                                    local,
                                    weight: 0.5,
                                },
                            })
                            .collect(),
                    })
                    .collect(),
            }),
        )
    })?;
    editor.sync_runtime()?;
    Ok((editor, asset))
}

#[test]
fn post_skin_warp_animation_drag_tracks_pointer_from_the_keyed_pose() -> anyhow::Result<()> {
    check_post_skin_drag(false)
}

#[test]
fn singular_post_skin_warp_rejects_drag_without_writing_a_key() -> anyhow::Result<()> {
    check_post_skin_drag(true)
}

fn check_post_skin_drag(singular: bool) -> anyhow::Result<()> {
    let points = [(0., 0.), (160., 48.), (16., 256.), (224., 232.)]
        .map(|(x, y)| zipzi_core::Vec2::new(if singular { 128. } else { x }, y));
    let (mut editor, _asset) = weighted_mesh_editor(Some(points))?;
    let model = editor.document().unwrap().skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let vertex = mesh.vertex_ids[1];
    let doc = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 650.,
        scale_factor: 1.,
    });
    editor.create_timeline_motion(doc)?;
    editor.pause_animation();
    editor.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
    let b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    editor.seek_timeline(doc, 0.5)?;
    editor.execute_timeline(
        doc,
        TimelineCommand::WriteMeshDeform {
            mesh: mesh.id.clone(),
            vertex,
            influence: Some(110),
            selected_key: None,
            x: Some(-32.),
            y: Some(24.),
        },
    )?;
    editor.select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Mesh, &mesh.id)])?;
    editor.select_mesh_deform_influence(doc, &mesh.id, vertex, 111)?;
    let mut eval = AnimationEvaluator::default();
    let mut position = |editor: &mut Editor| -> anyhow::Result<_> {
        let overlay = super::transform_handles::present(editor, b, &mut eval)?;
        Ok(overlay
            .vertices
            .iter()
            .find(|v| v.id == vertex)
            .unwrap()
            .position)
    };
    let start = position(&mut editor)?;
    let history = editor.document().unwrap().history_lengths();
    if singular {
        let token = editor
            .begin_canvas_gesture(b, start, false, false, false)?
            .capture
            .unwrap();
        let error = editor
            .update_canvas_gesture(
                token,
                CanvasInput::Up {
                    point: ViewportPoint {
                        x: start.x + 20.,
                        ..start
                    },
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains("singular"), "{error}");
        assert!(editor.timeline_edit().is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        assert_eq!(position(&mut editor)?, start);
        return Ok(());
    }
    let check = |actual: ViewportPoint, expected: ViewportPoint| {
        assert!(
            (actual.x - expected.x).abs() < 0.01 && (actual.y - expected.y).abs() < 0.01,
            "{actual:?} expected {expected:?}"
        );
    };
    for cancel in [true, false] {
        let token = editor
            .begin_canvas_gesture(b, start, false, false, false)?
            .capture
            .unwrap();
        let mut point = start;
        for (dx, dy) in [(12., -5.), (20., 0.)] {
            point = ViewportPoint {
                x: start.x + dx,
                y: start.y + dy,
            };
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point,
                    left_down: true,
                },
            )?;
            check(position(&mut editor)?, point);
            assert_eq!(editor.document().unwrap().history_lengths(), history);
        }
        if cancel {
            editor.update_canvas_gesture(token, CanvasInput::Cancel)?;
            assert_eq!(editor.document().unwrap().history_lengths(), history);
        } else {
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            check(position(&mut editor)?, point);
            editor.seek_timeline(doc, 0.)?;
            editor.seek_timeline(doc, 0.5)?;
            check(position(&mut editor)?, point);
            assert_eq!(
                editor.mesh_deform_position(&mesh.id, vertex, Some(110), 0.5)?,
                zipzi_core::Vec2::new(-32., 24.)
            );
            editor.execute(EditorCommand::Undo)?;
        }
        check(position(&mut editor)?, start);
    }
    Ok(())
}

#[test]
fn weighted_vertex_drag_preserves_subframes_and_only_updates_the_active_influence()
-> anyhow::Result<()> {
    let (mut editor, _asset) = weighted_mesh_editor(None)?;
    let model = editor.document().unwrap().skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let vertex = mesh.vertex_ids[1];
    let doc = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 650.,
        scale_factor: 2.,
    });
    let b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    editor.create_timeline_motion(doc)?;
    editor.pause_animation();
    editor.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
    let b = editor.primary_viewport_binding().unwrap();
    editor.seek_timeline(doc, 0.51)?;
    editor.select_workspace_objects(doc, vec![ObjectRef::new(ObjectKind::Mesh, &mesh.id)])?;
    editor.select_mesh_deform_influence(doc, &mesh.id, vertex, 111)?;
    let mut eval = AnimationEvaluator::default();
    let present = |editor: &mut Editor, eval: &mut AnimationEvaluator| {
        let overlay = super::transform_handles::present(editor, b, eval)?;
        Ok::<_, anyhow::Error>(
            overlay
                .vertices
                .iter()
                .find(|v| v.id == vertex)
                .unwrap()
                .position,
        )
    };
    let origin = present(&mut editor, &mut eval)?;
    let token = editor
        .begin_canvas_gesture(b, origin, false, false, false)?
        .capture
        .unwrap();
    assert_eq!(token.kind, ViewportInteractionKind::Pose);
    assert_eq!(editor.animation().unwrap().edit_time, 0.51);
    assert!(editor.timeline_edit().is_none());
    let point = ViewportPoint {
        x: origin.x + 8.,
        y: origin.y - 5.,
    };
    editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
    assert_eq!(editor.animation().unwrap().edit_time, 0.51);
    assert_eq!(present(&mut editor, &mut eval)?, point);
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(111), 0.51)?,
        zipzi_core::Vec2::new(16., 10.)
    );
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(110), 0.51)?,
        zipzi_core::Vec2::default()
    );
    // Another drag at the same time updates the key without accumulating intermediate poses.
    let token = editor
        .begin_canvas_gesture(b, point, false, false, false)?
        .capture
        .unwrap();
    let end = ViewportPoint {
        x: point.x - 6.,
        ..point
    };
    editor.update_canvas_gesture(token, CanvasInput::Up { point: end })?;
    assert_eq!(present(&mut editor, &mut eval)?, end);
    let projection = editor.timeline_projection().unwrap();
    let channel = projection
        .channel(&TimelineChannelId::Property(StateProperty::MeshGeometry {
            mesh: mesh.id.clone(),
        }))
        .unwrap();
    assert_eq!(projection.tracks[&channel.tracks[0]].keys.len(), 1);
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(111), 0.51)?,
        zipzi_core::Vec2::new(4., 10.)
    );
    Ok(())
}

#[test]
fn weighted_drag_uses_the_selected_keys_influence_until_explicitly_overridden() -> anyhow::Result<()>
{
    let (mut editor, _asset) = weighted_mesh_editor(None)?;
    let model = editor.document().unwrap().skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let vertex = mesh.vertex_ids[1];
    let doc = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 650.,
        scale_factor: 2.,
    });
    let b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    editor.create_timeline_motion(doc)?;
    editor.pause_animation();
    editor.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
    let b = editor.primary_viewport_binding().unwrap();
    editor.seek_timeline(doc, 0.5)?;
    editor.execute_timeline(
        doc,
        TimelineCommand::WriteMeshDeform {
            mesh: mesh.id.clone(),
            vertex,
            influence: Some(111),
            selected_key: None,
            x: Some(2.),
            y: Some(0.),
        },
    )?;
    let projection = editor.timeline_projection().unwrap();
    let key = projection.tracks.values().next().unwrap().keys[0]
        .reference
        .clone();
    editor.reveal_timeline_keys(doc, std::slice::from_ref(&key))?;
    editor.locate_timeline_key(doc, &key)?;
    let mut eval = AnimationEvaluator::default();
    for influence in [111, 110] {
        if influence == 110 {
            editor.select_mesh_deform_influence(doc, &mesh.id, vertex, influence)?;
        }
        assert_eq!(
            editor.mesh_deform_target(&mesh.id, Some(&key)),
            Some((vertex, Some(influence)))
        );
        let overlay = super::transform_handles::present(&mut editor, b, &mut eval)?;
        let origin = overlay
            .vertices
            .iter()
            .find(|v| v.id == vertex)
            .unwrap()
            .position;
        let token = editor
            .begin_canvas_gesture(b, origin, false, false, false)?
            .capture
            .unwrap();
        let point = ViewportPoint {
            x: origin.x + 8.,
            y: origin.y - 5.,
        };
        editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
        assert_eq!(
            editor.mesh_deform_position(&mesh.id, vertex, Some(111), 0.5)?,
            zipzi_core::Vec2::new(18., 10.)
        );
        let expected = if influence == 110 {
            zipzi_core::Vec2::new(16., 10.)
        } else {
            zipzi_core::Vec2::default()
        };
        assert_eq!(
            editor.mesh_deform_position(&mesh.id, vertex, Some(110), 0.5)?,
            expected
        );
    }
    Ok(())
}

#[test]
fn weighted_mesh_timeline_edits_the_selected_bind_point() -> anyhow::Result<()> {
    let (mut editor, _asset) = weighted_mesh_editor(None)?;
    let model = editor.document().unwrap().skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let vertex = mesh.vertex_ids[0];
    let document = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    let clip = editor.create_timeline_motion(document)?;
    editor.seek_timeline(document, 0.51)?;
    let channel = TimelineChannelId::Property(StateProperty::MeshGeometry {
        mesh: mesh.id.clone(),
    });
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .channel(&channel)
            .unwrap()
            .editable
    );
    assert_eq!(
        editor.mesh_deform_target(&mesh.id, None),
        Some((vertex, Some(110)))
    );
    editor.select_mesh_deform_influence(document, &mesh.id, vertex, 111)?;
    assert_eq!(
        editor.mesh_deform_target(&mesh.id, None),
        Some((vertex, Some(111)))
    );
    let write = |influence, x, y, key| TimelineCommand::WriteMeshDeform {
        mesh: mesh.id.clone(),
        vertex,
        influence: Some(influence),
        selected_key: key,
        x,
        y,
    };
    let token = editor.begin_timeline_edit(document, "Write bind point")?;
    editor.update_timeline_edit(document, token, write(111, Some(2.), Some(3.), None))?;
    let candidate = &editor.timeline_edit().unwrap().candidate;
    let track = &candidate.skeletal.as_ref().unwrap().channels.deforms[&mesh.id];
    assert_eq!(track.keys[0].time, 0.51);
    let model = editor.document().unwrap().skeletal_document();
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample_clip(Some(candidate), 0.51)?;
    let draw = playback
        .evaluate_drawables()?
        .drawables
        .into_iter()
        .find(|draw| draw.id == mesh.id)
        .unwrap();
    assert_eq!(draw.positions[0].x, mesh.base_positions[0].x + 1.);
    assert!(model.motion(&clip).unwrap().skeletal.is_none());
    editor.cancel_timeline_edit();
    editor.execute_timeline(document, write(111, Some(2.), Some(3.), None))?;
    let key = editor
        .timeline_projection()
        .unwrap()
        .tracks
        .values()
        .find(|track| track.channel == channel)
        .unwrap()
        .keys[0]
        .reference
        .clone();
    editor.seek_timeline(document, 0.8)?;
    editor.execute_timeline(document, write(110, Some(4.), None, Some(key.clone())))?;
    editor.execute_timeline(document, write(111, Some(8.), None, Some(key.clone())))?;
    let model = editor.document().unwrap().skeletal_document();
    let track = &model
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&mesh.id];
    assert_eq!(track.keys[0].id, key.key_id);
    assert_eq!(track.keys[0].time, 0.51);
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(111), 0.51)?,
        zipzi_core::Vec2::new(8., 3.)
    );
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(110), 0.51)?,
        zipzi_core::Vec2::new(4., 0.)
    );
    editor.execute_timeline(
        document,
        TimelineCommand::Delete {
            keys: vec![key],
            events: vec![],
        },
    )?;
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .channel(&channel)
            .unwrap()
            .tracks
            .is_empty()
    );
    Ok(())
}

#[test]
fn imported_geometry_uses_the_same_local_vertex_target_in_timeline_and_sdk() -> anyhow::Result<()> {
    use zipzi_core::document::{MotionContainer, MotionEdit};
    use zipzi_sdk::MotionCurveEdit;
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    for spine in [true, false] {
        let (doc, _) = if spine {
            Document::import_spine(&fixtures.join("spine_compat/dating/timed-tracks.json"))?
        } else {
            Document::import_model3(&fixtures.join("external_v42/model.model3.json"))?
        };
        let mut editor = crate::support::editor_from_document(doc);
        let document = editor.active_id().unwrap();
        let state = editor.document().unwrap().skeletal_document();
        let mesh = state.mesh(&state.mesh_order()[0]).unwrap().clone();
        let vertex = mesh.vertex_ids[0];
        let host = editor.runtime_host();
        let client = host.write().register_client()?;
        let session = editor.document().unwrap().runtime_session_id();
        editor.set_workspace(LayoutTemplate::Animation)?;
        let clip = if spine {
            let selection = editor.document().unwrap().motion_resources()[0]
                .selection
                .clone();
            let clip = selection.clip_id.clone();
            crate::support::publish_host(
                &host,
                client,
                session,
                "Parameter shape on sequence",
                |edit| {
                    edit.create_parameter(Parameter {
                        id: id(100),
                        name: "Shape".into(),
                        maximum: 1.,
                        default_value: 1.,
                        ..Default::default()
                    })?;
                    let axis = BindingAxis::new(id(100), vec![0., 1.]);
                    let keyforms = axis
                        .samples
                        .iter()
                        .map(|sample| {
                            let mut positions = mesh.base_positions.clone();
                            positions[0].x += 3. * sample.value;
                            (positions, Default::default(), None)
                        })
                        .collect();
                    edit.create_binding(MeshBinding {
                        id: id(101),
                        mesh_id: mesh.id.clone(),
                        axes: vec![axis],
                        columns: keyforms,
                    })
                },
            )?;
            editor.sync_runtime()?;
            editor.select_motion(document, selection)?;
            clip
        } else {
            editor.create_timeline_motion(document)?
        };
        let sdk_copy = id(103);
        crate::support::publish_host(&host, client, session, "Compare mesh authoring", |edit| {
            edit.edit_motion(MotionEdit::DuplicateClip {
                source: clip.clone(),
                id: sdk_copy.clone(),
                name: "SDK".into(),
                registration_id: id(104),
                destination: MotionContainer::Root,
            })?;
            edit.edit_motion_curve(
                &sdk_copy,
                MotionCurveEdit::WriteMeshDeformKey {
                    mesh: mesh.id.clone(),
                    vertex_id: vertex,
                    track_id: id(105),
                    key_id: id(106),
                    time: 0.5,
                    offset: zipzi_core::Vec2::new(2., 0.),
                },
            )?;
            Ok(())
        })?;
        editor.sync_runtime()?;
        editor.seek_timeline(document, 0.5)?;
        let base = editor.mesh_deform_position(&mesh.id, vertex, None, 0.5)?;
        if spine {
            // Parameter shape +3 and imported packed deform +2 on frame 1.
            assert_eq!(base.x, mesh.base_positions[0].x + 5.);
        }
        editor.execute_timeline(
            document,
            TimelineCommand::WriteMeshDeform {
                mesh: mesh.id.clone(),
                vertex,
                influence: None,
                selected_key: None,
                x: Some(base.x + 2.),
                y: None,
            },
        )?;
        let state = editor.document().unwrap().skeletal_document();
        let track = &state
            .motion(&clip)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .deforms[&mesh.id];
        assert_eq!(
            track.keys[0].vertex_offsets.as_ref().unwrap()[0].offset.x,
            2.
        );
        let positions =
            |state: &zipzi_core::state::DocumentState, clip: &str| -> anyhow::Result<Vec<_>> {
                let mut preview = MotionEditingPreview::new(state);
                [0., 0.25, 0.5, 0.75]
                    .into_iter()
                    .map(|t| {
                        preview.sample(Some(clip), t)?;
                        Ok(preview
                            .evaluate_drawables()?
                            .drawables
                            .into_iter()
                            .find(|d| d.id == mesh.id)
                            .unwrap()
                            .positions)
                    })
                    .collect()
            };
        let expected = positions(&state, &clip)?;
        assert_eq!(positions(&state, &sdk_copy)?, expected);
        crate::support::publish_host(&host, client, session, "Keep the copy", |edit| {
            edit.edit_motion(MotionEdit::DeleteClip { clip: clip.clone() })
        })?;
        editor.sync_runtime()?;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("copy.zipzi");
        let save = editor.prepare_save(document, &file, false)?;
        editor.finish_save(&mut save.run())?;
        let reopened = Document::open(&file)?.skeletal_document();
        assert_eq!(positions(&reopened, &sdk_copy)?, expected);
    }
    Ok(())
}
