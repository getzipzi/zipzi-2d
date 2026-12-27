//! Decide which parts of the previous snapshot remain valid after net writes.
//! The initial decision uses validation proofs. A compiled motion can still
//! affect Character or a solver, so check those dependencies on the new graph.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FunctionUpdate {
    Reuse,
    ScopedMotion,
    General,
}

struct FreezeImpact {
    functions: FunctionUpdate,
    ordered_program_changed: bool,
    frame_changed: bool,
    timeline_changed: bool,
    scene_lock_layout_changed: bool,
    canvas_labels_changed: bool,
}

impl DocumentBuilder {
    pub(super) fn freeze_inner(mut self, mode: FreezeMode<'_>) -> Result<FrozenDocument, Status> {
        #[cfg(feature = "bench-instrumentation")]
        crate::benchmark::count("core.freeze_candidate", 1);
        self.validate_candidate()?;
        let mut writes = self.finish_writes(&mode)?;
        if writes.is_empty() {
            return Ok(FrozenDocument {
                state: self.base,
                writes,
            });
        }

        let impact = self.freeze_impact(&writes);
        writes.animation_inputs_changed =
            impact.frame_changed || self.animation_inputs_changed(&writes);
        let mut state = impact.snapshot(&self.base, self.content, self.validation);
        if impact.functions != FunctionUpdate::Reuse {
            impact.update_functions(
                &mut state,
                &self.base,
                &mut writes,
                mode,
                &self.edited_tables,
            )?;
        }
        Ok(FrozenDocument { state, writes })
    }

    fn finish_writes(&mut self, mode: &FreezeMode<'_>) -> Result<WriteSet, Status> {
        let mut writes = WriteSet::default();
        if self.setup_touched && self.base.content.setup != self.content.setup {
            writes.setup = true;
        }
        writes.assets_order = self.content.assets.finish(
            &self.base.content.assets,
            std::mem::take(&mut self.touched_assets),
            RecordDomain::Asset,
            &mut writes.records,
        );
        writes.parameters_order = self.content.character_inputs.finish(
            &self.base.content.character_inputs,
            std::mem::take(&mut self.touched_parameters),
            RecordDomain::Parameter,
            &mut writes.records,
        );
        self.publish_mesh_functions()?;
        // A property group can be created or rewired and then receive a
        // typed cell edit in this same draft. Preserve the admitted call's
        // definition identity instead of deriving it from a new binding ID.
        for (id, group) in &self.edited_tables {
            if matches!(
                self.content.scene_bindings.get(id),
                Some(FunctionRecord::Domain(_))
            ) {
                self.content.scene_bindings.publish(
                    id,
                    Some(Arc::new(SceneFunction::Properties((**group).clone()))),
                );
            }
        }
        self.prepare_contribution_curves()?;
        self.finish_domains(&mut writes);
        self.content.publish_functions(&writes, &self.base);
        self.content
            .sync_function_inputs(&self.base, &mut writes, &self.edited_tables)?;
        self.content.retain_unbound(&self.base, &writes);
        if !Arc::ptr_eq(
            &self.content.parameter_runtime_ids,
            &self.base.content.parameter_runtime_ids,
        ) && self.content.parameter_runtime_ids == self.base.content.parameter_runtime_ids
        {
            self.content.parameter_runtime_ids = self.base.content.parameter_runtime_ids.clone();
        }
        if !matches!(mode, FreezeMode::Preview(_)) {
            writes.estimated_bytes = cost::estimate(&self.base.content, &self.content, &writes);
        }
        Ok(writes)
    }

    fn freeze_impact(&self, writes: &WriteSet) -> FreezeImpact {
        let functions = self.function_update(writes);
        let ordered_program_changed =
            functions != FunctionUpdate::Reuse && self.ordered_program_changed(writes);
        FreezeImpact {
            functions,
            ordered_program_changed,
            frame_changed: ordered_program_changed || self.frame_inputs_changed(writes),
            timeline_changed: writes.timeline_inputs_changed(),
            scene_lock_layout_changed: self.scene_lock_layout_changed(writes),
            canvas_labels_changed: !ordered_program_changed
                && matches!(
                    self.validation,
                    CandidateValidation::Validated(
                        EvaluationReuse::Base | EvaluationReuse::DrawOrder(_)
                    )
                )
                && self.canvas_labels_changed(writes),
        }
    }

    fn function_update(&self, writes: &WriteSet) -> FunctionUpdate {
        // A validated setup edit changes local transforms, not solver definitions,
        // ports or bone membership. Frame-only mesh edits likewise preserve the
        // graph and its target layouts. Mixed batches still take the full path.
        if !writes.records.is_empty()
            && writes.roots.is_empty()
            && writes.changed_orders().next().is_none()
            && !writes.setup
            && writes.records.iter().all(|w| {
                w.change == RecordChange::Replaced
                    && matches!(
                        (&self.validation, w.domain),
                        (
                            CandidateValidation::Validated(EvaluationReuse::RigSetup(_)),
                            RecordDomain::Bone
                        ) | (
                            CandidateValidation::Validated(EvaluationReuse::Base),
                            RecordDomain::Mesh
                        )
                    )
            })
        {
            return FunctionUpdate::Reuse;
        }
        if matches!(
            self.validation,
            CandidateValidation::Validated(EvaluationReuse::Base)
        ) && writes.only_motion_replacement()
        {
            FunctionUpdate::ScopedMotion
        } else {
            FunctionUpdate::General
        }
    }

