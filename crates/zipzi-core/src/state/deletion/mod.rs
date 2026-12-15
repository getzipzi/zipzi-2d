//! Dependency analysis and atomic Builder deletion with natural tracked writes.
use super::*;
use crate::draw_order::DrawOrderGroup;
use crate::model_validation::organization;
use crate::model_validation::Model;
use crate::state::masks::MaskRecord;
mod bones;
mod business;
mod dependents;
pub(crate) mod index;
mod leaves;
mod mesh_attachments;
mod migration;
mod parameters;
mod scope;
fn object(kind: DeletionKind, id: &str) -> DeletionObject {
    DeletionObject {
        kind,
        id: id.into(),
        owner_id: None,
    }
}
impl Model<'_> {
    fn analyze_deletion(
        &self,
        request: &DeletionRequest,
        has_linked_curves: bool,
        limit: usize,
        control: &ConversionControl,
    ) -> Result<(DeletionReport, index::DeletionIndex, usize), Status> {
        control.checkpoint()?;
        if request.roots.is_empty() {
            return Err(Status::error("INVALID_SELECTION", "Select deletion roots"));
        }
        let mut builder = index::IndexBuilder::new(limit);
        builder.visit(self, control)?;
        let (mut removed, mut report) = self.deletion_scope(request, &builder.index, control)?;
        if has_linked_curves {
            self.expand_linked_keys(&mut removed, control)?;
        }
        // Only a requested or scoped Part/parameter can acquire curve
        // dependencies. Index those curves and explicitly requested curves.
        builder.curves(self, removed.keys(), control)?;
        let (index, index_bytes) = builder.finish(control)?;
        Self::validate_curve_roots(&index, &mut removed, &report, control)?;
        self.indexed_deletion_dependencies(&index, request, &mut removed, &mut report, control)?;
        self.resolve_motion_registration_deletion(&mut removed, &mut report, control)?;
        self.analyze_parameter_deletion(request, &removed, &mut report, control)?;
        self.analyze_business_deletion(request, &removed, &mut report, control)?;
        self.deletion_migrations(request, &removed, &mut report, control)?;
        self.check_mesh_attachment_users(&removed, &mut report, control)?;
        self.analyze_bone_deletion(&removed, &mut report, control)?;
        report.removed = removed
            .into_iter()
            .map(|(object, reason)| DeletionRemoval { object, reason })
            .collect();
        if self
            .editor_state()
            .objects
            .values()
            .any(|flags| flags.locked)
        {
            self.analyze_deletion_locks(&mut report, control)?;
        }
        let mask_owners: BTreeSet<_> = report
            .rewritten
            .iter()
            .filter(|r| {
                matches!(
                    r.field,
                    DeletionField::MeshMask { .. } | DeletionField::OffscreenMask { .. }
                )
            })
            .map(|r| r.owner.clone())
            .collect();
        report
            .effects
            .extend(mask_owners.into_iter().map(DeletionEffect::MaskChanged));
        for removal in &report.removed {
            let effect = match removal.object.kind {
                DeletionKind::Glue => Some(DeletionEffect::GlueRemoved(removal.object.clone())),
                DeletionKind::HitArea => {
                    Some(DeletionEffect::HitAreaRemoved(removal.object.clone()))
                }
                DeletionKind::Offscreen => {
                    Some(DeletionEffect::CompositionChanged(removal.object.clone()))
                }
                _ => None,
            };
            report.effects.extend(effect);
        }
        Ok((report, index, index_bytes))
    }

    fn analyze_deletion_locks(
        &self,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let writes: BTreeSet<_> = report
            .removed
            .iter()
            .map(|r| r.object.clone())
            .chain(report.rewritten.iter().map(|r| r.owner.clone()))
            .collect();
        let mut lock_checks = BTreeMap::new();
        for key in writes {
            control.checkpoint()?;
            // Whole binding writes protect every owned sample; reuse that check
            // rather than scanning the entire axis grid once for every sample.
            let check = if matches!(key.kind, DeletionKind::Axis | DeletionKind::Sample) {
                self.binding_identity(&key.id)
                    .map(|i| {
                        object(
                            if self.get_binding(&i.owner).is_some() {
                                DeletionKind::MeshBinding
                            } else if self.get_scene_binding(&i.owner).is_some() {
                                DeletionKind::SceneBinding
                            } else if self.get_blend_key_table(&i.owner).is_some() {
                                DeletionKind::BlendKeyTable
                            } else if self.get_blend_constraint(&i.owner).is_some() {
                                DeletionKind::BlendConstraint
                            } else {
                                DeletionKind::GlueBinding
                            },
                            &i.owner,
                        )
                    })
                    .unwrap_or_else(|| key.clone())
            } else {
                key.clone()
            };
            if let Err(status) = lock_checks
                .entry(check.clone())
                .or_insert_with(|| self.deletion_unlocked(&check))
            {
                report.blockers.push(DeletionLock {
                    object: key,
                    source_id: status.message.clone(),
                });
            }
        }
        Ok(())
    }
}
fn add_owned(
    removed: &mut BTreeMap<DeletionObject, DeletionReason>,
    report: &mut DeletionReport,
    owner: DeletionObject,
    child: DeletionObject,
) {
    let reason = removed
        .entry(child.clone())
        .or_insert(DeletionReason::Owned);
    if *reason == DeletionReason::Dependency {
        *reason = DeletionReason::Owned;
    }
    report.relations.push(DeletionRelation {
        owner,
        field: DeletionField::Owned,
        target: child,
    });
}

