use super::DocumentState;
use crate::skeleton::Slot;
use crate::Status;
use zipzi_contract::{authoring::ObjectKind, kernel_commands::ObjectAddress};

impl DocumentState {
    pub fn slot_for_mesh(&self, mesh: &str) -> Option<&Slot> {
        self.slot_member(mesh)
            .filter(|(_, m)| m.mesh_id().is_some())
            .map(|(slot, _)| slot)
    }

    /// Primary attachment displayed in Properties. A Slot can also have a separate geometry driver.
    pub fn mesh_attachment(&self, mesh: &str) -> Option<&str> {
        let geometry = self.mesh(mesh)?;
        Some(
            self.slot_for_mesh(mesh)
                .map(|slot| slot.id.as_str())
                .or_else(|| {
                    self.hierarchy_order()
                        .mesh_bone_owners
                        .get(mesh)
                        .map(String::as_str)
                })
                .unwrap_or_else(|| geometry.parent()),
        )
    }

    /// Check the dependencies that must be editable to leave the current attachment.
    pub fn check_mesh_detachment(&self, mesh: &str) -> Result<(), Status> {
        use crate::evaluation::EvaluationModel;
        let model = self.content.model();
        model.authoring_unlocked(mesh)?;
        if let Some(bone) = self.hierarchy_order().mesh_bone_owners.get(mesh) {
            model.authoring_unlocked(bone)?;
        }
        let Some((slot, member)) = self.slot_member(mesh) else {
            return Ok(());
        };
        model.authoring_unlocked(&slot.id)?;
        let rig = self.rig().expect("slot belongs to skeleton");
        let slider_uses_mesh = rig.constraints.iter().any(|constraint| {
            use crate::function::{slider_instance, Target, TimelineTarget};
            if !matches!(
                constraint.kind,
                crate::skeleton::ConstraintKind::Slider { .. }
            ) {
                return false;
            }
            self.function_applications(&slider_instance(&constraint.id))
                .any(|app| {
                    matches!(&app.target, Target::Timeline {
                    channel: TimelineTarget::Sequence { attachment }
                } if attachment == mesh)
                })
        });
        if slider_uses_mesh
            || member.timeline_source().is_some()
            || rig.members().any(|m| m.timeline_source() == Some(mesh))
            || self
                .skeletal_motions()
                .any(|m| m.channels.source_deforms.contains_key(mesh))
        {
            return Err(Status::error("MESH_ATTACHMENT_IN_USE", mesh));
        }
        for skin in &rig.skins {
            for entry in skin.entries.iter().filter(|e| e.target_id == mesh) {
                model.authoring_unlocked(&skin.id)?;
                model.authoring_unlocked(&entry.placeholder_id)?;
            }
        }
        Ok(())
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
        let setup = slot
            .setup_placeholder_id
            .as_ref()
            .filter(|_| slot.placeholders.len() == 1 && slot.members.is_empty());
        if let Some(id) = setup {
            model.authoring_unlocked(id)?;
        }
        Ok((skin.map(str::to_owned), setup.cloned()))
    }
}
