use super::*;
use crate::PropertyValue;
use crate::property::{bone as b, deformer as fields};
fn binding<'a>(
    m: &'a zipzi_core::state::DocumentState,
    o: &ObjectRef,
) -> Option<&'a zipzi_core::SceneBinding> {
    let ids = m.scene_binding_ids(&o.id);
    assert!(ids.len() <= 1);
    m.scene_binding(ids.first()?)
}
fn original(
    doc: &Document,
    o: &ObjectRef,
) -> (Option<Transform>, Option<zipzi_core::skeleton::Bone>) {
    (
        doc.model().transform(&o.id).cloned(),
        doc.model().bone(&o.id).cloned(),
    )
}
use serde_json::json;
use zipzi_core::{BindingAxis, BindingAxisEditing, Transform};

fn fixture(is_bone: bool, bound: bool) -> Result<(Document, ObjectRef, String)> {
    let mut doc = Document::new_blank()?;
    let object = ObjectRef::new(
        if is_bone {
            ObjectKind::Bone
        } else {
            ObjectKind::Deformer
        },
        uuid::Uuid::new_v4().to_string(),
    );
    let parameter = uuid::Uuid::new_v4().to_string();
    let pose = zipzi_core::skeleton::BoneLocal {
        x: 10_000_000.123_456_79,
        y: -23.987_654_321,
        rotation: 720.,
        appearance: zipzi_core::Appearance {
            opacity: 1.00005,
            ..Default::default()
        },
        ..Default::default()
    };
    doc.session.edit("Fixture", None, |edit| {
        if is_bone {
            edit.create_bone(
                None,
                zipzi_core::skeleton::Bone {
                    id: object.id.clone(),
                    runtime_id: "Joint".into(),
                    name: "Joint".into(),
                    setup: pose,
                    base_angle: 15.,
                    inherit: zipzi_core::skeleton::Inherit::Direction,
                    ..Default::default()
                },
            )?;
        } else {
            let warp = zipzi_core::WarpTransform {
                rows: 1,
                columns: 1,
                quad: true,
                bezier: None,
                points: vec![
                    zipzi_core::Vec2::new(0., 0.),
                    zipzi_core::Vec2::new(100., 0.),
                    zipzi_core::Vec2::new(0., 100.),
                    zipzi_core::Vec2::new(100., 100.),
                ],
            };
            crate::test_sdk::insert_transform(
                edit,
                Transform {
                    id: object.id.clone(),
                    name: "Deformer".into(),
                    runtime_id: "Deformer".into(),
                    warp,
                    appearance: zipzi_core::Appearance {
                        opacity: 1.00005,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
        }
        if bound {
            edit.create_parameter(zipzi_core::Parameter {
                id: parameter.clone(),
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                ..Default::default()
            })?;
            let track = if is_bone {
                zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::uniform_bone(
                    object.id.clone(),
                    &[0., 1.]
                        .map(|key| zipzi_core::skeleton::BoneLocal {
                            appearance: zipzi_core::Appearance {
                                opacity: 0.2 + key * 0.4,
                                ..Default::default()
                            },
                            rotation: key * 90.,
                            ..pose
                        })
                        .to_vec(),
                ))
            } else {
                let document = edit.read_document()?;
                let warp = &document.transform(&object.id).unwrap().warp;
                zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                    object.id.clone(),
                    1,
                    1,
                    [0., 1.]
                        .map(|key| {
                            (
                                zipzi_core::WarpShape {
                                    positions: warp.points.clone(),
                                    bezier: None,
                                },
                                zipzi_core::Appearance {
                                    opacity: 0.2 + key * 0.4,
                                    ..Default::default()
                                },
                            )
                        })
                        .to_vec(),
                ))
            };
            edit.create_scene_binding(zipzi_core::SceneBinding {
                id: uuid::Uuid::new_v4().to_string(),
                axes: vec![BindingAxis::new(parameter.clone(), vec![0., 1.])],
                track,
            })?;
        }
        Ok(())
    })?;
    doc.invalidate_projection(true);
    Ok((doc, object, parameter))
}

