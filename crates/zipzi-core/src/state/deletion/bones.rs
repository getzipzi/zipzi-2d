use super::*;
use crate::skeleton::Channel;
use std::collections::HashSet;

impl Model<'_> {
    pub(super) fn analyze_bone_deletion(
        &self,
        removed: &BTreeMap<DeletionObject, DeletionReason>,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let Some(rig) = self.content.rig else {
            return Ok(());
        };
        let bones: HashSet<_> = removed
            .keys()
            .filter(|key| key.kind == DeletionKind::Bone)
            .map(|key| key.id.as_str())
            .collect();
        let deletes = |kind, id| removed.contains_key(&object(kind, id));
        let meshes: HashSet<_> = removed
            .keys()
            .filter(|key| key.kind == DeletionKind::Mesh)
            .map(|key| key.id.as_str())
            .collect();
        if !meshes.is_empty() {
            for attachment in &rig.attachments {
                control.checkpoint()?;
                if meshes.contains(attachment.mesh_id.as_str()) {
                    report.structural_blockers.push(DeletionStructuralBlocker {
                        object_id: attachment.id.clone(),
                        code: "ATTACHMENT_USES_MESH".into(),
                        reason: format!(
                            "Attachment {} uses mesh {}",
                            attachment.id, attachment.mesh_id
                        ),
                    });
                }
            }
        }
        let mut block = |id: &str, reason: String| {
            report.structural_blockers.push(DeletionStructuralBlocker {
                object_id: id.into(),
                code: "BONE_IN_USE".into(),
                reason,
            });
        };
        let removes_skeleton = bones.len() == rig.bones.len();
        if deletes(DeletionKind::Part, rig.part_id.as_str()) && !removes_skeleton {
            block(&rig.id, format!("Part {} owns bones", rig.part_id.as_str()));
        }
        if bones.is_empty() {
            return Ok(());
        }
        for bone in &rig.bones {
            control.checkpoint()?;
            if let Some(parent) = bone.parent_id.as_deref().filter(|id| bones.contains(id)) {
                if !bones.contains(bone.id.as_str()) {
                    block(&bone.id, format!("Bone {} inherits from {parent}", bone.id));
                }
            }
        }
        for id in self.mesh_order() {
            control.checkpoint()?;
            if meshes.contains(id.as_str()) {
                continue;
            }
            let mesh = self.get_mesh(id).unwrap();
            let parent = &mesh.deformer_id;
            if let Some(influence) = mesh
                .skinning
                .iter()
                .flat_map(|skin| skin.vertices.iter())
                .flat_map(|vertex| &vertex.influences)
                .find(|influence| bones.contains(influence.bind.bone_id.as_str()))
            {
                block(
                    id,
                    format!("Mesh {id} is weighted to bone {}", influence.bind.bone_id),
                );
            }
            if bones.contains(parent.as_str()) {
                block(
                    id,
                    format!("Mesh {id} uses bone {parent} as its space parent"),
                );
            }
        }
        for id in self.transform_order() {
            control.checkpoint()?;
            let parent = self.get_transform(id).unwrap().parent();
            if bones.contains(parent) && !deletes(DeletionKind::Deformer, id) {
                block(
                    id,
                    format!("Deformer {id} uses bone {parent} as its space parent"),
                );
            }
        }
        for slot in &rig.slots {
            control.checkpoint()?;
            if bones.contains(slot.bone_id.as_str()) {
                block(
                    &slot.id,
                    format!("Slot {} uses bone {}", slot.id, slot.bone_id),
                );
            }
        }
        for constraint in &rig.constraints {
            control.checkpoint()?;
            if let Some(id) = std::iter::once(&constraint.target)
                .chain(&constraint.bones)
                .find(|id| bones.contains(id.as_str()))
            {
                block(
                    &constraint.id,
                    format!("Constraint {} uses bone {id}", constraint.id),
                );
            }
        }
        for (id, members) in &rig.skin_bones {
            control.checkpoint()?;
            if let Some(bone) = members.iter().find(|id| bones.contains(id.as_str())) {
                block(id, format!("Skin {id} activates bone {bone}"));
            }
        }
        for id in &rig.skin_required {
            control.checkpoint()?;
            if bones.contains(id.as_str()) {
                block(&rig.id, format!("Bone {id} is marked as requiring a skin"));
            }
        }
        for attachment in &rig.attachments {
            control.checkpoint()?;
            if let Some(bone) = attachment
                .weights
                .iter()
                .flatten()
                .flat_map(|vertex| &vertex.influences)
                .find(|influence| bones.contains(influence.bone_id.as_str()))
            {
                block(
                    &attachment.id,
                    format!(
                        "Attachment {} is weighted to bone {}",
                        attachment.id, bone.bone_id
                    ),
                );
            }
        }
        for id in self.content.motion_order.iter() {
            control.checkpoint()?;
            if deletes(DeletionKind::Motion, id) {
                continue;
            }
            let Some(motion) = self.get_motion(id).and_then(|clip| clip.skeletal.as_ref()) else {
                continue;
            };
            let name = &motion.binding_name;
            if let Some(track) = motion.channels.scalars.iter().find(|track| {
                matches!(track.channel, Channel::Bone(_)) && bones.contains(track.target.as_str())
            }) {
                block(id, format!("Action {name} animates bone {}", track.target));
            } else if removes_skeleton {
                block(
                    id,
                    format!("Removing the skeleton would remove action {name}"),
                );
            }
        }
        if removes_skeleton && !rig.skins.is_empty() {
            block(
                &rig.id,
                "Removing the skeleton would remove its skins".into(),
            );
        }
        Ok(())
    }
}
