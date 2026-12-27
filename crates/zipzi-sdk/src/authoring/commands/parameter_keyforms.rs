use super::*;
use zipzi_contract::kernel_commands::ParameterKeyformAction;
use zipzi_core::{document::GridOperation, BindingAxisEditing};

impl Commands<'_> {
    pub fn edit_parameter_keyforms(
        &mut self,
        targets: &[String],
        parameter: &str,
        value: f32,
        action: ParameterKeyformAction,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<usize, Status> {
        self.run(|this| {
            use ParameterKeyformAction::*;
            let doc = this.read_document()?;
            let p = doc
                .parameter(parameter)
                .ok_or_else(|| error("MISSING_PARAMETER", parameter))?;
            if p.kind != zipzi_core::ParameterKind::Normal || !value.is_finite() {
                return Err(error(
                    "INVALID_PARAMETER",
                    "Expected a normal parameter and finite pose value",
                ));
            }
            if targets.is_empty() || targets.iter().collect::<HashSet<_>>().len() != targets.len() {
                return Err(error(
                    "INVALID_SELECTION",
                    "Select distinct ordinary binding targets",
                ));
            }
            let value = value.clamp(p.minimum, p.maximum);
            let mut samples = match action {
                AddCurrent => vec![value],
                AddEndpoints => vec![p.minimum, p.maximum],
                AddEndpointsAndMidpoint => vec![
                    p.minimum,
                    p.minimum + (p.maximum - p.minimum) / 2.,
                    p.maximum,
                ],
                _ => vec![],
            };
            samples.dedup();
            let mut changes = 0;
            let mut seen = HashSet::new();
            for id in targets {
                control.check()?;
                let (existing, target) = if doc.mesh(id).is_some() {
                    (
                        doc.binding_for_mesh(id).map(|b| (&b.id, &b.axes)),
                        BindingGridTarget::Mesh(id.clone()),
                    )
                } else if let Some(glue) = doc.glue(id) {
                    (
                        glue.binding.as_ref().map(|b| (&glue.id, &b.axes)),
                        BindingGridTarget::Glue(id.clone()),
                    )
                } else if let Some(b) = doc.scene_binding(id) {
                    (
                        Some((&b.id, &b.axes)),
                        BindingGridTarget::Scene(b.target_id().to_owned()),
                    )
                } else if doc.part(id).is_some()
                    || doc.bone(id).is_some()
                    || doc.transform(id).is_some()
                {
                    (
                        {
                            let mut groups = doc.bindings_for_scene(id);
                            let first = groups.next();
                            if groups.next().is_some() {
                                return Err(error(
                                    "AMBIGUOUS_BINDING",
                                    "Select a property group to edit its samples",
                                ));
                            }
                            first.map(|b| (&b.id, &b.axes))
                        },
                        BindingGridTarget::Scene(id.clone()),
                    )
                } else {
                    return Err(error("INVALID_BINDING_TARGET", id));
                };
                if let Some((owner, _)) = existing {
                    if !seen.insert(owner) {
                        return Err(error(
                            "INVALID_SELECTION",
                            "Select each sampling table once",
                        ));
                    }
                }
                let is_shape = doc.mesh(id).is_some()
                    || matches!(
                        &target,
                        BindingGridTarget::Scene(t)
                            if doc.transform(t).is_some() || doc.bone(t).is_some()
                    );
                let (owner, axis) = match existing {
                    Some((owner, axes))
                        if matches!(action, DeleteCurrent)
                            && is_shape
                            && axes.iter().all(|a| a.samples.len() == 1)
                            && axes.iter().any(|a| {
                                a.parameter_id == parameter && a.samples[0].value == value
                            }) =>
                    {
                        this.edit_binding_grid(
                            BindingGridEdit::Delete {
                                owner: owner.clone(),
                            },
                            limits,
                            control,
                        )?;
                        changes += 1;
                        continue;
                    }
                    Some((owner, axes)) => (
                        owner.clone(),
                        axes.iter().find(|a| a.parameter_id == parameter),
                    ),
                    None if samples.is_empty() => continue,
                    None => {
                        let owner = if matches!(target, BindingGridTarget::Glue(_)) {
                            id.clone()
                        } else {
                            uuid::Uuid::new_v4().to_string()
                        };
                        this.edit_binding_grid(
                            BindingGridEdit::Create {
                                id: owner.clone(),
                                target,
                            },
                            limits,
                            control,
                        )?;
                        (owner, None)
                    }
                };
                let operations: Vec<_> = match (action, axis) {
                    (DeleteAll, Some(axis)) => vec![GridOperation::RemoveAxis {
                        axis_id: axis.id.clone(),
                        reduction: Some(AxisReduction::Resample(
                            value.clamp(axis.keys[0], *axis.keys.last().unwrap()),
                        )),
                        keep_pending: false,
                    }],
                    (DeleteCurrent, Some(axis)) => axis
                        .samples
                        .iter()
                        .find(|sample| sample.value == value)
                        .map(|sample| {
                            if axis.samples.len() == 1 {
                                GridOperation::RemoveAxis {
                                    axis_id: axis.id.clone(),
                                    reduction: Some(AxisReduction::Slice(value)),
                                    keep_pending: false,
                                }
                            } else {
                                GridOperation::DeleteSample {
                                    sample_id: sample.id.clone(),
                                }
                            }
                        })
                        .into_iter()
                        .collect(),
                    (DeleteAll | DeleteCurrent, None) => vec![],
                    (_, Some(axis)) => samples
                        .iter()
                        .copied()
                        .filter(|v| !axis.keys.contains(v))
                        .map(|value| GridOperation::InsertSample {
                            axis_id: axis.id.clone(),
                            id: uuid::Uuid::new_v4().to_string(),
                            value,
                        })
                        .collect(),
                    (_, None) => vec![GridOperation::AddAxis {
                        axis: zipzi_core::BindingAxis::new(parameter, samples.clone()),
                    }],
                };
                for operation in operations {
                    this.edit_binding_grid(
                        BindingGridEdit::Edit {
                            owner: owner.clone(),
                            operation,
                        },
                        limits,
                        control,
                    )?;
                    changes += 1;
                }
            }
            Ok(changes)
        })
    }
}
