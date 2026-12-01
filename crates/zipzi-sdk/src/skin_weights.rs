//! Read-only diagnostics joining stable authored vertices to their evaluated geometry.
use std::collections::HashMap;

use serde::{Serialize, Serializer};
use zipzi_contract::{
    kernel_tasks::SampleSkinWeights, model::SpaceParentId, skeleton::MeshSkinInfluence,
};
use zipzi_core::{state::DocumentState, DrawableFrame, Mesh, Status, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingKind {
    Weighted,
    RigidParent,
    Unweighted,
}

pub fn binding(mesh: &Mesh) -> (BindingKind, Option<&str>) {
    let parent = match mesh.parent_id.as_ref() {
        Some(SpaceParentId::Bone(id)) => Some(id.as_str()),
        _ => None,
    };
    let kind = if mesh.skinning.is_some() {
        BindingKind::Weighted
    } else if parent.is_some() {
        BindingKind::RigidParent
    } else {
        BindingKind::Unweighted
    };
    (kind, parent)
}

/// Values in drawable vertex order. Multiple binds to the same bone can have distinct local points.
pub fn weights_for_bone(mesh: &Mesh, bone: &str) -> Result<Vec<f64>, Status> {
    let Some(skin) = &mesh.skinning else {
        return Ok(Vec::new());
    };
    let by_id: HashMap<_, _> = skin
        .vertices
        .iter()
        .map(|v| {
            let weight = v
                .influences
                .iter()
                .filter(|i| i.bind.bone_id == bone)
                .map(|i| f64::from(i.bind.weight))
                .sum::<f64>();
            (v.vertex_id, weight)
        })
        .collect();
    mesh.vertex_ids
        .iter()
        .map(|id| {
            by_id
                .get(id)
                .copied()
                .ok_or_else(|| Status::error("INVALID_SKINNING", "Missing vertex binding"))
        })
        .collect()
}

#[derive(Serialize)]
pub struct VertexWeights<'a> {
    vertex_id: u32,
    position: Vec2,
    #[serde(serialize_with = "serialize_influences")]
    influences: &'a [MeshSkinInfluence],
}

fn serialize_influences<S: Serializer>(
    items: &[MeshSkinInfluence],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Influence<'a> {
        influence_id: u32,
        bone_id: &'a str,
        bind_local: Vec2,
        weight: f32,
    }
    serializer.collect_seq(items.iter().map(|i| Influence {
        influence_id: i.id,
        bone_id: &i.bind.bone_id,
        bind_local: i.bind.local,
        weight: i.bind.weight,
    }))
}

#[derive(Serialize)]
pub struct SampledWeights<'a> {
    mesh_id: &'a str,
    binding: BindingKind,
    parent_bone_id: Option<&'a str>,
    vertices: Vec<VertexWeights<'a>>,
}

pub fn sample<'a>(
    doc: &'a DocumentState,
    frame: &DrawableFrame,
    request: &SampleSkinWeights,
) -> Result<SampledWeights<'a>, Status> {
    if request.vertex_ids.len() > 4096 {
        return Err(Status::error(
            "RESOURCE_LIMIT",
            "At most 4096 skin weight vertices per sample",
        ));
    }
    let mesh = doc
        .mesh(&request.mesh_id)
        .ok_or_else(|| Status::error("MISSING_MESH", &request.mesh_id))?;
    let drawable = frame
        .drawables
        .iter()
        .find(|d| d.id == mesh.id)
        .ok_or_else(|| Status::error("MISSING_DRAWABLE", &mesh.id))?;
    let positions: HashMap<_, _> = mesh
        .vertex_ids
        .iter()
        .copied()
        .zip(drawable.positions.iter().copied())
        .collect();
    let binds: HashMap<_, _> = mesh
        .skinning
        .iter()
        .flat_map(|s| s.vertices.iter())
        .map(|v| (v.vertex_id, v.influences.as_slice()))
        .collect();
    let mut vertices = Vec::with_capacity(request.vertex_ids.len());
    for &id in &request.vertex_ids {
        let position = *positions
            .get(&id)
            .ok_or_else(|| Status::error("MISSING_VERTEX", id.to_string()))?;
        vertices.push(VertexWeights {
            vertex_id: id,
            position,
            influences: binds.get(&id).copied().unwrap_or_default(),
        });
    }
    let (binding, parent_bone_id) = binding(mesh);
    Ok(SampledWeights {
        mesh_id: &mesh.id,
        binding,
        parent_bone_id,
        vertices,
    })
}
