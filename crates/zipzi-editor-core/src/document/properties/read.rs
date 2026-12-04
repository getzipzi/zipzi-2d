use super::*;

impl Document {
    pub(crate) fn property_parameter_values(
        &self,
        model: &zipzi_core::state::DocumentState,
    ) -> zipzi_core::PreviewValues {
        // Match Modeling's parameter normalization without evaluating geometry.
        let requested = self.session.preview_values();
        model
            .parameter_order()
            .iter()
            .filter_map(|id| model.parameter(id))
            .map(|p| {
                let requested = requested.get(&p.id).copied().unwrap_or(p.default_value);
                let value = if p.repeat {
                    let range = p.maximum - p.minimum;
                    let normalized = (requested - p.minimum) / range;
                    let wrapped = if normalized.is_finite() {
                        normalized - normalized.floor()
                    } else {
                        (((requested as f64 - p.minimum as f64) % range as f64)
                            .rem_euclid(range as f64)
                            / range as f64) as f32
                    };
                    let value = wrapped * range + p.minimum;
                    if value < p.minimum || value >= p.maximum {
                        p.minimum
                    } else {
                        value
                    }
                } else {
                    requested.clamp(p.minimum, p.maximum)
                };
                (p.id.clone(), value)
            })
            .collect()
    }

    fn scene_property_scope(
        &self,
        model: &zipzi_core::state::DocumentState,
        id: &str,
        blend_id: &str,
    ) -> PropertyScope {
        use zipzi_core::SceneTrackEvaluation;
        let values = std::cell::LazyCell::new(|| self.property_parameter_values(model));
        if model
            .blend_bindings_for_target(blend_id)
            .any(|b| !zipzi_core::evaluation::evaluate_blend_binding(model, &values, b).is_empty())
        {
            return PropertyScope::DeformerBlendShape;
        }
        let Some(binding) = model
            .binding_for_scene(id)
            .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
        else {
            return PropertyScope::Object;
        };
        let active: Vec<_> = binding
            .axes
            .iter()
            .filter(|a| !a.parameter_id.is_empty())
            .collect();
        let slot = binding.track.samples().position(|sample| {
            sample.keys.len() == active.len()
                && active.iter().zip(sample.keys).all(|(a, key)| {
                    values
                        .get(&a.parameter_id)
                        .is_some_and(|value| (value - key).abs() < 1e-6)
                })
        });
        slot.map_or(PropertyScope::InterpolatedDeformer, |slot| {
            PropertyScope::DeformerKeyform {
                binding: binding.id.clone(),
                samples: binding.track.sample_ids(slot).to_vec(),
            }
        })
    }

