//! Drawing groups are independent of the Part organization hierarchy.
use crate::Status;
use std::collections::{HashMap, HashSet};
use zipzi_core::SceneTrackEvaluation;

pub use zipzi_contract::document::DrawOrderGroup;

/// Quantize sampled priorities while keeping authored integers exact, including negative values.
pub(crate) fn sampled_order(value: f32) -> i32 {
    let adjusted = if value.fract() == 0.0 {
        value
    } else {
        value + 0.001
    };
    adjusted.clamp(-2147483648.0, 2147483520.0) as i32
}

pub(crate) trait DrawingModel {
    fn get_part(&self, id: &str) -> Option<&crate::Part>;
    fn get_mesh(&self, id: &str) -> Option<&crate::Mesh>;
    fn mesh_order(&self) -> &[String];
}
impl DrawingModel for crate::model_validation::Model<'_> {
    fn get_part(&self, id: &str) -> Option<&crate::Part> {
        self.get_part(id)
    }
    fn get_mesh(&self, id: &str) -> Option<&crate::Mesh> {
        self.get_mesh(id)
    }
    fn mesh_order(&self) -> &[String] {
        self.mesh_order()
    }
}
pub(crate) fn validate_groups(
    doc: &impl DrawingModel,
    groups: &[DrawOrderGroup],
) -> Result<Vec<DrawOrderGroup>, Status> {
    let fail = |message| Status::error("INVALID_DRAW_GROUP", message);
    let mut owners = HashMap::new();
    let mut items = HashSet::new();
    for (i, group) in groups.iter().enumerate() {
        if (!group.owner.is_empty() && doc.get_part(&group.owner).is_none())
            || owners.insert(group.owner.as_str(), i).is_some()
            || group.min_order < -32768
            || group.max_order > 32767
            || group.min_order > group.max_order
        {
            return Err(fail(format!(
                "Invalid group owner or range: {}",
                group.owner
            )));
        }
        for id in &group.items {
            if (doc.get_mesh(id).is_none() && doc.get_part(id).is_none())
                || !items.insert(id.as_str())
            {
                return Err(fail(format!("Missing or repeated drawing object: {id}")));
            }
        }
    }
    if !owners.contains_key("")
        || doc
            .mesh_order()
            .iter()
            .any(|id| !items.contains(id.as_str()))
    {
        return Err(fail("Missing root or mesh in drawing groups".into()));
    }
    for id in &items {
        if doc.get_part(id).is_some() && !owners.contains_key(id) {
            return Err(fail(format!("Part {id} has no child drawing group")));
        }
    }
    // Canonical parent-first order, rejecting detached groups and cycles.
    let mut order = vec![owners[""]];
    let mut visited = HashSet::from([owners[""]]);
    let mut cursor = 0;
    while cursor < order.len() {
        for id in &groups[order[cursor]].items {
            if let Some(&child) = owners.get(id.as_str()) {
                if !visited.insert(child) {
                    return Err(fail(format!("Drawing group cycle: {id}")));
                }
                order.push(child);
            }
        }
        cursor += 1;
    }
    if order.len() != groups.len() {
        return Err(fail("Detached drawing groups or cycle".into()));
    }
    Ok(order.into_iter().map(|i| groups[i].clone()).collect())
}

