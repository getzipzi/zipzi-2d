use std::sync::Arc;
use zipzi_core::SceneTrackEvaluation;
use zipzi_core::WarpBezierEvaluation;

use zipzi_core::{
    BindingAxis, Canvas, Parameter, Part, PartKeyform, PreviewValues, RotationKeyform,
    RotationPose, RotationTransform, SceneBinding, SceneKeyform, SceneTrack, Transform,
    TransformData, Vec2, WarpKeyform, WarpTransform,
};

use zipzi_sdk::{rectangle_mesh, AuthoringSession};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

fn session() -> AuthoringSession {
    let mut sdk = AuthoringSession::new(
        zipzi_sdk::Snapshot::new(
            zipzi_core::state::DocumentState::new(
                &id(1),
                (Canvas::new(100.0, 100.0, Vec2::new(50.0, 50.0), 10.0)).into(),
            )
            .unwrap(),
            zipzi_sdk::ResourceView::default(),
        )
        .unwrap(),
    );
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/asymmetric-2x2.png");
    let asset = crate::support::image_fixture(&id(2), "texture", &path).unwrap();
    let mesh = rectangle_mesh(
        &id(3),
        "mesh",
        &id(2),
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 1.0),
    )
    .unwrap();
    {
        let mut draft = sdk.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                crate::support::insert_image(edit, asset)?;
                edit.create_mesh(mesh)
            })
            .and_then(|value| {
                let prepared = draft.prepare("fixture")?;
                sdk.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    sdk
}

fn warp() -> Transform {
    Transform {
        id: id(6),
        part_id: Some(id(4).into()),
        parent_id: Some(id(5).into()),
        data: TransformData::Warp(WarpTransform {
            bezier: None,
            rows: 1,
            columns: 1,
            quad: true,
            points: vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 1.0),
            ],
        }),
        ..Default::default()
    }
}

