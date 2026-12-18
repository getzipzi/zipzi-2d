use super::*;
use crate::model_validation::organization::{Delta, OrganizationChanges};

#[derive(Debug, Clone)]
pub struct OrganizationOutcome {
    pub affected: Vec<String>,
    pub copied_ids: BTreeMap<String, String>,
    pub effects: OrganizationEffects,
}
impl DocumentState {
    pub(super) fn organization_index(
        &self,
    ) -> &crate::model_validation::organization::OrganizationIndex {
        self.read_cache
            .organization
            .get_or_init(|| self.content.model().shared_organization_index())
    }
    pub fn organization_collection(
        &self,
        collection: &OrganizationCollection,
    ) -> Result<Vec<String>, Status> {
        self.content.model().organization_collection(collection)
    }
    pub fn organization_subtree(&self, ids: &[String]) -> Result<Vec<String>, Status> {
        self.content.model().organization_subtree(ids)
    }
    pub fn ordered_parameter_ids(&self) -> Vec<String> {
        self.organization_index().parameter_ids().to_vec()
    }
    pub fn resolved_drawing_groups(&self) -> Vec<DrawOrderGroup> {
        self.content.model().resolved_drawing_groups()
    }
}
impl DocumentBuilder {
    pub fn edit_organization(
        &mut self,
        edit: OrganizationEdit,
    ) -> Result<OrganizationOutcome, Status> {
        self.write(|this| {
            let model = this.content.model();
            if let OrganizationEdit::Duplicate { ids, .. } = &edit {
                let selected = model.organization_subtree(ids)?;
                ConversionLimits::default().check_conversion(
                    selected.len(),
                    super::cost::scene_payload(&model, &selected.into_iter().collect()),
                )?;
            }
            let changes = model.plan_organization_edit(edit)?;
            let snapshot = if !changes.copied.is_empty() {
                Some(this.preview()?)
            } else {
                None
            };
            let result = this.install_organization(changes)?;
            if let Some(source) = snapshot {
                this.copy_property_calls(&source, &result.copied_ids)?;
            }
            Ok(result)
        })
    }
    fn install_organization(
        &mut self,
        changes: OrganizationChanges,
    ) -> Result<OrganizationOutcome, Status> {
        self.install_scene_delta(changes.delta)?;
        Ok(OrganizationOutcome {
            affected: changes.affected,
            copied_ids: changes.copied,
            effects: changes.effects,
        })
    }
    pub(super) fn install_scene_delta(&mut self, delta: Delta) -> Result<(), Status> {
        for transform in &delta.transforms {
            if self.transform(&transform.id).is_none() {
                self.scene_initializations.insert(transform.id.clone());
            }
        }
        let mut removed = delta.removed;
        let scene_count = removed.len();
        if !removed.is_empty() {
            let owners: std::collections::HashSet<_> = removed.iter().collect();
            let bindings: Vec<_> = self
                .content
                .model()
                .binding_identities()
                .iter()
                .filter(|v| owners.contains(&v.owner))
                .map(|v| v.id.clone())
                .collect();
            removed.extend(bindings);
            self.clear_owned_editor_objects(&removed);
        }
        if !removed.is_empty() || !delta.rotation_bone_copies.is_empty() {
            let mut editor = self.editor_state().clone();
            for id in &removed {
                editor.rotation_bone_lengths.remove(id);
                editor.rotation_bone_reference_scales.remove(id);
                editor.rotation_bone_angle_offsets.remove(id);
            }
            for (source, target) in &delta.rotation_bone_copies {
                for values in [
                    &mut editor.rotation_bone_lengths,
                    &mut editor.rotation_bone_reference_scales,
                    &mut editor.rotation_bone_angle_offsets,
                ] {
                    if let Some(value) = values.get(source).copied() {
                        values.insert(target.clone(), value);
                    }
                }
            }
            if &editor != self.editor_state() {
                self.set_editor_state(editor)?;
            }
        }
        if scene_count != 0 {
            let ids = &removed[..scene_count];
            // Parameters additionally own an index by runtime ID.
            for id in ids {
                if self.parameter(id).is_some() {
                    self.remove_parameter(id)?;
                }
            }
            macro_rules! remove {
                ($field:ident, $domain:ident) => {{
                    let ids = self.content.$field.remove_existing(ids);
                    self.track_removals(RecordDomain::$domain, ids);
                }};
            }
            remove!(parts, Part);
            remove!(meshes, Mesh);
            remove!(transforms, Transform);
            remove!(offscreens, Offscreen);
            remove!(bindings, Binding);
            remove!(scene_bindings, SceneBinding);
            remove!(blend_bindings, BlendBinding);
            remove!(glues, Glue);
        }
        for parameter in delta.parameters {
            if self.parameter(&parameter.id).is_some() {
                self.replace_parameter(parameter)?;
            } else {
                self.create_parameter(parameter)?;
            }
        }
        self.put_parts(delta.parts)?;
        self.put_meshes(delta.meshes)?;
        self.put_transforms(delta.transforms)?;
        self.put_offscreens(delta.offscreens)?;
        self.put_bindings(delta.bindings)?;
        self.put_scene_bindings(delta.scene_bindings)?;
        self.put_blend_bindings(delta.blends)?;
        self.put_glues(delta.glues)?;
        for (id, parent) in delta.parents {
            if let Some(part) = self.parts_mut(&id) {
                part.parent_id = parent;
            } else if let Some(mesh) = self.meshes_mut(&id) {
                mesh.part_id = parent;
            } else if let Some(transform) = self.transforms_mut(&id) {
                transform.part_id = (!parent.is_empty()).then(|| parent.into());
            } else if let Some(offscreen) = self.offscreens_mut(&id) {
                offscreen.part_id = parent;
            }
        }
        if let Some(v) = delta.groups {
            self.set_display_info(v)?;
        }
        if let Some(mut v) = delta.hierarchy {
            self.reconcile_scene_sibling_order(&mut v);
            // Scene deltas only author scene ranks. Record removals may also have cleared skeletal rows.
            v.skeleton.clone_from(&self.hierarchy_order().skeleton);
            self.set_hierarchy_order(v)?;
        }
        if let Some(v) = delta.drawing {
            self.set_draw_order_groups(Some(v))?;
        }
        if let Some(v) = delta.model3 {
            self.set_model3_settings(v)?;
        }
        Ok(())
    }
    pub fn replace_display_info(&mut self, info: DisplayInfo) -> Result<(), Status> {
        self.write(|this| {
            this.content
                .model()
                .validate_organization_metadata_unlocked(&info)?;
            this.content
                .model()
                .validate_reference_replacement_unlocked(this.model3_settings(), &info)?;
            let groups: std::collections::HashSet<_> = info
                .parameter_groups
                .iter()
                .flatten()
                .map(|g| &g.id)
                .collect();
            let removed: Vec<_> = this
                .display_info()
                .parameter_groups
                .iter()
                .flatten()
                .filter(|old| !groups.contains(&old.id))
                .map(|g| g.id.clone())
                .collect();
            this.clear_owned_editor_objects(&removed);
            this.update_references(|this| this.set_display_info(info))
        })
    }
}
