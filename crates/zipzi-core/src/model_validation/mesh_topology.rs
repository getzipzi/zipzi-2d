//! Transfer per-vertex skeletal data using the same identities and sources as geometry.
use super::*;
use crate::evaluation::EvaluationModel;
use crate::model_validation::conversion::{ConversionControl, ConversionLimits, ConversionWork};
use crate::skeleton::{
    AttachmentSequence, BoneInfluence, BoneTree, BoneWorld, DeformKey, MeshInfluenceOffset,
    MeshSkinInfluence, MeshSkinVertex, MeshSkinning, MeshVertexOffset, SequenceFrame,
};

/// Complete identity map and optional interpolation sources for new or moved vertices.
#[derive(Clone, Debug, Default)]
pub struct MeshTopologyTransfer {
    pub mapping: HashMap<VertexId, Option<VertexId>>,
    pub seeds: HashMap<VertexId, Vec<(VertexId, f64)>>,
    /// Exterior vertices sample skinning on the boundary. Geometry channels use the signed seeds.
    pub skin_extension: HashMap<VertexId, SkinExtension>,
}

#[derive(Clone, Debug)]
pub struct SkinExtension {
    /// Normalized nonnegative coefficients for the source triangle's nearest edge.
    pub boundary: [(VertexId, f64); 3],
    /// Bind-space displacement from the boundary sample to the exterior vertex.
    pub offset: [f64; 2],
}

#[derive(Clone, Debug)]
pub(crate) struct MeshTopologyChanges {
    pub(crate) mesh: Mesh,
    pub(crate) motions: Vec<MotionClipView>,
    pub(crate) transfer: Option<(MeshTopologyTransfer, bool)>,
}

type InfluenceAddress = (VertexId, u32);
type SeededInfluences = HashMap<InfluenceAddress, Vec<(InfluenceAddress, f64)>>;

struct VertexSources<'a> {
    transfer: &'a MeshTopologyTransfer,
    retained: HashMap<VertexId, VertexId>,
    old_slots: HashMap<VertexId, usize>,
}

impl<'a> VertexSources<'a> {
    fn prepare(
        old: &Mesh,
        mesh: &Mesh,
        transfer: &'a MeshTopologyTransfer,
    ) -> Result<Self, Status> {
        let old_slots: HashMap<_, _> = old
            .vertex_ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        let new_ids: HashSet<_> = mesh.vertex_ids.iter().copied().collect();
        let retained: HashMap<_, _> = transfer
            .mapping
            .iter()
            .filter_map(|(&previous, &next)| next.map(|next| (next, previous)))
            .collect();
        if transfer.mapping.len() != old_slots.len()
            || transfer
                .mapping
                .keys()
                .any(|id| !old_slots.contains_key(id))
            || transfer.mapping.values().flatten().count() != retained.len()
            || retained.keys().any(|id| !new_ids.contains(id))
            || new_ids.len() != mesh.vertex_ids.len()
        {
            return Err(Status::error("INVALID_VERTEX_MAPPING", &mesh.id));
        }
        for (&id, seed) in &transfer.seeds {
            let mut seen = HashSet::new();
            if !new_ids.contains(&id)
                || seed.iter().any(|&(source, weight)| {
                    !old_slots.contains_key(&source) || !weight.is_finite() || !seen.insert(source)
                })
                || (seed.iter().map(|&(_, w)| w).sum::<f64>() - 1.).abs() > 1e-5
            {
                return Err(Status::error("INVALID_VERTEX_SOURCE", id.to_string()));
            }
        }
        for (&id, extension) in &transfer.skin_extension {
            if !transfer.seeds.contains_key(&id)
                || !extension.offset.iter().all(|v| v.is_finite())
                || extension
                    .boundary
                    .iter()
                    .any(|(v, w)| !old_slots.contains_key(v) || !w.is_finite() || *w < 0.)
                || (extension.boundary.iter().map(|(_, w)| w).sum::<f64>() - 1.).abs() > 1e-5
            {
                return Err(Status::error("INVALID_VERTEX_SOURCE", id.to_string()));
            }
        }
        Ok(Self {
            transfer,
            retained,
            old_slots,
        })
    }

    fn seed(&self, id: VertexId) -> &[(VertexId, f64)] {
        self.transfer.seeds.get(&id).map_or(&[], Vec::as_slice)
    }

