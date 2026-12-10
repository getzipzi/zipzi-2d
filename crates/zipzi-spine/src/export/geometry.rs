use super::*;
use zipzi_core::{Mesh, Vec2, VertexId};

/// Source vertex indices in editable Spine order, with the hull first.
pub(super) struct Layout {
    pub order: Vec<usize>,
    hull: usize,
}
impl Layout {
    pub fn new(mesh: &Mesh) -> Result<Self, Status> {
        let mut boundary = match &mesh.meshing {
            Some(m) => m.boundary.clone(),
            None => zipzi_core::geometry::triangle_boundary(&mesh.triangles)
                .map_err(|e| problem(&mesh.id, &e.message))?,
        };
        let indices: HashMap<_, _> = mesh
            .vertex_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        // Clockwise in model space, clockwise in the original image (V up).
        let area: f64 = boundary
            .iter()
            .zip(boundary.iter().cycle().skip(1))
            .map(|(a, b)| {
                let (p, q) = (mesh.uvs[indices[a]], mesh.uvs[indices[b]]);
                f64::from(p.x) * f64::from(q.y) - f64::from(p.y) * f64::from(q.x)
            })
            .sum();
        if area == 0. {
            return Err(problem(&mesh.id, "Degenerate UV hull"));
        }
        if area > 0. {
            boundary[1..].reverse();
        }
        let hull = boundary.len();
        let mut order: Vec<_> = boundary.iter().map(|v| indices[v]).collect();
        let outer: HashSet<_> = boundary.into_iter().collect();
        order.extend(
            mesh.vertex_ids
                .iter()
                .enumerate()
                .filter(|(_, v)| !outer.contains(v))
                .map(|(i, _)| i),
        );
        Ok(Self { order, hull })
    }

    pub fn attachment(
        &self,
        mesh: &Mesh,
        path: &str,
        image_size: [u32; 2],
        bones: &HashMap<String, usize>,
    ) -> Result<Value, Status> {
        let indices: HashMap<_, _> = self
            .order
            .iter()
            .enumerate()
            .map(|(new, &old)| (mesh.vertex_ids[old], new))
            .collect();
        let uvs: Vec<_> = self
            .order
            .iter()
            .flat_map(|&i| [mesh.uvs[i].x, 1. - mesh.uvs[i].y])
            .collect();
        let triangles: Vec<_> = mesh
            .triangles
            .iter()
            .flatten()
            .map(|v| indices[v])
            .collect();
        let vertices = vertices(
            &mesh.vertex_ids,
            &mesh.base_positions,
            mesh.skinning.as_deref(),
            &self.order,
            bones,
        );
        let app = mesh.appearance;
        let color = color(
            [
                app.multiply[0],
                app.multiply[1],
                app.multiply[2],
                if mesh.enabled { app.opacity } else { 0. },
            ],
            &mesh.id,
        )?;
        // The editor expects the boundary as well as user-defined internal edges.
        // Spine edge indices address coordinates (two per vertex).
        let mut edges: Vec<_> = (0..self.hull).map(|i| [i, (i + 1) % self.hull]).collect();
        let mut seen: HashSet<_> = edges.iter().map(|&[a, b]| (a.min(b), a.max(b))).collect();
        for constraint in mesh.meshing.iter().flat_map(|m| &m.constraints) {
            let [a, b] = constraint.endpoints.map(|v| indices[&v]);
            if seen.insert((a.min(b), a.max(b))) {
                edges.push([a, b]);
            }
        }
        let edges: Vec<_> = edges.into_iter().flatten().map(|i| 2 * i).collect();
        let [width, height] = image_size;
        Ok(
            json!({"type":"mesh","path":path,"width":width,"height":height,"uvs":uvs,"vertices":vertices,"triangles":triangles,"hull":self.hull,"edges":edges,"color":color}),
        )
    }
}
/// One bone's consolidated bind entry for Spine export, plus the blend weights
/// combining its source influence indices when a vertex carries duplicate bones.
pub(super) struct ExportInfluence<'a> {
    pub bone_id: &'a str,
    pub local: Vec2,
    pub weight: f32,
    pub sources: Vec<(usize, f64)>,
}

