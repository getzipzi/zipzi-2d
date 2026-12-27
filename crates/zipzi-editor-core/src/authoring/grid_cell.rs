//! Insert the entire missing slice before changing a field. Every resampling
//! reads an unmodified surface; only the requested intersection is overwritten.
use super::*;
use crate::{GridCellEdit, GridSampleRemoval, OrdinaryGridSource};
use anyhow::{Result, ensure};
use zipzi_core::document::BindingGridEdit;

impl GridCellEdit {
    pub(super) fn apply(
        &self,
        commands: &mut zipzi_sdk::Commands<'_>,
        opacity: Option<f32>,
    ) -> Result<()> {
        let id = &self.row.binding;
        use crate::ParameterGridKind as Kind;
        if self.row.kind == Kind::Steps {
            ensure!(
                opacity.is_none() && !self.row.extracted,
                "Choose a local step track"
            );
            let (edit, _) = self
                .row
                .step_edit(&commands.read_document()?, self.coordinates[0].value)
                .ok_or_else(|| anyhow::anyhow!("Missing step track"))?;
            commands.edit_function(edit)?;
            return Ok(());
        }
        if let Kind::Column(channel) = self.row.kind {
            use zipzi_core::function::FunctionEdit as E;
            ensure!(!self.row.extracted, "Choose a private table");
            let mut edits = self
                .coordinates
                .iter()
                .filter_map(|c| c.insertion())
                .map(|operation| E::EditColumnLayout {
                    application: id.clone(),
                    operation,
                })
                .collect::<Vec<_>>();
            if let Some(value) = opacity {
                ensure!(
                    channel
                        == crate::MeshColumn::Appearance(
                            zipzi_core::document::MeshAppearanceChannel::Opacity
                        ),
                    "Select Opacity"
                );
                edits.push(E::SetColumnScalar {
                    application: id.clone(),
                    samples: self
                        .coordinates
                        .iter()
                        .map(|c| (c.axis.clone(), c.sample.clone()))
                        .collect(),
                    value: value.into(),
                });
            }
            if !edits.is_empty() {
                commands.edit_function_batch(edits)?;
            }
            return Ok(());
        }
        if let Kind::Appearance(_) = self.row.kind {
            ensure!(
                opacity.is_none() && !self.row.extracted,
                "Choose a local appearance table"
            );
            let edits = self
                .coordinates
                .iter()
                .filter(|c| c.insert)
                .map(|c| zipzi_core::function::FunctionEdit::InsertScalarSample {
                    function: self.row.definition.clone(),
                    axis: c.axis.clone(),
                    sample: zipzi_core::BindingSample {
                        id: c.sample.clone(),
                        value: c.value,
                    },
                })
                .collect::<Vec<_>>();
            if !edits.is_empty() {
                commands.edit_function_batch(edits)?;
            }
            return Ok(());
        }
        if self.row.kind == Kind::Deform {
            ensure!(
                opacity.is_none() && !self.row.extracted,
                "Choose a local geometry row"
            );
            let edits = self
                .coordinates
                .iter()
                .filter_map(|c| c.insertion())
                .map(
                    |operation| zipzi_core::function::FunctionEdit::EditDeformGrid {
                        id: id.clone(),
                        operation,
                    },
                )
                .collect::<Vec<_>>();
            if !edits.is_empty() {
                commands.edit_function_batch(edits)?;
            }
            return Ok(());
        }
        let samples: Vec<_> = self
            .coordinates
            .iter()
            .filter(|c| c.insert)
            .map(|c| zipzi_core::document::GridInsertion {
                axis_id: c.axis.clone(),
                sample: zipzi_core::BindingSample {
                    id: c.sample.clone(),
                    value: c.value,
                },
            })
            .collect();
        if !samples.is_empty() {
            let operation = zipzi_core::document::GridOperation::InsertSamples { samples };
            commands.edit_binding_grid(
                BindingGridEdit::Edit {
                    owner: id.clone(),
                    operation,
                },
                Default::default(),
                &Default::default(),
            )?;
        }
        let candidate = commands.read_document()?;
        let samples = self
            .coordinates
            .iter()
            .map(|c| (c.axis.clone(), c.sample.clone()))
            .collect();
        let source =
            OrdinaryGridSource::resolve(&candidate, &self.row.binding_ref(), Some(&samples))
                .ok_or_else(|| anyhow::anyhow!("Grid sample disappeared"))?;
        ensure!(source.size == self.new_size, "Grid size changed");
        ensure!(
            source.call.id == self.row.call
                && source.call.function_id == self.row.definition
                && source.output == self.row.output,
            "Grid source changed"
        );
        if let Some(value) = opacity {
            let member = self
                .row
                .members
                .iter()
                .find(|m| {
                    matches!(
                        m.property,
                        zipzi_core::function::PropertyKey::MeshAppearance {
                            channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
                            ..
                        }
                    )
                })
                .ok_or_else(|| anyhow::anyhow!("Choose the independent opacity table"))?;
            commands.edit_function(zipzi_core::function::FunctionEdit::SetColumnScalar {
                application: member.application.clone(),
                samples,
                value: value.into(),
            })?;
        }
        Ok(())
    }
}

