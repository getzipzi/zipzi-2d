//! Review operates on a copy of each affected rig. Apply the same operation
//! to the staged rig so preceding parameter edits survive the deletion.
use super::*;
use crate::model_validation::physics_model::remove_rig_members;

fn rewrite_group(
    group: &mut PhysicsSetting,
    request: &DeletionRequest,
    deleted: impl Fn(DeletionKind, &str) -> bool,
) -> Vec<String> {
    remove_rig_members(group, deleted, |node, retained| {
        request
            .physics_node_replacements
            .get(node)
            .filter(|id| retained.contains(id.as_str()))
    })
}

impl Model<'_> {
    pub(super) fn analyze_physics_deletion(
        &self,
        request: &DeletionRequest,
        removed: &BTreeMap<DeletionObject, DeletionReason>,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let deleted = |kind, id: &str| removed.contains_key(&object(kind, id));
        let Some(asset) = self
            .physics()
            .filter(|p| !deleted(DeletionKind::Physics, &p.id))
        else {
            return Ok(());
        };
        let physics_ids: BTreeSet<_> = removed
            .keys()
            .filter(|k| {
                matches!(
                    k.kind,
                    DeletionKind::PhysicsInput
                        | DeletionKind::PhysicsOutput
                        | DeletionKind::PhysicsNode
                )
            })
            .map(|k| k.id.as_str())
            .collect();
        for group in &asset.data.settings {
            control.checkpoint()?;
            if deleted(DeletionKind::PhysicsGroup, &group.id)
                || !group.entity_ids().any(|id| physics_ids.contains(id))
            {
                continue;
            }
            let mut proposed = group.as_ref().clone();
            for node in rewrite_group(&mut proposed, request, deleted) {
                report.decisions.push(DeletionDecision {
                    object: object(DeletionKind::PhysicsNode, &node),
                    reason: DeletionDecisionReason::PhysicsNodeReplacementRequired,
                    choices: vec![DeletionChoice::ChoosePhysicsNode, DeletionChoice::Cancel],
                });
            }
            if proposed == **group {
                continue;
            }
            let inputs = group
                .inputs
                .iter()
                .map(|v| (DeletionKind::PhysicsInput, &v.id));
            let outputs = group
                .outputs
                .iter()
                .map(|v| (DeletionKind::PhysicsOutput, &v.id));
            for (kind, id) in inputs.chain(outputs) {
                if deleted(kind, id) {
                    report.effects.push(DeletionEffect::PhysicsChannelRemoved {
                        object: object(kind, id),
                        group: object(DeletionKind::PhysicsGroup, &group.id),
                    });
                }
            }
            let validity = if group
                .vertices
                .first()
                .is_some_and(|v| deleted(DeletionKind::PhysicsNode, &v.id))
            {
                Err(Status::error("PHYSICS_ROOT_NODE", &group.id))
            } else if proposed.vertices.len() < group.vertices.len() && proposed.vertices.len() < 2
            {
                Err(Status::error("PHYSICS_CHAIN_TOO_SHORT", &group.id))
            } else {
                self.validate_native_physics_rig(&proposed)
            };
            if let Err(status) = validity {
                report.decisions.push(DeletionDecision {
                    object: object(DeletionKind::PhysicsGroup, &group.id),
                    reason: DeletionDecisionReason::InvalidContainer { code: status.code },
                    choices: vec![DeletionChoice::DeleteSubtree, DeletionChoice::Cancel],
                });
            }
        }
        Ok(())
    }
}

pub(super) fn apply(
    physics: &mut Option<Arc<PhysicsAsset>>,
    request: &DeletionRequest,
    changed_ids: &BTreeSet<&str>,
    deleted: impl Fn(DeletionKind, &str) -> bool,
) -> Result<(), Status> {
    let Some(asset) = physics else { return Ok(()) };
    if deleted(DeletionKind::Physics, &asset.id) {
        *physics = None;
        return Ok(());
    }
    if !asset.entity_ids().any(|id| changed_ids.contains(id)) {
        return Ok(());
    }
    let asset = Arc::make_mut(asset);
    asset
        .data
        .settings
        .retain(|g| !deleted(DeletionKind::PhysicsGroup, &g.id));
    for group in &mut asset.data.settings {
        if group.entity_ids().any(|id| changed_ids.contains(id)) {
            let unresolved = rewrite_group(Arc::make_mut(group), request, &deleted);
            if let Some(node) = unresolved.first() {
                return Err(Status::error("DELETION_DECISION_REQUIRED", node));
            }
        }
    }
    asset
        .data
        .meta
        .dictionary
        .retain(|g| !deleted(DeletionKind::PhysicsGroup, &g.id));
    asset.reconcile_counts();
    Ok(())
}
