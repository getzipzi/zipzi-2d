use super::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_contract::authoring::RigEdit;
use zipzi_contract::kernel_commands::BoneSegmentSpec;
use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind, RigConstraint};

/// Optional point bone created and published in the same edit as its IK constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IkControlPosition {
    ChainTip,
    Model([f64; 2]),
}

#[derive(Clone)]
pub struct SkeletalConstraintPlan {
    pub active_path_name: Option<String>,
    pose_revision: u64,
    edit: EditPreview<ObjectRef>,
    skeleton: std::sync::Arc<crate::picking::CanvasSkeleton>,
}

impl SkeletalConstraintPlan {
    pub fn record(&self) -> Option<&RigConstraint> {
        self.edit
            .snapshot()
            .snapshot
            .document()
            .skeletal_constraint(&self.edit.outcome.id)
    }
    pub fn solve_order(&self) -> &[String] {
        self.edit
            .snapshot()
            .snapshot
            .document()
            .skeletal_constraint_order()
    }
}
impl Document {
    /// Project the candidate skeleton over the currently presented Modeling image.
    pub fn constraint_overlay(
        &self,
        frame: &crate::CanvasFrame,
        plan: Option<&SkeletalConstraintPlan>,
        bones: &[String],
        target: &str,
    ) -> crate::OverlaySnapshot {
        let skeleton = plan.map_or(&*frame.geometry.skeleton, |p| &*p.skeleton);
        let states = self.object_state_index();
        let mut overlay = crate::OverlaySnapshot::default();
        let source_id = skeleton
            .slots
            .get(target)
            .map_or(target, |(bone, _)| bone.id.as_str());
        let source = skeleton.worlds.get(source_id).map(|w| {
            frame.transform.to_viewport(crate::ModelPoint {
                x: w.origin[0] as f32,
                y: w.origin[1] as f32,
            })
        });
        for bone in &skeleton.bones {
            if !states.state(&bone.object).visible()
                || !frame.geometry.in_isolation_scope(&bone.object)
            {
                continue;
            }
            let driven = bones.contains(&bone.object.id);
            let selected = driven || bone.object.id == source_id;
            if driven
                && bone.object.id != source_id
                && let Some(source) = source
            {
                overlay
                    .reference_lines
                    .push((source, frame.transform.to_viewport(bone.origin)));
            }
            overlay
                .bones
                .push(bone.overlay(frame.transform, selected, false));
        }
        overlay
    }
    pub fn plan_skeletal_constraint(
        &self,
        mut constraint: RigConstraint,
        new_control: Option<IkControlPosition>,
        creating: bool,
    ) -> Result<SkeletalConstraintPlan> {
        self.ensure_authoring_idle()?;
        let model = self.skeletal_document();
        let root = constraint
            .bones
            .first()
            .and_then(|id| model.bone_record(id))
            .ok_or_else(|| anyhow!("Choose a driven bone"))?;
        let context = self.preservation_context();
        let world = |id: &str| -> Result<_> {
            zipzi_core::evaluation::bone_world_at(&model, id, &context.parameter_values)?
                .ok_or_else(|| anyhow!("Missing bone {id}"))
        };
        let tip = || -> Result<_> {
            let end = constraint
                .bones
                .last()
                .and_then(|id| model.bone(id))
                .ok_or_else(|| anyhow!("Missing end bone"))?;
            Ok(world(&end.id)?.point([end.length.into(), 0.]))
        };
        let point = match new_control {
            Some(IkControlPosition::ChainTip) => Some(tip()?),
            Some(IkControlPosition::Model(point)) => Some(point),
            None => None,
        };
        if creating
            && matches!(constraint.kind, ConstraintKind::Ik { .. })
            && constraint.bones.len() == 2
            && !constraint
                .setup
                .contains_key(&ConstraintChannel::BendPositive)
        {
            let shoulder = world(&constraint.bones[0])?.origin;
            let elbow = world(&constraint.bones[1])?.origin;
            let wrist = tip()?;
            let cross = (elbow[0] - shoulder[0]) * (wrist[1] - elbow[1])
                - (elbow[1] - shoulder[1]) * (wrist[0] - elbow[0]);
            let mirrored_parent = root
                .bone
                .parent_id
                .as_deref()
                .map(world)
                .transpose()?
                .is_some_and(|m| m.x_axis[0] * m.y_axis[1] < m.x_axis[1] * m.y_axis[0]);
            constraint.setup.insert(
                ConstraintChannel::BendPositive,
                if (if mirrored_parent { -cross } else { cross }) < -1e-8 {
                    0.
                } else {
                    1.
                },
            );
        }
        let part = root.part_id.clone();

        let control = point.map(|p| BoneSegmentSpec {
            id: constraint.target.clone(),
            name: format!("{} target", constraint.name),
            parent: root.bone.parent_id.clone(),
            endpoints: [p, p],
            context,
            meshes: Vec::new(),
        });
        let object = ObjectRef::new(ObjectKind::RigConstraint, &constraint.id);
        let label = if creating {
            "Create skeletal constraint"
        } else {
            "Edit skeletal constraint"
        };
        let edit = EditPreview::prepare(&self.session, label, None, move |commands| {
            if let Some(spec) = control {
                commands.create_bone_segment(
                    part,
                    spec,
                    Default::default(),
                    &Default::default(),
                )?;
            }
            commands.edit_rig(if creating {
                RigEdit::CreateConstraint { constraint }
            } else {
                RigEdit::PutConstraint { constraint }
            })?;
            Ok(object)
        })?;
        self.constraint_plan_from_edit(edit)
    }

