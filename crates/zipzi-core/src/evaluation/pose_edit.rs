//! Local inverses for displacements in a captured modeling pose.
use super::GlueOperation;
use crate::{
    skeleton::{BoneWorld, MeshSkinVertex},
    Status, Vec2,
};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type MeshVertex = (String, u32);
pub const MIN_EDIT_GAIN: f64 = 0.05;
type Coefficients = BTreeMap<MeshVertex, f64>;
#[derive(Default, Debug)]
pub struct GlueInverse {
    rows: HashMap<MeshVertex, Coefficients>,
}
impl GlueInverse {
    pub fn new(ops: &[GlueOperation]) -> Self {
        Self::with_budget(ops, usize::MAX, || Ok(())).expect("unlimited Glue inverse")
    }

    pub fn with_budget(
        ops: &[GlueOperation],
        max_bytes: usize,
        mut check: impl FnMut() -> Result<(), Status>,
    ) -> Result<Self, Status> {
        let mut rows: HashMap<MeshVertex, Coefficients> = HashMap::new();
        // Charge each live row and coefficient for its key, tree storage and ID.
        let row_bytes = |key: &MeshVertex, row: &Coefficients| {
            row.keys()
                .fold(128 + key.0.len(), |n, k| n.saturating_add(128 + k.0.len()))
        };
        let mut bytes = 0usize;
        for op in ops {
            check()?;
            let a = (op.mesh_a.clone(), op.vertex_a);
            let b = (op.mesh_b.clone(), op.vertex_b);
            if a == b {
                continue;
            }
            let mut take = |key: &MeshVertex| match rows.remove(key) {
                Some(row) => {
                    bytes -= row_bytes(key, &row);
                    row
                }
                None => BTreeMap::from([(key.clone(), 1.)]),
            };
            let left = take(&a);
            let right = take(&b);
            let inputs = row_bytes(&a, &left).saturating_add(row_bytes(&b, &right));
            // Both operand rows remain live while producing up to two unions.
            if bytes.saturating_add(inputs.saturating_mul(3)) > max_bytes {
                return Err(Status::error(
                    "AUTHORING_MEMORY_LIMIT",
                    "Glue inverse exceeds the workspace budget",
                ));
            }
            for (destination, l, r) in [
                (a, 1. - f64::from(op.amount_a), f64::from(op.amount_a)),
                (b, f64::from(op.amount_b), 1. - f64::from(op.amount_b)),
            ] {
                let mut row = Coefficients::new();
                for (key, value) in &left {
                    *row.entry(key.clone()).or_default() += value * l;
                }
                for (key, value) in &right {
                    *row.entry(key.clone()).or_default() += value * r;
                }
                row.retain(|_, v| v.abs() > 1e-14);
                bytes = bytes.saturating_add(row_bytes(&destination, &row));
                rows.insert(destination, row);
            }
        }
        Ok(Self { rows })
    }
    pub fn diagonal(&self) -> impl Iterator<Item = (&MeshVertex, f64)> {
        self.rows
            .iter()
            .map(|(key, row)| (key, row.get(key).copied().unwrap_or(0.)))
    }
    /// Only selected authored vertices can move. Find the solution nearest
    /// their requested motion when coincident endpoints leave a null space.
    pub fn solve(&self, desired: &[(MeshVertex, Vec2)]) -> Result<Vec<Vec2>, Status> {
        let mut result: Vec<_> = desired.iter().map(|(_, v)| *v).collect();
        if result.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
            return Err(Status::error("NON_FINITE", "Invalid Glue displacement"));
        }
        let slots: HashMap<_, _> = desired
            .iter()
            .enumerate()
            .map(|(i, (v, _))| (v, i))
            .collect();
        if slots.len() != desired.len() {
            return Err(Status::error(
                "DUPLICATE_VERTEX",
                "Repeated displacement destination",
            ));
        }
        let mut equations = vec![Vec::new(); desired.len()];
        let mut neighbors = vec![Vec::new(); desired.len()];
        for (i, (key, _)) in desired.iter().enumerate() {
            if let Some(row) = self.rows.get(key) {
                for (col, weight) in row {
                    if let Some(&j) = slots.get(col) {
                        equations[i].push((j, *weight));
                        if i != j {
                            neighbors[i].push(j);
                            neighbors[j].push(i);
                        }
                    }
                }
            } else {
                equations[i].push((i, 1.));
            }
        }
        let mut visited = HashSet::new();
        for start in 0..desired.len() {
            if !visited.insert(start) {
                continue;
            }
            if neighbors[start].is_empty() && equations[start].as_slice() == [(start, 1.)] {
                continue;
            }
            let mut group = vec![start];
            let mut i = 0;
            while i < group.len() {
                let j = group[i];
                for &k in &neighbors[j] {
                    if visited.insert(k) {
                        group.push(k);
                    }
                }
                i += 1;
            }
            let local: HashMap<_, _> = group
                .iter()
                .enumerate()
                .map(|(i, &slot)| (slot, i))
                .collect();
            let rows: Vec<Vec<_>> = group
                .iter()
                .map(|i| equations[*i].iter().map(|(j, w)| (local[j], *w)).collect())
                .collect();
            let solve = |coord: fn(Vec2) -> f32| {
                let wanted: Vec<_> = group
                    .iter()
                    .map(|i| f64::from(coord(desired[*i].1)))
                    .collect();
                least_squares(&rows, &wanted).ok_or_else(|| {
                    Status::error("GLUE_FIXED_VERTEX", format!(
                        "Glue fixes vertex {}: select the controlling endpoint or use Edit original points",
                        desired[start].0.1,
                    ))
                })
            };
            if group.len() == 1 && rows[0].as_slice() == [(0, 1.)] {
                continue;
            }
            let xs = solve(|p| p.x)?;
            let ys = solve(|p| p.y)?;
            let limit = group
                .iter()
                .map(|i| {
                    let p = desired[*i].1;
                    f64::from(p.x).hypot(p.y.into())
                })
                .fold(0., f64::max)
                / MIN_EDIT_GAIN
                + 0.001;
            for ((i, x), y) in group.into_iter().zip(xs).zip(ys) {
                if x.hypot(y) > limit {
                    return Err(Status::error(
                        "WEAK_GLUE_INFLUENCE",
                        "Glue influence is too weak: use Edit original points",
                    ));
                }
                result[i] = Vec2::new(x as f32, y as f32);
            }
        }
        Ok(result)
    }
}
/// Conjugate gradients on the normal equations, initialized at the requested
/// displacement. Corrections lie in the row space and preserve hidden offsets.
fn least_squares(rows: &[Vec<(usize, f64)>], b: &[f64]) -> Option<Vec<f64>> {
    let product = |x: &[f64]| {
        rows.iter()
            .map(|row| row.iter().map(|(j, w)| x[*j] * w).sum::<f64>())
            .collect::<Vec<_>>()
    };
    let transpose = |r: &[f64]| {
        let mut v = vec![0.; r.len()];
        for (row, ri) in rows.iter().zip(r) {
            for (j, w) in row {
                v[*j] += w * ri;
            }
        }
        v
    };
    let norm = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>();
    let mut x = b.to_vec();
    let mut residual: Vec<_> = b.iter().zip(product(&x)).map(|(a, b)| a - b).collect();
    let mut p = transpose(&residual);
    let mut gamma = norm(&p);
    for _ in 0..(rows.len() * 2 + 2).min(512) {
        if residual.iter().all(|v| v.abs() < 1e-8) {
            break;
        }
        let q = product(&p);
        let denom = norm(&q);
        if denom <= 1e-24 || gamma <= 1e-24 {
            break;
        }
        let alpha = gamma / denom;
        for i in 0..x.len() {
            x[i] += alpha * p[i];
            residual[i] -= alpha * q[i];
        }
        let gradient = transpose(&residual);
        let next = norm(&gradient);
        for (value, g) in p.iter_mut().zip(gradient) {
            *value = g + (next / gamma) * *value;
        }
        gamma = next;
    }
    b.iter()
        .zip(product(&x))
        .all(|(a, b)| (a - b).abs() < 0.0007)
        .then_some(x)
}

