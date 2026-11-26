//! Stable identities and relationships shared by the Modeling tree and inspector.
use super::{ObjectIndex, ObjectKind as K, ObjectRef, RelationKind as R};
use serde_json::{Value, json};
use zipzi_core::skeleton::{ConstraintKind, PreparedRig, Rig};
use zipzi_core::state::DocumentState;

impl ObjectIndex {
    pub(super) fn add_skeleton(
        &mut self,
        model: &DocumentState,
        rig: &Rig,
        prepared: Option<&PreparedRig>,
    ) {
        let root = ObjectRef::new(K::Rig, &rig.id);
        self.add(
            root.clone(),
            "Rig",
            json!({
                "bones": rig.bones.len(),
                "slots": rig.slots.len(),
                "default_skin": rig.default_skin_id,
                "setup_skins": rig.setup_skins,
            }),
            None,
        );
        self.ref_edge(&root, R::PartOwner, K::Part, rig.part_id.as_str());
        for (i, b) in rig.bones.iter().enumerate() {
            let parent = b
                .parent_id
                .as_ref()
                .map(|id| ObjectRef::new(K::Bone, id))
                .unwrap_or_else(|| root.clone());
            let mut properties = json!(b);
            if let Some(w) = prepared.and_then(|p| p.setup_worlds().get(i)) {
                properties["setup_world"] =
                    json!({"origin":w.origin, "x_axis":w.x_axis, "y_axis":w.y_axis});
            }
            self.rig_child(K::Bone, &b.id, &b.name, properties, parent);
        }
        for (order, slot) in rig.slots.iter().enumerate() {
            let obj = self.rig_child(
                K::Slot,
                &slot.id,
                &slot.name,
                json!({
                    "bone": slot.bone_id,
                    "draw_order": order,
                    "setup_placeholder": slot.setup_placeholder_id,
                    "color": slot.color,
                }),
                ObjectRef::new(K::Bone, &slot.bone_id),
            );
            for p in &slot.placeholders {
                self.rig_child(
                    K::Placeholder,
                    &p.id,
                    &p.name,
                    json!({"slot":slot.id}),
                    obj.clone(),
                );
            }
        }
        for skin in &rig.skins {
            let obj = self.rig_child(
                K::Skin,
                &skin.id,
                &skin.name,
                json!({
                    "entries": skin.entries.len(),
                    "active_bones": rig.skin_bones.get(&skin.id),
                    "active_constraints": rig.skin_constraints.get(&skin.id),
                    "setup_active": rig.setup_skins.contains(&skin.id),
                    "default": rig.default_skin_id.as_ref() == Some(&skin.id),
                }),
                root.clone(),
            );
            for entry in &skin.entries {
                self.edge(
                    &obj,
                    R::ReferenceTarget,
                    ObjectRef::new(K::RigAttachment, &entry.attachment_id),
                    &entry.placeholder_id,
                );
            }
        }
        let regions: std::collections::HashSet<_> = rig.region_attachments.iter().collect();
        for attachment in &rig.attachments {
            let obj = self.rig_child(
                K::RigAttachment,
                &attachment.id,
                &attachment.name,
                json!({"mesh_attachment": !attachment.mesh_id.is_empty() && !regions.contains(&attachment.id), "mesh":attachment.mesh_id,"weighted":rig.controls.get(&attachment.id).is_some_and(|c| c.skinning.is_some()) || model.mesh(&attachment.mesh_id).is_some_and(|mesh| mesh.skinning.is_some())}),
                ObjectRef::new(K::Slot, &attachment.slot_id),
            );
            self.ref_edge(&obj, R::Resource, K::Mesh, &attachment.mesh_id);
        }
        for (order, c) in rig.constraints.iter().enumerate() {
            let obj = self.rig_child(
                K::RigConstraint,
                &c.id,
                &c.name,
                json!({
                    "kind": c.kind,
                    "order": order,
                    "target": c.target,
                    "bones": c.bones,
                    "setup": c.setup,
                }),
                root.clone(),
            );
            self.ref_edge(
                &obj,
                R::ReferenceTarget,
                if matches!(c.kind, ConstraintKind::Path { .. }) {
                    K::Slot
                } else {
                    K::Bone
                },
                &c.target,
            );
            for id in &c.bones {
                self.ref_edge(&obj, R::ReferenceTarget, K::Bone, id);
            }
        }
    }
    fn rig_child(
        &mut self,
        kind: K,
        id: &str,
        name: &str,
        data: Value,
        parent: ObjectRef,
    ) -> ObjectRef {
        let obj = ObjectRef::new(kind, id);
        self.add(obj.clone(), name, data, None);
        self.edge(&obj, R::RigParent, parent, "");
        obj
    }
}
