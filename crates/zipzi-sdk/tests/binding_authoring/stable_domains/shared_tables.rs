use super::*;

#[test]
fn shared_blend_move_across_base_keeps_each_form_with_its_sample() {
    let mut s = shared();
    let before = s.snapshot().document().clone();
    let old = before.blend_key_table(&id(1701)).unwrap();
    let moved = old.samples[0].id.clone();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: old.id.clone(),
            operation: BO::Move {
                sample_id: moved.clone(),
                value: 0.5,
            },
        }),
    );
    let after = s.snapshot().document();
    let table = after.blend_key_table(&old.id).unwrap();
    assert_eq!(table.base_sample_id, old.base_sample_id);
    assert_eq!(table.base_key_idx, 0);
    assert_eq!(table.samples[1].id, moved);
    for binding in [1702, 1703] {
        let DeltaKeyforms::Mesh(previous) = &before.blend_binding(&id(binding)).unwrap().keyforms
        else {
            panic!()
        };
        let DeltaKeyforms::Mesh(current) = &after.blend_binding(&id(binding)).unwrap().keyforms
        else {
            panic!()
        };
        for (form, previous_slot) in current.iter().zip([1, 0, 2]) {
            assert_eq!(form, &previous[previous_slot]);
        }
    }
}

#[test]
fn inserting_then_removing_a_sample_restores_sparse_channels_and_the_inactive_base() {
    let mut s = shared();
    let mut binding = s
        .snapshot()
        .document()
        .blend_binding(&id(1702))
        .unwrap()
        .clone();
    let DeltaKeyforms::Mesh(forms) = &mut binding.keyforms else {
        panic!()
    };
    forms[0].opacity = Some(0.);
    forms[1].positions.fill(Vec2::new(7., -3.));
    forms[1].screen = Some([0.75; 3]);
    forms[2].multiply = Some([0.5; 3]);
    s.edit("sparse channels", |e| e.replace_blend_binding(binding))
        .unwrap();
    let before = s.snapshot().document().clone();
    let apply_table = |s: &mut AuthoringSession, operation| {
        apply(
            s,
            E::Blend(B::Table {
                id: id(1701),
                operation,
            }),
        )
    };
    apply_table(
        &mut s,
        BO::Insert {
            sample: BindingSample {
                id: id(1704),
                value: 0.5,
            },
        },
    );
    let inserted = s.snapshot().document();
    let DeltaKeyforms::Mesh(forms) = &inserted.blend_binding(&id(1702)).unwrap().keyforms else {
        panic!()
    };
    assert_eq!(forms[2].multiply, Some([0.25; 3]));
    assert_eq!(forms[2].screen, None);
    assert_eq!(forms[2].positions[0], Vec2::new(4., 0.));
    apply_table(
        &mut s,
        BO::Delete {
            sample_id: id(1704),
            replacement_base: None,
        },
    );
    let restored = roundtrip(&s);
    for n in [1702, 1703] {
        assert_eq!(restored.blend_binding(&id(n)), before.blend_binding(&id(n)));
    }
}