pub fn skin_edit_basis(
    vertex: &MeshSkinVertex,
    reference_frame: Option<[f64; 6]>,
    lookup: impl Fn(&str) -> Option<(BoneWorld, BoneWorld)>,
) -> Option<BoneWorld> {
    let mut basis = BoneWorld {
        origin: [0.; 2],
        x_axis: [0.; 2],
        y_axis: [0.; 2],
        direction_scale: None,
    };
    for bind in vertex
        .influences
        .iter()
        .map(|i| &i.bind)
        .filter(|b| b.weight != 0.)
    {
        let (reference, posed) = lookup(&bind.bone_id)?;
        for (direction, column) in [([1., 0.], &mut basis.x_axis), ([0., 1.], &mut basis.y_axis)] {
            let vector = posed.vector(reference.inverse_vector(direction)?);
            for i in 0..2 {
                column[i] += f64::from(bind.weight) * vector[i];
            }
        }
    }
    if let Some(frame) = reference_frame {
        // Differentiate in parent coordinates: F^-1 * skin * F.
        let f = BoneWorld::skin_reference(frame);
        let x = f.inverse_vector(basis.vector(f.x_axis))?;
        let y = f.inverse_vector(basis.vector(f.y_axis))?;
        basis.x_axis = x;
        basis.y_axis = y;
    }
    Some(basis)
}

/// Solve a nonlinear parent locally, starting on the gesture's original branch.
pub fn invert_warp_point(
    desired: Vec2,
    initial: Vec2,
    tolerance: f32,
    forward: impl Fn(Vec2) -> Vec2,
) -> Result<Vec2, Status> {
    let mut point = initial;
    for _ in 0..32 {
        let value = forward(point);
        let dx = f64::from(desired.x) - f64::from(value.x);
        let dy = f64::from(desired.y) - f64::from(value.y);
        if dx.hypot(dy) < f64::from(tolerance) {
            return Ok(point);
        }
        let h = 0.001_f32;
        let du = forward(Vec2::new(point.x + h, point.y));
        let dv = forward(Vec2::new(point.x, point.y + h));
        let basis = BoneWorld {
            origin: [0.; 2],
            x_axis: [
                f64::from(du.x - value.x) / f64::from(h),
                f64::from(du.y - value.y) / f64::from(h),
            ],
            y_axis: [
                f64::from(dv.x - value.x) / f64::from(h),
                f64::from(dv.y - value.y) / f64::from(h),
            ],
            direction_scale: None,
        };
        let [x, y] = basis.authoring_point([dx, dy]).ok_or_else(|| {
            Status::error(
                "SINGULAR_PARENT",
                "The parent deformation is singular at this point",
            )
        })?;
        point = Vec2::new(
            (f64::from(point.x) + x) as f32,
            (f64::from(point.y) + y) as f32,
        );
    }
    Err(Status::error(
        "PARENT_INVERSE_FAILED",
        "Cannot map this drag through the parent deformation",
    ))
}