/// Existing documents derive groups from Parts; imports retain explicit groups.
/// Expand stored bounds when edits introduce orders outside the source range.
pub fn resolved_groups(doc: &impl crate::evaluation::EvaluationModel) -> Vec<DrawOrderGroup> {
    let mut groups = if let Some(groups) = doc.draw_order_groups() {
        groups.to_vec()
    } else {
        let parts = doc.sorted_parts();
        let mut children: HashMap<&str, Vec<String>> = HashMap::new();
        for id in doc.mesh_order() {
            children
                .entry(&doc.get_mesh(id).unwrap().part_id)
                .or_default()
                .push(id.clone());
        }
        for id in &parts {
            children
                .entry(&doc.get_part(id).unwrap().parent_id)
                .or_default()
                .push(id.clone());
        }
        std::iter::once(String::new())
            .chain(parts)
            .map(|owner| {
                let items = children.remove(owner.as_str()).unwrap_or_default();
                DrawOrderGroup {
                    owner,
                    items,
                    min_order: 0,
                    max_order: 0,
                }
            })
            .collect()
    };
    let mesh_slots: HashMap<&str, usize> = doc
        .mesh_order()
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let mut slot_bounds = HashMap::<&str, (i32, i32)>::new();
    let mut attached = HashSet::new();
    if let Some(rig) = doc.rig() {
        attached.extend(rig.members().filter_map(|member| member.mesh_id()));
        let mut owners = HashMap::new();
        for slot in &rig.slots {
            if let Some(owner) = rig.bone_part(&slot.bone_id) {
                owners.insert(slot.id.as_str(), owner);
                let bounds = slot_bounds
                    .entry(owner)
                    .or_insert((slot.draw_order, slot.draw_order));
                bounds.0 = bounds.0.min(slot.draw_order);
                bounds.1 = bounds.1.max(slot.draw_order);
            }
        }
        for motion in doc.skeletal_motions() {
            for key in &motion.channels.draw_order.keys {
                for (id, value) in &key.values {
                    if let Some(bounds) = owners
                        .get(id.as_str())
                        .and_then(|owner| slot_bounds.get_mut(owner))
                    {
                        bounds.0 = bounds.0.min(*value);
                        bounds.1 = bounds.1.max(*value);
                    }
                }
            }
        }
    }
    let mut mesh_bounds = HashMap::<&str, (i32, i32)>::new();
    for motion in doc.skeletal_motions() {
        for key in &motion.channels.draw_order.keys {
            for (id, &value) in &key.mesh_values {
                let bounds = mesh_bounds.entry(id).or_insert((value, value));
                bounds.0 = bounds.0.min(value);
                bounds.1 = bounds.1.max(value);
            }
        }
    }
    for group in &mut groups {
        let mut lo = group.min_order as f32;
        let mut hi = group.max_order as f32;
        if let Some(&(min, max)) = slot_bounds.get(group.owner.as_str()) {
            lo = lo.min(min as f32);
            hi = hi.max(max as f32);
        }
        for id in &group.items {
            let mut add = |value: f32| {
                lo = lo.min(value);
                hi = hi.max(value);
            };
            if attached.contains(id.as_str()) {
                continue;
            }
            if let Some(mesh) = doc.get_mesh(id) {
                let base = mesh.draw_order.unwrap_or(mesh_slots[id.as_str()] as f32);
                add(base);
                if let Some(&(min, max)) = mesh_bounds.get(id.as_str()) {
                    add(min as f32);
                    add(max as f32);
                }
                if let Some(binding) = doc.binding_for_mesh(id) {
                    for form in &binding.keyforms {
                        add(form.draw_order.unwrap_or(base));
                    }
                }
            } else {
                add(doc.get_part(id).unwrap().draw_order);
                if let Some(binding) = doc.binding_for_scene(id) {
                    for form in binding.track.samples() {
                        add(form.draw_order);
                    }
                }
            }
        }
        group.min_order = lo.floor() as i32;
        group.max_order = hi.ceil() as i32;
    }
    groups
}

pub fn descendant_counts(groups: &[DrawOrderGroup]) -> HashMap<&str, usize> {
    let mut totals = HashMap::new();
    for group in groups.iter().rev() {
        let count = group
            .items
            .iter()
            .map(|id| totals.get(id.as_str()).copied().unwrap_or(1))
            .sum();
        totals.insert(group.owner.as_str(), count);
    }
    totals
}

pub fn descendant_counts_with_offscreens<'a>(
    doc: &'a impl crate::evaluation::EvaluationModel,
    groups: &'a [DrawOrderGroup],
) -> HashMap<&'a str, usize> {
    let mut totals = HashMap::new();
    for group in groups.iter().rev() {
        let count = group
            .items
            .iter()
            .map(|id| {
                let base = totals.get(id.as_str()).copied().unwrap_or(1);
                let os_count = if doc.offscreen_for_part(id).is_some() {
                    1
                } else {
                    0
                };
                base + os_count
            })
            .sum();
        totals.insert(group.owner.as_str(), count);
    }
    totals
}
