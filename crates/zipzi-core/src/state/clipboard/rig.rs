use super::*;
use crate::skeleton::{BoneWorld, PreparedRig, SkinEntry, SlotMember};

pub(super) struct BoneParent<'a> {
    id: &'a str,
    world: BoneWorld,
    source: &'a PreparedRig,
    order: &'a [String],
}

impl BoneParent<'_> {
    // Solvers can move a bone even when its unconstrained world matrix was
    // reproduced exactly. Check both poses for every selected descendant.
    pub(super) fn verify(
        &self,
        candidate: &DocumentState,
        map: &BTreeMap<String, String>,
    ) -> Result<(), Status> {
        let rig = candidate
            .prepared_rig()
            .map_err(Clone::clone)?
            .ok_or_else(|| Status::error("MISSING_BONE", self.id))?;
        let positions: HashMap<_, _> = candidate
            .bone_order()
            .iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        for (old, id) in self.order.iter().enumerate() {
            let Some(copy) = map.get(id) else {
                continue;
            };
            let Some(&new) = positions.get(copy) else {
                return Err(Status::error("MISSING_BONE", copy));
            };
            if !rig.bind_worlds()[new].matches_authoring_pose(self.source.bind_worlds()[old])
                || !rig.skin_bind()[new].matches_authoring_pose(self.source.skin_bind()[old])
                || !rig.setup_worlds()[new].matches_authoring_pose(self.source.setup_worlds()[old])
            {
                return Err(Status::error("BONE_SETUP_NOT_PRESERVED", id));
            }
        }
        Ok(())
    }
}

