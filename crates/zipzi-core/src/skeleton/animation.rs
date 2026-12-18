use super::*;
use crate::{evaluation::EvaluationModel, Status};
use std::collections::{HashMap, HashSet};

fn invalid(detail: &str) -> Status {
    Status::error("INVALID_SKELETAL_CLIP", detail)
}

pub(crate) fn times(times: impl Iterator<Item = f32>) -> Result<f32, Status> {
    let mut last = 0.;
    for time in times {
        if !time.is_finite() || time < last {
            return Err(invalid("Keys must have ordered nonnegative times"));
        }
        last = time;
    }
    Ok(last)
}

pub fn curve_duration(curve: &ScalarCurve) -> Result<f32, Status> {
    let mut last = times(std::iter::once(curve.initial.time))?;
    if !curve.initial.value.is_finite() {
        return Err(invalid("Invalid initial value"));
    }
    for seg in curve.segments.iter() {
        let end = seg.end;
        if !end.time.is_finite() || end.time < last || !end.value.is_finite() {
            return Err(invalid("Invalid curve segment"));
        }
        if let Some(controls) = &seg.spine_bezier {
            if seg.stepped
                || !seg.interior.is_empty()
                || controls
                    .iter()
                    .any(|p| !p.time.is_finite() || !p.value.is_finite())
            {
                return Err(invalid("Invalid Spine Bezier controls"));
            }
        }
        if seg
            .interior
            .iter()
            .any(|p| !p.time.is_finite() || !p.value.is_finite())
        {
            return Err(invalid("Invalid curve sample"));
        }
        last = end.time;
    }
    Ok(last)
}

pub(crate) fn validate_clips(
    doc: &impl EvaluationModel,
    rig: Option<&Skeleton>,
) -> Result<(), Status> {
    let mut names = HashSet::new();
    let clips = doc.skeletal_motions().map(|motion| {
        if !names.insert(&motion.binding_name) {
            return Err(invalid("Invalid motion binding identity"));
        }
        Ok(motion.channels.as_ref())
    });
    validate_timelines(
        clips,
        rig,
        |id| doc.get_mesh(id),
        |id| doc.get_transform(id),
    )
}

pub(crate) fn validate_timelines<'a, 'b>(
    clips: impl Iterator<Item = Result<&'a SkeletalChannels, Status>>,
    rig: Option<&Skeleton>,
    get_mesh: impl Fn(&str) -> Option<&'b crate::Mesh>,
    get_transform: impl Fn(&str) -> Option<&'b crate::Transform>,
) -> Result<(), Status> {
    let bones: HashSet<_> = rig
        .into_iter()
        .flat_map(|r| &r.bones)
        .map(|b| &b.id)
        .collect();
    let slots: HashMap<_, _> = rig
        .into_iter()
        .flat_map(|r| &r.slots)
        .map(|s| (&s.id, s))
        .collect();
    let attachments: HashMap<_, _> = rig
        .into_iter()
        .flat_map(Skeleton::members)
        .map(|m| (m.target_id(), m))
        .collect();
    for clip in clips {
        let clip = clip?;
        if rig.is_none()
            && (!clip.scalars.is_empty()
                || !clip.attachments.is_empty()
                || !clip.physics_resets.is_empty()
                || clip.draw_order.keys.iter().any(|k| !k.values.is_empty()))
        {
            return Err(Status::error(
                "MISSING_RIG",
                "Skeletal motion requires a skeleton",
            ));
        }
        let mut channels = HashSet::new();
        for t in &clip.scalars {
            let valid = match t.channel {
                Channel::Bone(_) => bones.contains(&t.target),
                Channel::Constraint(_) => {
                    rig.is_some_and(|r| r.constraints.iter().any(|c| c.id == t.target))
                }
                _ => slots.contains_key(&t.target),
            };
            if !valid || !channels.insert((&t.target, t.channel)) {
                return Err(invalid("Invalid or overlapping timeline target"));
            }
            curve_duration(&t.curve)?;
        }
        let mut seen = HashSet::new();
        for t in &clip.attachments {
            let slot = slots
                .get(&t.slot)
                .ok_or_else(|| invalid("Unknown attachment timeline slot"))?;
            if !seen.insert(&t.slot)
                || t.keys
                    .iter()
                    .filter_map(|k| k.placeholder_id.as_ref())
                    .any(|id| !slot.placeholders.iter().any(|p| p.id == *id))
            {
                return Err(invalid("Invalid attachment track"));
            }
            times(t.keys.iter().map(|k| k.time))?;
        }
        for (id, track) in &clip.physics_resets {
            if !rig.is_some_and(|r| {
                r.constraints
                    .iter()
                    .any(|c| c.id == *id && matches!(c.kind, ConstraintKind::Physics(_)))
            }) {
                return Err(invalid("Invalid physics reset target"));
            }
            times(track.keys.iter().map(|key| key.time))?;
        }
        times(clip.draw_order.keys.iter().map(|k| k.time))?;
        for k in &clip.draw_order.keys {
            if k.values.keys().any(|id| !slots.contains_key(id)) {
                return Err(invalid("Unknown draw order slot"));
            }
            if k.mesh_values
                .keys()
                .any(|id| get_mesh(id).is_none() || attachments.contains_key(id.as_str()))
            {
                return Err(invalid("Draw order target must be an independent Mesh"));
            }
        }
        for (id, track) in &clip.sequences {
            if !attachments.contains_key(id.as_str())
                && get_mesh(id).is_none_or(|m| m.sequence.is_none())
            {
                return Err(invalid("Unknown sequence target"));
            }
            times(track.keys.iter().map(|k| k.time))?;
            if track
                .keys
                .iter()
                .any(|k| k.delay < 0. || !k.delay.is_finite())
            {
                return Err(invalid("Invalid sequence delay"));
            }
        }
        for (id, track) in &clip.warps {
            let warp = get_transform(id)
                .and_then(|t| t.warp())
                .ok_or_else(|| Status::error("INVALID_WARP_TARGET", id))?;
            times(track.keys.iter().map(|k| k.time))?;
            if track.keys.windows(2).any(|w| w[0].time >= w[1].time) {
                return Err(invalid("Duplicate warp key time"));
            }
            for k in &track.keys {
                if (k.rows, k.columns) != (warp.rows, warp.columns)
                    || k.offsets.len() != warp.points.len()
                    || k.offsets
                        .iter()
                        .any(|v| !v.x.is_finite() || !v.y.is_finite())
                {
                    return Err(Status::error("INCOMPATIBLE_WARP_LAYOUT", &k.id));
                }
                if let Some(b) = &k.bezier {
                    b.validate().into_result()?;
                }
            }
        }
        for (id, track) in &clip.deforms {
            let keys = &track.keys;
            let mesh = get_mesh(id).ok_or_else(|| invalid("Unknown mesh deform target"))?;
            validate_mesh_deform_keys(mesh, keys)?;
        }
        for (id, track) in &clip.source_deforms {
            let keys = &track.keys;
            let a = attachments
                .get(id.as_str())
                .ok_or_else(|| invalid("Unknown deform target"))?;
            let points = if let Some(control) = a.control() {
                control.deform_point_count()
            } else {
                let mesh = get_mesh(id).ok_or_else(|| invalid("Missing deform target"))?;
                mesh.skinning
                    .as_ref()
                    .map_or(mesh.vertex_ids.len(), |s| s.influence_count())
            };
            let count = 2 * points;
            times(keys.iter().map(|k| k.time))?;
            for (i, k) in keys.iter().enumerate() {
                if k.vertex_offsets.is_some()
                    || k.influence_offsets.is_some()
                    || k.offset
                        .checked_add(k.values.len())
                        .is_none_or(|v| v > count)
                    || !k.values.iter().all(|v| v.is_finite())
                {
                    return Err(invalid("Invalid deform range"));
                }
                if let Some(c) = &k.interpolation {
                    if c.initial.time != k.time
                        || keys.get(i + 1).map(|v| v.time) != Some(curve_duration(c)?)
                    {
                        return Err(invalid("Invalid deform interpolation interval"));
                    }
                }
            }
        }
    }
    Ok(())
}

