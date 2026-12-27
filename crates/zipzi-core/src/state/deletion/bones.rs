use super::*;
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
        let mut block = |id: &str, reason: String| {
            report.structural_blockers.push(DeletionStructuralBlocker {
                object_id: id.into(),
                code: "BONE_IN_USE".into(),
                reason,
            });
        };
        let migrated: HashSet<_> = report
            .organization_migrations
            .iter()
            .map(|m| m.object.id.as_str())
            .collect();
        // A single-record removal is deliberately strict. Promotion requires
        // a named RemoveBone scope or migration out of a deleted Part.
        let strict: HashSet<_> = report
            .requested_scopes
            .iter()
            .filter_map(|r| match r {
                DeletionTarget::Record(o) if o.kind == DeletionKind::Bone => Some(o.id.as_str()),
                _ => None,
            })
            .collect();
        for bone in &rig.bones {
            control.checkpoint()?;
            if bones.contains(bone.id.as_str()) {
                continue;
            }
            if let Some(part) = rig
                .bone_part(&bone.id)
                .filter(|part| deletes(DeletionKind::Part, part))
            {
                if !migrated.contains(bone.id.as_str()) {
                    block(&bone.id, format!("Bone {} belongs to Part {part}", bone.id));
                }
            }
            if let Some(parent) = bone.parent_bone().filter(|id| strict.contains(id)) {
                block(&bone.id, format!("Bone {} inherits from {parent}", bone.id));
            }
            if let Some(anchor) = &bone.surface_anchor {
                let source = anchor.source.as_str();
                if bones.contains(source) || deletes(DeletionKind::Deformer, source) {
                    block(
                        &bone.id,
                        format!("Bone {} is anchored to {source}", bone.id),
                    );
                }
            }
        }
        if bones.is_empty() {
            return Ok(());
        }
        for id in self.mesh_order() {
            control.checkpoint()?;
            if meshes.contains(id.as_str()) {
                continue;
            }
            let mesh = self.get_mesh(id).unwrap();
            let parent = mesh.parent();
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
            if strict.contains(parent) {
                block(
                    id,
                    format!("Mesh {id} uses bone {parent} as its space parent"),
                );
            }
        }
        for id in self.transform_order() {
            control.checkpoint()?;
            let transform = self.get_transform(id).unwrap();
            if deletes(DeletionKind::Deformer, id) {
                continue;
            }
            if let Some(influence) = transform
                .warp_skinning
                .iter()
                .flat_map(|s| s.binding.vertices.iter())
                .flat_map(|v| &v.influences)
                .find(|i| bones.contains(i.bind.bone_id.as_str()))
            {
                block(
                    id,
                    format!("Warp {id} is weighted to bone {}", influence.bind.bone_id),
                );
            }
            let parent = transform.parent();
            if strict.contains(parent) {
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
            if let Some(id) = match &constraint.kind {
                crate::skeleton::ConstraintKind::Slider {
                    source: crate::skeleton::SliderSource::Bone { bone, .. },
                    ..
                } => Some(bone),
                crate::skeleton::ConstraintKind::Slider { .. } => None,
                crate::skeleton::ConstraintKind::Function { inputs, .. } => {
                    inputs.values().find_map(|s| match s {
                        crate::skeleton::SolverSource::LocalRotation { bone }
                            if bones.contains(bone.as_str()) =>
                        {
                            Some(bone)
                        }
                        _ => None,
                    })
                }
                _ => Some(&constraint.target),
            }
            .into_iter()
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
        for (id, shape) in rig
            .members()
            .filter_map(|m| Some((m.target_id(), m.control()?)))
        {
            control.checkpoint()?;
            if let Some(bone) = shape
                .skinning
                .iter()
                .flat_map(|s| &s.vertices)
                .flat_map(|vertex| &vertex.influences)
                .map(|influence| &influence.bind)
                .find(|influence| bones.contains(influence.bone_id.as_str()))
            {
                block(
                    id,
                    format!("Control {} is weighted to bone {}", id, bone.bone_id),
                );
            }
        }
        for id in self.content.motion_order.iter() {
            control.checkpoint()?;
            if deletes(DeletionKind::Motion, id) {
                continue;
            }
            if let Some((output, bone, _)) = self
                .bone_motion_outputs(id)
                .find(|(_, bone, _)| bones.contains(*bone))
            {
                let clip = self.get_motion(id).expect("ordered motion");
                let name = clip
                    .skeletal
                    .as_ref()
                    .map_or(&clip.name, |m| &m.binding_name);
                block(
                    id,
                    format!("Action {name} ({id}) animates bone {bone} via {output}"),
                );
            }
        }
        Ok(())
    }
}