    fn map(&self, id: VertexId) -> Option<VertexId> {
        self.transfer.mapping.get(&id).copied().flatten()
    }

    fn same_addresses(&self) -> bool {
        self.retained.len() == self.old_slots.len()
            && self
                .retained
                .iter()
                .all(|(next, previous)| next == previous)
    }

    fn iter(&self, id: VertexId) -> impl Iterator<Item = (VertexId, f64)> + '_ {
        self.retained
            .get(&id)
            .filter(|_| !self.transfer.seeds.contains_key(&id))
            .map(|&previous| (previous, 1.))
            .into_iter()
            .chain(self.seed(id).iter().copied().filter(|&(_, w)| w != 0.))
    }
}

/// Interpolated vertices combine influences targeting the same bone into a
/// single bind point so repeated topology edits do not multiply same-bone
/// influences. Retained unseeded vertices keep their authored influences.
fn skinning(
    old: &Mesh,
    mesh: &Mesh,
    sources: &VertexSources<'_>,
    bind_worlds: &HashMap<&str, BoneWorld>,
    control: &ConversionControl,
) -> Result<(Option<Arc<MeshSkinning>>, SeededInfluences), Status> {
    let Some(binding) = &old.skinning else {
        return Ok((None, HashMap::new()));
    };
    let vertices: HashMap<_, _> = binding.vertices.iter().map(|v| (v.vertex_id, v)).collect();
    if vertices.len() != binding.vertices.len()
        || vertices.len() != old.vertex_ids.len()
        || old.vertex_ids.iter().any(|id| !vertices.contains_key(id))
    {
        return Err(Status::error("INVALID_SKINNING", &old.id));
    }
    if sources.same_addresses()
        && old.vertex_ids.len() == mesh.vertex_ids.len()
        && sources.transfer.seeds.is_empty()
    {
        return Ok((Some(binding.clone()), HashMap::new()));
    }
    let mut result = Vec::with_capacity(mesh.vertex_ids.len());
    let mut seeded = HashMap::new();
    for (index, &id) in mesh.vertex_ids.iter().enumerate() {
        if index % 256 == 0 {
            control.check()?;
        }
        let previous = sources.retained.get(&id);
        if let Some(previous) = previous.filter(|_| !sources.transfer.seeds.contains_key(&id)) {
            let mut vertex = vertices[previous].clone();
            vertex.vertex_id = id;
            result.push(vertex);
            continue;
        }
        let extension = sources.transfer.skin_extension.get(&id);
        let seed = extension.map_or_else(|| sources.seed(id), |ext| ext.boundary.as_slice());
        if seed.is_empty() {
            return Err(Status::error(
                "SKINNING_SOURCE_REQUIRED",
                format!("{}: {id}", mesh.id),
            ));
        }
        if seed.iter().any(|&(_, weight)| weight < 0.) {
            return Err(Status::error(
                "SKINNING_EXTRAPOLATION",
                format!(
                    "Vertex {id} of {} is outside the source mesh outline",
                    mesh.name
                ),
            ));
        }
        struct BoneGroup<'a> {
            bone_id: &'a str,
            retained_id: Option<u32>,
            entries: Vec<(VertexId, &'a MeshSkinInfluence, f64)>,
        }
        let mut groups: Vec<BoneGroup<'_>> = Vec::new();
        let mut by_bone: HashMap<&str, usize> = HashMap::new();
        for &(source, weight) in seed.iter().filter(|&&(_, w)| w != 0.) {
            for old_influence in &vertices[&source].influences {
                let bone_id = old_influence.bind.bone_id.as_str();
                let group = if let Some(&slot) = by_bone.get(bone_id) {
                    &mut groups[slot]
                } else {
                    let slot = groups.len();
                    by_bone.insert(bone_id, slot);
                    groups.push(BoneGroup {
                        bone_id,
                        retained_id: None,
                        entries: Vec::new(),
                    });
                    &mut groups[slot]
                };
                if previous == Some(&source) && group.retained_id.is_none() {
                    group.retained_id = Some(old_influence.id);
                }
                group.entries.push((source, old_influence, weight));
            }
        }
        let mut influences = Vec::with_capacity(groups.len());
        let mut fresh = previous
            .and_then(|vertex| vertices[vertex].influences.iter().map(|i| i.id).max())
            .map_or(0, |max| u64::from(max) + 1);
        for group in groups {
            let next = if let Some(retained_id) = group.retained_id {
                retained_id
            } else {
                let id = u32::try_from(fresh)
                    .map_err(|_| Status::error("AUTHORING_CAPACITY_OVERFLOW", &mesh.id))?;
                fresh += 1;
                id
            };
            let (mut local, weight, inputs) = if group.entries.len() == 1 {
                let (source, old_influence, source_weight) = group.entries[0];
                let bind = &old_influence.bind;
                (
                    bind.local,
                    (f64::from(bind.weight) * source_weight) as f32,
                    vec![((source, old_influence.id), 1.)],
                )
            } else {
                let total_weight: f64 = group
                    .entries
                    .iter()
                    .map(|(_, old_influence, source_weight)| {
                        f64::from(old_influence.bind.weight) * source_weight
                    })
                    .sum();
                let mut local = [0.; 2];
                let mut inputs = Vec::with_capacity(group.entries.len());
                if total_weight > 0. {
                    for &(source, old_influence, source_weight) in &group.entries {
                        let scaled = f64::from(old_influence.bind.weight) * source_weight;
                        if scaled != 0. {
                            let alpha = scaled / total_weight;
                            local[0] += f64::from(old_influence.bind.local.x) * alpha;
                            local[1] += f64::from(old_influence.bind.local.y) * alpha;
                            inputs.push(((source, old_influence.id), alpha));
                        }
                    }
                } else {
                    let total_source: f64 = group
                        .entries
                        .iter()
                        .map(|&(_, _, source_weight)| source_weight)
                        .sum();
                    for &(source, old_influence, source_weight) in &group.entries {
                        let alpha = source_weight / total_source;
                        local[0] += f64::from(old_influence.bind.local.x) * alpha;
                        local[1] += f64::from(old_influence.bind.local.y) * alpha;
                        inputs.push(((source, old_influence.id), alpha));
                    }
                }
                (
                    Vec2::new(local[0] as f32, local[1] as f32),
                    total_weight as f32,
                    inputs,
                )
            };
            if let Some(extension) = extension {
                let [x, y] = bind_worlds
                    .get(group.bone_id)
                    .ok_or_else(|| Status::error("MISSING_BONE", group.bone_id))?
                    .inverse_vector(binding.model_delta(extension.offset))
                    .ok_or_else(|| Status::error("SINGULAR_BONE", group.bone_id))?;
                local = Vec2::new(
                    (f64::from(local.x) + x) as f32,
                    (f64::from(local.y) + y) as f32,
                );
            }
            seeded.insert((id, next), inputs);
            influences.push(MeshSkinInfluence {
                id: next,
                bind: BoneInfluence {
                    bone_id: group.bone_id.to_owned(),
                    local,
                    weight,
                },
            });
        }
        result.push(MeshSkinVertex {
            vertex_id: id,
            influences,
        });
    }
    Ok((
        Some(Arc::new(MeshSkinning {
            reference: binding.reference,
            vertices: result.into(),
        })),
        seeded,
    ))
}

