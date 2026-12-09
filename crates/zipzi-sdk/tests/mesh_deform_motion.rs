use super::{id, image, session};
use zipzi_animation::{skeletal::SkeletalClip, MotionEditingPreview, MotionPreview};
use zipzi_core::document::{
    MotionContainer, MotionEdit, SceneContentEdit, ShapeTarget, VertexContentPatch,
};
use zipzi_core::state::RecordDomain;
use zipzi_core::{
    BindingAxis, BindingAxisEditing, DrawableFrame, FrameEvaluator, MeshBinding, MeshKeyform,
    Parameter, RotationPose, RotationTransform, Transform, TransformData, Vec2,
};
use zipzi_sdk::{
    AuthoringSession, Commands, MotionCurveEdit, MotionKeyRef, ProjectIo, ResourceStore, Status,
};

fn edit(
    session: &mut AuthoringSession,
    write: impl FnOnce(&mut Commands<'_>) -> Result<(), Status>,
) {
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), write).unwrap();
    session
        .publish(draft.prepare("Edit Mesh motion").unwrap())
        .unwrap();
}

fn vertex(frame: &DrawableFrame, index: usize) -> Vec2 {
    frame
        .drawables
        .iter()
        .find(|drawable| drawable.id == id(3))
        .unwrap()
        .positions[index]
}

fn skinned_sequence(scale_x: f32, reversed: bool) -> AuthoringSession {
    use zipzi_core::skeleton::{
        AttachmentSequence, Bone, BoneInfluence, BoneLocal, MeshSkinInfluence, MeshSkinVertex,
        MeshSkinning, Placeholder, SequenceFrame, Skin, SkinEntry, Slot,
    };

    let mut session = session();
    image(&mut session, &ResourceStore::default(), [255; 4]);
    let snapshot = session.snapshot();
    let mut b = snapshot.document().builder();
    b.create_bone(
        id(2).into(),
        Bone {
            id: id(5),
            name: "Bind".into(),
            parent_id: None,
            length: 1.,
            inherit: Default::default(),
            setup: BoneLocal {
                scale_x,
                ..Default::default()
            },
        },
    )
    .unwrap();
    let mut mesh = b.mesh(&id(3)).unwrap().clone();
    let mut vertices: Vec<_> = mesh
        .vertex_ids
        .iter()
        .zip(&mesh.base_positions)
        .map(|(&vertex_id, p)| MeshSkinVertex {
            vertex_id,
            influences: vec![
                MeshSkinInfluence {
                    id: 1,
                    bind: BoneInfluence {
                        bone_id: id(5),
                        local: Vec2::new(if scale_x == 0. { p.x } else { p.x / scale_x }, p.y),
                        weight: 1.,
                    },
                },
                MeshSkinInfluence {
                    id: 2,
                    bind: BoneInfluence {
                        bone_id: id(5),
                        local: Vec2::new(9., 9.),
                        weight: 0.,
                    },
                },
            ],
        })
        .collect();
    if reversed {
        vertices.reverse();
    }
    mesh.skinning = Some(
        MeshSkinning {
            vertices: vertices.into(),
        }
        .into(),
    );
    b.replace_mesh(mesh.clone()).unwrap();
    b.create_slot(Slot {
        id: id(6),
        name: "Slot".into(),
        bone_id: id(5),
        draw_order: 0,
        legacy_attachment_ties: false,
        members: Default::default(),
        color: [1.; 4],
        dark_color: None,
        placeholders: vec![Placeholder {
            id: id(7),
            name: "Image".into(),
        }],
        setup_placeholder_id: Some(id(7)),
    })
    .unwrap();
    b.add_mesh_member(&id(6), &mesh.id).unwrap();
    b.create_skin(Skin {
        id: id(8),
        name: "Default".into(),
        entries: vec![SkinEntry {
            slot_id: id(6),
            placeholder_id: id(7),
            target_id: mesh.id.clone(),
        }],
    })
    .unwrap();
    b.replace_member_sequence(
        &mesh.id,
        AttachmentSequence {
            setup: 0,
            frames: [Some(mesh.base_positions.clone()), None]
                .into_iter()
                .map(|positions| SequenceFrame {
                    asset: id(4),
                    uvs: mesh.uvs.clone(),
                    positions,
                })
                .collect(),
        },
    )
    .unwrap();
    AuthoringSession::new(
        zipzi_sdk::Snapshot::new(b.freeze().unwrap().state, snapshot.resources().clone()).unwrap(),
    )
}

fn base_vertices(updates: Vec<VertexContentPatch>) -> SceneContentEdit {
    SceneContentEdit::MeshVertices {
        mesh_id: id(3),
        target: ShapeTarget::Base,
        updates,
    }
}

