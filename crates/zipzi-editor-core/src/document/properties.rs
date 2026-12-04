//! Atomic property edits and owned inspector candidates.
#[cfg(test)]
#[path = "properties/deformer_tests.rs"]
mod deformer_tests;
#[cfg(test)]
#[path = "properties/part_tests.rs"]
mod part_tests;
mod preview;
mod read;
#[cfg(test)]
mod tests;
use super::*;
use crate::property::display_color;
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
    DisplayColor(Option<[u8; 3]>),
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
            .copied()
            .chain(display_color::spec(object.kind))
            .find(|s| s.path == field)
            .ok_or_else(|| anyhow!("This property is read only"))?;
        let current = self.property_values(object)?;
        ensure!(
            current.contains_key(&spec.key),
            "This property requires an element index"
        );
        let expected = crate::property_specs(object.kind)
            .iter()
            .copied()
            .chain(display_color::spec(object.kind))
            .filter(|s| s.same_group(&spec))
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
        let current = if let Some(spec) = display_color::spec(object.kind)
            && patch.expected.len() == 1
            && patch.expected.contains_key(&spec.key)
        {
            let model = self.session.document();
            let exists = if object.kind == ObjectKind::ParameterGroup {
                ensure!(
                    !model.editor_state().get(&object.id).locked,
                    "Parameter group is locked"
                );
                model.parameter_group(&object.id).is_some()
            } else {
                self.object_state_index().contains(object)
            };
            ensure!(exists, "Object no longer exists");
            let color = display_color::read(&model, object.kind, &object.id);
            [(spec.key, crate::PropertyValue::DisplayColor(color))].into()
        } else {
            self.property_values(object)?
        };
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
        if let Some(spec) = display_color::spec(object.kind)
            && let Some(crate::PropertyValue::DisplayColor(color)) = patch.changes.get(&spec.key)
        {
            ensure!(
                patch.changes.len() == 1,
                "Display color changes must be independent"
            );
            return Ok(PropertyPayload::DisplayColor(*color));
        }
        if object.kind == ObjectKind::RigConstraint {
            let model = self.session.document();
            let record = model
                .skeletal_constraint(&object.id)
                .ok_or_else(|| anyhow!("Constraint no longer exists"))?;
            return Ok(PropertyPayload::Object(crate::property::constraint::patch(
                record, patch,
            )?));
        }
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
        let mut payload = match payload {
            PropertyPayload::Unchanged => return Ok(()),
            PropertyPayload::DisplayColor(color) => {
                return display_color::apply(edit, object, color);
            }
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
        if let Some(crate::PropertyValue::Float(value)) =
            patch.changes.get(&crate::property::part::DRAW_ORDER.key)
            && let Some((binding, form)) = crate::property::part::order_keyform(
                &edit.read_document()?,
                &object.id,
                &patch.scope,
            )?
        {
            let mut form = form.clone();
            form.draw_order = *value;
            edit.set_scene_keyform(binding, zipzi_core::SceneKeyform::Part(form))?;
            if patch.changes.len() == 1 {
                return Ok(());
            }
            // Other Part fields in this patch are applied to the base record.
            payload["draw_order"] =
                serde_json::json!(edit.read_document()?.part(&object.id).unwrap().draw_order);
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
        if let Some(parent) = patch.changes.get(&crate::property::mesh::ATTACHED_TO.key) {
            self.validate_property_baseline(object, patch)?;
            ensure!(
                patch.changes.len() == 1,
                "Attachment changes must be independent"
            );
            let mut draft = self.session.begin_draft("Change mesh attachment", None)?;
            let context = self.preservation_context();
            draft.apply(|edit| {
                Ok(edit.set_mesh_attachment(&object.id, &parent.text(), context)?)
            })?;
            return Ok(Some(PreparedProperties::Draft(draft)));
        }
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
        if object.kind == ObjectKind::ParameterGroup
            && let PropertyPayload::Object(ref payload) = payload
        {
            self.validate_parameter_group(
                Some(&object.id),
                &self.parameter_group_from_payload(&object.id, payload)?,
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
