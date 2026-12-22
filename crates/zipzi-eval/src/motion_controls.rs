//! A root motion owns its layer's mix, including the outputs of mapped calls.
//! Editing supplies named slots and a trace writer. Playback supplies dense slots.
use crate::parameters::{mix_motion, repeat_value};
use std::collections::BTreeMap;
use zipzi_contract::{
    animation::SceneDelta,
    document::{MeshAppearanceChannel, MOTION_EFFECT_GROUPS},
    function::{Contribution, MixMode, PropertyKey, ScalarMapping},
    model::{Parameter, Status, Vec2},
    skeleton::WarpKey,
};

#[derive(Clone, Copy)]
pub enum Target<K> {
    Parameter(K),
    Part(K),
    Mesh(K, MeshAppearanceChannel),
    Opacity,
    Effect(usize),
    Scene,
    Virtual,
}
impl<'a> Target<&'a str> {
    pub fn property(key: &'a PropertyKey) -> Option<Self> {
        use PropertyKey as K;
        Some(match key {
            K::ModelOpacity => Self::Opacity,
            K::Parameter { parameter } => Self::Parameter(parameter),
            K::PartOpacity { part } => Self::Part(part),
            K::MeshAppearance { mesh, channel } => Self::Mesh(mesh, *channel),
            key if key.scene_scalar().is_some() => Self::Scene,
            _ => return None,
        })
    }
}
impl<K> Target<K> {
    pub fn model(name: &str) -> Self {
        if name == "Opacity" {
            Self::Opacity
        } else if let Some(i) = MOTION_EFFECT_GROUPS.iter().position(|&n| n == name) {
            Self::Effect(i)
        } else {
            Self::Virtual
        }
    }
}

/// A track or a completed Function output. Resolve samples lazily so the
/// model prepass never evaluates an ordinary scalar a second time.
#[derive(Clone, Copy)]
pub enum Source<T> {
    Track(T),
    Linked(f32, f32),
}
#[derive(Clone, Copy)]
pub struct Input<'a, K, S> {
    pub target: Target<K>,
    pub record: &'a str,
    pub property: Option<&'a PropertyKey>,
    pub source: Source<S>,
}

pub struct ParameterSlot<'a> {
    pub parameter: &'a Parameter,
    pub current: &'a mut f32,
    pub baseline: Option<&'a mut f32>,
}

pub trait Slots<K> {
    fn parameter(&mut self, key: K) -> ParameterSlot<'_>;
    fn part_parameter(&self, key: K) -> Option<K>;
    fn set_part(&mut self, key: K, value: f32) -> Option<f32>;
    /// Current channel and the setup value from which offsets are measured.
    fn mesh(&mut self, key: K, channel: MeshAppearanceChannel) -> (&mut f32, f32);
    /// Observe the actual authored offset, including a write of zero.
    fn mesh_offset(&mut self, _key: K, _channel: MeshAppearanceChannel, _value: f32) {}
}

#[derive(Default)]
pub struct Write<'a> {
    pub record: &'a str,
    pub group: Option<usize>,
    pub value: f32,
    pub weight: Option<f32>,
    pub before: Option<f32>,
    pub after: Option<f32>,
}

pub fn warp(
    changes: &mut BTreeMap<String, SceneDelta>,
    id: &str,
    keys: &[WarpKey],
    time: f32,
    weight: f32,
    mode: MixMode,
) -> bool {
    let Some(mut points) = WarpKey::sample(keys, time) else {
        return false;
    };
    let current = &mut changes.entry(id.into()).or_default().warp;
    let offset = mode.for_delta(Contribution::Offset);
    if current.is_empty() {
        if weight != 1. {
            for v in &mut points {
                v.x *= weight;
                v.y *= weight;
            }
        }
        *current = points;
    } else {
        for (v, d) in current.iter_mut().zip(points) {
            *v = Vec2::new(
                offset.apply(v.x, d.x, weight),
                offset.apply(v.y, d.y, weight),
            );
        }
    }
    true
}

#[derive(Default)]
pub struct ModelWrites {
    pub opacity: Option<f32>,
    pub effects: [Option<f32>; 2],
}

const _: () = assert!(zipzi_contract::document::MOTION_EFFECT_MEMBER_LIMIT <= u64::BITS as usize);
fn part<'a, K: Copy>(slots: &mut impl Slots<K>, key: K, value: f32, record: &'a str) -> Write<'a> {
    let (before, after) = if let Some(id) = slots.part_parameter(key) {
        let ParameterSlot {
            parameter: p,
            current,
            baseline,
        } = slots.parameter(id);
        let before = *current;
        *current = f32::clamp(value, p.minimum, p.maximum);
        if let Some(base) = baseline {
            *base = *current;
        }
        (Some(before), *current)
    } else {
        (slots.set_part(key, value), value)
    };
    Write {
        record,
        before,
        value,
        after: Some(after),
        ..Default::default()
    }
}

