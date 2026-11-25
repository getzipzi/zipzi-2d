use super::*;
impl Model<'_> {
    pub(crate) fn bone_rig(&self, parent: &str) -> Option<&crate::skeleton::Rig> {
        self.content
            .rig
            .filter(|rig| !parent.is_empty() && rig.bone(parent).is_some())
    }

    pub(crate) fn validate_bone_owner(&self, parent: &str, part: &str, object: &str) -> Status {
        match self.bone_rig(parent) {
            Some(rig) if rig.part_id.as_str() == part => Status::ok(),
            Some(_) => Status::error("BONE_PARENT_PART_MISMATCH", object),
            None => Status::error("MISSING_TRANSFORM", parent),
        }
    }

    pub(crate) fn validate_mesh_properties(&self, m: &Mesh) -> Status {
        if !m.part_id.is_empty() && !self.content.parts.contains_key(&m.part_id) {
            return Status::error("MISSING_PART", format!("{}.part_id", m.id));
        }
        if !m.deformer_id.is_empty() && !self.content.transforms.contains_key(&m.deformer_id) {
            let status = self.validate_bone_owner(&m.deformer_id, &m.part_id, &m.id);
            if !status.is_ok() {
                return status;
            }
        }
        let s = validate_appearance(&m.appearance, &m.id);
        if !s.is_ok() {
            return s;
        }
        if let Some(order) = m.draw_order {
            let s = validate_draw_order(order, &m.id);
            if !s.is_ok() {
                return s;
            }
        }
        let mut seen = HashSet::new();
        for mask in &m.masks {
            if !seen.insert(mask.clone()) {
                return Status::error("INVALID_MASK", format!("{}.masks", m.id));
            }
            if !self.content.meshes.contains_key(mask) {
                return Status::error("MISSING_MESH", format!("{}.masks: {}", m.id, mask));
            }
        }
        // Masks render their source meshes directly. A source mesh's own masks
        // do not participate, so self references and cycles are well defined.
        Status::ok()
    }
}
