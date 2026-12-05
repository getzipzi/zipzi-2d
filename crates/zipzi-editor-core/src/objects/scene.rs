use super::*;
use serde_json::{Value, json};

pub(super) fn mesh_index_payload(mesh: &zipzi_core::Mesh) -> Value {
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
        let mut comparable = new.clone();
        comparable.name.clone_from(&old.name);
        comparable.runtime_id.clone_from(&old.runtime_id);
        comparable.appearance = old.appearance;
        comparable.draw_order = old.draw_order;
        comparable.enabled = old.enabled;
        comparable.blend_mode = old.blend_mode;
        comparable.raw_blend_mode = old.raw_blend_mode;
        comparable.double_sided = old.double_sided;
        comparable.inverted_mask = old.inverted_mask;
        comparable.masks.clone_from(&old.masks);
        if comparable != *old {
            return false;
        }
        let Some(&slot) = self
            .structure
            .slots
            .get(&ObjectRef::new(ObjectKind::Mesh, &new.id))
        else {
            return false;
        };
        let info = &mut self.objects[slot];
        let mut payload = mesh_index_payload(new);
        payload["availability"] = info.properties["availability"].clone();
        info.properties = payload;
        info.name.clone_from(if new.name.is_empty() {
            &new.id
        } else {
            &new.name
        });
        info.enabled = Some(new.enabled);
        if old.draw_order != new.draw_order {
            self.draw_groups = zipzi_core::draw_order::resolved_groups(model).into();
        }
        if old.masks != new.masks {
            self.refresh_mask_relations(model);
            self.refresh_scene_availability(model);
        }
        true
    }

    pub(super) fn refresh_scene_availability(&mut self, model: &Model) {
        use ObjectKind as K;
        let projection = model.scene_projection();
        let mut disabled = HashMap::<_, Vec<_>>::new();
        for item in &projection.disabled {
            disabled.entry(item.id.as_str()).or_default().push(item);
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
                let diagnostics = disabled.get(id.as_str()).map_or(&[][..], Vec::as_slice);
                let text = diagnostics
                    .first()
                    .map(|item| format!("Needs configuration: {:?}", item.reason));
                let value = json!(diagnostics);
                if self.objects[slot].diagnostic != text
                    || self.objects[slot].properties["availability"] != value
                {
                    let info = &mut self.objects[slot];
                    info.diagnostic = text;
                    info.properties["availability"] = value;
                }
            }
        }
    }

    pub(crate) fn refresh_scene_label(&mut self, model: &Model, object: &ObjectRef) -> bool {
        let name = match object.kind {
            ObjectKind::Part => model.part(&object.id).map(|v| v.name.as_str()),
            ObjectKind::Mesh => model.mesh(&object.id).map(|v| v.name.as_str()),
            ObjectKind::Deformer => model.transform(&object.id).map(|v| v.name.as_str()),
            ObjectKind::Offscreen => model.offscreen(&object.id).map(|v| v.name.as_str()),
            ObjectKind::Glue => model.glue(&object.id).map(|v| v.name.as_str()),
            ObjectKind::DrawOrderGroup => {
                if object.id == model.id() {
                    Some("Drawing")
                } else {
                    model.part(&object.id).map(|v| v.name.as_str())
                }
            }
            _ => None,
        };
        let Some(name) = name else { return false };
        let Some(&slot) = self.structure.slots.get(object) else {
            return false;
        };
        let info = &mut self.objects[slot];
        info.name = if name.is_empty() {
            object.id.clone()
        } else {
            name.into()
        };
        if object.kind != ObjectKind::DrawOrderGroup {
            info.properties["name"] = serde_json::json!(name);
        }
        true
    }
}