    fn ordered_program_changed(&self, writes: &WriteSet) -> bool {
        // Sliders and function steps hold immutable programs. Even a scoped timeline edit
        // can change a target directly or through another composite.
        self.content
            .skeletal_constraints
            .shared_map()
            .values()
            .any(|c| {
                if matches!(c.kind, crate::skeleton::ConstraintKind::Function { .. }) {
                    return writes.root_changed(RootDomain::Functions)
                        || writes.orders.contains(&RecordDomain::SkeletalConstraint)
                        || writes.records.iter().any(|w| {
                            matches!(
                                w.domain,
                                RecordDomain::Bone
                                    | RecordDomain::SkeletalConstraint
                                    | RecordDomain::Parameter
                                    | RecordDomain::Motion
                                    | RecordDomain::Skin
                            )
                        });
                }
                matches!(c.kind, crate::skeleton::ConstraintKind::Slider { .. })
                    && (writes.root_changed(RootDomain::Functions)
                        || writes.records.iter().any(|w| {
                            w.domain == RecordDomain::SkeletalConstraint
                                || (w.domain == RecordDomain::Motion
                                    && (w.id == c.target
                                        || self
                                            .content
                                            .function_wiring
                                            .roots
                                            .contains_key(&c.target)))
                        }))
            })
    }

    // The canvas selection index also stores names, which the evaluator does not use.
    fn canvas_labels_changed(&self, writes: &WriteSet) -> bool {
        fn label<'a>(content: &'a Content, record: &RecordWrite) -> Option<&'a str> {
            let id = &record.id;
            Some(match record.domain {
                RecordDomain::Mesh => &content.meshes.get(id)?.name,
                RecordDomain::Part => &content.parts.get(id)?.name,
                RecordDomain::Transform => &content.transforms.get(id)?.name,
                RecordDomain::Offscreen => &content.offscreens.get(id)?.name,
                RecordDomain::Glue => &content.glues.get(id)?.name,
                RecordDomain::Bone => &content.bones.get(id)?.bone.name,
                _ => return None,
            })
        }
        writes
            .records()
            .iter()
            .any(|record| label(&self.base.content, record) != label(&self.content, record))
    }

    fn frame_inputs_changed(&self, writes: &WriteSet) -> bool {
        use RecordDomain::{Asset, Expression, Motion};
        writes.assets_order
            || writes.parameters_order
            || writes
                .orders
                .iter()
                .any(|domain| !matches!(domain, Expression | Motion))
            || writes.root_changed(RootDomain::Functions)
            || writes.root_changed(RootDomain::SkinSettings)
            || writes.root_changed(RootDomain::DrawOrderGroups)
            || writes.records.iter().any(|record| match record.domain {
                Expression => false,
                Motion => {
                    self.base
                        .motion(&record.id)
                        .and_then(|clip| clip.skeletal.as_ref())
                        != self
                            .motion(&record.id)
                            .and_then(|clip| clip.skeletal.as_ref())
                }
                RecordDomain::Bone => !self.bone_presentation_only(&record.id),
                Asset => {
                    self.base.asset(&record.id).map(|asset| &asset.content)
                        != self
                            .content
                            .assets
                            .get(&record.id)
                            .map(|asset| &asset.content)
                }
                _ => true,
            })
    }

    fn animation_inputs_changed(&self, writes: &WriteSet) -> bool {
        if writes.root_changed(RootDomain::Physics)
            || writes.root_changed(RootDomain::Pose)
            || (writes.root_changed(RootDomain::EditorState)
                && (self.content.editor_state.breath_preview_parameters
                    != self.base.editor_state().breath_preview_parameters
                    || self.content.editor_state.breath_preset
                        != self.base.editor_state().breath_preset
                    || self.content.editor_state.blink_timing
                        != self.base.editor_state().blink_timing))
            || (writes.root_changed(RootDomain::Model3Settings)
                && crate::document::MOTION_EFFECT_GROUPS.iter().any(|name| {
                    self.content
                        .model3_settings
                        .parameter_group_named(name)
                        .map(|group| &group.parameters)
                        != self
                            .base
                            .content
                            .model3_settings
                            .parameter_group_named(name)
                            .map(|group| &group.parameters)
                }))
            || writes.records.iter().any(|record| {
                matches!(
                    record.domain,
                    RecordDomain::Motion | RecordDomain::Expression
                ) && record.change != RecordChange::Created
            })
        {
            return true;
        }
        if !writes.root_changed(RootDomain::MotionGroups)
            && !writes.root_changed(RootDomain::MotionRoots)
        {
            return false;
        }
        fn registrations(content: &Content) -> impl Iterator<Item = &MotionRegistration> {
            content.motion_roots.iter().chain(
                content
                    .motion_groups
                    .iter()
                    .flat_map(|group| &group.entries),
            )
        }
        let current: HashMap<_, _> = registrations(&self.content)
            .map(|entry| (entry.id.as_str(), entry))
            .collect();
        registrations(&self.base.content).any(|old| {
            current.get(old.id.as_str()).is_some_and(|new| {
                old.clip_id != new.clip_id
                    || old.fade_in != new.fade_in
                    || old.fade_out != new.fade_out
                    || old.sound != new.sound
            })
        })
    }
}