impl Document {
    pub fn write_grid_cell(
        &mut self,
        plan: &GridCellEdit,
        opacity: Option<f32>,
    ) -> Result<OperationResult> {
        ensure!(
            self.context().selections.as_slice() == std::slice::from_ref(&plan.row.target)
                && self.context().selection.as_ref() == Some(&plan.row.target),
            "The selected object changed"
        );
        self.write_parameter_rows(std::slice::from_ref(plan), opacity, vec![])
    }

    fn write_parameter_rows(
        &mut self,
        plans: &[GridCellEdit],
        opacity: Option<f32>,
        edits: Vec<zipzi_core::function::FunctionEdit>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        ensure!(
            (!plans.is_empty() || !edits.is_empty())
                && !self.linked_preview()
                && !self.has_pending_edit(),
            "No editable grid selection"
        );
        ensure!(
            opacity.is_none_or(|v| (0.0..=1.0).contains(&v)),
            "Opacity must be between zero and one"
        );
        let source = self.session.capture_authoring();
        for plan in plans {
            ensure!(
                self.parameter_timeline_source() == Some(plan.source)
                    && source.version() == plan.source.version
                    && self.context().selections.contains(&plan.row.target),
                "The Timeline path, selection or pose has changed"
            );
            self.ensure_editable(&[plan.row.target.clone(), plan.row.binding_ref()])?;
        }
        self.commit_parameter_edits("Key parameter properties", |commands| {
            if !edits.is_empty() {
                commands.edit_function_batch(edits)?;
            }
            for plan in plans {
                plan.apply(commands, opacity)?;
            }
            Ok(())
        })
    }

