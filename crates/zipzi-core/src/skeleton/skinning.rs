use super::{BoneWorld, WeightedVertex};
use crate::{Status, Vec2};
use std::collections::HashMap;

/// Transform each authored bind point by its own bone, accumulating in source order.
pub fn skin_vertex<'a>(influences: impl Iterator<Item = (&'a BoneWorld, Vec2, f32)>) -> Vec2 {
    let mut sum = [0.0_f64; 2];
    for (world, local, weight) in influences {
        let [x, y] = world.point([f64::from(local.x), f64::from(local.y)]);
        sum[0] += x * f64::from(weight);
        sum[1] += y * f64::from(weight);
    }
    Vec2::new(sum[0] as f32, sum[1] as f32)
}

#[derive(Clone, Debug)]
struct Influence {
    bone: usize,
    local: Vec2,
    weight: f32,
}

#[derive(Clone, Debug)]
pub(super) struct PreparedSkinning {
    /// Exclusive ends into a contiguous influence array, in mesh vertex order.
    ends: Vec<usize>,
    influences: Vec<Influence>,
}

impl PreparedSkinning {
    pub(super) fn bone_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.influences
            .iter()
            .filter(|i| i.weight != 0.)
            .map(|i| i.bone)
    }

    pub(super) fn new(
        mesh: &crate::Mesh,
        weights: &[WeightedVertex],
        bones: &HashMap<&str, usize>,
    ) -> Result<Self, Status> {
        Self::vertices(&mesh.id, &mesh.vertex_ids, weights, bones)
    }
    pub(super) fn vertices(
        name: &str,
        ids: &[crate::VertexId],
        weights: &[WeightedVertex],
        bones: &HashMap<&str, usize>,
    ) -> Result<Self, Status> {
        let invalid = |why: &str| Status::error("INVALID_SKINNING", format!("{name}: {why}"));
        let mut vertices: HashMap<_, _> = weights.iter().map(|v| (v.vertex_id, v)).collect();
        if vertices.len() != weights.len() || weights.len() != ids.len() {
            return Err(invalid("Expected one binding for each mesh vertex"));
        }
        let mut ends = Vec::with_capacity(vertices.len());
        let mut influences = Vec::new();
        for id in ids {
            let vertex = vertices
                .remove(id)
                .ok_or_else(|| invalid("Missing vertex binding"))?;
            if vertex.influences.is_empty() {
                return Err(invalid("Weighted vertex has no influences"));
            }
            for bind in &vertex.influences {
                let &bone = bones
                    .get(bind.bone_id.as_str())
                    .ok_or_else(|| invalid("Unknown influence bone"))?;
                if !bind.weight.is_finite()
                    || bind.weight < 0.
                    || !bind.local.x.is_finite()
                    || !bind.local.y.is_finite()
                {
                    return Err(invalid("Invalid bind coordinates or weight"));
                }
                influences.push(Influence {
                    bone,
                    local: bind.local,
                    weight: bind.weight,
                });
            }
            ends.push(influences.len());
        }
        Ok(Self { ends, influences })
    }

    pub(super) fn apply(
        &self,
        worlds: &[BoneWorld],
        positions: &mut [Vec2],
        offsets: Option<&[f32]>,
    ) -> Result<(), Status> {
        if offsets.is_some_and(|v| v.len() != self.influences.len() * 2) {
            return Err(Status::error(
                "INVALID_DEFORM",
                "Expected one offset per bind point",
            ));
        }
        let mut start = 0;
        for (point, &end) in positions.iter_mut().zip(&self.ends) {
            *point = skin_vertex(self.influences[start..end].iter().enumerate().map(
                |(index, i)| {
                    let mut local = i.local;
                    if let Some(v) = offsets {
                        let n = 2 * (start + index);
                        local.x += v[n];
                        local.y += v[n + 1];
                    }
                    (&worlds[i.bone], local, i.weight)
                },
            ));
            start = end;
        }
        Ok(())
    }
}
