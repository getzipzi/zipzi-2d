//! Glue authoring properties. Identity, storage and editing policy live together.
use super::PreviewRefresh::Panels;
use super::PropertyWrite::FromBaseline;
use super::{
    PropertyEffect, PropertyPatch, PropertyScope, PropertySpec, PropertyType, PropertyValue,
    PropertyValues,
};
use crate::PanelKind::{BlendShapes, Glue, Keyforms};
use crate::{Document, ObjectKind, ObjectRef};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{DeltaKeyforms, PreviewValues, state::DocumentState};

pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Glue, "name", "name", PropertyType::Text);
pub const RUNTIME_ID: PropertySpec = PropertySpec::new(
    ObjectKind::Glue,
    "runtime_id",
    "runtime_id",
    PropertyType::Text,
)
.trimmed();
pub const INTENSITY: PropertySpec = PropertySpec::new(
    ObjectKind::Glue,
    "intensity",
    "intensity",
    PropertyType::Float,
)
.range(0., 1., 0.01)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Glue, Keyforms, BlendShapes]),
);

pub const FIELDS: &[PropertySpec] = &[NAME, RUNTIME_ID, INTENSITY];

pub(crate) fn scope(
    document: &Document,
    model: &DocumentState,
    object: &ObjectRef,
    values: &PreviewValues,
) -> PropertyScope {
    let Some(glue) = model.glue(&object.id) else {
        return PropertyScope::Object;
    };
    match crate::control_edit::blend_edit_target(document, model, values, object) {
        Ok(Some((binding, slot, weight))) => {
            let mut background =
                zipzi_core::evaluation::ordinary_glue_intensity(model, values, glue);
            for b in model
                .blend_bindings_for_target(&object.id)
                .filter(|b| model.blend_binding_active(b))
            {
                let DeltaKeyforms::Glue(forms) = &b.keyforms else {
                    continue;
                };
                for (index, influence) in
                    zipzi_core::evaluation::evaluate_blend_binding(model, values, b)
                {
                    if b.id != binding.id || index != slot {
                        background += forms[index].intensity * influence;
                    }
                }
            }
            let DeltaKeyforms::Glue(forms) = &binding.keyforms else {
                unreachable!()
            };
            return PropertyScope::GlueBlendShape {
                binding: binding.id.clone(),
                sample: forms[slot].sample_id.clone(),
                weight_bits: weight.to_bits(),
                background_bits: background.to_bits(),
            };
        }
        Err(reason) => {
            return PropertyScope::UnavailableGlueBlendShape {
                reason: reason.to_string(),
            };
        }
        Ok(None) => {}
    }
    let Some(binding) = glue.binding.as_ref() else {
        return PropertyScope::Object;
    };
    if !binding.axes.iter().any(|a| !a.parameter_id.is_empty()) {
        return PropertyScope::Object;
    }
    zipzi_core::evaluation::stored_keyform_slot(model, values, &binding.axes).map_or(
        PropertyScope::Interpolated,
        |slot| PropertyScope::GlueKeyform {
            samples: binding.keyforms[slot].samples.clone(),
        },
    )
}

pub(crate) fn values(
    model: &DocumentState,
    object: &ObjectRef,
    scope: &PropertyScope,
) -> Result<PropertyValues> {
    let glue = model
        .glue(&object.id)
        .ok_or_else(|| anyhow!("Glue no longer exists"))?;
    let value = match scope {
        PropertyScope::GlueKeyform { samples } => {
            glue.binding
                .as_ref()
                .and_then(|binding| {
                    let slot = zipzi_core::function::GridLayout::new(&binding.axes)
                        .sample_slot(samples, &binding.keyforms)?;
                    binding.keyforms.get(slot)
                })
                .ok_or_else(|| anyhow!("Glue keyform no longer exists"))?
                .intensity
        }
        PropertyScope::GlueBlendShape {
            binding,
            sample,
            weight_bits,
            background_bits,
        } => {
            let form = model
                .blend_binding(binding)
                .and_then(|binding| match &binding.keyforms {
                    DeltaKeyforms::Glue(forms) => {
                        forms.iter().find(|form| form.sample_id == *sample)
                    }
                    _ => None,
                })
                .ok_or_else(|| anyhow!("Glue BlendShape keyform no longer exists"))?;
            (f32::from_bits(*background_bits) + f32::from_bits(*weight_bits) * form.intensity)
                .clamp(0., 1.)
        }
        _ => glue.intensity,
    };
    Ok([
        (NAME.key, PropertyValue::Text(glue.name.clone())),
        (RUNTIME_ID.key, PropertyValue::Text(glue.runtime_id.clone())),
        (INTENSITY.key, PropertyValue::Float(value)),
    ]
    .into())
}