    fn remove_grid_sample(&mut self, plan: &GridSampleRemoval) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit()
                && self
                    .parameter_timeline()
                    .and_then(|v| v.removal_at_cursor())
                    .as_ref()
                    == Some(plan),
            "Axis, selection or grid changed. Review the removal again."
        );
        for row in &plan.rows {
            self.ensure_editable(&[row.target.clone(), row.binding.clone()])?;
        }
        self.commit_parameter_edits("Remove parameter sample", |commands| {
            for row in &plan.rows {
                if row.after == 0 {
                    commands.edit_binding_grid(
                        BindingGridEdit::Delete {
                            owner: row.binding.id.clone(),
                        },
                        Default::default(),
                        &Default::default(),
                    )?;
                    continue;
                }
                if let Some((kind, id)) = &row.independent {
                    if *kind == crate::ParameterGridKind::Steps {
                        commands.edit_function(zipzi_core::function::FunctionEdit::RemoveStep {
                            id: id.clone(),
                            key: row.sample.clone(),
                        })?;
                        continue;
                    }
                    if matches!(kind, crate::ParameterGridKind::Column(_)) {
                        commands.edit_function(
                            zipzi_core::function::FunctionEdit::EditColumnLayout {
                                application: id.clone(),
                                operation: zipzi_core::document::GridOperation::DeleteSample {
                                    sample_id: row.sample.clone(),
                                },
                            },
                        )?;
                        continue;
                    }
                    if matches!(kind, crate::ParameterGridKind::Appearance(_)) {
                        commands.edit_function(
                            zipzi_core::function::FunctionEdit::DeleteScalarSample {
                                function: id.clone(),
                                sample_id: row.sample.clone(),
                            },
                        )?;
                        continue;
                    }
                    commands.edit_function(zipzi_core::function::FunctionEdit::EditDeformGrid {
                        id: id.clone(),
                        operation: zipzi_core::document::GridOperation::DeleteSample {
                            sample_id: row.sample.clone(),
                        },
                    })?;
                    continue;
                }
                if row.shared_layout {
                    let applications = commands
                        .read_document()?
                        .table_readers(&row.binding.id, None)?
                        .into_iter()
                        .map(|a| a.id)
                        .collect();
                    commands.edit_function(
                        zipzi_core::function::FunctionEdit::EditSharedLayout {
                            binding: row.binding.id.clone(),
                            applications,
                            operation: zipzi_core::document::GridOperation::DeleteSample {
                                sample_id: row.sample.clone(),
                            },
                        },
                    )?;
                    continue;
                }
                commands.edit_binding_grid(
                    BindingGridEdit::Edit {
                        owner: row.binding.id.clone(),
                        operation: zipzi_core::document::GridOperation::DeleteSample {
                            sample_id: row.sample.clone(),
                        },
                    },
                    Default::default(),
                    &Default::default(),
                )?;
                let document = commands.read_document()?;
                ensure!(
                    OrdinaryGridSource::resolve(&document, &row.binding, None)
                        .is_some_and(|b| b.size == row.after),
                    "The resulting grid size differs from the preview"
                );
            }
            Ok(())
        })
    }

    pub(super) fn commit_parameter_edits(
        &mut self,
        label: &str,
        apply: impl FnOnce(&mut zipzi_sdk::Commands<'_>) -> Result<()>,
    ) -> Result<OperationResult> {
        let source = self.session.capture_authoring();
        let mut draft = source.begin_draft(label)?;
        draft.apply(apply)?;
        let receipt = draft.commit_to(&mut self.session)?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.pristine_blank = None;
            self.consume_authoring_receipt(&receipt, None);
            self.context.reconcile(&self.object_index());
        }
        Ok(self.authoring_result(receipt))
    }
}

