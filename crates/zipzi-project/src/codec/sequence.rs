//! Slot members own frame tables on disk in historic projects and in v53.
//! In memory only the referenced mesh owns the table.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zipzi_core::{
    skeleton::{AttachmentSequence, ControlShape, Slot, SlotMember},
    Mesh, Status,
};

#[derive(Default, PartialEq, Serialize, Deserialize)]
pub(super) struct LegacyRecords {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<NativeSlot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bones: Vec<zipzi_core::skeleton::BoneRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<zipzi_core::skeleton::SkinRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skeletal_constraints: Vec<zipzi_core::skeleton::RigConstraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_settings: Option<zipzi_core::skeleton::SkinSettings>,
}

#[derive(PartialEq, Serialize, Deserialize)]
pub(super) struct NativeSlot {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Member>,
    #[serde(flatten)]
    fields: Slot,
}

#[derive(PartialEq, Serialize, Deserialize)]
pub(super) enum Member {
    Mesh {
        mesh_id: String,
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        region: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sequence: Option<AttachmentSequence>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeline_source: Option<String>,
    },
    Control {
        id: String,
        name: String,
        shape: ControlShape,
    },
}

pub(super) fn encode(slots: Vec<Slot>, meshes: &mut [Mesh]) -> Vec<NativeSlot> {
    let mut tables: HashMap<_, _> = meshes
        .iter_mut()
        .filter(|m| m.sequence.is_some())
        .map(|m| (m.id.as_str(), &mut m.sequence))
        .collect();
    slots
        .into_iter()
        .map(|mut fields| {
            let members = std::mem::take(&mut fields.members)
                .into_iter()
                .map(|member| match member {
                    SlotMember::Mesh {
                        mesh_id,
                        name,
                        region,
                        timeline_source,
                    } => Member::Mesh {
                        sequence: tables.remove(mesh_id.as_str()).and_then(Option::take),
                        mesh_id,
                        name,
                        region,
                        timeline_source,
                    },
                    SlotMember::Control { id, name, shape } => Member::Control { id, name, shape },
                })
                .collect();
            NativeSlot { members, fields }
        })
        .collect()
}

pub(super) fn decode(slots: Vec<NativeSlot>, meshes: &mut [Mesh]) -> Result<Vec<Slot>, Status> {
    let mut index: HashMap<_, _> = meshes
        .iter_mut()
        .map(|m| (m.id.as_str(), &mut m.sequence))
        .collect();
    slots
        .into_iter()
        .map(|mut slot| {
            for member in slot.members {
                slot.fields.members.push(match member {
                    Member::Mesh {
                        mesh_id,
                        name,
                        region,
                        timeline_source,
                        sequence,
                    } => {
                        let table = index.remove(mesh_id.as_str()).ok_or_else(|| {
                            Status::error(
                                "INVALID_PROJECT",
                                format!("Missing or repeated slot mesh {mesh_id}"),
                            )
                        })?;
                        if table.is_some() {
                            return Err(Status::error(
                                "INVALID_PROJECT",
                                format!("Slotted mesh {mesh_id} stores its sequence on the member"),
                            ));
                        }
                        *table = sequence;
                        SlotMember::Mesh {
                            mesh_id,
                            name,
                            region,
                            timeline_source,
                        }
                    }
                    Member::Control { id, name, shape } => SlotMember::Control { id, name, shape },
                });
            }
            Ok(slot.fields)
        })
        .collect()
}
