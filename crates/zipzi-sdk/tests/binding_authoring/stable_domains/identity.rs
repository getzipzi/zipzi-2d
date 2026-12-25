use super::*;
use zipzi_core::BindingAxisEditing;

#[test]
fn stable_axis_sample_ids_roundtrip_and_stale_sources_do_not_revive() {
    let mut s = base();
    let old = s.snapshot().document().binding(BINDING_ID).unwrap().clone();
    let axis = old.axes[0].id.clone();
    let sample = old.axes[0].samples[0].id.clone();
    op(
        &mut s,
        BINDING_ID,
        O::AddAxis {
            axis: BindingAxis::new(id(1600), vec![-1., 1.]),
        },
    );
    let stale = s.begin_draft();
    let b = s.snapshot().document().binding(BINDING_ID).unwrap().clone();
    op(
        &mut s,
        BINDING_ID,
        O::ReorderAxes {
            axis_ids: vec![b.axes[1].id.clone(), b.axes[0].id.clone()],
        },
    );
    let receipt = op(
        &mut s,
        BINDING_ID,
        O::MoveSample {
            sample_id: sample.clone(),
            value: 0.1,
        },
    );
    assert!(receipt.writes.records().iter().any(|r| r.id == BINDING_ID));
    assert_eq!(
        s.snapshot().document().binding(BINDING_ID).unwrap().axes[1].samples[0].id,
        sample
    );
    assert_eq!(
        roundtrip(&s).binding(BINDING_ID),
        s.snapshot().document().binding(BINDING_ID)
    );
    assert_eq!(
        s.publish(stale.prepare("stale").unwrap())
            .unwrap_err()
            .code
            .as_str(),
        "STALE_SOURCE"
    );
    let stale = s.begin_draft();
    op(
        &mut s,
        BINDING_ID,
        O::SetParameter {
            axis_id: axis.clone(),
            parameter_id: String::new(),
            reduction: Some(R::Slice(0.1)),
        },
    );
    s.undo(s.version()).unwrap();
    s.snapshot()
        .document()
        .require_object(ObjectKind::BindingSample, &sample)
        .unwrap();
    s.snapshot()
        .document()
        .require_object(ObjectKind::BindingAxis, &axis)
        .unwrap();
    assert_eq!(
        s.publish(stale.prepare("stale after undo").unwrap())
            .unwrap_err()
            .code
            .as_str(),
        "STALE_SOURCE"
    );
    op(
        &mut s,
        BINDING_ID,
        O::RemoveAxis {
            axis_id: axis,
            reduction: Some(R::Slice(0.1)),
            keep_pending: false,
        },
    );
    s.undo(s.version()).unwrap();
    assert!(s
        .snapshot()
        .document()
        .contains_object(ObjectKind::BindingSample, &sample));
}

#[test]
fn driver_remapping_is_atomic_and_preserves_sample_identity() {
    let mut s = base();
    s.edit("new domain", |e| {
        e.create_parameter(Parameter {
            id: id(1910),
            minimum: 10.,
            maximum: 20.,
            default_value: 15.,
            ..Default::default()
        })
    })
    .unwrap();
    let old = s
        .snapshot()
        .document()
        .binding(BINDING_ID)
        .cloned()
        .unwrap();
    op(
        &mut s,
        BINDING_ID,
        O::RemapParameter {
            axis_id: old.axes[0].id.clone(),
            parameter_id: id(1910),
            policy: zipzi_sdk::ParameterRangePolicy::MapKeyValues,
        },
    );
    let new = s
        .snapshot()
        .document()
        .binding(BINDING_ID)
        .cloned()
        .unwrap();
    assert_eq!(new.axes[0].id, old.axes[0].id);
    assert_eq!(new.axes[0].samples[0].id, old.axes[0].samples[0].id);
    assert_eq!(new.axes[0].keys, vec![10., 20.]);
    assert_eq!(
        zipzi_core::function::GridLayout::new(&new.axes).sample_ids(1),
        zipzi_core::function::GridLayout::new(&old.axes).sample_ids(1)
    );
    roundtrip(&s);
}

