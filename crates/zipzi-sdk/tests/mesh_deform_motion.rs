use super::{id, image, session};
use zipzi_animation::{skeletal::SkeletalClip, MotionEditingPreview, MotionPreview};
use zipzi_core::document::{
    MotionContainer, MotionEdit, SceneContentEdit, ShapeTarget, VertexContentPatch,
};
use zipzi_core::state::RecordDomain;
use zipzi_core::{
    BindingAxis, BindingAxisEditing, DrawableFrame, FrameEvaluator, MeshBinding, Parameter,
    Transform, Vec2,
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

#[test]
fn chain_weights_transfer_in_model_space_and_extend_bound_geometry() {
    chain_transfer(false);
}

#[test]
fn cross_part_chain_weights_transfer_paint_and_prune() {
    chain_transfer(true);
}

fn chain_transfer(cross_part: bool) {
    use zipzi_contract::kernel_commands::{MeshBindTarget, MeshBindingEdit};
    use zipzi_core::skeleton::{weights::bone_weight, Bone, BoneLocal};

    let mut session = session();
    let mut overlay = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    overlay.id = id(40);
    overlay.runtime_id = "overlay".into();
    overlay.base_positions = vec![Vec2::new(0., 0.), Vec2::new(0.5, 0.), Vec2::new(0., 0.5)];
    edit(&mut session, |c| {
        if cross_part {
            for n in [41, 42] {
                c.create_part(zipzi_core::Part {
                    id: id(n),
                    runtime_id: id(n),
                    ..Default::default()
                })?;
            }
            overlay.part_id = id(41);
        }
        for (bone, parent, x) in [(id(5), None, 0.), (id(6), Some(id(5)), 0.5)] {
            c.create_bone(
                Some(
                    id(if cross_part && parent.is_some() {
                        42
                    } else {
                        2
                    })
                    .into(),
                ),
                Bone {
                    id: bone,
                    name: "Chain".into(),
                    parent_id: (Option::<String>::from(parent))
                        .map(zipzi_core::SpaceParentId::Bone),
                    length: 0.5,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: BoneLocal {
                        x,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
        }
        c.create_mesh(overlay)?;
        c.bind_meshes(
            vec![id(3)],
            MeshBindTarget::WeightedChain {
                bones: vec![id(5), id(6)],
                sigma: 0.15,
                root_anchor_radius: 0.25,
            },
            Default::default(),
            Default::default(),
            &Default::default(),
        )?;
        c.edit_mesh_binding(
            &id(40),
            MeshBindingEdit::TransferWeights {
                source_mesh: id(3),
                vertices: None,
            },
            &Default::default(),
            Default::default(),
            &Default::default(),
        )
    });
    let doc = session.snapshot().document();
    let weights = |mesh| doc.mesh(&id(mesh)).unwrap().skinning.as_ref().unwrap();
    assert_eq!(bone_weight(&weights(3).vertices[0], &id(5)), 1.);
    let tip = bone_weight(&weights(3).vertices[1], &id(6));
    let outside_edge = (tip + bone_weight(&weights(3).vertices[2], &id(6))) * 0.5;
    assert!(tip > 0.9);
    assert!((bone_weight(&weights(40).vertices[1], &id(6)) - tip * 0.5).abs() < 1e-6);

    // Rotate the child at its joint. The overlay's edge midpoint should follow the
    // deformed source edge even though the source has no vertex at that point.
    let rig = doc.prepared_rig().unwrap().unwrap();
    let mut worlds = rig.setup_worlds().to_vec();
    worlds[1].x_axis = [0., 1.];
    worlds[1].y_axis = [-1., 0.];
    let posed: Vec<_> = doc
        .mesh_order()
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let mesh = doc.mesh(id).unwrap();
            let mut points = mesh.base_positions.clone();
            rig.evaluate_mesh_geometry(index, mesh, &worlds, &mut points, None)
                .unwrap();
            points
        })
        .collect();
    let midpoint = Vec2::new(
        (posed[0][0].x + posed[0][1].x) * 0.5,
        (posed[0][0].y + posed[0][1].y) * 0.5,
    );
    assert!((posed[1][1].x - midpoint.x).abs() < 1e-6);
    assert!((posed[1][1].y - midpoint.y).abs() < 1e-6);

    let geometry = add_fourth_corner(doc.mesh(&id(3)).unwrap());
    let error = crate::support::prepared(&session, |c| {
        c.remesh(
            &id(3),
            geometry.clone(),
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap_err();
    assert_eq!(error.code, "OUTSIDE_TRANSFER_DOMAIN");
    edit(&mut session, |c| {
        c.remesh_with_outline(
            &id(3),
            geometry,
            true,
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });
    let doc = session.snapshot().document();
    let mesh = doc.mesh(&id(3)).unwrap();
    let extended = &mesh.skinning.as_ref().unwrap().vertices[3];
    assert!((bone_weight(extended, &id(6)) - outside_edge).abs() < 1e-6);
    let (points, _) =
        zipzi_core::evaluation::mesh_binding_pose(doc, &id(3), &Default::default()).unwrap();
    assert_eq!(points[3], Vec2::new(1., 1.));

    // The overlay's root vertex had zero child weight at transfer. Painting the
    // child with both bones at rest must leave this vertex at its bind position.
    let (before, _) =
        zipzi_core::evaluation::mesh_binding_pose(doc, &id(40), &Default::default()).unwrap();
    edit(&mut session, |c| {
        c.adjust_mesh_weights(&id(40), &id(6), &[(1, 0.5)])
    });
    let doc = session.snapshot().document();
    let painted = doc.mesh(&id(40)).unwrap().skinning.as_ref().unwrap();
    assert_eq!(bone_weight(&painted.vertices[0], &id(6)), 0.5);
    let (after, _) =
        zipzi_core::evaluation::mesh_binding_pose(doc, &id(40), &Default::default()).unwrap();
    assert_eq!(after, before);
    if cross_part {
        edit(&mut session, |c| {
            c.edit_mesh_binding(
                &id(40),
                MeshBindingEdit::Prune {
                    vertices: Some(vec![1]),
                    max_influences: Some(1),
                    threshold: 0.,
                    restrict_to_bones: Some(vec![id(6)]),
                },
                &Default::default(),
                Default::default(),
                &Default::default(),
            )
        });
        let doc = session.snapshot().document();
        let remote = doc.mesh(&id(40)).unwrap();
        assert_eq!(remote.part_id, id(41));
        assert_eq!(doc.bone_record(&id(6)).unwrap().part(), id(42));
        assert_eq!(
            bone_weight(&remote.skinning.as_ref().unwrap().vertices[0], &id(6)),
            1.
        );
        let err = crate::support::prepared(&session, |c| {
            c.adjust_mesh_weights(&id(40), &id(999), &[(1, 0.5)])
        })
        .unwrap_err();
        assert_eq!(err.code, "INVALID_BIND_BONE");
    }
}

#[test]
fn transfer_weights_uses_parameter_defaults_for_both_meshes() {
    use zipzi_contract::kernel_commands::{MeshBindTarget, MeshBindingEdit};
    use zipzi_core::{evaluation::mesh_binding_pose, skeleton::Bone};

    let mut session = session();
    let source = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    let mut overlay = source.clone();
    overlay.id = id(40);
    overlay.runtime_id = "overlay".into();
    for p in &mut overlay.base_positions {
        p.x += 1.5;
    }
    edit(&mut session, |c| {
        c.create_bone(
            Some(id(2).into()),
            Bone {
                id: id(5),
                name: "Root".into(),
                parent_id: None,
                length: 1.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: Default::default(),
                ..Default::default()
            },
        )?;
        c.bind_meshes(
            vec![id(3)],
            MeshBindTarget::Weighted { bones: vec![id(5)] },
            Default::default(),
            Default::default(),
            &Default::default(),
        )?;
        c.create_mesh(overlay.clone())?;
        for (parameter, binding, mesh, displacement) in
            [(31, 32, &source, 2.), (41, 42, &overlay, 0.5)]
        {
            c.create_parameter(Parameter {
                id: id(parameter),
                name: mesh.runtime_id.clone(),
                maximum: 1.,
                default_value: 1.,
                ..Default::default()
            })?;
            let axis = BindingAxis::new(id(parameter), vec![0., 1.]);
            let keyforms = axis
                .samples
                .iter()
                .map(|sample| {
                    (
                        mesh.base_positions
                            .iter()
                            .map(|p| Vec2::new(p.x + displacement * sample.value, p.y))
                            .collect(),
                        Default::default(),
                        None,
                    )
                })
                .collect();
            c.create_binding(MeshBinding {
                id: id(binding),
                mesh_id: mesh.id.clone(),
                axes: vec![axis],
                columns: keyforms,
            })?;
        }
        Ok(())
    });
    for pose in [Default::default(), [(id(41), 1.)].into_iter().collect()] {
        edit(&mut session, |c| {
            c.edit_mesh_binding(
                &id(40),
                MeshBindingEdit::TransferWeights {
                    source_mesh: id(3),
                    vertices: None,
                },
                &pose,
                Default::default(),
                &Default::default(),
            )
        });
        let doc = session.snapshot().document();
        let (base, _) = mesh_binding_pose(doc, &id(3), &pose).unwrap();
        assert_eq!(base[0], Vec2::new(2., 0.));
        assert_eq!(mesh_binding_pose(doc, &id(40), &pose).unwrap().0, base);
    }
}

fn add_fourth_corner(original: &zipzi_core::Mesh) -> zipzi_sdk::MeshGeometry {
    let mut geometry = zipzi_sdk::MeshGeometry {
        vertex_ids: original.vertex_ids.clone(),
        positions: original.base_positions.clone(),
        uvs: original.uvs.clone(),
        triangles: original.triangles.clone(),
        meshing: None,
    };
    geometry.vertex_ids.push(4);
    geometry.positions.push(Vec2::new(1., 1.));
    geometry.uvs.push(Vec2::new(1., 1.));
    geometry.triangles.push([2, 4, 3]);
    geometry
}

#[test]
fn slot_mapping_can_enable_a_hidden_mesh() {
    use zipzi_core::skeleton::{Bone, BoneLocal};
    use zipzi_sdk::{RigEdit, SkinMappingTarget};

    let mut session = session();
    let mut hidden = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    hidden.enabled = false;
    let mapping = |enable_mesh| RigEdit::SetSkinMapping {
        skin: id(8),
        slot: id(6),
        placeholder: id(7),
        target: Some(SkinMappingTarget::Mesh(id(3))),
        enable_mesh,
    };
    edit(&mut session, |c| {
        c.replace_mesh(hidden)?;
        c.create_bone(
            Some(id(2).into()),
            Bone {
                id: id(5),
                name: "Root".into(),
                parent_id: None,
                length: 1.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: BoneLocal::default(),
                ..Default::default()
            },
        )?;
        c.edit_rig(RigEdit::single_slot(id(6), id(5), "Face".into(), id(7)))?;
        c.edit_rig(RigEdit::CreateSkin {
            id: id(8),
            name: "Default".into(),
        })?;
        c.edit_rig(mapping(false))
    });
    assert!(!session.snapshot().document().mesh(&id(3)).unwrap().enabled);
    edit(&mut session, |c| c.edit_rig(mapping(true)));
    assert!(session.snapshot().document().mesh(&id(3)).unwrap().enabled);
    session.undo(session.version()).unwrap();
    assert!(!session.snapshot().document().mesh(&id(3)).unwrap().enabled);
}

fn mesh_sequence(scale_x: f32, reversed: bool, weighted: bool) -> AuthoringSession {
    use zipzi_core::skeleton::{
        AttachmentSequence, Bone, BoneInfluence, BoneLocal, MeshSkinInfluence, MeshSkinVertex,
        MeshSkinning, Placeholder, SequenceFrame, Skin, SkinEntry, Slot,
    };

    let mut session = session();
    image(&mut session, &ResourceStore::default(), [255; 4]);
    let snapshot = session.snapshot();
    let mut b = snapshot.document().builder();
    b.create_bone(
        Some(id(2).into()),
        Bone {
            id: id(5),
            name: "Bind".into(),
            parent_id: None,
            length: 1.,
            surface_anchor: None,
            motion_space: None,
            inherit: Default::default(),
            setup: BoneLocal {
                scale_x,
                ..Default::default()
            },
            ..Default::default()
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
            reference: None,
            vertices: vertices.into(),
        }
        .into(),
    );
    if !weighted {
        mesh.skinning = None;
        mesh.parent_id = Some(zipzi_core::SpaceParentId::Bone(id(5)));
    }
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
    let mut imported = b.mesh(&mesh.id).unwrap().clone();
    imported.sequence = Some(AttachmentSequence {
        setup: 0,
        frames: [Some(mesh.base_positions.clone()), None]
            .into_iter()
            .map(|positions| SequenceFrame {
                asset: id(4),
                uvs: if positions.is_some() {
                    mesh.uvs
                        .iter()
                        .map(|uv| Vec2::new(uv.x * 0.5, uv.y * 0.5))
                        .collect()
                } else {
                    mesh.uvs.clone()
                },
                positions,
            })
            .collect(),
    });
    b.replace_mesh(imported).unwrap();
    AuthoringSession::new(
        zipzi_sdk::Snapshot::new(b.freeze().unwrap().state, snapshot.resources().clone()).unwrap(),
    )
}

#[test]
fn extending_a_sequence_extrapolates_each_frames_uvs_and_positions() {
    for weighted in [false, true] {
        let mut session = mesh_sequence(1., false, weighted);
        let mesh_id = id(3);
        let geometry = add_fourth_corner(session.snapshot().document().mesh(&mesh_id).unwrap());
        edit(&mut session, |c| {
            c.remesh_with_outline(
                &mesh_id,
                geometry,
                true,
                Default::default(),
                &Default::default(),
            )?;
            Ok(())
        });
        let doc = session.snapshot().document();
        let sequence = doc.mesh_sequence(&mesh_id).unwrap();
        assert_eq!(sequence.frames[0].uvs[3], Vec2::new(0.5, 0.5));
        assert_eq!(
            sequence.frames[0].positions.as_ref().unwrap()[3],
            Vec2::new(1., 1.)
        );
        assert_eq!(sequence.frames[1].uvs[3], Vec2::new(1., 1.));
        assert!(sequence.frames[1].positions.is_none());
    }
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
        let mut direct = mesh_sequence(scale, reversed, true);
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
                .any(|r| r.domain == RecordDomain::Mesh && r.id == id(3)));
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
        let frames = &mesh.sequence.as_ref().unwrap().frames;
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
    let mut s = mesh_sequence(2., true, true);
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

    let mut singular = mesh_sequence(0., false, true);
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
fn interleaved_mesh_writes_keep_each_tracks_first_ids_and_last_offsets() {
    let mut session = session();
    let mut second = session.snapshot().document().mesh(&id(3)).unwrap().clone();
    second.id = id(40);
    second.runtime_id = "overlay".into();
    let write = |mesh, vertex_id, track, key, x| MotionCurveEdit::WriteMeshDeformKey {
        mesh: id(mesh),
        vertex_id,
        track_id: id(track),
        key_id: id(key),
        time: 0.5,
        offset: Vec2::new(x, 0.),
    };
    edit(&mut session, |commands| {
        commands.create_mesh(second)?;
        commands.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Deform".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        commands.edit_motion_curves(
            &id(10),
            vec![
                write(40, 1, 20, 21, 1.),
                write(3, 2, 30, 31, 2.),
                write(40, 2, 22, 23, 3.),
                write(3, 1, 32, 33, 4.),
                write(40, 1, 24, 25, 5.),
            ],
        )
    });
    let snapshot = session.snapshot();
    let doc = snapshot.document();
    let clip = doc.motion(&id(10)).unwrap();
    let tracks = &clip.skeletal.as_ref().unwrap().channels.deforms;
    assert_eq!(tracks.len(), 2);
    for (mesh, track, key, xs) in [(40, 20, 21, [5., 3.]), (3, 30, 31, [4., 2.])] {
        let mesh = id(mesh);
        let channel = &tracks[&mesh];
        assert_eq!(channel.id, id(track));
        assert_eq!(channel.keys.len(), 1);
        assert_eq!(channel.keys[0].id, id(key));
        let pose = zipzi_animation::MeshDeformPose::sample(doc, clip, &mesh, 0.5).unwrap();
        for (vertex, x) in [1, 2].into_iter().zip(xs) {
            let sample = pose.get(vertex, None).unwrap();
            assert_eq!(sample.offset, Vec2::new(x, 0.));
            assert_eq!(
                *sample,
                zipzi_animation::sample_mesh_deform(doc, clip, &mesh, vertex, None, 0.5).unwrap()
            );
        }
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
    mesh.parent_id = zipzi_core::SpaceParentId::warp(id(30));
    edit(&mut session, |commands| {
        let mut warp = zipzi_core::WarpTransform::default();
        for p in &mut warp.points {
            p.x *= 2.;
            p.y *= 2.;
        }
        crate::support::insert_transform(
            commands,
            Transform {
                id: id(30),
                name: "Parent".into(),
                part_id: Some(id(2).into()),
                warp,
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
            .map(|sample| {
                (
                    mesh.base_positions
                        .iter()
                        .map(|p| Vec2::new(p.x + 3. * sample.value, p.y))
                        .collect(),
                    Default::default(),
                    None,
                )
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(32),
            mesh_id: mesh.id.clone(),
            axes: vec![axis],
            columns: keyforms,
        })
    });
    let empty_skin = id(34);
    let last_bone = id(33);
    edit(&mut session, |commands| {
        commands.create_bone(
            Some(id(2).into()),
            zipzi_core::skeleton::Bone {
                id: last_bone.clone(),
                name: "Independent root".into(),
                parent_id: None,
                length: 1.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: Default::default(),
                ..Default::default()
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
        reference: None,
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
                Some(id(2).into()),
                Bone {
                    id: id(n),
                    name: format!("Bone {n}"),
                    parent_id: ((n != 5).then(|| id(5))).map(zipzi_core::SpaceParentId::Bone),
                    length: 1.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: Default::default(),
                    ..Default::default()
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
                (positions, Default::default(), None)
            })
            .collect();
        commands.create_binding(MeshBinding {
            id: id(32),
            mesh_id: mesh.id.clone(),
            axes: vec![axis],
            columns: keyforms,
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
    let motion = document.motion(&id(10)).unwrap();
    let pose = zipzi_animation::MeshDeformPose::sample(&document, motion, &mesh.id, 0.625).unwrap();
    for influence in [24, 82] {
        let single = zipzi_animation::sample_mesh_deform(
            &document,
            motion,
            &mesh.id,
            1,
            Some(influence),
            0.625,
        )
        .unwrap();
        assert_eq!(pose.get(1, Some(influence)), Some(&single));
        assert_eq!(single.offset.x, if influence == 24 { 1.5 } else { 2.5 });
    }
    assert!(pose.get(1, None).is_none());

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
    for row in keyforms.columns.position_rows_mut() {
        row.rotate_left(1);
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
        commands.edit_rig(RigEdit::single_slot(id(40), id(6), "Slot".into(), id(41)))?;
        commands.edit_rig(RigEdit::CreateSkin {
            id: id(42),
            name: "Default".into(),
        })?;
        commands.edit_rig(RigEdit::SetSkinMapping {
            skin: id(42),
            slot: id(40),
            placeholder: id(41),
            target: Some(SkinMappingTarget::Mesh(mesh.id.clone())),
            enable_mesh: false,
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
            enable_mesh: false,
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
        commands.import_spine(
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
    assert_eq!(skin.influences.len(), 2);
    let unique_bones: std::collections::HashSet<_> = skin
        .influences
        .iter()
        .map(|i| i.bind.bone_id.as_str())
        .collect();
    assert_eq!(unique_bones.len(), skin.influences.len());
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
    let moved_first = moved
        .mesh(&mesh)
        .unwrap()
        .skinning
        .as_ref()
        .unwrap()
        .vertex(first)
        .unwrap();
    assert_eq!(moved_first.influences.len(), 2);
    assert_eq!(
        moved_first
            .influences
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>(),
        old_geometry
            .skinning
            .as_ref()
            .unwrap()
            .vertex(first)
            .unwrap()
            .influences
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>()
    );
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

fn assert_spine_vertices_have_unique_bones(vertices: &[serde_json::Value], vertex_count: usize) {
    let mut cursor = 0usize;
    for vertex in 0..vertex_count {
        let count = vertices[cursor].as_u64().expect("influence count") as usize;
        cursor += 1;
        let mut seen = std::collections::HashSet::with_capacity(count);
        for _ in 0..count {
            let bone = vertices[cursor].as_u64().expect("bone index");
            assert!(
                seen.insert(bone),
                "vertex {vertex} repeats bone index {bone} in {vertices:?}"
            );
            cursor += 4;
        }
    }
    assert_eq!(cursor, vertices.len());
}

#[test]
fn remesh_merges_same_bone_influences_across_repeated_edits_and_exports_clean_spine() {
    use std::collections::{HashMap, HashSet};

    let mut session = session();
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let source = serde_json::json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[
            {"name":"root"},
            {"name":"child","parent":"root","x":10},
            {"name":"zero","parent":"root","y":5}
        ],
        "slots":[{"name":"quad","bone":"root","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"quad":{"tile":{
            "type":"mesh",
            "uvs":[0,0, 1,0, 1,1, 0,1],
            "triangles":[0,1,2, 0,2,3],
            "vertices":[
                3, 0,0,0,0.8, 1,-10,0,0.2, 2,0,-5,0.0,
                3, 0,10,0,0.2, 1,0,0,0.8, 2,10,-5,0.0,
                3, 0,10,10,0.3, 1,0,10,0.7, 2,10,5,0.0,
                3, 0,0,10,0.7, 1,-10,10,0.3, 2,0,5,0.0
            ]
        }}}}],
        "animations":{"bend":{
            "bones":{"child":{"rotate":[{"time":0,"value":0},{"time":1,"value":60}]}},
            "attachments":{"default":{"quad":{"tile":{"deform":[
                {"time":0,"vertices":[1,0, 2,0, 0,0,  0,1, -1,0, 0,0]},
                {"time":1,"vertices":[3,1, 4,2, 0,0,  2,0,  1,2, 0,0]}
            ]}}}}
        }}
    });
    edit(&mut session, |commands| {
        commands.import_spine(
            id(2).into(),
            &source.to_string(),
            "p.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
            &HashMap::from([("p.png".into(), id(4))]),
        )?;
        Ok(())
    });
    let doc0 = session.snapshot().document().clone();
    let mesh_id = doc0
        .rig()
        .unwrap()
        .members()
        .next()
        .unwrap()
        .mesh_id()
        .unwrap()
        .to_owned();
    let clip_id = doc0.motion_order()[0].clone();
    let orig_mesh = doc0.mesh(&mesh_id).unwrap();
    let v0 = orig_mesh.vertex_ids[0];
    let v1 = orig_mesh.vertex_ids[1];
    let v2 = orig_mesh.vertex_ids[2];
    let v3 = orig_mesh.vertex_ids[3];

    // Add authored per-influence deform offsets on two vertices sharing bones.
    edit(&mut session, |commands| {
        commands.edit_motion_curve(
            &clip_id,
            MotionCurveEdit::WriteMeshInfluenceDeformKey {
                mesh: mesh_id.clone(),
                vertex_id: v0,
                influence_id: 0,
                track_id: id(60),
                key_id: id(63),
                time: 0.,
                offset: Vec2::new(0.5, -0.5),
            },
        )?;
        commands.edit_motion_curve(
            &clip_id,
            MotionCurveEdit::WriteMeshInfluenceDeformKey {
                mesh: mesh_id.clone(),
                vertex_id: v0,
                influence_id: 0,
                track_id: id(60),
                key_id: id(61),
                time: 0.5,
                offset: Vec2::new(2., -1.),
            },
        )?;
        commands.edit_motion_curve(
            &clip_id,
            MotionCurveEdit::WriteMeshInfluenceDeformKey {
                mesh: mesh_id.clone(),
                vertex_id: v2,
                influence_id: 1,
                track_id: id(60),
                key_id: id(62),
                time: 0.5,
                offset: Vec2::new(-1.5, 3.),
            },
        )
    });
    let baseline = session.snapshot().document().clone();
    let eval_mesh = |doc: &zipzi_core::state::DocumentState, time: f32| {
        let mut frame = DrawableFrame::default();
        SkeletalClip::bind_motion(doc, &clip_id)
            .unwrap()
            .evaluate(
                time,
                None,
                &Default::default(),
                &mut FrameEvaluator::default(),
                &mut frame,
            )
            .unwrap();
        let drawable = frame
            .drawables
            .into_iter()
            .find(|d| d.id == mesh_id)
            .unwrap();
        let m = doc.mesh(&mesh_id).unwrap();
        m.vertex_ids
            .iter()
            .copied()
            .zip(drawable.positions.iter().copied())
            .collect::<HashMap<_, _>>()
    };

    // First remesh: add center vertex at midpoint of v0-v2 diagonal.
    let center = 100u32;
    let base_mesh = baseline.mesh(&mesh_id).unwrap();
    let mid_pos = Vec2::new(
        0.5 * (base_mesh.base_positions[0].x + base_mesh.base_positions[2].x),
        0.5 * (base_mesh.base_positions[0].y + base_mesh.base_positions[2].y),
    );
    let mid_uv = Vec2::new(
        0.5 * (base_mesh.uvs[0].x + base_mesh.uvs[2].x),
        0.5 * (base_mesh.uvs[0].y + base_mesh.uvs[2].y),
    );
    edit(&mut session, |commands| {
        commands.remesh(
            &mesh_id,
            zipzi_sdk::MeshGeometry {
                vertex_ids: vec![v0, v1, v2, v3, center],
                positions: vec![
                    base_mesh.base_positions[0],
                    base_mesh.base_positions[1],
                    base_mesh.base_positions[2],
                    base_mesh.base_positions[3],
                    mid_pos,
                ],
                uvs: vec![
                    base_mesh.uvs[0],
                    base_mesh.uvs[1],
                    base_mesh.uvs[2],
                    base_mesh.uvs[3],
                    mid_uv,
                ],
                triangles: vec![
                    [v0, v1, center],
                    [v1, v2, center],
                    [v2, v3, center],
                    [v3, v0, center],
                ],
                meshing: None,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });

    // Second remesh: subdivide again inside (v0, v1, center) to confirm no multiplicative blowup.
    let after_first = session.snapshot().document().clone();
    let first_mesh = after_first.mesh(&mesh_id).unwrap();
    let sub = 101u32;
    let sub_pos = Vec2::new(
        (first_mesh.base_positions[0].x
            + first_mesh.base_positions[1].x
            + first_mesh.base_positions[4].x)
            / 3.,
        (first_mesh.base_positions[0].y
            + first_mesh.base_positions[1].y
            + first_mesh.base_positions[4].y)
            / 3.,
    );
    let sub_uv = Vec2::new(
        (first_mesh.uvs[0].x + first_mesh.uvs[1].x + first_mesh.uvs[4].x) / 3.,
        (first_mesh.uvs[0].y + first_mesh.uvs[1].y + first_mesh.uvs[4].y) / 3.,
    );
    edit(&mut session, |commands| {
        commands.remesh(
            &mesh_id,
            zipzi_sdk::MeshGeometry {
                vertex_ids: vec![v0, v1, v2, v3, center, sub],
                positions: vec![
                    first_mesh.base_positions[0],
                    first_mesh.base_positions[1],
                    first_mesh.base_positions[2],
                    first_mesh.base_positions[3],
                    first_mesh.base_positions[4],
                    sub_pos,
                ],
                uvs: vec![
                    first_mesh.uvs[0],
                    first_mesh.uvs[1],
                    first_mesh.uvs[2],
                    first_mesh.uvs[3],
                    first_mesh.uvs[4],
                    sub_uv,
                ],
                triangles: vec![
                    [v0, v1, sub],
                    [v1, center, sub],
                    [center, v0, sub],
                    [v1, v2, center],
                    [v2, v3, center],
                    [v3, v0, center],
                ],
                meshing: None,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });

    let after_second = session.snapshot().document().clone();
    let skinning = after_second
        .mesh(&mesh_id)
        .unwrap()
        .skinning
        .as_ref()
        .unwrap();
    for v in &skinning.vertices {
        assert_eq!(
            v.influences.len(),
            3,
            "vertex {} should have 3 unique bones",
            v.vertex_id
        );
        let unique: HashSet<_> = v
            .influences
            .iter()
            .map(|i| i.bind.bone_id.as_str())
            .collect();
        assert_eq!(unique.len(), 3, "duplicate bone on vertex {}", v.vertex_id);
        let total: f32 = v.influences.iter().map(|i| i.bind.weight).sum();
        assert!(
            (total - 1.).abs() < 1e-5,
            "weight sum {total} on vertex {}",
            v.vertex_id
        );
    }

    // Evaluated positions of interpolated vertices must match exact barycentric combinations.
    for time in [0., 0.25, 0.5, 0.75, 1.] {
        let base_pts = eval_mesh(&baseline, time);
        let remeshed_pts = eval_mesh(&after_second, time);
        let exp_center = Vec2::new(
            0.5 * (base_pts[&v0].x + base_pts[&v2].x),
            0.5 * (base_pts[&v0].y + base_pts[&v2].y),
        );
        let exp_sub = Vec2::new(
            (base_pts[&v0].x + base_pts[&v1].x + exp_center.x) / 3.,
            (base_pts[&v0].y + base_pts[&v1].y + exp_center.y) / 3.,
        );
        assert!(
            (remeshed_pts[&center].x - exp_center.x).hypot(remeshed_pts[&center].y - exp_center.y)
                < 1e-4,
            "center mismatch at {time}: {:?} vs {:?}",
            remeshed_pts[&center],
            exp_center
        );
        assert!(
            (remeshed_pts[&sub].x - exp_sub.x).hypot(remeshed_pts[&sub].y - exp_sub.y) < 1e-4,
            "sub mismatch at {time}: {:?} vs {:?}",
            remeshed_pts[&sub],
            exp_sub
        );
    }

    // Export to Spine JSON and verify zero duplicate bone indices per vertex.
    let exported = zipzi_spine::export::build(&after_second).unwrap();
    let json: serde_json::Value = serde_json::from_str(&exported.skeleton).unwrap();
    let verts = json["skins"][0]["attachments"]["quad"]["tile"]["vertices"]
        .as_array()
        .unwrap();
    assert_spine_vertices_have_unique_bones(verts, 6);
}

#[test]
fn slot_color_inputs_yield_only_the_animated_component() {
    use zipzi_core::{function::*, skeleton::SlotColorChannel as C};
    let original = mesh_sequence(1., false, false);
    let doc = original.snapshot().document();
    let mut b = doc.builder();
    let mut slot = doc.slot(&id(6)).unwrap().clone();
    slot.dark_color = Some([0.; 3]);
    b.replace_slot(slot).unwrap();
    b.create_parameter(Parameter {
        id: id(31),
        name: "Light".into(),
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    let mut s = AuthoringSession::new(
        zipzi_sdk::Snapshot::new(
            b.freeze().unwrap().state,
            original.snapshot().resources().clone(),
        )
        .unwrap(),
    );
    edit(&mut s, |cmd| {
        cmd.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Tint".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        cmd.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteSlotColorKey {
                slot: id(6),
                channel: C::Red,
                track_id: id(20),
                key_id: id(21),
                time: 0.5,
                value: Some(0.75),
            },
        )?;
        cmd.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteSlotColorKey {
                slot: id(6),
                channel: C::Red,
                track_id: id(22),
                key_id: id(23),
                time: 1.,
                value: Some(0.75),
            },
        )?;
        for (channel, value) in [
            (C::Red, 0.25),
            (C::Green, 0.5),
            (C::Alpha, 0.625),
            (C::DarkBlue, 0.125),
        ] {
            let call = format!("tint-{channel:?}");
            cmd.edit_function(FunctionEdit::ScalarKey {
                owner: CHARACTER_INSTANCE.into(),
                call: call.clone(),
                axis: id(31),
                unit: Unit::Weight,
                coordinate: 0.,
                value,
            })?;
            cmd.edit_function(FunctionEdit::SetSlotColor {
                slot: id(6),
                channel,
                source: Some(FunctionOutput {
                    call,
                    output: "value".into(),
                }),
            })?;
        }
        Ok(())
    });
    let saved = crate::support::roundtrip(s.snapshot());
    let doc = saved.document();
    assert!(doc.check_flat_export(Some(CHARACTER_INSTANCE)).is_err());
    let mut editing = MotionEditingPreview::new(doc);
    let mut player = MotionPreview::new(doc);
    player.set_motion_fades_enabled(false);
    player.schedule_motion(&id(10), 0.5).unwrap();
    let model = saved.compile_playback().unwrap();
    let motion = model.motion(&id(10)).unwrap();
    let mut actor = model.instance();
    actor.select(motion).unwrap();
    for time in [0.25, 0.5, 0.25] {
        editing.sample(Some(&id(10)), time).unwrap();
        let trace = player
            .seek_with_trace(time + 0.5, &id(6), |_, _| true)
            .unwrap();
        assert_eq!(
            trace
                .sources
                .iter()
                .filter(|r| r.kind == SourceKind::SlotColor)
                .count(),
            4
        );
        let overridden = trace
            .participation
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                trace.sources[*i].kind == SourceKind::SlotColor
                    && **p == zipzi_animation::Participation::Overridden
            })
            .count();
        assert_eq!(overridden, usize::from(time >= 0.5));
        for (mode, frame) in [
            ("editing", editing.evaluate_drawables().unwrap()),
            ("player", player.evaluate_drawables().unwrap()),
        ] {
            let d = &frame.drawables[0];
            assert_eq!(
                d.multiply_color[0],
                if time < 0.5 { 0.25 } else { 0.75 },
                "{mode} {time}"
            );
            assert_eq!(d.multiply_color[1], 0.5);
            assert_eq!(d.opacity, 0.625);
            assert_eq!(d.dark_color[2], 0.125);
            let frame = actor.sample(time).unwrap();
            let draw = frame.draws().next().unwrap();
            assert_eq!(draw.appearance.multiply[0], d.multiply_color[0]);
            assert_eq!(draw.appearance.multiply[1], d.multiply_color[1]);
            assert_eq!(draw.appearance.opacity, d.opacity);
            assert_eq!(draw.dark_color, d.dark_color);
        }
    }
    for (weight, red) in [(0.5, 0.5), (0., 0.25), (1., 0.75)] {
        let frame = actor
            .sample_layers(&[zipzi_animation::playback::Layer {
                motion,
                time: 0.5,
                weight,
                mode: MixMode::Override,
            }])
            .unwrap();
        let draw = frame.draws().next().unwrap();
        assert_eq!(draw.appearance.multiply[0], red);
        assert_eq!(draw.appearance.multiply[1], 0.5);
    }
}

#[test]
fn warp_motion_samples_local_offsets_and_preserves_layout_and_controller() {
    use zipzi_core::warp_bezier::WarpBezierEvaluation;
    let mut session = session();
    let resources = ResourceStore::default();
    image(&mut session, &resources, [255; 4]);
    let points: Vec<_> = (0..=2)
        .flat_map(|y| (0..=2).map(move |x| Vec2::new(x as f32 / 2., y as f32 / 2.)))
        .collect();
    let controller = zipzi_core::WarpBezier::from_lattice(2, 2, false, &points);
    let write = |key_id, time, offsets, bezier| MotionCurveEdit::WriteWarpKey {
        deformer: id(20),
        track_id: id(21),
        key_id: id(key_id),
        time,
        offsets,
        bezier,
    };
    edit(&mut session, |c| {
        crate::support::insert_transform(
            c,
            Transform {
                id: id(20),
                runtime_id: "warp".into(),
                name: "Warp".into(),
                part_id: Some(id(2).into()),
                warp: zipzi_core::WarpTransform {
                    rows: 2,
                    columns: 2,
                    quad: false,
                    points: points.clone(),
                    bezier: Some(controller.clone()),
                },
                ..Default::default()
            },
        )?;
        c.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Warp".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        c.edit_motion_curves(
            &id(10),
            vec![
                write(
                    22,
                    0.25,
                    Some(vec![Vec2::default(); 9]),
                    Some(controller.clone()),
                ),
                write(23, 0.75, Some(vec![Vec2::new(0.5, 0.); 9]), None),
                write(24, 0.5, None, None),
                write(25, 0.25, None, None),
            ],
        )
    });
    let snapshot = session.snapshot();
    let doc = snapshot.document();
    let clip = doc.motion(&id(10)).unwrap();
    let track = clip.skeletal.as_ref().unwrap().channels.warps[&id(20)].clone();
    assert_eq!(track.keys.len(), 3);
    assert_eq!(track.keys[0].id, id(22));
    assert_eq!(track.keys[0].bezier.as_ref(), Some(&controller));
    assert_eq!(track.keys[1].offsets[4], Vec2::new(0.25, 0.));
    let mut editing = MotionEditingPreview::new(doc);
    editing.sample(Some(&id(10)), 0.125).unwrap();
    assert_eq!(
        editing.evaluate_drawables().unwrap().deformers[0].points,
        points
    );
    editing.sample(Some(&id(10)), 0.5).unwrap();
    assert_eq!(
        editing.evaluate_drawables().unwrap().deformers[0].points[4],
        Vec2::new(0.75, 0.5)
    );
    let mut player = MotionPreview::new(doc);
    player.set_motion_fades_enabled(false);
    player.schedule_motion(&id(10), 0.).unwrap();
    player.advance(0.).unwrap();
    let motion = player.advance(0.5).unwrap();
    assert_eq!(motion.scene_offsets[&id(20)].warp[4], Vec2::new(0.25, 0.));
    assert_eq!(
        player.evaluate_drawables().unwrap().deformers[0].points[4],
        Vec2::new(0.75, 0.5)
    );
    let mut draft = session.begin_draft();
    let invalid = draft.batch(draft.source(), |c| {
        c.edit_motion_curves(
            &id(10),
            vec![write(26, 0.5, Some(vec![Vec2::default(); 8]), None)],
        )
    });
    assert_eq!(invalid.unwrap_err().code, "INCOMPATIBLE_WARP_LAYOUT");
    let directory = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(directory.path().join("cache"), resources);
    let path = directory.path().join("warp.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let reopened = io.load(&path, || true).unwrap().document;
    assert_eq!(
        &reopened
            .motion(&id(10))
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .warps[&id(20)],
        &track
    );
    session.undo(session.version()).unwrap();
    assert!(session.snapshot().document().motion(&id(10)).is_none());
}

mod post_skin {
    use super::*;
    use zipzi_contract::kernel_commands::MeshBindTarget;
    use zipzi_core::{
        skeleton::{Bone, BoneLocal},
        BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SpaceParentId, Transform,
        WarpTransform,
    };

    #[test]
    fn post_skin_warp_preserves_parameter_and_composes_after_bones() {
        let mut s = session();
        image(&mut s, &ResourceStore::default(), [255; 4]);
        let mut mesh = s.snapshot().document().mesh(&id(3)).unwrap().clone();
        mesh.base_positions = vec![
            Vec2::new(0.25, 0.25),
            Vec2::new(0.75, 0.25),
            Vec2::new(0.5, 0.5),
        ];
        mesh.parent_id = SpaceParentId::warp(id(20));
        let lattice = |t: f32| {
            (0..=2)
                .flat_map(move |y| {
                    (0..=2).map(move |x| {
                        Vec2::new(
                            10. + 5. * x as f32 + if x == 1 && y == 1 { t * 2. } else { 0. },
                            20. + 5. * y as f32,
                        )
                    })
                })
                .collect::<Vec<_>>()
        };
        s.edit("set up", |c| {
            for (bone, parent, x, y) in [(5, None, 12.5, 22.5), (6, Some(id(5)), 2.5, 0.)] {
                c.create_bone(
                    Some(id(2).into()),
                    Bone {
                        id: id(bone),
                        name: "segment".into(),
                        parent_id: (Option::<String>::from(parent))
                            .map(zipzi_core::SpaceParentId::Bone),
                        length: 2.5,
                        surface_anchor: None,
                        motion_space: None,
                        inherit: Default::default(),
                        setup: BoneLocal {
                            x,
                            y,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )?;
            }
            c.create_parameter(Parameter {
                id: id(7),
                name: "Turn".into(),
                maximum: 1.,
                ..Default::default()
            })?;
            crate::support::insert_transform(
                c,
                Transform {
                    id: id(20),
                    name: "Head".into(),
                    part_id: Some(id(2).into()),
                    warp: WarpTransform {
                        rows: 2,
                        columns: 2,
                        quad: true,
                        points: lattice(0.),
                        bezier: None,
                    },
                    ..Default::default()
                },
            )?;
            c.replace_mesh(mesh)?;
            c.create_scene_binding(SceneBinding {
                id: id(21),
                axes: vec![BindingAxis::new(id(7), vec![0., 1.])],
                track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                    id(20),
                    2,
                    2,
                    [0., 1.].map(|t| {
                        (
                            zipzi_core::WarpShape {
                                positions: lattice(t),
                                bezier: None,
                            },
                            Default::default(),
                        )
                    }),
                )),
            })
        })
        .unwrap();
        s.edit("bind", |c| {
            c.bind_meshes(
                vec![id(3)],
                MeshBindTarget::WeightedChain {
                    bones: vec![id(5), id(6)],
                    sigma: 1.,
                    root_anchor_radius: 0.2,
                },
                [(id(7), 0.)].into(),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        fn rotated(s: &AuthoringSession, degrees: f32) -> Vec<Vec2> {
            let doc = s.snapshot().document();
            let mut locals = [
                doc.bone(&id(5)).unwrap().setup,
                doc.bone(&id(6)).unwrap().setup,
            ];
            locals[1].rotation = degrees;
            let mut frame = zipzi_core::DrawableFrame::default();
            let status = zipzi_core::FrameEvaluator::default().evaluate_with_pose_capture(
                doc,
                &[(id(7), 1.)].into(),
                &mut frame,
                true,
                zipzi_core::skeleton::RigPoseInput {
                    locals: Some(&locals),
                    ..Default::default()
                },
                None,
                None,
                None,
            );
            assert!(status.is_ok(), "{:?}", status);
            frame.drawables[0].positions.clone()
        }

        let p = rotated(&s, 30.)[2];
        assert!(
            (p.x - 16.066386).abs() < 1e-5 && (p.y - 24.83253).abs() < 1e-5,
            "{p:?}"
        );
        let saved = crate::support::roundtrip(s.snapshot());
        let m = saved.document().mesh(&id(3)).unwrap();
        assert_eq!(m.parent(), id(20));
        assert_eq!(
            m.skinning.as_ref().unwrap().reference,
            Some([10., 20., 10., 0., 0., 10.])
        );
        let mut actor = saved.compile_playback().unwrap().instance();
        for t in [0., 0.5, 1.] {
            actor.set_parameter(&id(7), Some(t)).unwrap();
            let expected = Vec2::new(15. + 2. * t, 25.);
            assert_eq!(actor.seek(0.).unwrap().positions()[2], expected);
            assert_eq!(
                crate::support::frame(&saved, &[(id(7), t)].into())
                    .unwrap()
                    .drawables[0]
                    .positions[2],
                expected
            );
        }
        let mut bad = m.clone();
        std::sync::Arc::make_mut(bad.skinning.as_mut().unwrap()).reference = Some([0.; 6]);
        assert!(s.edit("invalid", |c| c.replace_mesh(bad)).is_err());
        edit(&mut s, |c| {
            c.displace_mesh_pose(
                &[zipzi_contract::kernel_commands::MeshPoseDisplacement {
                    mesh: id(3),
                    target: ShapeTarget::Base,
                    updates: vec![(3, Vec2::new(0.6, 0.))],
                }],
                &[(id(7), 1.)].into(),
                Default::default(),
                &Default::default(),
            )
        });
        assert!((rotated(&s, 0.)[2].x - 17.6).abs() < 0.001);
        s.undo(s.version()).unwrap();
        assert_eq!(rotated(&s, 0.)[2], Vec2::new(17., 25.));

        // Recover a flattened model-space binding at an affine pose only.
        use zipzi_sdk::{ReparentContext, ReparentEdit, ReparentStrategy};
        let mut root = m.clone();
        root.parent_id = None;
        for p in &mut root.base_positions {
            p.x = 10. + 10. * p.x;
            p.y = 20. + 10. * p.y;
        }
        std::sync::Arc::make_mut(root.skinning.as_mut().unwrap()).reference = None;
        edit(&mut s, |c| c.replace_mesh(root));
        let attach = |t| zipzi_core::document::SceneEdit::Reparent {
            edit: ReparentEdit {
                strategy: ReparentStrategy::PreserveEditState,
                context: Some(ReparentContext {
                    parameter_values: [(id(7), t)].into(),
                    ..Default::default()
                }),
                ..ReparentEdit::keep_local(vec![id(3)], id(20))
            },
        };
        assert!(s
            .edit("curved", |c| c.edit_scene(
                attach(1.),
                Default::default(),
                &Default::default()
            ))
            .is_err());
        edit(&mut s, |c| {
            c.edit_scene(attach(0.), Default::default(), &Default::default())
                .map(|_| ())
        });
        assert_eq!(rotated(&s, 0.)[2], Vec2::new(17., 25.));
        assert_eq!(rotated(&s, 30.)[2], p);
    }
}

#[test]
fn skinned_warp_nested_pose_update_resize_and_detach() {
    use zipzi_contract::kernel_commands::MeshBindingEdit;
    use zipzi_core::{
        skeleton::{Bone, BoneLocal},
        SceneBinding, SpaceParentId, WarpTransform,
    };
    let mut s = session();
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let mut mesh = s.snapshot().document().mesh(&id(3)).unwrap().clone();
    mesh.base_positions = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0.5, 0.5)];
    mesh.parent_id = SpaceParentId::warp(id(21));
    let grid = |size: f32| {
        (0..=2)
            .flat_map(move |r| {
                (0..=2).map(move |c| Vec2::new(c as f32 * size / 2., r as f32 * size / 2.))
            })
            .collect::<Vec<_>>()
    };
    edit(&mut s, |c| {
        for n in [5, 6] {
            c.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(n),
                    name: format!("Bone {n}"),
                    length: 10.,
                    parent_id: ((n == 6).then(|| id(5))).map(zipzi_core::SpaceParentId::Bone),
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: BoneLocal::default(),
                    ..Default::default()
                },
            )?;
        }
        for n in [20, 21] {
            crate::support::insert_transform(
                c,
                Transform {
                    id: id(n),
                    name: format!("Warp {n}"),
                    part_id: Some(id(2).into()),
                    parent_id: if n == 21 {
                        SpaceParentId::warp(id(20))
                    } else {
                        None
                    },
                    warp: WarpTransform {
                        rows: 2,
                        columns: 2,
                        quad: true,
                        points: grid(if n == 20 { 100. } else { 1. }),
                        bezier: None,
                    },
                    ..Default::default()
                },
            )?;
        }
        c.replace_mesh(mesh)?;
        c.create_parameter(Parameter {
            id: id(7),
            name: "Curl".into(),
            maximum: 1.,
            ..Default::default()
        })?;
        c.create_scene_binding(SceneBinding {
            id: id(22),
            axes: vec![BindingAxis::new(id(7), vec![0., 1.])],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                id(21),
                2,
                2,
                [0., 1.].map(|k| {
                    let mut positions = grid(1.);
                    positions[4].y += k * 0.125;
                    (
                        zipzi_core::WarpShape {
                            positions: positions,
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            )),
        })?;
        c.edit_warp_binding(
            &id(21),
            MeshBindingEdit::BindChain {
                bones: vec![id(5), id(6)],
                sigma: 10.,
                root_anchor_radius: 1.,
            },
            &[(id(7), 1.)].into(),
            Default::default(),
            &Default::default(),
        )?;
        c.adjust_mesh_weights(
            &id(21),
            &id(6),
            &(1..=9)
                .map(|n| (n, if n == 5 { 1. } else { 0. }))
                .collect::<Vec<_>>(),
        )?;
        c.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Bend".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        c.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteBoneKey {
                bone: id(6),
                channel: zipzi_core::skeleton::BoneChannel::X,
                track_id: id(12),
                key_id: id(13),
                time: 0.,
                value: Some(10.),
            },
        )?;
        c.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteWarpKey {
                deformer: id(21),
                track_id: id(14),
                key_id: id(15),
                time: 0.,
                offsets: Some(vec![Vec2::new(0., 0.0625); 9]),
                bezier: None,
            },
        )
    });
    let check = |s: &AuthoringSession, dim: u32| {
        let saved = crate::support::roundtrip(s.snapshot());
        let doc = saved.document();
        let skin = doc
            .transform(&id(21))
            .unwrap()
            .warp_skinning
            .as_ref()
            .unwrap();
        assert_eq!(
            skin.binding.vertices.len(),
            ((dim + 1) * (dim + 1)) as usize
        );
        assert_eq!(skin.binding.reference, Some([0., 0., 100., 0., 0., 100.]));
        assert!(doc.mesh(&id(3)).unwrap().skinning.is_none());
        let frame = crate::support::frame(&saved, &Default::default()).unwrap();
        let mut request = zipzi_contract::kernel_tasks::SampleSkinWeights {
            mesh_id: id(21),
            vertex_ids: vec![1, (dim + 1).pow(2)],
            trace: false,
        };
        let sample = zipzi_sdk::skin_weights::sample(doc, &frame, &request).unwrap();
        let json = serde_json::to_value(sample).unwrap();
        assert_eq!(json["binding"], "weighted");
        assert_eq!(json["vertices"][1]["vertex_id"], (dim + 1).pow(2));
        request.vertex_ids = vec![0];
        assert!(zipzi_sdk::skin_weights::sample(doc, &frame, &request).is_err());
        let mut a = saved.compile_playback().unwrap().instance();
        let model = saved.compile_playback().unwrap();
        a.select(model.motion(&id(10)).unwrap()).unwrap();
        for k in [0., 1.] {
            let p = crate::support::frame(&saved, &[(id(7), k)].into())
                .unwrap()
                .drawables[0]
                .positions[2];
            assert_eq!(p, Vec2::new(50., 50. + 12.5 * k));
            a.set_parameter(&id(7), Some(k)).unwrap();
            let p = a.seek(0.).unwrap().positions()[2];
            assert_eq!(p, Vec2::new(60., 56.25 + 12.5 * k));
        }
    };
    check(&s, 2);
    edit(&mut s, |c| {
        c.edit_warp_binding(
            &id(21),
            MeshBindingEdit::Update,
            &[(id(7), 1.)].into(),
            Default::default(),
            &Default::default(),
        )
    });
    check(&s, 2);
    edit(&mut s, |c| {
        c.edit_scene_content(
            SceneContentEdit::ResizeWarp {
                transform_id: id(21),
                rows: 4,
                columns: 4,
                quad: true,
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
    });
    check(&s, 4);
    let mut invalid = s.snapshot().document().transform(&id(21)).unwrap().clone();
    std::sync::Arc::make_mut(invalid.warp_skinning.as_mut().unwrap())
        .binding
        .vertices[0]
        .influences[0]
        .bind
        .weight = 2.;
    assert!(s
        .edit("reject invalid weights", |c| c.replace_transform(invalid))
        .is_err());
    check(&s, 4);
    s.undo(s.version()).unwrap();
    check(&s, 2);
    edit(&mut s, |c| c.set_geometry_weights(&id(21), None, None));
    assert!(s.snapshot().document().geometry_skinning(&id(21)).is_none());
}

mod skinned_warp {
    use super::{id, image, session, AuthoringSession, ResourceStore, Vec2};
    use zipzi_contract::document::{
        ConversionDomain, ReparentContext, ReparentEdit, ReparentStrategy, SceneContentEdit,
        SceneEdit,
    };
    use zipzi_contract::kernel_commands::MeshBindingEdit;
    use zipzi_core::BindingAxisEditing;
    use zipzi_core::{
        skeleton::{Bone, BoneLocal},
        BindingAxis, Parameter, SceneBinding, SceneTrack, SpaceParentId, Transform, WarpTransform,
    };
    fn make() -> AuthoringSession {
        let mut s = session();
        image(&mut s, &ResourceStore::default(), [255; 4]);
        let mut mesh = s.snapshot().document().mesh(&id(3)).unwrap().clone();
        mesh.parent_id = SpaceParentId::warp(id(21));
        s.edit("setup", |c| {
            for n in [5, 6] {
                c.create_bone(
                    Some(id(2).into()),
                    Bone {
                        id: id(n),
                        name: format!("B {n}"),
                        parent_id: None,
                        length: 10.,
                        surface_anchor: None,
                        motion_space: None,
                        inherit: Default::default(),
                        setup: Default::default(),
                        ..Default::default()
                    },
                )?;
            }
            crate::support::insert_transform(
                c,
                Transform {
                    id: id(21),
                    name: "Grid".into(),
                    part_id: Some(id(2).into()),
                    warp: WarpTransform {
                        rows: 1,
                        columns: 1,
                        quad: true,
                        bezier: None,
                        points: vec![
                            Vec2::new(0., 0.),
                            Vec2::new(100., 0.),
                            Vec2::new(0., 100.),
                            Vec2::new(100., 100.),
                        ],
                    },
                    ..Default::default()
                },
            )?;
            c.replace_mesh(mesh)?;
            c.create_parameter(Parameter {
                id: id(7),
                name: "move".into(),
                maximum: 1.,
                ..Default::default()
            })?;
            let axis = BindingAxis::new(id(7), vec![0., 1.]);
            let poses = [0., 10.].map(|x| BoneLocal {
                x,
                ..Default::default()
            });
            c.create_scene_binding(SceneBinding {
                id: id(8),
                axes: vec![axis],
                track: SceneTrack::Properties(zipzi_core::ShapeSamples::bone(
                    id(5),
                    true,
                    &[zipzi_core::skeleton::BoneChannel::X],
                    &poses,
                )),
            })?;
            c.edit_warp_binding(
                &id(21),
                MeshBindingEdit::Bind {
                    bones: vec![id(5), id(6)],
                },
                &Default::default(),
                Default::default(),
                &Default::default(),
            )?;
            c.adjust_mesh_weights(&id(21), &id(5), &[(1, 1.), (2, 1.), (3, 1.), (4, 1.)])
        })
        .unwrap();
        s
    }
    fn vertex(s: &AuthoringSession, k: f32) -> Vec2 {
        let mut f = zipzi_core::DrawableFrame::default();
        zipzi_core::evaluation::evaluate_frame(
            s.snapshot().document(),
            &[(id(7), k)].into(),
            &mut f,
        )
        .into_result()
        .unwrap();
        f.drawables[0].positions[1]
    }
    #[test]
    fn reparent_rejects_unproven_bone_driven_parameter_domain() {
        let mut s = make();
        let p = vertex(&s, 1.);
        let r = s.edit("move", |c| {
            c.edit_scene(
                SceneEdit::Reparent {
                    edit: ReparentEdit {
                        sources: vec![id(3)],
                        parent_id: String::new(),
                        strategy: ReparentStrategy::PreserveParameterDomain,
                        placement: None,
                        tolerance: 0.001,
                        relative_tolerance: 1e-6,
                        context: Some(ReparentContext {
                            parameter_values: [(id(7), 0.)].into(),
                            parameter_domain: vec![ConversionDomain {
                                parameter_id: id(7),
                                minimum: 0.,
                                maximum: 1.,
                            }],
                            ..Default::default()
                        }),
                    },
                },
                Default::default(),
                &Default::default(),
            )
        });
        assert_eq!(r.err().unwrap().code, "NONLINEAR_PARENT_UNPROVEN");
        assert_eq!(p, vertex(&s, 1.));
    }

    #[test]
    fn weight_changes_reuse_layout_and_update_deformation() {
        let mut s = make();
        let mut previous = None;
        for (weight, expected) in [(0.5, 105.), (0.6, 104.)] {
            s.edit("adjust", |c| {
                c.adjust_mesh_weights(&id(21), &id(6), &[(2, weight)])
            })
            .unwrap();
            let doc = s.snapshot().document();
            let layout = (doc.evaluation_layout_id(), doc.canvas_topology_id());
            if let Some(old) = previous {
                assert_eq!(old, layout);
            }
            previous = Some(layout);
            assert!((vertex(&s, 1.).x - expected).abs() < 0.001);
        }
    }

    #[test]
    fn repaint_pruned_warp_point_keeps_rest_position() {
        let mut s = make();
        let p = vertex(&s, 0.);
        s.edit("prune", |c| {
            c.edit_warp_binding(
                &id(21),
                MeshBindingEdit::Prune {
                    vertices: Some(vec![2]),
                    max_influences: Some(1),
                    threshold: 0.1,
                    restrict_to_bones: None,
                },
                &Default::default(),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        s.edit("adjust", |c| {
            c.adjust_mesh_weights(&id(21), &id(6), &[(2, 0.5)])
        })
        .unwrap();
        assert_eq!(p, vertex(&s, 0.));
    }
    #[test]
    fn update_accounts_for_existing_influences() {
        let mut s = make();
        let n = 64;
        s.edit("many bones", |c| {
            let keys: Vec<_> = (100..100 + n).map(id).collect();
            for key in &keys {
                c.create_bone(
                    Some(id(2).into()),
                    Bone {
                        id: key.clone(),
                        name: key.clone(),
                        parent_id: None,
                        length: 10.,
                        surface_anchor: None,
                        motion_space: None,
                        inherit: Default::default(),
                        setup: Default::default(),
                        ..Default::default()
                    },
                )?;
            }
            c.edit_warp_binding(
                &id(21),
                MeshBindingEdit::Bind { bones: keys },
                &Default::default(),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        let b = s.snapshot().document().geometry_skinning(&id(21)).unwrap();
        let payload = b
            .vertices
            .iter()
            .flat_map(|v| v.influences.iter())
            .map(|i| std::mem::size_of_val(i) + i.bind.bone_id.len())
            .sum::<usize>();
        let limits = zipzi_sdk::ConversionLimits {
            max_workspace_bytes: 5000,
            ..Default::default()
        };
        let res = s.edit("update", |c| {
            c.edit_warp_binding(
                &id(21),
                MeshBindingEdit::Update,
                &[(id(7), 1.)].into(),
                limits,
                &Default::default(),
            )
        });
        assert!(payload > limits.max_workspace_bytes as usize);
        assert_eq!(res.err().unwrap().code, "AUTHORING_MEMORY_LIMIT");
    }

    #[test]
    fn reject_stale_binding_after_rows_and_columns_swap() {
        let mut s = make();
        let resize = |s: &mut AuthoringSession, rows, columns| {
            s.edit("resize", |c| {
                c.edit_scene_content(
                    SceneContentEdit::ResizeWarp {
                        transform_id: id(21),
                        rows,
                        columns,
                        quad: true,
                    },
                    Default::default(),
                    &Default::default(),
                )
            })
            .unwrap();
        };
        resize(&mut s, 1, 2);
        s.edit("set varied weights", |c| {
            c.adjust_mesh_weights(&id(21), &id(6), &[(3, 1.)])
        })
        .unwrap();
        let old = s
            .snapshot()
            .document()
            .geometry_skinning(&id(21))
            .unwrap()
            .clone();
        resize(&mut s, 2, 1);
        let lattice = |s: &AuthoringSession| {
            zipzi_core::evaluation::warp_binding_pose(
                s.snapshot().document(),
                &id(21),
                &Default::default(),
            )
            .unwrap()
            .skinned
        };
        let before = lattice(&s);
        let res = s.edit("stale", |c| {
            c.set_geometry_weights(&id(21), Some(old), Some([1, 2]))
        });
        assert_eq!(res.err().unwrap().code, "INCOMPATIBLE_WARP_LAYOUT");
        for warp_grid in [None, Some([1, 2]), Some([2, 1])] {
            let result = s.edit("indexed adjustment", |c| {
                c.execute(
                    zipzi_contract::kernel_commands::Command::AdjustMeshWeights {
                        mesh: id(21),
                        warp_grid,
                        bone: id(6),
                        updates: vec![(2, 0.5)],
                    },
                    &ResourceStore::default(),
                    Default::default(),
                    &Default::default(),
                )
            });
            if warp_grid == Some([2, 1]) {
                result.unwrap();
            } else {
                assert_eq!(result.err().unwrap().code, "INCOMPATIBLE_WARP_LAYOUT");
                assert_eq!(before, lattice(&s));
            }
        }
    }
}

#[path = "mesh_deform_motion/bone_parent.rs"]
mod bone_parent;
