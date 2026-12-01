use super::{MIN_GAIN, Vertex};
use crate::ModelVector;
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

#[derive(Default, Debug)]
pub(crate) struct GlueMap {
    rows: HashMap<Vertex, GlueRow>,
}

#[derive(Debug)]
pub(crate) struct GlueRow {
    coefficients: HashMap<Vertex, f64>,
    displacement: f32,
    restriction: Option<Arc<str>>,
}

impl GlueRow {
    /// With other displacements fixed at zero, a unit probe only uses the
    /// diagonal. Keep the Glue-only result with the immutable inverse map.
    pub(crate) fn point_restriction(&self, weight: f32) -> Option<Arc<str>> {
        static WEAK_BLEND: LazyLock<Arc<str>> = LazyLock::new(|| {
            "BlendShape influence is too weak; adjust its constraints before editing".into()
        });
        static WEAK_COMBINED: LazyLock<Arc<str>> = LazyLock::new(|| {
            "Glue and BlendShape influence is too weak; adjust its constraints or use Edit original points".into()
        });
        if !weight.is_finite() || weight < MIN_GAIN as f32 {
            return Some(WEAK_BLEND.clone());
        }
        self.restriction.clone().or_else(|| {
            (!(self.displacement / weight <= 1. / MIN_GAIN as f32 + 0.001))
                .then(|| WEAK_COMBINED.clone())
        })
    }
}
impl GlueMap {
    pub fn new(operations: &[zipzi_core::evaluation::GlueOperation]) -> Self {
        let mut rows = HashMap::<Vertex, HashMap<Vertex, f64>>::new();
        for op in operations {
            let a = (op.mesh_a.clone(), op.vertex_a);
            let b = (op.mesh_b.clone(), op.vertex_b);
            if a == b {
                continue;
            }
            let ra = rows
                .entry(a.clone())
                .or_insert_with(|| HashMap::from([(a.clone(), 1.)]))
                .clone();
            let rb = rows
                .entry(b.clone())
                .or_insert_with(|| HashMap::from([(b.clone(), 1.)]))
                .clone();
            let mix = |amount: f64| {
                let mut row = HashMap::new();
                for (k, v) in &ra {
                    *row.entry(k.clone()).or_default() += v * (1. - amount);
                }
                for (k, v) in &rb {
                    *row.entry(k.clone()).or_default() += v * amount;
                }
                row.retain(|_, v: &mut f64| v.abs() > 1e-14);
                row
            };
            rows.insert(a, mix(f64::from(op.amount_a)));
            rows.insert(b, mix(1. - f64::from(op.amount_b)));
        }
        let rows = rows.into_iter().map(|(vertex, coefficients)| {
            let gain = coefficients.get(&vertex).copied().unwrap_or(0.).abs();
            let displacement = gain.recip();
            let restriction = if !(gain >= 1e-8) {
                Some(Arc::from(format!(
                    "Glue fixes vertex {}: select the controlling endpoint or use Edit original points",
                    vertex.1
                )))
            } else if displacement > 1. / MIN_GAIN + 0.001 {
                Some(Arc::from("Glue influence is too weak: use Edit original points"))
            } else {
                None
            };
            (vertex, GlueRow { coefficients, displacement: displacement as f32, restriction })
        }).collect();
        Self { rows }
    }

    pub(crate) fn point_rows(&self) -> impl Iterator<Item = (&Vertex, &GlueRow)> {
        self.rows.iter()
    }

    #[cfg(test)]
    pub(crate) fn check_point_drag(&self, vertex: &Vertex, weight: f32) -> Result<()> {
        ensure!(
            weight.is_finite() && weight >= MIN_GAIN as f32,
            "BlendShape influence is too weak; adjust its constraints before editing"
        );
        match self
            .rows
            .get(vertex)
            .and_then(|row| row.point_restriction(weight))
        {
            Some(reason) => Err(anyhow::anyhow!("{reason}")),
            None => Ok(()),
        }
    }