#[test]
fn shared_blend_insert_move_rebase_updates_every_user_and_ordinary_grid() {
    let mut s = shared();
    let initial = s.snapshot().document().clone();
    // The base entry is authoring content even though evaluation ignores it.
    let mut authored = s
        .snapshot()
        .document()
        .blend_binding(&id(1702))
        .unwrap()
        .clone();
    if let DeltaKeyforms::Mesh(f) = &mut authored.keyforms {
        f[1].positions.fill(Vec2::new(91., 37.));
    }
    s.edit("authored base entry", |e| e.replace_blend_binding(authored))
        .unwrap();
    let original = s
        .snapshot()
        .document()
        .blend_binding(&id(1702))
        .unwrap()
        .keyforms
        .clone();
    let table = id(1701);
    let single = s.snapshot().document().clone();
    assert!(std::ptr::eq(
        initial.weight_function(&table).unwrap(),
        single.weight_function(&table).unwrap()
    ));
    assert!(std::ptr::eq(
        initial.delta_function(&id(1703)).unwrap(),
        single.delta_function(&id(1703)).unwrap()
    ));
    assert_ne!(
        initial.delta_function(&id(1702)),
        single.delta_function(&id(1702))
    );
    let before: Vec<_> = (0..=16)
        .map(|i| {
            frame(&s, 0.37, i as f32 / 8. - 1.).drawables[0]
                .positions
                .clone()
        })
        .collect();
    let old = s
        .snapshot()
        .document()
        .blend_key_table(&table)
        .unwrap()
        .clone();
    let sample = id(1704);
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::Insert {
                sample: BindingSample {
                    id: sample.clone(),
                    value: 0.5,
                },
            },
        }),
    );
    let inserted = s.snapshot().document().clone();
    let weights = inserted.weight_function(&table).unwrap();
    assert_eq!(weights.definition.samples[2].id, sample);
    assert_eq!(weights.definition.samples[2].value, 0.5);
    let reopened = roundtrip(&s);
    assert_eq!(reopened.weight_function(&table), Some(weights));
    for n in [1702, 1703] {
        let delta = inserted.delta_function(&id(n)).unwrap();
        assert_eq!(
            delta.call.weights.as_ref().unwrap().table.as_deref(),
            Some(weights.call.id.as_str())
        );
        assert_eq!(reopened.delta_function(&id(n)), Some(delta));
        let DeltaKeyforms::Mesh(f) = &s
            .snapshot()
            .document()
            .blend_binding(&id(n))
            .unwrap()
            .keyforms
        else {
            panic!()
        };
        assert_eq!(f[2].sample_id, sample);
        assert_eq!(f[2].positions[0].x, 4.);
    }
    let DeltaKeyforms::Mesh(original_forms) = &original else {
        panic!()
    };
    let DeltaKeyforms::Mesh(after_insert) = &s
        .snapshot()
        .document()
        .blend_binding(&id(1702))
        .unwrap()
        .keyforms
    else {
        panic!()
    };
    for (before, after) in
        original_forms
            .iter()
            .zip([&after_insert[0], &after_insert[1], &after_insert[3]])
    {
        assert_eq!(before, after);
    }
    let base = old.samples[2].id.clone();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::SetBase {
                sample_id: base.clone(),
            },
        }),
    );
    assert_eq!(
        s.snapshot()
            .document()
            .blend_key_table(&table)
            .unwrap()
            .base_sample_id,
        base
    );
    assert_eq!(
        s.snapshot()
            .document()
            .mesh(MESH_ID)
            .unwrap()
            .base_positions[0]
            .x,
        56.
    );
    assert_eq!(
        s.snapshot()
            .document()
            .binding(BINDING_ID)
            .cloned()
            .unwrap()
            .columns
            .positions(0)
            .unwrap()[0]
            .x,
        56.
    );
    for (i, expected) in before.iter().enumerate() {
        for (a, b) in frame(&s, 0.37, i as f32 / 8. - 1.).drawables[0]
            .positions
            .iter()
            .zip(expected)
        {
            assert!((a.x - b.x).abs() < 2e-5);
        }
    }
    let rebased = roundtrip(&s);
    assert_eq!(
        rebased
            .weight_function(&table)
            .unwrap()
            .definition
            .base_sample_id,
        base
    );
    assert_eq!(
        rebased
            .mesh_shape(BINDING_ID)
            .unwrap()
            .columns()
            .positions
            .unwrap()[0][0]
            .x,
        56.
    );
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().weight_function(&table),
        Some(weights)
    );
    s.redo(s.version()).unwrap();
    for n in [1702, 1703] {
        assert_eq!(
            s.snapshot().document().delta_function(&id(n)),
            rebased.delta_function(&id(n))
        );
    }
    let p = crate::support::binding(
        &s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::Move {
                sample_id: sample.clone(),
                value: 0.6,
            },
        }),
    )
    .unwrap();
    s.publish(p.1).unwrap();
    let t = s.snapshot().document().blend_key_table(&table).unwrap();
    assert_eq!(
        t.samples.iter().find(|k| k.id == sample).unwrap().value,
        0.6
    );
    let handle = {
        let kind = ObjectKind::BindingSample;
        let object_id = (&sample).to_owned();
        s.snapshot()
            .document()
            .require_object(kind, &object_id)
            .map(|()| (kind, object_id, s.read_snapshot().source))
    }
    .unwrap();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::Delete {
                sample_id: sample.clone(),
                replacement_base: None,
            },
        }),
    );
    s.undo(s.version()).unwrap();
    assert!(s
        .snapshot()
        .document()
        .contains_object(ObjectKind::BindingSample, &sample));
    assert!((s.read_snapshot().source != handle.2));
}

