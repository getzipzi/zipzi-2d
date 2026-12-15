use super::*;
use zipzi_core::BindingAxisEditing;
use zipzi_core::WarpBezierEvaluation;

#[test]
fn warp_grid_add_insert_reduce_preserves_controllers_and_domain() {
    let mut s = base();
    let t = id(1620);
    let b = id(1621);
    let points = vec![
        Vec2::new(0., 0.),
        Vec2::new(1., 0.),
        Vec2::new(0., 1.),
        Vec2::new(1., 1.),
    ];
    let bezier = WarpBezier::from_lattice(1, 1, true, &points);
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                crate::support::insert_transform(
                    e,
                    Transform {
                        id: t.clone(),
                        data: TransformData::Warp(WarpTransform {
                            rows: 1,
                            columns: 1,
                            quad: true,
                            points,
                            bezier: Some(bezier),
                        }),
                        ..Default::default()
                    },
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("warp")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    apply(
        &mut s,
        E::Grid(G::Create {
            id: b.clone(),
            target: T::Scene(t.clone()),
        }),
    );
    op(
        &mut s,
        &b,
        O::AddAxis {
            axis: BindingAxis::new(PARAMETER_ID, vec![0., 1.]),
        },
    );
    let binding = s.snapshot().document().scene_binding(&b).unwrap();
    let axis = binding.axes[0].id.clone();
    let mut f = match &binding.track {
        SceneTrack::Warp { keyforms, .. } => keyforms[1].clone(),
        _ => panic!(),
    };
    for p in &mut f.positions {
        p.x += 0.4;
    }
    for n in &mut f.bezier.as_mut().unwrap().nodes {
        n.position.x += 0.4;
        for p in &mut n.handles {
            p.x += 0.4;
        }
    }
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                e.set_scene_keyform(&b, SceneKeyform::Warp(f))
            })
            .and_then(|value| {
                let prepared = draft.prepare("warp pose")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    let expected = frame(&s, 0.3, 0.)
        .deformers
        .into_iter()
        .find(|d| d.id == t)
        .unwrap()
        .points;
    op(
        &mut s,
        &b,
        O::InsertSample {
            axis_id: axis.clone(),
            id: id(1622),
            value: 0.3,
        },
    );
    let inserted = s.snapshot().document().clone();
    let Some(zipzi_core::state::SceneFunction::Warp(warp)) = inserted.scene_function(&b) else {
        panic!("expected a Warp source");
    };
    assert_eq!(warp.call.arguments[&axis].input().unwrap(), PARAMETER_ID);
    let row = &warp.definition.keyforms[1];
    assert!(row.keys.is_empty());
    assert_eq!(row.samples, [id(1622)]);
    assert!(row.bezier.is_some());
    assert_eq!(
        roundtrip(&s).scene_function(&b),
        inserted.scene_function(&b)
    );
    s.undo(s.version()).unwrap();
    assert_ne!(
        s.snapshot().document().scene_function(&b),
        inserted.scene_function(&b)
    );
    s.redo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().scene_function(&b),
        inserted.scene_function(&b)
    );
    let actual = frame(&s, 0.3, 0.)
        .deformers
        .into_iter()
        .find(|d| d.id == t)
        .unwrap()
        .points;
    for (a, b) in actual.iter().zip(&expected) {
        assert!((a.x - b.x).abs() < 1e-6);
    }
    op(
        &mut s,
        &b,
        O::RemoveAxis {
            axis_id: axis,
            reduction: Some(R::Slice(0.3)),
            keep_pending: false,
        },
    );
    assert_eq!(
        s.snapshot()
            .document()
            .transform(&t)
            .unwrap()
            .warp()
            .unwrap()
            .points,
        actual
    );
    assert!(s
        .snapshot()
        .document()
        .transform(&t)
        .unwrap()
        .warp()
        .unwrap()
        .bezier
        .is_some());
    roundtrip(&s);
}