fn remap_sequence(
    original: &AttachmentSequence,
    old_mesh: &Mesh,
    mesh: &Mesh,
    sources: &VertexSources<'_>,
    control: &ConversionControl,
) -> Result<AttachmentSequence, Status> {
    let slots: Vec<Vec<_>> = mesh
        .vertex_ids
        .iter()
        .map(|&id| {
            let weights: Vec<_> = sources
                .iter(id)
                .map(|(v, w)| (sources.old_slots[&v], w))
                .collect();
            if weights.is_empty() {
                return Err(Status::error(
                    "SEQUENCE_VERTEX_SOURCE_REQUIRED",
                    format!("{}: {id}", mesh.id),
                ));
            }
            Ok(weights)
        })
        .collect::<Result<_, _>>()?;
    let remap = |values: &[Vec2]| -> Result<Vec<Vec2>, Status> {
        slots
            .iter()
            .enumerate()
            .map(|(i, weights)| {
                if i % 256 == 0 {
                    control.check()?;
                }
                crate::geometry::extrapolate_vertex_channel(values, weights)
            })
            .collect()
    };
    let frames = original
        .frames
        .iter()
        .map(|old| {
            Ok(SequenceFrame {
                asset: old.asset.clone(),
                uvs: if old_mesh.texture_asset_id.resolved_id() == Some(old.asset.as_str())
                    && old.uvs == old_mesh.uvs
                {
                    mesh.uvs.clone()
                } else {
                    remap(&old.uvs)?
                },
                positions: old.positions.as_deref().map(remap).transpose()?,
            })
        })
        .collect::<Result<_, Status>>()?;
    Ok(AttachmentSequence {
        setup: original.setup,
        frames,
    })
}

