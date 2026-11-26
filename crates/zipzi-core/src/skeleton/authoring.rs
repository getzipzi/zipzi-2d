//! Inverse authoring operations paired with the forward FK implementation.
use super::{world, BoneLocal, BoneWorld, Inherit};

/// Maps pointer directions to the angle space of one FK rotation channel.
#[derive(Clone, Copy, Debug)]
pub struct BoneRotationBasis {
    basis: BoneWorld,
    undo_shear: f64,
}

impl BoneRotationBasis {
    pub fn new(
        local: BoneLocal,
        parent: Option<BoneWorld>,
        inherit: Inherit,
        displayed: BoneWorld,
    ) -> Option<Self> {
        if local.scale_x == 0. {
            return None;
        }
        let mut undo_shear = 0.;
        let mut basis = match (parent, inherit) {
            (Some(parent), Inherit::NoScale | Inherit::NoScaleOrReflection) => {
                let reflected = inherit == Inherit::NoScale
                    && parent.x_axis[0] * parent.y_axis[1] < parent.x_axis[1] * parent.y_axis[0];
                let sign = if reflected { -1. } else { 1. };
                undo_shear = -sign * f64::from(local.shear_x).to_radians();
                parent
            }
            _ => world(BoneLocal::default(), parent, inherit),
        };
        basis.origin = [0.; 2];
        let [a, c] = basis.x_axis;
        let [b, d] = basis.y_axis;
        let size = a.hypot(c).max(b.hypot(d));
        if (a * d - b * c).abs() <= 1e-10 * size * size {
            return None;
        }
        let expected = world(local, parent, inherit);
        let axis_error = (expected.x_axis[0] - displayed.x_axis[0])
            .hypot(expected.x_axis[1] - displayed.x_axis[1]);
        if axis_error > 1e-6 * expected.x_axis[0].hypot(expected.x_axis[1]) {
            return None;
        }
        Some(Self { basis, undo_shear })
    }

    pub fn angle(self, [x, y]: [f64; 2]) -> Option<f64> {
        let (sin, cos) = self.undo_shear.sin_cos();
        let [a, b] = self
            .basis
            .inverse_vector([cos * x - sin * y, sin * x + cos * y])?;
        (a != 0. || b != 0.).then(|| b.atan2(a).to_degrees())
    }
}
