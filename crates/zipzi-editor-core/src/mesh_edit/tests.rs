use super::*;
use crate::control_edit::{ControlChange, ControlDescription, ControlEdit};
use crate::{CanvasScene, ComponentRef, Document, ObjectKind, ObjectRef};
use zipzi_core::*;

fn id(n: u128) -> String {
    uuid::Uuid::from_u128(n).to_string()
}
fn op(a: u32, b: u32, wa: f32, wb: f32) -> evaluation::GlueOperation {
    evaluation::GlueOperation {
        mesh_a: id(1),
        vertex_a: a,
        mesh_b: id(1),
        vertex_b: b,
        amount_a: wa,
        amount_b: wb,
    }
}
fn d(x: f32, y: f32) -> ModelVector {
    ModelVector { x, y }
}
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.003, "{a} != {b}");
}

#[test]
fn glue_inverse_preserves_shared_gesture_and_rejects_weak_authority() -> anyhow::Result<()> {
    let map = GlueMap::new(&[op(0, 1, 0.5, 0.5)]);
    let solved = map.solve(&[((id(1), 0), d(10., 4.)), ((id(1), 1), d(10., 4.))])?;
    assert_eq!(solved, vec![d(10., 4.); 2]);
    let one = map.solve(&[((id(1), 0), d(10., 4.))])?;
    assert_eq!(one, vec![d(20., 8.)]);
    assert!(
        map.solve(&[((id(1), 0), d(10., 4.)), ((id(1), 1), d(-10., 4.))])
            .is_err()
    );
    for amount in [1., 0.99] {
        let map = GlueMap::new(&[op(0, 1, amount, 0.)]);
        assert!(map.solve(&[((id(1), 0), d(1., 0.))]).is_err());
    }
    let map = GlueMap::new(&[op(0, 1, 1., 0.)]);
    assert!(map.check_drag(&[((id(1), 0), 1.)], false).is_err());
    assert!(
        map.check_drag(&[((id(1), 0), 1.), ((id(1), 1), 1.)], false)
            .is_ok()
    );
    assert!(map.check_drag(&[((id(1), 0), 1.)], true).is_ok());
    Ok(())
}

#[test]
fn point_probe_matches_the_drag_solver_across_glue_and_blend_limits() {
    let vertex = (id(1), 0);
    for amount in [0., 0.3, 0.5, 0.94, 0.95, 0.96, 1.] {
        let map = GlueMap::new(&[op(0, 1, amount, 0.)]);
        for weight in [0., 0.04, 0.05, 0.1, 0.5, 1., f32::NAN] {
            let exact = map.check_drag(&[(vertex.clone(), weight)], false);
            let fast = map.check_point_drag(&vertex, weight);
            assert_eq!(
                fast.err().map(|e| e.to_string()),
                exact.err().map(|e| e.to_string()),
                "amount={amount}, weight={weight}"
            );
        }
    }
}

#[test]
fn glue_inverse_matches_ordered_chains_and_self_pairs() -> anyhow::Result<()> {
    let ops = [
        op(0, 1, 0.4, 0.3),
        op(1, 2, 0.2, 0.5),
        op(0, 2, 0.1, 0.1),
        op(2, 2, 0.9, 0.9),
    ];
    let map = GlueMap::new(&ops);
    let solved = map.solve(&[((id(1), 0), d(7., -2.)), ((id(1), 2), d(7., -2.))])?;
    let mut points = [
        Vec2::new(solved[0].x, solved[0].y),
        Vec2::default(),
        Vec2::new(solved[1].x, solved[1].y),
    ];
    for op in ops {
        let a = op.vertex_a as usize;
        let b = op.vertex_b as usize;
        let (pa, pb) = op.apply(points[a], points[b]);
        points[a] = pa;
        points[b] = pb;
    }
    for i in [0, 2] {
        close(points[i].x, 7.);
        close(points[i].y, -2.);
    }
    Ok(())
}