#[test]
fn new_warp_defaults_to_five_grid_cells_and_two_bezier_cells_and_undoes_atomically() {
    let mut sdk = session();
    let history = {
        let history = sdk.history_state();
        (history.undo_steps, history.redo_steps)
    };
    {
        let mut draft = sdk.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.edit_scene(
                    zipzi_core::document::SceneEdit::Create {
                        id: id(6),
                        name: "Warp".into(),
                        object: zipzi_core::document::SceneCreate::Warp {
                            bounds: Some([10., 20., 110., 220.]),
                        },
                        part_id: None,
                        parent_id: None,
                        before: None,
                        deformation_before: None,
                    },
                    Default::default(),
                    &Default::default(),
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("Create Warp")?;
                sdk.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    let transform = sdk
        .snapshot()
        .document()
        .transform(&id(6))
        .cloned()
        .unwrap();
    let grid = transform.warp().unwrap();
    assert_eq!((grid.rows, grid.columns, grid.points.len()), (5, 5, 36));
    assert_eq!(grid.points[0], Vec2::new(10., 20.));
    assert_eq!(grid.points[35], Vec2::new(110., 220.));
    let controller = zipzi_core::WarpBezier::from_lattice_grid(
        grid.rows,
        grid.columns,
        grid.quad,
        &grid.points,
        transform
            .warp_authoring
            .as_ref()
            .unwrap()
            .bezier_grid
            .unwrap(),
    );
    assert_eq!(
        (controller.rows, controller.columns, controller.nodes.len()),
        (2, 2, 9)
    );
    for (actual, expected) in controller
        .lattice(grid.rows, grid.columns)
        .iter()
        .zip(&grid.points)
    {
        assert!((actual.x - expected.x).abs() < 0.001);
        assert!((actual.y - expected.y).abs() < 0.001);
    }
    assert_eq!(
        {
            let history = sdk.history_state();
            (history.undo_steps, history.redo_steps)
        },
        (history.0 + 1, 0)
    );
    sdk.undo(sdk.version()).unwrap();
    assert!(sdk
        .snapshot()
        .document()
        .transform(&id(6))
        .cloned()
        .is_none());
    sdk.redo(sdk.version()).unwrap();
    assert_eq!(
        sdk.snapshot()
            .document()
            .transform(&id(6))
            .cloned()
            .unwrap(),
        transform
    );
}

#[test]
fn parts_transforms_and_distinct_parent_relations_publish_atomically() {
    let mut sdk = session();
    let original = sdk.version();
    let mut draft = sdk.begin_draft();
    draft
        .batch(draft.source(), |c| {
            c.create_part(Part {
                id: id(4),
                runtime_id: "Root".into(),
                ..Default::default()
            })?;
            c.create_part(Part {
                id: id(11),
                runtime_id: "Child".into(),
                parent_id: id(4),
                ..Default::default()
            })?;
            crate::support::insert_transform(
                c,
                Transform {
                    id: id(5),
                    part_id: Some(id(4).into()),
                    data: TransformData::Rotation(RotationTransform {
                        base_angle: 5.,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )?;
            let mut transform = warp();
            transform.part_id = Some(id(11).into());
            for p in &mut transform.warp_mut().unwrap().points {
                p.x += 0.1;
            }
            crate::support::insert_transform(c, transform)?;
            let mut mesh = c.read_document()?.mesh(&id(3)).unwrap().clone();
            mesh.part_id = id(11);
            mesh.parent_id = zipzi_core::SpaceParentId::transform(id(6));
            c.replace_mesh(mesh)
        })
        .unwrap();
    let receipt = sdk.publish(draft.prepare("hierarchy").unwrap()).unwrap();
    assert_eq!(receipt.version.revision, original.revision + 1);
    let state = sdk.snapshot().document();
    assert_eq!(state.part_order(), &[id(4), id(11)]);
    assert_eq!(state.transform_order(), &[id(5), id(6)]);
    assert_eq!(state.mesh(&id(3)).unwrap().parent(), id(6));
    assert_eq!(state.transform(&id(6)).unwrap().part(), id(11));
    assert_eq!(state.transform(&id(6)).unwrap().parent(), id(5));
    assert_eq!(
        state
            .transform(&id(5))
            .unwrap()
            .rotation()
            .unwrap()
            .base_angle,
        5.
    );
    assert_eq!(
        state.transform(&id(6)).unwrap().warp().unwrap().points[0].x,
        0.1
    );
    assert!(crate::support::frame(sdk.snapshot(), &Default::default()).is_ok());
    let stale = sdk.begin_draft();
    assert!(crate::support::prepared(&sdk, |c| {
        let mut t = c.read_document()?.transform(&id(5)).unwrap().clone();
        t.parent_id = Some(id(6).into());
        c.replace_transform(t)
    })
    .is_err());
    assert!(crate::support::prepared(&sdk, |c| {
        let mut p = c.read_document()?.part(&id(4)).unwrap().clone();
        p.parent_id = id(11);
        c.replace_part(p)
    })
    .is_err());
    assert_eq!(sdk.version(), receipt.version);
    sdk.undo(sdk.version()).unwrap();
    assert!(sdk.snapshot().document().part_order().is_empty());
    assert!(sdk.snapshot().document().transform_order().is_empty());
    assert!(sdk
        .snapshot()
        .document()
        .mesh(&id(3))
        .unwrap()
        .parent()
        .is_empty());
    sdk.redo(sdk.version()).unwrap();
    assert_eq!(
        sdk.publish(stale.prepare("old hierarchy").unwrap())
            .unwrap_err()
            .code,
        "STALE_SOURCE"
    );
}

#[test]
fn scene_tracks_require_complete_typed_forms_and_support_replacement() {
    let mut sdk = session();
    let axis = BindingAxis {
        id: Default::default(),
        samples: Default::default(),
        parameter_id: id(7),
        keys: vec![0.0, 1.0],
    };
    {
        let mut draft = sdk.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.create_parameter({
                    let mut value = Parameter {
                        id: id(7),
                        minimum: 0.0,
                        maximum: 1.0,
                        ..Default::default()
                    };
                    value.runtime_id = value.id.clone();
                    value
                })?;
                edit.create_part({
                    let mut value = Part {
                        id: id(4),
                        name: "part".into(),
                        ..Default::default()
                    };
                    value.runtime_id = value.id.clone();
                    value
                })?;
                crate::support::insert_transform(
                    edit,
                    Transform {
                        id: id(5),
                        data: TransformData::Rotation(RotationTransform::default()),
                        ..Default::default()
                    },
                )?;
                crate::support::insert_transform(edit, warp())?;
                edit.create_scene_binding(SceneBinding {
                    id: id(8),
                    axes: vec![axis.clone()],
                    track: SceneTrack::Part {
                        target_id: id(4).into(),
                        keyforms: vec![
                            PartKeyform {
                                samples: Default::default(),
                                keys: vec![1.0],
                                draw_order: 10.0,
                            },
                            PartKeyform {
                                samples: Default::default(),
                                keys: vec![0.0],
                                draw_order: 0.0,
                            },
                        ],
                    },
                })?;
                edit.create_scene_binding(SceneBinding {
                    id: id(9),
                    axes: vec![axis.clone()],
                    track: SceneTrack::Rotation {
                        target_id: id(5).into(),
                        keyforms: vec![0.0, 1.0]
                            .into_iter()
                            .map(|key| RotationKeyform {
                                keys: vec![key],
                                rotation: RotationPose {
                                    angle: key * 30.0,
                                    ..Default::default()
                                },
                                ..Default::default()
                            })
                            .collect(),
                    },
                })?;
                let base = warp().warp().unwrap().points.clone();
                edit.create_scene_binding(SceneBinding {
                    id: id(10),
                    axes: vec![axis],
                    track: SceneTrack::Warp {
                        target_id: id(6).into(),
                        keyforms: vec![0.0, 1.0]
                            .into_iter()
                            .map(|key| WarpKeyform {
                                bezier: None,
                                keys: vec![key],
                                positions: base.iter().map(|p| Vec2::new(p.x + key, p.y)).collect(),
                                ..Default::default()
                            })
                            .collect(),
                    },
                })
            })
            .and_then(|value| {
                let prepared = draft.prepare("scene")?;
                sdk.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    assert_eq!(
        sdk.snapshot().document().scene_binding_order(),
        &[id(8), id(9), id(10)]
    );
    assert_eq!(
        sdk.snapshot().document().scene_binding(&id(10)).unwrap().id,
        id(10)
    );
    assert_eq!(
        sdk.snapshot()
            .document()
            .scene_binding(&id(8))
            .cloned()
            .unwrap()
            .track
            .sample(0)
            .keys,
        [0.0]
    );
    assert!(crate::support::frame(sdk.snapshot(), &PreviewValues::from([(id(7), 0.5)])).is_ok());

    let mut bad = sdk.begin_draft();
    assert_eq!(
        bad.batch(bad.source(), |c| c.set_scene_keyform(
            &id(9),
            SceneKeyform::Part(PartKeyform {
                samples: Default::default(),
                keys: vec![0.0],
                draw_order: 3.0,
            })
        ))
        .unwrap_err()
        .code
        .as_str(),
        "INVALID_KEYFORM_TYPE"
    );
    assert!(bad.prepare("wrong type").is_err());

    {
        let mut draft = sdk.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.set_scene_keyform(
                    &id(8),
                    SceneKeyform::Part(PartKeyform {
                        samples: Default::default(),
                        keys: vec![1.0],
                        draw_order: 20.0,
                    }),
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("replace form")?;
                sdk.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    assert_eq!(
        sdk.snapshot()
            .document()
            .scene_binding(&id(8))
            .cloned()
            .unwrap()
            .track
            .sample(1)
            .draw_order,
        20.0
    );
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(
        sdk.snapshot()
            .document()
            .scene_binding(&id(8))
            .cloned()
            .unwrap()
            .track
            .sample(1)
            .draw_order,
        10.0
    );
}

#[test]
fn incomplete_scene_binding_rolls_back_its_batch() {
    let sdk = session();
    let before = sdk.version();
    let mut edit = sdk.begin_draft();
    edit.batch(edit.source(), |c| {
        c.create_parameter({
            let mut value = Parameter {
                id: id(7),
                minimum: 0.0,
                maximum: 1.0,
                ..Default::default()
            };
            value.runtime_id = value.id.clone();
            value
        })
    })
    .unwrap();
    edit.batch(edit.source(), |c| {
        c.create_part({
            let mut value = Part {
                id: id(4),
                ..Default::default()
            };
            value.runtime_id = value.id.clone();
            value
        })
    })
    .unwrap();
    assert_eq!(
        edit.batch(edit.source(), |c| c.create_scene_binding(SceneBinding {
            id: id(8),
            axes: vec![BindingAxis {
                id: Default::default(),
                samples: Default::default(),
                parameter_id: id(7),
                keys: vec![0.0, 1.0]
            }],
            track: SceneTrack::Part {
                target_id: id(4).into(),
                keyforms: vec![PartKeyform {
                    samples: Default::default(),
                    keys: vec![0.0],
                    draw_order: 0.0
                }],
            },
        }))
        .unwrap_err()
        .code
        .as_str(),
        "INCOMPLETE_KEYFORMS"
    );
    assert!(edit.prepare("incomplete").is_err());
    assert_eq!(sdk.version(), before);
    assert!(sdk.snapshot().document().parameter_order().is_empty());
    assert!(sdk.snapshot().document().part_order().is_empty());
}

#[test]
fn session_preview_caches_frames_and_rejects_bad_requests_without_state_change() {
    let mut sdk = session();
    let (_, p) = crate::support::prepared(&sdk, |c| {
        c.create_parameter(Parameter {
            id: id(7),
            runtime_id: "Param".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })
    })
    .unwrap();
    sdk.publish(p).unwrap();
    let mut preview = zipzi_core::preview::PreviewState::default();
    preview
        .replace(
            sdk.snapshot().document(),
            0,
            PreviewValues::from([(id(7), 0.5)]),
        )
        .unwrap();
    let first = preview.frame(sdk.snapshot().document(), 0).unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &preview.frame(sdk.snapshot().document(), 0).unwrap()
    ));
    let revision = preview.revision();
    assert!(preview
        .replace(
            sdk.snapshot().document(),
            0,
            PreviewValues::from([(id(7), f32::NAN)])
        )
        .is_err());
    assert_eq!(preview.revision(), revision);
    assert!(Arc::ptr_eq(
        &first,
        &preview.frame(sdk.snapshot().document(), 0).unwrap()
    ));
    let (_, p) = crate::support::prepared(&sdk, |c| {
        c.rename(zipzi_sdk::NameTarget::Mesh(&id(3)), "renamed".into())
    })
    .unwrap();
    sdk.publish(p).unwrap();
    let renamed = preview.frame(sdk.snapshot().document(), 0).unwrap();
    assert!(!Arc::ptr_eq(&first, &renamed));
    assert_eq!(first.drawables[0].positions, renamed.drawables[0].positions);
    let updates = sdk
        .snapshot()
        .document()
        .mesh(&id(3))
        .unwrap()
        .vertex_ids
        .iter()
        .copied()
        .zip(
            sdk.snapshot()
                .document()
                .mesh(&id(3))
                .unwrap()
                .base_positions
                .iter()
                .map(|p| Vec2::new(p.x + 1., p.y)),
        )
        .collect::<Vec<_>>();
    let (_, p) =
        crate::support::prepared(&sdk, |c| c.set_vertex_positions(&id(3), &updates)).unwrap();
    sdk.publish(p).unwrap();
    assert_ne!(
        preview
            .frame(sdk.snapshot().document(), 0)
            .unwrap()
            .drawables[0]
            .positions,
        renamed.drawables[0].positions
    );
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(preview.values()[&id(7)], 0.5);
    preview.reset();
    assert!(preview.values().is_empty());
}

#[test]
fn bezier_authoring_rejects_invalid_metadata_and_incomplete_grid_migration_atomically() {
    let mut sdk = session();
    let mut transform = warp();
    transform.parent_id = None;
    transform.part_id = None;
    {
        let mut draft = sdk.begin_draft();
        draft
            .batch(draft.source(), |e| {
                crate::support::insert_transform(e, transform)?;
                e.create_parameter({
                    let mut value = Parameter {
                        id: id(7),
                        minimum: 0.,
                        maximum: 1.,
                        ..Default::default()
                    };
                    value.runtime_id = value.id.clone();
                    value
                })?;
                e.create_scene_binding(SceneBinding {
                    id: id(10),
                    axes: vec![BindingAxis {
                        id: Default::default(),
                        samples: Default::default(),
                        parameter_id: id(7),
                        keys: vec![0., 1.],
                    }],
                    track: SceneTrack::Warp {
                        target_id: id(6).into(),
                        keyforms: vec![0., 1.]
                            .into_iter()
                            .map(|key| WarpKeyform {
                                keys: vec![key],
                                positions: warp().warp().unwrap().points.clone(),
                                ..Default::default()
                            })
                            .collect(),
                    },
                })
            })
            .and_then(|value| {
                let prepared = draft.prepare("warp")?;
                sdk.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    let original = sdk
        .snapshot()
        .document()
        .transform(&id(6))
        .cloned()
        .unwrap();
    let binding = sdk
        .snapshot()
        .document()
        .scene_binding(&id(10))
        .cloned()
        .unwrap();
    let version = sdk.version();
    for invalid_grid in [false, true] {
        let mut changed = original.clone();
        let w = changed.warp_mut().unwrap();
        if invalid_grid {
            w.rows = 2;
            w.points = vec![Vec2::new(0., 0.); 6];
        } else {
            let mut b = zipzi_core::WarpBezier::from_lattice(w.rows, w.columns, w.quad, &w.points);
            b.nodes[0].handles[0].x = f32::NAN;
            w.bezier = Some(b);
        }
        assert!({
            let mut draft = sdk.begin_draft();
            draft
                .batch(draft.source(), |e| {
                    e.replace_transform(changed)?;
                    e.replace_scene_binding(binding.clone())
                })
                .and_then(|value| {
                    let prepared = draft.prepare("invalid")?;
                    sdk.publish(prepared).map(|receipt| (value, receipt))
                })
        }
        .is_err());
        assert_eq!(sdk.version(), version);
        assert_eq!(
            sdk.snapshot().document().transform(&id(6)).cloned(),
            Some(original.clone())
        );
        assert_eq!(
            sdk.snapshot().document().scene_binding(&id(10)).cloned(),
            Some(binding.clone())
        );
    }
}

#[test]
fn adding_a_slot_keeps_existing_draw_order_timelines_playable() {
    use zipzi_core::{
        document::MotionClip,
        skeleton::{Bone, DrawOrderKey, SkeletalChannels, SkeletalMotion, Skeleton, Slot},
        state::{skeletal_records_from_import, DocumentState, OwnedDocument},
    };
    use zipzi_sdk::RigEdit;
    let mut skeleton = Skeleton {
        bones: vec![Bone {
            id: id(4),
            name: "head".into(),
            parent_id: None,
            length: 4.,
            inherit: Default::default(),
            setup: Default::default(),
        }],
        ..Default::default()
    };
    skeleton.slots = [5, 6]
        .map(|n| Slot {
            members: Default::default(),
            legacy_attachment_ties: false,
            draw_order: n as i32 - 5,
            id: id(n),
            name: format!("slot{n}"),
            bone_id: id(4),
            color: [1.; 4],
            dark_color: None,
            placeholders: vec![],
            setup_placeholder_id: None,
        })
        .to_vec();
    let motion = MotionClip {
        id: id(9),
        name: "swap".into(),
        duration: 1.,
        fps: 30.,
        looping: false,
        restricted_beziers: false,
        fade_in: Some(0.),
        fade_out: Some(0.),
        track_order: vec![],
        tracks: Default::default(),
        events: Default::default(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: Some(SkeletalMotion {
            binding_name: "swap".into(),
            channels: Arc::new(SkeletalChannels {
                draw_order: vec![
                    DrawOrderKey {
                        mesh_values: Default::default(),
                        id: String::new(),
                        time: 0.,
                        values: [(id(6), 0), (id(5), 1)].into(),
                    },
                    DrawOrderKey {
                        mesh_values: Default::default(),
                        id: String::new(),
                        time: 1.,
                        values: Default::default(),
                    },
                ]
                .into(),
                ..Default::default()
            }),
        }),
    };
    let model = DocumentState::from_owned(OwnedDocument {
        id: id(1),
        parts: vec![Part {
            id: id(2),
            runtime_id: "face".into(),
            ..Default::default()
        }],
        skeletal: skeletal_records_from_import(id(2).into(), skeleton).unwrap(),
        motions: vec![motion],
        ..Default::default()
    })
    .unwrap();
    let mut session =
        AuthoringSession::new(zipzi_sdk::Snapshot::new(model, Default::default()).unwrap());
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |cmd| {
            cmd.edit_rig(RigEdit::CreateSlot {
                id: id(7),
                name: "eyes".into(),
                bone: id(4),
                placeholder: id(8),
            })?;
            cmd.edit_rig(RigEdit::SetSlotOrder {
                slot: id(7),
                index: 0,
            })
        })
        .unwrap();
    session
        .publish(draft.prepare("Add and order eyes").unwrap())
        .unwrap();
    let snapshot = session.snapshot();
    let rig = snapshot.document().rig().unwrap();
    assert_eq!(rig.slots[0].id, id(7));
    let motion = snapshot.document().skeletal_motion_by_name("swap").unwrap();
    let keys = &motion.skeletal.as_ref().unwrap().channels.draw_order.keys;
    assert_eq!(keys[0].values, [(id(6), 0), (id(5), 1)].into());
    assert!(keys[1].values.is_empty());

    let (_, change) = crate::support::prepared(&session, |cmd| {
        cmd.edit_rig(RigEdit::RemoveSlot { slot: id(7) })
    })
    .unwrap();
    session.publish(change).unwrap();
    let motion = session
        .snapshot()
        .document()
        .skeletal_motion_by_name("swap")
        .unwrap();
    let keys = &motion.skeletal.as_ref().unwrap().channels.draw_order.keys;
    assert_eq!(keys[0].values, [(id(6), 0), (id(5), 1)].into());
    assert!(keys[1].values.is_empty());
}

#[test]
fn constraint_workflow_creation_is_ordered_atomic_and_persistent() {
    use zipzi_core::skeleton::{Bone, ConstraintKind, RigConstraint};
    use zipzi_sdk::RigEdit;

    let mut sdk = session();
    let constraint = |n, target, bones: &[u32]| RigConstraint {
        id: id(n),
        name: format!("IK {n}"),
        kind: ConstraintKind::Ik {
            scale_y: Default::default(),
        },
        target: id(target),
        bones: bones.iter().map(|n| id(*n)).collect(),
        skin_required: false,
        globals: Vec::new(),
        setup: Default::default(),
        legacy_spine_42: false,
    };
    let create = |constraint| RigEdit::CreateConstraint { constraint };
    let (_, change) = crate::support::prepared(&sdk, |cmd| {
        cmd.create_part(Part {
            id: id(4),
            runtime_id: "actor".into(),
            name: "Actor".into(),
            ..Default::default()
        })?;
        for (n, parent) in [(30, None), (31, Some(30)), (32, None)] {
            cmd.create_bone(
                id(4).into(),
                Bone {
                    id: id(n),
                    name: format!("Bone {n}"),
                    parent_id: parent.map(id),
                    length: 5.,
                    setup: Default::default(),
                    inherit: Default::default(),
                },
            )?;
        }
        cmd.edit_rig(create(constraint(40, 32, &[30, 31])))
    })
    .unwrap();
    sdk.publish(change).unwrap();
    for (c, code) in [
        (constraint(40, 32, &[30]), "DUPLICATE_ID"),
        (constraint(41, 31, &[30]), "INVALID_CONSTRAINT"),
        (constraint(41, 32, &[31, 30]), "INVALID_CONSTRAINT"),
        (constraint(41, 32, &[30, 30]), "INVALID_CONSTRAINT"),
        (constraint(41, 32, &[]), "INVALID_CONSTRAINT"),
    ] {
        let before = sdk.snapshot().content_id();
        let error = crate::support::prepared(&sdk, |cmd| cmd.edit_rig(create(c))).unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(before, sdk.snapshot().content_id());
    }
    let (_, change) =
        crate::support::prepared(&sdk, |cmd| cmd.edit_rig(create(constraint(41, 32, &[31]))))
            .unwrap();
    sdk.publish(change).unwrap();
    let reopened = crate::support::roundtrip(sdk.snapshot());
    assert_eq!(
        reopened.document().skeletal_constraint_order(),
        [id(40), id(41)]
    );
    assert_eq!(reopened.document().rig(), sdk.snapshot().document().rig());
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(
        sdk.snapshot().document().skeletal_constraint_order(),
        [id(40)]
    );
    sdk.redo(sdk.version()).unwrap();
    assert_eq!(sdk.snapshot().document().rig(), reopened.document().rig());
    let (_, change) = crate::support::prepared(&sdk, |c| {
        c.edit_rig(RigEdit::MoveConstraint {
            id: id(41),
            index: 0,
        })
    })
    .unwrap();
    sdk.publish(change).unwrap();
    assert_eq!(
        crate::support::roundtrip(sdk.snapshot())
            .document()
            .skeletal_constraint_order(),
        [id(41), id(40)]
    );
    let (_, change) = crate::support::prepared(&sdk, |c| {
        c.edit_rig(RigEdit::RemoveConstraint {
            id: id(41),
            remove_references: false,
        })
    })
    .unwrap();
    sdk.publish(change).unwrap();
    assert_eq!(
        sdk.snapshot().document().skeletal_constraint_order(),
        [id(40)]
    );
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(
        sdk.snapshot().document().skeletal_constraint_order(),
        [id(41), id(40)]
    );
}

#[test]
fn rig_edits_publish_only_changed_slot_skin_and_control_records() {
    use zipzi_core::skeleton::{Bone, ControlKind, ControlShape};
    use zipzi_core::state::{RecordChange, RecordDomain, RecordWrite, RootDomain};
    use zipzi_sdk::{RigEdit, SkinMappingTarget};

    let mut sdk = session();
    let publish = |sdk: &mut zipzi_sdk::AuthoringSession, edit| {
        let (_, change) =
            crate::support::prepared(sdk, |commands| commands.edit_rig(edit)).unwrap();
        sdk.publish(change).unwrap()
    };
    let (_, change) = crate::support::prepared(&sdk, |commands| {
        commands.create_part(Part {
            id: id(4),
            name: "Actor".into(),
            runtime_id: "actor".into(),
            ..Default::default()
        })?;
        commands.create_bone(
            id(4).into(),
            Bone {
                id: id(30),
                name: "Root".into(),
                parent_id: None,
                length: 1.,
                setup: Default::default(),
                inherit: Default::default(),
            },
        )?;
        commands.edit_rig(RigEdit::CreateSlot {
            id: id(31),
            bone: id(30),
            placeholder: id(32),
            name: "Control".into(),
        })?;
        commands.edit_rig(RigEdit::CreateSkin {
            id: id(33),
            name: "Default".into(),
        })?;
        commands.edit_rig(RigEdit::CreateSkin {
            id: id(34),
            name: "Alt".into(),
        })?;
        commands.edit_rig(RigEdit::CreateControlShape {
            id: id(35),
            name: "Point".into(),
            slot: id(31),
            shape: ControlShape {
                vertex_ids: vec![27],
                skinning: None,
                kind: ControlKind::Point { rotation: 10. },
                vertices: vec![Vec2::new(2., 3.)],
            },
            weights: None,
        })
    })
    .unwrap();
    sdk.publish(change).unwrap();

    let assert_record = |receipt: &zipzi_sdk::Publication, domain, n| {
        assert_eq!(
            receipt.writes.records(),
            [RecordWrite {
                domain,
                id: id(n),
                change: RecordChange::Replaced
            }]
        );
        assert!(!receipt.writes.root_changed(RootDomain::SkinSettings));
    };
    let color = [0.5, 1., 0.25, 1.];
    let set_color = || RigEdit::SetSlotColor {
        slot: id(31),
        color,
    };
    assert_record(&publish(&mut sdk, set_color()), RecordDomain::Slot, 31);
    let same = publish(&mut sdk, set_color());
    assert!(same.writes.is_empty());
    let set_dark = |color| RigEdit::SetSlotDarkColor {
        slot: id(31),
        color,
    };
    assert_record(
        &publish(&mut sdk, set_dark(Some([0.25, 0.5, 0.75]))),
        RecordDomain::Slot,
        31,
    );
    assert!(publish(&mut sdk, set_dark(Some([0.25, 0.5, 0.75])))
        .writes
        .is_empty());
    assert_eq!(
        sdk.snapshot().document().slot(&id(31)).unwrap().dark_color,
        Some([0.25, 0.5, 0.75])
    );
    assert_eq!(
        crate::support::prepared(&sdk, |c| c.edit_rig(set_dark(Some([1.5, 0., 0.]))))
            .unwrap_err()
            .code,
        "INVALID_RIG"
    );
    assert_record(&publish(&mut sdk, set_dark(None)), RecordDomain::Slot, 31);
    assert_eq!(
        sdk.snapshot().document().slot(&id(31)).unwrap().dark_color,
        None
    );
    assert_record(
        &publish(
            &mut sdk,
            RigEdit::SetSkinActivation {
                skin: id(34),
                bones: vec![id(30)],
                constraints: vec![],
            },
        ),
        RecordDomain::Skin,
        34,
    );
    let map = |target| RigEdit::SetSkinMapping {
        skin: id(34),
        slot: id(31),
        placeholder: id(32),
        target,
        enable_mesh: false,
    };
    let err = crate::support::prepared(&sdk, |commands| {
        commands.edit_rig(map(Some(SkinMappingTarget::Mesh(id(35)))))
    })
    .unwrap_err();
    assert_eq!(err.code, "MISSING_MESH");
    assert_record(
        &publish(&mut sdk, map(Some(SkinMappingTarget::Control(id(35))))),
        RecordDomain::Skin,
        34,
    );
    let shape = ControlShape {
        vertex_ids: vec![27],
        skinning: None,
        kind: ControlKind::Point { rotation: 20. },
        vertices: vec![Vec2::new(4., 5.)],
    };
    assert_record(
        &publish(
            &mut sdk,
            RigEdit::PutControlShape {
                control: id(35),
                shape: shape.clone(),
                weights: None,
            },
        ),
        RecordDomain::Slot,
        31,
    );
    let setup = publish(
        &mut sdk,
        RigEdit::SetSetupSkins {
            skins: vec![id(34)],
        },
    );
    assert!(
        setup.writes.records().is_empty() && setup.writes.root_changed(RootDomain::SkinSettings)
    );

    let reopened = crate::support::roundtrip(sdk.snapshot());
    let state = reopened.document();
    assert_eq!(state.rig(), sdk.snapshot().document().rig());
    assert_eq!(state.slot(&id(31)).unwrap().color, color);
    assert_eq!(state.control_shape(&id(35)), Some(&shape));
    assert_eq!(
        state.skin_record(&id(34)).unwrap().bones.as_deref(),
        Some([id(30)].as_slice())
    );
    let before = sdk.snapshot().content_id();
    let err = crate::support::prepared(&sdk, |commands| {
        commands.edit_rig(RigEdit::RemoveControlShape { control: id(35) })
    })
    .unwrap_err();
    assert_eq!(err.code, "CONTROL_ATTACHMENT_IN_USE");
    assert_eq!(sdk.snapshot().content_id(), before);

    let (_, change) = crate::support::prepared(&sdk, |commands| {
        commands.edit_rig(map(None))?;
        commands.edit_rig(RigEdit::RemoveControlShape { control: id(35) })?;
        commands.edit_rig(RigEdit::RemoveSlot { slot: id(31) })?;
        commands.edit_rig(RigEdit::SetSetupSkins { skins: vec![] })?;
        commands.edit_rig(RigEdit::RemoveSkin { skin: id(34) })
    })
    .unwrap();
    let receipt = sdk.publish(change).unwrap();
    assert_eq!(
        receipt
            .writes
            .records()
            .iter()
            .map(|r| (r.domain, r.change))
            .collect::<Vec<_>>(),
        [
            (RecordDomain::Slot, RecordChange::Deleted),
            (RecordDomain::Skin, RecordChange::Deleted),
        ]
    );
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(sdk.snapshot().content_id(), before);
}
