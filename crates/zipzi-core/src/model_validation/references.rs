use super::*;
impl Model<'_> {
    pub fn references_to(&self, id: &str) -> Vec<String> {
        let mut refs = Vec::new();
        if let Some(owner) = self.reference_identity(id).and_then(|i| i.owner.as_ref()) {
            refs.push(owner.clone());
        }
        if let Some(owner) = self.glue_pair_owner(id) {
            refs.push(owner.into());
        }
        if let Some(child) = self.binding_identity(id) {
            refs.push(child.owner.clone());
            if self.get_blend_key_table(&child.owner).is_some() {
                refs.extend(
                    self.content
                        .blend_bindings
                        .values()
                        .filter(|b| b.key_table_id == child.owner)
                        .map(|b| b.id.clone()),
                );
            }
        }
        let is_bone = self.content.bones.contains_key(id);
        if let Some(rig) = self.content.rig {
            let mut reference =
                |source: crate::skeleton::SkeletalNode<'_>,
                 target: crate::skeleton::SkeletalNode<'_>| {
                    if target.id() == id {
                        refs.push(source.id().to_owned());
                    }
                };
            rig.visit_rig_parents(self.hierarchy_order(), &mut reference);
            rig.visit_skeletal_references(
                |target| self.get_mesh(target).is_some(),
                |source, target, _| reference(source, target),
            );
            // The skeletal hierarchy deliberately omits Warp edges. They and
            // independent surface sources still count as document references.
            for bone in &rig.bones {
                if bone
                    .parent_id
                    .as_ref()
                    .and_then(crate::SpaceParentId::warp_id)
                    == Some(id)
                    || bone
                        .surface_anchor
                        .as_ref()
                        .is_some_and(|anchor| anchor.source.as_str() == id)
                {
                    refs.push(bone.id.clone());
                }
            }
            if is_bone {
                for member in rig.members() {
                    if member
                        .control()
                        .and_then(|s| s.skinning.as_ref())
                        .is_some_and(|s| s.references_bone(id))
                    {
                        refs.push(member.target_id().to_owned());
                    }
                }
            }
            if rig.default_skin_id.as_deref() == Some(id)
                || rig.setup_skins.iter().any(|skin| skin == id)
            {
                refs.push(self.id().to_owned());
            }
            for (bone, part) in &rig.bone_parts {
                if part.as_str() == id {
                    refs.push(bone.clone());
                }
            }
        }
        for m in self.content.mesh_order {
            let mesh = self.content.meshes.get(m).unwrap();
            if meshes::texture_ids(mesh).any(|asset| asset == id) {
                refs.push(m.clone());
            }
        }
        for b in self.content.binding_order {
            let binding = self.content.bindings.get(b).unwrap();
            let mut refers = binding.mesh_id == id;
            for axis in &binding.axes {
                refers |= axis.parameter_id == id;
            }
            if refers {
                refs.push(b.clone());
            }
        }
        for (key, t) in &self.content.transforms {
            if t.parent() == id
                || t.part() == id
                || (is_bone
                    && t.warp_skinning
                        .as_ref()
                        .is_some_and(|skin| skin.binding.references_bone(id)))
            {
                refs.push(key.clone());
            }
        }
        for (key, p) in &self.content.parts {
            if p.parent_id == id {
                refs.push(key.clone());
            }
        }
        for (key, m) in &self.content.meshes {
            if m.part_id == id
                || m.parent() == id
                || (is_bone
                    && m.skinning
                        .as_ref()
                        .is_some_and(|skin| skin.references_bone(id)))
            {
                refs.push(key.clone());
            }
        }
        for (key, b) in &self.content.scene_bindings {
            let mut refers = b.target_id() == id;
            for a in &b.axes {
                refers |= a.parameter_id == id;
            }
            if refers {
                refs.push(key.clone());
            }
        }
        if let Some(groups) = &self.content.draw_order_groups {
            for group in groups {
                if group.owner == id {
                    refs.extend(group.items.iter().cloned());
                }
            }
        }
        for (key, kt) in &self.content.blend_key_tables {
            if kt.parameter_id == id {
                refs.push(key.clone());
            }
        }
        for (key, c) in &self.content.blend_constraints {
            if c.parameter_id == id {
                refs.push(key.clone());
            }
        }
        for (key, b) in &self.content.blend_bindings {
            if b.target_id == id
                || b.key_table_id == id
                || b.constraint_ids.iter().any(|cid| cid == id)
            {
                refs.push(key.clone());
            }
        }
        for (key, g) in &self.content.glues {
            if g.mesh_a_id == id
                || g.mesh_b_id == id
                || g.binding
                    .as_ref()
                    .is_some_and(|b| b.axes.iter().any(|a| a.parameter_id == id))
            {
                refs.push(key.clone());
            }
        }
        for (key, os) in &self.content.offscreens {
            if os.part_id == id
                || (!os.part_keyform_indices.is_empty()
                    && self
                        .get_scene_binding(id)
                        .is_some_and(|b| b.target_id() == os.part_id))
            {
                refs.push(key.clone());
            }
        }
        refs.extend(self.mask_owners().filter_map(|owner| {
            owner
                .references()
                .find(|reference| reference.mask_id == id)
                .map(|reference| reference.owner_id.to_owned())
        }));
        if let Some(groups) = &self.content.display_info.parameter_groups {
            for group in groups {
                if group.parent_id.as_deref() == Some(id) {
                    refs.push(group.id.clone());
                }
            }
        }
        if let Some(entries) = &self.content.display_info.parameters {
            for (index, entry) in entries.iter().enumerate() {
                if entry.group_id() == Some(id)
                    || matches!(entry, CdiParameterEntry::Resolved { parameter_id, .. } if parameter_id == id)
                {
                    refs.push(format!("display_info.Parameters[{index}]"));
                }
            }
        }
        if let Some(entries) = &self.content.display_info.parts {
            for (index, entry) in entries.iter().enumerate() {
                if matches!(entry, CdiPartEntry::Resolved { part_id, .. } if part_id == id) {
                    refs.push(format!("display_info.Parts[{index}]"));
                }
            }
        }
        if let Some(sets) = &self.content.display_info.combined_parameters {
            for set in sets {
                for member in &set.members {
                    if matches!(&member.target,CdiParameterRef::Resolved{parameter_id} if parameter_id==id)
                    {
                        refs.push(member.id.clone());
                    }
                }
            }
        }
        let skeletal_refers = |clip: &MotionClipView| {
            clip.skeletal.as_ref().is_some_and(|motion| {
            motion.channels.tracks().any(|track| {
                let mut found = false;
                track.visit_skeletal_targets(|target| self.get_mesh(target).is_some(), |target| found |= target.id() == id);
                found || matches!(track, MotionTrackView::Attachment(t) if t.selected_placeholders().any(|target| target == id))
            })
        })
        };
        for expression in self.content.expressions.values() {
            for entry in &expression.entries {
                if matches!(&entry.target, ExpressionTarget::Resolved { parameter_id } if parameter_id == id)
                {
                    refs.push(entry.id.clone());
                }
            }
            if let Some(scene) = expression.source_scene() {
                if skeletal_refers(scene) {
                    refs.push(expression.id.clone());
                }
                for (index, track) in scene.tracks.iter().enumerate() {
                    if track.target.property().and_then(|key| key.object()) == Some(id) {
                        refs.push(format!(
                            "expression {} source scene track {index}",
                            expression.id
                        ));
                    }
                }
            }
        }
        for motion in self.content.motions.values() {
            if skeletal_refers(motion) {
                refs.push(motion.id.clone());
            }
            for (index, track) in motion.tracks.iter().enumerate() {
                if track.target.property().and_then(|key| key.object()) == Some(id) {
                    refs.push(format!("motion {} track {index}", motion.id));
                }
            }
        }
        for entry in self.motion_registrations() {
            if matches!(&entry.sound,Some(AttachmentRef::Resolved{attachment_id}) if attachment_id==id)
            {
                refs.push(format!("motion registration {} sound", entry.id));
            }
        }
        for (kind, reference) in self.model3_settings().runtime_attachment_refs() {
            if matches!(reference, AttachmentRef::Resolved { attachment_id } if attachment_id == id)
            {
                refs.push(format!("model3 {kind}"));
            }
        }
        for group in self.content.motion_groups {
            if group.entries.iter().any(|entry| entry.clip_id == id) {
                refs.push(format!("motion group {}", group.name));
            }
        }
        if let Some(pose) = &self.content.pose {
            for group in &pose.groups {
                for entry in &group.entries {
                    if matches!(&entry.part,PosePartRef::Resolved { part_id } if part_id==id) {
                        refs.push(format!("pose {} entry {} Part", pose.id, entry.id));
                    }
                    for link in entry.links.iter().flatten() {
                        if matches!(&link.target,PosePartRef::Resolved { part_id } if part_id==id) {
                            refs.push(format!("pose {} link {} Part", pose.id, link.id));
                        }
                    }
                }
            }
        }
        if let Some(physics) = &self.content.physics {
            for output in self.physics_node_users(id) {
                refs.push(format!("physics {} output {output}", physics.id));
            }
            for g in &physics.data.settings {
                for (entry, target) in g
                    .inputs
                    .iter()
                    .map(|v| (&v.id, &v.source))
                    .chain(g.outputs.iter().map(|v| (&v.id, &v.destination)))
                {
                    if target.parameter_id() == Some(id) {
                        refs.push(format!("physics {} entry {entry}", physics.id));
                    }
                }
            }
        }
        for group in self.model3_settings().groups.iter().flatten() {
            for member in &group.parameters {
                if member.target.object_id() == Some(id) {
                    refs.push(member.id.clone());
                }
            }
        }
        for area in self.model3_settings().hit_areas.iter().flatten() {
            if area.mesh.object_id() == Some(id) {
                refs.push(area.id.clone());
            }
        }
        refs.sort();
        refs.dedup();
        refs
    }

    fn physics_node_users(&self, id: &str) -> Vec<String> {
        self.physics()
            .into_iter()
            .flat_map(|a| &a.data.settings)
            .flat_map(|g| &g.outputs)
            .filter(|v| v.node_id == id)
            .map(|v| v.id.clone())
            .collect()
    }
}