#[test]
fn native_rejects_missing_shared_and_glue_identities_and_numeric_adapters_keep_ids() {
    let mut s = shared();
    let g = id(1960);
    s.edit("glue", |e| {
        crate::support::insert_glue(
            e,
            Glue {
                id: g.clone(),
                runtime_id: g.clone(),
                name: String::new(),
                mesh_a_id: MESH_ID.into(),
                mesh_b_id: MESH_ID.into(),
                pairs: vec![],
                intensity: 1.,
                binding: Some(GlueBinding {
                    axes: vec![BindingAxis::new(PARAMETER_ID, vec![0., 1.])],
                    keyforms: vec![
                        GlueKeyform {
                            samples: vec![],
                            intensity: 1.
                        };
                        2
                    ],
                }),
            },
        )
    })
    .unwrap();
    apply(
        &mut s,
        E::Blend(B::CreateConstraint {
            constraint: BlendShapeConstraint {
                id: id(1961),
                parameter_id: PARAMETER_ID.into(),
                samples: vec![],
                keys: vec![0., 1.],
                weights: vec![0., 1.],
            },
        }),
    );
    let old = s
        .snapshot()
        .document()
        .binding(BINDING_ID)
        .cloned()
        .unwrap();
    let mut numeric = old.clone();
    for axis in &mut numeric.axes {
        axis.id.clear();
        axis.samples.clear();
    }

    let (_, receipt) = s
        .edit("numeric import adapter", |e| e.replace_binding(numeric))
        .unwrap();
    assert!(receipt.writes.is_empty());
    assert_eq!(
        s.snapshot()
            .document()
            .binding(BINDING_ID)
            .cloned()
            .unwrap(),
        old
    );
    let bytes = crate::support::archive::native_bytes_with_resources(
        s.snapshot().document(),
        s.snapshot().resources(),
    );
    let wire = crate::support::archive::project_json(&bytes);
    fn definition<'a>(wire: &'a mut serde_json::Value, kind: &str) -> &'a mut serde_json::Value {
        wire["document"]["function_graph"]["functions"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .find(|f| f["kind"] == kind)
            .unwrap()
    }
    for (kind, path) in [
        ("glue_grid", "/table/axes/0/id"),
        ("glue_grid", "/table/axes/0/samples/0/id"),
        ("sample_weights", "/base_sample_id"),
        ("sample_weights", "/samples/0/id"),
        ("weight_constraint", "/samples/0/id"),
        ("delta", "/rows/items/0/sample_id"),
    ] {
        let mut invalid = wire.clone();
        *definition(&mut invalid, kind).pointer_mut(path).unwrap() = serde_json::json!("");
        assert!(
            crate::support::archive::load_native(&crate::support::archive::replace_project_json(
                &bytes, &invalid
            ))
            .is_err(),
            "{path}"
        );
    }
    let mut invalid = wire.clone();
    definition(&mut invalid, "glue_grid")["table"]["rows"][0]["samples"] = serde_json::json!([]);
    assert!(
        crate::support::archive::load_native(&crate::support::archive::replace_project_json(
            &bytes, &invalid
        ))
        .is_err()
    );
    assert!(s
        .snapshot()
        .document()
        .references_to(&old.axes[0].samples[0].id)
        .contains(&BINDING_ID.to_string()));
}

