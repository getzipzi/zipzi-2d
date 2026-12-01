//! Bounded inspection of explicitly selected vertices inside one evaluation.
use crate::{Mesh, Status, Vec2};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct VertexTrace {
    pub mesh_id: String,
    pub vertex_ids: Vec<u32>,
    pub space_parent: Option<zipzi_contract::model::SpaceParentId>,
    pub parameters: std::collections::BTreeMap<String, f32>,
    #[serde(skip)]
    indices: Vec<usize>,
    pub stages: Vec<PositionStage>,
    pub keyforms: Vec<KeyformContribution>,
    pub glue: Vec<GlueStep>,
}

#[derive(Debug, Serialize)]
pub struct PositionStage {
    pub stage: &'static str,
    pub positions: Vec<Vec2>,
}

#[derive(Debug, Serialize)]
pub struct KeyformContribution {
    pub kind: &'static str,
    pub binding_id: String,
    pub sample_ids: Vec<String>,
    pub weight: f32,
}

#[derive(Debug, Serialize)]
pub struct GlueStep {
    pub glue_id: String,
    pub pair_id: String,
    pub vertex_id: u32,
    pub amount: f32,
    pub position: Vec2,
}

impl VertexTrace {
    pub fn new(mesh: &Mesh, ids: &[u32]) -> Result<Self, Status> {
        if ids.len() > 4096 {
            return Err(Status::error(
                "RESOURCE_LIMIT",
                "At most 4096 traced vertices",
            ));
        }
        let offsets: std::collections::HashMap<_, _> = mesh
            .vertex_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i))
            .collect();
        let indices = ids
            .iter()
            .map(|id| {
                offsets
                    .get(id)
                    .copied()
                    .ok_or_else(|| Status::error("MISSING_VERTEX", id.to_string()))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            mesh_id: mesh.id.clone(),
            vertex_ids: ids.to_vec(),
            space_parent: mesh.parent_id.clone(),
            parameters: Default::default(),
            indices,
            stages: vec![],
            keyforms: vec![],
            glue: vec![],
        })
    }
    pub(super) fn stage(&mut self, stage: &'static str, positions: &[Vec2]) {
        self.stages.push(PositionStage {
            stage,
            positions: self.indices.iter().map(|&i| positions[i]).collect(),
        });
    }
    pub(super) fn form(
        &mut self,
        kind: &'static str,
        id: &str,
        samples: &[String],
        weight: f32,
    ) -> Result<(), Status> {
        if self.keyforms.len() >= 4096 {
            return Err(Status::error(
                "RESOURCE_LIMIT",
                "Keyform trace limit exceeded",
            ));
        }
        self.keyforms.push(KeyformContribution {
            kind,
            binding_id: id.into(),
            sample_ids: samples.to_vec(),
            weight,
        });
        Ok(())
    }
    pub(super) fn glue_step(
        &mut self,
        gid: &str,
        pair: &str,
        vertex: u32,
        amount: f32,
        position: Vec2,
    ) -> Result<(), Status> {
        if self.vertex_ids.contains(&vertex) {
            if self.glue.len() >= 4096 {
                return Err(Status::error("RESOURCE_LIMIT", "Glue trace limit exceeded"));
            }
            self.glue.push(GlueStep {
                glue_id: gid.into(),
                pair_id: pair.into(),
                vertex_id: vertex,
                amount,
                position,
            });
        }
        Ok(())
    }
    pub(super) fn reset(&mut self, mesh: &Mesh) -> Result<(), Status> {
        if self
            .indices
            .iter()
            .zip(&self.vertex_ids)
            .any(|(&i, id)| mesh.vertex_ids.get(i) != Some(id))
        {
            return Err(Status::error(
                "STALE_VERTEX_TRACE",
                "Vertex IDs changed after preparing the trace",
            ));
        }
        self.parameters.clear();
        self.stages.clear();
        self.keyforms.clear();
        self.glue.clear();
        Ok(())
    }
}
