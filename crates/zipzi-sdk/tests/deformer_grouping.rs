use zipzi_core::document::SceneCollection;
use zipzi_core::document::SceneCreate;
use zipzi_core::document::SceneEdit;
use zipzi_core::{
    BindingAxis, BlendShapeBinding, BlendShapeTargetKind, DeltaBoneKeyform, DeltaKeyforms,
    DeltaWarpKeyform, DrawableFrame, ModelSetup, SceneBinding, Transform, Vec2, WarpTransform,
};
use zipzi_sdk::{AuthoringSession, ReparentContext, ReparentEdit, ReparentStrategy};
#[path = "../../../fixtures/mesh-edit-dependencies.rs"]
mod fixture;
fn setup() -> AuthoringSession {
    let mut s = AuthoringSession::new(
        zipzi_sdk::Snapshot::new(
            zipzi_core::state::DocumentState::new(&fixture::id(1), (ModelSetup::default()).into())
                .unwrap(),
            zipzi_sdk::ResourceView::default(),
        )
        .unwrap(),
    );
    s.edit("Fixture", fixture::install).unwrap();
    s
}
fn creation(id: u32, warp: bool) -> SceneEdit {
    SceneEdit::Create {
        id: fixture::id(id),
        name: "Group".into(),
        object: if warp {
            SceneCreate::Warp { bounds: None }
        } else {
            SceneCreate::Bone { origin: None }
        },
        part_id: None,
        parent_id: None,
        before: None,
        deformation_before: None,
    }
}
fn samples(s: &mut AuthoringSession) -> Vec<DrawableFrame> {
    [0., 0.3, 1.]
        .into_iter()
        .map(|v| {
            let values = [
                (fixture::id(5), v),
                (fixture::id(10), v),
                (fixture::id(20), 1. - v),
            ]
            .into();
            crate::support::frame(s.snapshot(), &values).unwrap()
        })
        .collect()
}
fn same(before: &[DrawableFrame], after: &[DrawableFrame]) {
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(after) {
        assert_eq!(a.drawables.len(), b.drawables.len());
        for a in &a.drawables {
            let b = b.drawables.iter().find(|b| b.id == a.id).unwrap();
            assert_eq!(a.opacity, b.opacity);
            assert_eq!(a.visible, b.visible);
            assert_eq!(a.uvs, b.uvs);
            assert_eq!(a.positions.len(), b.positions.len());
            for (x, y) in a.positions.iter().zip(&b.positions) {
                assert!(
                    (x.x - y.x).hypot(x.y - y.y) < 0.001,
                    "{}: {x:?} != {y:?}",
                    a.id
                );
            }
        }
    }
}

