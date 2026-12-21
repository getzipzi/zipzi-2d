use super::*;
use crate::{
    constraints::{angle, len, sub, turn, wrap, Values, V},
    scaled,
};
#[derive(Debug, Clone, Default)]
pub struct SkeletalPhysics {
    history: HashMap<String, Spring>,
}
impl SkeletalPhysics {
    pub fn spring(&mut self, id: &str) -> &mut Spring {
        if !self.history.contains_key(id) {
            self.history.insert(id.to_owned(), Spring::default());
        }
        self.history.get_mut(id).unwrap()
    }
    pub fn skip_constraint(&mut self, id: &str) {
        if let Some(state) = self.history.get_mut(id) {
            state.skipped = true;
            state.last_substeps = 0;
        }
    }

    /// Read one checkpoint slot without integrating or reapplying an offset.
    pub fn state(&self, id: &str) -> Option<&Spring> {
        self.history.get(id)
    }

    pub fn heap_bytes(&self) -> usize {
        self.history.capacity() * std::mem::size_of::<(String, Spring)>()
            + self.history.keys().map(String::capacity).sum::<usize>()
    }
    pub fn reset_constraint(&mut self, id: &str) {
        self.history.remove(id);
    }
}
/// Interpolated spring displacement before applying the constraint's axis weights and mix.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BonePhysicsOffset {
    translation: V,
    angle: f64,
    strain: f64,
}

impl BonePhysicsOffset {
    fn origin(self, origin: V, c: &PhysicsConfig, mix: f64) -> V {
        std::array::from_fn(|i| origin[i] + self.translation[i] * mix * f64::from(c.translation[i]))
    }

    pub fn apply(self, bone: &mut BoneWorld, c: &PhysicsConfig, mix: f64) {
        bone.origin = self.origin(bone.origin, c, mix);
        let rotation = (self.angle * mix).to_degrees();
        bone.x_axis = turn(bone.x_axis, rotation * f64::from(c.rotate + c.shear));
        bone.y_axis = turn(bone.y_axis, rotation * f64::from(c.rotate));
        if c.scale > 0. {
            let factor = 1. + self.strain * mix * f64::from(c.scale);
            bone.x_axis = scaled(bone.x_axis, factor);
            let y = match c.scale_y {
                ScaleYMode::None => 1.,
                ScaleYMode::Uniform => factor,
                ScaleYMode::Volume if factor.abs() < 0.7 => 4. - 3.67347 * factor.abs(),
                ScaleYMode::Volume => 1. / factor.abs(),
            };
            bone.y_axis = scaled(bone.y_axis, y);
        }
    }
}