#[test]
fn pending_shared_table_builds_from_empty_and_samples_its_retained_domain() {
    let mut s = shared();
    let table = id(1950);
    apply(
        &mut s,
        E::Blend(B::CreateTable {
            table: BlendShapeKeyTable {
                id: table.clone(),
                parameter_id: String::new(),
                samples: vec![],
                base_sample_id: String::new(),
                keys: vec![],
                base_key_idx: 0,
            },
        }),
    );
    apply(
        &mut s,
        E::Blend(B::CreateBinding {
            id: id(1951),
            target_id: MESH_ID.into(),
            target_kind: BlendShapeTargetKind::Mesh,
            key_table_id: table.clone(),
        }),
    );
    for (n, v) in [(1952, -1.), (1953, 1.)] {
        apply(
            &mut s,
            E::Blend(B::Table {
                id: table.clone(),
                operation: BO::Insert {
                    sample: BindingSample {
                        id: id(n),
                        value: v,
                    },
                },
            }),
        );
    }
    let mut binding = s
        .snapshot()
        .document()
        .blend_binding(&id(1951))
        .unwrap()
        .clone();
    if let DeltaKeyforms::Mesh(f) = &mut binding.keyforms {
        f[1].positions.fill(Vec2::new(6., 0.));
    }
    s.edit("pending deltas", |e| e.replace_blend_binding(binding))
        .unwrap();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::Insert {
                sample: BindingSample {
                    id: id(1954),
                    value: 0.,
                },
            },
        }),
    );
    let DeltaKeyforms::Mesh(f) = &s
        .snapshot()
        .document()
        .blend_binding(&id(1951))
        .unwrap()
        .keyforms
    else {
        panic!()
    };
    assert_eq!(f[1].positions[0].x, 3.);
    let before = frame(&s, 0.4, 0.).drawables[0].positions[0].x;
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::SetParameter {
                parameter_id: id(1700),
            },
        }),
    );
    assert_eq!(frame(&s, 0.4, 0.).drawables[0].positions[0].x, before + 3.);
    let stale = s.begin_draft();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.clone(),
            operation: BO::SetParameter {
                parameter_id: String::new(),
            },
        }),
    );
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.publish(stale.prepare("old sample").unwrap())
            .unwrap_err()
            .code,
        "STALE_SOURCE"
    );
    roundtrip(&s);
}