impl ObjectClipboard {
    pub(super) fn bone_parent<'a>(
        &'a self,
        builder: &DocumentBuilder,
        parent: &'a str,
    ) -> Result<BoneParent<'a>, Status> {
        let missing = || Status::error("MISSING_BONE", parent);
        builder.bone(parent).ok_or_else(missing)?;
        builder.authoring_unlocked(parent)?;
        let current = builder.preview()?;
        let slot = current
            .bone_order()
            .iter()
            .position(|id| id == parent)
            .ok_or_else(missing)?;
        let rig = current
            .prepared_rig()
            .map_err(Clone::clone)?
            .ok_or_else(missing)?;
        Ok(BoneParent {
            id: parent,
            world: rig.bind_worlds()[slot],
            source: self
                .source
                .prepared_rig()
                .map_err(Clone::clone)?
                .ok_or_else(missing)?,
            order: self.source.bone_order(),
        })
    }

    pub(super) fn copy_rig(
        &self,
        builder: &mut DocumentBuilder,
        target: Option<&BoneParent<'_>>,
        slot_parent: Option<&str>,
        map: &mut BTreeMap<String, String>,
        previous: &BTreeMap<String, String>,
        names: &mut Names<'_>,
        outcome: &mut PasteOutcome,
    ) -> Result<(), Status> {
        for (slot, record) in self.source.content.bones.ordered().enumerate() {
            let Some(copy) = map.get(&record.bone.id) else {
                continue;
            };
            let mut record = record.clone();
            record.bone.id = copy.clone();
            if let Some(anchor) = &mut record.bone.surface_anchor {
                anchor.transform_id = mapped(map, &anchor.transform_id);
            }
            record.part_id = mapped(map, record.part_id.as_str()).into();
            let root = record
                .bone
                .parent_id
                .as_ref()
                .is_none_or(|id| !map.contains_key(id));
            if let Some(target) = target.filter(|_| root) {
                record.bone.setup = target.source.bind_worlds()[slot]
                    .setup_under(Some(target.world), record.bone.inherit, record.bone.setup)
                    .ok_or_else(|| {
                        Status::error("BONE_SETUP_NOT_PRESERVED", &target.order[slot])
                    })?;
                if let Some(parent) = target.source.bone_tree().parent(slot) {
                    crate::state::bones::rebase_motion_space(
                        &mut record.bone,
                        target.source.bind_worlds()[parent],
                        target.world,
                    )?;
                }
                record.bone.parent_id = Some(target.id.to_owned());
            } else if let Some(parent) = &mut record.bone.parent_id {
                if !map.contains_key(parent) {
                    if builder.bone(parent).is_none() {
                        return Err(Status::error("MISSING_BONE", &*parent));
                    }
                    builder.authoring_unlocked(parent)?;
                }
                *parent = mapped(map, parent);
            }
            names.assign(record.part_id.as_str(), &mut record.bone.name);
            builder.put_bone_record(record);
        }
        // Allocate all placeholder and control IDs before reconnecting any
        // member, including timeline sources owned by another selected Slot.
        for slot in self.source.content.slots.ordered() {
            if !map.contains_key(&slot.id) {
                continue;
            }
            for p in &slot.placeholders {
                map.insert(p.id.clone(), new_id());
            }
            for member in &slot.members {
                if let SlotMember::Control { id, .. } = member {
                    map.insert(id.clone(), new_id());
                }
            }
        }
        for original in self.source.content.slots.ordered() {
            let Some(copy) = map.get(&original.id) else {
                continue;
            };
            let mut slot = original.clone();
            slot.id = copy.clone();
            slot.bone_id = slot_parent.map_or_else(|| mapped(map, &slot.bone_id), str::to_owned);
            if builder.bone(&slot.bone_id).is_none() {
                return Err(Status::error("MISSING_BONE", &slot.bone_id));
            }
            builder.authoring_unlocked(&slot.bone_id)?;
            names.assign(&slot.bone_id, &mut slot.name);
            for p in &mut slot.placeholders {
                p.id = map[&p.id].clone();
            }
            slot.setup_placeholder_id = slot.setup_placeholder_id.map(|id| map[&id].clone());
            for member in &mut slot.members {
                match member {
                    SlotMember::Mesh {
                        mesh_id,
                        timeline_source,
                        ..
                    } => {
                        *mesh_id = map[mesh_id].clone();
                        if let Some(src) = timeline_source {
                            *src = mapped(map, src);
                        }
                    }
                    SlotMember::Control { id, shape, .. } => {
                        *id = map[id].clone();
                        if let Some(weights) = &mut shape.skinning {
                            remap_weights(weights, map);
                        }
                    }
                }
            }
            builder.put_slot(slot);
        }
        let mut order = builder.content.skins.order().to_vec();
        let mut copied_skins = Vec::new();
        for source in self.source.content.skins.ordered() {
            let id = &source.skin.id;
            let remap_entry = |entry: &SkinEntry| -> SkinEntry {
                if !map.contains_key(&entry.slot_id) {
                    return entry.clone();
                }
                SkinEntry {
                    slot_id: map[&entry.slot_id].clone(),
                    placeholder_id: map[&entry.placeholder_id].clone(),
                    target_id: map[&entry.target_id].clone(),
                }
            };
            if let Some(copy) = map.get(id) {
                copied_skins.push(id.clone());
                let mut skin = source.clone();
                skin.skin.id = copy.clone();
                names.assign("skins", &mut skin.skin.name);
                skin.skin.entries = source.skin.entries.iter().map(remap_entry).collect();
                for bone in skin.bones.iter_mut().flatten() {
                    *bone = mapped(map, bone);
                }
                builder.put_skin(skin);
            }
            let entries: Vec<_> = source
                .skin
                .entries
                .iter()
                .filter(|e| map.contains_key(&e.slot_id))
                .map(remap_entry)
                .collect();
            let bones: Vec<_> = source
                .bones
                .iter()
                .flatten()
                .filter_map(|b| map.get(b).cloned())
                .collect();
            if entries.is_empty() && bones.is_empty() {
                continue;
            }
            builder.authoring_unlocked(id)?;
            let mut live = builder
                .content
                .skins
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))?;
            outcome.affected_skins.push(live.skin.name.clone());
            live.skin.entries.extend(entries);
            if !bones.is_empty() {
                live.bones.get_or_insert_with(Vec::new).extend(bones);
            }
            builder.put_skin(live);
        }
        if !copied_skins.is_empty() {
            insert_batch(&mut order, &copied_skins, map, previous, false);
            builder.reorder(RecordDomain::Skin, order)?;
        }
        Ok(())
    }
}
