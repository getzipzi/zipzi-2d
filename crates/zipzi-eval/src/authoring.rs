//! Inverse authoring operations paired with the forward FK implementation.
use super::{world, BoneChannel, BoneLocal, BoneWorld, Inherit};

fn invertible(basis: BoneWorld) -> bool {
    let [a, c] = basis.x_axis;
    let [b, d] = basis.y_axis;
    let size = a.hypot(c).max(b.hypot(d));
    (a * d - b * c).abs() > 1e-10 * size * size
}

impl BoneWorld {
    /// Inversion suitable for interactive editing in a displayed affine space.
    pub fn authoring_point(self, point: [f64; 2]) -> Option<[f64; 2]> {
        invertible(self)
            .then(|| self.inverse_point(point))
            .flatten()
    }

    pub fn matches_authoring_pose(self, expected: Self) -> bool {
        fn matches(actual: [f64; 2], expected: [f64; 2]) -> bool {
            let distance = (actual[0] - expected[0]).hypot(actual[1] - expected[1]);
            distance <= 2e-6 * expected[0].hypot(expected[1]).max(1.)
        }
        matches(self.origin, expected.origin)
            && matches(self.x_axis, expected.x_axis)
            && matches(self.y_axis, expected.y_axis)
    }

    /// Re-express a world matrix using a new parent and the original angle and
    /// signed scale branches. Evaluate forward again after quantization to f32.
    pub fn setup_under(
        self,
        parent: Option<BoneWorld>,
        inherit: Inherit,
        old: BoneLocal,
    ) -> Option<BoneLocal> {
        let [x, y] = match parent {
            Some(parent) => parent.authoring_point(self.origin)?,
            None => self.origin,
        };
        let basis = world(
            BoneLocal {
                rotation: old.rotation,
                ..BoneLocal::default()
            },
            parent,
            inherit,
        );
        if !invertible(basis) {
            return None;
        }
        let axis = |axis, scale: f32, angle: f32, offset: f64| {
            let [u, v] = basis.inverse_vector(axis)?;
            let length = u.hypot(v);
            if length == 0. {
                return Some((0.0_f32.copysign(scale), angle));
            }
            let sign = f64::from(scale.signum());
            let degrees = (sign * v).atan2(sign * u).to_degrees() - offset;
            let degrees = degrees + 360. * ((f64::from(angle) - degrees) / 360.).round();
            Some(((length * sign) as f32, degrees as f32))
        };
        let (scale_x, shear_x) = axis(self.x_axis, old.scale_x, old.shear_x, 0.)?;
        let (scale_y, shear_y) = axis(self.y_axis, old.scale_y, old.shear_y, 90.)?;
        let local = BoneLocal {
            x,
            y,
            rotation: old.rotation,
            scale_x,
            scale_y,
            shear_x,
            shear_y,
            ..old
        };
        (local.is_finite() && world(local, parent, inherit).matches_authoring_pose(self))
            .then_some(local)
    }
}

/// Maps pointer directions to the angle space of one FK rotation or shear channel.
#[derive(Clone, Copy, Debug)]
pub struct BoneRotationBasis {
    basis: BoneWorld,
    pointer_rotation: f64,
}

impl BoneRotationBasis {
    pub fn new(
        local: BoneLocal,
        parent: Option<BoneWorld>,
        inherit: Inherit,
        displayed: BoneWorld,
    ) -> Option<Self> {
        let mut pointer_rotation = 0.;
        let mut basis = match (parent, inherit) {
            (Some(parent), Inherit::NoScale | Inherit::NoScaleOrReflection) => {
                let reflected = inherit == Inherit::NoScale
                    && parent.x_axis[0] * parent.y_axis[1] < parent.x_axis[1] * parent.y_axis[0];
                let sign = if reflected { -1. } else { 1. };
                pointer_rotation = -sign * f64::from(local.shear_x).to_radians();
                parent
            }
            _ => world(BoneLocal::default(), parent, inherit),
        };
        basis.origin = [0.; 2];
        if !invertible(basis) {
            return None;
        }
        let expected = world(local, parent, inherit);
        // The ring supplies a pointer direction even on a zero-length X axis.
        let (axis, shown) = if local.scale_x == 0. {
            (expected.y_axis, displayed.y_axis)
        } else {
            (expected.x_axis, displayed.x_axis)
        };
        Some(Self::aligned(basis, pointer_rotation, axis, shown))
    }

    /// Shear turns one axis after rotation inheritance has been applied. In
    /// particular, NoScale has already removed the parent's stretch here.
    pub fn for_shear(
        local: BoneLocal,
        parent: Option<BoneWorld>,
        inherit: Inherit,
        displayed: BoneWorld,
        channel: BoneChannel,
    ) -> Option<Self> {
        let basis = world(
            BoneLocal {
                rotation: local.rotation,
                ..Default::default()
            },
            parent,
            inherit,
        );
        if !invertible(basis) {
            return None;
        }
        let expected = world(local, parent, inherit);
        let (axis, shown) = match channel {
            BoneChannel::ShearX => (expected.x_axis, displayed.x_axis),
            BoneChannel::ShearY => (expected.y_axis, displayed.y_axis),
            _ => return None,
        };
        (axis != [0.; 2] && shown != [0.; 2]).then(|| Self::aligned(basis, 0., axis, shown))
    }

