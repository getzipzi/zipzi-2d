use super::{MIN_GAIN, Vertex};
use crate::ModelVector;
use anyhow::{Result, ensure};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

#[derive(Default, Debug)]
pub(crate) struct GlueMap {
    inverse: zipzi_core::evaluation::pose_edit::GlueInverse,
    rows: HashMap<Vertex, GlueRow>,
}

#[derive(Debug)]
pub(crate) struct GlueRow {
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
        let inverse = zipzi_core::evaluation::pose_edit::GlueInverse::new(operations);
        let rows=inverse.diagonal().map(|(vertex,gain)| {
            let gain=gain.abs();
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
            (vertex.clone(), GlueRow { displacement: displacement as f32, restriction })
        }).collect();
        Self { rows, inverse }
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
        let requested = desired
            .iter()
            .map(|(v, d)| (v.clone(), zipzi_core::Vec2::new(d.x, d.y)))
            .collect::<Vec<_>>();
        self.inverse
            .solve(&requested)
            .map(|solved| {
                solved
                    .into_iter()
                    .map(|p| ModelVector { x: p.x, y: p.y })
                    .collect()
            })
            .map_err(|err| anyhow::anyhow!("{}", err.message))
    }
}
