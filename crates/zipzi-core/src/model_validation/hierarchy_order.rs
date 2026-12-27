use super::*;
impl Model<'_> {
    pub(crate) fn hierarchy_order_issues(&self, order: &HierarchyOrder) -> Vec<StructureIssue> {
        let mut issues = Vec::new();
        let mut members = HashSet::new();
        if !order.mesh_bone_owners.is_empty() {
            if let Some(rig) = self.content.rig {
                members.extend(rig.members().filter_map(|member| member.mesh_id()));
            }
        }
        for (mesh, bone) in &order.mesh_bone_owners {
            if members.contains(mesh.as_str())
                || !self.content.bones.contains_key(bone)
                || !self.get_mesh(mesh).is_some_and(|m| m.parent_id.is_none())
            {
                issues.push(StructureIssue {
                    object_id: mesh.clone(),
                    status: Status::error(
                        "INVALID_HIERARCHY_ORDER",
                        "Bone-tree owner requires an existing bone and an independent model-space Mesh",
                    ),
                });
            }
        }
        let mut seen_glues = HashSet::new();
        for id in &order.glues {
            if self.get_glue(id).is_none() || !seen_glues.insert(id) {
                issues.push(StructureIssue {
                    object_id: id.clone(),
                    status: Status::error(
                        "INVALID_HIERARCHY_ORDER",
                        "Missing or repeated Glue management entry",
                    ),
                });
            }
        }

        for (ids, organization) in [(&order.organization, true), (&order.deformation, false)] {
            let mut seen = HashSet::new();
            for id in ids {
                let valid = self.content.bones.contains_key(id)
                    || self.content.meshes.contains_key(id)
                    || self.content.transforms.contains_key(id)
                    || (organization
                        && (self.content.parts.contains_key(id)
                            || self.content.offscreens.contains_key(id)));
                if !valid || !seen.insert(id) {
                    issues.push(StructureIssue {
                        object_id: id.clone(),
                        status: Status::error(
                            "INVALID_HIERARCHY_ORDER",
                            "Hierarchy order contains a missing, incompatible or repeated object",
                        ),
                    });
                }
            }
        }
        if !order.skeleton.is_empty() {
            // A Warp row appears while it connects a bone. Its rank can
            // remain dormant when the last child leaves that branch.
            let mut nodes: HashSet<_> = self.transform_order().iter().map(String::as_str).collect();
            if let Some(rig) = self.content.rig {
                nodes.extend(rig.bones.iter().map(|bone| bone.id.as_str()));
                for slot in &rig.slots {
                    nodes.insert(&slot.id);
                    nodes.extend(slot.placeholders.iter().map(|p| p.id.as_str()));
                    nodes.extend(slot.members.iter().map(|member| member.target_id()));
                }
            }
            let mut seen = HashSet::new();
            for id in &order.skeleton {
                // Independent meshes have root rows even in documents without a rig.
                if !(nodes.contains(id.as_str()) || self.content.meshes.contains_key(id))
                    || !seen.insert(id)
                {
                    issues.push(StructureIssue {
                        object_id: id.clone(),
                        status: Status::error(
                            "INVALID_HIERARCHY_ORDER",
                            "Invalid or repeated Bone Tree row",
                        ),
                    });
                }
            }
        }
        issues
    }
}