fn referenced(key: &DeformKey, vertex_id: VertexId) -> Status {
    Status::error(
        "VERTEX_REFERENCED",
        format!("Vertex {vertex_id} is used by deform key {}", key.id),
    )
}

pub(crate) fn transfer_positions(
    old: &Mesh,
    new: &Mesh,
    transfer: &MeshTopologyTransfer,
    cells: &mut [Arc<Vec<Vec2>>],
) -> Result<(), Status> {
    let sources = VertexSources::prepare(old, new, transfer)?;
    let mapping = new
        .vertex_ids
        .iter()
        .map(|&id| {
            let weights = sources
                .iter(id)
                .map(|(v, w)| (sources.old_slots[&v], w))
                .collect::<Vec<_>>();
            if weights.is_empty() {
                return Err(Status::error("MISSING_VERTEX_SOURCE", id.to_string()));
            }
            Ok(weights)
        })
        .collect::<Result<Vec<_>, _>>()?;
    for cell in cells {
        let next = mapping
            .iter()
            .map(|weights| match weights.as_slice() {
                [(i, 1.)] => Ok(cell[*i]),
                _ => crate::geometry::extrapolate_vertex_channel(cell, weights),
            })
            .collect::<Result<Vec<_>, _>>()?;
        *cell = Arc::new(next);
    }
    Ok(())
}

pub(crate) fn transfer_offsets(
    key_id: &str,
    samples: &[MeshVertexOffset],
    transfer: &MeshTopologyTransfer,
    remove_content: bool,
) -> Result<Vec<MeshVertexOffset>, Status> {
    let mut next = Vec::with_capacity(samples.len());
    for &sample in samples {
        match transfer.mapping.get(&sample.vertex_id).copied().flatten() {
            Some(vertex_id) if !transfer.seeds.contains_key(&vertex_id) => {
                next.push(MeshVertexOffset {
                    vertex_id,
                    ..sample
                })
            }
            Some(_) => (),
            None if !remove_content => {
                return Err(Status::error(
                    "VERTEX_REFERENCED",
                    format!(
                        "Vertex {} is used by deform key {}",
                        sample.vertex_id, key_id
                    ),
                ))
            }
            None => (),
        }
    }
    for (&vertex_id, seed) in &transfer.seeds {
        let mut xy = [0., 0.];
        let mut present = false;
        for &(source, weight) in seed.iter().filter(|&&(_, w)| w != 0.) {
            if let Ok(index) = samples.binary_search_by_key(&source, |v| v.vertex_id) {
                let p = samples[index].offset;
                xy[0] += f64::from(p.x) * weight;
                xy[1] += f64::from(p.y) * weight;
                present = true;
            }
        }
        if present {
            next.push(MeshVertexOffset {
                vertex_id,
                offset: Vec2::new(xy[0] as f32, xy[1] as f32),
            });
        }
    }
    next.sort_unstable_by_key(|p| p.vertex_id);

    Ok(next)
}

fn remap_addressed(
    key: &mut DeformKey,
    sources: &VertexSources<'_>,
    seeded_influences: &SeededInfluences,
    remove_content: bool,
) -> Result<(), Status> {
    if let Some(samples) = &key.vertex_offsets {
        let next = transfer_offsets(&key.id, samples, sources.transfer, remove_content)?;
        if samples.as_slice() != next {
            key.vertex_offsets = Some(next.into());
        }
    }
    if let Some(samples) = &key.influence_offsets {
        let mut next = Vec::with_capacity(samples.len());
        for &sample in samples {
            match sources.map(sample.vertex_id) {
                Some(vertex_id) if sources.seed(vertex_id).is_empty() => {
                    next.push(MeshInfluenceOffset {
                        vertex_id,
                        ..sample
                    })
                }
                Some(_) => (),
                None if !remove_content => return Err(referenced(key, sample.vertex_id)),
                None => (),
            }
        }
        for (&(vertex_id, influence_id), inputs) in seeded_influences {
            let mut xy = [0., 0.];
            let mut present = false;
            for &(address, weight) in inputs {
                if let Ok(index) =
                    samples.binary_search_by_key(&address, |p| (p.vertex_id, p.influence_id))
                {
                    let p = samples[index].offset;
                    xy[0] += f64::from(p.x) * weight;
                    xy[1] += f64::from(p.y) * weight;
                    present = true;
                }
            }
            if present {
                next.push(MeshInfluenceOffset {
                    vertex_id,
                    influence_id,
                    offset: Vec2::new(xy[0] as f32, xy[1] as f32),
                });
            }
        }
        next.sort_unstable_by_key(|p| (p.vertex_id, p.influence_id));
        if samples.as_slice() != next {
            key.influence_offsets = Some(next.into());
        }
    }
    Ok(())
}