#[test]
fn bone_fields_preserve_origin_precision_and_definition_scope() -> Result<()> {
    let (mut doc, object, parameter) = fixture(true, true)?;
    let base = doc.model().bone(&object.id).unwrap().clone();
    let original_binding = binding(&doc.model(), &object).unwrap().clone();
    assert!(matches!(
        doc.property_scope(&object),
        PropertyScope::Shape { .. }
    ));
    assert_eq!(
        doc.property_values(&object)?[&b::ROTATION.key],
        PropertyValue::Float(0.)
    );
    let x = 10_000_000.234_567_89;
    doc.set_object_property(&object, b::X.path, json!(x))?;
    doc.set_object_property(&object, b::ROTATION.path, json!(1080.))?;
    let scope = doc.property_scope(&object);
    assert!(scope.member_shared("scale_x") && scope.member_shared("scale_y"));
    let history = doc.history_lengths();
    assert!(
        doc.set_object_property(&object, b::SCALE_X.path, json!(-0.125))
            .is_err()
    );
    assert_eq!(doc.history_lengths(), history);
    let id = &original_binding.id;
    let output = original_binding.track.properties().unwrap().ports["scale_x"].clone();
    let readers = doc.model().table_readers(id, Some(&output))?;
    assert_eq!(readers.len(), 2);
    let plan = doc.plan_function(zipzi_core::function::FunctionEdit::SetSharedScalar {
        binding: id.clone(),
        output,
        applications: readers.into_iter().map(|a| a.id).collect(),
        samples: zipzi_core::function::GridLayout::new(&original_binding.axes)
            .address(0)
            .unwrap(),
        value: -0.125,
    })?;
    doc.execute_function(&plan)?;
    doc.set_object_property(&object, b::REFLECT_X.path, json!(true))?;
    let model = doc.model();
    assert_eq!(model.bone(&object.id), Some(&base));
    let edited_binding = binding(&model, &object).unwrap().clone();
    let s = edited_binding.track.properties().unwrap();
    let first = s.bone_local(0, base.setup)?;
    assert_eq!(first.x, x);
    assert_eq!(first.y, base.setup.y);
    assert_eq!(first.rotation, 1080.);
    assert_eq!([first.scale_x, first.scale_y], [-0.125; 2]);
    assert!(first.reflect_x);
    assert_eq!(
        s.bone_local(1, base.setup)?,
        original_binding
            .track
            .properties()
            .unwrap()
            .bone_local(1, base.setup)?
    );
    drop(model);
    // Definition-level controls remain writable between ordinary keyforms.
    doc.set_preview_parameter(&parameter, 0.5)?;
    assert!(!doc.property_scope(&object).member_editable("rotation"));
    doc.set_object_property(&object, b::BASE_ANGLE.path, json!(-30.))?;
    assert_eq!(doc.model().bone(&object.id).unwrap().base_angle, -30.);
    assert_eq!(binding(&doc.model(), &object), Some(&edited_binding));
    doc.undo()?;
    assert_eq!(doc.model().bone(&object.id), Some(&base));
    Ok(())
}

