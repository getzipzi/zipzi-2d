//! Slot membership controls drawing. Space parenting remains a mesh edit.
use super::*;
use zipzi_core::document::{
    ConversionDomain, DeletionTolerance, ReparentContext, ReparentEdit, ReparentStrategy,
    SceneCollection, SceneEdit,
};
use zipzi_core::skeleton::{Placeholder, Skin, SkinEntry, Slot};

pub use zipzi_contract::authoring::{RigEdit, SkinMappingTarget};

impl Commands<'_> {
    fn move_drawing(&mut self, id: &str, anchor: &str, after: bool) -> Result<(), Status> {
        use zipzi_core::document::{SceneField, SceneFieldValue};
        if id == anchor {
            return Err(error("INVALID_DRAW_ORDER", id));
        }
        let doc = self.read_document()?;
        let mut orders = doc.setup_drawing_group(anchor)?;
        if doc.part(anchor).is_some()
            || doc.part(id).is_some()
            || !orders.iter().any(|row| row.0 == id)
        {
            return Err(error("INVALID_DRAW_ORDER", id));
        }
        // Traverse away from the anchor. Displace only occupied priorities up
        // to the first gap, keeping tied neighbors together on either side.
        orders.retain(|row| row.0 != id);
        if !after {
            orders.reverse();
        }
        let step = if after { 1 } else { -1 };
        let next = |v: i32| {
            v.checked_add(step)
                .ok_or_else(|| error("INVALID_DRAW_ORDER", id))
        };
        let mut rows = orders.into_iter().skip_while(|row| row.0 != anchor);
        let mut last = next(rows.next().unwrap().1)?;
        let mut changes = vec![(id, last)];
        let mut previous = None;
        for (key, value) in rows {
            if (after && value > last) || (!after && value < last) {
                break;
            }
            if previous != Some(value) {
                last = next(last)?;
            }
            previous = Some(value);
            changes.push((key, last));
        }
        for (key, priority) in changes {
            if let Some(slot) = doc.slot(key) {
                let mut slot = slot.clone();
                slot.draw_order = priority;
                self.builder.replace_slot(slot)?;
            } else {
                // Never shift an entire nested Part as a side effect.
                if doc.mesh(key).is_none() || (priority as f32) as f64 != f64::from(priority) {
                    return Err(error("INVALID_DRAW_ORDER", key));
                }
                let expected = doc.scene_field(key, SceneField::MeshDrawing)?;
                let mut value = expected.clone();
                let SceneFieldValue::MeshDrawing { draw_order, .. } = &mut value else {
                    unreachable!()
                };
                *draw_order = Some(priority as f32);
                self.builder.edit_scene(
                    SceneEdit::Patch {
                        id: key.to_owned(),
                        expected,
                        value,
                        clear_glue_pairs: false,
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
        }
        Ok(())
    }

    /// Change the inspector attachment as one edit, including Skin mappings of the old Slot.
    pub fn set_mesh_attachment(
        &mut self,
        mesh: &str,
        target: &str,
        context: ReparentContext,
    ) -> Result<(), Status> {
        self.run(|this| {
            let model = this.read_document()?;
            let geometry = model
                .mesh(mesh)
                .ok_or_else(|| error("MISSING_MESH", mesh))?;
            let old_slot = model.slot_for_mesh(mesh);
            let old_owner = model.hierarchy_order().mesh_bone_owners.get(mesh);
            if model.mesh_attachment(mesh) == Some(target) {
                return Ok(());
            }
            model.check_mesh_detachment(mesh)?;
            if !target.is_empty() {
                this.unlocked(target)?;
            }
            if let Some(slot) = old_slot {
                for skin in model.skin_order().iter().filter_map(|id| model.skin(id)) {
                    for entry in skin
                        .entries
                        .iter()
                        .filter(|e| e.slot_id == slot.id && e.target_id == mesh)
                    {
                        this.edit_rig(RigEdit::SetSkinMapping {
                            skin: skin.id.clone(),
                            slot: slot.id.clone(),
                            placeholder: entry.placeholder_id.clone(),
                            target: None,
                            enable_mesh: false,
                        })?;
                    }
                }
                if model.slot(target).is_none() {
                    this.edit_rig(RigEdit::RemoveMeshFromSlot { mesh: mesh.into() })?;
                }
            }
            let weighted_owner = geometry.skinning.is_some() && model.bone(target).is_some();
            if old_owner.is_some() || weighted_owner {
                let mut order = this.builder.hierarchy_order().clone();
                order.mesh_bone_owners.remove(mesh);
                if weighted_owner {
                    order.mesh_bone_owners.insert(mesh.into(), target.into());
                }
                this.builder.set_hierarchy_order(order)?;
            }
            let slot = model.slot(target);
            let parent = if weighted_owner {
                ""
            } else if let Some(slot) = slot {
                if geometry.skinning.is_some() || model.transform(geometry.parent()).is_some() {
                    geometry.parent()
                } else {
                    &slot.bone_id
                }
            } else {
                target
            };
            if geometry.parent() != parent {
                let tolerance = DeletionTolerance::default();
                let edit = ReparentEdit {
                    context: Some(context),
                    strategy: ReparentStrategy::PreserveParameterDomain,
                    tolerance: tolerance.absolute,
                    relative_tolerance: tolerance.relative,
                    ..ReparentEdit::keep_local(vec![mesh.into()], parent.into())
                };
                this.edit_scene(
                    SceneEdit::Reparent { edit },
                    Default::default(),
                    &Default::default(),
                )?;
            }
            if slot.is_some() {
                this.add_mesh_to_slot(mesh, target, None, true)?;
            }
            Ok(())
        })
    }

    pub fn edit_rig(&mut self, edit: RigEdit) -> Result<(), Status> {
        self.run(|this| match edit {
            RigEdit::CreateSlot {
                id,
                bone,
                name,
                mut placeholders,
                setup_placeholder_id,
            } => {
                let name = rig_name(&name)?;
                let mut ids = std::collections::HashSet::new();
                for choice in &mut placeholders {
                    choice.name = rig_name(&choice.name)?;
                    if !ids.insert(&choice.id) || choice.id == id {
                        return Err(error("DUPLICATE_ID", &choice.id));
                    }
                }
                if let Some(selected) = &setup_placeholder_id {
                    if !ids.contains(selected) {
                        return Err(error("MISSING_SLOT_PLACEHOLDER", selected));
                    }
                }
                this.builder.create_slot(Slot {
                    members: Default::default(),
                    legacy_attachment_ties: false,
                    draw_order: this.builder.rig().map_or(0, |rig| {
                        rig.slots
                            .iter()
                            .map(|s| s.draw_order)
                            .max()
                            .unwrap_or(-1)
                            .saturating_add(1)
                    }),
                    id,
                    name,
                    bone_id: bone,
                    placeholders,
                    setup_placeholder_id,
                    color: [1.; 4],
                    dark_color: None,
                })
            }
            RigEdit::CreatePlaceholder { id, slot, name } => {
                let mut slot = find_slot(this.builder, &slot)?.clone();
                slot.placeholders.push(Placeholder {
                    id,
                    name: rig_name(&name)?,
                });
                this.builder.replace_slot(slot)
            }
            RigEdit::CreateSkin { id, name } => this.builder.create_skin(Skin {
                id,
                name: rig_name(&name)?,
                entries: vec![],
            }),
            RigEdit::SetSlotPlaceholder { slot, placeholder } => {
                let mut slot = find_slot(this.builder, &slot)?.clone();
                if let Some(id) = &placeholder {
                    require_placeholder(&slot, id)?;
                }
                slot.setup_placeholder_id = placeholder;
                this.builder.replace_slot(slot)
            }
            RigEdit::SetSlotColor { slot, color } => {
                let mut slot = find_slot(this.builder, &slot)?.clone();
                slot.color = color;
                this.builder.replace_slot(slot)
            }
            RigEdit::SetSlotDarkColor { slot, color } => {
                let mut slot = find_slot(this.builder, &slot)?.clone();
                slot.dark_color = color;
                this.builder.replace_slot(slot)
            }
            RigEdit::SetSlotDrawOrder { slot, value } => {
                let mut slot = find_slot(this.builder, &slot)?.clone();
                slot.draw_order = value;
                this.builder.replace_slot(slot)
            }
            RigEdit::MoveDrawing { id, anchor, after } => this.move_drawing(&id, &anchor, after),
            RigEdit::SetSlotOrder { slot, index } => this.builder.move_slot(&slot, index),
            RigEdit::RemoveSlot { slot } => this.builder.remove_slot(&slot),
            RigEdit::SetDefaultSkin { skin } => this.builder.set_default_skin(skin),
            RigEdit::RemoveSkin { skin } => this.builder.remove_skin(&skin),
            RigEdit::RenameSkin { skin, name } => {
                let mut skin = this
                    .builder
                    .skin(&skin)
                    .cloned()
                    .ok_or_else(|| error("MISSING_RIG_SKIN", &skin))?;
                skin.name = rig_name(&name)?;
                this.builder.replace_skin(skin)
            }
            RigEdit::PutSlot { mut slot } => {
                if slot.members.is_empty() {
                    slot.members
                        .clone_from(&find_slot(this.builder, &slot.id)?.members);
                }
                slot.name = rig_name(&slot.name)?;
                for placeholder in &mut slot.placeholders {
                    placeholder.name = rig_name(&placeholder.name)?;
                }
                this.builder.replace_slot(slot)
            }
            RigEdit::SetSkinActivation {
                skin,
                bones,
                constraints,
            } => this.builder.set_skin_activation(&skin, bones, constraints),
            RigEdit::SetSetupSkins { skins } => this.builder.set_setup_skins(skins),
            RigEdit::CreateControlShape {
                id,
                name,
                slot,
                shape,
                weights,
            } => this
                .builder
                .create_control_shape(&slot, id, rig_name(&name)?, shape, weights),
            RigEdit::PutControlShape {
                control,
                shape,
                weights,
            } => this.builder.update_control_shape(&control, shape, weights),
            RigEdit::RemoveControlShape { control } => this.builder.remove_control_shape(&control),
            RigEdit::RemoveMeshFromSlot { mesh } => this.builder.release_mesh_from_slot(&mesh),
            RigEdit::AddMeshToSlot { mesh, slot, skin } => {
                this.add_mesh_to_slot(&mesh, &slot, skin.as_deref(), false)
            }
            RigEdit::CreateConstraint { mut constraint } => {
                constraint.name = rig_name(&constraint.name)?;
                this.builder.create_skeletal_constraint(constraint)
            }
            RigEdit::MoveConstraint { id, index } => {
                this.builder.move_skeletal_constraint(&id, index as usize)
            }
            RigEdit::RemoveConstraint {
                id,
                remove_references,
            } => this
                .builder
                .remove_skeletal_constraint(&id, remove_references),
            RigEdit::PutConstraint { constraint } => {
                this.builder.replace_skeletal_constraint(constraint)
            }
            RigEdit::SetSkinMapping {
                skin,
                slot,
                placeholder,
                target,
                enable_mesh,
            } => {
                let slot_record = find_slot(this.builder, &slot)?;
                require_placeholder(slot_record, &placeholder)?;
                let bone = slot_record.bone_id.clone();
                let mut skin = this
                    .builder
                    .skin(&skin)
                    .cloned()
                    .ok_or_else(|| error("MISSING_RIG_SKIN", &skin))?;
                this.unlocked(&skin.id)?;
                this.unlocked(&slot)?;
                this.unlocked(&placeholder)?;
                let mapped = match target {
                    None => None,
                    Some(SkinMappingTarget::Control(id)) => {
                        if !this
                            .builder
                            .slot_member(&id)
                            .is_some_and(|(owner, m)| m.control().is_some() && owner.id == slot)
                        {
                            return Err(error("ATTACHMENT_SLOT_MISMATCH", &id));
                        }
                        Some(id)
                    }
                    Some(SkinMappingTarget::Mesh(mesh)) => {
                        let target = this.attach_mesh(&slot, &bone, &mesh, true)?;
                        if enable_mesh {
                            let record = this
                                .builder
                                .mesh(&mesh)
                                .ok_or_else(|| error("MISSING_MESH", &mesh))?;
                            if !record.enabled {
                                let mut record = record.clone();
                                record.enabled = true;
                                this.replace_mesh(record)?;
                            }
                        }
                        Some(target)
                    }
                };
                match (
                    skin.entries
                        .iter()
                        .position(|e| e.slot_id == slot && e.placeholder_id == placeholder),
                    mapped,
                ) {
                    (Some(i), Some(id)) => skin.entries[i].target_id = id,
                    (Some(i), None) => {
                        skin.entries.remove(i);
                    }
                    (None, Some(id)) => skin.entries.push(SkinEntry {
                        slot_id: slot,
                        placeholder_id: placeholder,
                        target_id: id,
                    }),
                    (None, None) => (),
                }
                this.builder.replace_skin(skin)
            }
        })
    }

    pub(super) fn add_mesh_to_slot(
        &mut self,
        mesh: &str,
        slot: &str,
        skin: Option<&str>,
        transfer: bool,
    ) -> Result<(), Status> {
        let model = self.read_document()?;
        let slot_record = model
            .slot(slot)
            .ok_or_else(|| error("MISSING_RIG_SLOT", slot))?;
        let (skin, placeholder) = model.slot_candidate_mapping(slot_record, skin)?;
        let geometry = model
            .mesh(mesh)
            .ok_or_else(|| error("MISSING_MESH", mesh))?;
        self.unlocked(mesh)?;
        if let Some(owner) = model.slot_for_mesh(mesh) {
            if owner.id != slot && !transfer {
                return Err(error("MESH_ALREADY_OWNED_BY_SLOT", mesh));
            }
            if skin
                .as_deref()
                .and_then(|id| model.skin(id))
                .is_some_and(|s| s.entries.iter().any(|entry| entry.target_id == mesh))
            {
                return Ok(());
            }
        }
        let attachment = self.attach_mesh(slot, &slot_record.bone_id, mesh, false)?;
        let skin = match skin {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                self.edit_rig(RigEdit::CreateSkin {
                    id: id.clone(),
                    name: "Default".into(),
                })?;
                id
            }
        };
        let placeholder = match placeholder {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                self.edit_rig(RigEdit::CreatePlaceholder {
                    id: id.clone(),
                    slot: slot.into(),
                    name: geometry.name.clone(),
                })?;
                id
            }
        };
        self.edit_rig(RigEdit::SetSkinMapping {
            skin,
            slot: slot.into(),
            placeholder,
            target: Some(SkinMappingTarget::Mesh(attachment)),
            enable_mesh: false,
        })
    }

    fn attach_mesh(
        &mut self,
        slot: &str,
        bone: &str,
        mesh_id: &str,
        bind_unparented: bool,
    ) -> Result<String, Status> {
        if self.builder.slot_member(mesh_id).is_some() {
            self.builder.move_mesh_to_slot(mesh_id, slot)?;
            return Ok(mesh_id.into());
        }
        self.unlocked(mesh_id)?;
        let model = self.read_document()?;
        let m = model
            .mesh(mesh_id)
            .ok_or_else(|| error("MISSING_MESH", mesh_id))?;
        let part = model
            .bone_record(bone)
            .ok_or_else(|| error("MISSING_BONE", bone))?
            .part_id
            .as_str();
        if m.part_id != part {
            return Err(error(
                "ATTACHMENT_PART_MISMATCH",
                "Choose a mesh in the slot bone's Part",
            ));
        }
        if bind_unparented && m.parent_id.is_none() && m.skinning.is_none() {
            let parameters: Vec<_> = model
                .parameter_order()
                .iter()
                .map(|id| model.parameter(id).unwrap())
                .collect();
            let tolerance = DeletionTolerance::default();
            let edit = ReparentEdit {
                context: Some(ReparentContext {
                    parameter_values: parameters
                        .iter()
                        .map(|p| (p.id.clone(), p.default_value))
                        .collect(),
                    parameter_domain: parameters
                        .iter()
                        .map(|p| ConversionDomain {
                            parameter_id: p.id.clone(),
                            minimum: p.minimum,
                            maximum: p.maximum,
                        })
                        .collect(),
                    edit_time_seconds: 0.,
                }),
                strategy: ReparentStrategy::PreserveParameterDomain,
                tolerance: tolerance.absolute,
                relative_tolerance: tolerance.relative,
                ..ReparentEdit::keep_local(vec![mesh_id.into()], bone.into())
            };
            self.builder.edit_scene(
                SceneEdit::Reparent { edit },
                Default::default(),
                &Default::default(),
            )?;
        }
        if let Some(groups) = model.draw_order_groups() {
            let owner = groups.iter().find(|g| g.owner == part);
            if owner.is_none() {
                let mut parent = model.part(part).unwrap().parent_id.as_str();
                while !parent.is_empty() && !groups.iter().any(|g| g.owner == parent) {
                    parent = &model.part(parent).unwrap().parent_id;
                }
                self.builder.edit_scene(
                    SceneEdit::EnsureDrawingGroup {
                        owner: part.into(),
                        parent: parent.into(),
                        before: None,
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
            if !owner.is_some_and(|g| g.items.contains(&m.id)) {
                self.builder.edit_scene(
                    SceneEdit::Move {
                        ids: vec![m.id.clone()],
                        destination: SceneCollection::Drawing { owner: part.into() },
                        before: None,
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
        }
        self.builder.add_mesh_member(slot, mesh_id)?;
        Ok(mesh_id.into())
    }
}

fn find_slot<'a>(
    builder: &'a zipzi_core::state::DocumentBuilder,
    id: &str,
) -> Result<&'a Slot, Status> {
    builder
        .slot(id)
        .ok_or_else(|| error("MISSING_RIG_SLOT", id))
}
fn require_placeholder(slot: &Slot, id: &str) -> Result<(), Status> {
    if slot.placeholders.iter().any(|p| p.id == id) {
        Ok(())
    } else {
        Err(error("MISSING_SLOT_PLACEHOLDER", id))
    }
}
fn rig_name(name: &str) -> Result<String, Status> {
    let name = name.trim();
    if name.is_empty() || name.contains('\0') {
        Err(error("INVALID_NAME", "Enter a name"))
    } else {
        Ok(name.to_owned())
    }
}