#[test]
fn base_vertex_entrypoints_share_skinning_sequence_and_history() {
    for (scale, reversed) in [(1., false), (2., true)] {
        let mut direct = skinned_sequence(scale, reversed);
        let baseline = direct.snapshot().clone();
        let mut content = AuthoringSession::new(baseline.clone());
        let position = Vec2::new(0.5, 0.);
        for (s, scene) in [(&mut direct, false), (&mut content, true)] {
            let ((), prepared) = crate::support::prepared(s, |c| {
                if scene {
                    let outcome = c.edit_scene_content(
                        base_vertices(vec![VertexContentPatch {
                            vertex_id: 1,
                            position: Some(position),
                            uv: None,
                        }]),
                        Default::default(),
                        &Default::default(),
                    )?;
                    assert_eq!(outcome.affected, [id(3)]);
                } else {
                    c.set_vertex_positions(&id(3), &[(1, position)])?;
                }
                Ok(())
            })
            .unwrap();
            assert!(prepared
                .writes()
                .records()
                .iter()
                .any(|r| r.domain == RecordDomain::Slot && r.id == id(6)));
            s.publish(prepared).unwrap();
            assert_eq!(s.history_state().undo_steps, 1);
        }
        let doc = direct.snapshot().document();
        let mesh = doc.mesh(&id(3)).unwrap();
        let slot = doc.slot(&id(6)).unwrap();
        assert_eq!(content.snapshot().document().mesh(&id(3)), Some(mesh));
        assert_eq!(content.snapshot().document().slot(&id(6)), Some(slot));
        assert_eq!(mesh.base_positions[0].x, 0.5);
        let influences = &mesh
            .skinning
            .as_ref()
            .unwrap()
            .vertex(1)
            .unwrap()
            .influences;
        assert_eq!(influences[0].bind.local.x, 0.5 / scale);
        assert_eq!(influences[1].bind.local, Vec2::new(9., 9.));
        let frames = &slot.members[0].sequence().unwrap().frames;
        assert_eq!(frames[0].positions.as_ref().unwrap()[0].x, 0.5);
        assert!(frames[1].positions.is_none());
        let frame = |s: &AuthoringSession| {
            crate::support::frame(s.snapshot(), &Default::default()).unwrap()
        };
        assert_eq!(frame(&direct), frame(&content));
        assert_eq!(vertex(&frame(&direct), 0).x, 0.5);

        let unchanged = direct.snapshot().content_id();
        edit(&mut direct, |c| {
            c.set_vertex_positions(&id(3), &[(1, position)])
        });
        assert_eq!(direct.snapshot().content_id(), unchanged);
        assert_eq!(direct.history_state().undo_steps, 1);
        for s in [&mut direct, &mut content] {
            s.undo(s.version()).unwrap();
            assert_eq!(s.snapshot().content_id(), baseline.content_id());
            assert_eq!(vertex(&frame(s), 0).x, 0.);
        }
    }
}

