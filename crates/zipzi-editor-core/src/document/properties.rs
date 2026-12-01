//! Atomic property edits and owned inspector candidates.
#[cfg(test)]
#[path = "properties/deformer_tests.rs"]
mod deformer_tests;
#[cfg(test)]
#[path = "properties/part_tests.rs"]
mod part_tests;
use super::*;
use crate::property::document as document_properties;
use crate::{ObjectKind, ObjectRef, PropertyPatch, PropertyScope, PropertyValues};
use anyhow::bail;

pub(crate) enum PreparedProperties {
    Draft(crate::runtime_host::HostedDraft),
    Parent(crate::PaletteMovePlan),
    BoneParent(crate::BoneReparentPlan),
}
impl PreparedProperties {
    fn version(&self) -> zipzi_sdk::Version {
        match self {
            Self::Draft(draft) => draft.base_version(),
            Self::Parent(plan) => plan.source_version(),
            Self::BoneParent(plan) => plan.version(),
        }
    }
}

enum PropertyPayload {
    Unchanged,
    Object(serde_json::Value),
    DeformationParent(crate::PaletteMovePlan),
    Physics(zipzi_core::document::PhysicsPatch),
    Motion(zipzi_core::document::MotionEdit),
    Pose(zipzi_core::document::PoseEdit),
    Expression(zipzi_core::document::ExpressionEdit),
}
impl PropertyPayload {
    fn json(self) -> Result<serde_json::Value> {
        if let Self::Object(value) = self {
            Ok(value)
        } else {
            bail!("Expected object payload")
        }
    }
    fn json_ref(&self) -> Result<&serde_json::Value> {
        if let Self::Object(value) = self {
            Ok(value)
        } else {
            bail!("Expected object payload")
        }
    }
}

impl Document {
    fn property_parameter_values(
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
        if scope == PropertyScope::InterpolatedBone {
            let pose = zipzi_core::evaluation::sample_bone_base(&*model, |id| {
                self.session.preview_values().get(id).copied()
            })?;
            let index = model
                .bone_order()
                .iter()
                .position(|id| id == &object.id)
                .ok_or_else(|| anyhow!("Bone no longer exists"))?;
            return crate::property::bone::values(
                crate::property::bone::scoped_payload(&model, &object.id, &scope)?,
                Some(pose[index]),
            );
        }
        let mut values = Self::property_values_in(&model, object, &scope)?;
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
        if object.kind == ObjectKind::Mesh
            && let Some(attachment) = self.session.document().slot_for_mesh(&object.id)
        {
            return ObjectRef::new(ObjectKind::Slot, &attachment.id);
        }
        object.clone()
    }

    pub fn set_object_property(
        &mut self,
        object: &ObjectRef,
        field: &str,
        value: serde_json::Value,
    ) -> Result<()> {
        let owner;
        let object = if field == "draw_order" {
            owner = self.draw_order_owner(object);
            &owner
        } else {
            object
        };
        let patch = self.object_property_patch(object, field, &value)?;
        self.set_object_properties(object, &patch)
    }

    pub(crate) fn object_property_patch(
        &self,
        object: &ObjectRef,
        field: &str,
        value: &serde_json::Value,
    ) -> Result<PropertyPatch> {
        let spec = crate::property_specs(object.kind)
            .iter()
            .find(|s| s.path == field)
            .ok_or_else(|| anyhow!("This property is read only"))?;
        let current = self.property_values(object)?;
        ensure!(
            current.contains_key(&spec.key),
            "This property requires an element index"
        );
        let expected = crate::property_specs(object.kind)
            .iter()
            .filter(|s| s.same_group(spec))
            .map(|s| (s.key, current[&s.key].clone()))
            .collect();
        Ok(PropertyPatch {
            scope: if spec.keyframed || object.kind == ObjectKind::Texture {
                self.property_scope(object)
            } else {
                PropertyScope::Object
            },
            expected,
            changes: [(spec.key, spec.decode(value)?)].into(),
        })
    }

    fn validate_property_baseline(&self, object: &ObjectRef, patch: &PropertyPatch) -> Result<()> {
        self.ensure_editable(std::slice::from_ref(object))?;
        if let PropertyScope::Resource { revision } = patch.scope {
            ensure!(
                revision == self.model_generation(),
                "Resource field address expired"
            );
        }
        if matches!(
            object.kind,
            ObjectKind::MotionRegistration
                | ObjectKind::MotionGroup
                | ObjectKind::ExpressionEntry
                | ObjectKind::Texture
        ) {
            ensure!(
                patch.scope == self.property_scope(object),
                "Resource field address expired"
            );
        }
        let specs = crate::property_specs(object.kind);
        let current = self.property_values(object)?;
        for (id, value) in &patch.expected {
            ensure!(
                current.get(id) == Some(value),
                "Property changed outside this form: {}. Reload the group before applying.",
                id.name()
            );
        }
        for (id, value) in &patch.changes {
            let spec = crate::property_spec(*id)
                .filter(|spec| spec.key.object_kind() == object.kind)
                .ok_or_else(|| anyhow!("This property is read only"))?;
            ensure!(patch.expected.contains_key(id), "Missing property baseline");
            ensure!(
                current.contains_key(id),
                "This field is unavailable for the current object type"
            );
            spec.validate(value)?;
            ensure!(!spec.readonly, "This property is read only");
            if spec.keyframed {
                ensure!(
                    patch.scope.shape_editable(),
                    "Select a stored keyform or return BlendShapes to their base shape before editing this property"
                );
                ensure!(
                    patch.scope == self.property_scope(object),
                    "Keyform target changed"
                );
            }
            ensure!(
                specs
                    .iter()
                    .filter(|s| s.same_group(&spec))
                    .all(|s| patch.expected.contains_key(&s.key)),
                "Missing property baseline"
            );
        }
        Ok(())
    }

    fn checked_payload(
        &self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<PropertyPayload> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.checked_payload");
        self.validate_property_baseline(object, patch)?;
        let parent_field = match object.kind {
            ObjectKind::Deformer => Some(crate::property::deformer::PARENT.key),
            ObjectKind::Mesh => Some(crate::property::mesh::DEFORMER.key),
            _ => None,
        };
        if let Some(field) = parent_field.filter(|field| patch.changes.contains_key(field)) {
            ensure!(
                patch.changes.len() == 1,
                "Parent changes must be independent"
            );
            let parent = patch.changes[&field].text();
            if self.model().scene_deformer_parent(&object.id) == Some(parent.as_str()) {
                return Ok(PropertyPayload::Unchanged);
            }
            return self
                .plan_palette_move(crate::PaletteMove {
                    projection: crate::PaletteProjection::Deformation,
                    sources: vec![object.clone()],
                    target: (!parent.is_empty()).then(|| {
                        let kind = if self.model().bone(&parent).is_some() {
                            ObjectKind::Bone
                        } else {
                            ObjectKind::Deformer
                        };
                        ObjectRef::new(kind, parent)
                    }),
                    position: crate::PalettePosition::Inside,
                })
                .map(PropertyPayload::DeformationParent);
        }
        let specs = crate::property_specs(object.kind);
        if object.kind == ObjectKind::PhysicsGroup {
            return crate::property::physics::patch(
                &self.session.document(),
                object,
                &patch.changes,
            )
            .map(PropertyPayload::Physics);
        }
        let mut payload = if object.kind == ObjectKind::Part {
            crate::property::part::payload(&self.session.document(), &object.id, &patch.scope)?
        } else if object.kind == ObjectKind::Bone {
            crate::property::bone::scoped_payload(
                &self.session.document(),
                &object.id,
                &patch.scope,
            )?
        } else if object.kind == ObjectKind::Deformer {
            crate::property::deformer::inspector_payload(
                &self.session.document(),
                &object.id,
                &patch.scope,
            )?
        } else if object.kind == ObjectKind::Mesh {
            if patch.mesh_presentation_only(object.kind) || patch.uses_scalar_patch(object.kind) {
                crate::property::mesh::inspector_payload(
                    &self.session.document(),
                    &object.id,
                    &patch.scope,
                )?
            } else {
                crate::property::mesh::payload(&self.session.document(), &object.id, &patch.scope)?
            }
        } else if object.kind == ObjectKind::Motion || patch.uses_scalar_patch(object.kind) {
            crate::property::inspector_payload(&self.session.document(), object)?
        } else {
            crate::property::object_payload(&self.session.document(), object)?
        };
        for (id, value) in &patch.changes {
            let spec = specs
                .iter()
                .find(|spec| spec.key == *id)
                .expect("validated property key");
            spec.write(&mut payload, value)?;
        }
        match object.kind {
            ObjectKind::MotionGroup | ObjectKind::MotionRegistration => {
                crate::property::animation_entry::motion_patch(
                    &self.session.document(),
                    object,
                    payload,
                )
                .map(PropertyPayload::Motion)
            }
            ObjectKind::ExpressionEntry => crate::property::animation_entry::expression_patch(
                &self.session.document(),
                object,
                payload,
            )
            .map(PropertyPayload::Expression),
            ObjectKind::Pose
            | ObjectKind::PoseGroup
            | ObjectKind::PoseEntry
            | ObjectKind::PoseLink => {
                crate::property::business::pose_patch(&self.session.document(), object, payload)
                    .map(PropertyPayload::Pose)
            }
            ObjectKind::Physics => crate::property::business::physics_patch(object, payload)
                .map(PropertyPayload::Physics),
            _ => Ok(PropertyPayload::Object(payload)),
        }
    }

