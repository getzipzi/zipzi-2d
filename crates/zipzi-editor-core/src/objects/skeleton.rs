//! Stable identities and relationships shared by the Modeling tree and inspector.
use super::{ObjectIndex, ObjectKind as K, ObjectRef, RelationKind as R};
use serde_json::{Value, json};
use zipzi_core::skeleton::{Bone, BoneWorld, ConstraintKind, PreparedRig, Skeleton};
use zipzi_core::state::DocumentState;

fn bone_properties(bone: &Bone, part: &str, world: Option<&BoneWorld>) -> Value {
    let mut properties = json!(bone);
    if let Some(world) = world {
        properties["setup_world"] = world_properties(world);
    }
    properties["part_id"] = json!(part);
    properties
}

fn world_properties(world: &BoneWorld) -> Value {
    json!({"origin": world.origin, "x_axis": world.x_axis, "y_axis": world.y_axis})
}

fn same_world(value: &Value, world: &BoneWorld) -> bool {
    [
        ("origin", world.origin),
        ("x_axis", world.x_axis),
        ("y_axis", world.y_axis),
    ]
    .into_iter()
    .all(|(key, [x, y])| value[key][0].as_f64() == Some(x) && value[key][1].as_f64() == Some(y))
}

impl ObjectIndex {
    pub(in crate::objects) fn refresh_bone_properties(
        &mut self,
        model: &DocumentState,
        object: &ObjectRef,
    ) -> bool {
        let Some(&selected) = self.structure.slots.get(object) else {
            return false;
        };
        let Some(record) = model.bone_record(&object.id) else {
            return false;
        };
        let Ok(Some(prepared)) = model.prepared_rig() else {
            return false;
        };
        let slots = self.structure.bone_slots.clone();
        let worlds = prepared.setup_worlds();
        if !slots.contains(&selected)
            || slots.len() != worlds.len()
            || slots.len() != model.bone_order().len()
            || !slots
                .clone()
                .zip(model.bone_order())
                .all(|(slot, id)| &self.objects[slot].reference.id == id)
        {
            return false;
        }

        // Constraints can change the setup world of a bone outside the edited subtree.
        // Retain the relation graph and update every world matrix that actually moved.
        for (slot, world) in slots.zip(worlds) {
            if slot == selected {
                let info = &mut self.objects[slot];
                info.name.clone_from(&record.bone.name);
                info.properties =
                    bone_properties(&record.bone, record.part_id.as_str(), Some(world));
            } else if !same_world(&self.objects[slot].properties["setup_world"], world) {
                self.objects[slot].properties["setup_world"] = world_properties(world);
            }
        }
        true
    }