/// A packed Spine deform layout is the geometry's vertex order, with an XY
/// pair per influence for weighted meshes. Its interpolation curve is untouched.
struct PackedLayout {
    old_vertices: Vec<VertexId>,
    new_slots: Vec<Vec<(usize, f64)>>,
}

impl PackedLayout {
    fn prepare(
        old: &Mesh,
        mesh: &Mesh,
        sources: &VertexSources<'_>,
        seeded: &SeededInfluences,
    ) -> Self {
        if let (Some(old_binding), Some(new_binding)) = (&old.skinning, &mesh.skinning) {
            let old_by_vertex: HashMap<_, _> = old_binding
                .vertices
                .iter()
                .map(|v| (v.vertex_id, v))
                .collect();
            let new_by_vertex: HashMap<_, _> = new_binding
                .vertices
                .iter()
                .map(|v| (v.vertex_id, v))
                .collect();
            let old_order = old
                .vertex_ids
                .iter()
                .flat_map(|id| old_by_vertex[id].influences.iter().map(|i| (*id, i.id)));
            let (old_vertices, indices): (Vec<_>, HashMap<_, _>) = old_order
                .enumerate()
                .map(|(index, addr)| (addr.0, (addr, index)))
                .unzip();
            let new_slots = mesh
                .vertex_ids
                .iter()
                .flat_map(|id| {
                    new_by_vertex[id].influences.iter().map(|i| {
                        if let Some(inputs) = seeded.get(&(*id, i.id)) {
                            inputs
                                .iter()
                                .map(|&(address, weight)| (indices[&address], weight))
                                .collect()
                        } else {
                            vec![(indices[&(sources.retained[id], i.id)], 1.)]
                        }
                    })
                })
                .collect();
            Self {
                old_vertices,
                new_slots,
            }
        } else {
            let new_slots = mesh
                .vertex_ids
                .iter()
                .map(|&id| {
                    sources
                        .iter(id)
                        .map(|(v, w)| (sources.old_slots[&v], w))
                        .collect()
                })
                .collect();
            Self {
                old_vertices: old.vertex_ids.clone(),
                new_slots,
            }
        }
    }

    fn unchanged(&self) -> bool {
        self.new_slots.len() == self.old_vertices.len()
            && self
                .new_slots
                .iter()
                .enumerate()
                .all(|(i, slots)| slots.as_slice() == [(i, 1.)])
    }

    fn remap(
        &self,
        key: &mut DeformKey,
        sources: &VertexSources<'_>,
        remove_content: bool,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let end = key
            .offset
            .checked_add(key.values.len())
            .filter(|end| *end <= self.old_vertices.len() * 2)
            .ok_or_else(|| Status::error("INVALID_DEFORM", &key.id))?;
        if !remove_content {
            for (axis, &value) in (key.offset..end).zip(&key.values) {
                let vertex = self.old_vertices[axis / 2];
                if value != 0. && sources.map(vertex).is_none() {
                    return Err(referenced(key, vertex));
                }
            }
        }
        let sample = |index: usize| {
            index
                .checked_sub(key.offset)
                .and_then(|i| key.values.get(i))
                .copied()
                .unwrap_or(0.)
        };
        let mut values = Vec::with_capacity(self.new_slots.len() * 2);
        for (i, weights) in self.new_slots.iter().enumerate() {
            if i % 256 == 0 {
                control.check()?;
            }
            for axis in 0..2 {
                values.push(
                    weights
                        .iter()
                        .map(|&(slot, weight)| f64::from(sample(slot * 2 + axis)) * weight)
                        .sum::<f64>() as f32,
                );
            }
        }
        let first = values.iter().position(|&value| value != 0.);
        let last = values.iter().rposition(|&value| value != 0.);
        if let Some((first, last)) = first.zip(last) {
            key.offset = first;
            key.values = values[first..=last].to_vec().into();
        } else {
            key.offset = 0;
            key.values = Default::default();
        }
        Ok(())
    }
}