/// A single spring epoch. The next reset or a long skipped interval starts a new one.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Spring {
    pub steps: u64,
    pub integrations: u64,
    pub last_substeps: u32,
    time: Option<f64>,
    skipped: bool,
    pub remainder: f64,
    anchor: V,
    center: V,
    tip: V,
    // XY translation, angular displacement (radians), and longitudinal strain.
    offset: [f64; 4],
    velocity: [f64; 4],
    lag: [f64; 4],
}
impl Spring {
    pub fn advance(
        &mut self,
        bone: &mut BoneWorld,
        length: f64,
        c: &PhysicsConfig,
        v: &Values<'_>,
        time: f64,
        observe_wind: impl FnOnce(f64, u32),
    ) -> Result<BonePhysicsOffset, Status> {
        use ConstraintChannel as C;
        let mix = v.get(C::Mix, 1.);
        let mut offset = BonePhysicsOffset::default();
        // Keep inertia through a muted interval. Re-anchor after a gap longer than
        // the solver can integrate in one step, including a skin being inactive.
        if self.skipped && self.time.is_some_and(|previous| time - previous > 1.) {
            *self = Self::default();
        }
        self.skipped = false;
        self.steps += 1;
        let Some(previous) = self.time else {
            self.time = Some(time);
            self.center = bone.origin;
            self.anchor = bone.origin;
            self.tip = scaled(bone.x_axis, length);
            return Ok(offset);
        };
        let dt = time - previous;
        let h = 1. / f64::from(c.fps);
        if !dt.is_finite() || !(0. ..=1.).contains(&dt) {
            return Err(Status::error(
                "INVALID_PHYSICS_STEP",
                "Expected a forward step of at most one second",
            ));
        }
        self.time = Some(time);
        let total = self.remainder + dt;
        let mut rest = total;
        let mut steps = 0;
        while rest >= h {
            rest -= h;
            steps += 1;
        }
        self.last_substeps = steps;
        self.integrations += u64::from(steps);
        let old_lag = 1. - self.remainder / h;
        self.remainder = rest;
        let fraction = 1. - rest / h;
        let inertia = v.get(C::Inertia, 0.5);
        let limit = f64::from(c.limit) * dt;
        let displacement = |delta: f64| (delta * inertia).clamp(-limit, limit);
        let mass = v.get(C::Mass, 1.);
        let damping = v.get(C::Damping, 0.85);
        if mass <= 0. || damping < 0. {
            return Err(Status::error(
                "INVALID_PHYSICS_POSE",
                "Invalid mass or damping",
            ));
        }
        let damping = damping.powf(60. * h);
        let spring = v.get(C::Strength, 100.);
        let wind = v.get(C::Wind, 0.);
        observe_wind(wind, steps);
        let gravity = v.get(C::Gravity, 0.);
        let integrate =
            |index: usize, force: f64, offset: &mut [f64; 4], velocity: &mut [f64; 4]| {
                velocity[index] += (force - spring * offset[index]) * h / mass;
                offset[index] += velocity[index] * h;
                velocity[index] *= damping;
            };
        for j in 0..2 {
            if c.translation[j] <= 0. {
                continue;
            }
            self.offset[j] += displacement(self.anchor[j] - bone.origin[j]);
            self.anchor[j] = bone.origin[j];
            let base = self.offset[j];
            let force = if j == 0 { wind } else { -gravity } * f64::from(c.reference_scale);
            for _ in 0..steps {
                integrate(j, force, &mut self.offset, &mut self.velocity);
            }
            if steps > 0 {
                self.lag[j] = self.offset[j] - base;
            }
            offset.translation[j] = self.offset[j] - self.lag[j] * fraction;
        }
        let rotational = c.rotate > 0. || c.shear > 0.;
        let scale = c.scale > 0.;
        let origin = offset.origin(bone.origin, c, mix);
        let dx = sub(self.center, origin).map(|v| v.clamp(-limit, limit));
        self.center = origin;
        let base_angle = angle(bone.x_axis).to_radians();
        let weight = f64::from(c.rotate + c.shear) * mix;
        let mut direction = base_angle;
        if rotational {
            let previous_angle = (self.offset[2] - self.lag[2] * old_lag) * weight;
            let target = (dx[1] + self.tip[1]).atan2(dx[0] + self.tip[0]);
            self.offset[2] +=
                wrap((target - base_angle - previous_angle).to_degrees()).to_radians() * inertia;
            direction += (self.offset[2] - self.lag[2] * old_lag) * weight;
        }
        if scale {
            let extent = length * len(bone.x_axis)
                - if rotational {
                    0.
                } else {
                    self.lag[3] * old_lag
                };
            if extent > 0. {
                self.offset[3] +=
                    (dx[0] * direction.cos() + dx[1] * direction.sin()) * inertia / extent;
            }
        }
        let start = self.offset;
        for _ in 0..steps {
            let (sin, cos) = direction.sin_cos();
            if scale {
                integrate(
                    3,
                    wind * cos - gravity * sin,
                    &mut self.offset,
                    &mut self.velocity,
                );
            }
            if rotational {
                integrate(
                    2,
                    -(wind * sin + gravity * cos) * length / f64::from(c.reference_scale),
                    &mut self.offset,
                    &mut self.velocity,
                );
                direction = base_angle + self.offset[2] * weight;
            }
        }
        if steps > 0 {
            for j in 2..4 {
                self.lag[j] = self.offset[j] - start[j];
            }
        }
        offset.angle = self.offset[2] - self.lag[2] * fraction;
        offset.strain = self.offset[3] - self.lag[3] * fraction;
        offset.apply(bone, c, mix);
        self.tip = scaled(bone.x_axis, length);
        Ok(offset)
    }
}
pub fn reset_in_range(
    keys: &[zipzi_contract::skeleton::PhysicsResetKey],
    previous: Option<f32>,
    through: f32,
) -> bool {
    let start = previous.map_or(0, |time| keys.partition_point(|key| key.time <= time));
    keys.get(start).is_some_and(|key| key.time <= through)
}

pub fn reset_crossed(
    keys: &[PhysicsResetKey],
    previous: Option<f32>,
    through: f32,
    cycles: u64,
    period: f32,
) -> bool {
    if cycles == 0 {
        reset_in_range(keys, previous, through)
    } else {
        reset_in_range(keys, previous, period)
            || reset_in_range(keys, None, if cycles > 1 { period } else { through })
    }
}
