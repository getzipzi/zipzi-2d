use super::common::id;
use zipzi_animation::MotionEditingPreview;
use zipzi_core::{BindingAxis, BindingAxisEditing, MeshBinding, MeshKeyform, Parameter};
use zipzi_editor_core::*;

#[test]
fn mesh_vertex_write_uses_the_snapped_pose_and_preserves_the_selected_key() -> anyhow::Result<()> {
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
            .map(|sample| MeshKeyform {
                samples: vec![sample.id.clone()],
                positions: mesh
                    .base_positions
                    .iter()
                    .map(|point| zipzi_core::Vec2::new(point.x + sample.value * 3., point.y))
                    .collect(),
                ..Default::default()
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(101),
            mesh_id: mesh_id.clone(),
            axes: vec![axis],
            keyforms,
        })
    })?;
    editor.sync_runtime()?;
    editor.set_workspace(WorkspaceKind::Animation)?;
    let clip = editor.create_timeline_motion(document)?;
    let channel = TimelineChannelId::MeshDeform(mesh_id.clone());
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
    editor.update_timeline_view(document, |view| view.filter = TimelineFilter::All)?;
    assert!(!editor.timeline_rows().unwrap().iter().any(|r| r.id == row));
    let parameter_key = |value| TimelineCommand::WriteValue {
        channel: TimelineChannelId::Parameter(parameter.clone()),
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
    assert_eq!(track.keys[0].time, 0.5);
    assert_eq!(
        track.keys[0].vertex_offsets.as_ref().unwrap()[0].offset.x,
        2.
    );
    let model = editor.document().unwrap().skeletal_document();
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample_clip(Some(candidate), 0.5)?;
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
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.5)?.x,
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
        0.5
    );
    assert_eq!(
        editor.timeline_projection().unwrap().tracks[track_id]
            .keys
            .len(),
        1
    );
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.5)?.x,
        16.
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.5)?.x,
        15.
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.5)?.x,
        16.
    );
    editor.execute(EditorCommand::Undo)?;

    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(document, parameter_key(0.))?;
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, vertex, None, 0.5)?.x,
        12.
    );
    let other = mesh.vertex_ids[1];
    assert_eq!(
        editor.mesh_deform_position(&mesh_id, other, None, 0.5)?,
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
    playback.sample(Some(&clip), 0.5)?;
    let draw = playback
        .evaluate_drawables()?
        .drawables
        .into_iter()
        .find(|draw| draw.id == mesh_id)
        .unwrap();
    assert_eq!(draw.positions[0].x, 12.);
    Ok(())
}

