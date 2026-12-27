//! Direction inheritance maps the pivot, probes the parent's negative Y
//! direction and propagates uniform scale separately from the matrix.
use crate::{
    deformers::{rotation_parent_angle, PsmVec2},
    BoneLocal, BoneWorld, Vec2,
};
use std::f32::consts::PI;

impl BoneWorld {
    pub fn uniform_scale(&self) -> f32 {
        self.direction_scale
            .unwrap_or_else(|| self.y_axis[0].hypot(self.y_axis[1]) as f32)
    }

    /// Match the lattice/mesh arithmetic at the f32 geometry boundary. Apply
    /// the linear part before translation even for tiny pivots at large origins.
    pub fn geometry_point(&self, p: Vec2) -> Vec2 {
        if self.direction_scale.is_some() {
            let [a, b] = self.x_axis.map(|v| v as f32);
            let [c, d] = self.y_axis.map(|v| v as f32);
            Vec2::new(
                a.mul_add(p.x, c * p.y) + self.origin[0] as f32,
                b.mul_add(p.x, d * p.y) + self.origin[1] as f32,
            )
        } else {
            let [x, y] = self.point([f64::from(p.x), f64::from(p.y)]);
            Vec2::new(x as f32, y as f32)
        }
    }

    pub fn direction_angle(&self) -> f32 {
        let [a, b] = self.x_axis.map(|v| v as f32);
        let [c, d] = self.y_axis.map(|v| v as f32);
        rotation_parent_angle(
            true,
            |p| PsmVec2::new(a.mul_add(p.x, c * p.y), b.mul_add(p.x, d * p.y)),
            &mut PsmVec2::default(),
        )
    }

    pub fn under_warp(
        local: BoneLocal,
        base_angle: f32,
        scale: f32,
        sample: impl FnMut(PsmVec2) -> PsmVec2,
    ) -> Self {
        let mut origin = PsmVec2::new(local.x as f32, local.y as f32);
        let angle = rotation_parent_angle(false, sample, &mut origin);
        compose(
            local,
            base_angle,
            Vec2::new(origin.x, origin.y),
            angle,
            scale,
        )
    }
}

pub(super) fn direction_world(
    local: BoneLocal,
    base_angle: f32,
    parent: Option<BoneWorld>,
) -> BoneWorld {
    let p = Vec2::new(local.x as f32, local.y as f32);
    let (origin, angle, scale) = match parent {
        Some(parent) => (
            parent.geometry_point(p),
            parent.direction_angle(),
            parent.uniform_scale(),
        ),
        None => (p, 0., 1.),
    };
    compose(local, base_angle, origin, angle, scale)
}

fn compose(local: BoneLocal, base_angle: f32, origin: Vec2, adjust: f32, scale: f32) -> BoneWorld {
    let angle = base_angle + (local.rotation + adjust);
    let (sx, cx) = ((angle + local.shear_x) * PI / 180.).sin_cos();
    let (sy, cy) = if local.shear_x == local.shear_y {
        (sx, cx)
    } else {
        ((angle + local.shear_y) * PI / 180.).sin_cos()
    };
    let x = local.scale_x * scale;
    let y = local.scale_y * scale;
    let uniform = x == y && local.shear_x == local.shear_y;
    let x = if local.reflect_x { -x } else { x };
    let y = if local.reflect_y { -y } else { y };
    BoneWorld {
        origin: [f64::from(origin.x), f64::from(origin.y)],
        x_axis: [f64::from(x * cx), f64::from(x * sx)],
        y_axis: [f64::from(y * -sy), f64::from(y * cy)],
        direction_scale: uniform.then_some(local.scale_x * scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoneTree, Inherit};
    use zipzi_contract::skeleton::Bone;
    #[test]
    fn signed_scale_and_mirroring_do_not_reuse_the_parent_x_axis() {
        for (rx, ry, s, x, a) in [
            (false, false, 1., 1., 1.),
            (true, false, 1., -1., 1.),
            (false, true, 1., 1., -1.),
            (false, false, -1., -1., 1.),
            (false, false, 0., 0., 0.),
        ] {
            let root = Bone {
                id: "a".into(),
                inherit: Inherit::Direction,
                setup: BoneLocal {
                    scale_x: s,
                    scale_y: s,
                    reflect_x: rx,
                    reflect_y: ry,
                    ..Default::default()
                },
                ..Default::default()
            };
            let child = Bone {
                id: "b".into(),
                parent_id: zipzi_contract::model::SpaceParentId::bone("a"),
                inherit: Inherit::Direction,
                setup: BoneLocal {
                    x: 1.,
                    ..Default::default()
                },
                ..Default::default()
            };
            let tree = BoneTree::runtime(&[root, child]).unwrap();
            let w = tree.evaluate(tree.setup()).unwrap();
            assert_eq!(w[1].origin, [x, 0.]);
            assert!((w[1].x_axis[0] - a).abs() < 1e-6 && w[1].x_axis[1].abs() < 1e-6);
            assert_eq!(w[1].direction_scale, Some(s));
        }
    }
    #[test]
    fn warp_probe_uses_live_pivot_and_only_inherited_uniform_scale() {
        let local = BoneLocal {
            x: 0.3,
            y: 0.7,
            rotation: 720.,
            scale_x: 2.,
            scale_y: 2.,
            ..Default::default()
        };
        let w = BoneWorld::under_warp(local, -90., 3., |p| {
            PsmVec2::new(20. - 10. * p.y, 30. + 20. * p.x)
        });
        assert_eq!(w.origin, [13., 36.]);
        assert!((w.x_axis[0] - 6.).abs() < 1e-5 && w.x_axis[1].abs() < 1e-5);
        assert_eq!(w.uniform_scale(), 6.);
        let flat = BoneWorld::under_warp(local, 0., 1., |_| PsmVec2::new(12., 13.));
        assert_eq!(flat.origin, [12., 13.]);
        assert!(flat.x_axis.into_iter().all(f64::is_finite));
    }
    #[test]
    fn non_uniform_parent_supplies_y_length_and_shear_direction() {
        let parent = BoneWorld::skin_reference([1., 2., 11., 0., -4., 3.]);
        let w = direction_world(
            BoneLocal {
                x: 2.,
                y: 3.,
                ..Default::default()
            },
            0.,
            Some(parent),
        );
        assert_eq!(w.origin, [11., 11.]);
        assert_eq!(w.direction_scale, Some(5.));
        assert!((w.x_axis[0] - 3.).abs() < 1e-5 && (w.x_axis[1] - 4.).abs() < 1e-5);
    }
}
