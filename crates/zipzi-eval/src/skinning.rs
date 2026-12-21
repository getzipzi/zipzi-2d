use super::{BoneWorld, MeshSkinning};
use crate::{Status, Vec2};
use std::collections::{HashMap, HashSet};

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
    weight: f32,
    local: Vec2,
}

#[derive(Clone, Debug)]
struct VertexBinding {
    source: usize,
    end: usize,
}

#[derive(Clone, Debug)]
pub struct PreparedSkinning {
    /// Source vertex slots and exclusive influence ends, in geometry vertex order.
    vertices: Vec<VertexBinding>,
    influences: Vec<Influence>,
}

impl PreparedSkinning {
    pub fn bone_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.influences
            .iter()
            .filter(|i| i.weight != 0.)
            .map(|i| i.bone)
    }

    pub fn new(
        name: &str,
        ids: &[crate::VertexId],
        skinning: &MeshSkinning,
        bones: &HashMap<String, usize>,
    ) -> Result<Self, Status> {
        let invalid = |why: &str| Status::error("INVALID_SKINNING", format!("{name}: {why}"));
        let mut sources: HashMap<_, _> = skinning
            .vertices
            .iter()
            .enumerate()
            .map(|(source, vertex)| (vertex.vertex_id, source))
            .collect();
        if sources.len() != skinning.vertices.len() || sources.len() != ids.len() {
            return Err(invalid("Expected one binding for each mesh vertex"));
        }
        let mut vertices = Vec::with_capacity(ids.len());
        let mut influences = Vec::new();
        for id in ids {
            let source = sources
                .remove(id)
                .ok_or_else(|| invalid("Missing vertex binding"))?;
            let weights = &skinning.vertices[source].influences;
            if weights.is_empty() {
                return Err(invalid("Weighted vertex has no influences"));
            }
            let unique: HashSet<_> = weights.iter().map(|influence| influence.id).collect();
            if unique.len() != weights.len() {
                return Err(Status::error("DUPLICATE_SKIN_INFLUENCE", name));
            }
            for influence in weights {
                let bind = &influence.bind;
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
                    weight: bind.weight,
                    local: bind.local,
                });
            }
            vertices.push(VertexBinding {
                source,
                end: influences.len(),
            });
        }
        Ok(Self {
            vertices,
            influences,
        })
    }

    /// Use the packed bind points when the mesh still owns the admitted skinning
    /// and neither a shape keyform nor a deform channel displaced these points.
    pub fn append_bind_points(&self, worlds: &[BoneWorld], out: &mut Vec<Vec2>) {
        let mut start = 0;
        out.extend(self.vertices.iter().map(|vertex| {
            let influences = &self.influences[start..vertex.end];
            start = vertex.end;
            skin_vertex(
                influences
                    .iter()
                    .map(|i| (&worlds[i.bone], i.local, i.weight)),
            )
        }));
    }
    pub fn apply_bind_points(&self, worlds: &[BoneWorld], positions: &mut [Vec2]) {
        let mut start = 0;
        for (point, vertex) in positions.iter_mut().zip(&self.vertices) {
            *point = skin_vertex(
                self.influences[start..vertex.end]
                    .iter()
                    .map(|i| (&worlds[i.bone], i.local, i.weight)),
            );
            start = vertex.end;
        }
    }

    pub fn apply(
        &self,
        skinning: &MeshSkinning,
        worlds: &[BoneWorld],
        positions: &mut [Vec2],
        offsets: [Option<&[f32]>; 2],
        bind_shape: Option<(&[Vec2], &[BoneWorld])>,
    ) -> Result<(), Status> {
        if offsets
            .iter()
            .flatten()
            .any(|v| v.len() != self.influences.len() * 2)
        {
            return Err(Status::error(
                "INVALID_DEFORM",
                "Expected one offset per bind point",
            ));
        }
        let mut start = 0;
        for (slot, (point, vertex)) in positions.iter_mut().zip(&self.vertices).enumerate() {
            let end = vertex.end;
            // Bind coordinates belong to the evaluated snapshot. The prepared
            // table fixes vertex and influence order for packed deform offsets.
            let source = skinning
                .vertices
                .get(vertex.source)
                .filter(|source| source.influences.len() == end - start)
                .ok_or_else(|| {
                    Status::error("INVALID_SKINNING", "Missing prepared vertex binding")
                })?;
            let shape = bind_shape.and_then(|(base, reference)| {
                let delta = [
                    f64::from(point.x) - f64::from(base[slot].x),
                    f64::from(point.y) - f64::from(base[slot].y),
                ];
                (delta != [0., 0.]).then_some((delta, reference))
            });
            let mut invalid_basis = false;
            *point = skin_vertex(self.influences[start..end].iter().enumerate().map(
                |(index, i)| {
                    let bind = &source.influences[index].bind;
                    let mut local = bind.local;
                    if let Some((delta, reference)) = shape.filter(|_| bind.weight != 0.) {
                        if let Some([x, y]) = reference[i.bone].inverse_vector(delta) {
                            local.x += x as f32;
                            local.y += y as f32;
                        } else {
                            invalid_basis = true;
                        }
                    }
                    for v in offsets.iter().flatten() {
                        let n = 2 * (start + index);
                        local.x += v[n];
                        local.y += v[n + 1];
                    }
                    (&worlds[i.bone], local, bind.weight)
                },
            ));
            if invalid_basis {
                return Err(Status::error(
                    "SINGULAR_BIND_BASIS",
                    "Cannot transform a Mesh shape offset into bone-local space",
                ));
            }
            start = end;
        }
        Ok(())
    }
}
