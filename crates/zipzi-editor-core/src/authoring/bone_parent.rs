//! Frozen Bone parent previews shared by the tree and Properties.
use super::*;
use crate::{EditPreview, RelationKind};
use anyhow::{Result, anyhow, ensure};
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub struct BoneReparentImpact {
    pub bone: ObjectRef,
    pub prior: Option<ObjectRef>,
    pub parent: Option<ObjectRef>,
    pub affected: Vec<ObjectRef>,
}

pub type BoneReparentPlan = EditPreview<BoneReparentImpact>;

impl Document {
    pub fn bone_parent_destinations(
        &self,
        bone: &ObjectRef,
    ) -> Result<Vec<PaletteMoveDestination>> {
        let model = self.model();
        let record = model
            .bone_record(&bone.id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?;
        let mut destinations = self.palette_move_destinations(PaletteProjection::Deformation)?;
        let states = self.object_state_index();
        let mut subtree = HashSet::from([bone.id.as_str()]);
        destinations.retain(|destination| {
            destination.object.as_ref().is_none_or(|object| {
                if object.kind != ObjectKind::Bone {
                    return false;
                }
                let Some(candidate) = model.bone_record(&object.id) else {
                    return false;
                };
                // Destinations are in preorder, so a parent is visited before its children.
                if candidate
                    .bone
                    .parent_id
                    .as_deref()
                    .is_some_and(|id| subtree.contains(id))
                {
                    subtree.insert(&candidate.bone.id);
                    return false;
                }
                object != bone
                    && candidate.part_id == record.part_id
                    && (record.bone.parent_id.as_ref() == Some(&object.id)
                        || !states.is_locked(object))
            })
        });
        Ok(destinations)
    }

    pub fn plan_bone_reparent(
        &self,
        bone: ObjectRef,
        parent: Option<ObjectRef>,
    ) -> Result<BoneReparentPlan> {
        self.ensure_authoring_idle()?;
        ensure!(
            bone.kind == ObjectKind::Bone
                && parent.as_ref().is_none_or(|o| o.kind == ObjectKind::Bone),
            "Choose a bone or the model root"
        );
        let model = self.model();
        let record = model
            .bone(&bone.id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?;
        let index = self.object_index();
        let prior = record
            .parent_id
            .as_ref()
            .map(|id| ObjectRef::new(ObjectKind::Bone, id));
        let mut affected = HashSet::new();
        let mut tree = HashSet::new();
        let mut pending = vec![bone.clone()];
        while let Some(parent) = pending.pop() {
            if !tree.insert(parent.clone()) {
                continue;
            }
            for relation in index.incoming(&parent) {
                let object = &relation.source;
                if relation.kind != RelationKind::MotionWrites {
                    affected.insert(object.clone());
                }
                if matches!(
                    relation.kind,
                    RelationKind::RigParent | RelationKind::DeformParent
                ) {
                    pending.push(object.clone());
                }
            }
        }
        // A track may write more than one affected object, including weighted geometry
        // outside the bone hierarchy and draw-order targets within it.
        let motions: HashSet<_> = affected
            .iter()
            .chain(&tree)
            .flat_map(|target| index.incoming(target))
            .filter(|edge| edge.kind == RelationKind::MotionWrites)
            .flat_map(|edge| index.incoming(&edge.source))
            .filter(|edge| {
                edge.kind == RelationKind::Contains && edge.source.kind == ObjectKind::Motion
            })
            .map(|edge| edge.source.clone())
            .collect();
        affected.extend(motions);
        affected.remove(&bone);
        let mut affected: Vec<_> = affected.into_iter().collect();
        affected
            .sort_by(|a, b| (a.kind, index.name(a), &a.id).cmp(&(b.kind, index.name(b), &b.id)));
        let impact = BoneReparentImpact {
            bone,
            prior,
            parent,
            affected,
        };
        let id = impact.bone.id.clone();
        let parent = impact.parent.as_ref().map(|o| o.id.clone());
        Ok(EditPreview::prepare(
            &self.session,
            "Change bone parent",
            None,
            move |commands| {
                commands.reparent_bone(&id, parent)?;
                Ok(impact)
            },
        )?)
    }

    pub(crate) fn execute_bone_reparent(
        &mut self,
        plan: &BoneReparentPlan,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        let receipt = plan.publish(&mut self.session)?;
        self.consume_authoring_receipt(&receipt, Some(plan.baseline().document()));
        self.context.reconcile(&self.object_index());
        let mut result = self.authoring_result(receipt);
        result.suggested_selection = vec![plan.outcome.bone.clone()];
        Ok(result)
    }
}

impl crate::Editor {
    pub fn execute_bone_reparent(
        &mut self,
        document: crate::DocumentId,
        plan: &BoneReparentPlan,
    ) -> Result<OperationResult> {
        self.ensure_authoring_target(document, "Change bone parent")?;
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling),
            "Modeling context changed"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| document.execute_bone_reparent(plan))
    }
}

impl crate::Editor {
    pub fn duplicate_bone_subtree(
        &mut self,
        document: crate::DocumentId,
        id: &str,
    ) -> Result<OperationResult> {
        self.edit_bone_subtree(document, "Duplicate bone chain", |commands| {
            commands.duplicate_bone_subtree(id).map(Some)
        })
    }

    pub fn dissolve_bone(
        &mut self,
        document: crate::DocumentId,
        id: &str,
    ) -> Result<OperationResult> {
        self.edit_bone_subtree(document, "Dissolve bone", |commands| {
            commands.dissolve_bone(id, Default::default(), &Default::default())?;
            Ok(None)
        })
    }

    fn edit_bone_subtree(
        &mut self,
        document: crate::DocumentId,
        label: &str,
        apply: impl FnOnce(
            &mut zipzi_sdk::Commands<'_>,
        ) -> std::result::Result<Option<String>, zipzi_core::Status>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_target(document, label)?;
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling),
            "Modeling context changed"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| {
                document.ensure_authoring_idle()?;
                let plan = EditPreview::prepare(&document.session, label, None, apply)?;
                let receipt = plan.publish(&mut document.session)?;
                document.consume_authoring_receipt(&receipt, Some(plan.baseline().document()));
                document.context.reconcile(&document.object_index());
                let mut result = document.authoring_result(receipt);
                if let Some(id) = &plan.outcome {
                    result
                        .suggested_selection
                        .push(ObjectRef::new(ObjectKind::Bone, id));
                }
                Ok(result)
            })
    }
}