#[test]
fn deformer_appearance_preview_is_local_atomic_and_one_undo_step() -> Result<()> {
    for is_bone in [false, true] {
        for bound in [false, true] {
            let (mut doc, object, _) = fixture(is_bone, bound)?;
            let baseline = doc.property_values(&object)?;
            let old_transform = original(&doc, &object);
            let field = if is_bone {
                b::MODEL_OPACITY
            } else {
                fields::OPACITY
            };
            let old_binding = binding(&doc.model(), &object).cloned();
            let history = doc.history_lengths();
            let patch = doc.object_property_patch(&object, field.path, &json!(0.4))?;
            let serial = doc.begin_property_edit(&object, &patch)?;
            for value in [0.3, 0.7, 0.4] {
                let patch = doc.object_property_patch(&object, field.path, &json!(value))?;
                doc.update_property_edit(&object, serial, &patch)?;
                assert_eq!(doc.property_values(&object)?, baseline);
                let preview = Document::property_values_in(&doc.model(), &object, &patch.scope)?;
                assert_eq!(preview[&field.key], PropertyValue::Float(value as f32));
            }
            doc.cancel_edit();
            assert_eq!(doc.history_lengths(), history);
            assert_eq!(original(&doc, &object), old_transform);
            assert_eq!(binding(&doc.model(), &object), old_binding.as_ref());
            let serial = doc.begin_property_edit(&object, &patch)?;
            doc.update_property_edit(&object, serial, &patch)?;
            doc.finish_edit()?;
            assert_eq!(doc.history_lengths().0, history.0 + 1);
            assert_eq!(
                doc.property_values(&object)?[&field.key],
                PropertyValue::Float(0.4)
            );
            if bound {
                assert_eq!(original(&doc, &object), old_transform);
            }
            doc.undo()?;
            assert_eq!(original(&doc, &object), old_transform);
            assert_eq!(binding(&doc.model(), &object), old_binding.as_ref());
            doc.redo()?;
            assert_eq!(
                doc.property_values(&object)?[&field.key],
                PropertyValue::Float(0.4)
            );
        }
    }
    Ok(())
}

#[test]
fn deformer_rejects_interpolated_stale_and_wrong_type_fields_without_history() -> Result<()> {
    let (mut doc, object, parameter) = fixture(true, true)?;
    let patch = doc.object_property_patch(&object, b::ROTATION.path, &json!(60.))?;
    let history = doc.history_lengths();
    doc.set_preview_parameter(&parameter, 1.)?;
    assert!(doc.set_object_properties(&object, &patch).is_err());
    doc.set_preview_parameter(&parameter, 0.5)?;
    assert!(
        doc.set_object_property(&object, b::ROTATION.path, json!(60.))
            .is_err()
    );
    assert!(
        doc.set_object_property(&object, b::MULTIPLY.path, json!([0.3, 0.4, 0.5]))
            .is_err()
    );
    assert_eq!(doc.history_lengths(), history);
    doc.set_preview_parameter(&parameter, 0.)?;
    let scale_y = doc.property_values(&object)?[&b::SCALE_Y.key].clone();
    let application = format!("{}/scale_x", binding(&doc.model(), &object).unwrap().id);
    let plan =
        doc.plan_function(zipzi_core::function::FunctionEdit::IsolateColumn { application })?;
    doc.execute_function(&plan)?;
    assert!(doc.property_scope(&object).field_editable(b::SCALE_X.key));
    doc.set_object_property(&object, b::SCALE_X.path, json!(0.))?;
    assert_eq!(doc.property_values(&object)?[&b::SCALE_Y.key], scale_y);
    assert_eq!(
        doc.property_values(&object)?[&b::SCALE_X.key],
        PropertyValue::Float(0.)
    );
    doc.undo()?;
    let (mut warp, object, _) = fixture(false, false)?;
    assert!(
        !warp
            .property_values(&object)?
            .contains_key(&b::ROTATION.key)
    );
    assert!(
        warp.set_object_property(&object, b::ROTATION.path, json!(30.))
            .is_err()
    );
    let values = warp.property_values(&object)?;
    assert!(matches!(
        values[&fields::ROWS.key],
        PropertyValue::Integer(_)
    ));
    assert!(matches!(
        values[&fields::COLUMNS.key],
        PropertyValue::Integer(_)
    ));
    Ok(())
}

#[test]
fn imported_opacity_and_precise_base_origin_survive_noop_and_other_field_edits() -> Result<()> {
    let (mut doc, object, _) = fixture(true, false)?;
    let values = doc.property_values(&object)?;
    assert_eq!(values[&b::MODEL_OPACITY.key], PropertyValue::Float(1.00005));
    let x = values[&b::X.key].number().unwrap();
    assert_ne!(x, f64::from(x as f32));
    let history = doc.history_lengths();
    doc.set_object_property(&object, b::X.path, json!(x))?;
    assert_eq!(doc.history_lengths(), history);
    doc.set_object_property(&object, b::REFLECT_Y.path, json!(true))?;
    doc.set_object_property(&object, b::MULTIPLY.path, json!([0.25, 0.5, 0.75]))?;
    let after = doc.property_values(&object)?;
    assert_eq!(after[&b::X.key], values[&b::X.key]);
    assert_eq!(after[&b::Y.key], values[&b::Y.key]);
    assert_eq!(after[&b::MODEL_OPACITY.key], values[&b::MODEL_OPACITY.key]);
    Ok(())
}

