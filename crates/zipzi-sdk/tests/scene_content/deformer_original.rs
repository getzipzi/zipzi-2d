use super::*;

fn create(s: &mut AuthoringSession, n: u32, parent: Option<u32>) {
    let plan = crate::support::prepared(&s, |candidate_commands| {
        candidate_commands.edit_scene(
            SceneEdit::Create {
                id: id(n),
                name: "Warp".into(),
                object: SceneCreate::Warp {
                    bounds: Some([4., 6., 44., 36.]),
                },
                part_id: None,
                parent_id: parent.map(id),
                before: None,
                deformation_before: None,
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    s.publish(plan.1).unwrap();
}
fn original(s: &AuthoringSession, n: u32) -> DeformerOriginal {
    let model = s.snapshot().document();
    model
        .transform(&id(n))
        .and_then(|t| t.original_shape.clone())
        .or_else(|| {
            model
                .bone(&id(n))
                .and_then(|b| b.original_shape.as_deref().cloned())
        })
        .unwrap()
}
fn apply(
    s: &mut AuthoringSession,
    n: u32,
    target: OriginalShapeTarget,
    action: DeformerOriginalAction,
) {
    run(
        s,
        E::DeformerOriginal {
            transform_id: id(n),
            target,
            action,
            context: Default::default(),
        },
    );
}
fn offset(s: &mut AuthoringSession, n: u32, dx: f32) {
    let mut t = s.snapshot().document().transform(&id(n)).unwrap().clone();
    for p in &mut t.warp.points {
        p.x += dx;
    }
    s.edit("Move", |e| e.replace_transform(t)).unwrap();
}
fn bind(s: &mut AuthoringSession, n: u32, b: u32) {
    let grid = &s.snapshot().document().transform(&id(n)).unwrap().warp;
    let (grid_rows, grid_columns) = (grid.rows, grid.columns);
    let points = s
        .snapshot()
        .document()
        .transform(&id(n))
        .unwrap()
        .warp
        .points
        .clone();
    s.edit("First keys", |e| {
        if e.read_document().unwrap().parameter(&id(100)).is_none() {
            e.create_parameter(Parameter {
                id: id(100),
                ..Default::default()
            })?;
        }
        e.create_scene_binding(SceneBinding {
            id: id(b),
            axes: vec![BindingAxis::new(id(100), vec![-1., 1.])],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                id(n),
                grid_rows,
                grid_columns,
                [-1., 1.].iter().map(|&v| {
                    (
                        zipzi_core::WarpShape {
                            positions: points.iter().map(|p| Vec2::new(p.x + v, p.y)).collect(),
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            )),
        })
    })
    .unwrap();
}

#[test]
fn creation_original_is_independent_of_edits_history_and_current_parameter_defaults() {
    let mut s = session();
    create(&mut s, 2, None);
    let record = original(&s, 2);
    assert_eq!(
        record.snapshot.as_ref().unwrap().source,
        DeformerOriginalSource::Created
    );
    let initial = s
        .snapshot()
        .document()
        .transform(&id(2))
        .unwrap()
        .warp
        .clone();
    offset(&mut s, 2, 9.);
    assert_eq!(original(&s, 2), record);
    apply(
        &mut s,
        2,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::Restore {
            allow_resize: false,
        },
    );
    assert_eq!(
        s.snapshot().document().transform(&id(2)).unwrap().warp,
        initial
    );
    assert_eq!(original(&s, 2), record);
    s.undo(s.version()).unwrap();
    assert_ne!(
        s.snapshot().document().transform(&id(2)).unwrap().warp,
        initial
    );
    s.redo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().transform(&id(2)).unwrap().warp,
        initial
    );
}

#[test]
fn first_key_auto_update_happens_once_and_manual_update_disables_it() {
    let mut s = session();
    create(&mut s, 2, None);
    offset(&mut s, 2, 8.);
    let created = original(&s, 2);
    bind(&mut s, 2, 3);
    let first = original(&s, 2);
    assert!(first.first_key_seen);
    assert_eq!(
        first.snapshot.as_ref().unwrap().source,
        DeformerOriginalSource::FirstKey
    );
    assert_ne!(first.snapshot, created.snapshot);
    s.undo(s.version()).unwrap();
    assert_eq!(original(&s, 2), created);
    s.redo(s.version()).unwrap();
    assert_eq!(original(&s, 2), first);
    offset(&mut s, 2, 4.);
    assert_eq!(original(&s, 2), first);
    s.edit("Remove ordinary binding", |e| {
        e.edit_binding_grid(
            BindingGridEdit::Delete { owner: id(3) },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    bind(&mut s, 2, 4);
    assert_eq!(original(&s, 2), first);
    create(&mut s, 8, None);
    offset(&mut s, 8, 12.);
    apply(
        &mut s,
        8,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::Update,
    );
    let manual = original(&s, 8);
    assert!(!manual.auto_update);
    assert_eq!(
        manual.snapshot.as_ref().unwrap().source,
        DeformerOriginalSource::Manual
    );
    bind(&mut s, 8, 9);
    assert_eq!(original(&s, 8).snapshot, manual.snapshot);
    assert!(original(&s, 8).first_key_seen);
    create(&mut s, 10, None);
    let created = original(&s, 10).snapshot;
    apply(
        &mut s,
        10,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::AutoUpdate { enabled: false },
    );
    offset(&mut s, 10, 4.);
    bind(&mut s, 10, 11);
    assert_eq!(original(&s, 10).snapshot, created);
    assert!(original(&s, 10).first_key_seen);
}

#[test]
fn shared_binding_grid_first_axis_updates_the_original_once() {
    let mut s = session();
    create(&mut s, 2, None);
    offset(&mut s, 2, 5.);
    s.edit("Binding shell", |e| {
        e.create_parameter(Parameter {
            id: id(100),
            ..Default::default()
        })?;
        e.edit_binding_grid(
            BindingGridEdit::Create {
                id: id(3),
                target: BindingGridTarget::Scene(id(2)),
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    assert!(!original(&s, 2).first_key_seen);
    s.edit("First axis", |e| {
        e.edit_binding_grid(
            BindingGridEdit::Edit {
                owner: id(3),
                operation: GridOperation::AddAxis {
                    axis: BindingAxis::new(id(100), vec![-1., 1.]),
                },
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    assert!(original(&s, 2).first_key_seen);
    assert_eq!(
        original(&s, 2).snapshot.unwrap().source,
        DeformerOriginalSource::FirstKey
    );
}

#[test]
fn nonlinear_capture_keeps_baked_canvas_shape_but_refuses_unrepresentable_controllers() {
    for controller in [false, true] {
        let mut s = session();
        create(&mut s, 20, None);
        let mut parent = s.snapshot().document().transform(&id(20)).unwrap().clone();
        parent.warp.points[3].x += 7.;
        s.edit("Nonlinear parent", |e| e.replace_transform(parent))
            .unwrap();
        let mut warp = WarpTransform {
            rows: 2,
            columns: 2,
            quad: true,
            bezier: None,
            points: (0..=2)
                .flat_map(|y| (0..=2).map(move |x| Vec2::new(x as f32 * 0.5, y as f32 * 0.5)))
                .collect(),
        };
        if controller {
            warp.bezier = Some(WarpBezier::from_lattice(2, 2, true, &warp.points));
        }
        s.edit("Nested Warp", |e| {
            crate::support::insert_transform(
                e,
                Transform {
                    id: id(2),
                    parent_id: SpaceParentId::warp(id(20)),
                    warp: warp,
                    ..Default::default()
                },
            )
        })
        .unwrap();
        let record = original(&s, 2);
        let DeformerOriginalShape::Warp {
            warp: saved,
            controller_canvas_exact,
        } = &record.snapshot.as_ref().unwrap().shape
        else {
            panic!()
        };
        assert!(!controller_canvas_exact);
        let plan = crate::support::prepared(&s, |candidate_commands| {
            candidate_commands.edit_scene(
                SceneEdit::Reparent {
                    edit: ReparentEdit::keep_local(vec![id(2)], String::new()),
                },
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        s.publish(plan.1).unwrap();
        let plan = crate::support::prepared(&s, |candidate_commands| {
            candidate_commands.edit_scene_content(
                E::DeformerOriginal {
                    transform_id: id(2),
                    target: OriginalShapeTarget::Base,
                    action: DeformerOriginalAction::Restore {
                        allow_resize: false,
                    },
                    context: Default::default(),
                },
                Default::default(),
                &Default::default(),
            )
        });
        if controller {
            assert!(plan.is_err());
        } else {
            s.publish(plan.unwrap().1).unwrap();
            assert_eq!(
                s.snapshot()
                    .document()
                    .transform(&id(2))
                    .unwrap()
                    .warp
                    .points,
                saved.points
            );
        }
    }
}

#[test]
fn restore_under_changed_bone_parent_keeps_its_current_pose_and_uses_canvas_coordinates() {
    let mut s = session();
    create(&mut s, 2, None);
    let record = original(&s, 2);
    let DeformerOriginalShape::Warp { warp: canvas, .. } = &record.snapshot.as_ref().unwrap().shape
    else {
        panic!()
    };
    s.edit("Parent", |e| {
        e.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: id(3),
                base_angle: 11.,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: 12.,
                    y: 9.,
                    rotation: 27.,
                    scale_x: 1.7,
                    scale_y: 1.7,
                    ..Default::default()
                },
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
        )
    })
    .unwrap();
    let plan = crate::support::prepared(&s, |candidate_commands| {
        candidate_commands.edit_scene(
            SceneEdit::Reparent {
                edit: ReparentEdit::keep_local(vec![id(2)], id(3)),
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    s.publish(plan.1).unwrap();
    let parent = s.snapshot().document().bone(&id(3)).unwrap().clone();
    apply(
        &mut s,
        2,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::Restore {
            allow_resize: false,
        },
    );
    let mut frame = DrawableFrame::default();
    assert!(zipzi_core::evaluation::evaluate_frame_including_hidden(
        s.snapshot().document(),
        &Default::default(),
        &mut frame
    )
    .is_ok());
    let restored = &frame
        .deformers
        .iter()
        .find(|d| d.id == id(2))
        .unwrap()
        .points;
    for (a, b) in canvas.points.iter().zip(restored) {
        assert!((a.x - b.x).hypot(a.y - b.y) < 0.0001);
    }
    assert_eq!(s.snapshot().document().bone(&id(3)), Some(&parent));
    assert_eq!(original(&s, 2), record);
}

#[test]
fn ordinary_restore_changes_only_the_explicit_stored_shape() {
    let mut s = session();
    create(&mut s, 2, None);
    bind(&mut s, 2, 3);
    let base = s.snapshot().document().transform(&id(2)).unwrap().clone();
    let binding = s
        .snapshot()
        .document()
        .scene_binding(&id(3))
        .unwrap()
        .clone();
    let keyforms = binding.track.properties().unwrap().lattices().unwrap();
    let target = OriginalShapeTarget::Ordinary {
        samples: [(
            id(3),
            function::GridLayout::new(&binding.axes)
                .sample_ids(0)
                .unwrap(),
        )]
        .into(),
    };
    let other = keyforms[1].clone();
    apply(
        &mut s,
        2,
        target,
        DeformerOriginalAction::Restore {
            allow_resize: false,
        },
    );
    assert_eq!(s.snapshot().document().transform(&id(2)), Some(&base));
    let keyforms = s
        .snapshot()
        .document()
        .scene_binding(&id(3))
        .unwrap()
        .track
        .properties()
        .unwrap()
        .lattices()
        .unwrap();
    assert_eq!(keyforms[1], other);
    assert_eq!(keyforms[0].positions, base.warp.points);
}

#[test]
fn topology_restore_requires_review_and_resamples_every_stored_shape_and_controller_atomically() {
    let mut s = session();
    create(&mut s, 2, None);
    run(
        &mut s,
        E::ResizeWarp {
            transform_id: id(2),
            rows: 1,
            columns: 1,
            quad: false,
        },
    );
    run(
        &mut s,
        E::WarpAuthoring {
            transform_id: id(2),
            settings: WarpAuthoringSettings {
                bezier_grid: Some(WarpBezierGrid {
                    rows: 1,
                    columns: 1,
                }),
                ..Default::default()
            },
        },
    );
    run(
        &mut s,
        E::WarpShape {
            transform_id: id(2),
            target: ShapeTarget::Base,
            action: WarpShapeAction::ResetController,
        },
    );
    apply(
        &mut s,
        2,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::Update,
    );
    let saved = original(&s, 2);
    bind(&mut s, 2, 3);
    s.edit("Blend", |e| {
        e.create_parameter(Parameter {
            id: id(101),
            kind: ParameterKind::BlendShape,
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        e.edit_blend_shape(
            zipzi_sdk::BlendAuthoringEdit::CreateTable {
                table: BlendShapeKeyTable {
                    id: id(102),
                    parameter_id: id(101),
                    keys: vec![0., 1.],
                    base_key_idx: 0,
                    samples: vec![],
                    base_sample_id: String::new(),
                },
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())?;
        {
            let binding = BlendShapeBinding {
                constraint_mix: Default::default(),
                id: id(103),
                target_id: id(2),
                target_kind: BlendShapeTargetKind::Warp,
                key_table_id: id(102),
                constraint_ids: vec![],
                keyforms: DeltaKeyforms::Warp(vec![
                    DeltaWarpKeyform {
                        points: vec![Vec2::default(); 4],
                        ..Default::default()
                    },
                    DeltaWarpKeyform {
                        points: vec![Vec2::new(2., 3.); 4],
                        ..Default::default()
                    },
                ]),
            };
            e.edit_blend_shape(
                zipzi_sdk::BlendAuthoringEdit::CreateBinding {
                    id: binding.id.clone(),
                    target_id: binding.target_id.clone(),
                    target_kind: binding.target_kind,
                    key_table_id: binding.key_table_id.clone(),
                },
                Default::default(),
                &Default::default(),
            )?;
            e.replace_blend_binding(binding)
        }
    })
    .unwrap();
    run(
        &mut s,
        E::ResizeWarp {
            transform_id: id(2),
            rows: 4,
            columns: 3,
            quad: true,
        },
    );
    run(
        &mut s,
        E::WarpAuthoring {
            transform_id: id(2),
            settings: WarpAuthoringSettings {
                bezier_grid: Some(WarpBezierGrid {
                    rows: 2,
                    columns: 2,
                }),
                ..Default::default()
            },
        },
    );
    let before = s.snapshot().document().clone();
    let version = s.version();
    assert!(
        crate::support::prepared(&s, |candidate_commands| candidate_commands
            .edit_scene_content(
                E::DeformerOriginal {
                    transform_id: id(2),
                    target: OriginalShapeTarget::Base,
                    action: DeformerOriginalAction::Restore {
                        allow_resize: false
                    },
                    context: Default::default()
                },
                Default::default(),
                &Default::default()
            ))
        .is_err()
    );
    assert_eq!(s.snapshot().content_id(), before.content_id());
    assert_eq!(s.version(), version);
    let plan = crate::support::prepared(&s, |candidate_commands| {
        candidate_commands.edit_scene_content(
            E::DeformerOriginal {
                transform_id: id(2),
                target: OriginalShapeTarget::Base,
                action: DeformerOriginalAction::Restore { allow_resize: true },
                context: Default::default(),
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    assert!(plan.0.report.resampled_shapes >= 5);
    s.publish(plan.1).unwrap();
    let warp = &s.snapshot().document().transform(&id(2)).unwrap().warp;
    assert_eq!((warp.rows, warp.columns), (1, 1));
    assert_eq!(warp.bezier.as_ref().unwrap().rows, 1);
    let keyforms = s
        .snapshot()
        .document()
        .scene_binding(&id(3))
        .unwrap()
        .track
        .properties()
        .unwrap()
        .lattices()
        .unwrap();
    assert!(keyforms.iter().all(|f| f.positions.len() == 4));
    let DeltaKeyforms::Warp(forms) = &s
        .snapshot()
        .document()
        .blend_binding(&id(103))
        .unwrap()
        .keyforms
    else {
        panic!()
    };
    assert!(forms.iter().all(|f| f.points.len() == 4));
    assert!(forms[1].points.iter().all(|p| *p == Vec2::new(2., 3.)));
    assert_eq!(original(&s, 2).snapshot, saved.snapshot);
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().content_id(), before.content_id());
    lock(&mut s, &id(3));
    assert!(
        crate::support::prepared(&s, |candidate_commands| candidate_commands
            .edit_scene_content(
                E::DeformerOriginal {
                    transform_id: id(2),
                    target: OriginalShapeTarget::Base,
                    action: DeformerOriginalAction::Restore { allow_resize: true },
                    context: Default::default()
                },
                Default::default(),
                &Default::default()
            ))
        .is_err()
    );
}

#[test]
fn bone_original_retains_f64_origin_and_restores_against_the_current_reference_angle() {
    let mut s = session();
    let origin = PreciseVec2::new(12.1234567890123, 4.987654321098);
    s.edit("Rotation", |e| {
        e.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: id(2),
                base_angle: 17.,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: f64::from((origin).x),
                    y: f64::from((origin).y),
                    rotation: 721.25,
                    scale_x: 0.75,
                    scale_y: 0.75,
                    reflect_x: true,
                    ..Default::default()
                },
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
        )
    })
    .unwrap();
    let record = original(&s, 2);
    let mut t = s.snapshot().document().bone(&id(2)).unwrap().clone();
    let captured = t.original_shape.clone().unwrap();
    t.base_angle = 37.;
    t.setup.rotation = -49.;
    t.setup.x = 20.;
    t.setup.y = 30.;
    s.edit("Change pose and reference", |e| e.set_bone_definition(t))
        .unwrap();
    apply(
        &mut s,
        2,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::Restore {
            allow_resize: false,
        },
    );
    let r = s.snapshot().document().bone(&id(2)).unwrap();
    assert_eq!(PreciseVec2::new(r.setup.x, r.setup.y), origin);
    assert_eq!(r.base_angle, 37.);
    assert_eq!(r.setup.rotation, 701.25);
    assert!(std::sync::Arc::ptr_eq(
        r.original_shape.as_ref().unwrap(),
        &captured
    ));
    assert!(r.setup.reflect_x);
    assert_eq!(original(&s, 2), record);
}

#[test]
fn native_save_reopen_duplicate_and_history_retain_independent_canvas_originals() {
    let mut s = session();
    create(&mut s, 2, None);
    offset(&mut s, 2, 6.);
    apply(
        &mut s,
        2,
        OriginalShapeTarget::Base,
        DeformerOriginalAction::Update,
    );
    let record = original(&s, 2);
    let directory = std::env::temp_dir().join(format!("zipzi-original-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let mut reopened = AuthoringSession::new(crate::support::roundtrip(s.snapshot()));
    assert_eq!(original(&reopened, 2), record);
    let plan = crate::support::prepared(&reopened, |c| {
        c.edit_scene(
            SceneEdit::Duplicate {
                ids: vec![id(2)],
                scope: SceneCopyScope::Selected,
                destination: None,
                before: None,
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    let copied = plan.0.copied_ids[&id(2)].clone();
    reopened.publish(plan.1).unwrap();
    assert_eq!(
        reopened
            .snapshot()
            .document()
            .transform(&copied)
            .unwrap()
            .original_shape
            .as_ref(),
        Some(&record)
    );
    reopened.undo(reopened.version()).unwrap();
    assert!(reopened.snapshot().document().transform(&copied).is_none());
    reopened.redo(reopened.version()).unwrap();
    assert_eq!(
        reopened
            .snapshot()
            .document()
            .transform(&copied)
            .unwrap()
            .original_shape
            .as_ref(),
        Some(&record)
    );
    drop(reopened);
    drop(s);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn creation_and_first_key_capture_the_frozen_authoring_parent_pose() {
    let mut s = session();
    s.edit("Driven parent", |e| {
        e.create_parameter(Parameter {
            id: id(30),
            ..Default::default()
        })?;
        e.create_bone(
            None,
            skeleton::Bone {
                id: id(20),
                ..Default::default()
            },
        )?;
        e.create_scene_binding(SceneBinding {
            id: id(21),
            axes: vec![BindingAxis::new(id(30), vec![-1., 1.])],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::uniform_bone(
                id(20),
                &[-1., 1.]
                    .iter()
                    .map(|&v| zipzi_core::skeleton::BoneLocal {
                        rotation: v * 45.,
                        ..Default::default()
                    })
                    .collect::<Vec<_>>(),
            )),
        })
    })
    .unwrap();
    let values = std::collections::HashMap::from([(id(30), 0.)]);

    create(&mut s, 2, Some(20));
    let compare = |s: &AuthoringSession| {
        let record = original(s, 2);
        let DeformerOriginalShape::Warp { warp, .. } = &record.snapshot.as_ref().unwrap().shape
        else {
            panic!()
        };
        let mut frame = DrawableFrame::default();
        assert!(zipzi_core::evaluation::evaluate_frame_including_hidden(
            s.snapshot().document(),
            &values,
            &mut frame
        )
        .is_ok());
        let points = &frame
            .deformers
            .iter()
            .find(|d| d.id == id(2))
            .unwrap()
            .points;
        for (a, b) in warp.points.iter().zip(points) {
            assert!((a.x - b.x).hypot(a.y - b.y) < 0.0001);
        }
    };
    compare(&s);
    offset(&mut s, 2, 3.);
    bind(&mut s, 2, 3);
    compare(&s);
}

#[test]
fn nonlinear_or_singular_current_parent_missing_record_type_changes_and_blends_refuse_atomically() {
    for case in ["nonlinear", "singular", "missing", "type", "blend"] {
        let mut s = session();
        create(&mut s, 2, None);
        let mut parent = None;
        if case == "nonlinear" || case == "singular" {
            create(&mut s, 3, None);
            let mut t = s.snapshot().document().transform(&id(3)).unwrap().clone();
            if case == "nonlinear" {
                t.warp.points[3].x += 4.;
            } else {
                for p in &mut t.warp.points {
                    p.y = 0.;
                }
            }
            s.edit("Parent map", |e| e.replace_transform(t)).unwrap();
            parent = Some(id(3));
        }
        let mut t = s.snapshot().document().transform(&id(2)).unwrap().clone();
        t.parent_id = parent.map(SpaceParentId::Warp);
        if case == "missing" {
            t.original_shape = None;
        }
        if case == "type" {
            t.original_shape
                .as_mut()
                .unwrap()
                .snapshot
                .as_mut()
                .unwrap()
                .shape = DeformerOriginalShape::Bone {
                pose: Default::default(),
            };
        }
        s.edit("Context change", |e| e.replace_transform(t))
            .unwrap();
        let before = s.snapshot().document().clone();
        let history = s.history_state();
        let version = s.version();
        let target = if case == "blend" {
            // Displacement requests have no representation in the original
            // target contract. An unrelated key table cannot pass as a group.
            let blend = ShapeTarget::Blend {
                binding_id: id(9),
                sample_id: id(10),
            };
            assert!(serde_json::from_value::<OriginalShapeTarget>(
                serde_json::to_value(blend).unwrap()
            )
            .is_err());
            OriginalShapeTarget::Ordinary {
                samples: [(id(9), vec![id(10)])].into(),
            }
        } else {
            OriginalShapeTarget::Base
        };
        assert!(
            crate::support::prepared(&s, |candidate_commands| candidate_commands
                .edit_scene_content(
                    E::DeformerOriginal {
                        transform_id: id(2),
                        target,
                        action: DeformerOriginalAction::Restore {
                            allow_resize: false
                        },
                        context: Default::default()
                    },
                    Default::default(),
                    &Default::default()
                ))
            .is_err(),
            "{case}"
        );
        assert_eq!(s.snapshot().content_id(), before.content_id());
        assert_eq!(s.history_state(), history);
        assert_eq!(s.version(), version);
    }
}

fn original_sample(s: &AuthoringSession, binding: u32, index: usize) -> Vec<String> {
    let group = s.snapshot().document().scene_binding(&id(binding)).unwrap();
    function::GridLayout::new(&group.axes)
        .sample_ids(index)
        .unwrap()
}

#[test]
fn split_bone_original_uses_all_geometry_groups_without_changing_other_keys_or_appearance() {
    use skeleton::{Bone, BoneChannel as C, BoneLocal};
    let mut s = session();
    let setup = BoneLocal {
        x: 50.,
        y: 100.,
        rotation: 99.,
        ..Default::default()
    };
    let x = 1.123456789012;
    let y = 2.000000000007;
    s.edit("Independent groups", |e| {
        e.create_bone(
            None,
            Bone {
                id: id(2),
                setup,
                ..Default::default()
            },
        )?;
        for (b, keys, values, channels) in [
            (
                3,
                vec![-1., 1.],
                vec![BoneLocal { x, ..setup }, BoneLocal { x: 10., ..setup }],
                vec![C::X],
            ),
            (
                4,
                vec![-1., 0., 1.],
                vec![
                    BoneLocal { y: 11., ..setup },
                    BoneLocal {
                        y,
                        reflect_y: true,
                        ..setup
                    },
                    BoneLocal { y: 33., ..setup },
                ],
                vec![C::Y, C::ReflectY],
            ),
            (
                5,
                vec![-1., 1.],
                vec![
                    setup,
                    BoneLocal {
                        appearance: Appearance {
                            opacity: 0.33,
                            ..Default::default()
                        },
                        ..setup
                    },
                ],
                vec![C::Opacity],
            ),
        ] {
            e.create_parameter(Parameter {
                id: id(100 + b),
                ..Default::default()
            })?;
            e.create_scene_binding(SceneBinding {
                id: id(b),
                axes: vec![BindingAxis::new(id(100 + b), keys)],
                track: SceneTrack::Properties(ShapeSamples::bone(id(2), false, &channels, &values)),
            })?;
        }
        Ok(())
    })
    .unwrap();
    let target = |s: &AuthoringSession, i, j| OriginalShapeTarget::Ordinary {
        samples: [
            (id(3), original_sample(s, 3, i)),
            (id(4), original_sample(s, 4, j)),
        ]
        .into(),
    };
    let capture = target(&s, 0, 1);
    apply(&mut s, 2, capture, DeformerOriginalAction::Update);
    let saved = original(&s, 2);
    let DeformerOriginalShape::Bone { pose } = &saved.snapshot.as_ref().unwrap().shape else {
        panic!()
    };
    assert_eq!(
        *pose,
        BoneLocal {
            x,
            y,
            reflect_y: true,
            ..setup
        }
    );
    let mut edited = s.snapshot().document().bone(&id(2)).unwrap().clone();
    edited.setup.rotation = 13.;
    edited.setup.appearance.opacity = 0.9;
    s.edit("Unsampled rotation", |e| e.set_bone_definition(edited))
        .unwrap();
    let before = s.snapshot().document().clone();
    let edit = target(&s, 1, 2);
    let restore = DeformerOriginalAction::Restore {
        allow_resize: false,
    };
    let reject = |s: &AuthoringSession, target| {
        let v = s.version();
        let history = s.history_state();
        let content = s.snapshot().content_id();
        let result = crate::support::prepared(s, |e| {
            e.edit_scene_content(
                E::DeformerOriginal {
                    transform_id: id(2),
                    target,
                    action: restore,
                    context: Default::default(),
                },
                Default::default(),
                &Default::default(),
            )
        });
        assert!(result.is_err());
        assert_eq!(s.version(), v);
        assert_eq!(s.history_state(), history);
        assert_eq!(s.snapshot().content_id(), content);
    };
    for invalid in 0..3 {
        let OriginalShapeTarget::Ordinary { mut samples } = edit.clone() else {
            panic!()
        };
        match invalid {
            0 => {
                samples.remove(&id(3));
            }
            1 => {
                samples.insert(id(4), vec![id(999)]);
            }
            _ => {
                samples.insert(id(5), original_sample(&s, 5, 0));
            }
        }
        reject(&s, OriginalShapeTarget::Ordinary { samples });
    }
    apply(&mut s, 2, edit.clone(), restore);
    let after = s.snapshot().document();
    let restored = after.bone(&id(2)).unwrap().setup;
    assert_eq!(
        restored,
        BoneLocal {
            appearance: Appearance {
                opacity: 0.9,
                ..Default::default()
            },
            ..setup
        }
    );
    assert_eq!(after.scene_binding(&id(5)), before.scene_binding(&id(5)));
    for (b, slot) in [(3, 1), (4, 2)] {
        let group = after
            .scene_binding(&id(b))
            .unwrap()
            .track
            .properties()
            .unwrap();
        let old = before
            .scene_binding(&id(b))
            .unwrap()
            .track
            .properties()
            .unwrap();
        let mut expected = old.clone();
        expected.write_bone_geometry(slot, *pose).unwrap();
        assert_eq!(*group, expected);
    }
    let after = after.content_id();
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().content_id(), before.content_id());
    s.redo(s.version()).unwrap();
    assert_eq!(s.snapshot().content_id(), after);
    s.undo(s.version()).unwrap();
    lock(&mut s, &id(4));
    reject(&s, edit);
}

#[test]
fn warp_color_keys_do_not_capture_the_first_geometry_key_or_participate_in_restore() {
    let mut s = session();
    create(&mut s, 2, None);
    let created = original(&s, 2);
    offset(&mut s, 2, 5.);
    let warp = s
        .snapshot()
        .document()
        .transform(&id(2))
        .unwrap()
        .warp
        .clone();
    for b in [3, 4] {
        let mut fields = ShapeSamples::warp(
            id(2),
            warp.rows,
            warp.columns,
            [0.1, 0.8].map(|opacity| {
                (
                    WarpShape {
                        positions: warp
                            .points
                            .iter()
                            .map(|p| Vec2::new(p.x + 7., p.y))
                            .collect(),
                        bezier: None,
                    },
                    Appearance {
                        opacity,
                        ..Default::default()
                    },
                )
            }),
        );
        fields.domain = b == 4;
        fields
            .ports
            .retain(|field, _| (field == function::WARP_POINTS) == (b == 4));
        fields
            .outputs
            .retain(|field, _| fields.ports.contains_key(field));
        s.edit("New sample group", |e| {
            e.create_parameter(Parameter {
                id: id(100 + b),
                ..Default::default()
            })?;
            e.create_scene_binding(SceneBinding {
                id: id(b),
                axes: vec![BindingAxis::new(id(100 + b), vec![-1., 1.])],
                track: SceneTrack::Properties(fields),
            })
        })
        .unwrap();
        if b == 3 {
            assert_eq!(original(&s, 2), created);
        }
    }
    let saved = original(&s, 2);
    assert!(saved.first_key_seen);
    assert_eq!(
        saved.snapshot.unwrap().source,
        DeformerOriginalSource::FirstKey
    );
    let before = s.snapshot().document().clone();
    let target = OriginalShapeTarget::Ordinary {
        samples: [(id(4), original_sample(&s, 4, 1))].into(),
    };
    apply(
        &mut s,
        2,
        target,
        DeformerOriginalAction::Restore {
            allow_resize: false,
        },
    );
    let after = s.snapshot().document();
    assert_eq!(after.scene_binding(&id(3)), before.scene_binding(&id(3)));
    let shapes = after
        .scene_binding(&id(4))
        .unwrap()
        .track
        .properties()
        .unwrap()
        .lattices()
        .unwrap();
    assert_ne!(shapes[0].positions, warp.points);
    assert_eq!(shapes[1].positions, warp.points);
}