fn validate_mesh_deform_keys(mesh: &crate::Mesh, keys: &[DeformKey]) -> Result<(), Status> {
    times(keys.iter().map(|key| key.time))?;
    if keys.is_empty() || keys.windows(2).any(|pair| pair[0].time == pair[1].time) {
        return Err(invalid("Mesh deform tracks require ordered distinct keys"));
    }
    let vertices: HashSet<_> = mesh.vertex_ids.iter().copied().collect();
    let influences: HashSet<_> = mesh
        .skinning
        .iter()
        .flat_map(|skin| skin.vertices.iter())
        .flat_map(|vertex| {
            vertex
                .influences
                .iter()
                .map(|influence| (vertex.vertex_id, influence.id))
        })
        .collect();
    for key in keys {
        if key.offset != 0 || !key.values.is_empty() || key.interpolation.is_some() {
            return Err(invalid("Invalid Mesh deform payload"));
        }
        match (&mesh.skinning, &key.vertex_offsets, &key.influence_offsets) {
            (None, Some(offsets), None) => validate_offsets(
                offsets
                    .iter()
                    .map(|offset| (offset.vertex_id, offset.offset)),
                &vertices,
                "MISSING_DEFORM_VERTEX",
                &mesh.id,
            )?,
            (Some(_), None, Some(offsets)) => validate_offsets(
                offsets
                    .iter()
                    .map(|offset| ((offset.vertex_id, offset.influence_id), offset.offset)),
                &influences,
                "MISSING_DEFORM_INFLUENCE",
                &mesh.id,
            )?,
            _ => return Err(invalid("Mesh deform keys must match the Mesh binding")),
        }
    }
    Ok(())
}

fn validate_offsets<K: Copy + Ord + std::hash::Hash + std::fmt::Debug>(
    offsets: impl Iterator<Item = (K, crate::Vec2)>,
    targets: &HashSet<K>,
    missing: &str,
    mesh: &str,
) -> Result<(), Status> {
    let mut previous = None;
    for (target, offset) in offsets {
        if previous.is_some_and(|id| id >= target) {
            return Err(invalid("Mesh deform offsets must be ordered and distinct"));
        }
        if !targets.contains(&target) {
            return Err(Status::error(missing, format!("{mesh}: {target:?}")));
        }
        if !offset.x.is_finite() || !offset.y.is_finite() {
            return Err(invalid("Non-finite Mesh deform offset"));
        }
        previous = Some(target);
    }
    Ok(())
}