#[derive(Debug, Clone)]
pub struct DeletionOutcome {
    pub report: DeletionReport,
    pub work: ConversionWork,
}
fn ready(report: &DeletionReport) -> Result<(), Status> {
    if let Some(b) = report.blockers.first() {
        return Err(Status::error("OBJECT_LOCKED", &b.source_id));
    }
    if let Some(b) = report.structural_blockers.first() {
        return Err(Status::error(&b.code, &b.reason));
    }
    if !report.decisions.is_empty() {
        return Err(Status::error(
            "DELETION_DECISION_REQUIRED",
            "Choose a reported migration resolution",
        ));
    }
    Ok(())
}
impl DocumentState {
    pub fn analyze_deletion(
        &self,
        request: &DeletionRequest,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<DeletionReport, Status> {
        let model = self.content.model();
        let (report, _, _) = model.analyze_deletion(
            request,
            self.content.has_linked_curves,
            limits.max_workspace_bytes / 2,
            control,
        )?;
        Ok(report)
    }
}
impl DocumentBuilder {
    /// Prepare conversion-dependent review on a private candidate. A blocked
    /// review returns its full decisions without installing partial migrations.
    pub fn review_deletion(
        &mut self,
        request: &DeletionRequest,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<DeletionOutcome, Status> {
        let mut candidate = self.clone();
        let outcome = candidate.prepare_deletion(request, limits, control)?;
        if ready(&outcome.report).is_ok() {
            *self = candidate;
        }
        Ok(outcome)
    }
    pub fn edit_deletion(
        &mut self,
        request: &DeletionRequest,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<DeletionOutcome, Status> {
        let mut result = None;
        self.write(|this| {
            let outcome = this.review_deletion(request, limits, control)?;
            ready(&outcome.report)?;
            result = Some(outcome);
            Ok(())
        })?;
        Ok(result.unwrap())
    }
    fn prepare_deletion(
        &mut self,
        request: &DeletionRequest,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<DeletionOutcome, Status> {
        let mut outcome = None;
        self.write(|candidate| {
            // A source root retains immutable record blocks while this Builder writes;
            // it contains no saved baseline, session, history or publication machinery.
            let source = candidate.content.clone();
            let model = source.model();
            let (mut report, index, index_bytes) = model.analyze_deletion(
                request,
                source.has_linked_curves,
                limits.max_workspace_bytes / 2,
                control,
            )?;
            if ready(&report).is_err() {
                outcome = Some(DeletionOutcome {
                    report,
                    work: Default::default(),
                });
                return Ok(());
            }
            let payload = super::cost::deletion_payload(&model, &report);
            // Conversion needs room for input and output payloads, alongside
            // one live deletion index shared by the operation's stages.
            let conversion_limits = ConversionLimits {
                max_workspace_bytes: limits.max_workspace_bytes - index_bytes,
                ..limits
            };
            let include_index = |mut work: ConversionWork, bytes| {
                work.workspace_bytes += bytes;
                work
            };
            let mut cost = conversion_limits.check_conversion(0, payload)?;
            if !model.install_deletion_migrations(
                candidate,
                request,
                &mut report,
                conversion_limits,
                control,
                &mut cost,
            )? {
                if ready(&report).is_err() {
                    outcome = Some(DeletionOutcome {
                        report,
                        work: include_index(cost, index_bytes),
                    });
                    return Ok(());
                }
            }
            if !model.install_parameter_deletion(
                candidate,
                request,
                &mut report,
                conversion_limits,
                control,
                &mut cost,
            )? {
                if ready(&report).is_err() {
                    outcome = Some(DeletionOutcome {
                        report,
                        work: include_index(cost, index_bytes),
                    });
                    return Ok(());
                }
            }
            if !model.install_leaf_deletion(
                candidate,
                &index,
                request,
                &mut report,
                conversion_limits,
                control,
                &mut cost,
            )? {
                if ready(&report).is_err() {
                    outcome = Some(DeletionOutcome {
                        report,
                        work: include_index(cost, index_bytes),
                    });
                    return Ok(());
                }
            }
            let ids: BTreeSet<_> = report
                .removed
                .iter()
                .filter(|r| r.object.owner_id.is_none())
                .map(|r| r.object.id.clone())
                .collect();
            let scene_ids: BTreeSet<_> = report
                .removed
                .iter()
                .filter(|r| {
                    matches!(
                        r.object.kind,
                        DeletionKind::Mesh
                            | DeletionKind::Glue
                            | DeletionKind::Offscreen
                            | DeletionKind::Part
                            | DeletionKind::Deformer
                    )
                })
                .map(|r| r.object.id.clone())
                .collect();
            let drawing_ids = scene_ids
                .iter()
                .cloned()
                .chain(
                    report
                        .removed
                        .iter()
                        .filter(|r| r.object.kind == DeletionKind::DrawingGroup)
                        .map(|r| r.object.id.clone()),
                )
                .collect();
            let delta = organization::Delta {
                removed: report
                    .removed
                    .iter()
                    .filter(|r| {
                        matches!(
                            r.object.kind,
                            DeletionKind::Mesh
                                | DeletionKind::Glue
                                | DeletionKind::Offscreen
                                | DeletionKind::Part
                                | DeletionKind::Deformer
                                | DeletionKind::MeshBinding
                                | DeletionKind::SceneBinding
                                | DeletionKind::BlendBinding
                        )
                    })
                    .map(|r| r.object.id.clone())
                    .collect(),
                ..Default::default()
            };
            candidate.remove_reviewed_mesh_attachments(&report, control)?;
            candidate.install_scene_delta(delta)?;
            model.install_business_deletion(candidate, request, &report, control)?;
            let bone_ids: Vec<_> = report
                .removed
                .iter()
                .filter(|r| r.object.kind == DeletionKind::Bone)
                .map(|r| r.object.id.clone())
                .collect();
            candidate.remove_bone_records(&bone_ids);
            if !candidate.hierarchy_order().mesh_bone_owners.is_empty() {
                candidate
                    .hierarchy_order_mut()
                    .mesh_bone_owners
                    .retain(|mesh, bone| !scene_ids.contains(mesh) && !bone_ids.contains(bone));
            }
            let mask_owners: BTreeSet<_> = report
                .rewritten
                .iter()
                .filter(|r| {
                    matches!(
                        r.field,
                        DeletionField::MeshMask { .. } | DeletionField::OffscreenMask { .. }
                    )
                })
                .map(|r| r.owner.clone())
                .collect();
            for owner in mask_owners {
                control.check()?;
                if let Some(mesh) = candidate.meshes_mut(&owner.id) {
                    mesh.mask_targets_mut()
                        .retain(|mask| !ids.contains(mask.as_str()));
                    if mesh.mask_targets().is_empty() {
                        mesh.inverted_mask = false;
                    }
                } else if let Some(os) = candidate.offscreens_mut(&owner.id) {
                    os.mask_targets_mut()
                        .retain(|mask| !ids.contains(mask.as_str()));
                }
            }
            if report
                .removed
                .iter()
                .any(|r| r.object.kind == DeletionKind::HitArea)
            {
                if let Some(areas) = &mut candidate.model3_settings_mut().hit_areas {
                    areas.retain(|a| !ids.contains(a.id.as_str()));
                }
            }
            model.install_deletion_drawing(candidate, &drawing_ids, &mut report, control)?;
            if !scene_ids.is_empty() || !bone_ids.is_empty() {
                let order = candidate.hierarchy_order_mut();
                order.organization.retain(|id| !ids.contains(id.as_str()));
                order.deformation.retain(|id| !ids.contains(id.as_str()));
                order.skeleton.retain(|id| !ids.contains(id.as_str()));
                order.glues.retain(|id| !scene_ids.contains(id));
            }
            model.validate_deletion_business_locks(
                &candidate.content.model(),
                &index,
                &mut report,
                control,
            )?;
            if ready(&report).is_err() {
                outcome = Some(DeletionOutcome {
                    report,
                    work: include_index(cost, index_bytes),
                });
                return Ok(());
            }
            candidate.validate_candidate()?;
            drop(index);
            let model = candidate.content.model();
            let mut retained =
                index::IndexBuilder::new(limits.max_workspace_bytes - cost.workspace_bytes);
            retained.visit(&model, control)?;
            retained.curves(&model, report.removed.iter().map(|r| &r.object), control)?;
            let (retained, retained_bytes) = retained.finish(control)?;
            for removal in &report.removed {
                if retained.objects.contains(&removal.object) {
                    return Err(Status::error(
                        "DELETION_TARGET_RETAINED",
                        &removal.object.id,
                    ));
                }
            }
            control.check()?;
            outcome = Some(DeletionOutcome {
                report,
                work: include_index(cost, index_bytes.max(retained_bytes)),
            });
            Ok(())
        })?;
        Ok(outcome.unwrap())
    }
}