fn fixture(amount: f32, blend: bool) -> anyhow::Result<(Document, tempfile::TempDir)> {
    fixture_with_parent(amount, blend, false)
}
fn fixture_with_parent(
    amount: f32,
    blend: bool,
    parent: bool,
) -> anyhow::Result<(Document, tempfile::TempDir)> {
    fixture_with_setup(amount, blend, parent, |_| Ok(()))
}
fn fixture_with_setup(
    amount: f32,
    blend: bool,
    parent: bool,
    setup: impl FnOnce(&mut zipzi_sdk::Commands<'_>) -> Result<(), zipzi_core::Status>,
) -> anyhow::Result<(Document, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let mut s =
        crate::test_sdk::fixture_session(&id(90), Canvas::new(256., 256., Vec2::default(), 1.))?;
    crate::test_sdk::publish_fixture(&mut s, "fixture", |e| {
        if parent {
            crate::test_sdk::insert_transform(
                e,
                Transform {
                    id: id(12),
                    name: "Parent".into(),
                    warp: WarpTransform {
                        rows: 1,
                        columns: 1,
                        quad: false,
                        bezier: None,
                        points: vec![
                            Vec2::new(0., 0.),
                            Vec2::new(200., 0.),
                            Vec2::new(0., 100.),
                            Vec2::new(250., 220.),
                        ],
                    },
                    ..Default::default()
                },
            )?;
        }
        let positions = vec![
            Vec2::new(10., 10.),
            Vec2::new(110., 10.),
            Vec2::new(10., 110.),
        ];
        for n in [1, 2] {
            crate::test_sdk::insert_fixture_mesh(
                e,
                Mesh {
                    id: id(n),
                    name: format!("Mesh {n}"),
                    runtime_id: format!("mesh{n}"),
                    vertex_ids: vec![10, 20, 30],
                    base_positions: if parent && n == 1 {
                        vec![
                            Vec2::new(0.1, 0.1),
                            Vec2::new(0.8, 0.1),
                            Vec2::new(0.1, 0.8),
                        ]
                    } else {
                        positions.clone()
                    },
                    parent_id: zipzi_core::SpaceParentId::warp(if parent && n == 1 {
                        id(12)
                    } else {
                        String::new()
                    }),
                    uvs: vec![Vec2::default(); 3],
                    triangles: vec![[10, 20, 30]],
                    ..Default::default()
                },
            )?;
        }
        crate::test_sdk::insert_glue(
            e,
            Glue {
                id: id(3),
                runtime_id: "seam".into(),
                name: "Seam".into(),
                mesh_a_id: id(1).into(),
                mesh_b_id: id(2).into(),
                intensity: 1.,
                binding: None,
                pairs: vec![GlueVertexPair {
                    vertex_a: Some(10),
                    vertex_b: Some(10),
                    weight_a: amount,
                    weight_b: 0.,
                    ..Default::default()
                }],
            },
        )?;
        if blend {
            for (n, name, kind) in [
                (4, "Pose", ParameterKind::Normal),
                (5, "Smile", ParameterKind::BlendShape),
                (8, "Constraint", ParameterKind::Normal),
            ] {
                e.create_parameter(Parameter {
                    id: id(n),
                    name: name.into(),
                    minimum: 0.,
                    maximum: 1.,
                    kind,
                    ..Default::default()
                })?;
            }
            e.create_binding(MeshBinding {
                id: id(9),
                mesh_id: id(1),
                axes: vec![BindingAxis {
                    parameter_id: id(4),
                    keys: vec![0., 1.],
                    ..Default::default()
                }],
                columns: vec![
                    (positions.clone(), Default::default(), None),
                    (
                        positions
                            .iter()
                            .map(|p| Vec2::new(p.x + 20., p.y))
                            .collect(),
                        Default::default(),
                        None,
                    ),
                ]
                .into_iter()
                .collect(),
            })?;
            crate::test_sdk::insert_blend_table(
                e,
                BlendShapeKeyTable {
                    id: id(6),
                    parameter_id: id(5),
                    keys: vec![0., 1.],
                    base_key_idx: 0,
                    samples: Default::default(),
                    base_sample_id: Default::default(),
                },
            )?;
            e.edit_blend_shape(
                zipzi_sdk::BlendAuthoringEdit::CreateConstraint {
                    constraint: BlendShapeConstraint {
                        id: id(11),
                        parameter_id: id(8),
                        keys: vec![0., 1.],
                        weights: vec![1., 0.],
                        samples: vec![],
                    },
                },
                Default::default(),
                &Default::default(),
            )
            .map(|_| ())?;
            crate::test_sdk::insert_blend_binding(
                e,
                BlendShapeBinding {
                    constraint_mix: Default::default(),
                    id: id(7),
                    target_id: id(1),
                    target_kind: BlendShapeTargetKind::Mesh,
                    key_table_id: id(6),
                    constraint_ids: vec![id(11)],
                    keyforms: DeltaKeyforms::Mesh(vec![
                        DeltaMeshKeyform {
                            positions: vec![Vec2::default(); 3],
                            ..Default::default()
                        },
                        DeltaMeshKeyform {
                            positions: vec![Vec2::new(2., 3.); 3],
                            ..Default::default()
                        },
                    ]),
                },
            )?;
        }
        setup(e)
    })?;
    let receipt = crate::test_sdk::save_fixture(&mut s, &dir.path().join("fixture.zipzi"))?;
    let mut doc = Document::open(&receipt.path)?;
    doc.select(&id(1))?;
    if blend {
        doc.tabs.activate_character(&id(5), "Smile");
    } else {
        doc.tabs.mode = crate::timeline::TargetMode::Setup;
    }
    Ok((doc, dir))
}
fn capture_scene(doc: &mut Document) -> anyhow::Result<CanvasScene> {
    let source = doc.snapshot()?;
    Ok(CanvasScene::new(doc, source))
}
fn target() -> ObjectRef {
    ObjectRef::new(ObjectKind::Mesh, id(1))
}
fn component() -> Vec<ComponentRef> {
    vec![ComponentRef {
        object: target(),
        id: 10,
    }]
}
fn preview(doc: &mut Document, edit: &ControlEdit, dx: f32) -> anyhow::Result<()> {
    doc.preview_control_edit(
        std::slice::from_ref(edit),
        &component(),
        ControlChange::Translate(d(dx, 4.)),
    )
}

#[test]
fn control_commit_retains_current_index_and_history_restores_fresh_properties() -> anyhow::Result<()>
{
    for deformer in [false, true] {
        for cancel in [false, true] {
            let (mut doc, _dir) = fixture_with_parent(0.5, false, true)?;
            let object = if deformer {
                ObjectRef::new(ObjectKind::Deformer, id(12))
            } else {
                target()
            };
            doc.select_object(object.clone())?;
            let scene = capture_scene(&mut doc)?;
            let edit = ControlEdit::prepare(&doc, &scene, &object)?;
            let selected = vec![ComponentRef {
                object: object.clone(),
                id: edit.ids[0],
            }];
            let original_view = doc.view();
            let original = original_view.object_index();
            let original_properties = original_view.object_details_json(&object).unwrap();
            doc.begin_control_edit(std::slice::from_ref(&edit))?;
            doc.preview_control_edit(
                std::slice::from_ref(&edit),
                &selected,
                ControlChange::Translate(d(5., 2.)),
            )?;
            let candidate = doc.object_index();
            assert!(std::sync::Arc::ptr_eq(&original, &candidate));
            let assert_fresh = |doc: &Document| {
                let cached = doc.object_index();
                let rebuilt = crate::ObjectIndex::build(&doc.model());
                assert_eq!(cached.objects.len(), rebuilt.objects.len());
                for object in &rebuilt.objects {
                    let actual = cached.get(&object.reference).unwrap();
                    assert_eq!(
                        doc.object_details_json(&object.reference),
                        rebuilt.details_json(&doc.model(), &object.reference)
                    );
                    assert_eq!(actual.name, object.name);
                    assert_eq!(actual.enabled, object.enabled);
                }
                assert_eq!(cached.relations().count(), rebuilt.relations().count());
                assert_eq!(cached.draw_groups, rebuilt.draw_groups);
            };
            if cancel {
                doc.cancel_edit();
                assert_fresh(&doc);
                assert_eq!(
                    doc.object_details_json(&object).unwrap(),
                    original_properties
                );
            } else {
                let last_frame = doc.snapshot()?.runtime_frame;
                doc.finish_edit()?;
                assert!(std::sync::Arc::ptr_eq(&candidate, &doc.object_index()));
                assert_fresh(&doc);
                assert_eq!(last_frame.as_ref(), doc.snapshot()?.runtime_frame.as_ref());
                doc.undo()?;
                assert_fresh(&doc);
                assert_eq!(
                    doc.object_details_json(&object).unwrap(),
                    original_properties
                );
                doc.redo()?;
                assert_fresh(&doc);
                assert_eq!(last_frame.as_ref(), doc.snapshot()?.runtime_frame.as_ref());
            }
            assert_eq!(
                original_view.object_details_json(&object).unwrap(),
                original_properties
            );
        }
    }
    Ok(())
}

#[test]
fn glue_preview_writes_only_selected_source_and_has_one_undo_or_cancel() -> anyhow::Result<()> {
    for cancel in [false, true] {
        let (mut doc, _dir) = fixture(0.5, false)?;
        let scene = capture_scene(&mut doc)?;
        let original = doc.model().mesh(&id(1)).unwrap().clone();
        let peer = doc.model().mesh(&id(2)).unwrap().clone();
        let edit = ControlEdit::prepare(&doc, &scene, &target())?;
        doc.begin_control_edit(std::slice::from_ref(&edit))?;
        for dx in [3., 6., 12.] {
            preview(&mut doc, &edit, dx)?;
        }
        let accepted = doc.model().mesh(&id(1)).unwrap().clone();
        let failure = preview(&mut doc, &edit, f32::MAX).unwrap_err();
        assert!(failure.is::<PreviewConstraint>());
        assert_eq!(doc.model().mesh(&id(1)), Some(&accepted));
        let actual = doc
            .snapshot()?
            .viewport_frame
            .drawables
            .iter()
            .find(|m| m.id == id(1))
            .unwrap()
            .positions[0];
        close(actual.x, scene.mesh(&id(1)).unwrap().vertices[0].1.x + 12.);
        close(
            doc.model().mesh(&id(1)).unwrap().base_positions[0].x,
            original.base_positions[0].x + 24.,
        );
        assert_eq!(doc.model().mesh(&id(2)), Some(&peer));
        assert_eq!(
            doc.model().mesh(&id(1)).unwrap().base_positions[1..],
            original.base_positions[1..]
        );
        if cancel {
            doc.cancel_edit();
            assert_eq!(doc.history_lengths(), (0, 0));
        } else {
            doc.finish_edit()?;
            assert_eq!(doc.history_lengths(), (1, 0));
            doc.undo()?;
        }
        assert_eq!(doc.model().mesh(&id(1)), Some(&original));
    }
    Ok(())
}

#[test]
fn mesh_capabilities_keep_pose_weights_and_reject_weak_blend_authority() -> anyhow::Result<()> {
    let (mut doc, _dir) = fixture(0.5, true)?;
    doc.focus_parameter(&id(5))?;
    doc.set_preview_parameters(&[(id(4), 0.35), (id(5), 1.), (id(8), 0.5)])?;
    let retained = capture_scene(&mut doc)?;
    let ControlDescription::Writable(writable) = ControlEdit::describe(&doc, &retained, &target())?
    else {
        panic!(
            "a stored BlendShape keyform must remain writable over an interpolated ordinary pose"
        );
    };
    assert_eq!(writable.mesh_weight, Some(0.5));
    assert!(writable.label.contains("Smile"));
    doc.set_preview_parameter(&id(8), 0.98)?;
    let weak = capture_scene(&mut doc)?;
    let ControlDescription::ReadOnly(reason) = ControlEdit::describe(&doc, &weak, &target())?
    else {
        panic!("a weak BlendShape must not expose editable vertices");
    };
    assert!(reason.contains("insufficient effective influence"));
    let ControlDescription::Writable(writable) = ControlEdit::describe(&doc, &retained, &target())?
    else {
        panic!("retained poses must retain their own effective weights");
    };
    assert_eq!(writable.mesh_weight, Some(0.5));
    doc.set_preview_parameters(&[(id(4), 0.), (id(5), 0.)])?;
    let neutral = capture_scene(&mut doc)?;
    let ControlDescription::Writable(writable) = ControlEdit::describe(&doc, &neutral, &target())?
    else {
        panic!("neutral BlendShapes must allow the stored ordinary form");
    };
    assert_eq!(writable.mesh_weight, Some(1.));
    Ok(())
}

#[test]
fn blend_delta_inverse_composes_glue_constraints_and_interpolated_ordinary_pose()
-> anyhow::Result<()> {
    let (mut doc, _dir) = fixture(0.5, true)?;
    doc.focus_parameter(&id(5))?;
    doc.set_preview_parameters(&[(id(4), 0.35), (id(5), 1.), (id(8), 0.5)])?;
    let scene = capture_scene(&mut doc)?;
    assert!(matches!(
        ControlEdit::describe(&doc, &scene, &target())?,
        ControlDescription::Writable(_)
    ));
    let original = doc.model().blend_binding(&id(7)).unwrap().clone();
    let ordinary = doc.model().binding(&id(9)).unwrap().clone();
    let base = doc.model().mesh(&id(1)).unwrap().clone();
    let edit = ControlEdit::prepare(&doc, &scene, &target())?;
    doc.begin_control_edit(std::slice::from_ref(&edit))?;
    preview(&mut doc, &edit, 10.)?;
    let actual = doc
        .snapshot()?
        .viewport_frame
        .drawables
        .iter()
        .find(|m| m.id == id(1))
        .unwrap()
        .positions[0];
    close(actual.x, scene.mesh(&id(1)).unwrap().vertices[0].1.x + 10.);
    close(actual.y, scene.mesh(&id(1)).unwrap().vertices[0].1.y + 4.);
    let binding = doc.model().blend_binding(&id(7)).unwrap().clone();
    let DeltaKeyforms::Mesh(forms) = binding.keyforms else {
        panic!()
    };
    close(forms[1].positions[0].x, 42.); // delta 10 / Glue .5 / constraint .5
    assert_eq!(forms[0].positions, vec![Vec2::default(); 3]);
    assert_eq!(forms[1].positions[1..], vec![Vec2::new(2., 3.); 2]);
    assert_eq!(doc.model().binding(&id(9)), Some(&ordinary));
    assert_eq!(doc.model().mesh(&id(1)), Some(&base));
    doc.finish_edit()?;
    doc.undo()?;
    assert_eq!(doc.model().blend_binding(&id(7)), Some(&original));
    // Zero effective weight cannot be inverted, and the hint names the parameter.
    doc.set_preview_parameter(&id(8), 1.)?;
    let scene = capture_scene(&mut doc)?;
    let error = ControlEdit::prepare(&doc, &scene, &target())
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("Smile") && error.contains("constraints"),
        "{error}"
    );
    Ok(())
}