    pub(super) fn add_skeleton(&mut self, rig: &Skeleton, prepared: Option<&PreparedRig>) {
        let first = self.objects.len();
        for (i, b) in rig.bones.iter().enumerate() {
            let parent = b.parent_id.as_ref().map(|id| ObjectRef::new(K::Bone, id));
            let part = rig.bone_part(&b.id).expect("bone owner");
            let properties =
                bone_properties(b, part, prepared.and_then(|p| p.setup_worlds().get(i)));
            let bone = self.skeletal_object(K::Bone, &b.id, &b.name, properties, parent);
            self.ref_edge(&bone, R::PartOwner, K::Part, part);
            if let Some(parent) = &b.parent_id {
                self.ref_edge(&bone, R::DeformParent, K::Bone, parent);
            }
        }
        std::sync::Arc::make_mut(&mut self.structure).bone_slots = first..self.objects.len();
        for slot in &rig.slots {
            let obj = self.skeletal_object(
                K::Slot,
                &slot.id,
                &slot.name,
                json!({
                    "bone": slot.bone_id,
                    "draw_order": slot.draw_order,
                    "setup_placeholder": slot.setup_placeholder_id,
                    "color": slot.color,
                }),
                Some(ObjectRef::new(K::Bone, &slot.bone_id)),
            );
            for p in &slot.placeholders {
                self.skeletal_object(
                    K::Placeholder,
                    &p.id,
                    &p.name,
                    json!({"slot":slot.id}),
                    Some(obj.clone()),
                );
            }
        }
        let model_is_control: std::collections::HashSet<_> = rig
            .members()
            .filter(|m| m.control().is_some())
            .map(|m| m.target_id())
            .collect();
        for skin in &rig.skins {
            let obj = self.skeletal_object(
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
                None,
            );
            for entry in &skin.entries {
                self.edge(
                    &obj,
                    R::ReferenceTarget,
                    ObjectRef::new(
                        if model_is_control.contains(entry.target_id.as_str()) {
                            K::ControlShape
                        } else {
                            K::Mesh
                        },
                        &entry.target_id,
                    ),
                    &entry.placeholder_id,
                );
            }
        }
        for slot in &rig.slots {
            for member in &slot.members {
                match member {
                    zipzi_core::skeleton::SlotMember::Mesh { mesh_id, .. } => {
                        self.ref_edge(
                            &ObjectRef::new(K::Mesh, mesh_id),
                            R::RigParent,
                            K::Slot,
                            &slot.id,
                        );
                    }
                    zipzi_core::skeleton::SlotMember::Control { id, name, shape } => {
                        self.skeletal_object(
                            K::ControlShape,
                            id,
                            name,
                            json!({"weighted":shape.skinning.is_some()}),
                            Some(ObjectRef::new(K::Slot, &slot.id)),
                        );
                    }
                }
            }
        }
        for (order, c) in rig.constraints.iter().enumerate() {
            let obj = self.skeletal_object(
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
                None,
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
    fn skeletal_object(
        &mut self,
        kind: K,
        id: &str,
        name: &str,
        data: Value,
        parent: Option<ObjectRef>,
    ) -> ObjectRef {
        let obj = ObjectRef::new(kind, id);
        self.add(obj.clone(), name, data, None);
        if let Some(parent) = parent {
            self.edge(&obj, R::RigParent, parent, "");
        }
        obj
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use zipzi_core::skeleton::{BoneLocal, Inherit, Rig, RigConstraint};
    use zipzi_core::state::OwnedDocument;

    #[test]
    fn bone_preview_keeps_relations_and_refreshes_descendants_and_constraint_dependents() {
        let id = |n: u32| format!("00000000-0000-4000-8000-{n:012x}");
        let bone = |n, parent, x| Bone {
            id: id(n),
            name: format!("bone{n}"),
            parent_id: parent,
            length: 5.,
            inherit: Inherit::Normal,
            setup: BoneLocal {
                x,
                ..Default::default()
            },
        };
        let mut rig = Rig::new(
            id(7),
            id(2).into(),
            vec![
                bone(4, Some(id(3)), 3.),
                bone(3, Some(id(8)), 10.),
                bone(5, Some(id(8)), 0.),
                bone(8, None, 0.),
            ],
        );
        rig.constraints.push(RigConstraint {
            id: id(6),
            name: "aim at root".into(),
            target: id(3),
            bones: vec![id(5)],
            kind: ConstraintKind::Ik {
                scale_y: Default::default(),
            },
            globals: vec![],
            setup: Default::default(),
            skin_required: false,
        });
        let source = DocumentState::from_owned(OwnedDocument {
            id: id(1),
            rig: Some(rig),
            parts: vec![zipzi_core::Part {
                id: id(2),
                runtime_id: "rig".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
        .unwrap();
        let selected = ObjectRef::new(K::Bone, id(3));
        let initial = ObjectIndex::build(&source);
        let mut incremental = initial.clone();
        let patch = crate::PropertyPatch {
            scope: crate::PropertyScope::Object,
            expected: Default::default(),
            changes: [(
                crate::property::bone::Y.key,
                crate::PropertyValue::Float(8.),
            )]
            .into(),
        };
        assert!(patch.preserves_structure());
        let mut candidate = source.builder();
        let mut edited = source.bone(&selected.id).unwrap().clone();
        edited.setup.y = 8.;
        candidate.replace_bone(edited, None).unwrap();
        let candidate = candidate.freeze().unwrap().state;

        assert!(incremental.refresh_property_preview(
            &candidate,
            &selected,
            patch.affects_draw_groups()
        ));
        assert!(Arc::ptr_eq(&incremental.structure, &initial.structure));
        let full = ObjectIndex::build(&candidate);
        for bone_id in candidate.bone_order() {
            let object = ObjectRef::new(K::Bone, bone_id);
            let before = &initial.get(&object).unwrap().properties;
            let after = &incremental.get(&object).unwrap().properties;
            assert_eq!(
                before["setup_world"] == after["setup_world"],
                *bone_id == id(8)
            );
            assert_eq!(after, &full.get(&object).unwrap().properties);
        }
    }
}
