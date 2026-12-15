use super::*;
use crate::model_validation::{AssetIds, ImageAvailability, Model, ModelContent, RecordView};
use std::collections::HashSet;
impl Content {
    pub(super) fn model(&self) -> Model<'_> {
        Model::new(ModelContent {
            rig: self.rig(),
            bones: RecordView::Shared(self.bones.shared_map()),
            slots: RecordView::Shared(self.slots.shared_map()),
            slot_owner_ids: &self.slots.cache,
            source_canvas: self.setup.source_canvas,
            id: &self.id,
            image_availability: ImageAvailability::Shared(self.assets.shared_map()),
            assets: AssetIds(self.assets.order()),
            parameter_order: self.character_inputs.order_vec(),
            part_order: self.parts.order_vec(),
            transform_order: self.transforms.order_vec(),
            offscreen_order: self.offscreens.order_vec(),
            blend_binding_order: self.blend_bindings.order_vec(),
            hierarchy_order: &self.hierarchy_order,
            character_inputs: RecordView::Shared(self.character_inputs.shared_map()),
            parts: RecordView::Shared(self.parts.shared_map()),
            transforms: RecordView::Shared(self.transforms.shared_map()),
            meshes: RecordView::Shared(self.meshes.shared_map()),
            mesh_order: self.meshes.order_vec(),
            bindings: RecordView::Projected(self.bindings.shared_map(), FunctionRecord::view),
            binding_order: self.bindings.order_vec(),
            scene_bindings: RecordView::Projected(
                self.scene_bindings.shared_map(),
                FunctionRecord::view,
            ),
            scene_binding_order: self.scene_bindings.order_vec(),
            blend_key_tables: RecordView::Projected(
                self.blend_key_tables.shared_map(),
                FunctionRecord::view,
            ),
            blend_key_table_order: self.blend_key_tables.order_vec(),
            blend_constraints: RecordView::Projected(
                self.blend_constraints.shared_map(),
                FunctionRecord::view,
            ),
            blend_constraint_order: self.blend_constraints.order_vec(),
            blend_bindings: RecordView::Projected(
                self.blend_bindings.shared_map(),
                FunctionRecord::view,
            ),
            glues: RecordView::Projected(self.glues.shared_map(), FunctionRecord::view),
            glue_order: self.glues.order_vec(),
            offscreens: RecordView::Projected(self.offscreens.shared_map(), FunctionRecord::view),
            expression_order: self.expressions.order_vec(),
            draw_order_groups: self.draw_order_groups(),
            expressions: RecordView::Projected(self.expressions.shared_map(), FunctionRecord::view),
            motion_order: self.motions.order_vec(),
            motions: RecordView::Projected(self.motions.shared_map(), FunctionRecord::view),
            motion_child_ids: Some(&self.motions.cache),
            display_info: &self.display_info,
            editor_state: &self.editor_state,
            motion_groups: &self.motion_groups,
            motion_roots: &self.motion_roots,
            pose: &self.pose,
            physics: &self.physics,
            model3_settings: &self.model3_settings,
            package_attachments: &self.package_attachments,
        })
    }
    pub(super) fn validate(&self, base: &Content) -> Result<(), Status> {
        #[cfg(feature = "bench-instrumentation")]
        crate::benchmark::count("core.validate_document", 1);
        let model = self.model();
        model.validate_attachment_records()?;
        let mut ids = std::collections::HashSet::new();
        let mut admit = |id| {
            if !valid_uuid(id) {
                Err(Status::error("INVALID_ID", id))
            } else if !ids.insert(id) {
                Err(Status::error("DUPLICATE_ID", id))
            } else {
                Ok(())
            }
        };
        admit(self.id.as_str())?;
        if let Some(rig) = model.content.rig {
            for id in rig.entity_ids() {
                admit(id)?;
            }
        }
        for id in self.assets.order() {
            admit(id.as_str())?;
            validate_asset(self.assets.get(id).unwrap())?;
        }
        for (id, record) in self.character_inputs.shared_map() {
            admit(id.as_str())?;
            if id != record.id() {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.parts.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.transforms.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.meshes.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.bindings.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.scene_bindings.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.blend_key_tables.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.blend_constraints.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.blend_bindings.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.glues.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.offscreens.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.expressions.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }
        for (id, record) in self.motions.shared_map() {
            admit(id.as_str())?;
            if id != &record.id {
                return Err(Status::error("INVALID_ID", id));
            }
        }

        for identity in model.binding_identities() {
            admit(identity.id.as_str())?;
        }
        for identity in model.reference_identities() {
            admit(identity.id.as_str())?;
        }
        for group in self.display_info.parameter_groups.iter().flatten() {
            admit(group.id.as_str())?;
        }
        for group in self.motion_groups.iter() {
            admit(group.id.as_str())?;
        }
        for entry in model.motion_registrations() {
            admit(entry.id.as_str())?;
        }
        for expression in self.expressions.shared_map().values() {
            for entry in &expression.entries {
                admit(entry.id.as_str())?;
            }
        }
        for pose in self.pose.iter() {
            for id in pose.entity_ids() {
                admit(id)?;
            }
        }
        for physics in self.physics.iter() {
            for id in physics.entity_ids() {
                admit(id)?;
            }
        }
        for glue in self.glues.shared_map().values() {
            for pair in &glue.pairs {
                admit(pair.id.as_str())?;
            }
        }
        let mut paths = std::collections::HashSet::new();
        for attachment in self.package_attachments.iter() {
            admit(attachment.id.as_str())?;
            if !valid_attachment_path(&attachment.path) || !paths.insert(&attachment.path) {
                return Err(Status::error("INVALID_ATTACHMENT_PATH", &attachment.path));
            }
        }
        if self.motions.shares_values(&base.motions) {
            // The base admitted all motion children. Only collisions with other
            // domains can have changed since then.
            let children = model.motion_child_ids();
            if let Some(id) = ids.iter().find(|id| children.contains(**id)) {
                return Err(Status::error("DUPLICATE_ID", *id));
            }
        } else {
            for clip in self.motions.shared_map().values() {
                for id in clip.child_ids() {
                    admit(id)?;
                }
            }
        }
        for path in self.missing_attachments.iter() {
            if !valid_attachment_path(path) {
                return Err(Status::error("INVALID_ATTACHMENT_PATH", path));
            }
        }
        let reserved_parts: HashSet<_> = self
            .display_info
            .parts
            .iter()
            .flatten()
            .filter_map(|entry| match entry {
                CdiPartEntry::Unresolved { runtime_id, .. } => Some(runtime_id.as_str()),
                CdiPartEntry::Resolved { .. } => None,
            })
            .collect();
        let mut part_ids = HashSet::with_capacity(self.parts.order().len());
        for value in self.parts.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_part_record(value))?;
            if !part_ids.insert(value.runtime_id.as_str()) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", &value.id));
            }
            if reserved_parts.contains(value.runtime_id.as_str()) {
                return Err(Status::error(
                    "DUPLICATE_RUNTIME_ID",
                    format!("{}.runtime_id collides with unresolved CDI part", value.id),
                ));
            }
        }
        let mut transform_ids = HashSet::with_capacity(self.transforms.order().len());
        for value in self.transforms.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_transform_record(value))?;
            if !transform_ids.insert(value.runtime_id.as_str()) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", &value.id));
            }
        }
        let mut mesh_ids = HashSet::with_capacity(self.meshes.order().len());
        for (id, value) in self.meshes.shared_map() {
            // Geometry depends only on the immutable mesh record. References
            // and properties still need validation against the candidate.
            let geometry_validated = base
                .meshes
                .shared_map()
                .get(id)
                .is_some_and(|previous| Arc::ptr_eq(previous, value));
            checked(model.validate_mesh_record(value, geometry_validated))?;
            if !mesh_ids.insert(value.runtime_id.as_str()) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", id));
            }
        }
        let reserved_parameters: HashSet<_> = self
            .display_info
            .parameters
            .iter()
            .flatten()
            .filter_map(|entry| match entry {
                CdiParameterEntry::Unresolved { runtime_id, .. } => Some(runtime_id.as_str()),
                CdiParameterEntry::Resolved { .. } => None,
            })
            .collect();
        let mut parameter_ids = HashSet::with_capacity(self.character_inputs.order().len());
        for input in self.character_inputs.shared_map().values() {
            checked(Model::validate_control(
                input.id(),
                input.runtime_id(),
                input.domain(),
            ))?;
            #[cfg(feature = "bench-instrumentation")]
            crate::benchmark::count("core.validate_runtime_id.parameter_visits", 1);
            if !parameter_ids.insert(input.runtime_id()) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", input.id()));
            }
            if reserved_parameters.contains(input.runtime_id()) {
                return Err(Status::error(
                    "DUPLICATE_RUNTIME_ID",
                    "runtime_id collides with unresolved CDI parameter",
                ));
            }
        }
        for value in self.bindings.shared_map().values().map(Arc::as_ref) {
            // Admitted keyform payloads are immutable. Revalidate them only if
            // their collection or a validation dependency changed; cloning all
            // keyforms on unrelated edits creates substantial allocation churn.
            let reusable = self.bindings.shares_values(&base.bindings)
                && self.binding_domains_unchanged(base, &value.axes)
                && self
                    .meshes
                    .get(&value.mesh_id)
                    .zip(base.meshes.get(&value.mesh_id))
                    .is_some_and(|(new, old)| new.vertex_ids.len() == old.vertex_ids.len());
            if !reusable {
                checked(model.validate_admitted_binding(value))?;
            }
        }
        for value in self.scene_bindings.shared_map().values().map(Arc::as_ref) {
            let reusable = self.scene_bindings.shares_values(&base.scene_bindings)
                && self.offscreens.shares_values(&base.offscreens)
                && self.binding_domains_unchanged(base, &value.axes)
                && self.scene_binding_target_unchanged(base, value.target_id());
            if !reusable {
                checked(model.validate_admitted_scene_binding(value))?;
            }
        }
        for value in self.blend_key_tables.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_blend_key_table(value))?;
        }
        for value in self
            .blend_constraints
            .shared_map()
            .values()
            .map(Arc::as_ref)
        {
            checked(model.validate_blend_constraint(value))?;
        }
        for value in self.blend_bindings.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_blend_binding(value))?;
        }
        for value in self.glues.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_admitted_glue(value))?;
        }
        for value in self.offscreens.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_offscreen(value))?;
        }
        for value in self.expressions.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_expression(value))?;
        }
        for value in self.motions.shared_map().values().map(Arc::as_ref) {
            checked(model.validate_admitted_motion(value))?;
        }
        let mut runtime = std::collections::HashSet::new();
        for value in self.glues.shared_map().values() {
            if value.runtime_id.is_empty() || !runtime.insert(&value.runtime_id) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", &value.id));
            }
        }
        let mut runtime = std::collections::HashSet::new();
        for value in self.offscreens.shared_map().values() {
            if value.runtime_id.is_empty() || !runtime.insert(&value.runtime_id) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", &value.id));
            }
        }

        for issues in [
            model.validate_display_info(),
            model.hierarchy_order_issues(&self.hierarchy_order),
            model.editor_state_issues(&self.editor_state),
        ] {
            if let Some(issue) = issues.into_iter().next() {
                return Err(issue.status);
            }
        }
        checked(model.validate_model3_settings(&self.model3_settings))?;
        checked(model.validate_motion_groups(&self.motion_groups))?;
        if let Some(pose) = self.pose.as_ref() {
            checked(model.validate_pose(pose))?;
        }
        if let Some(physics) = self.physics.as_ref() {
            checked(model.validate_physics(physics, false))?;
        }
        if let Some(groups) = self.draw_order_groups().as_ref() {
            crate::draw_order::validate_groups(&model, groups)?;
        }
        if let Some(rig) = model.content.rig {
            let meshes = self
                .meshes
                .order()
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect();
            crate::skeleton::PreparedRig::new(&model, rig, &meshes)?;
        } else {
            if let Some(mesh) = model
                .mesh_order()
                .iter()
                .filter_map(|id| model.get_mesh(id))
                .find(|mesh| mesh.skinning.is_some())
            {
                return Err(Status::error("MISSING_RIG", &mesh.id));
            }
            crate::skeleton::animation::validate_clips(&model, None)?;
        }
        Ok(())
    }

    fn binding_domains_unchanged(&self, base: &Content, axes: &[BindingAxis]) -> bool {
        axes.iter()
            .filter(|axis| !axis.parameter_id.is_empty())
            .all(|axis| {
                self.character_inputs
                    .get(&axis.parameter_id)
                    .zip(base.character_inputs.get(&axis.parameter_id))
                    .is_some_and(|(new, old)| new.same_binding_domain(old))
            })
    }

    fn scene_binding_target_unchanged(&self, base: &Content, id: &str) -> bool {
        match (self.transforms.get(id), base.transforms.get(id)) {
            (Some(new), Some(old)) => {
                new.kind() == old.kind()
                    && new.warp().map(|w| w.points.len()) == old.warp().map(|w| w.points.len())
                    && new.warp_authoring.as_ref().and_then(|w| w.bezier_grid)
                        == old.warp_authoring.as_ref().and_then(|w| w.bezier_grid)
            }
            (None, None) => self.parts.get(id).is_some() && base.parts.get(id).is_some(),
            _ => false,
        }
    }
}
fn checked(status: Status) -> Result<(), Status> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(status)
    }
}
impl DocumentBuilder {
    pub(super) fn normalize_touched(&mut self) -> Result<(), Status> {
        // Rotation display preferences are owned by that transform's type.
        // A replacement or removal must not leave them pointing at a Warp.
        let retired_rotations: Vec<_> = self
            .touched
            .get(&RecordDomain::Transform)
            .into_iter()
            .flatten()
            .filter(|id| {
                self.base
                    .transform(id)
                    .is_some_and(|t| t.rotation().is_some())
                    && !self.transform(id).is_some_and(|t| t.rotation().is_some())
            })
            .cloned()
            .collect();
        if !retired_rotations.is_empty() {
            let mut editor = self.editor_state().clone();
            for id in retired_rotations {
                editor.rotation_bone_lengths.remove(&id);
                editor.rotation_bone_reference_scales.remove(&id);
                editor.rotation_bone_angle_offsets.remove(&id);
            }
            if &editor != self.editor_state() {
                self.set_editor_state(editor)?;
            }
        }
        let retired_cursor_bindings = self
            .editor_state()
            .cursor_preview_bindings
            .as_ref()
            .is_some_and(|bindings| {
                self.touched_parameters
                    .iter()
                    .any(|id| bindings.contains_key(id) && self.parameter(id).is_none())
            });
        let retired_breath_targets = self
            .editor_state()
            .breath_preview_parameters
            .as_ref()
            .is_some_and(|parameters| {
                parameters
                    .iter()
                    .any(|id| self.touched_parameters.contains(id) && self.parameter(id).is_none())
            });
        if retired_cursor_bindings || retired_breath_targets {
            let mut editor = self.editor_state().clone();
            if let Some(bindings) = &mut editor.cursor_preview_bindings {
                bindings.retain(|id, _| self.parameter(id).is_some());
            }
            if let Some(parameters) = &mut editor.breath_preview_parameters {
                parameters.retain(|id| self.parameter(id).is_some());
            }
            self.set_editor_state(editor)?;
        }
        if let Some(ids) = self.touched.get(&RecordDomain::BlendKeyTable) {
            let mut normalized = Vec::new();
            {
                let model = self.content.model();
                for id in ids {
                    if let Some(old) = self.blend_key_table(id) {
                        let mut value = old.clone();
                        model.normalize_table(&mut value)?;
                        if &value != old {
                            normalized.push(value);
                        }
                    }
                }
            }
            for value in normalized {
                self.content
                    .blend_key_tables
                    .insert(value.id.clone(), value.into());
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::BlendConstraint) {
            let mut normalized = Vec::new();
            {
                let model = self.content.model();
                for id in ids {
                    if let Some(old) = self.blend_constraint(id) {
                        let mut value = old.clone();
                        model.normalize_constraint(&mut value)?;
                        if &value != old {
                            normalized.push(value);
                        }
                    }
                }
            }
            for value in normalized {
                self.content
                    .blend_constraints
                    .insert(value.id.clone(), value.into());
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::Binding) {
            let mut normalized = Vec::new();
            {
                let model = self.content.model();
                for id in ids {
                    if let Some(old) = self.binding(id) {
                        let mut value = old.clone();
                        checked(model.canonicalize_binding(&mut value))?;
                        if &value != old {
                            normalized.push(value);
                        }
                    }
                }
            }
            for value in normalized {
                self.content.bindings.insert(value.id.clone(), value.into());
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::SceneBinding) {
            let mut normalized = Vec::new();
            {
                let model = self.content.model();
                for id in ids {
                    if let Some(old) = self.scene_binding(id) {
                        let mut value = old.clone();
                        checked(model.canonicalize_scene_binding(&mut value))?;
                        if &value != old {
                            normalized.push(value);
                        }
                    }
                }
            }
            for value in normalized {
                self.content
                    .scene_bindings
                    .insert(value.id.clone(), value.into());
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::Glue) {
            let mut normalized = Vec::new();
            {
                let model = self.content.model();
                for id in ids {
                    if let Some(old) = self.glue(id) {
                        let mut value = old.clone();
                        if let Some(binding) = &mut value.binding {
                            model.normalize_owner_axes(&value.id, &mut binding.axes)?;
                        }
                        model.normalize_glue_forms(&mut value)?;
                        if &value != old {
                            normalized.push(value);
                        }
                    }
                }
            }
            for value in normalized {
                self.content.glues.insert(value.id.clone(), value.into());
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::BlendBinding) {
            let mut normalized = Vec::new();
            {
                let model = self.content.model();
                for id in ids {
                    if let Some(old) = self.blend_binding(id) {
                        let mut value = old.clone();
                        model.normalize_blend_forms(&mut value)?;
                        if &value != old {
                            normalized.push(value);
                        }
                    }
                }
            }
            for value in normalized {
                self.content
                    .blend_bindings
                    .insert(value.id.clone(), value.into());
            }
        }
        Ok(())
    }
}
