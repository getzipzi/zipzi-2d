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
                || !self.get_mesh(mesh).is_some_and(|m| {
                    m.parent_id.is_none() && self.bone_part(bone) == Some(m.part_id.as_str())
                })
            {
                issues.push(StructureIssue {
                    object_id: mesh.clone(),
                    status: Status::error(
                        "INVALID_HIERARCHY_ORDER",
                        "Bone-tree owner requires an independent model-space Mesh in the same Part",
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
                let valid = self.content.meshes.contains_key(id)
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
        issues
    }
}
