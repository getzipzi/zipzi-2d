//! Slot membership controls drawing. Space parenting remains a mesh edit.
use super::*;
use zipzi_core::document::{
    ConversionDomain, DeletionTolerance, ReparentContext, ReparentEdit, ReparentStrategy,
    SceneCollection, SceneEdit,
};
use zipzi_core::skeleton::{Attachment, Placeholder, Rig, Skin, SkinEntry, Slot};

#[derive(Debug, Clone)]
pub enum SkinMappingTarget {
    Attachment(String),
    Mesh(String),
}

#[derive(Debug, Clone)]
pub enum RigEdit {
    CreateSlot {
        id: String,
        bone: String,
        name: String,
        placeholder: String,
    },
    CreatePlaceholder {
        id: String,
        slot: String,
        name: String,
    },
    CreateSkin {
        id: String,
        name: String,
    },
    SetSlotPlaceholder {
        slot: String,
        placeholder: Option<String>,
    },
    SetSlotColor {
        slot: String,
        color: [f32; 4],
    },
    SetSlotOrder {
        slot: String,
        index: usize,
    },
    SetSkinMapping {
        skin: String,
        slot: String,
        placeholder: String,
        target: Option<SkinMappingTarget>,
    },
}

impl Commands<'_> {
    pub fn edit_rig(&mut self, edit: RigEdit) -> Result<(), Status> {
        self.run(|this| {
            let mut rig = this
                .builder
                .rig()
                .cloned()
                .ok_or_else(|| error("MISSING_RIG", "Create a bone first"))?;
            this.unlocked(rig.part_id.as_str())?;
            match edit {
                RigEdit::CreateSlot {
                    id,
                    bone,
                    name,
                    placeholder,
                } => {
                    if rig.bone(&bone).is_none() {
                        return Err(error("MISSING_BONE", &bone));
                    }
                    let name = rig_name(&name)?;
                    for key in std::sync::Arc::make_mut(&mut rig.clips)
                        .values_mut()
                        .flat_map(|c| &mut c.draw_order)
                    {
                        if !key.slots.is_empty() {
                            key.slots.push(id.clone());
                        }
                    }
                    rig.slots.push(Slot {
                        id,
                        name: name.clone(),
                        bone_id: bone,
                        placeholders: vec![Placeholder {
                            id: placeholder.clone(),
                            name,
                        }],
                        setup_placeholder_id: Some(placeholder),
                        color: [1.; 4],
                    });
                }
                RigEdit::CreateSkin { id, name } => {
                    let name = rig_name(&name)?;
                    if rig.skins.is_empty() {
                        rig.default_skin_id = Some(id.clone());
                    }
                    rig.skins.push(Skin {
                        id,
                        name,
                        entries: vec![],
                    });
                }
                RigEdit::CreatePlaceholder { id, slot, name } => {
                    find_slot(&mut rig, &slot)?.placeholders.push(Placeholder {
                        id,
                        name: rig_name(&name)?,
                    });
                }
                RigEdit::SetSlotPlaceholder { slot, placeholder } => {
                    let slot = find_slot(&mut rig, &slot)?;
                    if let Some(id) = &placeholder {
                        require_placeholder(slot, id)?;
                    }
                    slot.setup_placeholder_id = placeholder;
                }
                RigEdit::SetSlotColor { slot, color } => {
                    find_slot(&mut rig, &slot)?.color = color;
                }
                RigEdit::SetSlotOrder { slot, index } => {
                    let old = rig
                        .slots
                        .iter()
                        .position(|s| s.id == slot)
                        .ok_or_else(|| error("MISSING_RIG_SLOT", &slot))?;
                    if index >= rig.slots.len() {
                        return Err(error("INVALID_DRAW_ORDER", &slot));
                    }
                    let slot = rig.slots.remove(old);
                    rig.slots.insert(index, slot);
                }
                RigEdit::SetSkinMapping {
                    skin,
                    slot,
                    placeholder,
                    target,
                } => {
                    let slot_ref = find_slot(&mut rig, &slot)?;
                    require_placeholder(slot_ref, &placeholder)?;
                    let bone = slot_ref.bone_id.clone();
                    let si = rig
                        .skins
                        .iter()
                        .position(|s| s.id == skin)
                        .ok_or_else(|| error("MISSING_RIG_SKIN", &skin))?;
                    let mapped = match target {
                        None => None,
                        Some(SkinMappingTarget::Attachment(id)) => {
                            if !rig
                                .attachments
                                .iter()
                                .any(|a| a.id == id && a.slot_id == slot)
                            {
                                return Err(error("ATTACHMENT_SLOT_MISMATCH", &id));
                            }
                            Some(id)
                        }
                        Some(SkinMappingTarget::Mesh(mesh)) => {
                            Some(this.attach_mesh(&mut rig, &slot, &bone, &mesh)?)
                        }
                    };
                    let entries = &mut rig.skins[si].entries;
                    match (
                        entries
                            .iter()
                            .position(|e| e.slot_id == slot && e.placeholder_id == placeholder),
                        mapped,
                    ) {
                        (Some(i), Some(id)) => entries[i].attachment_id = id,
                        (Some(i), None) => {
                            entries.remove(i);
                        }
                        (None, Some(id)) => entries.push(SkinEntry {
                            slot_id: slot,
                            placeholder_id: placeholder,
                            attachment_id: id,
                        }),
                        (None, None) => {}
                    }
                }
            }
            this.builder.set_rig(Some(rig))
        })
    }

    fn attach_mesh(
        &mut self,
        rig: &mut Rig,
        slot: &str,
        bone: &str,
        mesh_id: &str,
    ) -> Result<String, Status> {
        if let Some(index) = rig.attachments.iter().position(|a| a.mesh_id == mesh_id) {
            let attachment = &rig.attachments[index];
            if attachment.slot_id != slot {
                if !rig.can_transfer_attachment(attachment) {
                    return Err(error("MESH_ALREADY_OWNED_BY_SLOT", mesh_id));
                }
                self.unlocked(mesh_id)?;
                rig.attachments[index].slot_id = slot.to_owned();
            }
            return Ok(rig.attachments[index].id.clone());
        }
        self.unlocked(mesh_id)?;
        let model = self.read_document()?;
        let m = model
            .mesh(mesh_id)
            .ok_or_else(|| error("MISSING_MESH", mesh_id))?;
        let part = rig.part_id.as_str();
        if m.part_id != part {
            return Err(error(
                "ATTACHMENT_PART_MISMATCH",
                "Choose a mesh in the rig Part",
            ));
        }
        if m.deformer_id.is_empty() {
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
        rig.attachments.push(Attachment {
            id: id.clone(),
            name: m.name.clone(),
            slot_id: slot.into(),
            mesh_id: m.id.clone(),
            weights: None,
        });
        Ok(id)
    }
}

fn find_slot<'a>(rig: &'a mut Rig, id: &str) -> Result<&'a mut Slot, Status> {
    rig.slots
        .iter_mut()
        .find(|s| s.id == id)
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
