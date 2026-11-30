use super::DocumentState;
use crate::Status;
use crate::skeleton::{Attachment, Slot};
use zipzi_contract::{authoring::ObjectKind, kernel_commands::ObjectAddress};

impl DocumentState {
    pub fn attachment_for_mesh(&self, mesh: &str) -> Option<&Attachment> {
        self.content
            .rig_attachments
            .ordered()
            .map(|record| &record.attachment)
            .find(|attachment| !mesh.is_empty() && attachment.mesh_id == mesh)
    }

    /// Resolve both parents on the same snapshot used for creation or menu availability.
    pub fn mesh_creation_parents(
        &self,
        under: &ObjectAddress,
        skin: Option<&str>,
    ) -> Result<(&str, Option<&str>), Status> {
        if skin.is_some() && under.kind != ObjectKind::Slot {
            return Err(Status::error("SKIN_REQUIRES_SLOT", &under.id));
        }
        self.require_object(under.kind, &under.id)?;
        self.content.model().authoring_unlocked(&under.id)?;
        let bone = match under.kind {
            ObjectKind::Part => return Ok((&self.part(&under.id).unwrap().id, None)),
            ObjectKind::Bone => self.bone_record(&under.id),
            ObjectKind::Slot => {
                let slot = self.slot(&under.id).unwrap();
                self.slot_candidate_mapping(slot, skin)?;
                self.bone_record(&slot.bone_id)
            }
            _ => {
                return Err(Status::error(
                    "EXPECTED_MESH_CONTAINER",
                    "Choose a Part, Bone or Slot",
                ));
            }
        }
        .ok_or_else(|| Status::error("MISSING_BONE", &under.id))?;
        self.content
            .model()
            .authoring_unlocked(bone.part_id.as_str())?;
        self.content.model().authoring_unlocked(&bone.bone.id)?;
        Ok((bone.part_id.as_str(), Some(&bone.bone.id)))
    }

    /// Missing returned IDs mean that the same edit must create a Skin or placeholder.
    pub fn slot_candidate_mapping(
        &self,
        slot: &Slot,
        selected_skin: Option<&str>,
    ) -> Result<(Option<String>, Option<String>), Status> {
        let skin = selected_skin.or(self.skin_settings().default_skin_id.as_deref());
        let model = self.content.model();
        model.authoring_unlocked(&slot.id)?;
        if let Some(id) = skin {
            self.skin(id)
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))?;
            model.authoring_unlocked(id)?;
        } else if !self.skin_order().is_empty() {
            return Err(Status::error(
                "SELECT_MAPPING_SKIN",
                "Choose a mapping Skin for this Slot",
            ));
        }
        // A Slot with any candidate or an intentionally empty setup keeps its setup selection.
        let setup = slot.setup_placeholder_id.as_ref().filter(|_| {
            slot.placeholders.len() == 1
                && !self
                    .content
                    .rig_attachments
                    .ordered()
                    .any(|record| record.attachment.slot_id == slot.id)
        });
        if let Some(id) = setup {
            model.authoring_unlocked(id)?;
        }
        Ok((skin.map(str::to_owned), setup.cloned()))
    }
}