#[test]
fn part_grid_remaps_offscreen_and_does_not_revive_old_static_appearance() {
    let mut s = base();
    let p = id(1630);
    let b = id(1631);
    let os = id(1632);
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                e.create_part({
                    let mut value = Part {
                        id: p.clone(),
                        ..Default::default()
                    };
                    value.runtime_id = value.id.clone();
                    value
                })?;
                e.create_scene_binding(SceneBinding {
                    id: b.clone(),
                    axes: vec![BindingAxis::new(PARAMETER_ID, vec![0., 1.])],
                    track: SceneTrack::Part {
                        target_id: p.clone().into(),
                        keyforms: vec![
                            PartKeyform {
                                keys: vec![0.],
                                draw_order: 3.,
                                ..Default::default()
                            },
                            PartKeyform {
                                keys: vec![1.],
                                draw_order: 17.,
                                ..Default::default()
                            },
                        ],
                    },
                })?;
                crate::support::insert_offscreen(
                    e,
                    Offscreen {
                        id: os.clone(),
                        runtime_id: "offscreen".into(),
                        part_id: p.clone(),
                        part_keyform_indices: vec![1, 0],
                        keyforms: vec![
                            OffscreenKeyform {
                                opacity: 0.2,
                                ..Default::default()
                            },
                            OffscreenKeyform {
                                opacity: 0.8,
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    },
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("part/offscreen")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    let before = s.snapshot().document().clone();
    let original = before.part_grid(&b).unwrap();
    let primary = original.definition.axes[0].id.clone();
    assert_eq!(
        original.call.arguments[&primary].input().unwrap(),
        PARAMETER_ID
    );
    assert_eq!(
        original.application.target,
        zipzi_core::function::Target::Part { part_id: p.clone() }
    );
    assert!(original
        .definition
        .keyforms
        .iter()
        .all(|k| k.keys.is_empty()));
    op(
        &mut s,
        &b,
        O::InsertSample {
            axis_id: primary.clone(),
            id: id(1633),
            value: 0.5,
        },
    );
    let after = s.snapshot().document().clone();
    let grid = after.part_grid(&b).unwrap();
    assert_eq!(grid.call, original.call);
    assert_eq!(grid.definition.keyforms[1].samples, [id(1633)]);
    assert_eq!(grid.definition.keyforms[1].draw_order, 10.);
    let mapped = &after.offscreen_function(&os).unwrap().definition;
    assert_eq!(mapped.part_keyform_indices, [1, 2, 0]);
    assert!((mapped.keyforms[2].opacity - 0.5).abs() < 1e-6);
    let shown = frame(&s, 0.5, 0.)
        .offscreens
        .into_iter()
        .find(|o| o.id == os)
        .unwrap();
    assert!((shown.opacity - 0.5).abs() < 1e-6);
    let compare = |a: &zipzi_core::state::DocumentState,
                   b_doc: &zipzi_core::state::DocumentState| {
        assert_eq!(a.part_grid(&b), b_doc.part_grid(&b));
        assert_eq!(a.offscreen_function(&os), b_doc.offscreen_function(&os));
    };
    compare(&roundtrip(&s), &after);
    s.undo(s.version()).unwrap();
    compare(s.snapshot().document(), &before);
    s.redo(s.version()).unwrap();
    compare(s.snapshot().document(), &after);
    s.undo(s.version()).unwrap();
    op(
        &mut s,
        &b,
        O::AddAxis {
            axis: BindingAxis::new(id(1600), vec![-1., 1.]),
        },
    );
    let expanded = s.snapshot().document().offscreen_function(&os).unwrap();
    assert_eq!(expanded.definition.keyforms.len(), 2);
    assert_eq!(expanded.definition.part_keyform_indices, [1, 0, 1, 0]);
    let secondary = s.snapshot().document().scene_binding(&b).unwrap().axes[1]
        .id
        .clone();
    assert_eq!(
        s.snapshot()
            .document()
            .offscreen(&os)
            .unwrap()
            .part_keyform_indices,
        vec![1, 0, 1, 0]
    );
    op(
        &mut s,
        &b,
        O::ReorderAxes {
            axis_ids: vec![secondary.clone(), primary.clone()],
        },
    );
    assert_eq!(
        s.snapshot()
            .document()
            .offscreen(&os)
            .unwrap()
            .part_keyform_indices,
        vec![1, 1, 0, 0]
    );
    op(
        &mut s,
        &b,
        O::RemoveAxis {
            axis_id: primary,
            reduction: Some(R::Resample(0.25)),
            keep_pending: false,
        },
    );
    op(
        &mut s,
        &b,
        O::RemoveAxis {
            axis_id: secondary,
            reduction: Some(R::Slice(1.)),
            keep_pending: false,
        },
    );
    assert_eq!(s.snapshot().document().part(&p).unwrap().draw_order, 6.5);
    let appearance = frame(&s, 0., 0.)
        .offscreens
        .into_iter()
        .find(|o| o.id == os)
        .unwrap();
    assert!((appearance.opacity - 0.65).abs() < 1e-6);
    let mut o = s.snapshot().document().offscreen(&os).unwrap().clone();
    let slot = o.part_keyform_indices[0] as usize;
    o.keyforms[slot].opacity = 0.33;
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| e.replace_offscreen(o))
            .and_then(|value| {
                let prepared = draft.prepare("static appearance")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    op(
        &mut s,
        &b,
        O::AddAxis {
            axis: BindingAxis::new(PARAMETER_ID, vec![0., 1.]),
        },
    );
    for v in [0., 0.4, 1.] {
        assert!(
            (frame(&s, v, 0.)
                .offscreens
                .iter()
                .find(|o| o.id == os)
                .unwrap()
                .opacity
                - 0.33)
                .abs()
                < 1e-6
        );
    }
    roundtrip(&s);
}

#[test]
fn glue_zero_axis_grid_conversion_uses_stable_samples() {
    let mut s = base();
    let g = id(1640);
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                crate::support::insert_glue(
                    e,
                    Glue {
                        id: g.clone(),
                        runtime_id: "glue".into(),
                        name: "glue".into(),
                        mesh_a_id: MESH_ID.into(),
                        mesh_b_id: MESH_ID.into(),
                        pairs: vec![],
                        intensity: 0.6,
                        binding: None,
                    },
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("glue")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    assert!(s.snapshot().document().glue_grid(&g).is_none());
    apply(
        &mut s,
        E::Grid(G::Create {
            id: g.clone(),
            target: T::Glue(g.clone()),
        }),
    );
    let created = roundtrip(&s);
    let empty = created.glue_grid(&g).unwrap();
    assert!(empty.definition.axes.is_empty());
    assert!(empty.definition.keyforms.is_empty());
    op(
        &mut s,
        &g,
        O::AddAxis {
            axis: BindingAxis::new(PARAMETER_ID, vec![0., 1.]),
        },
    );
    let a = s
        .snapshot()
        .document()
        .glue(&g)
        .unwrap()
        .binding
        .as_ref()
        .unwrap()
        .axes[0]
        .id
        .clone();
    let mut glue = s.snapshot().document().glue(&g).unwrap().clone();
    glue.binding.as_mut().unwrap().keyforms[1].intensity = 0.9;
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| e.replace_glue(glue))
            .and_then(|value| {
                let prepared = draft.prepare("glue pose")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    op(
        &mut s,
        &g,
        O::InsertSample {
            axis_id: a.clone(),
            id: id(1641),
            value: 0.5,
        },
    );
    let sampled = s.snapshot().document().clone();
    let grid = sampled.glue_grid(&g).unwrap();
    assert_eq!(grid.call.function_id, empty.call.function_id);
    assert_eq!(grid.call.arguments[&a].input().unwrap(), PARAMETER_ID);
    assert_eq!(grid.definition.keyforms[1].samples, [id(1641)]);
    assert!((grid.definition.keyforms[1].intensity - 0.75).abs() < 1e-6);
    assert_eq!(roundtrip(&s).glue_grid(&g), Some(grid));
    assert!(
        (s.snapshot()
            .document()
            .glue(&g)
            .unwrap()
            .binding
            .as_ref()
            .unwrap()
            .keyforms[1]
            .intensity
            - 0.75)
            .abs()
            < 1e-6
    );
    op(
        &mut s,
        &g,
        O::RemoveAxis {
            axis_id: a,
            reduction: Some(R::Slice(0.5)),
            keep_pending: false,
        },
    );
    assert!((s.snapshot().document().glue(&g).unwrap().intensity - 0.75).abs() < 1e-6);
    let reduced = roundtrip(&s);
    assert_eq!(reduced.glue_grid(&g), Some(empty));
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().document().glue_grid(&g), Some(grid));
    s.redo(s.version()).unwrap();
    assert_eq!(s.snapshot().document().glue_grid(&g), Some(empty));
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.snapshot()
            .document()
            .glue(&g)
            .unwrap()
            .binding
            .as_ref()
            .unwrap()
            .keyforms
            .len(),
        3
    );
}