pub(super) fn consolidate_vertex_influences(
    influences: &[MeshSkinInfluence],
) -> Vec<ExportInfluence<'_>> {
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    let mut by_bone: HashMap<&str, usize> = HashMap::new();
    for (index, influence) in influences.iter().enumerate() {
        let bone_id = influence.bind.bone_id.as_str();
        if let Some(&slot) = by_bone.get(bone_id) {
            groups[slot].1.push(index);
        } else {
            let slot = groups.len();
            by_bone.insert(bone_id, slot);
            groups.push((bone_id, vec![index]));
        }
    }
    groups
        .into_iter()
        .map(|(bone_id, indices)| {
            if indices.len() == 1 {
                let index = indices[0];
                let bind = &influences[index].bind;
                return ExportInfluence {
                    bone_id,
                    local: bind.local,
                    weight: bind.weight,
                    sources: vec![(index, 1.)],
                };
            }
            let total: f64 = indices
                .iter()
                .map(|&index| f64::from(influences[index].bind.weight))
                .sum();
            let mut local = [0.; 2];
            let mut sources = Vec::with_capacity(indices.len());
            if total > 0. {
                for index in indices {
                    let bind = &influences[index].bind;
                    let w = f64::from(bind.weight);
                    if w != 0. {
                        let alpha = w / total;
                        local[0] += f64::from(bind.local.x) * alpha;
                        local[1] += f64::from(bind.local.y) * alpha;
                        sources.push((index, alpha));
                    }
                }
            } else {
                let alpha = 1. / indices.len() as f64;
                for index in indices {
                    let bind = &influences[index].bind;
                    local[0] += f64::from(bind.local.x) * alpha;
                    local[1] += f64::from(bind.local.y) * alpha;
                    sources.push((index, alpha));
                }
            }
            ExportInfluence {
                bone_id,
                local: Vec2::new(local[0] as f32, local[1] as f32),
                weight: total as f32,
                sources,
            }
        })
        .collect()
}

pub(super) fn vertices(
    ids: &[VertexId],
    positions: &[Vec2],
    weights: Option<&MeshSkinning>,
    order: &[usize],
    bones: &HashMap<String, usize>,
) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(weights) = weights {
        let weights: HashMap<_, _> = weights
            .vertices
            .iter()
            .map(|v| (v.vertex_id, &v.influences))
            .collect();
        for &i in order {
            let inf = consolidate_vertex_influences(weights[&ids[i]]);
            out.push(json!(inf.len()));
            for v in inf {
                out.extend([
                    json!(bones[v.bone_id]),
                    json!(v.local.x),
                    json!(v.local.y),
                    json!(v.weight),
                ]);
            }
        }
    } else {
        for &i in order {
            out.extend([json!(positions[i].x), json!(positions[i].y)]);
        }
    }
    out
}

pub(super) fn control(
    shape: &ControlShape,
    bones: &HashMap<String, usize>,
    doc: &zipzi_core::state::DocumentState,
) -> Value {
    let mut v = match &shape.kind {
        ControlKind::Point { rotation } => {
            return json!({"type":"point","x":shape.vertices[0].x,"y":shape.vertices[0].y,"rotation":rotation})
        }
        ControlKind::BoundingBox => json!({"type":"boundingbox"}),
        ControlKind::Clipping {
            end_slot,
            convex,
            inverse,
        } => {
            let mut attachment = json!({"type":"clipping", "convex":convex, "inverse":inverse});
            if let Some(end) = end_slot.as_deref().and_then(|id| doc.slot(id)) {
                attachment["end"] = json!(end.name);
            }
            attachment
        }
        ControlKind::Path {
            closed,
            constant_speed,
            lengths,
        } => {
            json!({"type":"path","closed":closed,"constantSpeed":constant_speed,"lengths":lengths})
        }
    };
    v["vertexCount"] = json!(shape.vertices.len());
    v["vertices"] = json!(vertices(
        &shape.vertex_ids,
        &shape.vertices,
        shape.skinning.as_ref(),
        &(0..shape.vertices.len()).collect::<Vec<_>>(),
        bones
    ));
    v
}