#[test]
fn bone_group_centers_default_pose_content_through_bone_and_warp_parents() {
    for (source, warp_parent) in [(4, false), (3, false), (2, false), (2, true)] {
        let mut s = setup();
        if warp_parent {
            s.edit("Nested rectangular parent", |e| {
                crate::support::insert_transform(
                    e,
                    Transform {
                        id: fixture::id(500),
                        parent_id: zipzi_core::SpaceParentId::bone(fixture::id(3)),
                        warp: WarpTransform {
                            rows: 1,
                            columns: 1,
                            quad: false,
                            bezier: None,
                            points: vec![
                                Vec2::new(10., 20.),
                                Vec2::new(20., 20.),
                                Vec2::new(10., 40.),
                                Vec2::new(20., 40.),
                            ],
                        },
                        ..Default::default()
                    },
                )?;
                e.edit_scene(
                    SceneEdit::Reparent {
                        edit: ReparentEdit::keep_local(vec![fixture::id(2)], fixture::id(500)),
                    },
                    Default::default(),
                    &Default::default(),
                )?;
                Ok(())
            })
            .unwrap();
        }
        let before = samples(&mut s);
        let values = Default::default();
        let current = crate::support::frame(s.snapshot(), &values).unwrap();
        let mesh = current
            .drawables
            .iter()
            .find(|m| m.id == fixture::id(if source == 4 { 4 } else { 2 }))
            .unwrap();
        let bounds = mesh.positions.iter().fold(
            [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ],
            |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)],
        );
        let center = Vec2::new((bounds[0] + bounds[2]) / 2., (bounds[1] + bounds[3]) / 2.);
        let history = {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        };
        let plan = crate::support::prepared(&s, |c| {
            c.group_deformer(
                creation(400, false),
                vec![fixture::id(source)],
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        s.publish(plan.1).unwrap();
        let created = crate::support::frame(s.snapshot(), &values).unwrap();
        let origin = created
            .bones
            .iter()
            .find(|d| d.id == fixture::id(400))
            .unwrap()
            .origin;
        let origin = Vec2::new(origin[0] as f32, origin[1] as f32);
        assert!(
            (origin.x - center.x).hypot(origin.y - center.y) < 0.001,
            "source={source}, warp={warp_parent}: {origin:?} vs {center:?}"
        );
        assert_eq!(
            {
                let history = s.history_state();
                (history.undo_steps, history.redo_steps)
            },
            (history.0 + 1, 0)
        );
        same(&before, &samples(&mut s));
        s.undo(s.version()).unwrap();
        same(&before, &samples(&mut s));
        s.redo(s.version()).unwrap();
        same(&before, &samples(&mut s));
    }
}

#[test]
fn grouping_converts_ordinary_and_blend_channels_of_selected_warp_and_bone() {
    for warp in [false, true] {
        let mut s = setup();
        s.edit("Driven deformers", |e| {
            e.edit_scene(creation(500, true), Default::default(), &Default::default())?;
            let model = e.read_document().unwrap();
            let grid = &model.transform(&fixture::id(500)).unwrap().warp;
            let (rows, columns, point_count) = (grid.rows, grid.columns, grid.points.len());
            e.edit_scene(
                SceneEdit::Reparent {
                    edit: ReparentEdit::keep_local(vec![fixture::id(4)], fixture::id(500)),
                },
                Default::default(),
                &Default::default(),
            )?;
            e.create_scene_binding(SceneBinding {
                id: fixture::id(501),
                axes: vec![BindingAxis {
                    parameter_id: fixture::id(5),
                    keys: vec![0., 1.],
                    ..Default::default()
                }],
                track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                    fixture::id(500),
                    rows,
                    columns,
                    [0., 1.].into_iter().map(|v| {
                        (
                            zipzi_core::WarpShape {
                                positions: (0..=rows)
                                    .flat_map(|row| {
                                        (0..=columns).map(move |column| {
                                            let x = column as f32 / columns as f32;
                                            let y = row as f32 / rows as f32;
                                            Vec2::new(
                                                (10. * (1. - x) + (50. + v) * x) * (1. - y)
                                                    + (9. * (1. - x) + 48. * x) * y,
                                                ((20. + v) * (1. - x) + 21. * x) * (1. - y)
                                                    + (60. * (1. - x) + (63. + v) * x) * y,
                                            )
                                        })
                                    })
                                    .collect(),
                                bezier: None,
                            },
                            Default::default(),
                        )
                    }),
                )),
            })?;
            e.create_scene_binding(SceneBinding {
                id: fixture::id(502),
                axes: vec![BindingAxis {
                    parameter_id: fixture::id(5),
                    keys: vec![0., 1.],
                    ..Default::default()
                }],
                track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::uniform_bone(
                    fixture::id(3),
                    &[0., 1.]
                        .into_iter()
                        .map(|v| zipzi_core::skeleton::BoneLocal {
                            x: f64::from((Vec2::new(13. + v, 9. - v)).x),
                            y: f64::from((Vec2::new(13. + v, 9. - v)).y),
                            rotation: 21. + v * 20.,
                            scale_x: 1.2 + v * 0.2,
                            scale_y: 1.2 + v * 0.2,
                            ..Default::default()
                        })
                        .collect::<Vec<_>>(),
                )),
            })?;
            for (id, target, kind, keyforms) in [
                (
                    503,
                    500,
                    BlendShapeTargetKind::Warp,
                    DeltaKeyforms::Warp(vec![
                        DeltaWarpKeyform {
                            points: vec![Vec2::default(); point_count],
                            ..Default::default()
                        },
                        DeltaWarpKeyform {
                            points: vec![Vec2::new(2., -3.); point_count],
                            ..Default::default()
                        },
                    ]),
                ),
                (
                    504,
                    3,
                    BlendShapeTargetKind::Bone,
                    DeltaKeyforms::Bone(vec![
                        DeltaBoneKeyform::default(),
                        DeltaBoneKeyform {
                            origin: Some(Vec2::new(-2., 3.)),
                            angle: Some(7.),
                            scale: Some(0.1),
                            ..Default::default()
                        },
                    ]),
                ),
            ] {
                {
                    let binding = BlendShapeBinding {
                        constraint_mix: Default::default(),
                        id: fixture::id(id),
                        target_id: fixture::id(target),
                        target_kind: kind,
                        key_table_id: fixture::id(11),
                        constraint_ids: vec![],
                        keyforms,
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
                }?;
            }
            Ok(())
        })
        .unwrap();
        let before = samples(&mut s);
        let plan = crate::support::prepared(&s, |c| {
            c.group_deformer(
                creation(400, warp),
                [500, 3].map(fixture::id).into(),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        s.publish(plan.1).unwrap();
        same(&before, &samples(&mut s));
    }
}
#[test]
fn grouping_preserves_parameter_shapes_blends_nested_selection_and_one_history_step() {
    for warp in [false, true] {
        let mut s = setup();
        let original = s.snapshot().document().clone();
        let history = {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        };
        let before = samples(&mut s);
        let plan = crate::support::prepared(&s, |c| {
            c.group_deformer(
                creation(400, warp),
                [2, 3, 4].map(fixture::id).into(),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        let stale = s.read_snapshot();
        s.publish(plan.1).unwrap();
        assert_eq!(
            s.snapshot()
                .document()
                .mesh(&fixture::id(2))
                .unwrap()
                .parent(),
            fixture::id(3)
        );
        assert_eq!(
            s.snapshot()
                .document()
                .bone(&fixture::id(3))
                .unwrap()
                .parent(),
            fixture::id(400)
        );
        assert_eq!(
            s.snapshot()
                .document()
                .mesh(&fixture::id(4))
                .unwrap()
                .parent(),
            fixture::id(400)
        );
        same(&before, &samples(&mut s));
        assert_eq!(
            {
                let history = s.history_state();
                (history.undo_steps, history.redo_steps)
            },
            (history.0 + 1, 0)
        );
        let after = s.snapshot().document().clone();
        s.undo(s.version()).unwrap();
        assert_eq!(
            s.snapshot().document().mesh(&fixture::id(4)),
            original.mesh(&fixture::id(4))
        );
        assert_eq!(
            s.snapshot().document().bone(&fixture::id(3)),
            original.bone(&fixture::id(3))
        );
        s.redo(s.version()).unwrap();
        assert_eq!(
            s.snapshot().document().binding(&fixture::id(6)),
            after.binding(&fixture::id(6))
        );
        assert_ne!(s.read_snapshot().source, stale.source);
    }
}

#[test]
fn grouping_preserves_the_current_hidden_shape_and_installed_hierarchy() {
    use zipzi_core::evaluation::evaluate_frame_including_hidden;
    use zipzi_core::skeleton::Bone;
    use zipzi_core::SpaceParentId;

    let mut s = super::session();
    super::image(&mut s, &zipzi_sdk::ResourceStore::default(), [255; 4]);
    let snapshot = s.snapshot();
    let mut b = snapshot.document().builder();
    let (part, mesh, root, nested) = (
        super::id(2),
        super::id(3),
        fixture::id(401),
        fixture::id(402),
    );
    for (id, parent) in [(&root, None), (&nested, SpaceParentId::warp(root.clone()))] {
        b.create_transform(Transform {
            id: id.clone(),
            runtime_id: id.clone(),
            part_id: Some(part.clone().into()),
            parent_id: parent,
            ..Default::default()
        })
        .unwrap();
    }
    let mut hidden = b.mesh(&mesh).unwrap().clone();
    hidden.parent_id = SpaceParentId::warp(nested.clone());
    hidden.enabled = false;
    b.replace_mesh(hidden).unwrap();
    for (id, parent_id) in [
        (fixture::id(20), None),
        (fixture::id(21), Some(fixture::id(20))),
    ] {
        b.create_bone(
            Some(part.clone().into()),
            Bone {
                name: id.clone(),
                id,
                parent_id: (Option::<String>::from(parent_id)).map(zipzi_core::SpaceParentId::Bone),
                length: 1.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: Default::default(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let mut hierarchy = b.hierarchy_order().clone();
    hierarchy.skeleton = vec![fixture::id(21), fixture::id(20)];
    b.set_hierarchy_order(hierarchy.clone()).unwrap();
    let base =
        zipzi_sdk::Snapshot::new(b.freeze().unwrap().state, snapshot.resources().clone()).unwrap();
    let mut s = AuthoringSession::new(base.clone());

    let observe = |snapshot: &zipzi_sdk::Snapshot| {
        let mut frame = DrawableFrame::default();
        let status =
            evaluate_frame_including_hidden(snapshot.document(), &Default::default(), &mut frame);
        assert!(status.is_ok(), "{status:?}");
        assert_eq!(frame.drawables.len(), 1);
        assert!(!frame.drawables[0].visible);
        frame
    };
    let move_vertex = |c: &mut zipzi_sdk::Commands<'_>| {
        c.set_vertex_positions(&mesh, &[(1, Vec2::new(0.5, 0.25))])
    };
    let before_edit = observe(&base);
    let (_, edit_only) = crate::support::prepared(&s, move_vertex).unwrap();
    let expected = observe(edit_only.snapshot());
    assert_ne!(
        before_edit.drawables[0].positions,
        expected.drawables[0].positions
    );

    let control = zipzi_sdk::ConversionControl::default();
    let group = |c: &mut zipzi_sdk::Commands<'_>, control: &zipzi_sdk::ConversionControl| {
        move_vertex(c)?;
        c.group_deformer(
            creation(400, false),
            vec![root.clone()],
            Default::default(),
            control,
        )
    };
    let (_, prepared) = crate::support::prepared(&s, |c| group(c, &control)).unwrap();
    s.publish(prepared).unwrap();
    let doc = s.snapshot().document();
    for (parent_id, child) in [
        (None, fixture::id(400)),
        (Some(fixture::id(400)), root.clone()),
        (Some(root.clone()), nested.clone()),
        (Some(nested.clone()), mesh.clone()),
    ] {
        let mut children = vec![child];
        if parent_id.is_none() {
            children.push(fixture::id(20));
        }
        assert_eq!(
            doc.scene_collection(&SceneCollection::Deformation { parent_id })
                .unwrap(),
            children
        );
    }
    assert_eq!(doc.hierarchy_order().skeleton, hierarchy.skeleton);
    same(&[expected], &[observe(s.snapshot())]);
    assert_eq!(s.history_state().undo_steps, 1);
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().content_id(), base.content_id());
    let history = s.history_state();
    assert_eq!(history.redo_steps, 1);

    let last_checkpoint = control.checkpoints();
    let cancel = zipzi_sdk::ConversionControl::with_progress(move |n| n < last_checkpoint);
    let error = crate::support::prepared(&s, |c| group(c, &cancel)).unwrap_err();
    assert_eq!(error.code, "AUTHORING_CANCELLED");
    assert_eq!(cancel.checkpoints(), last_checkpoint);
    assert_eq!(s.snapshot().content_id(), base.content_id());
    assert_eq!(s.history_state(), history);

    let mut impossible = creation(400, false);
    if let SceneEdit::Create { object, .. } = &mut impossible {
        *object = SceneCreate::Bone {
            origin: Some(zipzi_core::PreciseVec2::new(1e10, 1e10)),
        };
    }
    let error = crate::support::prepared(&s, |c| {
        c.group_deformer(
            impossible,
            vec![mesh],
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap_err();
    assert_eq!(error.code, "REPARENT_TOLERANCE_EXCEEDED");
    assert_eq!(s.snapshot().content_id(), base.content_id());
    assert_eq!(s.history_state(), history);
}

#[test]
fn grouping_warp_under_driven_non_affine_warp_preserves_the_existing_lattice() {
    let mut s = setup();
    let points = (0..3)
        .flat_map(|y| {
            (0..3).map(move |x| {
                Vec2::new(
                    x as f32 * 30.,
                    y as f32 * 20. + if x == 1 { 8. } else { 0. },
                )
            })
        })
        .collect::<Vec<_>>();
    s.edit("Parent", |edit| {
        crate::support::insert_transform(
            edit,
            Transform {
                id: fixture::id(500),
                warp: WarpTransform {
                    rows: 2,
                    columns: 2,
                    quad: false,
                    bezier: None,
                    points: points.clone(),
                },
                ..Default::default()
            },
        )?;
        edit.create_scene_binding(SceneBinding {
            id: fixture::id(501),
            axes: vec![BindingAxis {
                parameter_id: fixture::id(5),
                keys: vec![0., 1.],
                ..Default::default()
            }],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                fixture::id(500),
                2,
                2,
                [
                    (
                        zipzi_core::WarpShape {
                            positions: points.clone(),
                            bezier: None,
                        },
                        Default::default(),
                    ),
                    (
                        zipzi_core::WarpShape {
                            positions: points
                                .iter()
                                .map(|p| Vec2::new(p.x + 2., p.y - 1.))
                                .collect(),
                            bezier: None,
                        },
                        Default::default(),
                    ),
                ],
            )),
        })?;
        edit.edit_scene(
            SceneEdit::Reparent {
                edit: ReparentEdit::keep_local([3, 4].map(fixture::id).into(), fixture::id(500)),
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    let before = samples(&mut s);
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    assert!(crate::support::prepared(&s, |c| c.group_deformer(
        creation(400, false),
        [3, 4].map(fixture::id).into(),
        Default::default(),
        &Default::default()
    ))
    .is_err());
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    assert!(s
        .snapshot()
        .document()
        .transform(&fixture::id(400))
        .is_none());
    let plan = crate::support::prepared(&s, |c| {
        c.group_deformer(
            creation(400, true),
            [3, 4].map(fixture::id).into(),
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    s.publish(plan.1).unwrap();
    let w = &s
        .snapshot()
        .document()
        .transform(&fixture::id(400))
        .unwrap()
        .warp;
    assert_eq!((w.rows, w.columns), (2, 2));
    same(&before, &samples(&mut s));
    assert_eq!(
        s.snapshot()
            .document()
            .scene_collection(&SceneCollection::Deformation {
                parent_id: Some(fixture::id(400))
            })
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn grouping_bone_under_static_affine_warp_preserves_child_coordinates() {
    let mut s = setup();
    s.edit("Parent", |edit| {
        edit.edit_scene(creation(500, true), Default::default(), &Default::default())?;
        let mut parent = edit
            .read_document()
            .unwrap()
            .transform(&fixture::id(500))
            .unwrap()
            .clone();
        for p in &mut parent.warp.points {
            *p = Vec2::new(10. + p.x, 20. + p.y * 2.);
        }
        edit.replace_transform(parent)?;
        edit.edit_scene(
            SceneEdit::Reparent {
                edit: ReparentEdit::keep_local([3, 4].map(fixture::id).into(), fixture::id(500)),
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    let before = samples(&mut s);
    let plan = crate::support::prepared(&s, |c| {
        c.group_deformer(
            creation(400, false),
            [3, 4].map(fixture::id).into(),
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    s.publish(plan.1).unwrap();
    same(&before, &samples(&mut s));
}

fn preserving_edit(sources: &[u32], parent: u32) -> ReparentEdit {
    ReparentEdit {
        strategy: ReparentStrategy::PreserveParameterDomain,
        tolerance: 0.01,
        context: Some(ReparentContext {
            parameter_values: [5, 10, 20].map(|id| (fixture::id(id), 0.3)).into(),
            parameter_domain: [5, 10, 20]
                .map(|id| zipzi_core::document::ConversionDomain {
                    parameter_id: fixture::id(id),
                    minimum: 0.,
                    maximum: 1.,
                })
                .into(),
            ..Default::default()
        }),
        ..ReparentEdit::keep_local(
            sources.iter().copied().map(fixture::id).collect(),
            if parent == 0 {
                String::new()
            } else {
                fixture::id(parent)
            },
        )
    }
}
fn preserving_move(s: &mut AuthoringSession, sources: &[u32], parent: u32) {
    let edit = preserving_edit(sources, parent);
    let plan = crate::support::prepared(&s, |candidate_commands| {
        candidate_commands.edit_scene(
            SceneEdit::Reparent { edit },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    s.publish(plan.1).unwrap();
}

#[test]
fn non_affine_and_collapsed_warp_moves_reject_without_changing_meshes_or_redo() {
    for collapsed in [false, true] {
        let mut s = setup();
        s.edit("Warp destination", |e| {
            e.edit_scene(creation(500, true), Default::default(), &Default::default())?;
            let mut warp = e
                .read_document()
                .unwrap()
                .transform(&fixture::id(500))
                .unwrap()
                .clone();
            let points = &mut warp.warp.points;
            if collapsed {
                for p in points {
                    p.x = 0.;
                }
            } else {
                points[3].x += 5.;
            }
            e.replace_transform(warp)
        })
        .unwrap();
        s.edit("Redo sentinel", |e| {
            e.edit_scene(
                creation(501, false),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
        s.undo(s.version()).unwrap();
        let history = {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        };
        let version = s.version();
        let before = samples(&mut s);
        let error = crate::support::prepared(&s, |candidate_commands| {
            candidate_commands.edit_scene(
                SceneEdit::Reparent {
                    edit: preserving_edit(&[2, 4], 500),
                },
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap_err();
        assert_eq!(
            error.code.as_str(),
            if collapsed {
                "SINGULAR_PARENT"
            } else {
                "NONLINEAR_PARENT_UNPROVEN"
            }
        );
        assert_eq!(
            {
                let history = s.history_state();
                (history.undo_steps, history.redo_steps)
            },
            history
        );
        assert_eq!(s.version(), version);
        same(&before, &samples(&mut s));
        s.redo(s.version()).unwrap();
    }
}

#[test]
fn mesh_moves_into_and_out_of_rectangular_warp_preserve_ordinary_and_blend_shapes() {
    for quad in [false, true] {
        for nested in [false, true] {
            let mut s = setup();
            s.edit("Warp destination", |e| {
                let mut rotation = e
                    .read_document()
                    .unwrap()
                    .bone(&fixture::id(3))
                    .unwrap()
                    .clone();
                rotation.setup.reflect_x = nested;
                e.set_bone_definition(rotation)?;
                crate::support::insert_transform(
                    e,
                    Transform {
                        id: fixture::id(500),
                        parent_id: nested.then(|| zipzi_core::SpaceParentId::Bone(fixture::id(3))),
                        warp: WarpTransform {
                            rows: 2,
                            columns: 3,
                            quad,
                            bezier: None,
                            points: (0..=2)
                                .flat_map(|y| {
                                    (0..=3).map(move |x| {
                                        Vec2::new(
                                            -30. + 120. * (x as f32 / 3.),
                                            -40. + 240. * (y as f32 / 2.),
                                        )
                                    })
                                })
                                .collect(),
                        },
                        ..Default::default()
                    },
                )?;
                e.create_bone(
                    None,
                    zipzi_core::skeleton::Bone {
                        id: fixture::id(600),
                        parent_id: Some(zipzi_core::SpaceParentId::Warp(fixture::id(500).into())),
                        setup: zipzi_core::skeleton::BoneLocal {
                            x: f64::from(0.2f32),
                            y: f64::from(0.1f32),
                            rotation: 12.,
                            scale_x: 0.8,
                            scale_y: 0.8,
                            ..Default::default()
                        },
                        inherit: zipzi_core::skeleton::Inherit::Direction,
                        part_visibility: true,
                        ..Default::default()
                    },
                )
            })
            .unwrap();
            let before = samples(&mut s);
            let original = s
                .snapshot()
                .document()
                .mesh(&fixture::id(2))
                .unwrap()
                .clone();
            let history = {
                let history = s.history_state();
                (history.undo_steps, history.redo_steps)
            };
            preserving_move(&mut s, &[2, 4], 500);
            same(&before, &samples(&mut s));
            assert_eq!(
                {
                    let history = s.history_state();
                    (history.undo_steps, history.redo_steps)
                },
                (history.0 + 1, 0)
            );
            assert_eq!(
                s.snapshot()
                    .document()
                    .mesh(&fixture::id(2))
                    .unwrap()
                    .parent(),
                fixture::id(500)
            );
            s.undo(s.version()).unwrap();
            assert_eq!(
                s.snapshot().document().mesh(&fixture::id(2)).unwrap(),
                &original
            );
            s.redo(s.version()).unwrap();
            same(&before, &samples(&mut s));
            preserving_move(&mut s, &[2], 600);
            same(&before, &samples(&mut s));
            preserving_move(&mut s, &[2, 4], 0);
            same(&before, &samples(&mut s));
        }
    }
}

#[test]
fn mesh_moves_between_nested_bones_preserve_shapes_with_scale_pivots_and_reflections() {
    for reflect_x in [false, true] {
        for reflect_y in [false, true] {
            for nested in [false, true] {
                let mut s = setup();
                s.edit("Rotation destinations", |e| {
                    for (id, parent, base, angle, scale, origin, rx, ry) in [
                        (
                            550,
                            None,
                            -12.,
                            93.,
                            0.8,
                            Vec2::new(-17., 31.),
                            reflect_y,
                            reflect_x,
                        ),
                        (
                            500,
                            nested.then_some(550),
                            31.,
                            -133.,
                            1.75,
                            Vec2::new(23., -19.),
                            reflect_x,
                            reflect_y,
                        ),
                        (
                            600,
                            None,
                            17.,
                            123.,
                            0.35,
                            Vec2::new(-41., 27.),
                            reflect_y,
                            reflect_x,
                        ),
                    ] {
                        e.create_bone(
                            None,
                            zipzi_core::skeleton::Bone {
                                id: fixture::id(id),
                                parent_id: (parent.map(|id| fixture::id(id).into()))
                                    .map(zipzi_core::SpaceParentId::Bone),
                                base_angle: base,
                                setup: zipzi_core::skeleton::BoneLocal {
                                    x: f64::from((origin).x),
                                    y: f64::from((origin).y),
                                    rotation: angle,
                                    scale_x: scale,
                                    scale_y: scale,
                                    reflect_x: rx,
                                    reflect_y: ry,
                                    ..Default::default()
                                },
                                inherit: zipzi_core::skeleton::Inherit::Direction,
                                part_visibility: true,
                                ..Default::default()
                            },
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
                let before = samples(&mut s);
                let mesh = s
                    .snapshot()
                    .document()
                    .mesh(&fixture::id(2))
                    .unwrap()
                    .clone();
                let binding = s
                    .snapshot()
                    .document()
                    .binding(&fixture::id(6))
                    .unwrap()
                    .clone();
                let history = {
                    let history = s.history_state();
                    (history.undo_steps, history.redo_steps)
                };
                for parent in [500, 600, 0] {
                    preserving_move(&mut s, &[2, 4], parent);
                    same(&before, &samples(&mut s));
                }
                assert_eq!(
                    {
                        let history = s.history_state();
                        (history.undo_steps, history.redo_steps)
                    },
                    (history.0 + 3, 0)
                );
                for _ in 0..3 {
                    s.undo(s.version()).unwrap();
                }
                assert_eq!(
                    s.snapshot().document().mesh(&fixture::id(2)).unwrap(),
                    &mesh
                );
                assert_eq!(
                    s.snapshot().document().binding(&fixture::id(6)).unwrap(),
                    &binding
                );
                s.redo(s.version()).unwrap();
                same(&before, &samples(&mut s));
            }
        }
    }
}

#[test]
fn whole_bone_reparent_preserves_animated_subtree_with_nested_warp_and_bone() {
    for reflect in [false, true] {
        for clamped_angle in [false, true] {
            let mut s = setup();
            s.edit("Animated subtree", |e| {
                for (id, parent, scale, angle, origin) in [
                    (550, None, 0.8, -25., Vec2::new(2., 3.)),
                    (500, None, 1.75, -133., Vec2::new(23., -19.)),
                    (600, Some(500), 0.7, 43., Vec2::new(-11., 8.)),
                ] {
                    e.create_bone(
                        None,
                        zipzi_core::skeleton::Bone {
                            id: fixture::id(id),
                            parent_id: (parent.map(|id| fixture::id(id).into()))
                                .map(zipzi_core::SpaceParentId::Bone),
                            base_angle: 13.,
                            setup: zipzi_core::skeleton::BoneLocal {
                                x: f64::from((origin).x),
                                y: f64::from((origin).y),
                                rotation: angle,
                                scale_x: scale,
                                scale_y: scale,
                                reflect_x: reflect,
                                reflect_y: if id == 550 { reflect } else { clamped_angle },
                                ..Default::default()
                            },
                            inherit: zipzi_core::skeleton::Inherit::Direction,
                            part_visibility: true,
                            ..Default::default()
                        },
                    )?;
                }
                e.edit_scene(creation(700, true), Default::default(), &Default::default())?;
                e.edit_scene(
                    SceneEdit::Reparent {
                        edit: ReparentEdit::keep_local(vec![fixture::id(3)], fixture::id(550)),
                    },
                    Default::default(),
                    &Default::default(),
                )?;
                crate::support::insert_transform(
                    e,
                    Transform {
                        id: fixture::id(520),
                        parent_id: zipzi_core::SpaceParentId::bone(fixture::id(3)),
                        warp: WarpTransform {
                            rows: 1,
                            columns: 1,
                            quad: true,
                            bezier: None,
                            points: vec![
                                Vec2::new(0., 0.),
                                Vec2::new(20., 1.),
                                Vec2::new(-1., 20.),
                                Vec2::new(23., 26.),
                            ],
                        },
                        ..Default::default()
                    },
                )?;
                e.create_bone(
                    None,
                    zipzi_core::skeleton::Bone {
                        id: fixture::id(530),
                        parent_id: Some(zipzi_core::SpaceParentId::Warp(fixture::id(520).into())),
                        base_angle: 7.,
                        setup: zipzi_core::skeleton::BoneLocal {
                            x: f64::from(0.3f32),
                            y: f64::from(0.4f32),
                            rotation: 17.,
                            scale_x: 0.5,
                            scale_y: 0.5,
                            reflect_y: reflect,
                            ..Default::default()
                        },
                        inherit: zipzi_core::skeleton::Inherit::Direction,
                        part_visibility: true,
                        ..Default::default()
                    },
                )?;
                let points = e
                    .read_document()
                    .unwrap()
                    .transform(&fixture::id(520))
                    .unwrap()
                    .warp
                    .points
                    .clone();
                e.create_scene_binding(SceneBinding {
                    id: fixture::id(521),
                    axes: vec![BindingAxis {
                        parameter_id: fixture::id(5),
                        keys: vec![0., 1.],
                        ..Default::default()
                    }],
                    track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                        fixture::id(520),
                        1,
                        1,
                        [0., 1.].into_iter().map(|v| {
                            (
                                zipzi_core::WarpShape {
                                    positions: points
                                        .iter()
                                        .enumerate()
                                        .map(|(i, p)| Vec2::new(p.x + i as f32 * v, p.y - 2. * v))
                                        .collect(),
                                    bezier: None,
                                },
                                Default::default(),
                            )
                        }),
                    )),
                })?;
                e.create_scene_binding(SceneBinding {
                    id: fixture::id(531),
                    axes: vec![BindingAxis {
                        parameter_id: fixture::id(5),
                        keys: vec![0., 1.],
                        ..Default::default()
                    }],
                    track: zipzi_core::SceneTrack::Properties(
                        zipzi_core::ShapeSamples::uniform_bone(
                            fixture::id(530),
                            &[0., 1.]
                                .into_iter()
                                .map(|v| zipzi_core::skeleton::BoneLocal {
                                    x: f64::from((Vec2::new(0.3 + 0.1 * v, 0.4)).x),
                                    y: f64::from((Vec2::new(0.3 + 0.1 * v, 0.4)).y),
                                    rotation: 17. + 12. * v,
                                    scale_x: 0.5 + 0.1 * v,
                                    scale_y: 0.5 + 0.1 * v,
                                    ..Default::default()
                                })
                                .collect::<Vec<_>>(),
                        ),
                    ),
                })?;
                e.edit_scene(
                    SceneEdit::Reparent {
                        edit: ReparentEdit::keep_local(vec![fixture::id(4)], fixture::id(530)),
                    },
                    Default::default(),
                    &Default::default(),
                )?;
                e.create_scene_binding(SceneBinding {
                    id: fixture::id(501),
                    axes: vec![BindingAxis {
                        parameter_id: fixture::id(5),
                        keys: vec![0., 1.],
                        ..Default::default()
                    }],
                    track: zipzi_core::SceneTrack::Properties(
                        zipzi_core::ShapeSamples::uniform_bone(
                            fixture::id(3),
                            &[0., 1.]
                                .into_iter()
                                .map(|v| zipzi_core::skeleton::BoneLocal {
                                    reflect_x: reflect,
                                    reflect_y: v == 1. && reflect,
                                    x: f64::from((Vec2::new(11. + 2. * v, 7. - v)).x),
                                    y: f64::from((Vec2::new(11. + 2. * v, 7. - v)).y),
                                    rotation: if clamped_angle {
                                        3500. + 200. * v
                                    } else {
                                        -35. + 76. * v
                                    },
                                    scale_x: 0.7 + 1.1 * v,
                                    scale_y: 0.7 + 1.1 * v,
                                    ..Default::default()
                                })
                                .collect::<Vec<_>>(),
                        ),
                    ),
                })?;
                {
                    let binding = BlendShapeBinding {
                        constraint_mix: Default::default(),
                        id: fixture::id(502),
                        target_id: fixture::id(3),
                        target_kind: BlendShapeTargetKind::Bone,
                        key_table_id: fixture::id(11),
                        constraint_ids: vec![],
                        keyforms: DeltaKeyforms::Bone(vec![
                            DeltaBoneKeyform::default(),
                            DeltaBoneKeyform {
                                origin: Some(Vec2::new(-2., 3.)),
                                angle: Some(if clamped_angle { 200. } else { 15. }),
                                scale: Some(0.1),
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
                }?;
                Ok(())
            })
            .unwrap();
            let sample = |s: &mut AuthoringSession| {
                let mut frames = Vec::new();
                for p in [0., 0.3, 1.] {
                    for b in [0., 0.4, 1.] {
                        let values = [
                            (fixture::id(5), p),
                            (fixture::id(10), b),
                            (fixture::id(20), 1. - b),
                        ]
                        .into();
                        frames.push(crate::support::frame(s.snapshot(), &values).unwrap());
                    }
                }
                frames
            };
            let before = sample(&mut s);
            let mesh = s
                .snapshot()
                .document()
                .mesh(&fixture::id(2))
                .unwrap()
                .clone();
            let ordinary = s
                .snapshot()
                .document()
                .binding(&fixture::id(6))
                .unwrap()
                .clone();
            let original_root = s
                .snapshot()
                .document()
                .bone(&fixture::id(3))
                .unwrap()
                .clone();
            let original_binding = s
                .snapshot()
                .document()
                .scene_binding(&fixture::id(501))
                .unwrap()
                .clone();
            let history = {
                let history = s.history_state();
                (history.undo_steps, history.redo_steps)
            };
            for parent in [500, 600, 700, 0] {
                preserving_move(&mut s, &[3, 2, 4], parent);
                same(&before, &sample(&mut s));
                assert_eq!(
                    s.snapshot()
                        .document()
                        .bone(&fixture::id(3))
                        .unwrap()
                        .parent(),
                    if parent == 0 {
                        String::new()
                    } else {
                        fixture::id(parent)
                    }
                );
                assert_eq!(
                    s.snapshot().document().mesh(&fixture::id(2)).unwrap(),
                    &mesh
                );
                assert_eq!(
                    s.snapshot().document().binding(&fixture::id(6)).unwrap(),
                    &ordinary
                );
                assert_eq!(
                    s.snapshot()
                        .document()
                        .transform(&fixture::id(520))
                        .unwrap()
                        .parent(),
                    fixture::id(3)
                );
            }
            assert_eq!(
                {
                    let history = s.history_state();
                    (history.undo_steps, history.redo_steps)
                },
                (history.0 + 4, 0)
            );
            for _ in 0..4 {
                s.undo(s.version()).unwrap();
            }
            assert_eq!(
                s.snapshot().document().bone(&fixture::id(3)).unwrap(),
                &original_root
            );
            assert_eq!(
                s.snapshot()
                    .document()
                    .scene_binding(&fixture::id(501))
                    .unwrap(),
                &original_binding
            );
            s.redo(s.version()).unwrap();
            same(&before, &sample(&mut s));
        }
    }
}

#[test]
fn bone_scale_clamp_conflict_rejects_only_the_incompatible_conversion() {
    let mut s = setup();
    s.edit("Clamped rotation", |e| {
        e.edit_scene(
            creation(500, false),
            Default::default(),
            &Default::default(),
        )?;
        let mut parent = e
            .read_document()
            .unwrap()
            .bone(&fixture::id(500))
            .unwrap()
            .clone();
        parent.setup.scale_x = 2.;
        parent.setup.scale_y = 2.;
        e.set_bone_definition(parent)?;
        {
            let binding = BlendShapeBinding {
                constraint_mix: Default::default(),
                id: fixture::id(501),
                target_id: fixture::id(3),
                target_kind: BlendShapeTargetKind::Bone,
                key_table_id: fixture::id(11),
                constraint_ids: vec![],
                keyforms: DeltaKeyforms::Bone(vec![
                    DeltaBoneKeyform::default(),
                    DeltaBoneKeyform {
                        scale: Some(100.),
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
    let before = samples(&mut s);
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    let original = s
        .snapshot()
        .document()
        .bone(&fixture::id(3))
        .unwrap()
        .clone();
    let error = crate::support::prepared(&s, |candidate_commands| {
        candidate_commands.edit_scene(
            SceneEdit::Reparent {
                edit: preserving_edit(&[3], 500),
            },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap_err();
    assert_eq!(error.code.as_str(), "BONE_SCALE_CLAMP_UNPROVEN");
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    assert_eq!(
        s.snapshot().document().bone(&fixture::id(3)).unwrap(),
        &original
    );
    same(&before, &samples(&mut s));
    // A different parent with the same inherited scale does not alter clamping.
    let mut parent = s
        .snapshot()
        .document()
        .bone(&fixture::id(500))
        .unwrap()
        .clone();
    parent.setup.scale_x = 1.;
    parent.setup.scale_y = 1.;
    s.edit("Compatible parent", |e| e.set_bone_definition(parent))
        .unwrap();
    preserving_move(&mut s, &[3], 500);
    same(&before, &samples(&mut s));
}

#[test]
fn bone_group_rejects_static_and_keyframed_reflections_without_consuming_redo() {
    for animated in [false, true] {
        for reflect_x in [false, true] {
            let mut s = setup();
            let reflected = zipzi_core::skeleton::BoneLocal {
                reflect_x: reflect_x,
                reflect_y: !reflect_x,
                ..Default::default()
            };
            s.edit("Mirror parent", |edit| {
                if animated {
                    edit.create_scene_binding(SceneBinding {
                        id: fixture::id(501),
                        axes: vec![BindingAxis {
                            parameter_id: fixture::id(5),
                            keys: vec![0., 1.],
                            ..Default::default()
                        }],
                        track: zipzi_core::SceneTrack::Properties(
                            zipzi_core::ShapeSamples::uniform_bone(
                                fixture::id(3),
                                &[zipzi_core::skeleton::BoneLocal::default(), reflected],
                            ),
                        ),
                    })
                } else {
                    let mut parent = edit
                        .read_document()
                        .unwrap()
                        .bone(&fixture::id(3))
                        .unwrap()
                        .clone();
                    parent.setup = reflected;
                    edit.set_bone_definition(parent)
                }
            })
            .unwrap();
            s.edit("Redo sentinel", |edit| {
                edit.edit_scene(creation(600, true), Default::default(), &Default::default())
            })
            .unwrap();
            s.undo(s.version()).unwrap();
            let history = {
                let history = s.history_state();
                (history.undo_steps, history.redo_steps)
            };
            let before = samples(&mut s);
            let mesh = s
                .snapshot()
                .document()
                .mesh(&fixture::id(2))
                .unwrap()
                .clone();
            let error = crate::support::prepared(&s, |c| {
                c.group_deformer(
                    creation(400, false),
                    vec![fixture::id(2)],
                    Default::default(),
                    &Default::default(),
                )
            })
            .unwrap_err();
            assert!(
                error.to_string().contains("BONE_GROUP_REFLECTION_UNPROVEN"),
                "{error}"
            );
            assert_eq!(
                {
                    let history = s.history_state();
                    (history.undo_steps, history.redo_steps)
                },
                history
            );
            assert!(s.snapshot().document().bone(&fixture::id(400)).is_none());
            assert_eq!(s.snapshot().document().mesh(&fixture::id(2)), Some(&mesh));
            same(&before, &samples(&mut s));
            // A Warp still carries the reflected mapping and remains supported.
            let plan = crate::support::prepared(&s, |c| {
                c.group_deformer(
                    creation(400, true),
                    vec![fixture::id(2)],
                    Default::default(),
                    &Default::default(),
                )
            })
            .unwrap();
            s.publish(plan.1).unwrap();
            same(&before, &samples(&mut s));
        }
    }
}

#[path = "deformer_grouping/bone_parent.rs"]
mod bone_parent;
