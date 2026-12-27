//! Frozen Bone parent previews shared by the tree and Properties.
use super::*;
use crate::EditPreview;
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
        let mut subtree = HashSet::from([bone.id.clone()]);
        // Every destination below a Warp imposes the same solver restriction
        // on the moving branch. Scan weights and references at most once.
        let mut delayed_allowed = (!model.is_solver_bone(&bone.id)).then_some(true);
        destinations.retain(|destination| {
            destination.object.as_ref().is_none_or(|object| {
                if !matches!(object.kind, ObjectKind::Bone | ObjectKind::Deformer) {
                    return false;
                }
                // Destinations follow the mixed parent order.
                if model
                    .scene_deformer_parent(&object.id)
                    .is_some_and(|id| subtree.contains(id))
                {
                    subtree.insert(object.id.clone());
                    return false;
                }
                if object == bone || record.bone.surface_anchor.is_some() {
                    return false;
                }
                if record.bone.parent() == object.id {
                    return true;
                }
                if states.is_locked(object) {
                    return false;
                }
                let delayed =
                    object.kind == ObjectKind::Deformer || !model.is_solver_bone(&object.id);
                !delayed
                    || *delayed_allowed.get_or_insert_with(|| {
                        model
                            .validate_bone_parent_dependencies(&bone.id, &object.space_parent())
                            .is_ok()
                    })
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
                && parent
                    .as_ref()
                    .is_none_or(|o| matches!(o.kind, ObjectKind::Bone | ObjectKind::Deformer)),
            "Choose a bone, Warp or the model root"
        );
        let model = self.model();
        let record = model
            .bone(&bone.id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?;
        let index = self.object_index();
        let prior = record.parent_id.as_ref().map(ObjectRef::from_parent);
        let mut affected: Vec<ObjectRef> =
            zipzi_sdk::dependencies::bone_reparent_dependencies(&model, &bone.id)?
                .affected
                .into_iter()
                .map(Into::into)
                .collect();
        affected
            .sort_by(|a, b| (a.kind, index.name(a), &a.id).cmp(&(b.kind, index.name(b), &b.id)));
        let impact = BoneReparentImpact {
            bone,
            prior,
            parent,
            affected,
        };
        let id = impact.bone.id.clone();
        let parent = impact.parent.as_ref().map(ObjectRef::space_parent);
        let parameter_values = self.preservation_context().parameter_values;
        Ok(EditPreview::prepare(
            &self.session,
            "Change bone parent",
            None,
            move |commands| {
                commands.reparent_bone(&id, parent, parameter_values)?;
                Ok(impact)
            },
        )?)
    }

    pub(crate) fn execute_bone_reparent(
        &mut self,
        plan: &BoneReparentPlan,
    ) -> Result<OperationResult> {
        let receipt = self.publish_preview(plan)?;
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
                let receipt = document.publish_preview(&plan)?;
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
