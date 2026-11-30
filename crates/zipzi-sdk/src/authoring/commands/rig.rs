//! Slot membership controls drawing. Space parenting remains a mesh edit.
use super::*;
use zipzi_core::document::{
    ConversionDomain, DeletionTolerance, ReparentContext, ReparentEdit, ReparentStrategy,
    SceneCollection, SceneEdit,
};
use zipzi_core::skeleton::{Attachment, Placeholder, Skin, SkinEntry, Slot};

pub use zipzi_contract::authoring::{RigEdit, SkinMappingTarget};

impl Commands<'_> {
    pub fn edit_rig(&mut self, edit: RigEdit) -> Result<(), Status> {
        self.run(|this| match edit {
            RigEdit::CreateSlot {
                id,
                bone,
                name,
                placeholder,
            } => {
                let name = rig_name(&name)?;
                this.builder.create_slot(Slot {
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
                    name: name.clone(),
                    bone_id: bone,
                    placeholders: vec![Placeholder {
                        id: placeholder.clone(),
                        name,
                    }],
                    setup_placeholder_id: Some(placeholder),
                    color: [1.; 4],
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
            RigEdit::SetSlotDrawOrder { slot, value } => {
                let mut slot = find_slot(this.builder, &slot)?.clone();
                slot.draw_order = value;
                this.builder.replace_slot(slot)
            }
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
            RigEdit::CreateControlAttachment {
                id,
                name,
                slot,
                shape,
                weights,
            } => this.builder.create_rig_attachment(
                Attachment {
                    id,
                    name: rig_name(&name)?,
                    slot_id: slot,
                    mesh_id: String::new(),
                    weights,
                },
                Some(shape),
            ),
            RigEdit::PutControlAttachment {
                attachment,
                shape,
                weights,
            } => this
                .builder
                .update_control_attachment(&attachment, shape, weights),
            RigEdit::RemoveControlAttachment { attachment } => {
                this.builder.remove_control_attachment(&attachment)
            }
            RigEdit::RemoveMeshAttachment { attachment } => {
                this.builder.remove_mesh_attachment(&attachment)
            }
            RigEdit::AddMeshToSlot { mesh, slot, skin } => {
                this.add_mesh_to_slot(&mesh, &slot, skin.as_deref())
            }
            RigEdit::PutConstraint { constraint } => {
                this.builder.replace_skeletal_constraint(constraint)
            }
            RigEdit::SetSkinMapping {
                skin,
                slot,
                placeholder,
                target,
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
                    Some(SkinMappingTarget::Attachment(id)) => {
                        if !this
                            .builder
                            .rig_attachment(&id)
                            .is_some_and(|a| a.slot_id == slot)
                        {
                            return Err(error("ATTACHMENT_SLOT_MISMATCH", &id));
                        }
                        Some(id)
                    }
                    Some(SkinMappingTarget::Mesh(mesh)) => {
                        Some(this.attach_mesh(&slot, &bone, &mesh, true)?)
                    }
                };
                match (
                    skin.entries
                        .iter()
                        .position(|e| e.slot_id == slot && e.placeholder_id == placeholder),
                    mapped,
                ) {
                    (Some(i), Some(id)) => skin.entries[i].attachment_id = id,
                    (Some(i), None) => {
                        skin.entries.remove(i);
                    }
                    (None, Some(id)) => skin.entries.push(SkinEntry {
                        slot_id: slot,
                        placeholder_id: placeholder,
                        attachment_id: id,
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
        if let Some(attachment) = model.attachment_for_mesh(mesh) {
            self.unlocked(&attachment.id)?;
            if attachment.slot_id != slot {
                return Err(error("MESH_ALREADY_OWNED_BY_SLOT", mesh));
            }
            if skin
                .as_deref()
                .and_then(|id| model.skin(id))
                .is_some_and(|s| {
                    s.entries
                        .iter()
                        .any(|entry| entry.attachment_id == attachment.id)
                })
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
            target: Some(SkinMappingTarget::Attachment(attachment)),
        })
    }

    fn attach_mesh(
        &mut self,
        slot: &str,
        bone: &str,
        mesh_id: &str,
        bind_unparented: bool,
    ) -> Result<String, Status> {
        if let Some(id) = self
            .builder
            .rig()
            .and_then(|rig| rig.attachments.iter().find(|a| a.mesh_id == mesh_id))
            .map(|attachment| attachment.id.clone())
        {
            self.builder.move_rig_attachment(&id, slot)?;
            return Ok(id);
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
        let id = uuid::Uuid::new_v4().to_string();
        self.builder.create_rig_attachment(
            Attachment {
                id: id.clone(),
                name: m.name.clone(),
                slot_id: slot.into(),
                mesh_id: m.id.clone(),
                weights: None,
            },
            None,
        )?;
        Ok(id)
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