/// Each group contains at most the 64 resolved members of its authored
/// prefix. A member with its own key consumes the effect at that write.
pub fn apply<'a, K: Copy + Eq + 'a, S: 'a, G: Iterator<Item = (K, &'a str)>>(
    inputs: impl Iterator<Item = Input<'a, K, S>> + Clone,
    sample: impl Fn(S) -> (f32, f32),
    members: impl Fn(usize) -> G,
    mode: MixMode,
    weight: f32,
    slots: &mut impl Slots<K>,
    changes: &mut BTreeMap<String, SceneDelta>,
    mut observe: impl FnMut(Write<'a>),
) -> Result<ModelWrites, Status> {
    use Target::*;
    let mut model = ModelWrites::default();
    let read = |entry: Input<'a, K, S>| {
        let (v, w) = match entry.source {
            Source::Track(t) => sample(t),
            Source::Linked(v, w) => (v, w),
        };
        if !v.is_finite() {
            return Err(Status::error("INVALID_PLAYBACK_MODEL", entry.record));
        }
        Ok((v, w))
    };
    for input in inputs.clone() {
        let record = input.record;
        let mut write = Write {
            record,
            ..Default::default()
        };
        match input.target {
            Opacity => {
                model.opacity = Some(read(input)?.0);
                write.weight = Some(1.);
                write.after = model.opacity;
            }
            Effect(i) if i >= model.effects.len() => {
                return Err(Status::error("INVALID_PLAYBACK_MODEL", record))
            }
            Effect(i) if members(i).next().is_some() => {
                write.before = model.effects[i];
                model.effects[i] = Some(read(input)?.0);
                write.after = model.effects[i];
            }
            _ => continue,
        }
        write.value = write.after.unwrap();
        observe(write);
    }
    let deferred = model.effects.iter().any(Option::is_some);
    let mut keyed = [0u64; 2];
    let bit = |index: usize| {
        1u64.checked_shl(index as u32).ok_or_else(|| {
            Status::error(
                "INVALID_PLAYBACK_MODEL",
                "Effect group exceeds the motion member limit",
            )
        })
    };
    let offset = mode.for_delta(Contribution::Offset);
    for input in inputs.clone() {
        let Input {
            target,
            record,
            property,
            ..
        } = input;
        if matches!(target, Opacity | Effect(_) | Virtual) || deferred && matches!(target, Part(_))
        {
            continue;
        }
        let (mut value, w) = read(input)?;
        let (before, after) = match target {
            Parameter(id) => {
                let ParameterSlot {
                    parameter: p,
                    current,
                    baseline,
                } = slots.parameter(id);
                let mut driven = false;
                for (i, mapping) in [ScalarMapping::EyeBlink, ScalarMapping::LipSync]
                    .into_iter()
                    .enumerate()
                {
                    let Some(effect) = model.effects[i] else {
                        continue;
                    };
                    let mut applied = false;
                    for (j, (member, row)) in members(i).enumerate() {
                        if member != id {
                            continue;
                        }
                        keyed[i] |= bit(j)?;
                        if applied {
                            continue;
                        }
                        let before = value;
                        value = mapping.sample(|port| if port == "base" { before } else { effect });
                        applied = true;
                        driven = true;
                        observe(Write {
                            record: row,
                            group: Some(i),
                            before: Some(before),
                            value: effect,
                            after: Some(value),
                            weight: None,
                        });
                    }
                }
                if driven {
                    value = repeat_value(p, value);
                }
                let before = *current;
                *current = mix_motion(p, before, value, w, driven, mode, baseline);
                (Some(before), Some(*current))
            }
            Mesh(id, ch) => {
                let (current, setup) = slots.mesh(id, ch);
                let before = *current - setup;
                let after = offset.apply(before, value, w);
                *current = setup + after;
                slots.mesh_offset(id, ch, after);
                (Some(before), Some(after))
            }
            Scene => {
                let key =
                    property.ok_or_else(|| Status::error("INVALID_PLAYBACK_MODEL", record))?;
                let id = key
                    .object()
                    .ok_or_else(|| Status::error("INVALID_PLAYBACK_MODEL", record))?;
                let Some(update) = changes
                    .entry(id.into())
                    .or_default()
                    .mix(key, value, w, mode)
                else {
                    continue;
                };
                update
            }
            Part(id) => {
                observe(part(slots, id, value, record));
                continue;
            }
            _ => unreachable!(),
        };
        observe(Write {
            before,
            after,
            value,
            weight: Some(w),
            record,
            group: None,
        });
    }
    if deferred {
        for (i, effect) in model.effects.into_iter().enumerate() {
            let Some(value) = effect else { continue };
            for (j, (id, row)) in members(i).enumerate() {
                if keyed[i] & (bit(j)?) != 0 {
                    continue;
                }
                let ParameterSlot {
                    parameter: p,
                    current,
                    baseline,
                } = slots.parameter(id);
                let before = *current;
                *current = mix_motion(p, before, value, weight, true, MixMode::Override, baseline);
                observe(Write {
                    record: row,
                    group: Some(i),
                    before: Some(before),
                    value,
                    weight: Some(weight),
                    after: Some(*current),
                });
            }
        }
        // A Part can share a parameter with an unkeyed member. The Part
        // wins only when model effects move it to the end of this layer.
        for input in inputs {
            if let Part(id) = input.target {
                let record = input.record;
                observe(part(slots, id, read(input)?.0, record));
            }
        }
    }
    Ok(model)
}
