//! Project the evaluated skeletal solution onto stable authoring IDs.
use std::collections::{HashMap, HashSet};

use serde::Serialize;
use zipzi_contract::observation::BoneSelection;
use zipzi_core::{
    evaluation::EvaluatedRigPose,
    skeleton::{BoneLocal, BoneWorld},
    state::DocumentState,
    Status,
};

#[derive(Debug, Serialize)]
pub struct ObservedBone<'a> {
    pub bone_id: &'a str,
    pub parent_id: Option<&'a zipzi_core::SpaceParentId>,
    pub capabilities: zipzi_core::skeleton::BoneCapabilities,
    pub name: &'a str,
    pub local_before_constraints: BoneLocal,
    pub world: BoneWorld,
    pub tip: [f64; 2],
    pub active: bool,
    pub directly_constrained: bool,
    pub hidden: bool,
}

pub fn sample<'a>(
    document: &'a DocumentState,
    pose: &EvaluatedRigPose,
    selection: &BoneSelection,
) -> Result<Vec<ObservedBone<'a>>, Status> {
    let rig = document.rig();
    let bones = rig.map_or(&[][..], |r| r.bones.as_slice());
    let mut selected = HashSet::new();
    if let Some(ids) = &selection.ids {
        if ids.len() > 4096 {
            return Err(Status::error("RESOURCE_LIMIT", "Too many bone selectors"));
        }
        let mut children = HashMap::<&str, Vec<&str>>::new();
        if selection.include_descendants {
            for bone in bones {
                if let Some(parent) = &bone.parent_id {
                    children.entry(parent.as_str()).or_default().push(&bone.id);
                }
            }
            for id in document.transform_order() {
                if let Some(parent) = document.transform(id).and_then(|t| t.parent_id.as_ref()) {
                    children.entry(parent.as_str()).or_default().push(id);
                }
            }
        }
        let mut pending = Vec::new();
        for id in ids {
            if document.bone_record(id).is_none() {
                return Err(Status::error("MISSING_BONE", id));
            }
            pending.push(id.as_str());
        }
        while let Some(id) = pending.pop() {
            if selected.insert(id) {
                if let Some(next) = children.get(id) {
                    pending.extend(next.iter().copied());
                }
            }
        }
    }
    let count = if selection.ids.is_none() {
        bones.len()
    } else {
        bones
            .iter()
            .filter(|b| selected.contains(b.id.as_str()))
            .count()
    };
    if count > 4096 {
        return Err(Status::error(
            "RESOURCE_LIMIT",
            "Bone selection exceeds 4096 results",
        ));
    }
    if pose.worlds.len() != bones.len()
        || pose.active.len() != bones.len()
        || pose.locals.len() != bones.len()
        || pose.constraint_effects.len() != bones.len()
    {
        return Err(Status::error(
            "INVALID_RIG_POSE",
            "Pose does not match the sampled skeleton",
        ));
    }
    bones
        .iter()
        .enumerate()
        .filter(|(_, b)| selection.ids.is_none() || selected.contains(b.id.as_str()))
        .map(|(i, b)| {
            Ok(ObservedBone {
                bone_id: &b.id,
                parent_id: b.parent_id.as_ref(),
                capabilities: document.bone_capabilities(&b.id)?,
                name: &b.name,
                local_before_constraints: pose.locals[i],
                world: pose.worlds[i],
                tip: pose.worlds[i].point([f64::from(b.length), 0.]),
                active: pose.active[i],
                directly_constrained: pose.constraint_effects[i].active,
                hidden: rig
                    .and_then(|r| r.bone_display.get(&b.id))
                    .is_some_and(|d| d.hidden),
            })
        })
        .collect()
}

pub fn bounds(bones: &[ObservedBone<'_>]) -> Option<[f64; 4]> {
    bones
        .iter()
        .flat_map(|b| [b.world.origin, b.tip])
        .map(|[x, y]| [x, y, x, y])
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
}

pub fn hits(
    bones: &[ObservedBone<'_>],
    [x, y]: [f64; 2],
    radius: f64,
) -> Vec<zipzi_contract::spatial::BoneHit> {
    let mut hits: Vec<_> = bones
        .iter()
        .filter_map(|b| {
            let [ox, oy] = b.world.origin;
            let dx = b.tip[0] - ox;
            let dy = b.tip[1] - oy;
            let length = dx.hypot(dy);
            let closest = if length == 0. {
                [ox, oy]
            } else {
                let (ux, uy) = (dx / length, dy / length);
                let along = ((x - ox) * ux + (y - oy) * uy).clamp(0., length);
                [ox + ux * along, oy + uy * along]
            };
            let distance = (x - closest[0]).hypot(y - closest[1]);
            (distance <= radius).then(|| zipzi_contract::spatial::BoneHit {
                bone_id: b.bone_id.to_owned(),
                closest,
                distance,
            })
        })
        .collect();
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    hits
}