    fn apply_properties(
        edit: &mut Commands<'_>,
        object: &ObjectRef,
        patch: &PropertyPatch,
        payload: PropertyPayload,
        organization: Option<crate::document::sorting::OrganizationMove>,
    ) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.apply_properties");
        if let PropertyPayload::Physics(patch) = payload {
            return Ok(edit.patch_physics(&patch)?);
        }
        let payload = match payload {
            PropertyPayload::Unchanged => return Ok(()),
            PropertyPayload::DeformationParent(plan) => {
                let _ = plan;
                anyhow::bail!("Parent changes must publish their prepared candidate");
            }
            PropertyPayload::Motion(intent) => return Ok(edit.edit_motion(intent)?),
            PropertyPayload::Pose(intent) => return Ok(edit.edit_pose(intent)?),
            PropertyPayload::Expression(intent) => return Ok(edit.edit_expression(intent)?),
            payload => payload.json()?,
        };
        if object.kind == ObjectKind::Document {
            if patch
                .changes
                .keys()
                .any(|key| document_properties::is_model3_effect_field(*key))
            {
                let settings =
                    document_properties::patch_motion_effects(&edit.read_document()?, patch)?;
                edit.replace_model3_settings(settings)?;
            }
            if let Some(crate::PropertyValue::References(ids)) = patch
                .changes
                .get(&document_properties::BREATH_PARAMETERS.key)
            {
                let mut state = edit.read_document()?.editor_state().clone();
                state.breath_preview_parameters = Some(ids.clone());
                edit.replace_editor_state(state)?;
            }
            if patch.is_motion_effect_mapping() {
                return Ok(());
            }
        }
        if object.kind == ObjectKind::Texture {
            let current = edit.read_document()?;
            let original = current
                .asset(&object.id)
                .ok_or_else(|| anyhow!("Texture no longer exists"))?;
            return Ok(
                edit.edit_resource(zipzi_contract::document::ResourceEdit::PatchName {
                    id: object.id.clone(),
                    expected: original.name.clone(),
                    name: payload["name"].as_str().unwrap().into(),
                })?,
            );
        }
        if object.kind == ObjectKind::Part
            && patch
                .changes
                .keys()
                .any(|key| crate::property::part::is_offscreen(*key))
        {
            return crate::property::part::apply_offscreen(edit, &object.id, patch, &payload);
        }
        if object.kind == ObjectKind::Mesh
            && patch
                .changes
                .contains_key(&crate::property::mesh::TEXTURE.key)
        {
            ensure!(
                patch.changes.len() == 1,
                "Texture changes must be independent"
            );
            let expected = edit
                .read_document()?
                .scene_field(&object.id, zipzi_contract::document::SceneField::Texture)
                .map_err(|s| anyhow!("{}: {}", s.code, s.message))?;
            return Ok(edit
                .edit_scene(
                    zipzi_contract::document::SceneEdit::Patch {
                        id: object.id.clone(),
                        expected,
                        value: zipzi_contract::document::SceneFieldValue::Texture(
                            payload["texture_choice"].as_str().unwrap().into(),
                        ),
                        clear_glue_pairs: false,
                    },
                    Default::default(),
                    &Default::default(),
                )
                .map(|_| ())?);
        }
        if object.kind == ObjectKind::Glue
            && patch
                .changes
                .contains_key(&crate::property::glue::INTENSITY.key)
        {
            return crate::property::glue::apply_intensity(edit, object, patch, &payload);
        }
        if patch.uses_scalar_patch(object.kind) {
            let scalar = Self::scalar_patch(&edit.read_document()?, object, patch, &payload)?;
            return Ok(edit.patch_property(scalar)?);
        }
        if object.kind == ObjectKind::Slot {
            if let Some(crate::PropertyValue::Integer(value)) =
                patch.changes.get(&crate::property::SLOT_DRAW_ORDER.key)
            {
                edit.edit_rig(zipzi_sdk::RigEdit::SetSlotDrawOrder {
                    slot: object.id.clone(),
                    value: i32::try_from(*value)?,
                })?;
            }
            if let Some(crate::PropertyValue::Text(id)) =
                patch.changes.get(&crate::property::SLOT_PLACEHOLDER.key)
            {
                edit.edit_rig(zipzi_sdk::RigEdit::SetSlotPlaceholder {
                    slot: object.id.clone(),
                    placeholder: (!id.is_empty()).then(|| id.clone()),
                })?;
            }
            return Ok(());
        }
        if object.kind == ObjectKind::Motion {
            return crate::property::motion::apply(edit, &object.id, payload);
        }
        if matches!(
            object.kind,
            ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Glue | ObjectKind::Offscreen
        ) && patch.changes.len() == 1
            && patch
                .changes
                .keys()
                .all(|key| crate::property_spec(*key).is_some_and(|s| s.path == "name"))
        {
            let expected = edit
                .read_document()?
                .scene_field(&object.id, zipzi_contract::document::SceneField::Label)
                .map_err(|s| anyhow!("{}: {}", s.code, s.message))?;
            return Ok(edit
                .edit_scene(
                    zipzi_contract::document::SceneEdit::Patch {
                        id: object.id.clone(),
                        expected,
                        value: zipzi_contract::document::SceneFieldValue::Label(
                            payload["name"].as_str().unwrap().into(),
                        ),
                        clear_glue_pairs: false,
                    },
                    Default::default(),
                    &Default::default(),
                )
                .map(|_| ())?);
        }
        if let Some(plan) = organization {
            plan.apply(edit, object)?;
        }
        if object.kind == ObjectKind::Deformer {
            return crate::property::deformer::apply(edit, &object.id, patch, &payload);
        }
        if object.kind == ObjectKind::Bone {
            return crate::property::bone::apply(edit, patch, payload);
        }
        if object.kind == ObjectKind::Part
            && patch
                .changes
                .contains_key(&crate::property::part::ENABLED.key)
        {
            return crate::property::part::apply_enabled(edit, &object.id, &payload);
        }
        if object.kind != ObjectKind::Mesh {
            return replace(edit, object.kind, payload);
        }
        use crate::property::mesh;
        let current = edit.read_document()?;
        let original = current
            .mesh(&object.id)
            .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
        let mut next: zipzi_core::Mesh = if patch.mesh_presentation_only(object.kind) {
            let mut next = original.clone();
            next.name = serde_json::from_value(payload["name"].clone())?;
            next.enabled = serde_json::from_value(payload["enabled"].clone())?;
            next.appearance = serde_json::from_value(payload["appearance"].clone())?;
            next.draw_order = serde_json::from_value(payload["draw_order"].clone())?;
            next
        } else {
            serde_json::from_value(payload.clone())?
        };
        if patch.changes.contains_key(&mesh::COLOR_BLEND.key)
            || patch.changes.contains_key(&mesh::ALPHA_BLEND.key)
        {
            mesh::normalize_blend(&mut next, &payload)?;
        }
        next.double_sided = !payload["culling"].as_bool().unwrap();
        let pose_changed = patch.changes.keys().any(|key| {
            crate::property_specs(ObjectKind::Mesh)
                .iter()
                .any(|spec| spec.key == *key && spec.keyframed)
        });
        if let Some((binding, form)) = mesh::keyform(&current, &object.id, &patch.scope)? {
            if pose_changed {
                let mut form = form.clone();
                form.appearance = next.appearance;
                form.draw_order = next.draw_order;
                edit.set_mesh_keyform(binding, form)?;
            }
            next.appearance = original.appearance;
            next.draw_order = original.draw_order;
        }
        if &next != original {
            edit.replace_mesh(next)?;
        }
        Ok(())
    }

    fn scalar_patch(
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        patch: &PropertyPatch,
        payload: &serde_json::Value,
    ) -> Result<zipzi_core::state::PropertyPatch> {
        use zipzi_core::state::PropertyPatch as P;
        let id = object.id.clone();
        fn read<T: serde::de::DeserializeOwned>(p: &serde_json::Value, key: &str) -> Result<T> {
            Ok(serde_json::from_value(p[key].clone())?)
        }
        Ok(match object.kind {
            ObjectKind::Mesh => P::Mesh {
                id,
                keyform: crate::property::mesh::keyform(model, &object.id, &patch.scope)?
                    .map(|(binding, form)| (binding.to_owned(), form.samples.clone())),
                appearance: read(payload, "appearance")?,
                draw_order: read(payload, "draw_order")?,
            },
            ObjectKind::Parameter => P::Parameter {
                id,
                minimum: read(payload, "minimum")?,
                maximum: read(payload, "maximum")?,
                default_value: read(payload, "default_value")?,
                decimal_places: read(payload, "decimal_places")?,
            },
            ObjectKind::Part => P::Part {
                id,
                draw_order: read(payload, "draw_order")?,
            },
            ObjectKind::Motion => P::Motion {
                id,
                duration: read(payload, "duration")?,
                fps: read(payload, "fps")?,
                fade_in: read(payload, "fade_in")?,
                fade_out: read(payload, "fade_out")?,
            },
            ObjectKind::Expression => P::Expression {
                id,
                fade_in: read(payload, "fade_in")?,
                fade_out: read(payload, "fade_out")?,
            },
            ObjectKind::Document => P::Export {
                padding_pixels: read(&payload["export_settings"], "padding_pixels")?,
                minimum_extent: read(&payload["export_settings"], "minimum_extent")?,
            },
            _ => bail!("This property does not support scalar patches"),
        })
    }

    fn parameter_from_payload(
        &self,
        object: &ObjectRef,
        payload: serde_json::Value,
    ) -> Result<ParameterDraft> {
        let group = payload["group_id"].as_str().unwrap_or_default().to_owned();
        let p: zipzi_core::Parameter = serde_json::from_value(payload)?;
        let mut draft = self.parameter_draft(&object.id)?;
        draft.name = p.name;
        draft.runtime_id = p.runtime_id;
        draft.minimum = p.minimum;
        draft.maximum = p.maximum;
        draft.default_value = p.default_value;
        draft.decimal_places = p.decimal_places;
        draft.repeat = p.repeat;
        draft.kind = p.kind;
        draft.group_id = (!group.is_empty()).then_some(group);
        Ok(draft)
    }

    fn parameter_group_from_payload(
        &self,
        id: &str,
        payload: &serde_json::Value,
    ) -> Result<crate::ParameterGroupDraft> {
        let mut draft = self.parameter_group_draft(id)?;
        draft.name = payload["name"].as_str().unwrap_or_default().into();
        draft.runtime_id = payload["runtime_id"].as_str().unwrap_or_default().into();
        Ok(draft)
    }

    pub fn validate_object_properties(
        &self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.validate_properties");
        if object.kind == ObjectKind::PhysicsGroup {
            let PropertyPayload::Physics(patch) = self.checked_payload(object, patch)? else {
                unreachable!()
            };
            let status = self.session.document().validate_physics_patch(&patch);
            ensure!(status.is_ok(), "{}: {}", status.code, status.message);
            return Ok(());
        }
        self.prepare_object_properties(object, patch).map(|_| ())
    }

    fn prepare_property_organization(
        &self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<Option<crate::document::sorting::OrganizationMove>> {
        let field = match object.kind {
            ObjectKind::Mesh => crate::property::mesh::PART.key,
            ObjectKind::Deformer => crate::property::deformer::PART.key,
            _ => return Ok(None),
        };
        let Some(value) = patch.changes.get(&field) else {
            return Ok(None);
        };
        if object.kind == ObjectKind::Deformer {
            ensure!(patch.changes.len() == 1, "Part changes must be independent");
        }
        let part = value.text();
        let destination = (!part.is_empty()).then_some(part);
        if self.model().organization_owner(&object.id) == destination.as_deref() {
            return Ok(None);
        }
        self.prepare_organization_move(object, crate::OrganizationDestination::Part(destination))
    }

    pub(crate) fn prepare_object_properties(
        &self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<Option<PreparedProperties>> {
        if let Some(parent) = patch.changes.get(&crate::property::bone::PARENT.key) {
            self.validate_property_baseline(object, patch)?;
            ensure!(
                patch.changes.len() == 1,
                "Parent changes must be independent"
            );
            let id = parent.text();
            let parent = (!id.is_empty()).then(|| ObjectRef::new(ObjectKind::Bone, id));
            let plan = self.plan_bone_reparent(object.clone(), parent)?;
            return Ok(Some(PreparedProperties::BoneParent(plan)));
        }
        let payload = self.checked_payload(object, patch)?;
        if object.kind == ObjectKind::Parameter {
            let draft = self.parameter_from_payload(object, payload.json()?)?;
            return self
                .prepare_parameter_update(&object.id, &draft)
                .map(|draft| Some(PreparedProperties::Draft(draft)));
        }
        if object.kind == ObjectKind::ParameterGroup {
            self.validate_parameter_group(
                Some(&object.id),
                &self.parameter_group_from_payload(&object.id, payload.json_ref()?)?,
            )?;
            return Ok(None);
        }
        if let PropertyPayload::DeformationParent(plan) = payload {
            return Ok(Some(PreparedProperties::Parent(plan)));
        }
        let mut edit = self.session.begin_draft("Edit object properties", None)?;
        let organization = self.prepare_property_organization(object, patch)?;
        edit.apply(|sdk| Self::apply_properties(sdk, object, patch, payload, organization))?;
        Ok(Some(PreparedProperties::Draft(edit)))
    }

    pub fn set_object_properties(
        &mut self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<()> {
        let prepared = self.prepare_object_properties(object, patch)?;
        self.set_prepared_properties(object, patch, prepared)
    }

    pub(crate) fn set_prepared_properties(
        &mut self,
        object: &ObjectRef,
        patch: &PropertyPatch,
        prepared: Option<PreparedProperties>,
    ) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.set_properties");
        if patch
            .changes
            .iter()
            .all(|(id, value)| patch.expected.get(id) == Some(value))
        {
            return Ok(());
        }
        self.finish_edit()?;
        // Ending another owner may change the keyform scope or field baseline
        // without advancing the SDK version (for example, preview navigation).
        self.validate_property_baseline(object, patch)?;
        let prepared = if prepared
            .as_ref()
            .is_some_and(|edit| edit.version() != self.session.version())
        {
            self.prepare_object_properties(object, patch)?
        } else {
            prepared
        };
        let Some(edit) = prepared else {
            let payload = self.checked_payload(object, patch)?;
            let draft = self.parameter_group_from_payload(&object.id, payload.json_ref()?)?;
            return self.update_parameter_group(&object.id, draft, self.parameter_model_revision());
        };
        let mut edit = match edit {
            PreparedProperties::BoneParent(plan) => {
                self.execute_bone_reparent(&plan)?;
                return Ok(());
            }
            PreparedProperties::Parent(plan) => {
                self.execute_palette_move(&plan)?;
                return Ok(());
            }
            PreparedProperties::Draft(edit) => edit,
        };
        let preserves_structure = patch.preserves_structure()
            && (object.kind != ObjectKind::Parameter || {
                let old = self
                    .session
                    .document()
                    .parameter(&object.id)
                    .unwrap()
                    .clone();
                let next = edit
                    .candidate_document()
                    .parameter(&object.id)
                    .unwrap()
                    .clone();
                old.name == next.name && old.runtime_id == next.runtime_id
            });
        let previous_revision = self.projection_revision;
        let before = self.session.document();
        let receipt = edit.commit_to(&mut self.session)?;
        if matches!(
            object.kind,
            ObjectKind::Bone
                | ObjectKind::Slot
                | ObjectKind::RigConstraint
                | ObjectKind::Expression
                | ObjectKind::ExpressionEntry
                | ObjectKind::Motion
                | ObjectKind::MotionGroup
                | ObjectKind::MotionRegistration
                | ObjectKind::PhysicsGroup
                | ObjectKind::Physics
                | ObjectKind::Pose
                | ObjectKind::PoseGroup
                | ObjectKind::PoseEntry
                | ObjectKind::PoseLink
        ) || receipt
            .writes
            .root_changed(zipzi_core::state::RootDomain::Model3Settings)
            || receipt
                .writes
                .root_changed(zipzi_core::state::RootDomain::EditorState)
        {
            if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
                self.pristine_blank = None;
            }
            self.consume_authoring_receipt(&receipt, Some(&before));
            return Ok(());
        }
        self.session.acknowledge_receipts();
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.pristine_blank = None;
            let presentation_only = patch.mesh_presentation_only(object.kind);
            use crate::property::mesh;
            self.invalidate_projection(!preserves_structure);
            if object.kind == ObjectKind::Mesh && patch.changes.contains_key(&mesh::NAME.key) {
                if let Some(topology) = self.canvas_topology.get_mut().unwrap().as_mut() {
                    let name = self
                        .session
                        .document()
                        .mesh(&object.id)
                        .unwrap()
                        .name
                        .clone();
                    Arc::make_mut(topology).rename(object, &name);
                    self.canvas_topology_source.get_mut().unwrap().take();
                }
            }
            if presentation_only {
                let mut cache = self.object_index.lock().unwrap();
                if let Some((revision, index)) = cache.as_mut() {
                    if *revision == previous_revision && {
                        #[cfg(feature = "bench-instrumentation")]
                        let _benchmark_cow =
                            zipzi_core::benchmark::span(if Arc::strong_count(index) > 1 {
                                "editor.object_index_cow_clone"
                            } else {
                                "editor.object_index_unique"
                            });
                        Arc::make_mut(index)
                    }
                    .refresh_mesh_presentation(&self.session.document(), object)
                    {
                        *revision = self.projection_revision;
                    }
                }
            }
            if preserves_structure && !presentation_only {
                self.refresh_property_index(previous_revision, object, patch.affects_draw_groups());
            }
            if object.kind == ObjectKind::Parameter {
                self.reconcile_parameter_preview()?;
            }
            let index = self.object_index();
            self.context.reconcile(&index);
        }
        Ok(())
    }

    pub(super) fn advance_object_index_revision(&self, previous_revision: u64) {
        let mut cache = self.object_index.lock().unwrap();
        if let Some((revision, _)) = cache.as_mut() {
            if *revision == previous_revision {
                *revision = self.projection_revision;
            }
        }
    }

    pub(super) fn refresh_property_index(
        &self,
        previous_revision: u64,
        object: &ObjectRef,
        draw_groups_changed: bool,
    ) {
        let mut cache = self.object_index.lock().unwrap();
        if let Some((revision, index)) = cache.as_mut() {
            if *revision == previous_revision && {
                #[cfg(feature = "bench-instrumentation")]
                let _benchmark_cow = zipzi_core::benchmark::span(if Arc::strong_count(index) > 1 {
                    "editor.object_index_cow_clone"
                } else {
                    "editor.object_index_unique"
                });
                Arc::make_mut(index).refresh_property_preview(
                    &self.model(),
                    object,
                    draw_groups_changed,
                )
            } {
                *revision = self.projection_revision;
            }
        }
    }

    pub(crate) fn property_edit_serial(&self) -> Option<u64> {
        self.pending.as_ref().and_then(|p| match p.kind {
            Gesture::Properties(serial) => Some(serial),
            _ => None,
        })
    }

    pub(crate) fn property_edit_matches(&self, serial: u64, object: &ObjectRef) -> bool {
        self.property_edit_serial() == Some(serial)
            && self.pending.as_ref().is_some_and(|pending| {
                let PendingOriginal::Properties(target, _, scope) = &pending.original else {
                    return false;
                };
                target == object
                    && match scope {
                        PropertyScope::Object => true,
                        // A resource inspector also versions its Clip/Expression fields,
                        // whose default standalone scope is Object.
                        PropertyScope::Resource { revision } => {
                            *revision == self.model_generation()
                        }
                        _ => *scope == self.property_scope(object),
                    }
            })
    }

    pub(crate) fn validate_property_preview(
        &self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<()> {
        ensure!(
            patch.preview_key().is_some(),
            "Preview edits one property or the Warp grid group"
        );
        ensure!(
            patch.preview_write().is_some()
                && patch
                    .changes
                    .keys()
                    .all(|key| key.object_kind() == object.kind),
            "This property does not support preview"
        );
        self.validate_object_properties(object, patch)
    }

    pub(crate) fn begin_property_edit(
        &mut self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<u64> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.begin_property_candidate");
        self.validate_property_preview(object, patch)?;
        self.finish_edit()?;
        let original = Self::property_values_in(&self.session.document(), object, &patch.scope)?;
        self.next_property_edit += 1;
        let serial = self.next_property_edit;
        self.pending = Some(PendingEdit {
            kind: Gesture::Properties(serial),
            original: PendingOriginal::Properties(object.clone(), original, patch.scope.clone()),
            edit: self
                .session
                .begin_draft("Edit object property", None)?
                .interactive()?,
            preview: PreviewState::default(),
            changed: OnceLock::new(),
            topology_changed: !patch.preserves_structure(),
            draw_groups_changed: patch.affects_draw_groups(),
            property_write: patch.preview_write(),
        });
        Ok(serial)
    }

    pub(crate) fn update_property_edit(
        &mut self,
        object: &ObjectRef,
        serial: u64,
        patch: &PropertyPatch,
    ) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.update_property_candidate");
        ensure!(
            self.property_edit_matches(serial, object),
            "Property edit ended"
        );
        use crate::property::PropertyWrite;
        let write = self
            .pending
            .as_ref()
            .and_then(|p| p.property_write)
            .ok_or_else(|| anyhow!("Missing property preview strategy"))?;
        ensure!(
            patch.changes.is_empty() || patch.preview_write() == Some(write),
            "Property preview strategy changed"
        );
        let payload = if patch.changes.is_empty() {
            self.validate_property_baseline(object, patch)?;
            PropertyPayload::Unchanged
        } else {
            self.checked_payload(object, patch)?
        };
        let previous_revision = self.projection_revision;
        let pending = self.pending.as_mut().unwrap();
        match (write, payload) {
            // Returning to the baseline restores the captured snapshot, including
            // absent keyforms and neutral sentinels. No field write is needed.
            (_, PropertyPayload::Unchanged) => {
                pending.edit.preview_properties_from_baseline(
                    |_| Ok(()),
                    &mut pending.preview,
                    self.session.preview_values().clone(),
                )?;
            }
            (
                PropertyWrite::ExpressionEntry,
                PropertyPayload::Expression(zipzi_core::document::ExpressionEdit::PatchEntry {
                    id,
                    fields,
                    ..
                }),
            ) => {
                let expected = zipzi_contract::document::ExpressionEntryFields::from(
                    pending
                        .edit
                        .candidate_document()
                        .expression_entry(&id)
                        .unwrap()
                        .1,
                );
                pending.edit.preview(|commands| {
                    commands.edit_expression(zipzi_contract::document::ExpressionEdit::PatchEntry {
                        id,
                        expected,
                        fields,
                    })
                })?;
            }
            (PropertyWrite::Physics, PropertyPayload::Physics(patch)) => {
                // Validate before modifying the candidate so a rejected input keeps the gesture.
                let status = pending
                    .edit
                    .candidate_document()
                    .validate_physics_patch(&patch);
                ensure!(status.is_ok(), "{}: {}", status.code, status.message);
                pending.edit.patch_physics(&patch)?;
            }
            (PropertyWrite::MotionRegistration, PropertyPayload::Motion(intent)) => {
                pending
                    .edit
                    .preview_from_baseline(|commands| commands.edit_motion(intent))?;
                // Older libraries may gain missing root registrations on their first edit.
                pending.topology_changed |= pending.edit.candidate_document().motion_roots().len()
                    != self.session.document().motion_roots().len();
            }
            (PropertyWrite::ScalarPatch, PropertyPayload::Object(payload)) => {
                let scalar = Self::scalar_patch(&self.session.document(), object, patch, &payload)?;
                pending.edit.preview_property(
                    &scalar,
                    &mut pending.preview,
                    self.session.preview_values().clone(),
                )?;
            }
            (
                PropertyWrite::FromBaseline | PropertyWrite::BoneKeyformPose,
                payload @ PropertyPayload::Object(_),
            ) => {
                pending.edit.preview_properties_from_baseline(
                    |commands| Self::apply_properties(commands, object, patch, payload, None),
                    &mut pending.preview,
                    self.session.preview_values().clone(),
                )?;
            }
            _ => bail!("Property payload does not match its declared preview strategy"),
        }
        pending.changed.take();
        pending.draw_groups_changed |= patch.affects_draw_groups();
        pending.topology_changed |= !patch.preserves_structure();
        let structure_changed = pending.topology_changed;
        let keyform_order_changed = pending.draw_groups_changed;
        let bone_keyform = pending.edits_bone_keyform_values();
        if write == PropertyWrite::ExpressionEntry {
            let owner = self
                .session
                .document()
                .expression_entry(&object.id)
                .unwrap()
                .0
                .id
                .clone();
            self.invalidate_expression_projection();
            self.refresh_expression_index(previous_revision, &[owner]);
            return Ok(());
        }
        self.invalidate_projection(structure_changed);
        if bone_keyform {
            self.advance_object_index_revision(previous_revision);
        } else if !structure_changed {
            self.refresh_property_index(previous_revision, object, keyform_order_changed);
        }
        Ok(())
    }
}

