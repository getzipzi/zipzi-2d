use super::{at, sample_scalar_curve};
use std::collections::HashMap;
use zipzi_core::{
    skeleton::{DeformKey, MeshInfluenceOffset, MeshVertexOffset},
    Mesh, Status, VertexId,
};

/// Visit the contributions of both neighboring authored Mesh keyframes. The
/// caller accumulates them by stable vertex ID, with missing offsets equal to zero.
pub fn visit_mesh_deform_offsets(
    keys: &[DeformKey],
    time: f32,
    mut visit: impl FnMut(MeshVertexOffset, f32),
) {
    for (key, weight) in mesh_key_weights(keys, time) {
        for offset in key.vertex_offsets.iter().flat_map(|offsets| offsets.iter()) {
            visit(*offset, weight);
        }
    }
}

pub fn visit_mesh_influence_offsets(
    keys: &[DeformKey],
    time: f32,
    mut visit: impl FnMut(MeshInfluenceOffset, f32),
) {
    for (key, weight) in mesh_key_weights(keys, time) {
        for offset in key
            .influence_offsets
            .iter()
            .flat_map(|offsets| offsets.iter())
        {
            visit(*offset, weight);
        }
    }
}

fn mesh_key_weights(keys: &[DeformKey], time: f32) -> impl Iterator<Item = (&DeformKey, f32)> {
    at(keys, time, |key| key.time)
        .into_iter()
        .flat_map(move |index| {
            let a = &keys[index];
            let b = keys.get(index + 1);
            let mix = b.map_or(0., |b| (time - a.time) / (b.time - a.time));
            std::iter::once((a, 1. - mix))
                .chain(b.map(|b| (b, mix)))
                .filter(|&(_, weight)| weight != 0.)
        })
}

pub(super) fn sample_packed_deform(
    keys: &[DeformKey],
    time: f32,
    point_count: usize,
) -> Result<Option<Vec<f32>>, Status> {
    let Some(index) = at(keys, time, |key| key.time) else {
        return Ok(None);
    };
    let mut offsets = vec![0.; point_count * 2];
    let a = &keys[index];
    // Each key stores only a contiguous range of the complete offset array.
    let mut add = |key: &DeformKey, weight: f32| {
        let range = key.offset..key.offset.saturating_add(key.values.len());
        let out = offsets
            .get_mut(range)
            .ok_or_else(|| Status::error("INVALID_DEFORM", &key.id))?;
        for (dst, value) in out.iter_mut().zip(&key.values) {
            *dst += value * weight;
        }
        Ok::<_, Status>(())
    };
    if let Some(b) = keys.get(index + 1) {
        let mix = a.interpolation.as_ref().map_or_else(
            || (time - a.time) / (b.time - a.time),
            |curve| sample_scalar_curve(curve, time, curve.initial.value),
        );
        add(a, 1. - mix)?;
        add(b, mix)?;
    } else {
        add(a, 1.)?;
    }
    Ok(Some(offsets))
}

#[derive(Debug, Clone)]
enum DeformLayout {
    Vertex(HashMap<VertexId, usize>),
    Influence(HashMap<(VertexId, u32), usize>),
}

#[derive(Debug, Clone)]
pub(super) struct BoundDeform {
    size: usize,
    layout: DeformLayout,
}

impl BoundDeform {
    pub(super) fn bind(mesh: &Mesh) -> Self {
        let (size, layout) = if let Some(skinning) = &mesh.skinning {
            let vertices: HashMap<_, _> = skinning
                .vertices
                .iter()
                .map(|vertex| (vertex.vertex_id, &vertex.influences))
                .collect();
            let slots: HashMap<_, _> = mesh
                .vertex_ids
                .iter()
                .flat_map(|id| {
                    vertices[id]
                        .iter()
                        .map(move |influence| (*id, influence.id))
                })
                .enumerate()
                .map(|(index, key)| (key, index))
                .collect();
            (slots.len(), DeformLayout::Influence(slots))
        } else {
            let slots = mesh
                .vertex_ids
                .iter()
                .enumerate()
                .map(|(index, &id)| (id, index))
                .collect();
            (mesh.vertex_ids.len(), DeformLayout::Vertex(slots))
        };
        Self {
            size: 2 * size,
            layout,
        }
    }
    pub(super) fn sample(&self, keys: &[DeformKey], time: f32) -> Option<Vec<f32>> {
        if keys.first().is_none_or(|key| time < key.time) {
            return None;
        }
        let mut offsets = vec![0.; self.size];
        let mut add = |index: usize, offset: zipzi_core::Vec2, weight: f32| {
            offsets[index * 2] += offset.x * weight;
            offsets[index * 2 + 1] += offset.y * weight;
        };
        match &self.layout {
            DeformLayout::Vertex(slots) => {
                visit_mesh_deform_offsets(keys, time, |point, weight| {
                    add(slots[&point.vertex_id], point.offset, weight);
                })
            }
            DeformLayout::Influence(slots) => {
                visit_mesh_influence_offsets(keys, time, |point, weight| {
                    add(
                        slots[&(point.vertex_id, point.influence_id)],
                        point.offset,
                        weight,
                    );
                })
            }
        }
        Some(offsets)
    }
}