#[test]
fn deformer_blend_contributions_reject_shape_edits_and_neutral_shapes_remain_editable() -> Result<()>
{
    use zipzi_core::*;
    for is_bone in [false, true] {
        let (mut doc, object, _) = fixture(is_bone, false)?;
        let parameter = uuid::Uuid::new_v4().to_string();
        let table = uuid::Uuid::new_v4().to_string();
        doc.session.edit("Blend fixture", None, |edit| {
            edit.create_parameter(Parameter {
                id: parameter.clone(),
                kind: ParameterKind::BlendShape,
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                ..Default::default()
            })?;
            crate::test_sdk::insert_blend_table(
                edit,
                BlendShapeKeyTable {
                    id: table.clone(),
                    parameter_id: parameter.clone(),
                    keys: vec![0., 1.],
                    base_key_idx: 0,
                    samples: Default::default(),
                    base_sample_id: Default::default(),
                },
            )?;
            crate::test_sdk::insert_blend_binding(
                edit,
                BlendShapeBinding {
                    constraint_mix: Default::default(),
                    id: uuid::Uuid::new_v4().to_string(),
                    target_id: object.id.clone(),
                    target_kind: if is_bone {
                        BlendShapeTargetKind::Bone
                    } else {
                        BlendShapeTargetKind::Warp
                    },
                    key_table_id: table.clone(),
                    constraint_ids: vec![],
                    keyforms: if is_bone {
                        DeltaKeyforms::Bone(vec![
                            DeltaBoneKeyform::default(),
                            DeltaBoneKeyform {
                                angle: Some(10.),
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
                                points: vec![Vec2::new(1., 2.); 4],
                                ..Default::default()
                            },
                        ])
                    },
                },
            )
        })?;
        doc.invalidate_projection(true);
        assert_eq!(doc.property_scope(&object), PropertyScope::Object);
        let field = if is_bone {
            b::MODEL_OPACITY
        } else {
            fields::OPACITY
        };
        doc.set_object_property(&object, field.path, json!(0.8))?;
        let base = original(&doc, &object);
        doc.set_preview_parameter(&parameter, 0.5)?;
        assert_eq!(
            doc.property_scope(&object),
            PropertyScope::BlendShapeBaseRequired
        );
        let history = doc.history_lengths();
        assert!(
            doc.set_object_property(&object, field.path, json!(0.4))
                .is_err()
        );
        if is_bone {
            assert!(
                doc.set_object_property(&object, b::ROTATION.path, json!(50.))
                    .is_err()
            );
        }
        assert_eq!(doc.history_lengths(), history);
        assert_eq!(original(&doc, &object), base);
        doc.set_preview_parameter(&parameter, 0.)?;
        assert_eq!(doc.property_scope(&object), PropertyScope::Object);
        doc.set_object_property(&object, field.path, json!(0.6))?;
        doc.set_objects_locked(std::slice::from_ref(&object), true)?;
        let history = doc.history_lengths();
        assert!(
            doc.set_object_property(&object, field.path, json!(0.4))
                .is_err()
        );
        assert_eq!(doc.history_lengths(), history);
    }
    Ok(())
}

#[test]
fn repeating_parameter_upper_endpoint_targets_the_wrapped_deformer_keyform() -> Result<()> {
    let (mut doc, object, parameter) = fixture(true, true)?;
    doc.session.edit("Repeat", None, |edit| {
        let mut next = edit.read_document()?.parameter(&parameter).unwrap().clone();
        next.repeat = true;
        edit.replace_parameter(next)
    })?;
    doc.invalidate_projection(true);
    let scope = doc.property_scope(&object);
    doc.set_preview_parameter(&parameter, 1.)?;
    assert_eq!(doc.property_scope(&object), scope);
    doc.set_object_property(&object, b::ROTATION.path, json!(45.))?;
    let model = doc.model();
    let s = binding(&model, &object)
        .unwrap()
        .track
        .properties()
        .unwrap();
    assert_eq!(s.bone_local(0, Default::default())?.rotation, 45.);
    assert_eq!(s.bone_local(1, Default::default())?.rotation, 90.);
    Ok(())
}