impl crate::Editor {
    pub fn remove_grid_sample(
        &mut self,
        document: crate::DocumentId,
        plan: &GridSampleRemoval,
    ) -> Result<()> {
        ensure!(
            self.edit_target() == crate::EditTarget::Character,
            "Choose an editable character axis"
        );
        self.ensure_authoring_session(document, "Function")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.remove_grid_sample(plan))
            .map(|_| ())
    }

    pub fn key_parameter_rows(
        &mut self,
        document: crate::DocumentId,
        source: crate::ParameterTimelineSource,
    ) -> Result<()> {
        ensure!(
            self.edit_target() == crate::EditTarget::Character,
            "Choose an editable character axis"
        );
        self.ensure_authoring_session(document, "Function")?;
        let doc = self.document().unwrap();
        let view = doc
            .parameter_timeline()
            .ok_or_else(|| anyhow::anyhow!("Missing parameter axis"))?;
        ensure!(
            !view.linked_preview && view.source() == source,
            "The parameter axis or selection changed"
        );
        if let Some(binding) = self.first_parameter_pose_binding(&view) {
            return self.key_viewport_selection(binding);
        }
        let (plans, edits) = self.parameter_key_edits(&view)?;
        if plans.is_empty() && edits.is_empty() {
            return Ok(());
        }
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.write_parameter_rows(&plans, None, edits))
            .map(|_| ())
    }

    fn parameter_key_edits(
        &self,
        view: &crate::ParameterTimeline,
    ) -> Result<(Vec<GridCellEdit>, Vec<zipzi_core::function::FunctionEdit>)> {
        let doc = self.document().unwrap();
        let filter = self
            .function_view_state()
            .map(|s| s.parameter_filter())
            .unwrap_or_default();
        let mut plans = vec![];
        for i in view
            .missing_selected_rows()
            .filter(|&i| filter.visible(&view.rows[i].target, &view.rows[i].label))
        {
            plans.push(
                view.cell(i)
                    .ok_or_else(|| anyhow::anyhow!("Invalid grid coordinate"))?,
            );
        }
        let mut edits = vec![];
        for row in view.properties.iter().filter(|r| {
            view.property_selected(r) && filter.visible(&r.property.target, &r.property.name)
        }) {
            ensure!(row.local, "Open the shared source to edit this property");
            doc.ensure_editable(std::slice::from_ref(&row.property.target))?;
            if let Some(edit) = self.sample_local_key(&view.context, &row.source, view.cursor)? {
                edits.push(edit);
            }
        }
        Ok((plans, edits))
    }

    /// Keep the prepared mixed selection in a single draft until the user
    /// confirms the complete set of consumers. No commands run at Apply.
    pub fn review_shared_keys(
        &self,
        view: &crate::ParameterTimeline,
    ) -> Result<Option<(String, EditPreview<FunctionTarget>)>> {
        use zipzi_core::{
            document::{GridInsertion, GridOperation},
            function::FunctionEdit,
        };
        if !view
            .missing_selected_rows()
            .any(|i| view.rows[i].shared_layout())
        {
            return Ok(None);
        }
        let doc = self.document().unwrap();
        ensure!(
            doc.parameter_timeline_source() == Some(view.source())
                && !doc.linked_preview()
                && !doc.has_pending_edit(),
            "Parameter selection changed"
        );
        let (plans, edits) = self.parameter_key_edits(view)?;
        if !plans.iter().any(|p| p.row.shared_layout()) {
            return Ok(None);
        }
        let source = doc.session.capture_authoring();
        let model = source.captured.snapshot.document();
        let mut changes = Vec::new();
        let mut layouts = std::collections::BTreeMap::new();
        for cell in &plans {
            let row = cell.row();
            doc.ensure_editable(&[row.target.clone(), row.binding_ref()])?;
            if !row.shared_layout() {
                changes.push(format!("{}  {} → {}", row.label, row.size, cell.new_size()));
                continue;
            }
            let group = model
                .property_table(&row.binding)
                .ok_or_else(|| anyhow::anyhow!("Missing table"))?;
            let (_, samples) = layouts
                .entry(&group.call.function_id)
                .or_insert_with(|| (row, Vec::<GridInsertion>::new()));
            for point in cell.coordinates().iter().filter(|p| p.insert) {
                if samples
                    .iter()
                    .any(|s| s.axis_id == point.axis && s.sample.value == point.value)
                {
                    continue;
                }
                samples.push(GridInsertion {
                    axis_id: point.axis.clone(),
                    sample: zipzi_core::BindingSample {
                        id: point.sample.clone(),
                        value: point.value,
                    },
                });
            }
        }
        let mut shared = vec![];
        for (row, samples) in layouts.into_values() {
            let readers = model.table_readers(&row.binding, None)?;
            let table = &model.property_table(&row.binding).unwrap().definition;
            let size = table
                .axes
                .iter()
                .filter(|a| !a.unassigned)
                .try_fold(1usize, |n, a| {
                    n.checked_mul(
                        a.samples.len() + samples.iter().filter(|s| s.axis_id == a.id).count(),
                    )
                })
                .ok_or_else(|| anyhow::anyhow!("Grid too large"))?;
            changes.push(format!(
                "{}  {} → {} · {} × {} · {}",
                row.label,
                row.size,
                size,
                table.outputs.len(),
                size,
                row.member_names()
            ));
            for a in &readers {
                if a.id != row.binding && !row.members.iter().any(|m| m.application == a.id) {
                    changes.push(format!("{} · {:?}", a.id, a.target));
                }
            }
            shared.push(FunctionEdit::EditSharedLayout {
                binding: row.binding.clone(),
                applications: readers.into_iter().map(|a| a.id).collect(),
                operation: GridOperation::InsertSamples { samples },
            });
        }
        let mut draft = source.begin_draft("Key shared layouts")?;
        draft.apply(|c| {
            if !edits.is_empty() {
                c.edit_function_batch(edits)?;
            }
            for cell in plans.iter().filter(|cell| !cell.row().shared_layout()) {
                cell.apply(c, None)?;
            }
            c.edit_function_batch(shared)?;
            Ok(())
        })?;
        let preview = EditPreview::from_candidate(
            draft,
            source.captured.snapshot.clone(),
            doc.parameter_function_target(),
        )?;
        Ok(Some((changes.join(" · "), preview)))
    }

    pub fn write_grid_cell(
        &mut self,
        document: crate::DocumentId,
        plan: &GridCellEdit,
        opacity: Option<f32>,
    ) -> Result<OperationResult> {
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling)
                && (self.edit_target() == crate::EditTarget::Character),
            "Modeling context changed"
        );
        self.ensure_authoring_session(document, "Function")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.write_grid_cell(plan, opacity))
    }
}