pub(crate) fn apply_intensity(
    edit: &mut zipzi_sdk::Commands<'_>,
    object: &ObjectRef,
    patch: &PropertyPatch,
    payload: &serde_json::Value,
) -> Result<()> {
    let value: f32 = serde_json::from_value(payload["intensity"].clone())?;
    let model = edit.read_document()?;
    let mut glue = model
        .glue(&object.id)
        .cloned()
        .ok_or_else(|| anyhow!("Glue no longer exists"))?;
    let rename = patch.changes.contains_key(&NAME.key);
    let runtime_id_changed = patch.changes.contains_key(&RUNTIME_ID.key);
    if rename {
        glue.name = serde_json::from_value(payload["name"].clone())?;
    }
    if runtime_id_changed {
        glue.runtime_id = serde_json::from_value(payload["runtime_id"].clone())?;
    }
    match &patch.scope {
        PropertyScope::Object => glue.intensity = value,
        PropertyScope::GlueKeyform { samples } => {
            let form = glue
                .binding
                .as_mut()
                .and_then(|binding| {
                    let slot = zipzi_core::function::GridLayout::new(&binding.axes)
                        .sample_slot(samples, &binding.keyforms)?;
                    binding.keyforms.get_mut(slot)
                })
                .ok_or_else(|| anyhow!("Glue keyform no longer exists"))?;
            form.intensity = value;
        }
        PropertyScope::GlueBlendShape {
            binding,
            sample,
            weight_bits,
            background_bits,
        } => {
            let mut binding = model
                .blend_binding(binding)
                .cloned()
                .ok_or_else(|| anyhow!("Glue BlendShape no longer exists"))?;
            ensure!(
                binding.target_id == object.id,
                "Glue BlendShape target changed"
            );
            let DeltaKeyforms::Glue(forms) = &mut binding.keyforms else {
                anyhow::bail!("Glue BlendShape target changed");
            };
            let form = forms
                .iter_mut()
                .find(|form| form.sample_id == *sample)
                .ok_or_else(|| anyhow!("Glue BlendShape keyform no longer exists"))?;
            form.intensity =
                (value - f32::from_bits(*background_bits)) / f32::from_bits(*weight_bits);
            if rename || runtime_id_changed {
                edit.replace_glue(glue)?;
            }
            edit.replace_blend_binding(binding)?;
            return Ok(());
        }
        _ => anyhow::bail!("Select a stored Glue keyform before editing strength"),
    }
    edit.replace_glue(glue)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use zipzi_core::{
        BindingAxis, BlendShapeBinding, BlendShapeKeyTable, BlendShapeTargetKind, DeltaGlueKeyform,
        Glue, GlueBinding, GlueKeyform, GlueVertexPair, Mesh, Parameter, ParameterKind, Vec2,
    };

    fn fixture(bound: bool) -> Result<(Document, ObjectRef)> {
        let mut document = Document::new_blank()?;
        let id = |n| uuid::Uuid::from_u128(n).to_string();
        let object = ObjectRef::new(ObjectKind::Glue, id(30));
        document.session.edit("Glue fixture", None, |edit| {
            for n in [10, 20] {
                crate::test_sdk::insert_fixture_mesh(
                    edit,
                    Mesh {
                        id: id(n),
                        vertex_ids: vec![0, 1, 2],
                        base_positions: vec![
                            Vec2::new(n as f32, 0.),
                            Vec2::new(n as f32 + 1., 0.),
                            Vec2::new(n as f32, 1.),
                        ],
                        uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
                        triangles: vec![[0, 1, 2]],
                        ..Default::default()
                    },
                )?;
            }
            for (n, kind) in [(40, ParameterKind::Normal), (50, ParameterKind::BlendShape)] {
                edit.create_parameter(Parameter {
                    id: id(n),
                    kind,
                    name: format!("Parameter {n}"),
                    minimum: 0.,
                    maximum: 1.,
                    default_value: 0.,
                    ..Default::default()
                })?;
            }
            crate::test_sdk::insert_glue(
                edit,
                Glue {
                    id: object.id.clone(),
                    mesh_a_id: id(10).into(),
                    mesh_b_id: id(20).into(),
                    pairs: vec![GlueVertexPair {
                        vertex_a: Some(0),
                        vertex_b: Some(0),
                        ..Default::default()
                    }],
                    intensity: 0.25,
                    binding: bound.then_some(GlueBinding {
                        axes: vec![BindingAxis {
                            parameter_id: id(40),
                            keys: vec![0., 1.],
                            ..Default::default()
                        }],
                        keyforms: [0.5, 0.75]
                            .map(|intensity| GlueKeyform {
                                intensity,
                                samples: vec![],
                            })
                            .into(),
                    }),
                    ..Default::default()
                },
            )?;
            crate::test_sdk::insert_blend_table(
                edit,
                BlendShapeKeyTable {
                    id: id(60),
                    parameter_id: id(50),
                    keys: vec![0., 1.],
                    base_key_idx: 0,
                    samples: vec![],
                    base_sample_id: String::new(),
                },
            )?;
            crate::test_sdk::insert_blend_binding(
                edit,
                BlendShapeBinding {
                    constraint_mix: Default::default(),
                    id: id(70),
                    target_id: object.id.clone(),
                    target_kind: BlendShapeTargetKind::Glue,
                    key_table_id: id(60),
                    constraint_ids: vec![],
                    keyforms: DeltaKeyforms::Glue(vec![
                        DeltaGlueKeyform::default(),
                        DeltaGlueKeyform {
                            intensity: 0.125,
                            ..Default::default()
                        },
                    ]),
                },
            )
        })?;
        Ok((document, object))
    }

    #[test]
    fn new_glue_strength_grid_uses_the_glue_identity_and_can_be_undone() -> Result<()> {
        use crate::{Editor, EditorCommand, SamplingAction};
        let (document, object) = fixture(false)?;
        let mut e = Editor::from_document(document);
        let doc = e.active_id().unwrap();
        e.open_character_axis(doc, &uuid::Uuid::from_u128(40).to_string())?;
        e.execute(EditorCommand::SelectObject(object.clone()))?;
        let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
        let plan = e.document().unwrap().plan_parameter_sampling(
            view(&e).source(),
            std::slice::from_ref(&object),
            SamplingAction::Three,
        )?;
        assert_eq!(plan.changes()[0].after, 3);
        e.execute_parameter_sampling(doc, &plan)?;
        assert_eq!(view(&e).rows[0].binding, object.id);
        assert_eq!(view(&e).rows[0].axes[0].keys, [0., 0.5, 1.]);
        e.execute(EditorCommand::Undo)?;
        assert!(view(&e).rows.is_empty());
        Ok(())
    }

    #[test]
    fn parameter_glue_and_shared_tables_keep_independent_owners() -> Result<()> {
        use crate::{Editor, EditorCommand, ParameterRowId, SampleAction as A, SampleState as S};
        use zipzi_core::{
            BlendShapeConstraint, ConstraintSample, document::BlendAuthoringEdit as Blend,
        };
        let id = |n| uuid::Uuid::from_u128(n).to_string();
        let (mut document, object) = fixture(true)?;
        document.session.edit("Shared table", None, |edit| {
            let constraint = BlendShapeConstraint {
                id: id(80),
                parameter_id: id(40),
                keys: vec![],
                weights: vec![],
                samples: vec![
                    ConstraintSample {
                        id: id(81),
                        value: 0.,
                        weight: 0.,
                    },
                    ConstraintSample {
                        id: id(82),
                        value: 1.,
                        weight: 1.,
                    },
                ],
            };
            edit.edit_blend_shape(
                Blend::CreateConstraint { constraint },
                Default::default(),
                &Default::default(),
            )?;
            edit.edit_blend_shape(
                Blend::CreateBinding {
                    id: id(71),
                    target_id: id(10),
                    target_kind: BlendShapeTargetKind::Mesh,
                    key_table_id: id(60),
                },
                Default::default(),
                &Default::default(),
            )?;
            for n in [70, 71] {
                let mut b = edit.read_document()?.blend_binding(&id(n)).unwrap().clone();
                b.constraint_ids.push(id(80));
                edit.replace_blend_binding(b)?;
            }
            Ok(())
        })?;
        let pairs = document.model().glue(&object.id).unwrap().pairs.clone();
        let mut e = Editor::from_document(document);
        let doc = e.active_id().unwrap();
        let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
        let model = |e: &Editor| e.document().unwrap().skeletal_document();
        let plan = |e: &Editor, owner: &ObjectRef, action| {
            e.document()
                .unwrap()
                .plan_parameter_sample(view(e).source(), owner, action)
        };
        let table = ObjectRef::new(ObjectKind::BlendKeyTable, id(60));
        let constraint = ObjectRef::new(ObjectKind::BlendConstraint, id(80));
        e.open_character_axis(doc, &id(40))?;
        e.locate_function_input(doc, 0.5)?;
        let v = view(&e);
        let grid = v.rows.iter().find(|r| r.target == object).unwrap();
        e.select_parameter_row(
            doc,
            v.source(),
            ParameterRowId::Grid(grid.binding.clone()),
            false,
        )?;
        e.key_function_selection(doc)?;
        assert_eq!(
            view(&e).sample_state(&model(&e), &object),
            Some(S::Glue {
                cell: 1,
                strength: 0.625
            })
        );
        e.execute_parameter_sample(doc, &plan(&e, &object, A::Strength(0.8))?)?;
        assert_eq!(model(&e).glue(&object.id).unwrap().pairs, pairs);
        assert_eq!(
            view(&e).sample_state(&model(&e), &object),
            Some(S::Glue {
                cell: 1,
                strength: 0.8
            })
        );
        assert_eq!(
            view(&e).sample_state(&model(&e), &constraint),
            Some(S::Constraint {
                stored: false,
                weight: 0.5
            })
        );
        let insert = plan(&e, &constraint, A::Insert)?;
        assert_eq!(insert.users.len(), 2);
        e.execute_parameter_sample(doc, &insert)?;
        e.execute_parameter_sample(doc, &plan(&e, &constraint, A::Weight(0.25))?)?;
        assert_eq!(
            model(&e).blend_constraint(&constraint.id).unwrap().weights,
            [0., 0.25, 1.]
        );
        e.open_character_axis(doc, &id(50))?;
        e.locate_function_input(doc, 0.5)?;
        let stale = plan(&e, &table, A::Insert)?;
        e.locate_function_input(doc, 0.)?;
        assert!(e.execute_parameter_sample(doc, &stale).is_err());
        assert!(plan(&e, &table, A::Delete).is_err());
        e.locate_function_input(doc, 0.5)?;
        let insert = plan(&e, &table, A::Insert)?;
        assert_eq!(insert.users.len(), 2);
        e.execute_parameter_sample(doc, &insert)?;
        for n in [70, 71] {
            assert_eq!(model(&e).blend_binding(&id(n)).unwrap().keyforms.len(), 3);
        }
        assert_eq!(view(&e).shared[0].base, Some(0.));
        let history = e.document().unwrap().history_lengths();
        let error = plan(&e, &table, A::SetBase).err().unwrap();
        assert!(
            error
                .to_string()
                .contains("CONSTRAINED_REBASE_NOT_REPRESENTABLE")
        );
        assert_eq!(e.document().unwrap().history_lengths(), history);
        assert_eq!(view(&e).shared[0].base, Some(0.));
        e.open_character_axis(doc, &id(40))?;
        for x in [0., 0.5] {
            e.locate_function_input(doc, x)?;
            e.execute_parameter_sample(doc, &plan(&e, &constraint, A::Weight(1.))?)?;
        }
        e.open_character_axis(doc, &id(50))?;
        e.locate_function_input(doc, 0.5)?;
        e.execute_parameter_sample(doc, &plan(&e, &table, A::SetBase)?)?;
        assert!(plan(&e, &table, A::Delete).is_err());
        assert_eq!(view(&e).shared[0].base, Some(0.5));
        let dir = tempfile::tempdir()?;
        let task = e.prepare_save(doc, &dir.path().join("shared.zipzi"), false)?;
        let saved = e.finish_save(&mut task.run())?;
        let reopened = Document::open(&saved.path)?;
        let restored = reopened.skeletal_document();
        let expected = model(&e);
        assert_eq!(restored.glue(&object.id), expected.glue(&object.id));
        assert_eq!(
            restored.blend_key_table(&table.id),
            expected.blend_key_table(&table.id)
        );
        assert_eq!(
            restored.blend_constraint(&constraint.id),
            expected.blend_constraint(&constraint.id)
        );
        for n in [70, 71] {
            assert_eq!(
                restored.blend_binding(&id(n)),
                expected.blend_binding(&id(n))
            );
        }
        e.execute(EditorCommand::Undo)?;
        e.execute_parameter_sample(doc, &plan(&e, &table, A::Delete)?)?;
        for n in [70, 71] {
            assert_eq!(model(&e).blend_binding(&id(n)).unwrap().keyforms.len(), 2);
        }
        Ok(())
    }

    #[test]
    fn setup_baseform_glue_strength_ignores_ordinary_and_blend_samples() -> Result<()> {
        let (mut document, object) = fixture(true)?;
        for n in [40, 50] {
            document.set_preview_parameter(&uuid::Uuid::from_u128(n).to_string(), 1.)?;
        }
        let intensity = |d: &Document| d.property_values(&object).unwrap()[&INTENSITY.key].clone();
        document.tabs.mode = crate::timeline::TargetMode::Setup;
        assert_eq!(intensity(&document), PropertyValue::Float(0.25));
        document.set_object_property(&object, "intensity", json!(0.375))?;
        assert_eq!(intensity(&document), PropertyValue::Float(0.375));
        document.tabs.mode = crate::timeline::TargetMode::Function;
        assert_eq!(intensity(&document), PropertyValue::Float(0.875));
        Ok(())
    }

    #[test]
    fn glue_strength_writes_the_selected_ordinary_or_blend_sample() -> Result<()> {
        let (mut document, object) = fixture(true)?;
        let id = |n| uuid::Uuid::from_u128(n).to_string();
        let intensity = |document: &Document| {
            document.property_values(&object).unwrap()[&INTENSITY.key].clone()
        };
        assert_eq!(intensity(&document), PropertyValue::Float(0.5));
        document.set_object_property(&object, "intensity", json!(0.375))?;
        document.set_preview_parameter(&id(40), 0.5)?;
        assert_eq!(
            document.property_scope(&object),
            PropertyScope::Interpolated
        );
        assert_eq!(intensity(&document), PropertyValue::Float(0.5625));
        assert!(
            document
                .set_object_property(&object, "intensity", json!(1.))
                .is_err()
        );

        document.set_preview_parameter(&id(40), 1.)?;
        document.set_preview_parameter(&id(50), 0.5)?;
        assert!(matches!(
            document.property_scope(&object),
            PropertyScope::UnavailableGlueBlendShape { .. }
        ));
        assert_eq!(intensity(&document), PropertyValue::Float(0.8125));
        document.set_preview_parameter(&id(50), 1.)?;
        assert!(matches!(
            document.property_scope(&object),
            PropertyScope::GlueBlendShape { .. }
        ));
        assert_eq!(intensity(&document), PropertyValue::Float(0.875));
        document.set_object_property(&object, "intensity", json!(0.625))?;
        assert_eq!(intensity(&document), PropertyValue::Float(0.625));
        let model = document.model();
        let glue = model.glue(&object.id).unwrap();
        assert_eq!(glue.intensity, 0.25);
        assert_eq!(glue.binding.as_ref().unwrap().keyforms[0].intensity, 0.375);
        assert_eq!(glue.binding.as_ref().unwrap().keyforms[1].intensity, 0.75);
        let DeltaKeyforms::Glue(forms) = &model.blend_binding(&id(70)).unwrap().keyforms else {
            unreachable!()
        };
        assert_eq!(forms[0].intensity, 0.);
        assert_eq!(forms[1].intensity, -0.125);
        Ok(())
    }
}
