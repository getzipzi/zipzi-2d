//! Shared weight and angle rules for layered motion playback.
use zipzi_contract::{
    function::{Contribution, MixMode},
    skeleton::BoneChannel,
};
pub fn lerp(x: f32, y: f32, w: f32) -> f32 {
    if w == 1. {
        y
    } else {
        MixMode::Override.apply(x, y, w)
    }
}
pub fn bone(c: BoneChannel, x: f32, y: f32, raw: f32, w: f32, mode: MixMode) -> f32 {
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
pub fn envelope(
    enabled: bool,
    elapsed: f32,
    remaining: Option<f32>,
    fades: (f32, f32),
) -> (f32, f32) {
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

#[derive(Clone, Copy)]
pub struct Envelope {
    pub enabled: bool,
    pub elapsed: f32,
    pub remaining: Option<f32>,
    pub spans: (f32, f32),
    pub weight: f32,
}
impl Envelope {
    pub fn track(&self, t: &zipzi_contract::document::MotionTrack) -> f32 {
        let (a, b) = envelope(
            self.enabled,
            self.elapsed,
            self.remaining,
            (
                t.fade_in.unwrap_or(self.spans.0),
                t.fade_out.unwrap_or(self.spans.1),
            ),
        );
        self.weight * a * b
    }
}