    fn aligned(
        basis: BoneWorld,
        mut pointer_rotation: f64,
        axis: [f64; 2],
        shown: [f64; 2],
    ) -> Self {
        // Remove the displayed angular offset before inverting the parent basis.
        // Drag deltas then edit the authored angle even under nonuniform parent scale.
        if axis != [0.; 2] && shown != [0.; 2] {
            pointer_rotation += axis[1].atan2(axis[0]) - shown[1].atan2(shown[0]);
        }
        Self {
            basis,
            pointer_rotation,
        }
    }

    pub fn angle(self, [x, y]: [f64; 2]) -> Option<f64> {
        let (sin, cos) = self.pointer_rotation.sin_cos();
        let [a, b] = self
            .basis
            .inverse_vector([cos * x - sin * y, sin * x + cos * y])?;
        (a != 0. || b != 0.).then(|| b.atan2(a).to_degrees())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shear_inverse_follows_each_displayed_axis_under_mirrored_parents() {
        let parent = BoneWorld::skin_reference([0., 0., -2., 0.3, 0.8, 0.6]);
        for inherit in [
            Inherit::Normal,
            Inherit::OnlyTranslation,
            Inherit::NoRotationOrReflection,
            Inherit::NoScale,
            Inherit::NoScaleOrReflection,
            Inherit::Direction,
        ] {
            let local = BoneLocal {
                rotation: 43.,
                shear_x: -19.,
                shear_y: 23.,
                scale_x: -1.2,
                ..Default::default()
            };
            let fk = |pose| world(pose, Some(parent), inherit);
            let displayed = fk(local);
            let turn = |[x, y]: [f64; 2]| [-y, x];
            for channel in [BoneChannel::ShearX, BoneChannel::ShearY] {
                let mut shown = displayed;
                let mut moved = local;
                let (start, end) = if channel == BoneChannel::ShearX {
                    shown.x_axis = turn(shown.x_axis);
                    moved.shear_x += 35.;
                    (shown.x_axis, turn(fk(moved).x_axis))
                } else {
                    shown.y_axis = turn(shown.y_axis);
                    moved.shear_y += 35.;
                    (shown.y_axis, turn(fk(moved).y_axis))
                };
                let basis =
                    BoneRotationBasis::for_shear(local, Some(parent), inherit, shown, channel)
                        .unwrap();
                let delta =
                    (basis.angle(end).unwrap() - basis.angle(start).unwrap()).rem_euclid(360.);
                assert!(
                    (delta - 35.).abs() < 1e-4,
                    "{inherit:?} {channel:?}: {delta}"
                );
            }
        }
    }

    #[test]
    fn rotation_inverse_matches_fk_across_reflections_and_inheritance() {
        for inherit in [
            Inherit::Normal,
            Inherit::OnlyTranslation,
            Inherit::NoRotationOrReflection,
            Inherit::NoScale,
            Inherit::NoScaleOrReflection,
        ] {
            for parent_scale_x in [-1.7, 1.7] {
                let parent = world(
                    BoneLocal {
                        rotation: 61.,
                        scale_x: parent_scale_x,
                        scale_y: 2.8,
                        shear_y: 19.,
                        ..Default::default()
                    },
                    None,
                    Inherit::Normal,
                );
                let local = BoneLocal {
                    rotation: 173.,
                    scale_x: -0.85,
                    shear_x: 27.,
                    ..Default::default()
                };
                let displayed = world(local, Some(parent), inherit);
                for offset in [0_f64, 38.] {
                    let (sin, cos) = offset.to_radians().sin_cos();
                    let rotate = |[x, y]: [f64; 2]| [x * cos - y * sin, x * sin + y * cos];
                    let deflected = BoneWorld {
                        x_axis: rotate(displayed.x_axis),
                        y_axis: rotate(displayed.y_axis),
                        ..displayed
                    };
                    let basis =
                        BoneRotationBasis::new(local, Some(parent), inherit, deflected).unwrap();
                    for length in [-23., 0., 23.] {
                        // A zero-length bone uses its axis and a fixed-size ring.
                        let grip = if length == 0. { 1. } else { length };
                        let start = basis.angle(deflected.x_axis.map(|v| v * grip)).unwrap();
                        let target = world(
                            BoneLocal {
                                rotation: 208.,
                                ..local
                            },
                            Some(parent),
                            inherit,
                        );
                        let end = basis
                            .angle(rotate(target.x_axis).map(|v| v * grip))
                            .unwrap();
                        let delta = (end - start).rem_euclid(360.);
                        assert!(
                            (delta - 35.).abs() < 1e-6,
                            "{inherit:?} {parent_scale_x} {length}: {delta}"
                        );
                    }
                }
                let moved = displayed.setup_under(None, inherit, local).unwrap();
                assert_eq!(moved.rotation, local.rotation);
                assert_eq!(moved.scale_x.signum(), local.scale_x.signum());
                assert!(world(moved, None, inherit).matches_authoring_pose(displayed));
            }
        }
    }
}