#[test]
fn weighted_mesh_timeline_edits_the_selected_bind_point() -> anyhow::Result<()> {
    use zipzi_core::skeleton::{
        Bone, BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };

    let (doc, _asset) = crate::support::rectangle_document(false)?;
    let model = doc.skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap().clone();
    let vertex = mesh.vertex_ids[0];
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    crate::support::publish_host(&host, client, session, "Skin Mesh", |commands| {
        for n in [110, 111] {
            commands.create_bone(
                mesh.part_id.clone().into(),
                Bone {
                    id: id(n),
                    name: format!("Bind {n}"),
                    parent_id: (n != 110).then(|| id(110)),
                    length: 1.,
                    inherit: Default::default(),
                    setup: Default::default(),
                },
            )?;
        }
        commands.set_mesh_skinning(
            &mesh.id,
            Some(MeshSkinning {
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
    editor.set_workspace(WorkspaceKind::Animation)?;
    let clip = editor.create_timeline_motion(document)?;
    editor.seek_timeline(document, 0.51)?;
    let channel = TimelineChannelId::MeshDeform(mesh.id.clone());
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
    assert_eq!(track.keys[0].time, 0.5);
    let model = editor.document().unwrap().skeletal_document();
    let mut playback = MotionEditingPreview::new(&model);
    playback.sample_clip(Some(candidate), 0.5)?;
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
    assert_eq!(track.keys[0].time, 0.5);
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(111), 0.5)?,
        zipzi_core::Vec2::new(8., 3.)
    );
    assert_eq!(
        editor.mesh_deform_position(&mesh.id, vertex, Some(110), 0.5)?,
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
        editor.set_workspace(WorkspaceKind::Animation)?;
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
                            MeshKeyform {
                                positions,
                                samples: vec![sample.id.clone()],
                                ..Default::default()
                            }
                        })
                        .collect();
                    edit.create_binding(MeshBinding {
                        id: id(101),
                        mesh_id: mesh.id.clone(),
                        axes: vec![axis],
                        keyforms,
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
            edit.edit_motion(MotionEdit::DeleteClip { id: clip.clone() })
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

#[test]
fn canvas_mesh_deform_matches_timeline_in_root_bone_and_warp_spaces() -> anyhow::Result<()> {
    use zipzi_core::skeleton::{Bone, BoneChannel, BoneLocal};
    use zipzi_core::{SpaceParentId, Transform, TransformData, Vec2, WarpTransform};
    use zipzi_sdk::{RigEdit, SkinMappingTarget};

    for space in ["root", "bone", "warp", "folded"] {
        let (doc, _asset) = crate::support::cropped_alpha_document()?;
        let mut editor = crate::support::editor_from_document(doc);
        let document = editor.active_id().unwrap();
        let host = editor.runtime_host();
        let session = editor.document().unwrap().runtime_session_id();
        let client = host.write().register_client()?;
        let native = editor.document().unwrap().skeletal_document();
        let mut mesh = native.mesh(&native.mesh_order()[0]).unwrap().clone();
        let mesh_id = mesh.id.clone();
        let vertex = mesh.vertex_ids[0];
        let deform = TimelineChannelId::MeshDeform(mesh_id.clone());
        crate::support::publish_host(&host, client, session, "Sleeve pose", |commands| {
            commands.create_bone(
                mesh.part_id.clone().into(),
                Bone {
                    id: id(3),
                    name: "Forearm".into(),
                    parent_id: None,
                    inherit: Default::default(),
                    length: 100.,
                    setup: BoneLocal {
                        rotation: 0.,
                        ..Default::default()
                    },
                },
            )?;
            let parameter = id(4);
            commands.create_parameter(Parameter {
                id: parameter.clone(),
                name: "Cuff shape".into(),
                minimum: 0.,
                maximum: 1.,
                default_value: 1.,
                ..Default::default()
            })?;
            if space == "bone" {
                mesh.parent_id = Some(SpaceParentId::Bone(id(3)));
            }
            let use_warp = matches!(space, "warp" | "folded");
            if use_warp {
                for p in &mut mesh.base_positions {
                    p.x /= 256.;
                    p.y /= 256.;
                }
                let bottom = if space == "warp" { 256. } else { 0. };
                crate::support::insert_transform(
                    commands,
                    Transform {
                        id: id(5),
                        name: "Cuff Warp".into(),
                        part_id: Some(mesh.part_id.clone().into()),
                        parent_id: Some(SpaceParentId::Bone(id(3))),
                        data: TransformData::Warp(WarpTransform {
                            rows: 1,
                            columns: 1,
                            quad: true,
                            points: vec![
                                Vec2::new(0., 0.),
                                Vec2::new(256., 0.),
                                Vec2::new(256. - bottom, 256.),
                                Vec2::new(bottom, 256.),
                            ],
                            bezier: None,
                        }),
                        ..Default::default()
                    },
                )?;
                mesh.parent_id = SpaceParentId::transform(id(5));
            } else {
                let shift = 10. - mesh.base_positions[0].x;
                for p in &mut mesh.base_positions {
                    p.x += shift;
                }
            }
            mesh.double_sided = true;
            commands.replace_mesh(mesh.clone())?;
            if space == "bone" {
                commands.edit_rig(RigEdit::CreateSlot {
                    id: id(8),
                    bone: id(3),
                    name: "Cuff slot".into(),
                    placeholder: id(9),
                })?;
                commands.edit_rig(RigEdit::CreateSkin {
                    id: id(10),
                    name: "Cuff skin".into(),
                })?;
                commands.edit_rig(RigEdit::SetDefaultSkin { skin: Some(id(10)) })?;
                commands.edit_rig(RigEdit::SetSkinMapping {
                    skin: id(10),
                    slot: id(8),
                    placeholder: id(9),
                    target: Some(SkinMappingTarget::Mesh(mesh_id.clone())),
                })?;
                // A seam to an inactive costume attachment contributes nothing to this pose.
                let mut spare = mesh.clone();
                spare.id = id(11);
                spare.runtime_id = "spare".into();
                crate::support::insert_fixture_mesh(commands, spare)?;
                commands.edit_rig(RigEdit::CreateSlot {
                    id: id(14),
                    bone: id(3),
                    placeholder: id(12),
                    name: "Spare".into(),
                })?;
                commands.edit_rig(RigEdit::SetSlotPlaceholder {
                    slot: id(14),
                    placeholder: None,
                })?;
                commands.edit_rig(RigEdit::SetSkinMapping {
                    skin: id(10),
                    slot: id(14),
                    placeholder: id(12),
                    target: Some(SkinMappingTarget::Mesh(id(11))),
                })?;
                crate::support::insert_glue(
                    commands,
                    zipzi_core::Glue {
                        id: id(13),
                        runtime_id: "seam".into(),
                        name: "Sleeve seam".into(),
                        mesh_a_id: mesh_id.clone().into(),
                        mesh_b_id: id(11).into(),
                        intensity: 1.,
                        binding: None,
                        pairs: vec![zipzi_core::GlueVertexPair {
                            vertex_a: Some(vertex),
                            vertex_b: Some(vertex),
                            weight_a: 1.,
                            weight_b: 0.,
                            ..Default::default()
                        }],
                    },
                )?;
                // This legal self-pair has a zero displacement for every possible pose.
                crate::support::insert_glue(
                    commands,
                    zipzi_core::Glue {
                        id: id(15),
                        runtime_id: "self_pair".into(),
                        name: "Self pair".into(),
                        mesh_a_id: mesh_id.clone().into(),
                        mesh_b_id: mesh_id.clone().into(),
                        intensity: 1.,
                        binding: None,
                        pairs: vec![zipzi_core::GlueVertexPair {
                            vertex_a: Some(vertex),
                            vertex_b: Some(vertex),
                            weight_a: 1.,
                            weight_b: 0.,
                            ..Default::default()
                        }],
                    },
                )?;
            }
            let scale = if use_warp { 256. } else { 1. };
            let axis = BindingAxis::new(&parameter, vec![0., 1.]);
            commands.create_binding(MeshBinding {
                id: id(7),
                mesh_id: mesh.id.clone(),
                keyforms: axis
                    .samples
                    .iter()
                    .map(|sample| MeshKeyform {
                        samples: vec![sample.id.clone()],
                        positions: mesh
                            .base_positions
                            .iter()
                            .map(|p| Vec2::new(p.x + sample.value * 3. / scale, p.y))
                            .collect(),
                        ..Default::default()
                    })
                    .collect(),
                axes: vec![axis],
            })
        })?;
        editor.sync_runtime()?;
        if space == "bone" {
            editor.execute(EditorCommand::SelectObject(ObjectRef::new(
                ObjectKind::Mesh,
                &mesh_id,
            )))?;
            editor.set_canvas_metrics(ViewportMetrics {
                width: 1000.,
                height: 1000.,
                scale_factor: 1.,
            });
            let binding = editor.primary_viewport_binding().unwrap();
            let frame = editor.preview_for(binding)?.canvas.unwrap();
            assert!(editor.present_frame(frame));
            let setup = editor.overlay_for_viewport(binding);
            assert!(
                setup
                    .vertices
                    .iter()
                    .find(|v| v.id == vertex)
                    .unwrap()
                    .editable,
                "An inactive attachment must not pin the Modeling vertex"
            );
        }
        editor.set_workspace(WorkspaceKind::Animation)?;
        editor.set_canvas_metrics(ViewportMetrics {
            width: 1000.,
            height: 1000.,
            scale_factor: 1.,
        });
        let binding = editor.primary_viewport_binding().unwrap();
        editor.set_viewport_zoom(binding, 1.3, None)?;
        let clip = editor.create_timeline_motion(document)?;
        let bone_channel = TimelineChannelId::Bone {
            bone_id: id(3),
            channel: BoneChannel::Rotation,
        };
        editor.execute_timeline(
            document,
            TimelineCommand::WriteValue {
                channel: bone_channel.clone(),
                track_id: None,
                selected_key: None,
                value: 15.,
            },
        )?;
        let track = editor
            .timeline_projection()
            .unwrap()
            .channel(&bone_channel)
            .unwrap()
            .tracks[0]
            .clone();
        editor.set_animation_canvas_tool(document, AnimationCanvasTool::Select)?;
        let mut evaluator = AnimationEvaluator::default();
        let mut show = |editor: &mut Editor| -> anyhow::Result<_> {
            editor.invalidate_animation_requests();
            let evaluated =
                evaluator.evaluate(&editor.animation_request().unwrap(), |_, _| true)?;
            let (identity, transform) = editor
                .animation_viewport_request(binding, evaluated.identity)
                .unwrap();
            let frame = evaluated.scene.viewport_frame.clone();
            assert!(editor.present_animation_canvas(
                identity,
                evaluated.snapshot,
                Some((evaluated.geometry.unwrap(), transform))
            ));
            Ok((identity, transform, frame))
        };
        let (identity, transform, frame) = show(&mut editor)?;
        let positions = |frame: &zipzi_core::DrawableFrame| {
            frame
                .drawables
                .iter()
                .find(|p| p.id == mesh_id)
                .unwrap()
                .positions
                .clone()
        };
        let baseline = positions(&frame);
        let select = Vec2::new(
            baseline[0].x * 0.7 + (baseline[1].x + baseline[3].x) * 0.15,
            baseline[0].y * 0.7 + (baseline[1].y + baseline[3].y) * 0.15,
        );
        let down = |editor: &mut Editor, point| {
            editor.begin_canvas_gesture(binding, point, false, false, false)
        };
        down(
            &mut editor,
            transform.to_viewport(ModelPoint {
                x: select.x,
                y: select.y,
            }),
        )?;
        let overlay = editor.animation_pose_overlay(identity);
        assert_eq!(overlay.vertices.len(), mesh.vertex_ids.len(), "{space}");
        let point = overlay
            .vertices
            .iter()
            .find(|v| v.id == vertex)
            .unwrap()
            .position;
        if space == "folded" {
            assert!(
                down(&mut editor, point)
                    .unwrap_err()
                    .to_string()
                    .contains("Warp")
            );
            assert!(
                editor
                    .timeline_projection()
                    .unwrap()
                    .channel(&deform)
                    .unwrap()
                    .tracks
                    .is_empty()
            );
            continue;
        }
        let token = down(&mut editor, point)?.capture.unwrap();
        let (dy, dx) = if space == "root" {
            (0., 2.)
        } else {
            let (sin, cos) = 15_f32.to_radians().sin_cos();
            (-2. * sin, 2. * cos)
        };
        let (dx, dy) = (dx * transform.scale, dy * transform.scale);
        let target = ViewportPoint {
            x: point.x + dx,
            y: point.y + dy,
        };
        editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point: target,
                left_down: true,
            },
        )?;
        let (candidate, _, _) = show(&mut editor)?;
        let overlay = editor.animation_pose_overlay(candidate);
        let current = overlay
            .vertices
            .iter()
            .find(|v| v.id == vertex)
            .unwrap()
            .position;
        assert!(
            (current.x - target.x).hypot(current.y - target.y) < 0.001,
            "{space}"
        );
        editor.update_canvas_gesture(token, CanvasInput::Up { point: target })?;
        let state = editor.document().unwrap().skeletal_document();
        let channels = &state
            .motion(&clip)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels;
        assert!(channels.scalars.iter().any(|t| t.id == track));
        let deform = &channels.deforms[&mesh_id];
        let offset = deform.keys[0].vertex_offsets.as_ref().unwrap()[0].offset;
        let local_step = if space == "warp" { 2. / 256. } else { 2. };
        assert!(
            (offset.x - local_step).abs() < 0.0001,
            "{space}: {offset:?}"
        );
        assert!(offset.y.abs() < 0.0001);
        assert_eq!(state.mesh(&mesh_id).unwrap().vertex_ids, mesh.vertex_ids);
        assert_eq!(state.mesh(&mesh_id).unwrap().uvs, mesh.uvs);
        let (_, _, canvas_frame) = show(&mut editor)?;
        let expected_positions = positions(&canvas_frame);
        editor.execute(EditorCommand::Undo)?;
        let base = editor.mesh_deform_position(&mesh_id, vertex, None, 0.)?;
        editor.execute_timeline(
            document,
            TimelineCommand::WriteMeshDeform {
                mesh: mesh_id.clone(),
                vertex,
                influence: None,
                selected_key: None,
                x: Some(base.x + local_step),
                y: None,
            },
        )?;
        let (identity, _, numeric_frame) = show(&mut editor)?;
        for (a, b) in positions(&numeric_frame).iter().zip(expected_positions) {
            assert!((a.x - b.x).hypot(a.y - b.y) < 0.0001);
        }
        let proj = editor.timeline_projection().unwrap();
        let first_track = &proj
            .channel(&TimelineChannelId::MeshDeform(mesh_id.clone()))
            .unwrap()
            .tracks[0];
        let key_id = proj.tracks[first_track].keys[0].reference.key_id.clone();
        let point = editor.animation_pose_overlay(identity).vertices[0].position;
        let new_token = down(&mut editor, point)?.capture.unwrap();
        editor.update_canvas_gesture(
            new_token,
            CanvasInput::Up {
                point: ViewportPoint {
                    x: point.x + 2. * dx,
                    y: point.y + 2. * dy,
                },
            },
        )?;
        let proj = editor.timeline_projection().unwrap();
        let track = &proj
            .channel(&TimelineChannelId::MeshDeform(mesh_id.clone()))
            .unwrap()
            .tracks[0];
        assert_eq!(proj.tracks[track].keys.len(), 1);
        assert_eq!(proj.tracks[track].keys[0].reference.key_id, key_id);
        if space == "bone" {
            crate::support::publish_host(
                &host,
                client,
                session,
                "Enable sleeve seam",
                |commands| {
                    commands.edit_rig(RigEdit::SetSlotPlaceholder {
                        slot: id(14),
                        placeholder: Some(id(12)),
                    })
                },
            )?;
            editor.sync_runtime()?;
            let (identity, _, _) = show(&mut editor)?;
            let overlay = editor.animation_pose_overlay(identity);
            let seam_vertex = overlay.vertices.iter().find(|v| v.id == vertex).unwrap();
            assert!(!seam_vertex.editable);
            assert!(
                down(&mut editor, seam_vertex.position)
                    .unwrap_err()
                    .to_string()
                    .contains("Glue")
            );
            crate::support::publish_host(&host, client, session, "Lock cuff", |commands| {
                commands.edit_rig(RigEdit::SetSlotPlaceholder {
                    slot: id(14),
                    placeholder: None,
                })?;
                let model = commands.read_document()?;
                let mut flags = model.editor_state().clone();
                flags.objects.entry(mesh_id.clone()).or_default().locked = true;
                commands.replace_editor_state(flags)
            })?;
            editor.sync_runtime()?;
            let (identity, _, _) = show(&mut editor)?;
            let grip = editor.animation_pose_overlay(identity).vertices[0].position;
            assert!(
                down(&mut editor, grip)
                    .unwrap_err()
                    .to_string()
                    .contains("locked")
            );
            crate::support::publish_host(
                &host,
                client,
                session,
                "Hide cuff attachment",
                |commands| {
                    commands.edit_rig(RigEdit::SetSlotPlaceholder {
                        slot: id(8),
                        placeholder: None,
                    })
                },
            )?;
            editor.sync_runtime()?;
            let (identity, _, frame) = show(&mut editor)?;
            assert!(
                frame
                    .drawables
                    .iter()
                    .all(|draw| draw.id != mesh_id || !draw.visible)
            );
            assert!(editor.animation_pose_overlay(identity).vertices.is_empty());
            let input = down(&mut editor, grip)?;
            if let Some(token) = input.capture {
                assert_eq!(
                    token.kind,
                    zipzi_editor_core::ViewportInteractionKind::Selection
                );
                editor.cancel_viewport_interaction(token);
            }
            assert!(editor.timeline_edit().is_none());
        }
    }
    Ok(())
}

#[test]
fn canvas_weighted_mesh_moves_only_the_selected_influence_in_native_and_imported_rigs()
-> anyhow::Result<()> {
    use zipzi_core::Vec2;
    use zipzi_core::skeleton::{
        Bone, BoneChannel, BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };

    fn spine_document() -> anyhow::Result<(Document, tempfile::TempDir)> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("weighted.json");
        let positions = [[-15., -15.], [15., -15.], [15., 15.], [-15., 15.]];
        let vertices: Vec<_> = positions
            .into_iter()
            .flat_map(|[x, y]| [2., 0., x, y, 0.5, 1., x, y, 0.5])
            .collect();
        let source = serde_json::json!({
            "skeleton": {"spine": "4.3.26"},
            "bones": [{"name":"upper"}, {"name":"forearm", "parent":"upper"}],
            "slots": [{"name":"cuff", "bone":"forearm", "attachment":"tile"}],
            "skins": [{"name":"default", "attachments":{"cuff":{"tile":{
                "type":"mesh", "uvs":[0,0,1,0,1,1,0,1],
                "triangles":[0,1,2,0,2,3], "vertices":vertices, "hull":4
            }}}}],
            "animations":{"wave":{"attachments":{"default":{"cuff":{"tile":{"deform":[
                {"vertices":[2,1,1,2]}, {"time":0.4,"vertices":[3,2,3,2]}
            ]}}}}}}
        });
        std::fs::write(&path, serde_json::to_vec(&source)?)?;
        std::fs::write(
            dir.path().join("weighted.atlas"),
            "tile.png\nsize: 2,2\ntile\nbounds: 0,0,2,2\n",
        )?;
        let tile = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/spine_compat/dating/tile.png");
        std::fs::copy(tile, dir.path().join("tile.png"))?;
        let (document, _) = Document::import_spine(&path)?;
        Ok((document, dir))
    }

    for source in ["native", "Spine", "Cubism"] {
        let (document, _assets) = match source {
            "Spine" => spine_document()?,
            "Cubism" => {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/external_v42/model.model3.json");
                let (document, _) = Document::import_model3(&path)?;
                (document, tempfile::tempdir()?)
            }
            _ => crate::support::cropped_alpha_document()?,
        };
        let mut editor = crate::support::editor_from_document(document);
        let document = editor.active_id().unwrap();
        let model = editor.document().unwrap().skeletal_document();
        let mesh_id = model
            .mesh_order()
            .iter()
            .find(|id| !model.mesh(id).unwrap().vertex_ids.is_empty())
            .unwrap()
            .clone();
        let host = editor.runtime_host();
        let client = host.write().register_client()?;
        let session = editor.document().unwrap().runtime_session_id();
        if source != "Spine" {
            let mut mesh = model.mesh(&mesh_id).unwrap().clone();
            let native = source == "native";
            crate::support::publish_host(&host, client, session, "Add cuff bones", |commands| {
                for (bone, parent, name) in
                    [(110, None, "Upper arm"), (111, Some(id(110)), "Forearm")]
                {
                    commands.create_bone(
                        mesh.part_id.clone().into(),
                        Bone {
                            id: id(bone),
                            name: name.into(),
                            parent_id: parent,
                            length: 16.,
                            inherit: Default::default(),
                            setup: Default::default(),
                        },
                    )?;
                }
                if native {
                    for point in &mut mesh.base_positions {
                        point.x = point.x * 0.12 - 15.;
                        point.y = point.y * 0.12 - 15.;
                    }
                } else {
                    // Keep this imported artwork but use the same setup-space
                    // rectangle as the native and Spine weighting examples.
                    let [a, b, c, d, ..] = mesh.base_positions.as_mut_slice() else {
                        panic!("Expected a rectangular Cubism fixture mesh");
                    };
                    *a = Vec2::new(-15., -15.);
                    *b = Vec2::new(15., -15.);
                    *c = Vec2::new(15., 15.);
                    *d = Vec2::new(-15., 15.);
                }
                mesh.parent_id = None;
                mesh.double_sided = true;
                commands.replace_mesh(mesh.clone())?;
                commands.set_mesh_skinning(
                    &mesh_id,
                    Some(MeshSkinning {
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
                                            bone_id: id(n.into()),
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
        }
        let model = editor.document().unwrap().skeletal_document();
        let mesh = model.mesh(&mesh_id).unwrap();
        let vertex = mesh.vertex_ids[0];
        let weights = mesh.skinning.as_ref().unwrap().vertex(vertex).unwrap();
        assert_eq!(weights.influences.len(), 2, "{source}");
        let [other, selected] = [&weights.influences[0], &weights.influences[1]];
        assert_eq!(selected.bind.weight, 0.5, "{source}");
        let bone_id = selected.bind.bone_id.clone();
        let other_id = other.id;
        let influence_id = selected.id;
        editor.set_workspace(WorkspaceKind::Animation)?;
        editor.set_canvas_metrics(ViewportMetrics {
            width: 500.,
            height: 480.,
            scale_factor: 1.,
        });
        let binding = editor.primary_viewport_binding().unwrap();
        editor.set_viewport_zoom(binding, 4., None)?;
        let other_motion = editor.create_timeline_motion(document)?;
        let wave = if source == "Spine" {
            let imported = editor
                .document()
                .unwrap()
                .motion_resources()
                .into_iter()
                .find(|m| m.selection.clip_id != other_motion)
                .unwrap()
                .selection;
            let id = imported.clip_id.clone();
            editor.select_motion(document, imported)?;
            id
        } else {
            editor.create_timeline_motion(document)?
        };
        let rotate = |value| TimelineCommand::WriteValue {
            channel: TimelineChannelId::Bone {
                bone_id: bone_id.clone(),
                channel: BoneChannel::Rotation,
            },
            track_id: None,
            selected_key: None,
            value,
        };
        editor.execute_timeline(document, rotate(90.))?;
        editor.execute_timeline(
            document,
            TimelineCommand::WriteMeshDeform {
                mesh: mesh_id.clone(),
                vertex,
                influence: Some(other_id),
                selected_key: None,
                x: Some(3.),
                y: Some(4.),
            },
        )?;
        editor.seek_timeline(document, 12. / 30.)?;
        editor.execute_timeline(document, rotate(180.))?;
        editor.set_animation_canvas_tool(document, AnimationCanvasTool::Select)?;
        let saved_baseline = editor.document().unwrap().skeletal_document();
        let saved_motion = saved_baseline.motion(&wave).unwrap();
        let imported_before = saved_motion
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .source_deforms
            .iter()
            .map(|(id, track)| (id.clone(), track.clone()))
            .collect::<Vec<_>>();
        if source == "Spine" {
            assert!(!imported_before.is_empty());
        }
        let mut evaluator = AnimationEvaluator::default();
        let mut show = |editor: &mut Editor| -> anyhow::Result<_> {
            let evaluated =
                evaluator.evaluate(&editor.animation_request().unwrap(), |_, _| true)?;
            let (identity, transform) = editor
                .animation_viewport_request(binding, evaluated.identity)
                .unwrap();
            let frame = evaluated.scene.viewport_frame.clone();
            assert!(editor.present_animation_canvas(
                identity,
                evaluated.snapshot,
                Some((evaluated.geometry.unwrap(), transform))
            ));
            Ok((identity, transform, frame))
        };
        for (time, expected) in [(0., Vec2::new(0., -2.)), (0.4, Vec2::new(-2., 0.))] {
            editor.seek_timeline(document, time)?;
            let (identity, transform, _) = show(&mut editor)?;
            let choose = |editor: &mut Editor, point| {
                editor.begin_canvas_gesture(binding, point, false, false, false)
            };
            if editor.animation_pose_overlay(identity).vertices.is_empty() {
                // This fixture puts its bones over the cuff. Choose the mesh in the tree
                // before picking its individual influences with the shared Select tool.
                editor.select_workspace_objects(
                    document,
                    vec![ObjectRef::new(ObjectKind::Mesh, &mesh_id)],
                )?;
            }
            let presented = editor.animation_pose_overlay(identity);
            let point = presented
                .vertices
                .iter()
                .find(|p| p.id == vertex)
                .unwrap_or_else(|| panic!("{source} cuff was not picked"))
                .position;
            if time == 0. {
                assert!(choose(&mut editor, point)?.capture.is_none(), "{source}");
                assert_eq!(editor.animation_mesh_influences().len(), 2);
                assert!(
                    editor
                        .animation_mesh_influences()
                        .iter()
                        .all(|i| !i.selected)
                );
                editor.select_animation_mesh_influence(document, influence_id)?;
            }
            let baseline =
                editor.mesh_deform_position(&mesh_id, vertex, Some(influence_id), time)?;
            let other = editor.mesh_deform_position(&mesh_id, vertex, Some(other_id), time)?;
            let target = ViewportPoint {
                x: point.x + transform.scale,
                y: point.y,
            };
            let token = choose(&mut editor, point)?.capture.unwrap();
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point: target,
                    left_down: true,
                },
            )?;
            let (candidate, _, _) = show(&mut editor)?;
            let shown = editor.animation_pose_overlay(candidate);
            let shown = shown
                .vertices
                .iter()
                .find(|p| p.id == vertex)
                .unwrap()
                .position;
            assert!(
                (shown.x - target.x).hypot(shown.y - target.y) < 0.001,
                "{source}"
            );
            editor.update_canvas_gesture(token, CanvasInput::Up { point: target })?;
            let result = editor.mesh_deform_position(&mesh_id, vertex, Some(influence_id), time)?;
            assert!(
                (result.x - baseline.x - expected.x).hypot(result.y - baseline.y - expected.y)
                    < 1e-4,
                "{source} @{time}: {result:?} from {baseline:?}"
            );
            assert_eq!(
                editor.mesh_deform_position(&mesh_id, vertex, Some(other_id), time)?,
                other
            );
        }
        if source == "native" {
            let (identity, _, _) = show(&mut editor)?;
            let prior = editor.document().unwrap().history_lengths();
            let point = editor.animation_pose_overlay(identity).vertices[0].position;
            let token = editor
                .begin_canvas_gesture(binding, point, false, false, false)?
                .capture
                .unwrap();
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point: ViewportPoint {
                        x: point.x + 8.,
                        y: point.y,
                    },
                    left_down: true,
                },
            )?;
            let candidate = editor.timeline_edit().unwrap().identity;
            let invalid = ViewportPoint {
                x: f32::NAN,
                y: point.y,
            };
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point: invalid,
                    left_down: true,
                },
            )?;
            assert_eq!(editor.timeline_edit().unwrap().identity, candidate);
            assert!(
                editor
                    .update_canvas_gesture(token, CanvasInput::Up { point: invalid })
                    .is_err()
            );
            assert!(editor.timeline_edit().is_none());
            assert_eq!(editor.document().unwrap().history_lengths(), prior);
        }
        let final_model = editor.document().unwrap().skeletal_document();
        assert_eq!(final_model.mesh(&mesh_id).unwrap().skinning, mesh.skinning);
        assert_eq!(
            final_model.motion(&other_motion),
            saved_baseline.motion(&other_motion)
        );
        for (id, track) in &imported_before {
            assert_eq!(
                &final_model
                    .motion(&wave)
                    .unwrap()
                    .skeletal
                    .as_ref()
                    .unwrap()
                    .channels
                    .source_deforms[id],
                track
            );
        }
        if source == "native" {
            let mut binding_data = mesh.skinning.as_ref().unwrap().as_ref().clone();
            for v in &mut binding_data.vertices {
                for input in &mut v.influences {
                    input.bind.weight = if input.id == influence_id { 0. } else { 1. };
                }
            }
            crate::support::publish_host(
                &host,
                client,
                session,
                "Set zero influence",
                |commands| commands.set_mesh_skinning(&mesh_id, Some(binding_data)),
            )?;
            editor.sync_runtime()?;
            let (identity, _, _) = show(&mut editor)?;
            let point = editor.animation_pose_overlay(identity).vertices[0].position;
            let error = editor
                .begin_canvas_gesture(binding, point, false, false, false)
                .unwrap_err();
            assert!(error.to_string().contains("zero weight"));
            assert!(editor.timeline_edit().is_none());
        }
    }
    Ok(())
}