#[test]
fn base_vertex_uv_and_failed_linked_edits_preserve_bind_points_and_redo() {
    let mut s = skinned_sequence(2., true);
    let baseline = s.snapshot().clone();
    let uv = VertexContentPatch {
        vertex_id: 1,
        position: None,
        uv: Some(Vec2::new(0.25, 0.)),
    };
    let (outcome, prepared) = crate::support::prepared(&s, |c| {
        c.edit_scene_content(
            base_vertices(vec![uv.clone()]),
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    let work_limit = outcome.work.workspace_bytes;
    assert!(prepared
        .writes()
        .records()
        .iter()
        .all(|r| r.domain == RecordDomain::Mesh));
    s.publish(prepared).unwrap();
    assert_eq!(
        s.snapshot().document().slot(&id(6)),
        baseline.document().slot(&id(6))
    );
    assert_eq!(
        s.snapshot().document().mesh(&id(3)).unwrap().skinning,
        baseline.document().mesh(&id(3)).unwrap().skinning
    );
    s.undo(s.version()).unwrap();
    let history = s.history_state();
    let version = s.version();
    let position = Vec2::new(0.5, 0.);
    let movement = VertexContentPatch {
        vertex_id: 1,
        position: Some(position),
        uv: None,
    };
    let direct =
        crate::support::prepared(&s, |c| c.set_vertex_positions(&id(3), &[(1, position); 2]));
    assert_eq!(direct.unwrap_err().code, "DUPLICATE_VERTEX");
    let cancel = zipzi_sdk::ConversionControl::with_progress(|n| n < 3);
    for (updates, limits, control, code) in [
        (
            vec![movement.clone(); 2],
            Default::default(),
            Default::default(),
            "DUPLICATE_SELECTION",
        ),
        (
            vec![movement.clone()],
            zipzi_sdk::ConversionLimits {
                max_workspace_bytes: work_limit,
                ..Default::default()
            },
            Default::default(),
            "AUTHORING_MEMORY_LIMIT",
        ),
        (
            vec![movement.clone()],
            Default::default(),
            cancel.clone(),
            "AUTHORING_CANCELLED",
        ),
    ] {
        let result = crate::support::prepared(&s, |c| {
            c.edit_scene_content(base_vertices(updates), limits, &control)
        });
        assert_eq!(result.unwrap_err().code, code);
        assert_eq!(s.snapshot().content_id(), baseline.content_id());
        assert_eq!(s.version(), version);
        assert_eq!(s.history_state(), history);
    }
    assert_eq!(cancel.checkpoints(), 3);

    let mut singular = skinned_sequence(0., false);
    super::rename(&mut singular, "Redo");
    singular.undo(singular.version()).unwrap();
    let baseline = singular.snapshot().content_id();
    let history = singular.history_state();
    for scene in [false, true] {
        let result = crate::support::prepared(&singular, |c| {
            if scene {
                c.edit_scene_content(
                    base_vertices(vec![movement.clone()]),
                    Default::default(),
                    &Default::default(),
                )?;
            } else {
                c.set_vertex_positions(&id(3), &[(1, position)])?;
            }
            Ok(())
        });
        assert_eq!(result.unwrap_err().code, "SINGULAR_BIND_BASIS");
        assert_eq!(singular.snapshot().content_id(), baseline);
        assert_eq!(singular.history_state(), history);
    }
}

#[test]
fn mesh_deform_keys_follow_vertex_ids_and_compose_before_the_parent() {
    let mut session = session();
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let mut mesh = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    for point in &mut mesh.base_positions {
        point.x += 10.;
    }
    let write = |vertex_id, time, offset, key| MotionCurveEdit::WriteMeshDeformKey {
        mesh: id(3),
        vertex_id,
        time,
        offset,
        track_id: id(20),
        key_id: id(key),
    };
    edit(&mut session, |commands| {
        commands.replace_mesh(mesh.clone())?;
        commands.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Deform".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        for key in [
            write(1, 0.5, Vec2::new(2., 0.), 21),
            write(1, 1., Vec2::new(6., 0.), 22),
            write(2, 0.5, Vec2::new(0., 1.), 23),
        ] {
            commands.edit_motion_curve(&id(10), key)?;
        }
        Ok(())
    });
    // Rewriting several points at an existing time must preserve the key's ID and
    // untouched coordinates, including when callers propose different new IDs.
    let before_batch = session
        .snapshot()
        .document()
        .motion(&id(10))
        .unwrap()
        .clone();
    edit(&mut session, |commands| {
        commands.edit_motion_curves(
            &id(10),
            vec![
                write(1, 0.5, Vec2::new(2., 0.), 24),
                write(2, 0.5, Vec2::new(0., 1.), 25),
            ],
        )
    });
    assert_eq!(
        session.snapshot().document().motion(&id(10)),
        Some(&before_batch)
    );
    let first = session.snapshot().document().clone();
    assert!(first.rig().is_none() && first.parameter_order().is_empty());
    let error = zipzi_project::export_motion3(&first, &id(10)).unwrap_err();
    assert_eq!(error.code, "SKELETAL_MOTION_NOT_REPRESENTABLE");
    assert_eq!(error.path, format!("motion/{}/track/{}", id(10), id(20)));
    assert!(error
        .message
        .contains(&format!("deform track {} on {}", id(20), id(3))));
    let track = &first
        .motion(&id(10))
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&id(3)];
    assert_eq!(track.id, id(20));
    assert_eq!(track.keys.len(), 2);
    assert_eq!(track.keys[0].id, id(21));
    let mut editing = MotionEditingPreview::new(&first);
    let mut playback = MotionPreview::new(&first);
    playback.schedule_motion(&id(10), 0.5).unwrap();
    for (time, expected) in [(0.25, 10.), (0.5, 12.), (0.75, 14.), (1., 16.), (0.25, 10.)] {
        editing.sample(Some(&id(10)), time).unwrap();
        playback.seek(0.5 + time).unwrap();
        let frame = editing.evaluate_drawables().unwrap();
        assert_eq!(vertex(&frame, 0).x, expected);
        assert_eq!(
            vertex(&playback.evaluate_drawables().unwrap(), 0),
            vertex(&frame, 0)
        );
    }

    edit(&mut session, |commands| {
        commands.remesh(
            &mesh.id,
            zipzi_sdk::MeshGeometry {
                vertex_ids: vec![9, 2, 3],
                positions: mesh.base_positions.clone(),
                uvs: mesh.uvs.clone(),
                triangles: vec![[9, 2, 3]],
                meshing: None,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });
    let remapped = session.snapshot().document().clone();
    let track = &remapped
        .motion(&id(10))
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&id(3)];
    assert_eq!(track.keys[0].id, id(21));
    assert_eq!(
        track.keys[0].vertex_offsets.as_ref().unwrap()[1].vertex_id,
        9
    );
    let mut preview = MotionEditingPreview::new(&remapped);
    preview.sample(Some(&id(10)), 0.75).unwrap();
    assert_eq!(vertex(&preview.evaluate_drawables().unwrap(), 0).x, 14.);

    session.undo(session.version()).unwrap();

    let mut invalid = mesh.clone();
    invalid.vertex_ids[0] = 4;
    invalid.triangles = vec![[4, 2, 3]];
    let mut draft = session.begin_draft();
    assert_eq!(
        draft
            .batch(draft.source(), |commands| commands.replace_mesh(invalid))
            .unwrap_err()
            .code,
        "MISSING_DEFORM_VERTEX"
    );
    assert_eq!(
        session.snapshot().document().content_id(),
        first.content_id()
    );

    mesh.vertex_ids.rotate_left(1);
    mesh.base_positions.rotate_left(1);
    mesh.uvs.rotate_left(1);
    mesh.parent_id = zipzi_core::SpaceParentId::transform(id(30));
    edit(&mut session, |commands| {
        crate::support::insert_transform(
            commands,
            Transform {
                id: id(30),
                name: "Parent".into(),
                part_id: Some(id(2).into()),
                data: TransformData::Rotation(RotationTransform {
                    base_angle: 0.,
                    pose: RotationPose {
                        scale: 2.,
                        ..Default::default()
                    },
                }),
                ..Default::default()
            },
        )?;
        commands.replace_mesh(mesh.clone())?;
        commands.create_parameter(Parameter {
            id: id(31),
            name: "Shape".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(id(31), vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| MeshKeyform {
                samples: vec![sample.id.clone()],
                positions: mesh
                    .base_positions
                    .iter()
                    .map(|p| Vec2::new(p.x + 3. * sample.value, p.y))
                    .collect(),
                ..Default::default()
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(32),
            mesh_id: mesh.id.clone(),
            axes: vec![axis],
            keyforms,
        })
    });
    let empty_skin = id(34);
    let last_bone = id(33);
    edit(&mut session, |commands| {
        commands.create_bone(
            id(2).into(),
            zipzi_core::skeleton::Bone {
                id: last_bone.clone(),
                name: "Independent root".into(),
                parent_id: None,
                length: 1.,
                inherit: Default::default(),
                setup: Default::default(),
            },
        )?;
        commands.edit_rig(zipzi_sdk::RigEdit::CreateSkin {
            id: empty_skin.clone(),
            name: "Empty".into(),
        })
    });
    for (owner, blocks_mesh) in [(&last_bone, false), (&id(2), true)] {
        let mut draft = session.begin_draft();
        let result = draft.batch(draft.source(), |commands| {
            let state = commands.read_document()?;
            let mut flags = state.editor_state().clone();
            flags.objects.entry(owner.clone()).or_default().locked = true;
            let mut mesh = state.mesh(&id(3)).unwrap().clone();
            mesh.name = "Independent mesh".into();
            commands.replace_editor_state(flags)?;
            commands.replace_mesh(mesh)
        });
        if blocks_mesh {
            assert_eq!(result.unwrap_err().code, "OBJECT_LOCKED");
        } else {
            result.unwrap();
            draft.prepare("Rename the independent mesh").unwrap();
        }
    }
    let prior = session
        .snapshot()
        .document()
        .bone_record(&last_bone)
        .unwrap()
        .clone();
    edit(&mut session, |commands| {
        let state = commands.read_document()?;
        let request = zipzi_core::document::DeletionRequest {
            roots: vec![
                state.deletion_target(zipzi_contract::authoring::ObjectKind::Bone, &last_bone)?
            ],
            ..Default::default()
        };
        commands
            .edit_deletion(&request, Default::default(), &Default::default())
            .map(|_| ())
    });
    assert!(session.snapshot().document().bone_order().is_empty());
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().bone_record(&last_bone),
        Some(&prior)
    );
    session.redo(session.version()).unwrap();

    let directory = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(directory.path().join("cache"), resources);
    let path = directory.path().join("mesh-deform.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let loaded = io.load(&path, || true).unwrap();
    let reopened = loaded.document;
    assert!(reopened.bone_order().is_empty());
    assert!(reopened.skin(&empty_skin).unwrap().entries.is_empty());
    let track = &reopened
        .motion(&id(10))
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&id(3)];
    assert_eq!(
        track,
        &first
            .motion(&id(10))
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .deforms[&id(3)]
    );
    let clip = SkeletalClip::bind_motion(&reopened, &id(10)).unwrap();
    let mut frame = DrawableFrame::default();
    let mut evaluator = FrameEvaluator::default();
    for (parameter, x) in [(1., 30.), (0., 24.)] {
        clip.evaluate(
            0.5,
            None,
            &[(id(31), parameter)].into(),
            &mut evaluator,
            &mut frame,
        )
        .unwrap();
        assert_eq!(vertex(&frame, 2), Vec2::new(x, 0.));
        assert_eq!(vertex(&frame, 0), Vec2::new(22. + 6. * parameter, 2.));
    }

    edit(&mut session, |commands| {
        commands.edit_motion_curve(
            &id(10),
            MotionCurveEdit::DeleteKeys(
                [21, 22]
                    .into_iter()
                    .map(|key| MotionKeyRef {
                        track_id: id(20),
                        key_id: id(key),
                    })
                    .collect(),
            ),
        )
    });
    assert!(session
        .snapshot()
        .document()
        .motion(&id(10))
        .unwrap()
        .skeletal
        .is_none());
}

#[test]
fn weighted_mesh_composes_bind_offsets_and_parameter_shapes_without_an_attachment() {
    use zipzi_core::skeleton::{
        Bone, BoneChannel, BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };

    let mut session = session();
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let mesh = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    let binding = MeshSkinning {
        vertices: mesh
            .vertex_ids
            .iter()
            .zip(&mesh.base_positions)
            .map(|(&vertex_id, &local)| MeshSkinVertex {
                vertex_id,
                influences: [(82, 5), (24, 6)]
                    .into_iter()
                    .map(|(influence_id, bone)| MeshSkinInfluence {
                        id: influence_id,
                        bind: BoneInfluence {
                            bone_id: id(bone),
                            local,
                            weight: 0.5,
                        },
                    })
                    .collect(),
            })
            .collect(),
    };
    let write = |influence_id, time, x, key| MotionCurveEdit::WriteMeshInfluenceDeformKey {
        mesh: mesh.id.clone(),
        vertex_id: 1,
        influence_id,
        track_id: id(20),
        key_id: id(key),
        time,
        offset: Vec2::new(x, 0.),
    };
    edit(&mut session, |commands| {
        for n in [5, 6] {
            commands.create_bone(
                id(2).into(),
                Bone {
                    id: id(n),
                    name: format!("Bone {n}"),
                    parent_id: (n != 5).then(|| id(5)),
                    length: 1.,
                    inherit: Default::default(),
                    setup: Default::default(),
                },
            )?;
        }
        commands.set_mesh_skinning(&mesh.id, Some(binding.clone()))?;
        commands.create_parameter(Parameter {
            id: id(31),
            name: "Shape".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(id(31), vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| {
                let mut positions = mesh.base_positions.clone();
                positions[0].x += 3. * sample.value;
                MeshKeyform {
                    samples: vec![sample.id.clone()],
                    positions,
                    ..Default::default()
                }
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(32),
            mesh_id: mesh.id.clone(),
            axes: vec![axis],
            keyforms,
        })?;
        commands.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Weighted deform".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        commands.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteBoneKey {
                bone: id(6),
                channel: BoneChannel::Rotation,
                track_id: id(12),
                key_id: id(13),
                time: 0.,
                value: Some(90.),
            },
        )?;
        for intent in [
            write(82, 0.5, 1., 21),
            write(24, 0.5, 1., 22),
            write(82, 1., 3., 23),
            write(24, 1., 3., 24),
            write(82, 0.75, 4., 25),
        ] {
            commands.edit_motion_curve(&id(10), intent)?;
        }
        Ok(())
    });
    let document = session.snapshot().document().clone();
    assert!(document.rig().unwrap().members().next().is_none());
    let track = &document
        .motion(&id(10))
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&mesh.id];
    assert_eq!(
        track
            .keys
            .iter()
            .map(|key| key.id.as_str())
            .collect::<Vec<_>>(),
        [id(21), id(25), id(23)]
    );
    let inserted = track.keys[1].influence_offsets.as_ref().unwrap();
    assert_eq!((inserted[0].influence_id, inserted[0].offset.x), (24, 2.));
    assert_eq!((inserted[1].influence_id, inserted[1].offset.x), (82, 4.));

    let assert_positions = |document: &zipzi_core::state::DocumentState| {
        let clip = SkeletalClip::bind_motion(document, &id(10)).unwrap();
        let index = document
            .mesh(&mesh.id)
            .unwrap()
            .vertex_ids
            .iter()
            .position(|&id| id == 1)
            .unwrap();
        let mut evaluator = FrameEvaluator::default();
        let mut frame = DrawableFrame::default();
        for (time, shape, x, y) in [
            (0.25, 1., 1.5, 1.5),
            (0.5, 1., 2., 2.),
            (0.5, 0., 0.5, 0.5),
            (0.75, 0., 2., 1.),
            (0.25, 0., 0., 0.),
        ] {
            clip.evaluate(
                time,
                None,
                &[(id(31), shape)].into(),
                &mut evaluator,
                &mut frame,
            )
            .unwrap();
            let p = vertex(&frame, index);
            assert!(
                (p.x - x).abs() < 1e-5 && (p.y - y).abs() < 1e-5,
                "{time}: {p:?}"
            );
        }
    };
    assert_positions(&document);

    let mut draft = session.begin_draft();
    assert_eq!(
        draft
            .batch(draft.source(), |commands| commands
                .set_mesh_skinning(&mesh.id, None))
            .unwrap_err()
            .code,
        "INVALID_SKELETAL_CLIP"
    );
    assert_eq!(
        session.snapshot().document().content_id(),
        document.content_id()
    );

    let mut reordered = document.mesh(&mesh.id).unwrap().clone();
    reordered.vertex_ids.rotate_left(1);
    reordered.base_positions.rotate_left(1);
    reordered.uvs.rotate_left(1);
    let skin = std::sync::Arc::make_mut(reordered.skinning.as_mut().unwrap());
    skin.vertices[0].influences.reverse();
    let mut keyforms = document.binding_for_mesh(&mesh.id).unwrap().clone();
    for shape in &mut keyforms.keyforms {
        shape.positions.rotate_left(1);
    }
    edit(&mut session, |commands| {
        commands.replace_mesh(reordered.clone())?;
        commands.replace_binding(keyforms)
    });
    assert_positions(session.snapshot().document());

    let directory = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(directory.path().join("cache"), resources);
    let path = directory.path().join("weighted.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let reopened = io.load(&path, || true).unwrap().document;
    assert_eq!(reopened.mesh(&mesh.id), Some(&reordered));
    assert_eq!(reopened.motion(&id(10)), document.motion(&id(10)));
    assert_positions(&reopened);

    use zipzi_sdk::{RigEdit, SkinMappingTarget};
    edit(&mut session, |commands| {
        commands.edit_rig(RigEdit::CreateSlot {
            id: id(40),
            bone: id(6),
            name: "Slot".into(),
            placeholder: id(41),
        })?;
        commands.edit_rig(RigEdit::CreateSkin {
            id: id(42),
            name: "Default".into(),
        })?;
        commands.edit_rig(RigEdit::SetSkinMapping {
            skin: id(42),
            slot: id(40),
            placeholder: id(41),
            target: Some(SkinMappingTarget::Mesh(mesh.id.clone())),
        })
    });
    let attached = session.snapshot().document();
    assert_eq!(attached.mesh(&mesh.id), Some(&reordered));
    assert_eq!(attached.slot_for_mesh(&mesh.id).unwrap().id, id(40));
    assert_positions(attached);
    edit(&mut session, |commands| {
        commands.edit_rig(RigEdit::SetSlotPlaceholder {
            slot: id(40),
            placeholder: None,
        })
    });
    let hidden = session.snapshot().document();
    let mut frame = DrawableFrame::default();
    let status = FrameEvaluator::default().evaluate(hidden, &Default::default(), &mut frame);
    assert!(status.is_ok());
    assert_eq!(frame.drawables.len(), 1);
    assert!(!frame.drawables[0].enabled && frame.drawables[0].indices.is_empty());

    let attachment = mesh.id.clone();
    let remove = || RigEdit::RemoveMeshFromSlot {
        mesh: attachment.clone(),
    };
    let mut draft = session.begin_draft();
    assert_eq!(
        draft
            .batch(draft.source(), |c| c.edit_rig(remove()))
            .unwrap_err()
            .code,
        "MESH_ATTACHMENT_IN_USE"
    );
    edit(&mut session, |c| {
        c.edit_rig(RigEdit::SetSkinMapping {
            skin: id(42),
            slot: id(40),
            placeholder: id(41),
            target: None,
        })?;
        c.edit_rig(remove())?;
        c.edit_rig(RigEdit::RemoveSlot { slot: id(40) })
    });
    let released = session.snapshot().document();
    assert!(released.slot_member(&attachment).is_none());
    assert_eq!(released.mesh(&mesh.id), Some(&reordered));
    assert_positions(released);

    edit(&mut session, |commands| {
        commands.edit_motion_curve(
            &id(10),
            MotionCurveEdit::DeleteKeys(
                [21, 25, 23]
                    .into_iter()
                    .map(|key| MotionKeyRef {
                        track_id: id(20),
                        key_id: id(key),
                    })
                    .collect(),
            ),
        )?;
        commands.set_mesh_skinning(&mesh.id, None)
    });
    assert!(session
        .snapshot()
        .document()
        .mesh(&mesh.id)
        .unwrap()
        .skinning
        .is_none());
}

#[test]
fn manual_topology_interpolates_weighted_mesh_keys_and_replays_after_undo() {
    use std::collections::HashMap;
    use zipzi_core::document::{NewMeshVertex, SceneContentEdit, VertexDeletePolicy, VertexSeed};
    use zipzi_sdk::{ManualMeshOperation, ManualVertexTarget, Version};

    let mut session = session();
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let source = serde_json::json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"},{"name":"child","parent":"root"}],
        "slots":[{"name":"sprite","bone":"root","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"sprite":{"tile":{
            "type":"mesh", "uvs":[0,0,1,0,0,1], "triangles":[0,1,2],
            "vertices":[2,0,0,0,0.5,1,0,0,0.5,1,1,1,0,1,1,0,0,1,1]
        }}}}],
        "animations":{"move":{
            "bones":{"child":{"rotate":[{"value":90}]}},
            "attachments":{"default":{"sprite":{"tile":{"deform":[
                {"vertices":[1,0,3,0]},{"time":1,"vertices":[2,0,5,0]}
            ]}}}}
        }}
    });
    edit(&mut session, |commands| {
        commands.import_spine_fk(
            id(2).into(),
            &source.to_string(),
            "p.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
            &HashMap::from([("p.png".into(), id(4))]),
        )?;
        Ok(())
    });
    let document = session.snapshot().document();
    let attachment = document
        .rig()
        .unwrap()
        .members()
        .next()
        .unwrap()
        .target_id()
        .to_owned();
    let mesh = document
        .rig()
        .unwrap()
        .members()
        .next()
        .unwrap()
        .mesh_id()
        .unwrap()
        .to_owned();
    let clip = document.motion_order()[0].clone();
    let first = document.mesh(&mesh).unwrap().vertex_ids[0];
    edit(&mut session, |commands| {
        commands.edit_motion_curve(
            &clip,
            MotionCurveEdit::WriteMeshInfluenceDeformKey {
                mesh: mesh.clone(),
                vertex_id: first,
                influence_id: 1,
                track_id: id(50),
                key_id: id(51),
                time: 0.5,
                offset: Vec2::new(4., 0.),
            },
        )
    });
    let baseline = session.snapshot().document().clone();
    let old_geometry = baseline.mesh(&mesh).unwrap();
    let old_motion = baseline.motion(&clip).unwrap();
    let frame = |doc: &zipzi_core::state::DocumentState, time| {
        let mut frame = DrawableFrame::default();
        SkeletalClip::bind_motion(doc, &clip)
            .unwrap()
            .evaluate(
                time,
                None,
                &Default::default(),
                &mut FrameEvaluator::default(),
                &mut frame,
            )
            .unwrap();
        frame
            .drawables
            .into_iter()
            .find(|drawable| drawable.id == mesh)
            .unwrap()
    };
    let uv = Vec2::new(
        old_geometry.uvs.iter().map(|v| v.x).sum::<f32>() / 3.,
        old_geometry.uvs.iter().map(|v| v.y).sum::<f32>() / 3.,
    );
    let inserted = 9001;
    let mut draft = session.begin_draft();
    let failed = draft
        .batch(draft.source(), |commands| {
            commands.edit_scene_content(
                SceneContentEdit::InsertMeshVertices {
                    mesh_id: mesh.clone(),
                    before: None,
                    vertices: vec![NewMeshVertex {
                        vertex_id: inserted,
                        uv,
                        position: Vec2::new(1., 1.),
                        seed: VertexSeed::Base,
                    }],
                },
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap_err();
    assert_eq!(failed.code, "SKINNING_SOURCE_REQUIRED");
    assert_eq!(
        session.snapshot().document().content_id(),
        baseline.content_id()
    );

    edit(&mut session, |commands| {
        commands.edit_manual_mesh(
            &mesh,
            ManualMeshOperation::InsertVertex { id: inserted, uv },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });
    let edited = session.snapshot().document().clone();
    let updated = edited.mesh(&mesh).unwrap();
    let slot = updated
        .vertex_ids
        .iter()
        .position(|&id| id == inserted)
        .unwrap();
    let skin = updated.skinning.as_ref().unwrap().vertex(inserted).unwrap();
    assert_eq!(skin.influences.len(), 4);
    assert!((skin.influences.iter().map(|i| i.bind.weight).sum::<f32>() - 1.).abs() < 1e-6);
    let channels = &edited
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    let old_channels = &old_motion.skeletal.as_ref().unwrap().channels;
    assert_eq!(mesh, attachment);
    for (new, old) in [
        (&channels.deforms[&mesh], &old_channels.deforms[&mesh]),
        (
            &channels.source_deforms[&mesh],
            &old_channels.source_deforms[&mesh],
        ),
    ] {
        assert_eq!(new.id, old.id);
        for (new, old) in new.keys.iter().zip(&old.keys) {
            assert_eq!(
                (&new.id, new.time, &new.interpolation),
                (&old.id, old.time, &old.interpolation)
            );
        }
    }
    for time in [0., 0.5, 0.75, 1.] {
        let previous = frame(&baseline, time);
        let current = frame(&edited, time);
        let expected = Vec2::new(
            previous.positions.iter().map(|v| v.x).sum::<f32>() / 3.,
            previous.positions.iter().map(|v| v.y).sum::<f32>() / 3.,
        );
        let actual = current.positions[slot];
        assert!(
            (actual.x - expected.x).hypot(actual.y - expected.y) < 1e-5,
            "{time}: {actual:?}, {expected:?}"
        );
        for (i, vertex) in old_geometry.vertex_ids.iter().enumerate() {
            let current_slot = updated.vertex_ids.iter().position(|v| v == vertex).unwrap();
            assert_eq!(current.positions[current_slot], previous.positions[i]);
        }
    }
    let version: Version = session.version();
    session.undo(version).unwrap();
    assert_eq!(
        session.snapshot().document().motion(&clip),
        Some(old_motion)
    );
    assert_eq!(
        session.snapshot().document().mesh(&mesh),
        Some(old_geometry)
    );
    session.redo(session.version()).unwrap();
    assert_eq!(session.snapshot().document().mesh(&mesh), Some(updated));

    let temp = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(temp.path().join("cache"), resources);
    let path = temp.path().join("topology.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let reopened = io.load(&path, || true).unwrap().document;
    assert_eq!(reopened.mesh(&mesh), Some(updated));
    assert_eq!(reopened.motion(&clip), edited.motion(&clip));
    assert_eq!(
        frame(&reopened, 0.75).positions,
        frame(&edited, 0.75).positions
    );

    // Moving a retained vertex resamples both packed Spine deform and native
    // influence keys without moving any of its neighbors.
    let weights = [0.75, 0.125, 0.125];
    let sample = |values: &[Vec2]| {
        Vec2::new(
            values.iter().zip(weights).map(|(p, w)| p.x * w).sum(),
            values.iter().zip(weights).map(|(p, w)| p.y * w).sum(),
        )
    };
    edit(&mut session, |commands| {
        commands.edit_manual_mesh(
            &mesh,
            ManualMeshOperation::MoveVertices {
                targets: vec![ManualVertexTarget {
                    id: first,
                    uv: sample(&old_geometry.uvs),
                }],
                motion_from: None,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });
    let moved = session.snapshot().document();
    assert_eq!(moved.mesh(&mesh).unwrap().vertex_ids, updated.vertex_ids);
    for time in [0., 0.5, 0.75, 1.] {
        let previous = frame(&edited, time);
        let actual = frame(moved, time);
        let expected = sample(&frame(&baseline, time).positions);
        let position = actual.positions[0];
        assert!((position.x - expected.x).hypot(position.y - expected.y) < 1e-5);
        assert_eq!(actual.positions[1..], previous.positions[1..]);
    }
    session.undo(session.version()).unwrap();
    assert_eq!(session.snapshot().document().mesh(&mesh), Some(updated));

    let mut draft = session.begin_draft();
    let failure = draft
        .batch(draft.source(), |commands| {
            commands.edit_manual_mesh(
                &mesh,
                ManualMeshOperation::DeleteVertices {
                    ids: vec![inserted],
                },
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap_err();
    assert_eq!(failure.code, "VERTEX_REFERENCED");
    assert_eq!(
        session.snapshot().document().motion(&clip),
        edited.motion(&clip)
    );
    session.undo(session.version()).unwrap();
    edit(&mut session, |commands| {
        commands.edit_scene_content(
            SceneContentEdit::DeleteMeshVertices {
                mesh_id: mesh.clone(),
                vertices: vec![first],
                policy: VertexDeletePolicy::RemoveDependentContent,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });
    let deleted = session.snapshot().document();
    assert!(deleted
        .mesh(&mesh)
        .unwrap()
        .skinning
        .as_ref()
        .unwrap()
        .vertex(first)
        .is_none());
    let channels = &deleted
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    assert_eq!(channels.deforms[&mesh].keys[0].id, id(51));
    assert!(channels.deforms[&mesh].keys[0]
        .influence_offsets
        .as_ref()
        .unwrap()
        .iter()
        .all(|offset| offset.vertex_id != first));
    let current = frame(deleted, 0.75);
    assert_eq!(current.positions, frame(&baseline, 0.75).positions[1..]);
}
