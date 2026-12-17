use super::*;
use zipzi_core::BindingAxisEditing;
use zipzi_core::WarpBezierEvaluation;

fn rejected_insertion(
    session: &AuthoringSession,
    owner: &str,
    axis: &str,
    sample: String,
    code: &str,
) {
    let version = session.version();
    let history = session.history_state();
    let before = session.snapshot().document().function_data().unwrap();
    let error = crate::support::binding(
        session,
        E::Grid(G::Edit {
            owner: owner.into(),
            operation: O::InsertSample {
                axis_id: axis.into(),
                id: sample,
                value: 0.5,
            },
        }),
    )
    .unwrap_err();
    assert_eq!(error.code.as_str(), code);
    assert_eq!(session.version(), version);
    assert_eq!(session.history_state(), history);
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        before
    );
}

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
    s.edit("warp", |e| {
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
    for controller in [
        None,
        Some(f.bezier.as_ref().unwrap().resized(WarpBezierGrid {
            rows: 2,
            columns: 2,
        })),
    ] {
        let mut other = f.clone();
        other.bezier = controller;
        s.edit("mismatched controller", |e| {
            e.set_scene_keyform(&b, SceneKeyform::Warp(other))
        })
        .unwrap();
        rejected_insertion(&s, &b, &axis, id(1622), "BEZIER_NOT_REPRESENTABLE");
        s.undo(s.version()).unwrap();
    }
    for p in &mut f.positions {
        p.x += 0.4;
    }
    for n in &mut f.bezier.as_mut().unwrap().nodes {
        n.position.x += 0.4;
        for p in &mut n.handles {
            p.x += 0.4;
        }
    }
    s.edit("warp pose", |e| {
        e.set_scene_keyform(&b, SceneKeyform::Warp(f))
    })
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
    let row = &warp.definition.table.rows[1];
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
    s.edit("part/offscreen", |e| {
        crate::support::insert_fixture_part(
            e,
            Part {
                id: p.clone(),
                ..Default::default()
            },
        )?;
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
    .unwrap();
    let before = s.snapshot().document().clone();
    let original = before.part_grid(&b).unwrap();
    let primary = original.definition.table.axes[0].id.clone();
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
        .table
        .rows
        .iter()
        .all(|k| k.keys.is_empty()));
    let mut flags = before.editor_state().clone();
    flags.objects.insert(
        os.clone(),
        zipzi_core::document::ObjectEditorState {
            locked: true,
            ..Default::default()
        },
    );
    s.edit("lock dependent offscreen", |e| {
        e.replace_editor_state(flags)
    })
    .unwrap();
    rejected_insertion(&s, &b, &primary, id(1633), "OBJECT_LOCKED");
    s.undo(s.version()).unwrap();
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
    assert_eq!(grid.definition.table.rows[1].samples, [id(1633)]);
    assert_eq!(grid.definition.table.rows[1].draw_order, 10.);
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
    s.edit("static appearance", |e| e.replace_offscreen(o))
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
    s.edit("glue", |e| {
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
    assert!(empty.definition.table.axes.is_empty());
    assert!(empty.definition.table.rows.is_empty());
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
    s.edit("glue pose", |e| e.replace_glue(glue)).unwrap();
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
    assert_eq!(grid.definition.table.rows[1].samples, [id(1641)]);
    assert!((grid.definition.table.rows[1].intensity - 0.75).abs() < 1e-6);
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

#[test]
fn glue_replacement_and_grid_conversion_share_one_normalized_source() {
    let mut session = base();
    let owner = id(1650);
    let x = BindingAxis::new(PARAMETER_ID, vec![0., 0.5, 1.]);
    let y = BindingAxis::new(id(1600), vec![-1., 1.]);
    let mut glue = Glue {
        id: owner.clone(),
        runtime_id: "glue".into(),
        name: "glue".into(),
        mesh_a_id: MESH_ID.into(),
        mesh_b_id: MESH_ID.into(),
        ..Default::default()
    };
    session
        .edit("create", |c| crate::support::insert_glue(c, glue.clone()))
        .unwrap();
    let keyforms = (0..6)
        .map(|i| GlueKeyform {
            samples: vec![x.samples[i % 3].id.clone(), y.samples[i / 3].id.clone()],
            intensity: i as f32 / 10.,
        })
        .collect();
    let axes = vec![x.clone(), y.clone()];
    glue.binding = Some(GlueBinding { axes, keyforms });
    // Deserialized binding axes contain samples, without derived numeric keys.
    let mut raw: Glue = serde_json::from_value(serde_json::to_value(&glue).unwrap()).unwrap();
    assert!(raw.binding.as_ref().unwrap().axes[0].keys.is_empty());
    let apply = |c: &mut zipzi_sdk::Commands<'_>, glue, operation| {
        c.replace_glue(glue)?;
        c.edit_binding_grid(
            G::Edit {
                owner: owner.clone(),
                operation,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    };
    session
        .edit("reorder", |c| {
            apply(
                c,
                raw.clone(),
                O::ReorderAxes {
                    axis_ids: vec![y.id.clone(), x.id.clone()],
                },
            )
        })
        .unwrap();
    let values = |s: &AuthoringSession| {
        roundtrip(s)
            .glue(&owner)
            .unwrap()
            .binding
            .as_ref()
            .unwrap()
            .keyforms
            .iter()
            .map(|row| row.intensity)
            .collect::<Vec<_>>()
    };
    assert_eq!(values(&session), [0., 0.3, 0.1, 0.4, 0.2, 0.5]);

    let binding = raw.binding.as_mut().unwrap();
    binding.axes[0].samples.clear();
    binding.axes[0].keys = x.keys;
    for row in &mut binding.keyforms {
        row.samples.clear();
    }
    session
        .edit("slice", |c| {
            apply(
                c,
                raw,
                O::RemoveAxis {
                    axis_id: x.id.clone(),
                    reduction: Some(R::Slice(0.5)),
                    keep_pending: false,
                },
            )
        })
        .unwrap();
    assert_eq!(values(&session), [0.1, 0.4]);
    session.undo(session.version()).unwrap();
    assert_eq!(values(&session), [0., 0.3, 0.1, 0.4, 0.2, 0.5]);
}
