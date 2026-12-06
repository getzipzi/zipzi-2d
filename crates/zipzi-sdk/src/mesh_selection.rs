//! Common Mesh and Part selection for geometry and spatial queries.
use std::collections::{HashMap, HashSet};

use zipzi_core::{Mesh, Part};

use crate::{ConversionControl, ObjectTarget, Status};

pub(crate) enum MeshSelectionError {
    MissingMesh(String),
    MissingPart(String),
    Cancelled(Status),
}

pub(crate) fn resolve<'a>(
    meshes: impl Iterator<Item = &'a Mesh> + Clone,
    parts: impl Iterator<Item = &'a Part>,
    targets: &[ObjectTarget],
    control: &ConversionControl,
) -> Result<Vec<String>, MeshSelectionError> {
    let check = || control.check().map_err(MeshSelectionError::Cancelled);
    check()?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let mesh_ids: HashSet<_> = meshes.clone().map(|mesh| mesh.id.as_str()).collect();
    let mut part_ids = HashSet::new();
    let mut children = HashMap::<&str, Vec<&str>>::new();
    if targets
        .iter()
        .any(|target| matches!(target, ObjectTarget::Part(_)))
    {
        for part in parts {
            check()?;
            part_ids.insert(part.id.as_str());
            children
                .entry(part.parent_id.as_str())
                .or_default()
                .push(part.id.as_str());
        }
    }

    let mut selected = HashSet::new();
    let mut descendants = HashSet::new();
    let mut pending = Vec::new();
    for target in targets {
        check()?;
        match target {
            ObjectTarget::Mesh(id) => {
                let mesh = mesh_ids
                    .get(id.as_str())
                    .ok_or_else(|| MeshSelectionError::MissingMesh(id.clone()))?;
                selected.insert(*mesh);
            }
            ObjectTarget::Part(id) => {
                let part = part_ids
                    .get(id.as_str())
                    .ok_or_else(|| MeshSelectionError::MissingPart(id.clone()))?;
                if descendants.insert(*part) {
                    pending.push(*part);
                }
            }
        }
    }

    while let Some(part) = pending.pop() {
        check()?;
        if let Some(children) = children.get(part) {
            pending.extend(children.iter().copied().filter(|id| descendants.insert(id)));
        }
    }

    let mut result = Vec::new();
    for mesh in meshes {
        check()?;
        if selected.contains(mesh.id.as_str()) || descendants.contains(mesh.part_id.as_str()) {
            result.push(mesh.id.clone());
        }
    }
    Ok(result)
}
