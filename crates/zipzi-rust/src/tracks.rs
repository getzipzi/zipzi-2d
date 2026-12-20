//! Resolve names and expand Spine's cubic interiors once, at load time.
//! The clip is sampled at arbitrary times, including subframes and reverse seeks.
use std::collections::HashMap;
use zipzi_core::{
    curve::sample_scalar_edge,
    document::MotionPoint,
    skeleton::{
        BoneChannel, BoneLocal, Channel, ConstraintChannel, RigPoseChannels, ScalarCurve,
        SkeletalChannels, Skeleton, SlotColorChannel,
    },
    Status,
};

struct Segment {
    end: MotionPoint,
    stepped: bool,
    interior: Box<[MotionPoint]>,
}
struct Curve {
    initial: MotionPoint,
    segments: Box<[Segment]>,
}

impl Curve {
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

enum Target {
    Local(usize, BoneChannel),
    Color(usize, usize),
    Constraint(String, ConstraintChannel),
}

pub(crate) struct Tracks {
    curves: Vec<(Target, Curve)>,
    setup: Vec<BoneLocal>,
    colors: Vec<[f32; 7]>,
}

impl Tracks {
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
            curves.push((target, Curve::compile(&track.curve)));
        }
        let setup = rig.bones.iter().map(|b| b.setup).collect();
        let colors = rig
            .slots
            .iter()
            .map(|s| {
                let [r, g, b, a] = s.color;
                let [x, y, z] = s.dark_color.unwrap_or_default();
                [r, g, b, a, x, y, z]
            })
            .collect();
        Ok(Self {
            curves,
            setup,
            colors,
        })
    }

    pub fn sample(
        &self,
        time: f32,
        locals: &mut Vec<BoneLocal>,
        colors: &mut Vec<[f32; 7]>,
        channels: &mut RigPoseChannels,
    ) {
        locals.clone_from(&self.setup);
        colors.clone_from(&self.colors);
        for (target, curve) in &self.curves {
            let value = curve.sample(time);
            match *target {
                Target::Local(i, c) => {
                    if let Some(v) = value {
                        c.set(&mut locals[i], c.compose(c.value(self.setup[i]), v));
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
                        if let Some(values) = channels.constraints.get_mut(id) {
                            values.insert(c, v);
                        } else {
                            channels
                                .constraints
                                .entry(id.clone())
                                .or_default()
                                .insert(c, v);
                        }
                    } else if let Some(values) = channels.constraints.get_mut(id) {
                        values.remove(&c);
                    }
                }
            }
        }
    }
}