impl Model<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plan_mesh_topology(
        &self,
        old: &Mesh,
        mut mesh: Mesh,
        transfer: &MeshTopologyTransfer,
        remove_content: bool,
        limits: ConversionLimits,
        work: &mut ConversionWork,
        control: &ConversionControl,
    ) -> Result<MeshTopologyChanges, Status> {
        let sources = VertexSources::prepare(old, &mesh, transfer)?;
        let rig = self.rig();
        let member = rig.and_then(|r| r.slot_member(&mesh.id)).map(|(_, m)| m);
        let sequence = old.sequence.as_ref();
        if old.vertex_ids == mesh.vertex_ids
            && sources.same_addresses()
            && transfer.seeds.is_empty()
            && (sequence.is_none() || old.uvs == mesh.uvs)
        {
            if mesh.skinning != old.skinning {
                return Err(Status::error("INVALID_SKINNING_TRANSFER", &mesh.id));
            }
            return Ok(MeshTopologyChanges {
                mesh,
                motions: vec![],
                transfer: None,
            });
        }
        let transfer_grid = (old.vertex_ids != mesh.vertex_ids
            || !sources.same_addresses()
            || !transfer.seeds.is_empty())
        .then(|| (transfer.clone(), remove_content));
        let mut packed_tracks: BTreeMap<&str, Vec<_>> = BTreeMap::new();
        if let Some(member) = member {
            for target in [member.target_id(), member.deform_source()] {
                packed_tracks.entry(target).or_insert_with(|| {
                    self.skeletal_motions()
                        .filter_map(|motion| motion.channels.source_deforms.get(target))
                        .collect()
                });
            }
            packed_tracks.retain(|_, tracks| !tracks.is_empty());
        }
        let native_tracks: Vec<_> = if sources.same_addresses() && transfer.seeds.is_empty() {
            Vec::new()
        } else {
            self.skeletal_motions()
                .filter_map(|motion| motion.channels.deforms.get(&mesh.id))
                .collect()
        };
        if old.skinning.is_none()
            && mesh.skinning.is_none()
            && sequence.is_none()
            && packed_tracks.is_empty()
            && native_tracks.is_empty()
        {
            return Ok(MeshTopologyChanges {
                mesh,
                motions: vec![],
                transfer: transfer_grid,
            });
        }
        let old_counts: HashMap<_, _> = old
            .skinning
            .iter()
            .flat_map(|b| b.vertices.iter())
            .map(|v| (v.vertex_id, v.influences.len()))
            .collect();
        let influences = |id| {
            if let Some(ext) = transfer.skin_extension.get(&id) {
                return ext
                    .boundary
                    .iter()
                    .filter(|&&(_, w)| w != 0.)
                    .map(|(source, _)| old_counts.get(source).copied().unwrap_or(0))
                    .fold(0usize, usize::saturating_add);
            }
            sources
                .iter(id)
                .map(|(source, _)| old_counts.get(&source).copied().unwrap_or(0))
                .fold(0usize, usize::saturating_add)
        };
        let next_influences = mesh
            .vertex_ids
            .iter()
            .map(|&id| influences(id))
            .fold(0usize, usize::saturating_add);
        let seeded_influences = transfer
            .seeds
            .keys()
            .map(|&id| influences(id))
            .fold(0usize, usize::saturating_add);
        let packed_slots = mesh.vertex_ids.len().max(next_influences);
        let packed_bytes = packed_tracks
            .values()
            .flatten()
            .map(|t| t.keys.len())
            .sum::<usize>()
            .saturating_mul(packed_slots.saturating_mul(8));
        let native_bytes =
            native_tracks
                .iter()
                .flat_map(|t| t.keys.iter())
                .fold(0usize, |bytes, key| {
                    let entries = key
                        .vertex_offsets
                        .as_ref()
                        .map_or(0, |v| v.len().saturating_add(transfer.seeds.len()))
                        .saturating_add(
                            key.influence_offsets
                                .as_ref()
                                .map_or(0, |v| v.len().saturating_add(seeded_influences)),
                        );
                    bytes.saturating_add(entries.saturating_mul(16))
                });
        *work = limits.check_conversion(
            work.sample_combinations,
            work.payload_bytes
                .saturating_add(packed_bytes)
                .saturating_add(native_bytes)
                .saturating_add(next_influences.saturating_mul(128))
                .saturating_add(mesh.vertex_ids.len().saturating_mul(64))
                .saturating_add(sequence.map_or(0, |s| {
                    s.frames
                        .len()
                        .saturating_mul(mesh.vertex_ids.len().saturating_mul(16))
                })),
        )?;
        control.check()?;
        let bind_worlds = if transfer.skin_extension.is_empty() {
            HashMap::new()
        } else {
            let rig = rig.ok_or_else(|| Status::error("MISSING_RIG", &mesh.id))?;
            let tree = BoneTree::prepare_mixed(
                &rig.bones,
                self.transform_order()
                    .iter()
                    .map(|id| self.get_transform(id).unwrap()),
            )?;
            rig.bones
                .iter()
                .zip(tree.evaluate(tree.setup())?)
                .enumerate()
                .filter(|(i, _)| tree.geometry().early_index(*i).is_some())
                .map(|(_, (b, w))| (b.id.as_str(), w))
                .collect()
        };
        let (binding, seeded) = skinning(old, &mesh, &sources, &bind_worlds, control)?;
        if mesh.skinning != old.skinning && mesh.skinning != binding {
            return Err(Status::error("INVALID_SKINNING_TRANSFER", &mesh.id));
        }
        mesh.skinning = binding;
        let packed = (!packed_tracks.is_empty())
            .then(|| PackedLayout::prepare(old, &mesh, &sources, &seeded))
            .filter(|p| !p.unchanged());
        if let Some((rig, member)) = rig.zip(member).filter(|_| packed.is_some()) {
            if rig.members().any(|a| {
                a.target_id() != member.target_id() && packed_tracks.contains_key(a.deform_source())
            }) {
                return Err(Status::error("SHARED_ATTACHMENT_DEFORM_LAYOUT", &mesh.id));
            }
        }
        let mut motions = Vec::new();
        if packed.is_some() || !native_tracks.is_empty() {
            for id in self.motion_order() {
                let clip = self.get_motion(id).expect("ordered motion");
                let Some(channels) = clip.skeletal.as_ref().map(|m| &m.channels) else {
                    continue;
                };
                let mut changed = Vec::new();
                let native = (!native_tracks.is_empty()).then_some((mesh.id.as_str(), None));
                let packed_targets = packed_tracks
                    .keys()
                    .copied()
                    .filter_map(|target| Some((target, Some(packed.as_ref()?))));
                for (target, layout) in native.into_iter().chain(packed_targets) {
                    let tracks = if layout.is_some() {
                        &channels.source_deforms
                    } else {
                        &channels.deforms
                    };
                    let Some(track) = tracks.get(target) else {
                        continue;
                    };
                    let mut remapped = track.clone();
                    for key in &mut remapped.keys {
                        control.check()?;
                        if let Some(layout) = layout {
                            layout.remap(key, &sources, remove_content, control)?;
                        } else {
                            remap_addressed(key, &sources, &seeded, remove_content)?;
                        }
                    }
                    if &remapped != track {
                        changed.push((layout.is_some(), target.to_owned(), remapped));
                    }
                }
                if !changed.is_empty() {
                    let mut clip = clip.clone();
                    let channels = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
                    for (source, target, track) in changed {
                        let tracks = if source {
                            &mut channels.source_deforms
                        } else {
                            &mut channels.deforms
                        };
                        tracks.insert(target, track);
                    }
                    self.validate_motion_unlocked(&clip)?;
                    motions.push(clip);
                }
            }
        }
        if let Some(sequence) = sequence {
            let remapped = remap_sequence(sequence, old, &mesh, &sources, control)?;
            if &remapped != sequence {
                self.authoring_unlocked(&old.id)?;
                mesh.sequence = Some(remapped);
            }
        }
        control.check()?;
        Ok(MeshTopologyChanges {
            mesh,
            motions,
            transfer: transfer_grid,
        })
    }
}
