use super::*;
use std::collections::HashSet;

impl DocumentBuilder {
    pub(super) fn remove_reviewed_mesh_attachments(
        &mut self,
        report: &DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let ids: Vec<_> = report
            .removed
            .iter()
            .filter(|r| {
                r.object.kind == DeletionKind::Mesh && self.slot_member(&r.object.id).is_some()
            })
            .map(|r| r.object.id.clone())
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let attachments: HashSet<_> = ids.iter().map(String::as_str).collect();
        let skins: BTreeSet<_> = report
            .rewritten
            .iter()
            .filter(|r| matches!(r.field, DeletionField::SkinMapping { .. }))
            .map(|r| &r.owner.id)
            .collect();
        for id in skins {
            control.checkpoint()?;
            let mut skin = self.skin(id).expect("reviewed mapping owner").clone();
            skin.entries
                .retain(|entry| !attachments.contains(entry.target_id.as_str()));
            self.replace_skin(skin)?;
        }
        self.remove_slot_members(&ids);
        Ok(())
    }
}

impl Model<'_> {
    pub(super) fn check_mesh_attachment_users(
        &self,
        removed: &BTreeMap<DeletionObject, DeletionReason>,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let removed_meshes: HashSet<_> = removed
            .keys()
            .filter(|o| o.kind == DeletionKind::Mesh)
            .map(|o| o.id.as_str())
            .collect();
        if removed_meshes.is_empty() {
            return Ok(());
        }
        for id in self.motion_order() {
            control.checkpoint()?;
            if removed.contains_key(&object(DeletionKind::Motion, id)) {
                continue;
            }
            if let Some(target) = self
                .get_motion(id)
                .and_then(|m| m.skeletal.as_ref())
                .and_then(|motion| {
                    motion
                        .channels
                        .sequences
                        .keys()
                        .find(|mesh| removed_meshes.contains(mesh.as_str()))
                })
            {
                report.structural_blockers.push(DeletionStructuralBlocker {
                    object_id: id.clone(),
                    code: "MESH_ATTACHMENT_IN_USE".into(),
                    reason: format!("Action {id} animates the sequence of Mesh {target}"),
                });
            }
            if let Some(mesh) = self
                .get_motion(id)
                .and_then(|m| m.skeletal.as_ref())
                .and_then(|s| {
                    s.channels
                        .draw_order
                        .keys
                        .iter()
                        .flat_map(|key| key.mesh_values.keys())
                        .find(|mesh| removed_meshes.contains(mesh.as_str()))
                })
            {
                report.structural_blockers.push(DeletionStructuralBlocker {
                    object_id: id.clone(),
                    code: "MESH_DRAW_ORDER_IN_USE".into(),
                    reason: format!("Action {id} animates the draw order of Mesh {mesh}"),
                });
            }
        }
        let Some(rig) = self.content.rig else {
            return Ok(());
        };
        let mut attachments = HashSet::new();
        for slot in &rig.slots {
            let locked = self.editor_state().get(&slot.id).locked;
            for mesh in slot.members.iter().filter_map(|member| member.mesh_id()) {
                if removed_meshes.contains(mesh) {
                    attachments.insert(mesh);
                    if locked {
                        report.blockers.push(DeletionLock {
                            object: object(DeletionKind::Mesh, mesh),
                            source_id: slot.id.clone(),
                        });
                    }
                }
            }
        }
        if attachments.is_empty() {
            return Ok(());
        }
        let mut placeholders = HashSet::new();
        for skin in &rig.skins {
            for entry in &skin.entries {
                control.checkpoint()?;
                if attachments.contains(entry.target_id.as_str()) {
                    placeholders.insert(entry.placeholder_id.as_str());
                }
            }
        }
        let mut block = |id: &str, reason: String| {
            report.structural_blockers.push(DeletionStructuralBlocker {
                object_id: id.into(),
                code: "MESH_ATTACHMENT_IN_USE".into(),
                reason,
            });
        };
        for (target, source) in rig
            .members()
            .filter_map(|m| Some((m.target_id(), m.timeline_source()?)))
        {
            control.checkpoint()?;
            if attachments.contains(source) && !attachments.contains(target) {
                block(
                    target,
                    format!("Linked attachment {target} uses the deform timeline of {source}"),
                );
            }
        }
        for id in self.motion_order() {
            control.checkpoint()?;
            if removed.contains_key(&object(DeletionKind::Motion, id)) {
                continue;
            }
            let Some(motion) = self.get_motion(id).and_then(|m| m.skeletal.as_ref()) else {
                continue;
            };
            let channels = &motion.channels;
            if let Some(target) = channels
                .deforms
                .keys()
                .chain(channels.source_deforms.keys())
                .find(|target| {
                    attachments.contains(target.as_str())
                        || removed.contains_key(&object(DeletionKind::Mesh, target))
                })
            {
                block(
                    id,
                    format!("Action {} animates geometry {target}", motion.binding_name),
                );
            }
            for track in &channels.attachments {
                for key in &track.keys {
                    control.checkpoint()?;
                    if let Some(p) = key
                        .placeholder_id
                        .as_deref()
                        .filter(|p| placeholders.contains(p))
                    {
                        block(
                            id,
                            format!("Action {} selects placeholder {p}", motion.binding_name),
                        );
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}