    /// Committed values remain stable while an inspector candidate is displayed.
    pub fn property_values(&self, object: &ObjectRef) -> Result<PropertyValues> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.property_values");
        let model = self.session.document();
        let scope = self.property_scope(object);
        let mut values = if scope == PropertyScope::InterpolatedBone {
            let pose = zipzi_core::evaluation::sample_bone_base(&*model, |id| {
                self.session.preview_values().get(id).copied()
            })?;
            let index = model
                .bone_order()
                .iter()
                .position(|id| id == &object.id)
                .ok_or_else(|| anyhow!("Bone no longer exists"))?;
            crate::property::bone::values(
                crate::property::bone::scoped_payload(&model, &object.id, &scope)?,
                Some(pose[index]),
            )?
        } else {
            Self::domain_property_values(&model, object, &scope)?
        };
        Self::read_display_color(&model, object, &mut values);
        if matches!(
            scope,
            PropertyScope::InterpolatedGlue | PropertyScope::UnavailableGlueBlendShape { .. }
        ) {
            // Read-only preview positions have no stored authoring target. Show
            // their evaluated strength instead of the unrelated base field.
            let glue = model.glue(&object.id).unwrap();
            values.insert(
                crate::property::glue::INTENSITY.key,
                crate::PropertyValue::Float(zipzi_core::evaluation::evaluated_glue_intensity(
                    &*model,
                    &self.property_parameter_values(&model),
                    glue,
                )),
            );
        }
        Ok(values)
    }

    pub fn property_scope(&self, object: &ObjectRef) -> PropertyScope {
        if matches!(
            object.kind,
            ObjectKind::MotionRegistration
                | ObjectKind::Texture
                | ObjectKind::MotionGroup
                | ObjectKind::ExpressionEntry
                | ObjectKind::Physics
                | ObjectKind::Pose
                | ObjectKind::PoseGroup
                | ObjectKind::PoseEntry
                | ObjectKind::PoseLink
        ) {
            return PropertyScope::Resource {
                revision: self.model_generation(),
            };
        }
        if object.kind == ObjectKind::Glue {
            let model = self.session.document();
            return crate::property::glue::scope(
                self,
                &model,
                object,
                &self.property_parameter_values(&model),
            );
        }
        if object.kind == ObjectKind::Part {
            let model = self.session.document();
            if let Some(os) = model.offscreen_for_part(&object.id) {
                return match self.scene_property_scope(&model, &object.id, &os.id) {
                    PropertyScope::DeformerKeyform { binding, samples } => {
                        PropertyScope::OffscreenKeyform { binding, samples }
                    }
                    PropertyScope::InterpolatedDeformer => PropertyScope::InterpolatedOffscreen,
                    PropertyScope::DeformerBlendShape => PropertyScope::OffscreenBlendShape,
                    scope => scope,
                };
            }
            return self.scene_property_scope(&model, &object.id, &object.id);
        }
        if object.kind == ObjectKind::Bone {
            return match self.scene_property_scope(&self.session.document(), &object.id, &object.id)
            {
                PropertyScope::DeformerKeyform { binding, samples } => {
                    PropertyScope::BoneKeyform { binding, samples }
                }
                PropertyScope::InterpolatedDeformer => PropertyScope::InterpolatedBone,
                scope => scope,
            };
        }
        if !matches!(object.kind, ObjectKind::Mesh | ObjectKind::Deformer) {
            return PropertyScope::Object;
        }
        let model = self.session.document();
        if object.kind == ObjectKind::Deformer {
            return self.scene_property_scope(&model, &object.id, &object.id);
        }
        let Some(binding) = model
            .binding_for_mesh(&object.id)
            .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
        else {
            return PropertyScope::Object;
        };
        let form = binding.keyforms.iter().find(|form| {
            binding
                .axes
                .iter()
                .filter(|a| !a.parameter_id.is_empty())
                .count()
                == form.keys.len()
                && binding
                    .axes
                    .iter()
                    .filter(|a| !a.parameter_id.is_empty())
                    .zip(&form.keys)
                    .all(|(axis, key)| {
                        model
                            .parameter(&axis.parameter_id)
                            .is_some_and(|parameter| {
                                let value = self
                                    .session
                                    .preview_values()
                                    .get(&axis.parameter_id)
                                    .copied()
                                    .unwrap_or(parameter.default_value)
                                    .clamp(parameter.minimum, parameter.maximum);
                                // Modeling preview inputs are constrained to the parameter
                                // range, but repeating parameters still wrap its upper end.
                                // Match runtime evaluation when choosing the authoring target.
                                let value = if parameter.repeat {
                                    let range = parameter.maximum - parameter.minimum;
                                    let normalized = (value - parameter.minimum) / range;
                                    let wrapped = (normalized - normalized.floor()) * range
                                        + parameter.minimum;
                                    if wrapped < parameter.minimum || wrapped >= parameter.maximum {
                                        parameter.minimum
                                    } else {
                                        wrapped
                                    }
                                } else {
                                    value
                                };
                                (value - key).abs() < 1e-6
                            })
                    })
        });
        form.map_or(PropertyScope::InterpolatedMesh, |f| {
            PropertyScope::MeshKeyform {
                binding: binding.id.clone(),
                samples: f.samples.clone(),
            }
        })
    }

    pub(crate) fn property_values_in(
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        scope: &PropertyScope,
    ) -> Result<PropertyValues> {
        let mut values = Self::domain_property_values(model, object, scope)?;
        Self::read_display_color(model, object, &mut values);
        Ok(values)
    }

    fn read_display_color(
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        values: &mut PropertyValues,
    ) {
        if let Some(spec) = display_color::spec(object.kind) {
            let value = display_color::read(model, object.kind, &object.id);
            values.insert(spec.key, crate::PropertyValue::DisplayColor(value));
        }
    }

    fn domain_property_values(
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        scope: &PropertyScope,
    ) -> Result<PropertyValues> {
        if object.kind == ObjectKind::Placeholder {
            ensure!(
                model
                    .rig()
                    .is_some_and(|rig| rig.slots.iter().any(|slot| slot
                        .placeholders
                        .iter()
                        .any(|placeholder| placeholder.id == object.id))),
                "Placeholder no longer exists"
            );
            return Ok(PropertyValues::new());
        }
        if object.kind == ObjectKind::ControlShape {
            ensure!(
                model.control_shape(&object.id).is_some(),
                "Control shape no longer exists"
            );
            return Ok(PropertyValues::new());
        }
        if object.kind == ObjectKind::Deformer {
            return crate::property::deformer::values(model, &object.id, scope);
        }
        if object.kind == ObjectKind::Part {
            return crate::property::part::values(model, &object.id, scope);
        }
        if object.kind == ObjectKind::Glue {
            return crate::property::glue::values(model, object, scope);
        }
        if object.kind == ObjectKind::Bone {
            return crate::property::bone::values(
                crate::property::bone::scoped_payload(model, &object.id, scope)?,
                None,
            );
        }
        if object.kind != ObjectKind::Mesh {
            return crate::property::values_from(model, object);
        }
        let payload = crate::property::mesh::inspector_payload(model, &object.id, scope)?;
        let attached = model.slot_for_mesh(&object.id).is_some();
        crate::property_specs(object.kind)
            .iter()
            .filter(|spec| !attached || spec.key != crate::property::mesh::DRAW_ORDER.key)
            .map(|spec| Ok((spec.key, spec.read(&payload)?)))
            .collect()
    }

    pub fn draw_order_owner(&self, object: &ObjectRef) -> ObjectRef {
        if object.kind == ObjectKind::DrawOrderGroup {
            return ObjectRef::new(ObjectKind::Part, &object.id);
        }
        if object.kind == ObjectKind::Offscreen
            && let Some(os) = self.session.document().offscreen(&object.id)
        {
            return ObjectRef::new(ObjectKind::Part, &os.part_id);
        }
        if object.kind == ObjectKind::Mesh
            && let Some(attachment) = self.session.document().slot_for_mesh(&object.id)
        {
            return ObjectRef::new(ObjectKind::Slot, &attachment.id);
        }
        object.clone()
    }
}
