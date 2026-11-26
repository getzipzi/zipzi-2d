//! Invert the same cells used by Core's Warp evaluator. The finite lattice is
//! surrounded by the evaluator's extrapolated cells and its affine exterior.
use anyhow::{Result, anyhow, ensure};
use zipzi_core::Vec2;
use zipzi_core::deformers::{PsmVec2, WarpCell, v2_load, warp_extrap_basis, warp_extrap_cell};
use zipzi_core::skeleton::BoneWorld;

type Point = [f64; 2];

#[derive(Debug)]
pub(super) struct WarpInverse {
    cells: Vec<Cell>,
    exterior: BoneWorld,
}

#[derive(Debug)]
struct Cell {
    domain: [Point; 2],
    a: Point,
    b: Point,
    c: Point,
    d: Point,
    quad: bool,
}

fn point(p: PsmVec2) -> Point {
    [f64::from(p.x), f64::from(p.y)]
}

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale(p: Point, s: f64) -> Point {
    [p[0] * s, p[1] * s]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn unit_coordinate(v: f64) -> bool {
    (-1e-6..=1. + 1e-6).contains(&v)
}

impl Cell {
    fn new(domain: [Point; 2], corners: [PsmVec2; 4], quad: bool, sign: f64) -> Result<Self> {
        let [a, p10, p01, p11] = corners.map(point);
        let b = subtract(p10, a);
        let c = subtract(p01, a);
        let d = subtract(subtract(p11, p01), b);
        let b1 = add(b, d);
        let c1 = add(c, d);
        let oriented = |x: Point, y: Point| {
            let area = x[0].hypot(x[1]) * y[0].hypot(y[1]);
            sign * cross(x, y) > 1e-7 * area
        };
        ensure!(
            oriented(b, c) && oriented(b1, c1) && (!quad || (oriented(b, c1) && oriented(b1, c))),
            "The displayed Warp is folded or collapsed"
        );
        Ok(Self {
            domain,
            a,
            b,
            c,
            d,
            quad,
        })
    }

    fn triangle_point(origin: Point, x: Point, y: Point, target: Point) -> Option<Point> {
        let delta = subtract(target, origin);
        let det = cross(x, y);
        let result = [cross(delta, y) / det, cross(x, delta) / det];
        (result.into_iter().all(unit_coordinate) && result[0] + result[1] <= 1. + 1e-6)
            .then_some(result)
    }

    fn solve(&self, target: Point) -> Option<Point> {
        if !self.quad {
            return Self::triangle_point(self.a, self.b, self.c, target).or_else(|| {
                let corner = add(add(self.a, self.b), add(self.c, self.d));
                let x = scale(add(self.b, self.d), -1.);
                let y = scale(add(self.c, self.d), -1.);
                Self::triangle_point(corner, x, y, target).map(|p| [1. - p[0], 1. - p[1]])
            });
        }
        let delta = subtract(target, self.a);
        let a = -cross(self.b, self.d);
        let b = cross(delta, self.d) - cross(self.b, self.c);
        let c = cross(delta, self.c);
        let valid = |u| {
            if !unit_coordinate(u) {
                return None;
            }
            let axis = add(self.c, scale(self.d, u));
            let rest = subtract(delta, scale(self.b, u));
            let v =
                (rest[0] * axis[0] + rest[1] * axis[1]) / (axis[0] * axis[0] + axis[1] * axis[1]);
            unit_coordinate(v).then_some([u, v])
        };
        if a.abs() <= 1e-12 * b.abs() {
            return valid(-c / b);
        }
        let discriminant = b * b - 4. * a * c;
        if discriminant < 0. {
            return None;
        }
        let q = -0.5 * (b + discriminant.sqrt().copysign(b));
        valid(q / a).or_else(|| valid(c / q))
    }

    fn invert(&self, target: Point) -> Option<Point> {
        let uv = self.solve(target)?;
        Some(std::array::from_fn(|axis| {
            let [lo, hi] = self.domain[axis];
            lo + (hi - lo) * uv[axis].clamp(0., 1.)
        }))
    }
}

impl WarpInverse {
    pub(super) fn new(rows: usize, columns: usize, quad: bool, positions: &[f32]) -> Result<Self> {
        ensure!(
            rows > 0 && columns > 0 && positions.len() == (rows + 1) * (columns + 1) * 2,
            "The displayed Warp lattice is unavailable"
        );
        let stride = columns + 1;
        let basis = warp_extrap_basis(positions, rows as i32, columns as i32, stride as i32);
        let exterior = BoneWorld {
            origin: point(basis.center),
            x_axis: point(basis.dpdu),
            y_axis: point(basis.dpdv),
        };
        ensure!(
            exterior.authoring_point(exterior.origin).is_some(),
            "The displayed Warp exterior is singular"
        );
        let sign = cross(exterior.x_axis, exterior.y_axis).signum();
        let grid = |count| {
            std::iter::once(-2.)
                .chain((0..=count).map(|i| i as f64 / count as f64))
                .chain(std::iter::once(3.))
                .collect::<Vec<_>>()
        };
        let u = grid(columns);
        let v = grid(rows);
        let mut cells = Vec::with_capacity((columns + 2) * (rows + 2));
        for (y, v) in v.windows(2).enumerate() {
            for (x, u) in u.windows(2).enumerate() {
                let interior = x > 0 && y > 0 && x <= columns && y <= rows;
                let corners = if interior {
                    let slot = (y - 1) * stride + x - 1;
                    [slot, slot + 1, slot + stride, slot + stride + 1]
                        .map(|slot| v2_load(positions, slot))
                } else {
                    let center_u = (0.5 * (u[0] + u[1])) as f32;
                    let center_v = (0.5 * (v[0] + v[1])) as f32;
                    let WarpCell {
                        p00, p10, p01, p11, ..
                    } = warp_extrap_cell(
                        center_u,
                        center_v,
                        center_u * columns as f32,
                        center_v * rows as f32,
                        rows as i32,
                        columns as i32,
                        stride as i32,
                        positions,
                        &basis,
                    );
                    [p00, p10, p01, p11]
                };
                cells.push(Cell::new(
                    [[u[0], u[1]], [v[0], v[1]]],
                    corners,
                    interior && quad,
                    sign,
                )?);
            }
        }
        Ok(Self { cells, exterior })
    }

    pub(super) fn invert(&self, x: f32, y: f32) -> Result<Vec2> {
        let target = [f64::from(x), f64::from(y)];
        let exterior = self
            .exterior
            .authoring_point(target)
            .ok_or_else(|| anyhow!("The displayed Warp exterior is singular"))?;
        let [u, v] = if exterior.iter().any(|v| *v < -2. || *v > 3.) {
            exterior
        } else {
            self.cells
                .iter()
                .find_map(|cell| cell.invert(target))
                .ok_or_else(|| anyhow!("Cannot locate the pointer in the displayed Warp"))?
        };
        let local = Vec2::new(u as f32, v as f32);
        ensure!(
            local.x.is_finite() && local.y.is_finite(),
            "Invalid Warp position"
        );
        Ok(local)
    }
}
