use crate::{
    curve::{at, sample_scalar_curve},
    motion::CompiledCurve,
};
use std::collections::HashMap;
use zipzi_contract::{
    model::{Mesh, Status, VertexId},
    skeleton::{DeformKey, MeshInfluenceOffset, MeshVertexOffset},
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

/// Source-space offsets retain their sparse keys. Linked destinations share
/// the compiled interpolation buffers, including ordered Spine polylines.
#[derive(Clone, Debug)]
pub struct BoundSource {
    keys: zipzi_contract::SharedVec<DeformKey>,
    progress: std::sync::Arc<[Option<CompiledCurve>]>,
}

impl BoundSource {
    pub fn storage_bytes(keys: &[DeformKey]) -> usize {
        let base = keys
            .len()
            .saturating_mul(std::mem::size_of::<Option<CompiledCurve>>())
            .saturating_add(2 * std::mem::size_of::<usize>());
        keys.iter()
            .filter_map(|k| k.interpolation.as_ref())
            .fold(base, |sum, c| {
                sum.saturating_add(CompiledCurve::storage_bytes(&c.segments))
            })
    }
    pub fn bind(keys: &zipzi_contract::SharedVec<DeformKey>) -> Result<Self, Status> {
        if Self::storage_bytes(keys) > 256usize << 20 {
            return Err(Status::error("INVALID_DEFORM", "Curve budget exceeded"));
        }
        let progress = keys
            .iter()
            .map(|key| {
                key.interpolation
                    .as_ref()
                    .map(|curve| {
                        let mut start = curve.initial;
                        if !start.time.is_finite() || !start.value.is_finite() {
                            return Err(Status::error("INVALID_DEFORM", &key.id));
                        }
                        for segment in curve.segments.iter() {
                            if !segment.has_basic_interpolation()
                                || !segment.curve.valid_samples()
                                || !segment.end.time.is_finite()
                                || !segment.end.value.is_finite()
                                || segment.end.time < start.time
                            {
                                return Err(Status::error("INVALID_DEFORM", &key.id));
                            }
                            start = segment.end.point();
                        }
                        Ok(CompiledCurve::compile(curve.initial, &curve.segments, 1.))
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>, Status>>()?;
        Ok(Self {
            keys: keys.clone(),
            progress: progress.into(),
        })
    }
    pub fn sample_into(
        &self,
        time: f32,
        point_count: usize,
        offsets: &mut Vec<f32>,
    ) -> Result<bool, Status> {
        sample_packed_into(&self.keys, time, point_count, offsets, |index| {
            self.progress[index].as_ref()?.sample(time, false)
        })
    }
    pub fn sample(&self, time: f32, point_count: usize) -> Result<Option<Vec<f32>>, Status> {
        let mut offsets = Vec::new();
        Ok(self
            .sample_into(time, point_count, &mut offsets)?
            .then_some(offsets))
    }
}

pub fn sample_packed_deform(
    keys: &[DeformKey],
    time: f32,
    point_count: usize,
) -> Result<Option<Vec<f32>>, Status> {
    let mut offsets = Vec::new();
    Ok(
        sample_packed_into(keys, time, point_count, &mut offsets, |index| {
            keys[index]
                .interpolation
                .as_ref()
                .map(|curve| sample_scalar_curve(curve, time, curve.initial.value))
        })?
        .then_some(offsets),
    )
}

/// A missing sample leaves no write. The caller can retain the allocation between frames.
fn sample_packed_into(
    keys: &[DeformKey],
    time: f32,
    point_count: usize,
    offsets: &mut Vec<f32>,
    progress: impl FnOnce(usize) -> Option<f32>,
) -> Result<bool, Status> {
    offsets.clear();
    let Some(index) = at(keys, time, |key| key.time) else {
        return Ok(false);
    };
    let len = point_count
        .checked_mul(2)
        .ok_or_else(|| Status::error("INVALID_DEFORM", "Offset count overflow"))?;
    offsets.resize(len, 0.);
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
        let mix = progress(index).unwrap_or_else(|| (time - a.time) / (b.time - a.time));
        add(a, 1. - mix)?;
        add(b, mix)?;
    } else {
        add(a, 1.)?;
    }
    Ok(true)
}

#[derive(Debug, Clone)]
enum DeformLayout {
    Vertex(HashMap<VertexId, usize>),
    Influence(HashMap<(VertexId, u32), usize>),
}

#[derive(Debug, Clone)]
pub struct BoundDeform {
    size: usize,
    layout: DeformLayout,
}

impl BoundDeform {
    pub fn bind(mesh: &Mesh) -> Self {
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
    pub fn validate(&self, keys: &[DeformKey]) -> Result<(), Status> {
        if !keys.is_sorted_by(|a, b| a.time <= b.time) {
            return Err(Status::error("INVALID_DEFORM", "Deform key order"));
        }
        for key in keys {
            let valid = match &self.layout {
                DeformLayout::Vertex(slots) => {
                    key.influence_offsets.is_none()
                        && key
                            .vertex_offsets
                            .iter()
                            .flatten()
                            .all(|v| slots.contains_key(&v.vertex_id))
                }
                DeformLayout::Influence(slots) => {
                    key.vertex_offsets.is_none()
                        && key
                            .influence_offsets
                            .iter()
                            .flatten()
                            .all(|v| slots.contains_key(&(v.vertex_id, v.influence_id)))
                }
            };
            if !valid {
                return Err(Status::error("INVALID_DEFORM", &key.id));
            }
        }
        Ok(())
    }
    pub fn sample(&self, keys: &[DeformKey], time: f32) -> Option<Vec<f32>> {
        let mut offsets = Vec::new();
        self.sample_into(keys, time, &mut offsets)
            .then_some(offsets)
    }
    pub fn sample_into(&self, keys: &[DeformKey], time: f32, offsets: &mut Vec<f32>) -> bool {
        offsets.clear();
        if keys.first().is_none_or(|key| time < key.time) {
            return false;
        }
        offsets.resize(self.size, 0.);
        let mut add = |index: usize, offset: crate::Vec2, weight: f32| {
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
        true
    }
}
