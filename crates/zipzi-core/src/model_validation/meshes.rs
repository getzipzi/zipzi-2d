use super::*;

// Sequence frames require a replacement image. Only the base texture may be cleared.
pub(crate) fn sequence_texture_ids(mesh: &Mesh) -> impl Iterator<Item = &str> {
    mesh.sequence
        .iter()
        .flat_map(|sequence| sequence.frames.iter().map(|frame| frame.asset.as_str()))
}

pub(crate) fn texture_ids(mesh: &Mesh) -> impl Iterator<Item = &str> {
    mesh.texture_asset_id
        .resolved_id()
        .into_iter()
        .chain(sequence_texture_ids(mesh))
}

impl<'a> Model<'a> {
    pub(crate) fn bone_part(&self, id: &str) -> Option<&'a str> {
        self.content
            .bones
            .get(id)
            .and_then(|record| record.part_id.as_ref().map(|p| p.as_str()))
    }

    /// Resolve untyped selection IDs once, when a reparent/create command enters the model.
    pub(crate) fn resolve_space_parent(&self, id: &str) -> Option<crate::SpaceParentId> {
        if self.content.bones.contains_key(id) {
            Some(crate::SpaceParentId::Bone(id.to_owned()))
        } else {
            crate::SpaceParentId::warp(id)
        }
    }

    pub(crate) fn validate_space_parent(&self, parent: Option<&crate::SpaceParentId>) -> Status {
        match parent {
            Some(crate::SpaceParentId::Warp(id)) if !self.content.transforms.contains_key(id) => {
                Status::error("MISSING_TRANSFORM", id)
            }
            Some(crate::SpaceParentId::Bone(id)) if !self.content.bones.contains_key(id) => {
                Status::error("MISSING_BONE", id)
            }
            _ => Status::ok(),
        }
    }

    pub(crate) fn validate_mesh_properties(&self, m: &Mesh) -> Status {
        if !m.part_id.is_empty() && !self.content.parts.contains_key(&m.part_id) {
            return Status::error("MISSING_PART", format!("{}.part_id", m.id));
        }
        let status = self.validate_space_parent(m.parent_id.as_ref());
        if !status.is_ok() {
            return status;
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
