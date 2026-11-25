use super::*;
use crate::{evaluation::EvaluationModel, Status};
use std::collections::{HashMap, HashSet};

fn invalid(detail: &str) -> Status {
    Status::error("INVALID_SKELETAL_CLIP", detail)
}

fn times(times: impl Iterator<Item = f32>) -> Result<f32, Status> {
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

pub(crate) fn validate_clips(doc: &impl EvaluationModel, rig: &Rig) -> Result<(), Status> {
    let bones: HashSet<_> = rig.bones.iter().map(|b| &b.id).collect();
    let slots: HashMap<_, _> = rig.slots.iter().map(|s| (&s.id, s)).collect();
    let attachments: HashMap<_, _> = rig.attachments.iter().map(|a| (&a.id, a)).collect();
    let mut names = HashSet::new();
    for motion in doc.skeletal_motions() {
        if !names.insert(&motion.binding_name) {
            return Err(invalid("Invalid motion binding identity"));
        }
        let clip = &motion.channels;
        let mut channels = HashSet::new();
        for t in &clip.scalars {
            let valid = match t.channel {
                Channel::Bone(_) => bones.contains(&t.target),
                Channel::Constraint(_) => rig.constraints.iter().any(|c| c.id == t.target),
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
            if !rig
                .constraints
                .iter()
                .any(|c| c.id == *id && matches!(c.kind, ConstraintKind::Physics(_)))
            {
                return Err(invalid("Invalid physics reset target"));
            }
            times(track.keys.iter().map(|key| key.time))?;
        }
        times(clip.draw_order.keys.iter().map(|k| k.time))?;
        for k in &clip.draw_order.keys {
            if !k.slots.is_empty()
                && (k.slots.len() != slots.len()
                    || k.slots.iter().collect::<HashSet<_>>().len() != slots.len()
                    || k.slots.iter().any(|s| !slots.contains_key(s)))
            {
                return Err(invalid("Invalid draw order permutation"));
            }
        }
        for (id, track) in &clip.sequences {
            if !attachments.contains_key(id) {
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
        for (id, track) in &clip.deforms {
            let keys = &track.keys;
            let a = attachments
                .get(id)
                .ok_or_else(|| invalid("Unknown deform target"))?;
            let n = rig
                .controls
                .get(id)
                .map(|c| c.vertices.len())
                .or_else(|| doc.get_mesh(&a.mesh_id).map(|m| m.vertex_ids.len()))
                .ok_or_else(|| invalid("Missing deform target"))?;
            let count = 2 * a
                .weights
                .as_ref()
                .map_or(n, |w| w.iter().map(|v| v.influences.len()).sum());
            times(keys.iter().map(|k| k.time))?;
            for (i, k) in keys.iter().enumerate() {
                if k.offset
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