#[test]
fn deformer_reference_properties_share_organization_and_preserving_tree_plans() -> Result<()> {
    use zipzi_core::{Mesh, Part, Vec2};
    let (mut doc, object, parameter) = fixture(false, true)?;
    let parent = uuid::Uuid::new_v4().to_string();
    let part = uuid::Uuid::new_v4().to_string();
    let mesh = uuid::Uuid::new_v4().to_string();
    doc.session.edit("Reference fixture", None, |edit| {
        crate::test_sdk::insert_fixture_part(
            edit,
            Part {
                id: part.clone(),
                name: "Part".into(),
                ..Default::default()
            },
        )?;
        edit.create_bone(
            None,
            zipzi_core::skeleton::Bone {
                id: parent.clone(),
                name: "Parent".into(),
                base_angle: 0.,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: 10.,
                    y: 20.,
                    rotation: 30.,
                    ..Default::default()
                },
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
        )?;
        crate::test_sdk::insert_fixture_mesh(
            edit,
            Mesh {
                id: mesh.clone(),
                name: "Child".into(),
                parent_id: zipzi_core::SpaceParentId::warp(object.id.clone()),
                vertex_ids: vec![0, 1, 2],
                base_positions: vec![Vec2::new(1., 2.), Vec2::new(11., 2.), Vec2::new(1., 12.)],
                uvs: vec![Vec2::default(); 3],
                triangles: vec![[0, 1, 2]],
                ..Default::default()
            },
        )
    })?;
    doc.invalidate_projection(true);
    let positions = |doc: &Document| {
        [0., 0.5, 1.]
            .into_iter()
            .map(|value| {
                zipzi_core::evaluation::authoring_mesh_positions(
                    &*doc.model(),
                    &mesh,
                    &[(parameter.clone(), value)].into(),
                )
                .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let before = positions(&doc);
    let history = doc.history_lengths().0;
    doc.set_object_property(&object, fields::PART.path, json!(part))?;
    assert_eq!(doc.model().transform(&object.id).unwrap().part(), part);
    doc.set_object_property(&object, fields::PARENT.path, json!(parent))?;
    assert_eq!(doc.model().transform(&object.id).unwrap().parent(), parent);
    for (a, b) in before
        .iter()
        .flatten()
        .zip(positions(&doc).iter().flatten())
    {
        assert!((a.x - b.x).hypot(a.y - b.y) < 0.01, "{a:?} != {b:?}");
    }
    assert_eq!(doc.history_lengths().0, history + 2);
    let frozen = doc.model().transform(&object.id).unwrap().clone();
    assert!(
        doc.set_object_property(&object, fields::PARENT.path, json!(object.id))
            .is_err()
    );
    let parent_object = ObjectRef::new(ObjectKind::Bone, &parent);
    assert!(
        doc.set_object_property(&parent_object, b::PARENT.path, json!(object.id))
            .is_err()
    );
    assert_eq!(doc.model().transform(&object.id), Some(&frozen));
    assert_eq!(doc.history_lengths().0, history + 2);
    doc.undo()?;
    assert_eq!(doc.model().transform(&object.id).unwrap().parent(), "");
    assert_eq!(positions(&doc), before);
    doc.undo()?;
    assert_eq!(doc.model().transform(&object.id).unwrap().part(), "");
    doc.redo()?;
    doc.redo()?;
    assert_eq!(doc.model().transform(&object.id).unwrap().parent(), parent);
    Ok(())
}

#[test]
fn warp_grid_preview_resamples_all_shapes_preserves_controllers_and_reports_loss() -> Result<()> {
    use zipzi_core::*;
    let (mut doc, object, _) = fixture(false, true)?;
    let blend = uuid::Uuid::new_v4().to_string();
    doc.session.edit("Curved Warp fixture", None, |edit| {
        edit.edit_scene_content(
            zipzi_contract::document::SceneContentEdit::ResizeWarp {
                transform_id: object.id.clone(),
                rows: 2,
                columns: 2,
                quad: true,
            },
            Default::default(),
            &Default::default(),
        )?;
        let mut transform = edit.read_document()?.transform(&object.id).unwrap().clone();
        let grid = &mut transform.warp;
        grid.points[4].x += 25.;
        grid.bezier = Some(WarpBezier::from_lattice(2, 2, true, &grid.points));
        let mut binding = edit
            .read_document()?
            .warp_binding(&object.id)
            .unwrap()
            .clone();
        for row in binding
            .track
            .properties_mut()
            .unwrap()
            .lattices_mut()
            .unwrap()
        {
            let form = std::sync::Arc::make_mut(row);
            form.positions[4].y += 20.;
            form.bezier = Some(WarpBezier::from_lattice(2, 2, true, &form.positions));
        }
        edit.replace_transform(transform)?;
        edit.replace_scene_binding(binding)?;
        let parameter = uuid::Uuid::new_v4().to_string();
        let table = uuid::Uuid::new_v4().to_string();
        edit.create_parameter(Parameter {
            id: parameter.clone(),
            minimum: 0.,
            maximum: 1.,
            default_value: 0.,
            kind: ParameterKind::BlendShape,
            ..Default::default()
        })?;
        crate::test_sdk::insert_blend_table(
            edit,
            BlendShapeKeyTable {
                id: table.clone(),
                parameter_id: parameter,
                keys: vec![0., 1.],
                base_key_idx: 0,
                samples: Default::default(),
                base_sample_id: Default::default(),
            },
        )?;
        let mut delta = vec![Vec2::default(); 9];
        delta[4] = Vec2::new(5., 6.);
        crate::test_sdk::insert_blend_binding(
            edit,
            BlendShapeBinding {
                constraint_mix: Default::default(),
                id: blend.clone(),
                target_id: object.id.clone(),
                target_kind: BlendShapeTargetKind::Warp,
                key_table_id: table,
                constraint_ids: vec![],
                keyforms: DeltaKeyforms::Warp(vec![
                    DeltaWarpKeyform {
                        points: vec![Vec2::default(); 9],
                        ..Default::default()
                    },
                    DeltaWarpKeyform {
                        points: delta,
                        ..Default::default()
                    },
                ]),
            },
        )
    })?;
    doc.invalidate_projection(true);
    let original = doc.model().transform(&object.id).unwrap().clone();
    let binding = doc.model().warp_binding(&object.id).unwrap().clone();
    let deltas = doc.model().blend_binding(&blend).unwrap().clone();
    let values = doc.property_values(&object)?;
    let patch = PropertyPatch {
        scope: PropertyScope::Object,
        expected: [fields::COLUMNS, fields::ROWS, fields::QUAD]
            .map(|s| (s.key, values[&s.key].clone()))
            .into(),
        changes: [
            (fields::COLUMNS.key, PropertyValue::Integer(1)),
            (fields::ROWS.key, PropertyValue::Integer(1)),
        ]
        .into(),
    };
    let history = doc.history_lengths();
    for commit in [false, true] {
        let serial = doc.begin_property_edit(&object, &patch)?;
        doc.update_property_edit(&object, serial, &patch)?;
        let metrics = doc.warp_grid_preview_metrics(&object)?;
        assert_eq!(metrics.shapes, 5);
        assert_eq!(metrics.samples_per_shape, 293);
        assert!(metrics.maximum_sample_error > 10.);
        assert_eq!(doc.history_lengths(), history);
        let model = doc.model();
        let warp = &model.transform(&object.id).unwrap().warp;
        assert_eq!(warp.points.len(), 4);
        assert_eq!(warp.bezier, original.warp.bezier);
        let keyforms = model
            .warp_binding(&object.id)
            .unwrap()
            .track
            .properties()
            .unwrap()
            .lattices()
            .unwrap();
        let old = binding.track.properties().unwrap().lattices().unwrap();
        for (form, old) in keyforms.iter().zip(old) {
            assert_eq!(form.positions.len(), 4);
            assert_eq!(form.bezier, old.bezier);
        }
        let DeltaKeyforms::Warp(forms) = &model.blend_binding(&blend).unwrap().keyforms else {
            unreachable!()
        };
        assert!(forms.iter().all(|f| f.points.len() == 4));
        drop(model);
        assert_eq!(
            doc.object_details_json(&object).unwrap()["warp"]["columns"],
            1
        );
        if commit {
            doc.finish_edit()?;
            doc.undo()?;
        } else {
            doc.cancel_edit();
        }
        assert_eq!(
            doc.object_details_json(&object).unwrap()["warp"]["columns"],
            2
        );
        assert_eq!(doc.model().transform(&object.id), Some(&original));
        assert_eq!(doc.model().warp_binding(&object.id), Some(&binding));
        assert_eq!(doc.model().blend_binding(&blend), Some(&deltas));
    }
    doc.redo()?;
    assert_eq!(doc.history_lengths().0, history.0 + 1);
    Ok(())
}

#[test]
fn affine_warp_grid_sampling_stays_close_and_invalid_dimensions_are_atomic() -> Result<()> {
    let (mut doc, object, _) = fixture(false, false)?;
    let patch = doc.object_property_patch(&object, fields::COLUMNS.path, &json!(3))?;
    let serial = doc.begin_property_edit(&object, &patch)?;
    doc.update_property_edit(&object, serial, &patch)?;
    assert!(doc.warp_grid_preview_metrics(&object)?.maximum_sample_error < 0.0001);
    doc.cancel_edit();
    let history = doc.history_lengths();
    for invalid in [0, 65, -1] {
        assert!(
            doc.set_object_property(&object, fields::ROWS.path, json!(invalid))
                .is_err()
        );
    }
    assert_eq!(doc.history_lengths(), history);
    assert_eq!(
        doc.property_values(&object)?[&fields::ROWS.key],
        PropertyValue::Integer(1)
    );
    Ok(())
}

#[test]
fn bone_length_is_persistent_setup_with_history_and_no_runtime_changes() -> Result<()> {
    let (mut doc, object, parameter) = fixture(true, true)?;
    let bone = doc.model().bone(&object.id).unwrap().clone();
    let saved = binding(&doc.model(), &object).unwrap().clone();
    doc.set_preview_parameter(&parameter, 0.5)?;
    let frame = doc.snapshot()?.viewport_frame;
    let patch = doc.object_property_patch(&object, b::LENGTH.path, &json!(240.))?;
    assert_eq!(patch.scope, PropertyScope::Object);
    doc.set_object_property(&object, b::LENGTH.path, json!(240.))?;
    assert_eq!(
        doc.property_values(&object)?[&b::LENGTH.key],
        PropertyValue::Float(240.)
    );
    assert_eq!(frame.drawables, doc.snapshot()?.viewport_frame.drawables);
    assert_eq!(doc.model().bone(&object.id).unwrap().setup, bone.setup);
    assert_eq!(binding(&doc.model(), &object), Some(&saved));
    doc.undo()?;
    assert_eq!(
        doc.property_values(&object)?[&b::LENGTH.key],
        PropertyValue::Float(0.)
    );
    doc.redo()?;
    assert_eq!(
        doc.property_values(&object)?[&b::LENGTH.key],
        PropertyValue::Float(240.)
    );
    doc.set_object_property(&object, b::LENGTH.path, json!(0.))?;
    assert_eq!(doc.model().bone(&object.id).unwrap().length, 0.);
    assert!(
        doc.set_object_property(&object, b::LENGTH.path, json!("invalid"))
            .is_err()
    );
    let (mut warp, object, _) = fixture(false, false)?;
    assert!(!warp.property_values(&object)?.contains_key(&b::LENGTH.key));
    assert!(
        warp.set_object_property(&object, b::LENGTH.path, json!(240.))
            .is_err()
    );
    Ok(())
}