    /// Probe the same translation and amplification limits as the actual drag.
    pub(crate) fn check_drag(
        &self,
        vertices: &[(Vertex, f32)],
        original_points: bool,
    ) -> Result<()> {
        ensure!(
            vertices
                .iter()
                .all(|(_, w)| w.is_finite() && *w >= MIN_GAIN as f32),
            "BlendShape influence is too weak; adjust its constraints before editing"
        );
        if original_points {
            return Ok(());
        }
        // Unaffected vertices share their object's decision; only Glue sources
        // need a joint inverse. This keeps large marquee selections cheap.
        let affected: Vec<_> = vertices
            .iter()
            .filter(|(v, _)| self.rows.contains_key(v))
            .collect();
        let requested: Vec<_> = affected
            .iter()
            .map(|(v, _)| (v.clone(), ModelVector { x: 1., y: 0. }))
            .collect();
        let solved = self.solve(&requested)?;
        ensure!(
            solved
                .iter()
                .zip(affected)
                .all(|(d, (_, w))| d.x.hypot(d.y) / w <= 1. / MIN_GAIN as f32 + 0.001),
            "Glue and BlendShape influence is too weak; adjust its constraints or use Edit original points"
        );
        Ok(())
    }
    /// Solve each connected selected group jointly. The reference displacement
    /// is the intended gesture: retaining its null-space component prevents a
    /// coincident pair from losing its hidden separation during a common move.
    pub fn solve(&self, desired: &[(Vertex, ModelVector)]) -> Result<Vec<ModelVector>> {
        let slots: HashMap<_, _> = desired
            .iter()
            .enumerate()
            .map(|(i, (v, _))| (v, i))
            .collect();
        let mut adjacency = vec![Vec::new(); desired.len()];
        for (i, (v, _)) in desired.iter().enumerate() {
            if let Some(row) = self.rows.get(v) {
                for key in row.coefficients.keys() {
                    if let Some(&j) = slots.get(key) {
                        adjacency[i].push(j);
                        adjacency[j].push(i);
                    }
                }
            }
        }
        let mut result: Vec<_> = desired.iter().map(|(_, d)| *d).collect();
        let mut visited = HashSet::new();
        for start in 0..desired.len() {
            if !visited.insert(start) {
                continue;
            }
            let mut group = vec![start];
            let mut at = 0;
            while at < group.len() {
                for &j in &adjacency[group[at]] {
                    if visited.insert(j) {
                        group.push(j);
                    }
                }
                at += 1;
            }
            let mut basis: Vec<(Vec<f64>, [f64; 2])> = Vec::new();
            for &i in &group {
                let vertex = &desired[i].0;
                let mut row: Vec<_> = group
                    .iter()
                    .map(|&j| {
                        self.rows
                            .get(vertex)
                            .map_or(if i == j { 1. } else { 0. }, |r| {
                                r.coefficients.get(&desired[j].0).copied().unwrap_or(0.)
                            })
                    })
                    .collect();
                let mut rhs = [f64::from(desired[i].1.x), f64::from(desired[i].1.y)];
                // Reorthogonalize for long chains and nearly dependent rows.
                for _ in 0..2 {
                    for (q, value) in &basis {
                        let dot: f64 = row.iter().zip(q).map(|(a, b)| a * b).sum();
                        for (a, b) in row.iter_mut().zip(q) {
                            *a -= dot * b;
                        }
                        for k in 0..2 {
                            rhs[k] -= dot * value[k];
                        }
                    }
                }
                let norm = row.iter().map(|v| v * v).sum::<f64>().sqrt();
                if norm < 1e-8 {
                    ensure!(
                        rhs[0].hypot(rhs[1]) < 0.001,
                        "Glue fixes vertex {}: select the controlling endpoint or use Edit original points",
                        vertex.1
                    );
                    continue;
                }
                for v in &mut row {
                    *v /= norm;
                }
                basis.push((row, [rhs[0] / norm, rhs[1] / norm]));
            }
            let reference: Vec<_> = group
                .iter()
                .map(|&i| [f64::from(desired[i].1.x), f64::from(desired[i].1.y)])
                .collect();
            let mut solved = reference.clone();
            for (q, value) in basis {
                for k in 0..2 {
                    let residual =
                        value[k] - q.iter().zip(&reference).map(|(a, b)| a * b[k]).sum::<f64>();
                    for (p, a) in solved.iter_mut().zip(&q) {
                        p[k] += a * residual;
                    }
                }
            }
            let limit = reference
                .iter()
                .map(|p| p[0].hypot(p[1]))
                .fold(0_f64, f64::max)
                / MIN_GAIN
                + 0.001;
            ensure!(
                solved.iter().all(|p| p[0].hypot(p[1]) <= limit),
                "Glue influence is too weak: use Edit original points"
            );
            for (i, p) in group.into_iter().zip(solved) {
                ensure!(p.iter().all(|v| v.is_finite()), "Invalid Glue inverse");
                result[i] = ModelVector {
                    x: p[0] as f32,
                    y: p[1] as f32,
                };
            }
        }
        Ok(result)
    }
}
