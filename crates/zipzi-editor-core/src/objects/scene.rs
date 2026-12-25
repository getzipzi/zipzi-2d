use super::*;
use serde_json::{Value, json};

pub(super) fn mesh_details(mesh: &zipzi_core::Mesh) -> Value {
    let mut payload = json!({
        "id": mesh.id, "name": mesh.name, "runtime_id": mesh.runtime_id,
        "part_id": mesh.part_id, "deformer_id": mesh.parent(),
        "texture_asset_id": mesh.texture_asset_id.as_str(), "texture_reference": mesh.texture_asset_id,
        "appearance": mesh.appearance, "draw_order": mesh.draw_order, "blend_mode": mesh.blend_mode,
        "enabled": mesh.enabled, "double_sided": mesh.double_sided,
        "inverted_mask": mesh.inverted_mask, "masks": mesh.masks,
        "vertices": mesh.vertex_ids.len(), "triangles": mesh.triangles.len(),
    });
    crate::property::mesh::inspector_fields(mesh, &mut payload);
    payload
}

impl ObjectIndex {
    pub(crate) fn refresh_mesh_fields(
        &mut self,
        model: &Model,
        old: &zipzi_core::Mesh,
        new: &zipzi_core::Mesh,
    ) -> bool {
        if old.part_id != new.part_id
            || old.parent_id != new.parent_id
            || old.texture_asset_id != new.texture_asset_id
            || old.sequence != new.sequence
            || old.vertex_ids.is_empty() != new.vertex_ids.is_empty()
            || old.triangles.is_empty() != new.triangles.is_empty()
            || !same_skinning_bones(old.skinning.as_deref(), new.skinning.as_deref())
        {
            return false;
        }
        let object = ObjectRef::new(ObjectKind::Mesh, &new.id);
        if !self.set_presentation(&object, &new.name, Some(new.enabled)) {
            return false;
        }
        if old.draw_order != new.draw_order {
            self.refresh_draw_groups(model);
        }
        if old.masks != new.masks {
            self.refresh_mask_relations(model);
            self.refresh_scene_availability(model);
        }
        true
    }

    pub(crate) fn refresh_transform_fields(
        &mut self,
        old: &zipzi_core::Transform,
        new: &zipzi_core::Transform,
    ) -> bool {
        old.part_id == new.part_id
            && old.parent_id == new.parent_id
            && old.kind() == new.kind()
            && same_skinning_bones(
                old.warp_skinning.as_ref().map(|s| &s.binding),
                new.warp_skinning.as_ref().map(|s| &s.binding),
            )
            && self.set_presentation(
                &ObjectRef::new(ObjectKind::Deformer, &new.id),
                &new.name,
                Some(new.enabled),
            )
    }

    pub(super) fn refresh_scene_availability(&mut self, model: &Model) {
        use ObjectKind as K;
        let projection = model.scene_projection();
        let mut disabled = HashMap::new();
        for item in &projection.disabled {
            disabled.entry(item.id.as_str()).or_insert(&item.reason);
        }
        for (kind, ids) in [
            (K::Mesh, model.mesh_order()),
            (K::Offscreen, model.offscreen_order()),
            (K::Glue, model.glue_order()),
        ] {
            for id in ids {
                let Some(&slot) = self.structure.slots.get(&ObjectRef::new(kind, id)) else {
                    continue;
                };
                let text = disabled
                    .get(id.as_str())
                    .map(|reason| format!("Needs configuration: {reason:?}"));
                if self.objects[slot].diagnostic != text {
                    self.objects[slot].diagnostic = text;
                }
            }
        }
    }

    pub(crate) fn refresh_scene_label(&mut self, model: &Model, object: &ObjectRef) -> bool {
        let presentation = match object.kind {
            ObjectKind::Part => model
                .part(&object.id)
                .map(|v| (v.name.as_str(), Some(v.enabled))),
            ObjectKind::Mesh => model
                .mesh(&object.id)
                .map(|v| (v.name.as_str(), Some(v.enabled))),
            ObjectKind::Deformer => model
                .transform(&object.id)
                .map(|v| (v.name.as_str(), Some(v.enabled))),
            ObjectKind::Offscreen => model
                .offscreen(&object.id)
                .map(|v| (v.name.as_str(), Some(v.enabled))),
            ObjectKind::Glue => model.glue(&object.id).map(|v| (v.name.as_str(), None)),
            ObjectKind::DrawOrderGroup => {
                if object.id == model.id() {
                    Some(("Drawing", None))
                } else {
                    model.part(&object.id).map(|v| (v.name.as_str(), None))
                }
            }
            _ => None,
        };
        presentation.is_some_and(|(name, enabled)| self.set_presentation(object, name, enabled))
    }
}

fn same_skinning_bones(
    old: Option<&zipzi_core::skeleton::MeshSkinning>,
    new: Option<&zipzi_core::skeleton::MeshSkinning>,
) -> bool {
    match (old, new) {
        (None, None) => true,
        (Some(a), Some(b)) => std::ptr::eq(a, b) || a.referenced_bones() == b.referenced_bones(),
        _ => false,
    }
}
