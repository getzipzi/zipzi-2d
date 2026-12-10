use super::*;
use zipzi_core::{Mesh, Vec2, VertexId};

/// Source vertex indices in editable Spine order, with the hull first.
pub(super) struct Layout {
    pub order: Vec<usize>,
    hull: usize,
    faces: Vec<usize>,
}
impl Layout {
    pub fn islands(mesh: &Mesh) -> Result<Vec<Self>, SpineIssue> {
        let indices: HashMap<_, _> = mesh
            .vertex_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let topology_issue = |code, message: String| SpineIssue {
            code,
            stage: "mesh_layout",
            clip_id: None,
            details: Default::default(),
            object_id: mesh.id.clone(),
            message,
            suggestion: "Inspect the indicated mesh boundary before exporting to Spine.",
        };
        let faces = || (0..mesh.triangles.len()).collect::<Vec<_>>();
        if let Some(boundary) = mesh.meshing.as_ref().map(|m| m.boundary.clone()) {
            return Ok(vec![Self::component(
                mesh,
                &indices,
                boundary,
                faces(),
                (0..mesh.vertex_ids.len()).collect(),
            )?]);
        }
        // Partition the original triangles by shared edges so vertex-touching islands split cleanly.
        let mut incident = HashMap::<(VertexId, VertexId), Vec<usize>>::new();
        for (face, triangle) in mesh.triangles.iter().enumerate() {
            for i in 0..3 {
                let (a, b) = (triangle[i], triangle[(i + 1) % 3]);
                incident.entry((a.min(b), a.max(b))).or_default().push(face);
            }
        }
        let mut visited = vec![false; mesh.triangles.len()];
        let mut layouts = Vec::new();
        for start in 0..visited.len() {
            if visited[start] {
                continue;
            }
            let mut pending = vec![start];
            visited[start] = true;
            let mut faces = Vec::new();
            let mut vertices = Vec::new();
            while let Some(face) = pending.pop() {
                faces.push(face);
                let triangle = mesh.triangles[face];
                for i in 0..3 {
                    let (a, b) = (triangle[i], triangle[(i + 1) % 3]);
                    vertices.push(indices[&a]);
                    if let Some(neighbors) = incident.get_mut(&(a.min(b), a.max(b))) {
                        for neighbor in neighbors.drain(..) {
                            if !std::mem::replace(&mut visited[neighbor], true) {
                                pending.push(neighbor);
                            }
                        }
                    }
                }
            }
            faces.sort_unstable();
            vertices.sort_unstable();
            vertices.dedup();
            let triangles: Vec<_> = faces.iter().map(|&i| mesh.triangles[i]).collect();
            let mut boundaries = zipzi_core::geometry::triangle_boundary_loops(&triangles)
                .map_err(|e| topology_issue("SPINE_MESH_INVALID_BOUNDARY", e.message))?;
            if boundaries.len() != 1 {
                let mut issue = topology_issue(
                    "SPINE_MESH_MULTIPLE_BOUNDARIES",
                    format!(
                        "Connected island {} has {} boundary loops",
                        layouts.len() + 1,
                        boundaries.len()
                    ),
                );
                issue
                    .details
                    .insert("boundary_count".into(), boundaries.len());
                issue.details.insert("island_index".into(), layouts.len());
                return Err(issue);
            }
            if layouts.is_empty() && faces.len() == mesh.triangles.len() {
                vertices = (0..mesh.vertex_ids.len()).collect();
            }
            let boundary = boundaries.pop().unwrap();
            layouts.push(Self::component(mesh, &indices, boundary, faces, vertices)?);
        }
        if layouts.is_empty() {
            return Err(topology_issue(
                "SPINE_MESH_INVALID_BOUNDARY",
                "Mesh has no triangles".into(),
            ));
        }
        Ok(layouts)
    }

    fn component(
        mesh: &Mesh,
        indices: &HashMap<VertexId, usize>,
        mut boundary: Vec<VertexId>,
        faces: Vec<usize>,
        vertices: Vec<usize>,
    ) -> Result<Self, SpineIssue> {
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
            return Err(SpineIssue {
                code: "SPINE_MESH_DEGENERATE_HULL",
                stage: "mesh_layout",
                clip_id: None,
                details: Default::default(),
                object_id: mesh.id.clone(),
                message: "Degenerate UV hull".into(),
                suggestion: "Inspect the UV coordinates of the mesh boundary.",
            });
        }
        if area > 0. {
            boundary[1..].reverse();
        }
        let hull = boundary.len();
        let mut order: Vec<_> = boundary.iter().map(|v| indices[v]).collect();
        let outer: HashSet<_> = boundary.into_iter().collect();
        order.extend(
            vertices
                .into_iter()
                .filter(|&i| !outer.contains(&mesh.vertex_ids[i])),
        );
        Ok(Self { order, hull, faces })
    }

    pub fn attachment(
        &self,
        mesh: &Mesh,
        weights: Option<&VertexWeights>,
        path: &str,
        image_size: [u32; 2],
        bones: &HashMap<String, usize>,
    ) -> Result<Value, EncodeError> {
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
        let triangles: Vec<_> = self
            .faces
            .iter()
            .flat_map(|&face| &mesh.triangles[face])
            .map(|v| indices[v])
            .collect();
        let vertices = vertices(
            &mesh.vertex_ids,
            &mesh.base_positions,
            weights,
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

pub(super) type VertexWeights<'a> = HashMap<VertexId, &'a [MeshSkinInfluence]>;

pub(super) fn vertex_weights(skinning: &MeshSkinning) -> VertexWeights<'_> {
    skinning
        .vertices
        .iter()
        .map(|v| (v.vertex_id, v.influences.as_slice()))
        .collect()
}

pub(super) fn vertices(
    ids: &[VertexId],
    positions: &[Vec2],
    weights: Option<&VertexWeights>,
    order: &[usize],
    bones: &HashMap<String, usize>,
) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(weights) = weights {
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
        shape.skinning.as_ref().map(vertex_weights).as_ref(),
        &(0..shape.vertices.len()).collect::<Vec<_>>(),
        bones
    ));
    v
}