fn replace(edit: &mut Commands<'_>, kind: ObjectKind, payload: serde_json::Value) -> Result<()> {
    macro_rules! replace {
        ($method:ident) => {
            edit.$method(serde_json::from_value(payload)?)?
        };
    }
    match kind {
        ObjectKind::Document => {
            let expected = zipzi_contract::document::DocumentValue::ExportSettings(
                edit.read_document()?.setup().export,
            );
            edit.edit_document(zipzi_contract::document::DocumentAuthoringEdit::Patch {
                expected,
                value: zipzi_contract::document::DocumentValue::ExportSettings(
                    serde_json::from_value(payload["export_settings"].clone())?,
                ),
            })?;
        }
        ObjectKind::Part => replace!(replace_part),
        ObjectKind::RigConstraint => edit.edit_rig(zipzi_sdk::RigEdit::PutConstraint {
            constraint: serde_json::from_value(payload)?,
        })?,
        ObjectKind::Parameter => replace!(replace_parameter),
        ObjectKind::Mesh => replace!(replace_mesh),
        ObjectKind::Deformer => replace!(replace_transform),
        ObjectKind::Glue => replace!(replace_glue),
        ObjectKind::Offscreen => replace!(replace_offscreen),
        ObjectKind::Texture => replace!(replace_asset),
        ObjectKind::Expression => replace!(replace_expression),
        _ => bail!("This property is read only"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewParameter, PropertyValue};
    use std::sync::atomic::Ordering;
    use zipzi_core::BindingAxisEditing;
    use zipzi_core::document::PhysicsAssetEditing;

    #[test]
    fn motion_fields_reuse_the_object_index_through_history() -> Result<()> {
        use zipzi_core::document::{
            MotionContainer, MotionEdit, MotionKey, MotionTrack, MotionTrackTarget,
        };

        let mut doc = Document::new_blank()?;
        let motion = ObjectRef::new(ObjectKind::Motion, Uuid::new_v4().to_string());
        let registration =
            ObjectRef::new(ObjectKind::MotionRegistration, Uuid::new_v4().to_string());
        let track = ObjectRef::new(ObjectKind::MotionTrack, Uuid::new_v4().to_string());
        doc.session.edit("Motion fixture", None, |edit| {
            edit.edit_motion(MotionEdit::Create {
                id: motion.id.clone(),
                name: "Original".into(),
                registration_id: registration.id.clone(),
                destination: MotionContainer::Root,
            })?;
            let mut clip = edit.read_document()?.motion(&motion.id).unwrap().clone();
            clip.tracks.push(MotionTrack {
                id: track.id.clone(),
                target: MotionTrackTarget::Model {
                    runtime_id: "Opacity".into(),
                },
                initial: MotionKey {
                    id: Uuid::new_v4().to_string(),
                    time: 0.,
                    value: 1.,
                },
                segments: Arc::default(),
                fade_in: None,
                fade_out: None,
                extensions: Default::default(),
            });
            edit.replace_motion(clip)
        })?;
        doc.invalidate_projection(false);
        let baseline = doc.object_index();
        let builds = doc.object_index_builds.load(Ordering::Relaxed);
        doc.set_object_property(&motion, "fade_in", serde_json::json!(0.5))?;
        let after_fade = doc.object_index();
        assert_eq!(after_fade.get(&motion).unwrap().properties["fade_in"], 0.5);
        assert!(std::ptr::eq(
            baseline.get(&registration).unwrap(),
            after_fade.get(&registration).unwrap()
        ));
        doc.set_object_property(&motion, "name", serde_json::json!("Renamed"))?;
        assert_eq!(doc.object_index().name(&motion), "Renamed");
        assert_eq!(doc.object_index().name(&registration), "Renamed");
        assert_eq!(baseline.name(&motion), "Original");
        assert_eq!(baseline.name(&registration), "Original");
        doc.undo()?;
        assert_eq!(doc.object_index().name(&registration), "Original");
        doc.undo()?;
        assert_eq!(
            doc.object_index().get(&motion).unwrap().properties,
            baseline.get(&motion).unwrap().properties
        );
        doc.redo()?;
        doc.redo()?;
        let redone = doc.object_index();
        assert_eq!(redone.name(&registration), "Renamed");
        assert_eq!(redone.get(&motion).unwrap().properties["fade_in"], 0.5);
        assert!(std::ptr::eq(
            baseline.get(&track).unwrap(),
            redone.get(&track).unwrap()
        ));

        let key = ObjectRef::new(
            ObjectKind::MotionKey,
            &doc.motion_definition(&motion.id).unwrap().tracks[0]
                .initial
                .id,
        );
        let mut draft = doc.session.begin_draft("Timeline key value", None)?;
        draft.apply(|edit| {
            let mut clip = edit.read_document()?.motion(&motion.id).unwrap().clone();
            clip.tracks[0].initial.value = 0.5;
            Ok(edit.replace_motion(clip)?)
        })?;
        doc.commit_timeline_draft(&mut draft)?;
        let updated = doc.object_index();
        assert_eq!(
            updated.get(&track).unwrap().properties["initial"]["value"],
            0.5
        );
        assert_eq!(updated.get(&key).unwrap().properties["value"], 0.5);
        assert_eq!(baseline.get(&key).unwrap().properties["value"], 1.);
        doc.undo()?;
        assert_eq!(
            doc.object_index().get(&key).unwrap().properties["value"],
            1.
        );
        doc.redo()?;
        assert_eq!(
            doc.object_index().get(&key).unwrap().properties["value"],
            0.5
        );
        assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);

        let mut draft = doc.session.begin_draft("Timeline track target", None)?;
        draft.apply(|edit| {
            let mut clip = edit.read_document()?.motion(&motion.id).unwrap().clone();
            clip.tracks[0].target = MotionTrackTarget::Unspecified;
            Ok(edit.replace_motion(clip)?)
        })?;
        doc.commit_timeline_draft(&mut draft)?;
        assert!(doc.object_index().outgoing(&track).any(|relation| {
            relation.kind == crate::RelationKind::MotionWrites
                && relation.target.kind == ObjectKind::Unresolved
        }));
        assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds + 1);
        Ok(())
    }

    #[test]
    fn registration_fades_refresh_the_group_and_registration_in_place() -> Result<()> {
        use zipzi_core::document::{MotionContainer, MotionEdit};

        let mut doc = Document::new_blank()?;
        let group = ObjectRef::new(ObjectKind::MotionGroup, Uuid::new_v4().to_string());
        let registration =
            ObjectRef::new(ObjectKind::MotionRegistration, Uuid::new_v4().to_string());
        doc.session.edit("Motion fixture", None, |edit| {
            edit.edit_motion(MotionEdit::CreateGroup {
                id: group.id.clone(),
                name: "Group".into(),
            })?;
            edit.edit_motion(MotionEdit::Create {
                id: Uuid::new_v4().to_string(),
                name: "Motion".into(),
                registration_id: registration.id.clone(),
                destination: MotionContainer::Group(group.id.clone()),
            })
        })?;
        doc.invalidate_projection(false);
        let baseline = doc.object_index();
        let builds = doc.object_index_builds.load(Ordering::Relaxed);
        let patch = |doc: &Document, value| -> Result<PropertyPatch> {
            Ok(PropertyPatch {
                scope: doc.property_scope(&registration),
                ..doc.object_property_patch(&registration, "fade_in", &serde_json::json!(value))?
            })
        };
        let serial = doc.begin_property_edit(&registration, &patch(&doc, 0.25)?)?;
        for value in [0.25, 0.5] {
            doc.update_property_edit(&registration, serial, &patch(&doc, value)?)?;
            assert_eq!(
                doc.object_index().get(&registration).unwrap().properties["fade_in"],
                value
            );
            assert_eq!(
                doc.motion_registration(&registration.id).unwrap().1.fade_in,
                Some(value)
            );
            assert_eq!(
                doc.object_index().get(&group).unwrap().properties["entries"][0]["fade_in"],
                value
            );
        }
        doc.finish_edit()?;
        let committed = doc.object_index();
        assert_eq!(
            committed.get(&registration).unwrap().properties["fade_in"],
            0.5
        );
        assert_eq!(
            committed.get(&group).unwrap().properties["entries"][0]["fade_in"],
            0.5
        );
        doc.undo()?;
        let restored = doc.object_index();
        for object in [&group, &registration] {
            assert_eq!(
                restored.get(object).unwrap().properties,
                baseline.get(object).unwrap().properties
            );
        }
        doc.redo()?;
        let redone = doc.object_index();
        assert_eq!(
            redone.get(&group).unwrap().properties["entries"][0]["fade_in"],
            0.5
        );
        assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
        Ok(())
    }

    #[test]
    fn physics_field_candidates_reuse_indexes_and_keep_scalar_preview_snapshots_independent()
    -> Result<()> {
        use crate::property::physics as schema;
        let mut doc = Document::new_blank()?;
        let asset_id = uuid::Uuid::new_v4().to_string();
        let mut asset = zipzi_core::document::PhysicsAsset::empty(asset_id.clone());
        let group_id = uuid::Uuid::new_v4().to_string();
        let other_id = uuid::Uuid::new_v4().to_string();
        for (id, name) in [(&group_id, "Rig"), (&other_id, "Other")] {
            let group = zipzi_core::document::PhysicsAsset::default_group(id.clone(), name.into());
            asset.data.settings.push(Arc::new(group));
            asset
                .data
                .meta
                .dictionary
                .push(zipzi_core::physics::PhysicsDictionaryEntry {
                    id: id.clone(),
                    name: name.into(),
                    extensions: Default::default(),
                });
        }
        asset.reconcile_counts();
        let node_id = asset.data.settings[0].vertices[1].id.clone();
        doc.session
            .edit("Fixture", None, |edit| edit.replace_physics(Some(asset)))?;
        doc.invalidate_projection(true);
        let object = ObjectRef::new(ObjectKind::PhysicsGroup, &group_id);
        let initial = doc.property_values(&object)?;
        let key = schema::MOBILITY.key.for_entity(&node_id);
        let patch = |value| PropertyPatch {
            scope: PropertyScope::Object,
            expected: [(key, initial[&key].clone())].into(),
            changes: [(key, PropertyValue::Float(value))].into(),
        };
        let serial = doc.begin_property_edit(&object, &patch(0.2))?;
        let snapshot = doc.object_index();
        let old = snapshot.get(&object).unwrap().properties.clone();
        let builds = doc.object_index_builds.load(Ordering::Relaxed);
        let topology = doc.canvas_topology();
        for value in [0.2, 0.4, 0.7] {
            doc.update_property_edit(&object, serial, &patch(value))?;
            let index = doc.object_index();
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
            assert_eq!(snapshot.get(&object).unwrap().properties, old);
            for info in snapshot
                .objects
                .iter()
                .filter(|info| info.reference != object && info.reference.id != node_id)
            {
                assert!(std::ptr::eq(info, index.get(&info.reference).unwrap()));
            }
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            assert_eq!(
                index.get(&object).unwrap().properties,
                rebuilt.get(&object).unwrap().properties
            );
            assert_eq!(doc.property_values(&object)?[&key], initial[&key]);
        }
        doc.cancel_edit();
        assert_eq!(doc.property_values(&object)?, initial);
        assert_eq!(doc.object_index().get(&object).unwrap().properties, old);
        assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
        for finish in [false, true] {
            let patch = doc.object_property_patch(&object, "fps", &serde_json::json!(60.))?;
            let serial = doc.begin_property_edit(&object, &patch)?;
            doc.update_property_edit(&object, serial, &patch)?;
            let other = ObjectRef::new(ObjectKind::PhysicsGroup, &other_id);
            assert_eq!(
                doc.object_index().get(&other).unwrap().properties["fps"],
                60.
            );
            if finish {
                doc.finish_edit()?;
            } else {
                doc.cancel_edit();
            }
            let index = doc.object_index();
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            for target in [
                &object,
                &other,
                &ObjectRef::new(ObjectKind::Physics, &asset_id),
            ] {
                assert_eq!(
                    index.get(target).unwrap().properties,
                    rebuilt.get(target).unwrap().properties
                );
            }
            assert_eq!(snapshot.get(&object).unwrap().properties, old);
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
        }
        doc.set_object_properties(&object, &patch(0.3))?;
        let node = ObjectRef::new(ObjectKind::PhysicsNode, node_id);
        let changed = doc.object_index();
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        for target in [&object, &node] {
            assert_eq!(
                changed.get(target).unwrap().properties,
                rebuilt.get(target).unwrap().properties
            );
        }
        doc.undo()?;
        assert_eq!(
            doc.object_index().get(&node).unwrap().properties,
            snapshot.get(&node).unwrap().properties
        );
        doc.redo()?;
        assert_eq!(
            doc.object_index().get(&node).unwrap().properties,
            changed.get(&node).unwrap().properties
        );
        assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
        Ok(())
    }

    #[test]
    fn bound_mesh_opacity_text_and_preview_use_local_payload_publication() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let object = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::new_v4().to_string());
        let peer = uuid::Uuid::new_v4().to_string();
        let parameter = uuid::Uuid::new_v4().to_string();
        let binding = uuid::Uuid::new_v4().to_string();
        let peer_binding = uuid::Uuid::new_v4().to_string();
        doc.session.edit("Bound Mesh fixture", None, |edit| {
            crate::test_sdk::insert_fixture_parameter(
                edit,
                zipzi_core::Parameter {
                    id: parameter.clone(),
                    minimum: 0.,
                    maximum: 1.,
                    ..Default::default()
                },
            )?;
            for (mesh, binding) in [(&object.id, &binding), (&peer, &peer_binding)] {
                let positions = vec![
                    zipzi_core::Vec2::new(0., 0.),
                    zipzi_core::Vec2::new(1., 0.),
                    zipzi_core::Vec2::new(0., 1.),
                ];
                crate::test_sdk::insert_fixture_mesh(
                    edit,
                    zipzi_core::Mesh {
                        id: mesh.clone(),
                        name: "Bound Mesh".into(),
                        vertex_ids: vec![0, 1, 2],
                        base_positions: positions.clone(),
                        uvs: vec![zipzi_core::Vec2::new(0., 0.); 3],
                        triangles: vec![[0, 1, 2]],
                        ..Default::default()
                    },
                )?;
                edit.create_binding(zipzi_core::MeshBinding {
                    id: binding.clone(),
                    mesh_id: mesh.clone(),
                    axes: vec![zipzi_core::BindingAxis::new(
                        parameter.clone(),
                        vec![0., 1.],
                    )],
                    keyforms: [0., 1.]
                        .into_iter()
                        .map(|key| zipzi_core::MeshKeyform {
                            keys: vec![key],
                            positions: positions.clone(),
                            ..Default::default()
                        })
                        .collect(),
                })?;
            }
            Ok(())
        })?;
        doc.invalidate_projection(true);
        assert!(matches!(
            doc.property_scope(&object),
            PropertyScope::MeshKeyform { .. }
        ));
        let retained = doc.session.read_snapshot();
        for preview in [false, true] {
            let old = doc.object_index();
            let old_payload = old.get(&object).unwrap().properties.clone();
            let builds = doc.object_index_builds.load(Ordering::Relaxed);
            let history = doc.session.history_lengths().0;
            #[cfg(feature = "bench-instrumentation")]
            let capture = zipzi_core::benchmark::Capture::start();
            if preview {
                let initial = doc.object_property_patch(
                    &object,
                    "appearance.opacity",
                    &serde_json::json!(0.4),
                )?;
                let serial = doc.begin_property_edit(&object, &initial)?;
                for value in [0.25, 0.5, 0.4] {
                    let patch = doc.object_property_patch(
                        &object,
                        "appearance.opacity",
                        &serde_json::json!(value),
                    )?;
                    doc.update_property_edit(&object, serial, &patch)?;
                }
                doc.finish_edit()?;
            } else {
                doc.set_object_property(&object, "appearance.opacity", serde_json::json!(0.4))?;
            }
            #[cfg(feature = "bench-instrumentation")]
            {
                let work = capture.finish();
                assert_eq!(work["sdk.publication.local"].calls, 1);
                assert_eq!(work["sdk.binding_summary.record_reads"].calls, 2);
                assert_eq!(work["sdk.binding_summary.derived_meshes"].calls, 1);
                assert_eq!(work["core.validate_structure.full"].calls, 1);
                assert!(!work.contains_key("core.validate_structure.local"));
                for key in [
                    "sdk.publication.fallback",
                    "sdk.keys_in",
                    "core.authoring_identity_scan",
                    "sdk.summarize.fallback",
                ] {
                    assert!(!work.contains_key(key), "unexpected {key}: {work:?}");
                }
            }
            assert_eq!(doc.session.history_lengths().0, history + 1);
            assert_eq!(
                doc.session.document().binding(&binding).unwrap().keyforms[0]
                    .appearance
                    .opacity,
                0.4
            );
            assert_eq!(
                doc.session
                    .document()
                    .mesh(&object.id)
                    .unwrap()
                    .appearance
                    .opacity,
                1.
            );
            assert_eq!(
                doc.session.document().binding(&peer_binding),
                retained.document().binding(&peer_binding)
            );
            assert_eq!(
                retained.document().binding(&binding).unwrap().keyforms[0]
                    .appearance
                    .opacity,
                1.
            );
            assert_eq!(old.get(&object).unwrap().properties, old_payload);
            let index = doc.object_index();
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            assert_eq!(
                index.get(&object).unwrap().properties,
                rebuilt.get(&object).unwrap().properties
            );
            assert_eq!(
                format!("{:?}", index.bindings),
                format!("{:?}", rebuilt.bindings)
            );
            assert_eq!(
                format!("{:?}", index.relations),
                format!("{:?}", rebuilt.relations)
            );
            doc.undo()?;
            assert_eq!(
                doc.session.document().binding(&binding).unwrap().keyforms[0]
                    .appearance
                    .opacity,
                1.
            );
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            let binding_row = ObjectRef::new(ObjectKind::MeshBinding, &binding);
            assert!(std::ptr::eq(
                old.get(&binding_row).unwrap(),
                doc.object_index().get(&binding_row).unwrap(),
            ));
        }
        Ok(())
    }

    #[test]
    fn mesh_presentation_commits_preserve_index_snapshots_and_relations() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("texture.png");
        std::fs::write(&path, include_bytes!("../../tests/fixtures/accent.png"))?;
        let asset = uuid::Uuid::new_v4().to_string();
        let object = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::new_v4().to_string());
        doc.session.edit("Mesh fixture", None, |edit| {
            crate::test_sdk::insert_image(
                edit,
                crate::test_sdk::image_fixture(&asset, "Texture", &path)?,
            )?;
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: object.id.clone(),
                    name: "Original".into(),
                    texture_asset_id: asset.into(),
                    vertex_ids: vec![0, 1, 2],
                    base_positions: vec![
                        zipzi_core::Vec2::new(0., 0.),
                        zipzi_core::Vec2::new(1., 0.),
                        zipzi_core::Vec2::new(0., 1.),
                    ],
                    uvs: vec![zipzi_core::Vec2::new(0., 0.); 3],
                    triangles: vec![[0, 1, 2]],
                    ..Default::default()
                },
            )
        })?;
        doc.invalidate_projection(true);
        for (field, value) in [
            ("name", serde_json::json!("Renamed")),
            ("enabled", serde_json::json!(false)),
            ("appearance.opacity", serde_json::json!(0.5)),
        ] {
            let old = doc.object_index();
            let old_payload = old.get(&object).unwrap().properties.clone();
            let builds = doc.object_index_builds.load(Ordering::Relaxed);
            let topology = doc.canvas_topology();
            #[cfg(feature = "bench-instrumentation")]
            let capture = zipzi_core::benchmark::Capture::start();
            doc.set_object_property(&object, field, value)?;
            #[cfg(feature = "bench-instrumentation")]
            {
                let stages = capture.finish();
                assert_eq!(stages["core.validate_structure.local"].calls, 1);
                assert_eq!(stages["core.validate_structure.local.mesh_checks"].calls, 1);
                assert!(
                    !stages.contains_key("core.validate_structure.full"),
                    "{field}: {stages:?}"
                );
                assert!(
                    !stages.contains_key("sdk.keys_in"),
                    "Label patch enumerated identities: {stages:?}"
                );
            }
            let index = doc.object_index();
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            assert_eq!(old.get(&object).unwrap().properties, old_payload);
            // Only the edited record detaches; large descriptor payloads,
            // relation records, bindings and lookup paths stay shared.
            for info in old.objects.iter().filter(|info| info.reference != object) {
                assert!(std::ptr::eq(info, index.get(&info.reference).unwrap()));
            }
            assert_eq!(old.bindings.as_ptr(), index.bindings.as_ptr());
            for (before, after) in old.relations.iter().zip(&index.relations) {
                assert!(std::ptr::eq(before, after));
            }
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            let actual = index.get(&object).unwrap();
            let expected = rebuilt.get(&object).unwrap();
            assert_eq!(actual.name, expected.name);
            assert_eq!(actual.enabled, expected.enabled);
            assert_eq!(actual.properties, expected.properties);
            assert_eq!(index.draw_groups, rebuilt.draw_groups);
            assert_eq!(
                format!("{:?}", index.relations),
                format!("{:?}", rebuilt.relations)
            );
            assert_eq!(
                Arc::ptr_eq(&topology, &doc.canvas_topology()),
                field != "name"
            );
            let committed = actual.properties.clone();
            doc.undo()?;
            assert_eq!(
                doc.object_index().get(&object).unwrap().properties,
                old_payload
            );
            doc.redo()?;
            assert_eq!(
                doc.object_index().get(&object).unwrap().properties,
                committed
            );
        }
        // A mixed presentation/order submission takes the generic refresh path.
        let old_index = doc.object_index();
        let old_topology = doc.canvas_topology();
        let old = old_index.get(&object).unwrap();
        let old_payload = old.properties.clone();
        let patch = PropertyPatch {
            scope: PropertyScope::Object,
            expected: doc.property_values(&object)?,
            changes: [
                (
                    crate::property::mesh::NAME.key,
                    crate::PropertyValue::Text("Mixed update".into()),
                ),
                (
                    crate::property::mesh::ENABLED.key,
                    crate::PropertyValue::Bool(true),
                ),
                (
                    crate::property::mesh::DRAW_ORDER.key,
                    crate::PropertyValue::OptionalFloat(Some(42.)),
                ),
            ]
            .into(),
        };
        doc.set_object_properties(&object, &patch)?;
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        let index = doc.object_index();
        let actual = index.get(&object).unwrap();
        let expected = rebuilt.get(&object).unwrap();
        assert_eq!(actual.name, expected.name);
        assert_eq!(actual.enabled, expected.enabled);
        assert_eq!(actual.properties, expected.properties);
        assert_eq!(index.draw_groups, rebuilt.draw_groups);
        assert_eq!(doc.canvas_topology().index.name(&object), "Mixed update");
        assert_eq!(old_index.get(&object).unwrap().properties, old_payload);
        assert_eq!(old_topology.index.name(&object), old.name);
        doc.undo()?;
        assert_eq!(
            doc.object_index().get(&object).unwrap().properties,
            old_payload
        );
        doc.redo()?;
        assert_eq!(
            doc.object_index().get(&object).unwrap().properties,
            expected.properties
        );
        assert_eq!(doc.canvas_topology().index.name(&object), "Mixed update");
        Ok(())
    }

    #[test]
    fn offscreen_opacity_moves_reuse_the_gesture_draft_and_reject_invalid_values() -> Result<()> {
        use crate::property::part::{OFFSCREEN, OPACITY};
        let mut doc = Document::new_blank()?;
        let part = ObjectRef::new(ObjectKind::Part, uuid::Uuid::new_v4().to_string());
        doc.session.edit("Part fixture", None, |edit| {
            crate::test_sdk::insert_fixture_part(
                edit,
                zipzi_core::Part {
                    id: part.id.clone(),
                    ..Default::default()
                },
            )
        })?;
        doc.invalidate_projection(true);
        doc.set_object_property(&part, OFFSCREEN.path, serde_json::json!(true))?;
        let history = doc.history_lengths();
        let mut patch = doc.object_property_patch(&part, OPACITY.path, &serde_json::json!(0.8))?;
        let serial = doc.begin_property_edit(&part, &patch)?;
        let source = |doc: &Document| {
            let zipzi_sdk::QuerySource::Draft(source) = doc.animation_source().snapshot.source
            else {
                panic!("expected the inspector draft")
            };
            source
        };
        let mut previous = source(&doc);
        let _ = doc.object_index();
        let builds = doc.object_index_builds.load(Ordering::Relaxed);
        let topology = doc.canvas_topology();
        for value in [0.8, 0.4, 1.0, 0.6] {
            patch
                .changes
                .insert(OPACITY.key, crate::PropertyValue::Float(value));
            doc.update_property_edit(&part, serial, &patch)?;
            assert_eq!(
                doc.model().offscreen_for_part(&part.id).unwrap().keyforms[0].opacity,
                value
            );
            let offscreen = ObjectRef::new(
                ObjectKind::Offscreen,
                &doc.model().offscreen_for_part(&part.id).unwrap().id,
            );
            let index = doc.object_index();
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            assert_eq!(
                index.get(&offscreen).unwrap().properties,
                rebuilt.get(&offscreen).unwrap().properties
            );
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
            assert_eq!(source(&doc), previous.next_sequence().unwrap());
            previous = source(&doc);
        }
        patch
            .changes
            .insert(OPACITY.key, crate::PropertyValue::Float(-1.));
        assert!(doc.update_property_edit(&part, serial, &patch).is_err());
        assert_eq!(source(&doc), previous);
        assert_eq!(
            doc.model().offscreen_for_part(&part.id).unwrap().keyforms[0].opacity,
            0.6
        );
        patch.changes.clear();
        doc.update_property_edit(&part, serial, &patch)?;
        assert_eq!(
            doc.model().offscreen_for_part(&part.id),
            doc.session.document().offscreen_for_part(&part.id)
        );
        assert_eq!(source(&doc), previous.next_sequence().unwrap());
        doc.cancel_edit();
        assert_eq!(doc.history_lengths(), history);
        assert_eq!(
            doc.property_values(&part)?[&OPACITY.key],
            crate::PropertyValue::Float(1.)
        );
        Ok(())
    }

    #[test]
    fn numeric_candidates_refresh_payloads_without_rebuilding_indexes() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let parameter = ObjectRef::new(
            ObjectKind::Parameter,
            doc.create_parameter(NewParameter::default())?,
        );
        let part = ObjectRef::new(ObjectKind::Part, uuid::Uuid::new_v4().to_string());
        doc.session.edit("Part fixture", None, |edit| {
            crate::test_sdk::insert_fixture_part(
                edit,
                zipzi_core::Part {
                    id: part.id.clone(),
                    name: "Part".into(),
                    ..Default::default()
                },
            )
        })?;
        doc.invalidate_projection(true);
        for (object, spec) in [
            (parameter, crate::property::parameter::DEFAULT_VALUE),
            (part, crate::property::part::DRAW_ORDER),
        ] {
            let field = spec.key;
            let baseline = doc.property_values(&object)?;
            let initial = doc.object_property_patch(&object, spec.path, &serde_json::json!(0.))?;
            let serial = doc.begin_property_edit(&object, &initial)?;
            let topology = doc.canvas_topology();
            // Keep an old snapshot alive too: copy-on-write must preserve it.
            let old = doc.object_index();
            let old_payload = old.get(&object).unwrap().properties.clone();
            let builds = doc.object_index_builds.load(Ordering::Relaxed);
            for sample in 1..=12 {
                let value = sample as f32 / 16.;
                let patch =
                    doc.object_property_patch(&object, spec.path, &serde_json::json!(value))?;
                doc.update_property_edit(&object, serial, &patch)?;
                let index = doc.object_index();
                assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
                assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
                assert_eq!(old.get(&object).unwrap().properties, old_payload);
                let rebuilt = crate::ObjectIndex::build(&doc.model());
                assert_eq!(
                    index.get(&object).unwrap().properties,
                    rebuilt.get(&object).unwrap().properties
                );
                assert_eq!(index.draw_groups, rebuilt.draw_groups);
                assert_eq!(
                    format!("{:?}", index.relations),
                    format!("{:?}", rebuilt.relations)
                );
                assert_eq!(doc.property_values(&object)?, baseline);
                if field == crate::property::parameter::DEFAULT_VALUE.key {
                    assert_eq!(
                        index.get(&object).unwrap().properties["default_value"],
                        serde_json::json!(value)
                    );
                }
            }
            doc.cancel_edit();
            assert_eq!(
                doc.object_index().get(&object).unwrap().properties,
                old_payload
            );
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
            let patch = doc.object_property_patch(&object, spec.path, &serde_json::json!(0.5))?;
            let serial = doc.begin_property_edit(&object, &patch)?;
            doc.update_property_edit(&object, serial, &patch)?;
            doc.finish_edit()?;
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            assert_eq!(
                doc.object_index().get(&object).unwrap().properties,
                rebuilt.get(&object).unwrap().properties
            );
            assert_eq!(doc.object_index().draw_groups, rebuilt.draw_groups);
            assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
            assert_eq!(
                doc.property_values(&object)?[&field],
                PropertyValue::Float(0.5)
            );
            doc.undo()?;
            assert_eq!(doc.property_values(&object)?, baseline);
            assert_eq!(
                doc.object_index().get(&object).unwrap().properties,
                old_payload
            );
            if object.kind == ObjectKind::Parameter {
                assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
                doc.redo()?;
                assert_eq!(
                    doc.property_values(&object)?[&field],
                    PropertyValue::Float(0.5)
                );
                assert_eq!(doc.object_index_builds.load(Ordering::Relaxed), builds);
            }
        }
        Ok(())
    }
}