#[test]
fn shared_base_removal_and_table_switch_preserve_retained_samples_or_require_reset() {
    let mut s = shared();
    let old = s
        .snapshot()
        .document()
        .blend_key_table(&id(1701))
        .unwrap()
        .clone();
    let endpoints = [
        frame(&s, 0.37, -1.).drawables[0].positions.clone(),
        frame(&s, 0.37, 1.).drawables[0].positions.clone(),
    ];
    let handle = {
        let kind = ObjectKind::BindingSample;
        let object_id = (&old.base_sample_id).to_owned();
        s.snapshot()
            .document()
            .require_object(kind, &object_id)
            .map(|()| (kind, object_id, s.read_snapshot().source))
    }
    .unwrap();
    let plan = crate::support::binding(
        &s,
        E::Blend(B::Table {
            id: old.id.clone(),
            operation: BO::Delete {
                sample_id: old.base_sample_id.clone(),
                replacement_base: Some(old.samples[0].id.clone()),
            },
        }),
    )
    .unwrap();
    let conversion = &plan.0.report;
    assert_eq!(conversion.losses.len(), 1);
    s.publish(plan.1).unwrap();
    for (i, value) in [-1., 1.].into_iter().enumerate() {
        assert_eq!(frame(&s, 0.37, value).drawables[0].positions, endpoints[i]);
    }
    let source = s
        .snapshot()
        .document()
        .blend_key_table(&old.id)
        .unwrap()
        .clone();
    apply(
        &mut s,
        E::Blend(B::CreateTable {
            table: BlendShapeKeyTable {
                id: id(1990),
                parameter_id: source.parameter_id.clone(),
                keys: source.keys.clone(),
                base_key_idx: source.base_key_idx,
                samples: vec![],
                base_sample_id: String::new(),
            },
        }),
    );
    let switch = crate::support::binding(
        &s,
        E::Blend(B::SetBindingTable {
            id: id(1702),
            key_table_id: id(1990),
            reset: false,
        }),
    )
    .unwrap();
    let target = s.snapshot().document().blend_key_table(&id(1990)).unwrap();
    assert_eq!(switch.0.report.reconstructed.len(), source.samples.len());
    for domains in [&switch.0.report.domain, &switch.0.report.result_domain] {
        let domain = domains.iter().find(|d| d.owner == id(1702)).unwrap();
        assert_eq!(domain.interval.parameter_id, source.parameter_id);
        assert_eq!(
            domain.interval.minimum,
            source.samples.first().unwrap().value
        );
        assert_eq!(
            domain.interval.maximum,
            source.samples.last().unwrap().value
        );
    }

    for ((transfer, before), after) in switch
        .0
        .report
        .reconstructed
        .iter()
        .zip(&source.samples)
        .zip(&target.samples)
    {
        use zipzi_core::document::ConversionElement::Keyform;
        assert_eq!(
            transfer.destination.element,
            Keyform(vec![after.id.clone()])
        );
        assert_eq!(
            transfer.sources[0].0.element,
            Keyform(vec![before.id.clone()])
        );
        assert_eq!(transfer.sources[0].1, 1.);
    }
    s.publish(switch.1).unwrap();
    for (i, value) in [-1., 1.].into_iter().enumerate() {
        assert_eq!(frame(&s, 0.37, value).drawables[0].positions, endpoints[i]);
    }
    assert_eq!(
        s.snapshot()
            .document()
            .blend_binding(&id(1703))
            .unwrap()
            .key_table_id,
        old.id
    );
    let before = s.version();
    let history = s.history_state();
    assert_eq!(
        crate::support::binding(
            &s,
            E::Blend(B::SetBindingTable {
                id: id(1702),
                key_table_id: String::new(),
                reset: false
            })
        )
        .unwrap_err()
        .code
        .as_str(),
        "BLEND_REMAP_REQUIRED"
    );
    assert_eq!(s.version(), before);
    assert_eq!(s.history_state(), history);
    let plan = crate::support::binding(
        &s,
        E::Blend(B::SetBindingTable {
            id: id(1702),
            key_table_id: String::new(),
            reset: true,
        }),
    )
    .unwrap();
    let conversion = &plan.0.report;
    assert_eq!(conversion.losses.len(), 1);
    s.publish(plan.1).unwrap();
    assert!(!s
        .snapshot()
        .document()
        .blend_binding_active(s.snapshot().document().blend_binding(&id(1702)).unwrap()));
    roundtrip(&s);
    while !s
        .snapshot()
        .document()
        .contains_object(ObjectKind::BindingSample, &old.base_sample_id)
    {
        s.undo(s.version()).unwrap();
    }
    assert!((s.read_snapshot().source != handle.2));
}

