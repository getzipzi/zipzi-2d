//! Immutable lattice of a presented frame. Defer the inverse checks until a
//! control actually needs them and reuse them for the rest of the gesture.
use super::*;
use crate::deformers::{v2_load, warp_extrap_basis, warp_extrap_cell, warp_points};
use std::sync::OnceLock;

#[derive(Debug)]
pub(super) struct Lattice {
    rows: i32,
    columns: i32,
    quad: bool,
    points: Vec<f32>,
    affine: OnceLock<bool>,
    invertible: OnceLock<bool>,
}
impl Lattice {
    pub(super) fn new(definition: &WarpTransform, points: &[Vec2]) -> Self {
        Self {
            rows: definition.rows as i32,
            columns: definition.columns as i32,
            quad: definition.quad,
            points: points.iter().flat_map(|p| [p.x, p.y]).collect(),
            affine: OnceLock::new(),
            invertible: OnceLock::new(),
        }
    }
    pub(super) fn point(&self, p: Vec2) -> Vec2 {
        let mut output = [0.; 2];
        warp_points(
            self.rows,
            self.columns,
            self.quad,
            &self.points,
            &[p.x, p.y],
            &mut output,
            1,
        );
        Vec2::new(output[0], output[1])
    }
    pub(super) fn affine(&self, origin: Vec2, basis: [Vec2; 2]) -> bool {
        *self.affine.get_or_init(|| {
            let size = self.points.iter().fold(1f32, |v, p| v.max(p.abs()));
            let stride = self.columns as usize + 1;
            self.points.chunks_exact(2).enumerate().all(|(i, p)| {
                let u = (i % stride) as f32 / self.columns as f32;
                let v = (i / stride) as f32 / self.rows as f32;
                let predicted = Vec2::new(
                    origin.x + basis[0].x * u + basis[1].x * v,
                    origin.y + basis[0].y * u + basis[1].y * v,
                );
                (p[0] - predicted.x).abs().max((p[1] - predicted.y).abs())
                    <= (8. * f32::EPSILON * size).min(0.0001)
            })
        })
    }
    pub(super) fn invertible(&self) -> bool {
        *self.invertible.get_or_init(|| self.check_cells())
    }
    // The outer boundary is the affine image of [-2,3]². Inside that
    // boundary every triangle must have the same orientation, including
    // the extrapolation ring. For a bilinear cell the Jacobian determinant
    // is affine in (u,v), so all four corners must pass. A globally
    // reflected lattice is allowed.
    fn check_cells(&self) -> bool {
        let (r, c) = (self.rows, self.columns);
        let stride = c + 1;
        let far = warp_extrap_basis(&self.points, r, c, stride);
        let det = |a: PsmVec2, b: PsmVec2, d: PsmVec2| {
            let (x, y) = (
                f64::from(b.x) - f64::from(a.x),
                f64::from(b.y) - f64::from(a.y),
            );
            let (u, v) = (
                f64::from(d.x) - f64::from(a.x),
                f64::from(d.y) - f64::from(a.y),
            );
            let area = x * v - y * u;
            if area.is_finite() && area.abs() > 1e-10 * (x * x + y * y).max(u * u + v * v) {
                area.signum()
            } else {
                0.
            }
        };
        let sign = det(PsmVec2::default(), far.dpdu, far.dpdv);
        if sign == 0. {
            return false;
        }
        let valid = |a, b, d, e, quad: bool| {
            det(a, b, d) == sign
                && det(e, d, b) == sign
                && (!quad || (det(b, e, a) == sign && det(d, a, e) == sign))
        };
        let midpoint = |i: i32, n: i32| {
            if i < 0 {
                -1.
            } else if i == n {
                2.
            } else {
                (i as f32 + 0.5) / n as f32
            }
        };
        for row in -1..=r {
            for col in -1..=c {
                if row >= 0 && row < r && col >= 0 && col < c {
                    let i = row * stride + col;
                    let point = |offset| v2_load(&self.points, (i + offset) as usize);
                    if !valid(
                        point(0),
                        point(1),
                        point(stride),
                        point(stride + 1),
                        self.quad,
                    ) {
                        return false;
                    }
                } else {
                    let (u, v) = (midpoint(col, c), midpoint(row, r));
                    let cell = warp_extrap_cell(
                        u,
                        v,
                        u * c as f32,
                        v * r as f32,
                        r,
                        c,
                        stride,
                        &self.points,
                        &far,
                    );
                    if !valid(cell.p00, cell.p10, cell.p01, cell.p11, false) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn space(quad: bool, mirrored: bool, middle_left: f32) -> OriginalParentSpace {
        let mut points = vec![];
        for row in 0..=2 {
            for col in 0..=2 {
                let x = match (row, col) {
                    (1, 0) => middle_left,
                    (1, 1) => 0.63,
                    _ => col as f32 * 0.5,
                };
                points.push(Vec2::new(
                    (if mirrored { -80. } else { 80. }) * x,
                    30. * row as f32,
                ));
            }
        }
        OriginalParentSpace::from_warp(
            &WarpTransform {
                rows: 2,
                columns: 2,
                quad,
                points: vec![],
                bezier: None,
            },
            &zipzi_contract::evaluation::EvaluatedDeformer {
                points,
                inherited_scale: 1.,
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn pivot_follows_signed_cells_and_extrapolation_without_accumulating_roundoff() {
        for quad in [false, true] {
            for mirrored in [false, true] {
                let parent = space(quad, mirrored, 0.01);
                let press = [0.25 + 1e-11, 0.33];
                let point = |p: [f64; 2]| parent.point(Vec2::new(p[0] as f32, p[1] as f32));
                let start = point(press);
                let mut seed = press;
                for x in [-2.3, -1.3, -0.2, 0., 0.4, 0.5, 0.75, 1., 1.5, 3.2] {
                    let goal = point([x, 0.56]);
                    let delta = [f64::from(goal.x - start.x), f64::from(goal.y - start.y)];
                    seed = parent.displaced_pivot(press, delta, seed).unwrap();
                    assert!(
                        (seed[0] - x).hypot(seed[1] - 0.56) < 0.00005,
                        "{x} -> {seed:?}"
                    );
                }
                assert_eq!(parent.displaced_pivot(press, [0.; 2], seed).unwrap(), press);
            }
        }
    }

    #[test]
    fn a_fold_in_the_virtual_extrapolation_ring_also_prevents_a_unique_inverse() {
        for quad in [false, true] {
            let parent = space(quad, false, -3.);
            assert_eq!(
                parent.local_pivot([20., 10.], [0.5, 0.5]).unwrap_err().code,
                "SINGULAR_PARENT"
            );
        }
    }
}
