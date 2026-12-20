use super::*;
use crate::document::physics::model::PhysicsTargetValidation;

/// Drop deleted channels before resolving the outputs that still reference
/// removed nodes. The caller decides how to handle missing or invalid targets.
pub(crate) fn remove_rig_members<'a>(
    group: &mut PhysicsSetting,
    deleted: impl Fn(DeletionKind, &str) -> bool,
    replacement: impl Fn(&str, &HashSet<&str>) -> Option<&'a String>,
) -> Vec<String> {
    group
        .inputs
        .retain(|v| !deleted(DeletionKind::PhysicsInput, &v.id));
    group
        .outputs
        .retain(|v| !deleted(DeletionKind::PhysicsOutput, &v.id));
    let previous_count = group.vertices.len();
    group
        .vertices
        .retain(|v| !deleted(DeletionKind::PhysicsNode, &v.id));
    let mut unresolved = Vec::new();
    if group.vertices.len() == previous_count || group.outputs.is_empty() {
        return unresolved;
    }
    let retained: HashSet<_> = group.vertices.iter().map(|v| v.id.as_str()).collect();
    for output in &mut group.outputs {
        if retained.contains(output.node_id.as_str()) {
            continue;
        }
        match replacement(&output.node_id, &retained) {
            Some(id) => output.node_id.clone_from(id),
            None => unresolved.push(output.node_id.clone()),
        }
    }
    unresolved
}

impl Model<'_> {
    pub(crate) fn validate_native_physics_rig(&self, g: &PhysicsSetting) -> Result<(), Status> {
        for output in &g.outputs {
            if g.node_index(&output.node_id).is_none() {
                return Err(Status::error("PHYSICS_NODE_UNAVAILABLE", &output.node_id));
            }
        }
        for target in g
            .inputs
            .iter()
            .map(|v| &v.source)
            .chain(g.outputs.iter().map(|v| &v.destination))
        {
            match target {
                PhysicsTarget::Resolved { parameter_id }
                    if self.get_parameter(parameter_id).is_none() =>
                {
                    return Err(Status::error("MISSING_PARAMETER", parameter_id));
                }
                PhysicsTarget::Unresolved { runtime_id } if runtime_id.contains('\0') => {
                    return Err(Status::error("INVALID_PHYSICS_TARGET", runtime_id));
                }
                _ => {}
            }
        }
        crate::physics::validate_physics_setting(&g.to_wire(&PhysicsTarget::validation_key))
            .map_err(|e| Status::error(e.code, format!("{}: {}", e.path, e.message)))
    }
}
