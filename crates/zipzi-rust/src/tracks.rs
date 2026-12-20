//! Indexed skeletal curves support arbitrary subframes and reverse seeks.
use std::collections::{BTreeMap, HashMap};
use zipzi_api_derive::BinaryWire;
use zipzi_contract::{
    document::MotionPoint,
    skeleton::{BoneChannel, BoneLocal, ConstraintChannel},
};
#[cfg(feature = "authoring")]
use zipzi_core::{
    skeleton::{Channel, ScalarCurve, SkeletalChannels, Skeleton, SlotColorChannel},
    Status,
};
use zipzi_eval::curve::sample_scalar_edge;

pub(crate) type Channels = HashMap<String, BTreeMap<ConstraintChannel, f32>>;

#[derive(BinaryWire)]
struct Segment {
    end: MotionPoint,
    stepped: bool,
    interior: Vec<MotionPoint>,
}
#[derive(BinaryWire)]
struct Curve {
    initial: MotionPoint,
    segments: Vec<Segment>,
}

impl Curve {
    #[cfg(feature = "authoring")]
    fn compile(source: &ScalarCurve) -> Self {
        let mut start = source.initial;
        let segments = source
            .segments
            .iter()
            .map(|key| {
                let interior = key.samples(start).collect();
                start = key.end;
                Segment {
                    end: key.end,
                    stepped: key.stepped,
                    interior,
                }
            })
            .collect();
        Self {
            initial: source.initial,
            segments,
        }
    }

    #[inline]
    fn sample(&self, time: f32) -> Option<f32> {
        if time < self.initial.time {
            return None;
        }
        let i = self.segments.partition_point(|s| s.end.time <= time);
        let mut left = if i == 0 {
            self.initial
        } else {
            self.segments[i - 1].end
        };
        let Some(seg) = self.segments.get(i) else {
            return Some(left.value);
        };
        if seg.stepped {
            return Some(left.value);
        }
        // Reversing handles are legal. Keep authored order within the segment.
        for &right in &seg.interior {
            if right.time >= time && right.time > left.time {
                return Some(sample_scalar_edge(left, right, time));
            }
            left = right;
        }
        Some(if seg.end.time > left.time {
            sample_scalar_edge(left, seg.end, time)
        } else {
            seg.end.value
        })
    }
}

#[derive(BinaryWire)]
enum Target {
    Local(usize, BoneChannel),
    Color(usize, usize),
    Constraint(String, ConstraintChannel),
}

#[derive(BinaryWire)]
pub(crate) struct Tracks {
    curves: Vec<Track>,
    colors: Vec<[f32; 7]>,
}

#[derive(BinaryWire)]
struct Track {
    target: Target,
    curve: Curve,
}

impl Tracks {
    #[cfg(feature = "authoring")]
    pub fn compile(
        rig: &Skeleton,
        data: &SkeletalChannels,
        bones: &HashMap<&str, usize>,
    ) -> Result<Self, Status> {
        let slots: HashMap<_, _> = rig
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect();
        let mut curves = Vec::with_capacity(data.scalars.len());
        for track in &data.scalars {
            let key = track.target.as_str();
            let missing = || Status::error("MISSING_RIG_TARGET", key);
            let target = match track.channel {
                Channel::Bone(c) => Target::Local(*bones.get(key).ok_or_else(missing)?, c),
                Channel::Constraint(c) => Target::Constraint(key.to_owned(), c),
                c => Target::Color(
                    *slots.get(key).ok_or_else(missing)?,
                    SlotColorChannel::from_channel(c).ok_or_else(missing)? as usize,
                ),
            };
            curves.push(Track {
                target,
                curve: Curve::compile(&track.curve),
            });
        }
        let colors = rig
            .slots
            .iter()
            .map(|s| {
                let [r, g, b, a] = s.color;
                let [x, y, z] = s.dark_color.unwrap_or_default();
                [r, g, b, a, x, y, z]
            })
            .collect();
        Ok(Self { curves, colors })
    }

    pub fn sample(
        &self,
        time: f32,
        setup: &[BoneLocal],
        locals: &mut Vec<BoneLocal>,
        colors: &mut Vec<[f32; 7]>,
        channels: &mut Channels,
    ) {
        locals.clear();
        locals.extend_from_slice(setup);
        colors.clone_from(&self.colors);
        for Track { target, curve } in &self.curves {
            let value = curve.sample(time);
            match *target {
                Target::Local(i, c) => {
                    if let Some(v) = value {
                        c.set(&mut locals[i], c.compose(c.value(setup[i]), v));
                    }
                }
                Target::Color(slot, i) => {
                    if let Some(v) = value {
                        colors[slot][i] = v.clamp(0., 1.);
                    }
                }
                Target::Constraint(ref id, c) => {
                    // Reuse the key and map node while a channel stays active.
                    if let Some(v) = value {
                        if let Some(values) = channels.get_mut(id) {
                            values.insert(c, v);
                        } else {
                            channels.entry(id.clone()).or_default().insert(c, v);
                        }
                    } else if let Some(values) = channels.get_mut(id) {
                        values.remove(&c);
                    }
                }
            }
        }
    }
}

impl Tracks {
    pub fn validate(&self, bones: usize) -> Result<usize, crate::Status> {
        for Track { target, curve } in &self.curves {
            let valid = match target {
                Target::Local(i, _) => *i < bones,
                Target::Color(i, ch) => *i < self.colors.len() && *ch < 7,
                Target::Constraint(_, _) => true,
            };
            if !valid
                || !curve.segments.is_sorted_by(|a, b| a.end.time <= b.end.time)
                || curve
                    .segments
                    .first()
                    .is_some_and(|s| s.end.time < curve.initial.time)
            {
                return Err(crate::wire::invalid("Invalid curve target or key order"));
            }
        }
        Ok(self.colors.len())
    }
}
