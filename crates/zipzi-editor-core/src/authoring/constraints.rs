use super::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_contract::authoring::RigEdit;
use zipzi_contract::kernel_commands::BoneSegmentSpec;
use zipzi_core::skeleton::{BoneDisplay, ConstraintChannel, ConstraintKind, RigConstraint};

/// Optional point bone created and published in the same edit as its IK constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IkControlPosition {
    ChainTip,
    Model([f64; 2]),
}

#[derive(Clone)]
pub struct SkeletalConstraintPlan {
    pub artwork: std::sync::Arc<zipzi_core::DrawableFrame>,
    pub active_path_name: Option<String>,
    pose_revision: u64,
    values: std::sync::Arc<zipzi_core::PreviewValues>,
    edit: EditPreview<ObjectRef>,
    skeleton: std::sync::Arc<crate::picking::CanvasSkeleton>,
}

impl SkeletalConstraintPlan {
    pub fn source(&self) -> zipzi_sdk::DraftSource {
        self.edit.source()
    }

    pub fn revise_path(
        &mut self,
        doc: &Document,
        changes: Vec<RigEdit>,
        evaluator: &mut zipzi_core::evaluation::FrameEvaluator,
    ) -> Result<()> {
        ensure!(
            doc.preview_revision() == self.pose_revision,
            "The preview pose changed"
        );
        let (artwork, skeleton) = self.edit.revise(
            |commands| {
                for change in changes {
                    commands.edit_rig(change)?;
                }
                Ok(())
            },
            |snapshot| evaluate_constraint_pose(snapshot.document(), &self.values, evaluator),
        )?;
        self.artwork = std::sync::Arc::new(artwork);
        self.skeleton = std::sync::Arc::new(skeleton);
        self.active_path_name = self.path_name();
        Ok(())
    }

    fn path_name(&self) -> Option<String> {
        let path = self.path()?;
        Some(
            self.edit
                .snapshot()
                .snapshot
                .document()
                .slot_member(&path.member)?
                .1
                .name()
                .to_owned(),
        )
    }

    pub fn path(&self) -> Option<&crate::constraint_paths::CanvasPath> {
        let record = self.record()?;
        matches!(record.kind, ConstraintKind::Path { .. })
            .then(|| self.skeleton.path_for(record))
            .flatten()
    }
    pub fn path_bone_world(&self, id: &str) -> Option<zipzi_core::skeleton::BoneWorld> {
        self.skeleton
            .path_inputs
            .get(&self.edit.outcome.id)
            .and_then(|worlds| worlds.get(id))
            .or_else(|| self.skeleton.worlds.get(id))
            .copied()
    }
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
        record: &RigConstraint,
        hover: Option<&ObjectRef>,
    ) -> crate::OverlaySnapshot {
        let skeleton = plan.map_or(&*frame.geometry.skeleton, |p| &*p.skeleton);
        self.constraint_pose_overlay(frame, skeleton, record, hover)
    }

    pub(crate) fn constraint_pose_overlay(
        &self,
        frame: &crate::CanvasFrame,
        skeleton: &crate::picking::CanvasSkeleton,
        record: &RigConstraint,
        hover: Option<&ObjectRef>,
    ) -> crate::OverlaySnapshot {
        let target = record.target.as_str();
        let states = self.object_state_index();
        let mut overlay = crate::OverlaySnapshot::default();
        if let Some(path) = skeleton.path_for(record) {
            path.draw(frame.transform, &mut overlay);
        }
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
            let index = record.bones.iter().position(|id| id == &bone.object.id);
            let driven = index.is_some();
            if let Some(i) = index
                && matches!(record.kind, ConstraintKind::Path { .. })
            {
                overlay.constraint_labels.push((
                    frame.transform.to_viewport(bone.origin),
                    (i + 1).to_string(),
                ));
            }
            // When inspecting IK, the target reticle keeps its authored color.
            let ik_reticle =
                matches!(record.kind, ConstraintKind::Ik { .. }) && bone.display.icon == "ik";
            let selected = driven || (bone.object.id == source_id && !ik_reticle);
            if driven
                && bone.object.id != source_id
                && let Some(source) = source
            {
                overlay
                    .reference_lines
                    .push((source, frame.transform.to_viewport(bone.origin)));
            }
            overlay.bones.push(bone.overlay(
                frame.transform,
                selected,
                hover == Some(&bone.object),
            ));
        }
        overlay
    }
    pub fn plan_skeletal_constraint(
        &self,
        mut constraint: RigConstraint,
        new_control: Option<IkControlPosition>,
        creating: bool,
        related: Vec<RigEdit>,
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
                let candidate = commands.read_document()?;
                let bone = candidate
                    .bone(&constraint.target)
                    .ok_or_else(|| zipzi_core::Status::error("MISSING_BONE", &constraint.target))?;
                commands.set_bone_properties(
                    bone.clone(),
                    Some(BoneDisplay {
                        icon: "ik".into(),
                        color: Some(0xff00_00ff),
                        ..Default::default()
                    }),
                )?;
            }
            for edit in related {
                commands.edit_rig(edit)?;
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
        let (frame, skeleton) =
            evaluate_constraint_pose(candidate, &values, &mut Default::default())?;
        let mut plan = SkeletalConstraintPlan {
            artwork: std::sync::Arc::new(frame),
            edit,
            skeleton: std::sync::Arc::new(skeleton),
            active_path_name: None,
            pose_revision: self.preview_revision(),
            values: std::sync::Arc::new(values),
        };
        plan.active_path_name = plan.path_name();
        Ok(plan)
    }
}

fn evaluate_constraint_pose(
    candidate: &zipzi_core::state::DocumentState,
    values: &zipzi_core::PreviewValues,
    evaluator: &mut zipzi_core::evaluation::FrameEvaluator,
) -> Result<(zipzi_core::DrawableFrame, crate::picking::CanvasSkeleton), zipzi_core::Status> {
    let mut frame = zipzi_core::DrawableFrame::default();
    let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
        paths: Some(Vec::new()),
        ..Default::default()
    };
    let status = evaluator.evaluate_rig_with_pose(
        candidate,
        values,
        Default::default(),
        &mut frame,
        &mut pose,
    );
    if !status.is_ok() {
        return Err(status);
    }
    Ok((
        frame,
        crate::picking::CanvasSkeleton::from_evaluated(candidate, pose),
    ))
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
                result.suggested_selection = vec![plan.outcome.clone()];
            }
            Ok(result)
        })
    }
}
