use super::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_contract::authoring::RigEdit;
use zipzi_contract::kernel_commands::BoneSegmentSpec;
use zipzi_core::skeleton::{BoneDisplay, ConstraintChannel, ConstraintKind, RigConstraint};

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub enum ConstraintSelectionError {
    #[error("Select driven bones")]
    NoBones,
    #[error("A selected bone is locked")]
    LockedBone,
    #[error("Select a bone outside all Warps")]
    RestrictedBone,
    #[error("The physics solver requires one driven bone")]
    PhysicsBoneCount,
    #[error("An IK chain must be a parent and its direct child")]
    IkChain,
    #[error("The IK target descends from a driven bone")]
    IkTargetCycle,
}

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
    pub fn validate_constraint_chain(
        &self,
        record: &mut RigConstraint,
    ) -> std::result::Result<(), ConstraintSelectionError> {
        use ConstraintSelectionError::*;
        let bones = &mut record.bones;
        let model = self.skeletal_document();
        if bones.iter().any(|id| model.restricting_warp(id).is_some()) {
            return Err(RestrictedBone);
        }
        if matches!(record.kind, ConstraintKind::Slider { .. }) && bones.is_empty() {
            return Ok(());
        }
        if bones.is_empty() {
            return Err(NoBones);
        }
        let states = self.object_state_index();
        if bones
            .iter()
            .any(|id| states.is_locked(&ObjectRef::new(ObjectKind::Bone, id)))
        {
            return Err(LockedBone);
        }
        match record.kind {
            ConstraintKind::Physics(_) if bones.len() != 1 => return Err(PhysicsBoneCount),
            ConstraintKind::Ik { .. } => self.validate_ik_chain(bones)?,
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn validate_ik_chain(
        &self,
        bones: &mut [String],
    ) -> std::result::Result<(), ConstraintSelectionError> {
        use ConstraintSelectionError::IkChain;
        let model = self.skeletal_document();
        if bones.iter().any(|id| model.restricting_warp(id).is_some()) {
            return Err(ConstraintSelectionError::RestrictedBone);
        }
        match bones {
            [id] if model.bone(id).is_some() => Ok(()),
            [a, b] => {
                let parent = |id: &str| model.bone(id).and_then(|bone| bone.parent_bone());
                if parent(a) == Some(b) {
                    bones.reverse();
                } else if parent(b) != Some(a) {
                    return Err(IkChain);
                }
                Ok(())
            }
            _ => Err(IkChain),
        }
    }

    pub fn validate_ik_target(
        &self,
        record: &RigConstraint,
    ) -> std::result::Result<(), ConstraintSelectionError> {
        let model = self.skeletal_document();
        if model.restricting_warp(&record.target).is_some() {
            return Err(ConstraintSelectionError::RestrictedBone);
        }
        let mut id = Some(record.target.as_str());
        while let Some(candidate) = id {
            if record.bones.iter().any(|bone| bone == candidate) {
                return Err(ConstraintSelectionError::IkTargetCycle);
            }
            id = model.bone(candidate).and_then(|bone| bone.parent_bone());
        }
        Ok(())
    }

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
        let model = self.skeletal_document();
        for bone in &skeleton.bones {
            if model.restricting_warp(&bone.object.id).is_some()
                || !states.state(&bone.object).visible()
                || !frame.geometry.in_isolation_scope(&bone.object)
            {
                continue;
            }
            let index = record.bones.iter().position(|id| id == &bone.object.id);
            let driven = index.is_some();
            if let Some(i) = index
                && matches!(record.kind, ConstraintKind::Path { .. })
            {
                overlay.feedback.constraint_labels.push((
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
        if matches!(constraint.kind, ConstraintKind::Slider { .. }) {
            anyhow::ensure!(
                new_control.is_none() && related.is_empty() && constraint.bones.is_empty(),
                "A Slider derives its output bones from its motion"
            );
            let id = constraint.id.clone();
            let action = if creating {
                RigEdit::CreateConstraint { constraint }
            } else {
                RigEdit::PutConstraint { constraint }
            };
            return self.plan_constraint_changes(
                &id,
                if creating {
                    "Create Slider"
                } else {
                    "Edit Slider"
                },
                vec![action],
            );
        }
        for id in &constraint.bones {
            model.require_solver_bone(&constraint.id, id)?;
        }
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
            && let [root, end] = constraint.bones.as_slice()
            && !constraint
                .setup
                .contains_key(&ConstraintChannel::BendPositive)
        {
            constraint.setup.insert(
                ConstraintChannel::BendPositive,
                f32::from(zipzi_core::evaluation::two_bone_ik_bend_at(
                    &model,
                    [root, end],
                    &context.parameter_values,
                )?),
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
                    part.ok_or_else(|| {
                        zipzi_core::Status::error(
                            "MISSING_PART",
                            "Choose a Part for the IK control",
                        )
                    })?,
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
    let skeleton = crate::picking::CanvasSkeleton::from_evaluated(candidate, &pose, &frame);
    Ok((frame, skeleton))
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
            let receipt = doc.publish_preview(plan)?;
            doc.context.reconcile(&doc.object_index());
            let mut result = doc.authoring_result(receipt);
            if doc.object_index().get(&plan.outcome).is_some() {
                result.suggested_selection = vec![plan.outcome.clone()];
            }
            Ok(result)
        })
    }
}
