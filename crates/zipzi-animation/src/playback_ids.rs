//! External import UUIDs are source-local. Runtime keys use the authored Spine addresses.
use crate::playback::ModelInput;
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};
use zipzi_contract::{
    model::{SpaceParentId, Status},
    skeleton::*,
};
use zipzi_core::state::DocumentState;

fn key(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|p| p.replace('%', "%25").replace('/', "%2F"))
        .collect::<Vec<_>>()
        .join("/")
}

fn remap<T>(table: &mut BTreeMap<String, T>, ids: &BTreeMap<String, String>) {
    *table = std::mem::take(table)
        .into_iter()
        .map(|(k, v)| (ids[&k].clone(), v))
        .collect();
}
fn weights(skin: &mut MeshSkinning, ids: &BTreeMap<String, String>) {
    for vertex in &mut skin.vertices {
        for influence in &mut vertex.influences {
            influence.bind.bone_id = ids[&influence.bind.bone_id].clone();
        }
    }
}
/// Returns the source texture IDs in the same order as the resulting runtime table.
pub fn identify_spine(
    input: &mut ModelInput,
    doc: &DocumentState,
    namespace: &str,
    aliases: &BTreeMap<String, String>,
) -> Result<Vec<String>, Status> {
    let mut ids = BTreeMap::new();
    let mut used = HashSet::new();
    let mut add = |id: &str, parts: &[&str]| {
        let address = key(parts);
        let name = aliases.get(&address).unwrap_or(&address);
        let value = format!("{namespace}/{name}");
        if name.is_empty() || !used.insert(value.clone()) {
            return Err(Status::error("DUPLICATE_RUNTIME_ID", value));
        }
        ids.insert(id.to_owned(), value);
        Ok(())
    };
    input.namespace = namespace.to_owned();
    let rig = &mut input.rig;
    for part in &input.controls.parts {
        add(&part.id, &["part", &part.name])?;
    }
    for b in &rig.bones {
        add(&b.id, &["bone", &b.name])?;
    }
    for c in &rig.constraints {
        let kind = match c.kind {
            ConstraintKind::Ik { .. } => "ik",
            ConstraintKind::Transform { .. } => "transform",
            ConstraintKind::Path { .. } => "path",
            ConstraintKind::Physics(_) => "physics",
            ConstraintKind::Slider { .. } => "slider",
            ConstraintKind::Function { .. } => return Err(super::unsupported(&c.name)),
        };
        add(&c.id, &["constraint", kind, &c.name])?;
    }
    for s in &rig.slots {
        add(&s.id, &["slot", &s.name])?;
        for p in &s.placeholders {
            add(&p.id, &["choice", &s.name, &p.name])?;
        }
    }
    for skin in &rig.skins {
        add(&skin.id, &["skin", &skin.name])?;
        for entry in &skin.entries {
            let slot = rig
                .slots
                .iter()
                .find(|s| s.id == entry.slot_id)
                .expect("validated slot");
            let choice = slot
                .placeholders
                .iter()
                .find(|p| p.id == entry.placeholder_id)
                .expect("validated placeholder");
            add(
                &entry.target_id,
                &["attachment", &skin.name, &slot.name, &choice.name],
            )?;
        }
    }
    for m in &input.motions {
        add(&m.id, &["motion", &m.name])?;
    }
    for g in doc.motion_groups() {
        add(&g.id, &["group", &g.name])?;
    }
    let mut references: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in &input.meshes {
        let m = &item.mesh;
        if !ids.contains_key(&m.id) {
            let name = format!("{namespace}/mesh/{}", key(&[&m.name]));
            if !used.insert(name.clone()) {
                return Err(Status::error("DUPLICATE_RUNTIME_ID", name));
            }
            ids.insert(m.id.clone(), name);
        }
        let name = &ids[&m.id];
        references
            .entry(m.texture_asset_id.as_str().to_owned())
            .or_default()
            .push(format!("{name}/texture"));
        if let Some(sequence) = &m.sequence {
            for (i, f) in sequence.frames.iter().enumerate() {
                references
                    .entry(f.asset.clone())
                    .or_default()
                    .push(format!("{name}/image/{i}"));
            }
        }
    }
    let mut source = std::mem::take(&mut input.textures);
    for id in &source {
        let asset = doc
            .asset(id)
            .ok_or_else(|| Status::error("MISSING_TEXTURE", id))?;
        let value = references
            .get(id)
            .and_then(|v| v.iter().min())
            .cloned()
            .unwrap_or_else(|| format!("{namespace}/asset/{}", key(&[&asset.name])));
        if !used.insert(value.clone()) {
            return Err(Status::error("DUPLICATE_RUNTIME_ID", value));
        }
        ids.insert(id.clone(), value);
    }
    source.sort_by_key(|id| &ids[id]);
    input.textures = source.iter().map(|id| ids[id].clone()).collect();
    let map = |id: &mut String| *id = ids[id].clone();
    for b in &mut rig.bones {
        map(&mut b.id);
        if let Some(parent) = &mut b.parent_id {
            let SpaceParentId::Bone(id) = parent else {
                return Err(super::unsupported(&b.name));
            };
            map(id);
        }
        b.original_shape = None;
    }
    for c in &mut rig.constraints {
        map(&mut c.id);
        map(&mut c.target);
        if let ConstraintKind::Slider {
            source: SliderSource::Bone { bone, .. },
            ..
        } = &mut c.kind
        {
            map(bone)
        }
        c.bones.iter_mut().for_each(map);
    }
    for s in &mut rig.slots {
        map(&mut s.id);
        map(&mut s.bone_id);
        if let Some(id) = &mut s.setup_placeholder_id {
            map(id)
        }
        for p in &mut s.placeholders {
            map(&mut p.id);
        }
        for m in &mut s.members {
            match m {
                SlotMember::Mesh {
                    mesh_id,
                    timeline_source,
                    ..
                } => {
                    map(mesh_id);
                    if let Some(id) = timeline_source {
                        map(id)
                    }
                }
                SlotMember::Control { id, shape, .. } => {
                    map(id);
                    if let Some(skin) = &mut shape.skinning {
                        weights(skin, &ids)
                    }
                    if let ControlKind::Clipping {
                        end_slot: Some(id), ..
                    } = &mut shape.kind
                    {
                        map(id)
                    }
                }
            }
        }
    }
    for skin in &mut rig.skins {
        map(&mut skin.id);
        for e in &mut skin.entries {
            map(&mut e.slot_id);
            map(&mut e.placeholder_id);
            map(&mut e.target_id);
        }
    }
    remap(&mut rig.skin_bones, &ids);
    remap(&mut rig.skin_constraints, &ids);
    for v in rig
        .skin_bones
        .values_mut()
        .chain(rig.skin_constraints.values_mut())
    {
        v.iter_mut().for_each(map);
    }
    rig.skin_required.iter_mut().for_each(map);
    rig.setup_skins.iter_mut().for_each(map);
    if let Some(id) = &mut rig.default_skin_id {
        map(id)
    }
    for part in &mut input.controls.parts {
        map(&mut part.id);
        if !part.parent_id.is_empty() {
            map(&mut part.parent_id);
        }
    }
    for id in &mut input.controls.group_parts {
        if !id.is_empty() {
            map(id);
        }
    }
    remap(&mut rig.bone_parts, &ids);
    for part in rig.bone_parts.values_mut() {
        *part = ids[part.as_str()].clone().into();
    }
    rig.bone_display.clear();
    for item in &mut input.meshes {
        let m = &mut item.mesh;
        map(&mut m.id);
        m.runtime_id = m.id.clone();
        if !m.part_id.is_empty() {
            map(&mut m.part_id);
        }
        m.texture_asset_id.remap(&ids);
        if let Some(s) = &mut m.sequence {
            for f in &mut s.frames {
                map(&mut f.asset)
            }
        }
        if let Some(skin) = &mut m.skinning {
            weights(Arc::make_mut(skin), &ids)
        }
        if let Some(SpaceParentId::Bone(b)) = &mut m.parent_id {
            map(b)
        }
    }
    for m in &mut input.motions {
        map(&mut m.id);
        for (i, e) in m.events.iter_mut().enumerate() {
            e.id = format!("{}/event/{i}", m.id);
        }
        let data = Arc::make_mut(&mut m.channels);
        for t in &mut data.scalars {
            map(&mut t.target);
        }
        for a in &mut data.attachments {
            map(&mut a.slot);
            for k in &mut a.keys {
                if let Some(id) = &mut k.placeholder_id {
                    map(id)
                }
            }
        }
        for k in &mut data.draw_order.keys {
            remap(&mut k.values, &ids);
            remap(&mut k.mesh_values, &ids);
        }
        remap(&mut data.sequences, &ids);
        remap(&mut data.source_deforms, &ids);
        remap(&mut data.deforms, &ids);
        remap(&mut data.physics_resets, &ids);
        data.assign_timeline_ids(true, String::new);
    }
    // Registration order is meaningful only among occurrences of the same
    // clip in the same group. Other clips can be added or reordered freely.
    for (group, _) in &mut input.metadata.groups {
        map(group);
    }
    for area in input.metadata.hit_areas.iter_mut().flatten() {
        if let zipzi_contract::document::ModelTargetRef::Resolved { object_id } = &mut area.target {
            map(object_id);
        }
    }
    let mut occurrences = BTreeMap::new();
    for (group, r) in &mut input.registrations {
        if let Some(id) = group {
            map(id)
        }
        map(&mut r.clip_id);
        let i = occurrences
            .entry((group.as_deref(), r.clip_id.as_str()))
            .or_insert(0usize);
        r.id = match group.as_deref() {
            Some(id) => format!("{}/registration/{}/{i}", r.clip_id, key(&[id])),
            None => format!("{}/registration/{i}", r.clip_id),
        };
        *i += 1;
    }
    Ok(source)
}