#[test]
fn glue_fixed_endpoint_can_edit_original_points_without_changing_peer() -> anyhow::Result<()> {
    let (mut doc, _dir) = fixture(1., false)?;
    let scene = capture_scene(&mut doc)?;
    let mut edit = ControlEdit::prepare(&doc, &scene, &target())?;
    doc.begin_control_edit(std::slice::from_ref(&edit))?;
    assert!(preview(&mut doc, &edit, 10.).is_err());
    doc.cancel_edit();
    edit.set_original_points(true);
    doc.begin_control_edit(std::slice::from_ref(&edit))?;
    preview(&mut doc, &edit, 10.)?;
    close(doc.model().mesh(&id(1)).unwrap().base_positions[0].x, 20.);
    close(doc.model().mesh(&id(2)).unwrap().base_positions[0].x, 10.);
    close(
        doc.snapshot()?.viewport_frame.drawables[0].positions[0].x,
        10.,
    );
    doc.finish_edit()?;
    Ok(())
}
#[test]
fn glue_joint_mesh_targets_preserve_the_common_translation() -> anyhow::Result<()> {
    let (mut doc, _dir) = fixture(0.5, false)?;
    let targets = vec![target(), ObjectRef::new(ObjectKind::Mesh, id(2))];
    doc.select_objects(targets.clone())?;
    let scene = capture_scene(&mut doc)?;
    let edits = targets
        .iter()
        .map(|t| ControlEdit::prepare(&doc, &scene, t))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let selected = targets
        .into_iter()
        .map(|object| ComponentRef { object, id: 10 })
        .collect::<Vec<_>>();
    doc.begin_control_edit(&edits)?;
    doc.preview_control_edit(&edits, &selected, ControlChange::Translate(d(10., 4.)))?;
    for n in [1, 2] {
        close(doc.model().mesh(&id(n)).unwrap().base_positions[0].x, 20.);
    }
    doc.finish_edit()?;
    assert_eq!(doc.history_lengths(), (1, 0));
    doc.undo()?;
    for n in [1, 2] {
        close(doc.model().mesh(&id(n)).unwrap().base_positions[0].x, 10.);
    }
    Ok(())
}
#[test]
fn glue_inverse_composes_with_a_nonlinear_parent_warp() -> anyhow::Result<()> {
    let (mut doc, _dir) = fixture_with_parent(0.5, false, true)?;
    let scene = capture_scene(&mut doc)?;
    let parent = doc.model().transform(&id(12)).unwrap().clone();
    let edit = ControlEdit::prepare(&doc, &scene, &target())?;
    doc.begin_control_edit(std::slice::from_ref(&edit))?;
    preview(&mut doc, &edit, 10.)?;
    let actual = doc.snapshot()?.viewport_frame.drawables[0].positions[0];
    close(actual.x, scene.mesh(&id(1)).unwrap().vertices[0].1.x + 10.);
    close(actual.y, scene.mesh(&id(1)).unwrap().vertices[0].1.y + 4.);
    assert_eq!(doc.model().transform(&id(12)), Some(&parent));
    doc.cancel_edit();
    Ok(())
}
#[test]
fn blend_zero_base_keyform_edits_with_other_blends_and_glue() -> anyhow::Result<()> {
    for through_binding in [false, true] {
        let (mut doc, _dir) = fixture_with_setup(0.5, true, false, |e| {
            e.create_parameter(Parameter {
                id: id(14),
                name: "Other blend".into(),
                minimum: 0.,
                maximum: 1.,
                kind: ParameterKind::BlendShape,
                ..Default::default()
            })?;
            crate::test_sdk::insert_blend_table(
                e,
                BlendShapeKeyTable {
                    id: id(15),
                    parameter_id: id(14),
                    keys: vec![0., 1.],
                    base_key_idx: 0,
                    samples: vec![],
                    base_sample_id: String::new(),
                },
            )?;
            crate::test_sdk::insert_blend_binding(
                e,
                BlendShapeBinding {
                    constraint_mix: Default::default(),
                    id: id(16),
                    target_id: id(1),
                    target_kind: BlendShapeTargetKind::Mesh,
                    key_table_id: id(15),
                    constraint_ids: vec![],
                    keyforms: DeltaKeyforms::Mesh(vec![
                        DeltaMeshKeyform {
                            positions: vec![Vec2::default(); 3],
                            ..Default::default()
                        },
                        DeltaMeshKeyform {
                            positions: vec![Vec2::new(6., 8.); 3],
                            ..Default::default()
                        },
                    ]),
                },
            )
        })?;
        if through_binding {
            let binding = ObjectRef::new(ObjectKind::BlendBinding, id(7));
            doc.open_binding(binding.clone())?;
            doc.preview_keyform(&binding, 0)?;
        } else {
            doc.focus_parameter(&id(5))?;
            doc.set_preview_parameter(&id(5), 0.)?;
        }
        doc.set_preview_parameters(&[(id(4), 0.), (id(14), 1.)])?;
        let scene = capture_scene(&mut doc)?;
        assert!(matches!(
            ControlEdit::describe(&doc, &scene, &target())?,
            ControlDescription::Writable(_)
        ));
        let ordinary = doc.model().binding(&id(9)).unwrap().clone();
        let mesh = doc.model().mesh(&id(1)).unwrap().clone();
        let blends: Vec<_> = [7, 16]
            .into_iter()
            .map(|n| doc.model().blend_binding(&id(n)).unwrap().clone())
            .collect();
        let edit = ControlEdit::prepare(&doc, &scene, &target())?;
        assert!(matches!(
            edit.original,
            crate::control_edit::EditOriginal::MeshBinding(_)
        ));
        doc.begin_control_edit(std::slice::from_ref(&edit))?;
        preview(&mut doc, &edit, 10.)?;
        let actual = doc.snapshot()?.viewport_frame.drawables[0].positions[0];
        close(actual.x, scene.mesh(&id(1)).unwrap().vertices[0].1.x + 10.);
        close(actual.y, scene.mesh(&id(1)).unwrap().vertices[0].1.y + 4.);
        assert_eq!(doc.model().mesh(&id(1)), Some(&mesh));
        for b in &blends {
            assert_eq!(doc.model().blend_binding(&b.id), Some(b));
        }
        assert_eq!(
            doc.model().binding(&id(9)).unwrap().columns.positions(1),
            ordinary.columns.positions(1)
        );
        doc.finish_edit()?;
        assert_eq!(doc.history_lengths(), (1, 0));
        doc.undo()?;
        assert_eq!(doc.model().binding(&id(9)), Some(&ordinary));
        doc.redo()?;
        let moved = doc
            .model()
            .binding(&id(9))
            .unwrap()
            .columns
            .positions(0)
            .unwrap()[0];
        close(moved.x, ordinary.columns.positions(0).unwrap()[0].x + 20.);
        close(moved.y, ordinary.columns.positions(0).unwrap()[0].y + 8.);
        // The ordinary destination still has to be an actual stored form.
        doc.set_preview_parameter(&id(4), 0.35)?;
        let off_key = capture_scene(&mut doc)?;
        let error = ControlEdit::prepare(&doc, &off_key, &target())
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("Pose") && error.contains("stored keyform"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn blend_zero_base_keyform_allows_warp_and_bone_base_edits() -> anyhow::Result<()> {
    for is_bone in [false, true] {
        let (mut doc, _dir) = fixture_with_setup(0., true, false, |e| {
            let points = vec![
                Vec2::new(10., 10.),
                Vec2::new(110., 10.),
                Vec2::new(10., 110.),
                Vec2::new(110., 110.),
            ];
            if is_bone {
                e.create_bone(
                    None,
                    skeleton::Bone {
                        id: id(20),
                        name: "Joint".into(),
                        ..Default::default()
                    },
                )?;
            } else {
                crate::test_sdk::insert_transform(
                    e,
                    Transform {
                        id: id(20),
                        name: "Blend deformer".into(),
                        warp: WarpTransform {
                            rows: 1,
                            columns: 1,
                            quad: true,
                            bezier: None,
                            points: points.clone(),
                        },
                        ..Default::default()
                    },
                )?;
            }
            crate::test_sdk::insert_blend_binding(
                e,
                BlendShapeBinding {
                    constraint_mix: Default::default(),
                    id: id(21),
                    target_id: id(20),
                    key_table_id: id(6),
                    constraint_ids: vec![],
                    target_kind: if is_bone {
                        BlendShapeTargetKind::Bone
                    } else {
                        BlendShapeTargetKind::Warp
                    },
                    keyforms: if is_bone {
                        DeltaKeyforms::Bone(vec![
                            DeltaBoneKeyform::default(),
                            DeltaBoneKeyform {
                                origin: Some(Vec2::new(2., 3.)),
                                ..Default::default()
                            },
                        ])
                    } else {
                        DeltaKeyforms::Warp(vec![
                            DeltaWarpKeyform {
                                points: vec![Vec2::default(); 4],
                                ..Default::default()
                            },
                            DeltaWarpKeyform {
                                points: vec![Vec2::new(2., 3.); 4],
                                ..Default::default()
                            },
                        ])
                    },
                },
            )
        })?;
        doc.tabs.mode = crate::timeline::TargetMode::Setup;
        let object = ObjectRef::new(
            if is_bone {
                ObjectKind::Bone
            } else {
                ObjectKind::Deformer
            },
            id(20),
        );
        if is_bone {
            doc.set_preview_parameter(&id(5), 0.)?;
            let old = doc.model().bone(&id(20)).unwrap().clone();
            let blend = doc.model().blend_binding(&id(21)).unwrap().clone();
            doc.set_object_property(
                &object,
                crate::property::bone::X.path,
                serde_json::json!(10.),
            )?;
            assert_eq!(doc.model().bone(&id(20)).unwrap().setup.x, 10.);
            assert_eq!(doc.model().blend_binding(&id(21)), Some(&blend));
            doc.undo()?;
            assert_eq!(doc.model().bone(&id(20)), Some(&old));
            continue;
        }
        doc.select_object(object.clone())?;
        doc.focus_parameter(&id(5))?;
        doc.set_preview_parameter(&id(5), 0.)?;
        let scene = capture_scene(&mut doc)?;
        assert!(matches!(
            ControlEdit::describe(&doc, &scene, &object)?,
            ControlDescription::Writable(_)
        ));
        let base = doc.model().transform(&id(20)).unwrap().clone();
        let blend = doc.model().blend_binding(&id(21)).unwrap().clone();
        let edit = ControlEdit::prepare(&doc, &scene, &object)?;
        doc.begin_control_edit(std::slice::from_ref(&edit))?;
        doc.preview_control_edit(
            std::slice::from_ref(&edit),
            &[],
            ControlChange::MoveAll(d(10., 4.)),
        )?;
        assert_ne!(doc.model().transform(&id(20)), Some(&base));
        assert_eq!(doc.model().blend_binding(&id(21)), Some(&blend));
        doc.finish_edit()?;
        assert_eq!(doc.history_lengths(), (1, 0));
        doc.undo()?;
        assert_eq!(doc.model().transform(&id(20)), Some(&base));
        if !is_bone {
            // Bezier handles refine the conversion lattice. Existing blend
            // deltas must follow that topology, including undo/cancel.
            for cancel in [true, false] {
                let scene = capture_scene(&mut doc)?;
                let edit = ControlEdit::prepare(&doc, &scene, &object)?;
                doc.begin_control_edit(std::slice::from_ref(&edit))?;
                let selected = [ComponentRef {
                    object: object.clone(),
                    id: crate::warp_bezier::component_id(0, 2),
                }];
                doc.preview_control_edit(
                    std::slice::from_ref(&edit),
                    &selected,
                    ControlChange::Translate(d(10., 4.)),
                )?;
                let model = doc.model();
                let warp = &model.transform(&id(20)).unwrap().warp;
                assert_eq!((warp.rows, warp.columns), (1, 1));
                let DeltaKeyforms::Warp(forms) = &model.blend_binding(&id(21)).unwrap().keyforms
                else {
                    panic!()
                };
                assert_eq!(forms[0].points, vec![Vec2::default(); 4]);
                for p in &forms[1].points {
                    close(p.x, 2.);
                    close(p.y, 3.);
                }
                drop(model);
                if cancel {
                    doc.cancel_edit();
                } else {
                    doc.finish_edit()?;
                    doc.undo()?;
                }
                assert_eq!(doc.model().transform(&id(20)), Some(&base));
                assert_eq!(doc.model().blend_binding(&id(21)), Some(&blend));
            }
        }
    }
    Ok(())
}
#[test]
fn blend_initial_target_uses_only_an_unambiguous_stored_keyform() -> anyhow::Result<()> {
    for state in ["stored", "between_keys", "ambiguous", "constrained"] {
        let (mut doc, _dir) = fixture_with_setup(0.5, true, false, |e| {
            let mut p = e.read_document()?.parameter(&id(5)).unwrap().clone();
            p.default_value = if state == "between_keys" { 0.5 } else { 1. };
            e.replace_parameter(p)?;
            if state == "constrained" {
                let mut p = e.read_document()?.parameter(&id(8)).unwrap().clone();
                p.default_value = 0.99;
                e.replace_parameter(p)?;
            }
            if state == "ambiguous" {
                e.create_parameter(Parameter {
                    id: id(14),
                    name: "Other blend".into(),
                    minimum: 0.,
                    maximum: 1.,
                    default_value: 1.,
                    kind: ParameterKind::BlendShape,
                    ..Default::default()
                })?;
                crate::test_sdk::insert_blend_table(
                    e,
                    BlendShapeKeyTable {
                        id: id(15),
                        parameter_id: id(14),
                        keys: vec![0., 1.],
                        base_key_idx: 0,
                        samples: vec![],
                        base_sample_id: String::new(),
                    },
                )?;
                crate::test_sdk::insert_blend_binding(
                    e,
                    BlendShapeBinding {
                        constraint_mix: Default::default(),
                        id: id(16),
                        target_id: id(1),
                        target_kind: BlendShapeTargetKind::Mesh,
                        key_table_id: id(15),
                        constraint_ids: vec![],
                        keyforms: DeltaKeyforms::Mesh(vec![
                            DeltaMeshKeyform {
                                positions: vec![Vec2::default(); 3],
                                ..Default::default()
                            },
                            DeltaMeshKeyform {
                                positions: vec![Vec2::new(6., 8.); 3],
                                ..Default::default()
                            },
                        ]),
                    },
                )?;
            }
            Ok(())
        })?;
        assert!(doc.context().parameter_focus.is_none());
        assert!(doc.context().active_binding.is_none());
        let scene = capture_scene(&mut doc)?;
        if state != "stored" {
            let error = ControlEdit::prepare(&doc, &scene, &target())
                .err()
                .unwrap()
                .to_string();
            assert!(error.contains("Smile"), "{state}: {error}");
            if state == "ambiguous" {
                assert!(error.contains("Other blend"), "{error}");
            }
            if state == "constrained" {
                assert!(error.contains("constraints"), "{error}");
            }
            assert!(matches!(
                ControlEdit::describe(&doc, &scene, &target())?,
                ControlDescription::ReadOnly(_)
            ));
            assert_eq!(doc.history_lengths(), (0, 0));
            assert!(!doc.has_pending_edit());
            continue;
        }
        let edit = ControlEdit::prepare(&doc, &scene, &target())?;
        let crate::control_edit::EditOriginal::BlendBinding(original) = &edit.original else {
            panic!("initial target must be the active delta")
        };
        assert_eq!(original.id, id(7));
        assert_eq!(edit.slot(), Some(1));
        assert!(
            matches!(ControlEdit::describe(&doc,&scene,&target())?,ControlDescription::Writable(w) if w.label.contains("Smile = 1"))
        );
        let base = doc.model().mesh(&id(1)).unwrap().clone();
        let ordinary = doc.model().binding(&id(9)).unwrap().clone();
        doc.begin_control_edit(std::slice::from_ref(&edit))?;
        preview(&mut doc, &edit, 10.)?;
        let actual = doc.snapshot()?.viewport_frame.drawables[0].positions[0];
        close(actual.x, scene.mesh(&id(1)).unwrap().vertices[0].1.x + 10.);
        close(actual.y, scene.mesh(&id(1)).unwrap().vertices[0].1.y + 4.);
        assert_eq!(doc.model().mesh(&id(1)), Some(&base));
        assert_eq!(doc.model().binding(&id(9)), Some(&ordinary));
        doc.finish_edit()?;
        assert_eq!(doc.history_lengths(), (1, 0));
        doc.undo()?;
        assert_eq!(doc.model().blend_binding(&id(7)), Some(original));
        doc.focus_parameter(&id(5))?;
        let explicit = ControlEdit::prepare(&doc, &scene, &target())?;
        assert_eq!(explicit.original.id(), edit.original.id());
        assert_eq!(explicit.slot(), edit.slot());
    }
    Ok(())
}

#[test]
fn parameter_deform_drag_inverts_glue_without_changing_base() -> anyhow::Result<()> {
    for cancel in [true, false] {
        let (mut doc, _dir) = fixture_with_setup(0.5, false, true, |e| {
            e.create_parameter(Parameter {
                id: id(40),
                name: "Turn".into(),
                minimum: -1.,
                maximum: 1.,
                ..Default::default()
            })?;
            e.edit_function(function::FunctionEdit::AddDeformGrid {
                id: id(41),
                mesh: id(1),
                axes: vec![BindingAxis::new(&id(40), vec![0.])],
            })
        })?;
        doc.open_parameter_timeline(&id(40))?;
        doc.tabs.activate_character(&id(40), "Turn");
        let scene = capture_scene(&mut doc)?;
        let original = doc.model().mesh(&id(1)).unwrap().clone();
        let edit = ControlEdit::prepare(&doc, &scene, &target())?;
        doc.begin_control_edit(std::slice::from_ref(&edit))?;
        for dx in [2., 4., 6.] {
            preview(&mut doc, &edit, dx)?;
            let actual = doc
                .snapshot()?
                .viewport_frame
                .drawables
                .iter()
                .find(|m| m.id == id(1))
                .unwrap()
                .positions[0];
            close(actual.x, scene.mesh(&id(1)).unwrap().vertices[0].1.x + dx);
            assert_eq!(doc.model().mesh(&id(1)), Some(&original));
        }
        if cancel {
            doc.cancel_edit();
            assert_eq!(doc.history_lengths(), (0, 0));
        } else {
            doc.finish_edit()?;
            assert_eq!(doc.history_lengths(), (1, 0));
            doc.undo()?;
        }
        assert_eq!(doc.model().mesh(&id(1)), Some(&original));
        assert_eq!(
            capture_scene(&mut doc)?.mesh(&id(1)).unwrap().vertices,
            scene.mesh(&id(1)).unwrap().vertices
        );
    }
    Ok(())
}
