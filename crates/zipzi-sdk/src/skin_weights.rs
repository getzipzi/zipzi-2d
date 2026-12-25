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
    if let Some(t) = doc
        .transform(&request.mesh_id)
        .filter(|t| t.warp().is_some())
    {
        let grid = frame
            .deformers
            .iter()
            .find(|d| d.id == t.id)
            .ok_or_else(|| Status::error("MISSING_TRANSFORM", &t.id))?;
        let mut vertices = Vec::with_capacity(request.vertex_ids.len());
        for &vertex_id in &request.vertex_ids {
            let i = vertex_id.wrapping_sub(1) as usize;
            let position = *grid
                .points
                .get(i)
                .ok_or_else(|| Status::error("MISSING_VERTEX", vertex_id.to_string()))?;
            let influences = t
                .warp_skinning
                .as_ref()
                .map_or(&[][..], |s| s.binding.vertices[i].influences.as_slice());
            vertices.push(VertexWeights {
                vertex_id,
                position,
                influences,
            });
        }
        let parent_bone_id = match &t.parent_id {
            Some(SpaceParentId::Bone(b)) => Some(b.as_str()),
            _ => None,
        };
        let binding = if t.warp_skinning.is_some() {
            BindingKind::Weighted
        } else if parent_bone_id.is_some() {
            BindingKind::RigidParent
        } else {
            BindingKind::Unweighted
        };
        return Ok(SampledWeights {
            mesh_id: &t.id,
            binding,
            parent_bone_id,
            vertices,
        });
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

/// Mesh weight palette, indexed by model bone order.
pub fn weight_bone_color(index: usize) -> u32 {
    const COLORS: [u32; 9] = [
        0x00d4ab, 0xff8324, 0x536bff, 0xff3490, 0xb7ed18, 0xb44bff, 0x05bfff, 0xffce16, 0xfd4942,
    ];
    if let Some(&color) = COLORS.get(index) {
        return color;
    }
    // Step through hues by the golden angle instead of repeating the first nine bones.
    let hue = ((index - COLORS.len()) as f64 * 0.38196601125 + 0.32).fract() * 6.;
    let x = (237. * (1. - (hue % 2. - 1.).abs())).round() as u8 + 14;
    let rgb = match hue as u8 {
        0 => [251, x, 14],
        1 => [x, 251, 14],
        2 => [14, 251, x],
        3 => [14, x, 251],
        4 => [x, 14, 251],
        _ => [251, 14, x],
    };
    u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]])
}

/// Normalized vertex color used by both the weight tool and observation surfaces.
pub fn mixed_weight_rgba(slices: &[(u32, f32)]) -> u32 {
    let mut channels = [0.; 3];
    let mut total = 0.;
    for &(rgb, weight) in slices {
        let [_, r, g, b] = rgb.to_be_bytes();
        for (sum, channel) in channels.iter_mut().zip([r, g, b]) {
            *sum += f32::from(channel) * weight;
        }
        total += weight;
    }
    if total == 0. {
        return 0;
    }
    let [r, g, b] = channels.map(|sum| (sum / total).round() as u8);
    u32::from_be_bytes([r, g, b, 224])
}
