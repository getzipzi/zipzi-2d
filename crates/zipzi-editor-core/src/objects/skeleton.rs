//! Stable identities and relationships shared by the Modeling tree and inspector.
use super::{ObjectIndex, ObjectKind as K, ObjectRef, RelationKind as R};
use serde_json::{Value, json};
use zipzi_core::skeleton::{Bone, BoneWorld, Skeleton};

pub(super) fn bone_properties(bone: &Bone, part: &str, world: Option<&BoneWorld>) -> Value {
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

impl ObjectIndex {
    pub(super) fn add_skeleton(&mut self, rig: &Skeleton) {
        let first = self.objects.len();
        for b in &rig.bones {
            let bone = ObjectRef::new(K::Bone, &b.id);
            self.add(bone.clone(), &b.name, None);
            if let Some(part) = rig.bone_part(&b.id) {
                self.ref_edge(&bone, R::PartOwner, K::Part, part);
            }
        }
        std::sync::Arc::make_mut(&mut self.structure).bone_slots = first..self.objects.len();
        for slot in &rig.slots {
            self.add(ObjectRef::new(K::Slot, &slot.id), &slot.name, None);
            for p in &slot.placeholders {
                self.add(ObjectRef::new(K::Placeholder, &p.id), &p.name, None);
            }
        }
        for skin in &rig.skins {
            self.add(ObjectRef::new(K::Skin, &skin.id), &skin.name, None);
        }
        for member in rig.members() {
            if member.control().is_some() {
                let control = ObjectRef::new(K::ControlShape, member.target_id());
                self.add(control, member.name(), None);
            }
        }
        for c in &rig.constraints {
            self.add(ObjectRef::new(K::RigConstraint, &c.id), &c.name, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use zipzi_core::skeleton::{BoneLocal, ConstraintKind, Inherit, RigConstraint, Skeleton};
    use zipzi_core::state::{DocumentState, OwnedDocument, skeletal_records_from_import};

    #[test]
    fn bone_preview_keeps_relations_and_refreshes_descendants_and_constraint_dependents() {
        let id = |n: u32| format!("00000000-0000-4000-8000-{n:012x}");
        let bone = |n, parent, x| Bone {
            id: id(n),
            name: format!("bone{n}"),
            parent_id: (Option::<String>::from(parent)).map(zipzi_core::SpaceParentId::Bone),
            length: 5.,
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            setup: BoneLocal {
                x,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut skeleton = Skeleton {
            bones: vec![
                bone(4, Some(id(3)), 3.),
                bone(3, Some(id(8)), 10.),
                bone(5, Some(id(8)), 0.),
                bone(8, None, 0.),
            ],
            ..Default::default()
        };
        skeleton.constraints.push(RigConstraint {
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
            legacy_spine_42: false,
        });
        let source = DocumentState::from_owned(OwnedDocument {
            id: id(1),
            skeletal: skeletal_records_from_import(id(2).into(), skeleton).unwrap(),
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
                crate::PropertyValue::Double(8.),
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
            let before = initial.details_json(&source, &object).unwrap();
            let after = incremental.details_json(&candidate, &object).unwrap();
            assert_eq!(
                before["setup_world"] == after["setup_world"],
                *bone_id == id(8)
            );
            assert_eq!(after, full.details_json(&candidate, &object).unwrap());
        }
    }
}