#[test]
fn affine_reparent_transforms_shared_mesh_deltas_without_translation_or_identity_loss() {
    use zipzi_sdk::{ReparentContext, ReparentEdit, ReparentStrategy};
    let mut s = shared();
    let root = id(2700);
    s.edit("static reflected rotation", |e| {
        e.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: root.clone(),
                base_angle: 17.,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: 5.,
                    y: -3.,
                    rotation: 23.,
                    scale_x: 1.2,
                    scale_y: 1.2,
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
    let handles: Vec<_> = [1702, 1703]
        .iter()
        .map(|&n| {
            {
                let kind = ObjectKind::BlendBinding;
                let object_id = (&id(n)).to_owned();
                s.snapshot()
                    .document()
                    .require_object(kind, &object_id)
                    .map(|()| (kind, object_id, s.read_snapshot().source))
            }
            .unwrap()
        })
        .collect();
    let original: Vec<_> = (0..=8)
        .flat_map(|p| (0..=8).map(move |b| (p, b)))
        .map(|(p, b)| {
            (
                (p, b),
                frame(&s, p as f32 / 8., b as f32 / 4. - 1.).drawables[0]
                    .positions
                    .clone(),
            )
        })
        .collect();
    let plan = crate::support::binding(
        &s,
        E::Reparent(ReparentEdit {
            placement: None,
            sources: vec![MESH_ID.into()],
            parent_id: root.clone(),
            strategy: ReparentStrategy::PreserveParameterDomain,
            tolerance: 0.1,
            relative_tolerance: 1e-6,
            context: Some(ReparentContext {
                parameter_values: Default::default(),
                parameter_domain: vec![
                    zipzi_core::document::ConversionDomain {
                        parameter_id: PARAMETER_ID.into(),
                        minimum: 0.,
                        maximum: 1.,
                    },
                    zipzi_core::document::ConversionDomain {
                        parameter_id: id(1700),
                        minimum: -1.,
                        maximum: 1.,
                    },
                ],
                edit_time_seconds: 0.,
            }),
        }),
    )
    .unwrap();
    assert!(plan.0.report.affected.contains(&id(1702)));
    assert!(plan.0.report.affected.contains(&id(1703)));
    assert!(plan.0.report.generated.is_empty());
    assert!(plan.0.report.deleted.is_empty());
    s.publish(plan.1).unwrap();
    for ((p, b), expected) in &original {
        for (a, b) in frame(&s, *p as f32 / 8., *b as f32 / 4. - 1.).drawables[0]
            .positions
            .iter()
            .zip(expected)
        {
            assert!((a.x - b.x).hypot(a.y - b.y) < 0.0001);
        }
    }
    for handle in handles {
        assert!(s.snapshot().document().contains_object(handle.0, &handle.1));
    }
    roundtrip(&s);
    s.undo(s.version()).unwrap();
    s.redo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().mesh(MESH_ID).unwrap().parent(),
        root
    );
}

#[test]
fn delta_mix_is_per_connection_across_shared_sample_moves_and_undo() {
    use zipzi_core::BlendConstraintMix::{Minimum, Multiply};
    let mut s = shared();
    for (n, parameter_id, weight) in [(1710, PARAMETER_ID.into(), 0.8), (1711, id(1600), 0.6)] {
        apply(
            &mut s,
            E::Blend(B::CreateConstraint {
                constraint: BlendShapeConstraint {
                    id: id(n),
                    parameter_id,
                    samples: vec![],
                    keys: vec![0., 1.],
                    weights: vec![weight, weight],
                },
            }),
        );
    }
    for n in [1702, 1703] {
        let mut binding = s
            .snapshot()
            .document()
            .blend_binding(&id(n))
            .unwrap()
            .clone();
        binding.constraint_ids = vec![id(1710), id(1711)];
        s.edit("link constraints", |e| e.replace_blend_binding(binding))
            .unwrap();
    }
    let check = |s: &AuthoringSession, x: f32, mix: BlendConstraintMix| {
        let doc = s.snapshot().document();
        let mut total = 0.;
        for (n, expected, weight) in [
            (1702, Minimum, 0.6),
            (1703, mix, if mix == Minimum { 0.6 } else { 0.48 }),
        ] {
            let b = doc.blend_binding(&id(n)).unwrap();
            assert_eq!(b.constraint_mix, expected);
            let sample = |x| evaluation::evaluate_blend_binding(doc, &[(id(1700), x)].into(), b);
            assert!(sample(0.).is_empty());
            let selected = sample(x);
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].0, 2);
            assert!((selected[0].1 - weight).abs() < 1e-6);
            total += weight * 8.;
        }
        let pos = |x| frame(s, 0., x).drawables[0].positions[0].x;
        assert!((pos(x) - pos(0.) - total).abs() < 1e-5);
    };
    check(&s, 1., Minimum);
    let mut binding = s
        .snapshot()
        .document()
        .blend_binding(&id(1703))
        .unwrap()
        .clone();
    binding.constraint_mix = Multiply;
    s.edit("multiply only this connection", |e| {
        e.replace_blend_binding(binding)
    })
    .unwrap();
    check(&s, 1., Multiply);
    let table = id(1701);
    let sample_id = s
        .snapshot()
        .document()
        .blend_key_table(&table)
        .unwrap()
        .samples[2]
        .id
        .clone();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table,
            operation: BO::Move {
                sample_id,
                value: 0.75,
            },
        }),
    );
    check(&s, 0.75, Multiply);
    let reopened = roundtrip(&s);
    for n in [1702, 1703] {
        assert_eq!(
            reopened.delta_function(&id(n)),
            s.snapshot().document().delta_function(&id(n))
        );
    }
    let err = reopened.check_flat_export(None).unwrap_err();
    assert!(err.message.contains(&id(1703)));
    assert!(!err.message.contains(&id(1702)));
    s.undo(s.version()).unwrap();
    check(&s, 1., Multiply);
    s.undo(s.version()).unwrap();
    check(&s, 1., Minimum);
}
