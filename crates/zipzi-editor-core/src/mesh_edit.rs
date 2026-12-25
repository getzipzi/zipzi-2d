//! Invert the displayed pose without changing unselected authored vertices.
use crate::{ModelPoint, ModelVector};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};
mod glue;
pub(crate) use glue::GlueMap;

#[derive(Debug)]
pub(crate) struct PreviewConstraint(pub String);
impl std::fmt::Display for PreviewConstraint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PreviewConstraint {}

pub(crate) type Vertex = (String, u32);
use zipzi_core::evaluation::pose_edit::MIN_EDIT_GAIN as MIN_GAIN;

#[derive(Clone)]
pub(crate) struct MeshEdit {
    pub local: Vec<zipzi_core::Vec2>,
    pub displayed: Vec<ModelPoint>,
    pub weight: f32,
    pub glue: std::sync::Arc<GlueMap>,
    pub original_points: bool,
    pub skin_bases: Option<Vec<Option<zipzi_core::skeleton::BoneWorld>>>,
    pub has_base_dependencies: bool,
}

/// Capture the inverse seed before the deformer, independent of visible Glue.
pub(crate) fn parent_input(
    document: &zipzi_core::state::DocumentState,
    mesh: &zipzi_core::Mesh,
    scene: &crate::CanvasScene,
    channels: Option<&zipzi_core::skeleton::RigPoseChannels>,
) -> Result<Vec<zipzi_core::Vec2>> {
    let mut points = zipzi_core::evaluation::authoring_mesh_positions(
        document,
        &mesh.id,
        scene.parameter_values(),
    )
    .map_err(|e| anyhow::anyhow!("{}", e.message))?;
    if mesh.skinning.is_some() && mesh.parent_id.is_some() {
        let rig = document.prepared_rig().map_err(Clone::clone)?.unwrap();
        let worlds = document
            .bone_order()
            .iter()
            .map(|id| {
                scene
                    .skeleton
                    .skin_worlds
                    .get(id.as_str())
                    .or_else(|| scene.skeleton.worlds.get(id.as_str()))
                    .copied()
                    .ok_or_else(|| anyhow::anyhow!("Missing bone {id}"))
            })
            .collect::<Result<Vec<_>>>()?;
        let index = document
            .mesh_order()
            .iter()
            .position(|id| id == &mesh.id)
            .unwrap();
        rig.evaluate_mesh_geometry(index, mesh, &worlds, &mut points, channels)?;
    }
    Ok(points)
}

/// Differential of the same bind-shape conversion used by skeletal evaluation.
pub(crate) fn skin_bases(
    document: &zipzi_core::state::DocumentState,
    mesh: &zipzi_core::Mesh,
    scene: &crate::CanvasScene,
) -> Result<Option<Vec<Option<zipzi_core::skeleton::BoneWorld>>>> {
    let Some(skinning) = &mesh.skinning else {
        return Ok(None);
    };
    let rig = document.rig().expect("admitted skinning");
    let prepared = document.prepared_rig().map_err(Clone::clone)?.unwrap();
    let reference: HashMap<_, _> = rig
        .bones
        .iter()
        .zip(prepared.skin_bind())
        .map(|(bone, world)| (bone.id.as_str(), world))
        .collect();
    let vertices = skinning.vertices_by_id();
    let per_vertex = |id: &u32| {
        zipzi_core::evaluation::pose_edit::skin_edit_basis(
            vertices[id],
            skinning.reference,
            |bone| {
                Some((
                    **reference.get(bone)?,
                    *scene
                        .skeleton
                        .skin_worlds
                        .get(bone)
                        .or_else(|| scene.skeleton.worlds.get(bone))?,
                ))
            },
        )
    };
    Ok(Some(mesh.vertex_ids.iter().map(per_vertex).collect()))
}

pub(crate) fn positions(
    targets: &[crate::control_edit::ControlEdit],
    selected: &[crate::ComponentRef],
    change: crate::control_edit::ControlChange,
) -> Result<HashMap<usize, Vec<zipzi_core::Vec2>>> {
    let selected: HashSet<_> = if change.moves_all() {
        HashSet::new()
    } else {
        selected
            .iter()
            .map(|component| (&component.object, component.id))
            .collect()
    };
    positions_with(targets, |target, id, before| {
        if !change.moves_all() && !selected.contains(&(&target.object, id)) {
            return None;
        }
        let after = change.apply_to(before);
        let weight = if change.moves_all() {
            1.
        } else {
            *target.point_weights.get(&id).unwrap_or(&1.)
        };
        Some(ModelVector {
            x: (after.x - before.x) * weight,
            y: (after.y - before.y) * weight,
        })
    })
}

/// Resolve arbitrary evaluated point displacements through the same Glue and
/// BlendShape inverse used by component transforms.
pub(crate) fn positions_with(
    targets: &[crate::control_edit::ControlEdit],
    mut displacement: impl FnMut(
        &crate::control_edit::ControlEdit,
        u32,
        ModelPoint,
    ) -> Option<ModelVector>,
) -> Result<HashMap<usize, Vec<zipzi_core::Vec2>>> {
    let mut requested = Vec::new();
    let mut destinations = Vec::new();
    for (target_index, target) in targets.iter().enumerate() {
        let Some(mesh) = target.mesh() else {
            continue;
        };
        for (slot, &id) in target.ids.iter().enumerate() {
            let before = if mesh.original_points && mesh.skin_bases.is_none() {
                target.to_model(mesh.local[slot])
            } else {
                mesh.displayed[slot]
            };
            let Some(delta) = displacement(target, id, before) else {
                continue;
            };
            requested.push(((target.object.id.clone(), id), delta));
            destinations.push((target_index, slot));
        }
    }
    let mesh_target = targets.iter().find_map(|t| t.mesh());
    let solved = if let Some(mesh) = mesh_target.filter(|m| !m.original_points) {
        mesh.glue.solve(&requested)?
    } else {
        requested.iter().map(|(_, d)| *d).collect()
    };
    let max_requested = requested
        .iter()
        .map(|(_, d)| d.x.hypot(d.y))
        .fold(0_f32, f32::max);
    let mut by_target = vec![Vec::new(); targets.len()];
    for ((target, slot), delta) in destinations.into_iter().zip(solved) {
        let mesh = targets[target].mesh().unwrap();
        ensure!(
            delta.x.hypot(delta.y) / mesh.weight <= max_requested * (1. / MIN_GAIN) as f32 + 0.001,
            "Combined Glue and BlendShape influence is too weak at vertex {}: adjust the constraint or use Edit original points",
            targets[target].ids[slot]
        );
        by_target[target].push((slot, delta));
    }
    let mut mesh_positions = HashMap::new();
    for (index, target) in targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.mesh().is_some())
    {
        mesh_positions.insert(index, target.mesh_positions(&by_target[index])?);
    }
    Ok(mesh_positions)
}

#[cfg(test)]
mod tests;
