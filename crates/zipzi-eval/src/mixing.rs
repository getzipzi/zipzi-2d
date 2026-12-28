//! Shared weight and angle rules for layered motion playback.
use zipzi_contract::{
    function::{Contribution, MixMode},
    skeleton::{BoneChannel, ConstraintChannel},
};
pub fn lerp(x: f32, y: f32, w: f32) -> f32 {
    if w == 1. {
        y
    } else {
        MixMode::Override.apply(x, y, w)
    }
}
/// One contribution in activation order. Call only for authored writes.
/// Override interpolates absolute values. Relative modes use the raw delta.
#[derive(Clone, Copy)]
pub struct Blend {
    pub weight: f32,
    pub mode: MixMode,
}
impl Blend {
    pub fn discrete(self) -> bool {
        self.weight >= 0.5
    }
    pub fn scalar(self, x: f32, y: f32) -> f32 {
        lerp(x, y, self.weight)
    }
    pub fn bone(self, c: BoneChannel, x: f32, y: f32, raw: f32) -> f32 {
        let Self { weight: w, mode } = self;
        match c {
            _ if mode.for_delta(Contribution::bone(c)) != MixMode::Override => {
                c.compose_weighted(x, raw, w)
            }
            BoneChannel::Rotation | BoneChannel::ShearX | BoneChannel::ShearY if w != 1. => {
                x + ((y - x + 180.).rem_euclid(360.) - 180.) * w
            }
            _ => lerp(x, y, w),
        }
    }
    pub fn constraint(self, c: ConstraintChannel, x: f32, y: f32) -> f32 {
        use ConstraintChannel::*;
        if matches!(c, BendPositive | Stretch | Compress) {
            if self.discrete() {
                y
            } else {
                x
            }
        } else {
            self.scalar(x, y)
        }
    }
    pub fn offsets(self, target: &mut Vec<f32>, values: &[f32]) {
        let mode = self.mode.for_delta(Contribution::Offset);
        target.resize(values.len(), 0.);
        for (x, &y) in target.iter_mut().zip(values) {
            *x = mode.apply(*x, y, self.weight);
        }
    }
}

pub fn ease(value: f32) -> f32 {
    if value <= 0.0 {
        0.0
    } else if value >= 1.0 {
        1.0
    } else {
        0.5 - 0.5 * (value * std::f32::consts::PI).cos()
    }
}

/// Return separate factors so individual tracks may replace either envelope.
fn envelope(enabled: bool, elapsed: f32, remaining: Option<f32>, fades: (f32, f32)) -> (f32, f32) {
    let factor = |time: f32, span: f32| {
        if enabled && span > 0. {
            ease(time / span)
        } else {
            1.
        }
    };
    (
        factor(elapsed, fades.0),
        remaining.map_or(1., |r| factor(r, fades.1)),
    )
}
pub fn fades(
    registration: (Option<f32>, Option<f32>),
    motion: (Option<f32>, Option<f32>),
) -> (f32, f32) {
    (
        registration.0.or(motion.0).unwrap_or(1.),
        registration.1.or(motion.1).unwrap_or(1.),
    )
}

/// Per-use overrides, indexed by the bound rig and channel. One direct
/// curve can feed more than one channel, including uniform scale.
pub type BoneFades =
    std::collections::BTreeMap<usize, std::collections::BTreeMap<BoneChannel, [Option<f32>; 2]>>;

#[derive(Clone, Copy, Debug)]
pub struct Envelope {
    pub enabled: bool,
    pub elapsed: f32,
    pub remaining: Option<f32>,
    pub spans: (f32, f32),
    pub weight: f32,
}
impl Envelope {
    pub fn fixed(weight: f32) -> Self {
        Self {
            enabled: false,
            elapsed: 0.,
            remaining: None,
            spans: (0., 0.),
            weight,
        }
    }
    pub fn contribution(&self) -> f32 {
        let (enter, exit) = envelope(self.enabled, self.elapsed, self.remaining, self.spans);
        self.weight * enter * exit
    }
    pub fn track(&self, t: &zipzi_contract::document::MotionTrack, layer_weight: f32) -> f32 {
        self.with_spans([t.fade_in, t.fade_out], layer_weight)
    }
    pub fn bone(
        &self,
        fades: &BoneFades,
        bone: usize,
        channel: BoneChannel,
        layer_weight: f32,
    ) -> f32 {
        fades
            .get(&bone)
            .and_then(|channels| channels.get(&channel))
            .map_or(layer_weight, |spans| self.with_spans(*spans, layer_weight))
    }
    fn with_spans(&self, [enter, exit]: [Option<f32>; 2], layer_weight: f32) -> f32 {
        if enter.is_none() && exit.is_none() {
            return layer_weight;
        }
        Self {
            spans: fades((enter, exit), (Some(self.spans.0), Some(self.spans.1))),
            ..*self
        }
        .contribution()
    }
}
