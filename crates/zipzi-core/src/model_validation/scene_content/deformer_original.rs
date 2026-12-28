use super::*;
use crate::document::OriginalShapeTarget;
use crate::{
    DeformerOriginalAction as Action, DeformerOriginalShape as Shape, DeformerOriginalSource,
};

impl Model<'_> {
    pub(super) fn plan_deformer_original(
        &self,
        plan: &mut ContentChanges,
        id: &str,
        target: &OriginalShapeTarget,
        action: Action,
        context: &crate::evaluation::PreviewValues,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.content_unlocked(id)?;
        let transform = self.get_transform(id);
        let bone = self.content.bones.get(id).map(|r| &r.bone);
        let original = transform
            .map(|t| t.original_shape.as_ref())
            .or_else(|| bone.map(|b| b.original_shape.as_deref()))
            .ok_or_else(|| Status::error("MISSING_OBJECT", id))?;
        let write = |plan: &mut ContentChanges, record| {
            if let Some(t) = transform {
                plan.domain.delta.transforms.push(Transform {
                    original_shape: Some(record),
                    ..t.clone()
                });
            } else {
                plan.domain.delta.bones.push(crate::skeleton::Bone {
                    original_shape: Some(record.into()),
                    ..bone.unwrap().clone()
                });
            }
            plan.domain.affected.push(id.into());
        };
        let mut record = original
            .cloned()
            .unwrap_or_else(|| crate::DeformerOriginal {
                first_key_seen: self.bindings_for_scene(id).any(|b| {
                    b.track.properties().is_some_and(|g| g.has_geometry())
                        && b.axes.iter().any(|a| !a.parameter_id.is_empty())
                }),
                ..Default::default()
            });
        if let Action::AutoUpdate { enabled } = action {
            record.auto_update = enabled;
            write(plan, record);
            return Ok(());
        }
        for (id, value) in context {
            if self.get_parameter(id).is_none() || !value.is_finite() {
                return Err(Status::error("INVALID_ORIGINAL_CONTEXT", id));
            }
        }
        let mut values = self
            .parameter_order()
            .iter()
            .map(|id| {
                let p = self.get_parameter(id).unwrap();
                (
                    id.clone(),
                    context.get(id).copied().unwrap_or(p.default_value),
                )
            })
            .collect();
        if self.iter_blend_bindings_for_target(id).next().is_some() {
            let mut frame = crate::DrawableFrame::default();
            crate::evaluation::evaluate_frame_including_hidden(self, context, &mut frame)
                .into_result()?;
            values = frame
                .parameters
                .iter()
                .map(|p| (p.id.clone(), p.value))
                .collect();
        }
        if self
            .iter_blend_bindings_for_target(id)
            .any(|b| !crate::evaluation::evaluate_blend_binding(self, &values, b).is_empty())
        {
            return Err(Status::error(
                "ORIGINAL_BLEND_UNSUPPORTED",
                "Return deformer BlendShapes to their base values before updating or restoring an original",
            ));
        }
        let data = self.original_shape_data(id, target)?;
        if action == Action::Update {
            record.snapshot = Some(self.capture_deformer_original(
                id,
                &data,
                DeformerOriginalSource::Manual,
                context,
            )?);
            record.auto_update = false;
            record.capture_error = None;
            write(plan, record);
            return Ok(());
        }
        let Action::Restore { allow_resize } = action else {
            unreachable!()
        };
        let restored = self.restored_original_data(id, &record, &data, context)?;
        let mut candidate = SceneWorkspace::new(self);
        if let Shape::Warp { warp: saved, .. } = &restored {
            let transform = transform.unwrap();
            let current = &transform.warp;
            if (saved.rows, saved.columns, saved.quad)
                != (current.rows, current.columns, current.quad)
            {
                if !allow_resize {
                    return Err(Status::error(
                        "ORIGINAL_RESTORE_REQUIRES_RESIZE",
                        "Restoration resamples every stored Warp shape; review and explicitly allow density/interpolation conversion",
                    ));
                }
                let resize = candidate.model().plan_scene_content_with_control(
                    SceneContentEdit::ResizeWarp {
                        transform_id: id.into(),
                        rows: saved.rows,
                        columns: saved.columns,
                        quad: saved.quad,
                    },
                    limits,
                    control,
                )?;
                plan.report.resampled_shapes += resize.report.resampled_shapes;
                plan.report.losses.extend(resize.report.losses.clone());
                candidate.apply(&resize.domain.delta);
            }
            if let Some(controller) = &saved.bezier {
                let grid = crate::WarpBezierGrid {
                    rows: controller.rows,
                    columns: controller.columns,
                };
                let mut settings = transform.warp_authoring.clone().unwrap_or_default();
                if settings.bezier_grid.is_some_and(|g| g != grid) {
                    if !allow_resize {
                        return Err(Status::error(
                            "ORIGINAL_RESTORE_REQUIRES_RESIZE",
                            "Restoration refits every stored controller to the original density; explicit permission is required",
                        ));
                    }
                    settings.bezier_grid = Some(grid);
                    let resize = candidate.model().plan_scene_content_with_control(
                        SceneContentEdit::WarpAuthoring {
                            transform_id: id.into(),
                            settings,
                        },
                        limits,
                        control,
                    )?;
                    plan.report.resampled_shapes += resize.report.resampled_shapes;
                    candidate.apply(&resize.domain.delta);
                    plan.report.losses.push("All existing controllers were refitted to the original controller density; baked lattices remain unchanged by that refit".into());
                }
            }
        }
        // Resolve addresses against the same detached workspace as any
        // density conversion. A missing row aborts the entire operation.
        let mut setup = bone.map(|b| b.setup);
        match (target, &restored) {
            (OriginalShapeTarget::Base, Shape::Warp { warp, .. }) => {
                Arc::make_mut(candidate.transforms.get_mut(id).unwrap()).warp = warp.clone()
            }
            (OriginalShapeTarget::Base, Shape::Bone { pose }) => {
                setup = Some(crate::skeleton::BoneLocal {
                    appearance: bone.unwrap().setup.appearance,
                    ..*pose
                });
            }
            (OriginalShapeTarget::Ordinary { samples }, _) => {
                use crate::skeleton::BoneChannel as C;
                let mut bound = HashSet::new();
                for (binding_id, keys) in samples {
                    control.checkpoint()?;
                    let binding = Arc::make_mut(
                        candidate
                            .scene_bindings
                            .get_mut(binding_id)
                            .ok_or_else(|| Status::error("MISSING_BINDING", binding_id))?,
                    );
                    let slot = crate::function::GridLayout::new(&binding.axes)
                        .column_slot(keys)
                        .ok_or_else(|| Status::error("MISSING_KEYFORM", binding_id))?;
                    let group = binding.track.properties_mut().unwrap();
                    match &restored {
                        Shape::Warp { warp, .. } => {
                            group.lattices_mut().unwrap()[slot] = Arc::new(crate::WarpShape {
                                positions: warp.points.clone(),
                                bezier: warp.bezier.clone(),
                            });
                        }
                        Shape::Bone { pose } => {
                            group.write_bone_geometry(slot, *pose)?;
                            bound.extend(
                                C::ALL
                                    .into_iter()
                                    .filter(|c| group.ports.contains_key(c.port())),
                            );
                        }
                    }
                }
                // Each unsampled field has exactly one source, the setup pose.
                // Never replace setup underneath an absolute property column.
                if let (Some(setup), Shape::Bone { pose }) = (&mut setup, &restored) {
                    for c in C::ALL
                        .into_iter()
                        .filter(|c| c.appearance().is_none() && !bound.contains(c))
                    {
                        match c {
                            C::X => setup.x = pose.x,
                            C::Y => setup.y = pose.y,
                            _ => c.set(setup, c.value(*pose)),
                        }
                    }
                }
            }
        }
        if let (Some(base), Some(setup)) = (bone, setup) {
            if base.setup != setup {
                plan.domain.delta.bones.push(crate::skeleton::Bone {
                    setup,
                    ..base.clone()
                });
            }
        }
        let candidate = candidate.model();
        if let Some(t) = candidate.get_transform(id) {
            plan.domain.delta.transforms.push(t.clone());
        }
        plan.domain.affected.push(id.into());
        for binding in candidate.bindings_for_scene(id) {
            if self.get_scene_binding(&binding.id) != Some(binding) {
                plan.domain.delta.scene_bindings.push(binding.clone());
                plan.domain.affected.push(binding.id.clone());
            }
        }
        for binding in candidate.iter_blend_bindings_for_target(id) {
            if self.get_blend_binding(&binding.id) != Some(binding) {
                plan.domain.delta.blends.push(binding.clone());
                plan.domain.affected.push(binding.id.clone());
            }
        }
        Ok(())
    }
}