#[test]
fn keyform_setters_resolve_stable_combinations_after_axis_reorder() {
    let mut s = base();
    op(
        &mut s,
        BINDING_ID,
        O::AddAxis {
            axis: BindingAxis::new(id(1600), vec![-1., 1.]),
        },
    );
    let source = s
        .snapshot()
        .document()
        .binding(BINDING_ID)
        .cloned()
        .unwrap();
    let form = zipzi_sdk::MeshCellEdit {
        samples: zipzi_core::function::GridLayout::new(&source.axes)
            .sample_ids(1)
            .unwrap(),
        value: zipzi_core::MeshCellValue::Scalar {
            channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
            value: 0.7,
        },
    };
    op(
        &mut s,
        BINDING_ID,
        O::ReorderAxes {
            axis_ids: source.axes.iter().rev().map(|a| a.id.clone()).collect(),
        },
    );
    s.edit("stable pose", |e| e.set_mesh_cell(BINDING_ID, form))
        .unwrap();
    let after = s
        .snapshot()
        .document()
        .binding(BINDING_ID)
        .cloned()
        .unwrap();
    let layout = zipzi_core::function::GridLayout::new(&after.axes);
    let i = (0..after.columns.len())
        .find(|&i| {
            layout
                .coordinates(i)
                .unwrap()
                .map(|(_, s)| s.value)
                .eq([-1., 1.])
        })
        .unwrap();
    assert_eq!(after.columns.components[0].as_ref().unwrap()[i], 0.7);
    assert_eq!(
        layout.sample_ids(i).unwrap(),
        vec![
            source.axes[1].samples[0].id.clone(),
            source.axes[0].samples[1].id.clone()
        ]
    );
    roundtrip(&s);
}

#[test]
fn table_field_context_tracks_driver_domains_even_when_values_do_not_move() {
    let mut s = shared();
    let table = s
        .snapshot()
        .document()
        .blend_key_table(&id(1701))
        .unwrap()
        .clone();
    let stale = s.begin_draft();
    let mut parameter = s
        .snapshot()
        .document()
        .parameter(&table.parameter_id)
        .unwrap()
        .clone();
    parameter.minimum = -2.;
    parameter.maximum = 2.;
    s.edit("domain", |e| e.replace_parameter(parameter))
        .unwrap();
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.publish(stale.prepare("stale driver").unwrap())
            .unwrap_err()
            .code
            .as_str(),
        "STALE_SOURCE"
    );
    s.edit("new blend driver", |e| {
        e.create_parameter(Parameter {
            id: id(1991),
            kind: ParameterKind::BlendShape,
            minimum: 10.,
            maximum: 20.,
            default_value: 15.,
            ..Default::default()
        })
    })
    .unwrap();
    apply(
        &mut s,
        E::Blend(B::Table {
            id: table.id.clone(),
            operation: BO::RemapParameter {
                parameter_id: id(1991),
                policy: zipzi_sdk::ParameterRangePolicy::MapKeyValues,
            },
        }),
    );
    let mapped = s.snapshot().document().blend_key_table(&table.id).unwrap();
    assert_eq!(mapped.keys, vec![10., 15., 20.]);
    assert_eq!(mapped.base_sample_id, table.base_sample_id);
    assert_eq!(
        mapped.samples.iter().map(|s| &s.id).collect::<Vec<_>>(),
        table.samples.iter().map(|s| &s.id).collect::<Vec<_>>()
    );
    roundtrip(&s);
}

#[test]
fn keyform_setter_rejects_duplicate_sample_coordinates() {
    let mut s = base();
    op(
        &mut s,
        BINDING_ID,
        O::AddAxis {
            axis: BindingAxis::new(id(1600), vec![-1., 1.]),
        },
    );
    let b = s.snapshot().document().binding(BINDING_ID).unwrap();
    let f = zipzi_sdk::MeshCellEdit {
        samples: zipzi_core::function::GridLayout::new(&b.axes)
            .sample_ids(0)
            .unwrap(),
        value: zipzi_core::MeshCellValue::Scalar {
            channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
            value: 0.25,
        },
    };
    let mut invalid = f.clone();

    invalid.samples = vec![f.samples[0].clone(); 2];

    let before = s.read_snapshot().source;
    assert!(crate::support::prepared(&s, |c| c.set_mesh_cell(BINDING_ID, invalid)).is_err());
    assert_eq!(s.read_snapshot().source, before);
    let mut valid = f;

    valid.samples.reverse();

    let (_, p) = crate::support::prepared(&s, |c| c.set_mesh_cell(BINDING_ID, valid)).unwrap();
    s.publish(p).unwrap();
    assert_eq!(
        s.snapshot()
            .document()
            .binding(BINDING_ID)
            .unwrap()
            .columns
            .components[0]
            .as_ref()
            .unwrap()[0],
        0.25
    );
}