impl FreezeImpact {
    fn snapshot(
        &self,
        base: &DocumentState,
        content: Content,
        validation: CandidateValidation,
    ) -> DocumentState {
        let content_id = ContentId::new();
        let validation = if self.ordered_program_changed {
            CandidateValidation::Validated(EvaluationReuse::Rebuild)
        } else {
            validation
        };
        let (share_layout, share_canvas, read_cache) = match validation {
            CandidateValidation::Validated(EvaluationReuse::Base) => {
                (true, !self.canvas_labels_changed, base.read_cache.clone())
            }
            CandidateValidation::Validated(EvaluationReuse::DrawOrder(prepared)) => (
                true,
                !self.canvas_labels_changed,
                Arc::new(base.read_cache.with_prepared_evaluation(prepared)),
            ),
            CandidateValidation::Validated(EvaluationReuse::RigSetup(prepared)) => (
                false,
                true,
                Arc::new(base.read_cache.with_prepared_evaluation(prepared)),
            ),
            CandidateValidation::Validated(EvaluationReuse::Rebuild) => {
                (false, false, Arc::default())
            }
            CandidateValidation::NeedsValidation => unreachable!("candidate was validated"),
        };
        DocumentState {
            scene_lock_layout_id: if self.scene_lock_layout_changed {
                content_id
            } else {
                base.scene_lock_layout_id
            },
            canvas_topology_id: if share_canvas {
                base.canvas_topology_id
            } else {
                content_id
            },
            read_cache,
            content_id,
            timeline_input_id: if self.timeline_changed {
                content_id
            } else {
                base.timeline_input_id
            },
            frame_input_id: if self.frame_changed {
                content_id
            } else {
                base.frame_input_id
            },
            evaluation_layout_id: if share_layout {
                base.evaluation_layout_id
            } else {
                content_id
            },
            content: Arc::new(content),
        }
    }

    fn update_functions(
        &self,
        state: &mut DocumentState,
        base: &DocumentState,
        writes: &mut WriteSet,
        mode: FreezeMode<'_>,
        edited_tables: &HashMap<String, Arc<PropertyFunction>>,
    ) -> Result<(), Status> {
        let scoped_motion = self.functions == FunctionUpdate::ScopedMotion;
        // The first sample can introduce a track. Subsequent samples may use
        // that admitted graph, but all edits and net writes still use the
        // original gesture baseline. Never take a hint from another document.
        let private_edit = scoped_motion && {
            let hint = match mode {
                FreezeMode::Preview(Some(p))
                    if Arc::ptr_eq(&p.base, &base.content)
                        && p.writes.only_motion_replacement()
                        && p.writes.records() == writes.records() =>
                {
                    Some(&p.candidate)
                }
                _ => None,
            };
            let id = &writes.records()[0].id;
            state.update_private_timelines(&base.content, id)
                || hint.is_some_and(|content| state.update_private_timelines(content, id))
        };
        if !private_edit
            && (writes.root_changed(RootDomain::Functions) || !writes.records().is_empty())
        {
            state.check_deleted_callees(base, writes)?;
            if state.update_numeric_motion(base, writes).is_none() {
                state.prepare_functions()?;
            }
            // A motion key can feed a character call without changing the
            // wiring itself. Compare the compiled branches after numeric edits.
            if !self.frame_changed
                && writes
                    .records
                    .iter()
                    .any(|r| r.domain == RecordDomain::Motion)
                && !base.same_character_outputs(state)
            {
                state.frame_input_id = state.content_id;
                writes.animation_inputs_changed = true;
            }
            // Loading restores the locks together with the graph. Edits and
            // their previews must respect locks at both endpoints.
            if !matches!(mode, FreezeMode::Load) {
                state.check_table_writes(base, writes, edited_tables)?;
                state.check_function_writes(base)?;
            }
        }
        if !private_edit {
            state.check_stage_names()?;
            state.check_expression_calls(base, matches!(mode, FreezeMode::Load))?;
        }
        if self.ordered_program_changed {
            if scoped_motion && state.same_solver_definitions(base) {
                state.read_cache = base.read_cache.clone();
                state.evaluation_layout_id = base.evaluation_layout_id;
                state.canvas_topology_id = base.canvas_topology_id;
            } else {
                state.prepared_rig().map_err(Clone::clone)?;
            }
        }
        Ok(())
    }
}