    pub fn plan_constraint_changes(
        &self,
        id: &str,
        label: &str,
        changes: Vec<RigEdit>,
    ) -> Result<SkeletalConstraintPlan> {
        self.ensure_authoring_idle()?;
        let object = ObjectRef::new(ObjectKind::RigConstraint, id);
        let edit = EditPreview::prepare(&self.session, label, None, |commands| {
            for change in changes {
                commands.edit_rig(change)?;
            }
            Ok(object)
        })?;
        self.constraint_plan_from_edit(edit)
    }

    fn constraint_plan_from_edit(
        &self,
        edit: EditPreview<ObjectRef>,
    ) -> Result<SkeletalConstraintPlan> {
        let values = self.preservation_context().parameter_values;
        let candidate = edit.snapshot().snapshot.document();
        let skeleton =
            crate::picking::CanvasSkeleton::for_parameters(candidate, |id| values.get(id).copied());
        let active_path_name = candidate
            .skeletal_constraint(&edit.outcome.id)
            .filter(|c| matches!(c.kind, ConstraintKind::Path { .. }))
            .and_then(|c| {
                let i = candidate
                    .slot_order()
                    .iter()
                    .position(|id| *id == c.target)?;
                let active = candidate
                    .prepared_rig()
                    .ok()??
                    .pose_members(Default::default())
                    .ok()?;
                let member = candidate.slot(&c.target)?.members.get(active[i]?)?;
                matches!(
                    member.control()?.kind,
                    zipzi_core::skeleton::ControlKind::Path { .. }
                )
                .then(|| member.name().to_owned())
            });
        Ok(SkeletalConstraintPlan {
            edit,
            skeleton: std::sync::Arc::new(skeleton),
            active_path_name,
            pose_revision: self.preview_revision(),
        })
    }
}

impl crate::Editor {
    pub fn publish_skeletal_constraint(
        &mut self,
        document: crate::DocumentId,
        plan: &SkeletalConstraintPlan,
    ) -> Result<OperationResult> {
        let pose_revision = plan.pose_revision;
        let plan = &plan.edit;
        self.ensure_authoring_target(document, "Edit skeletal constraint")?;
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling),
            "Modeling context changed"
        );
        self.active_session_mut().unwrap().execute_authoring(|doc| {
            doc.ensure_authoring_idle()?;
            ensure!(
                doc.preview_revision() == pose_revision,
                "The preview pose changed"
            );
            let receipt = plan.publish(&mut doc.session)?;
            doc.consume_authoring_receipt(&receipt, Some(plan.baseline().document()));
            doc.context.reconcile(&doc.object_index());
            let mut result = doc.authoring_result(receipt);
            if doc.object_index().get(&plan.outcome).is_some() {
                result.suggested_selection.push(plan.outcome.clone());
            }
            Ok(result)
        })
    }
}
