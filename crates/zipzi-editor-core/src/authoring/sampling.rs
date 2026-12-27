//! The review strip owns the same draft that will be published on confirmation.
use super::*;
use crate::{OrdinaryGridSource, ParameterTimelineSource};
use anyhow::{Result, ensure};
use zipzi_contract::document::{AxisReduction, BindingGridEdit, GridOperation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplingAction {
    Current,
    Endpoints,
    Three,
    KeepSlice,
    Resample,
}
#[derive(Clone, Debug)]
pub struct SamplingTarget {
    pub target: ObjectRef,
    pub name: String,
    pub binding: Option<ObjectRef>,
    pub before: usize,
    pub samples: Vec<f32>,
}
#[derive(Clone, Debug)]
pub struct SamplingChange {
    pub row: SamplingTarget,
    pub after: usize,
    pub values: Vec<f32>,
}
#[derive(Debug)]
pub struct SamplingPlan {
    source: ParameterTimelineSource,
    draft: EditPreview<Vec<SamplingChange>>,
    changed: bool,
}
impl SamplingPlan {
    pub fn will_change(&self) -> bool {
        self.changed
    }
    pub fn changes(&self) -> &[SamplingChange] {
        &self.draft.outcome
    }
}

impl Document {
    pub fn sampling_targets(&self) -> Vec<SamplingTarget> {
        let Some(view) = self.parameter_timeline() else {
            return vec![];
        };
        let parameter = &view.context.axis.id;
        let model = self.model();
        if view.linked_preview
            || !self.character_axis_active()
            || !model
                .parameter(parameter)
                .is_some_and(|p| p.kind == zipzi_core::ParameterKind::Normal)
        {
            return vec![];
        }
        let index = self.object_index();
        self.context()
            .selections
            .iter()
            .filter(|t| {
                matches!(
                    t.kind,
                    ObjectKind::Mesh
                        | ObjectKind::Deformer
                        | ObjectKind::Bone
                        | ObjectKind::Part
                        | ObjectKind::Glue
                )
            })
            .map(|t| {
                let binding = if t.kind == ObjectKind::Glue {
                    index
                        .bindings
                        .iter()
                        .find(|b| b.reference.kind == ObjectKind::GlueBinding && b.target == *t)
                        .cloned()
                } else {
                    self.ordinary_binding(t)
                };
                SamplingTarget {
                    target: t.clone(),
                    name: index.name(t).to_owned(),
                    before: binding.as_ref().map_or(0, |b| b.points.len()),
                    samples: binding
                        .as_ref()
                        .and_then(|b| b.axes.iter().find(|a| a.parameter_id == *parameter))
                        .map_or_else(Vec::new, |a| a.keys.clone()),
                    binding: binding.map(|b| b.reference),
                }
            })
            .collect()
    }

    fn check_sampling(&self, source: ParameterTimelineSource, targets: &[ObjectRef]) -> Result<()> {
        self.ensure_authoring_idle()?;
        ensure!(
            self.character_axis_active()
                && self.parameter_timeline_source() == Some(source)
                && !self.linked_preview()
                && !self.has_pending_edit(),
            "Axis, selection or pose changed"
        );
        ensure!(
            !targets.is_empty()
                && targets
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    == targets.len(),
            "Select distinct ordinary shape targets"
        );
        self.ensure_editable(targets)?;
        for target in targets {
            if target.kind == ObjectKind::Glue && self.model().glue_grid(&target.id).is_some() {
                self.ensure_editable(&[ObjectRef::new(ObjectKind::GlueBinding, &target.id)])?;
            } else if let Some(binding) = self.ordinary_binding(target) {
                self.ensure_editable(&[binding.reference])?;
            }
        }
        Ok(())
    }

    pub fn plan_parameter_sampling(
        &self,
        source: ParameterTimelineSource,
        targets: &[ObjectRef],
        action: SamplingAction,
    ) -> Result<SamplingPlan> {
        self.check_sampling(source, targets)?;
        let view = self.parameter_timeline().unwrap();
        let axis = &view.context.axis.id;
        let rows: Vec<_> = self
            .sampling_targets()
            .into_iter()
            .filter(|r| targets.contains(&r.target))
            .collect();
        ensure!(
            rows.len() == targets.len(),
            "Select ordinary shape targets on a normal parameter"
        );
        let captured = self.session.capture_authoring();
        let model = captured.captured.snapshot.document();
        let parameter = model.parameter(axis).unwrap();
        let mut draft = captured.begin_draft("Edit ordinary shape samples")?;
        let (changes, changed) = draft.apply(|commands| {
            let mut ids = vec![];
            let mut edits = 0;
            let mut changes = vec![];
            for row in rows {
                if let Some(binding) = &row.binding {
                    if let Some(program) = model.function_program() {
                        use zipzi_core::function::CHARACTER_INSTANCE;
                        let path = program.instances()[CHARACTER_INSTANCE]
                            .applications
                            .iter()
                            .find(|a| a.id == binding.id)
                            .and_then(|a| {
                                program.output_path(CHARACTER_INSTANCE, &a.output_id).ok()
                            });
                        ensure!(
                            path.is_some_and(|path| path.len() == 1),
                            "Open the source of the shared binding"
                        );
                    }
                    ensure!(
                        row.samples.is_empty()
                            || view
                                .rows
                                .iter()
                                .any(|r| r.binding == binding.id && !r.extracted),
                        "Open the source of the mapped axis"
                    );
                }
                let mut values = match action {
                    SamplingAction::Current => vec![view.cursor],
                    SamplingAction::Endpoints => vec![parameter.minimum, parameter.maximum],
                    SamplingAction::Three => vec![
                        parameter.minimum,
                        parameter.minimum + (parameter.maximum - parameter.minimum) / 2.,
                        parameter.maximum,
                    ],
                    SamplingAction::KeepSlice | SamplingAction::Resample => {
                        let Some((&first, rest)) = row.samples.split_first() else {
                            anyhow::bail!("Choose a binding with this axis")
                        };
                        let value = view
                            .cursor
                            .clamp(first, rest.last().copied().unwrap_or(first));
                        let reduction = if action == SamplingAction::KeepSlice {
                            ensure!(
                                row.samples.contains(&view.cursor),
                                "Select a stored slice on every target"
                            );
                            AxisReduction::Slice(view.cursor)
                        } else {
                            AxisReduction::Resample(value)
                        };
                        let binding = view.rows.iter().find(|r| r.target == row.target).unwrap();
                        let dim = &binding.axes[binding.horizontal];
                        commands.edit_binding_grid(
                            BindingGridEdit::Edit {
                                owner: binding.binding.clone(),
                                operation: GridOperation::RemoveAxis {
                                    axis_id: dim.id.clone(),
                                    reduction: Some(reduction),
                                    keep_pending: false,
                                },
                            },
                            Default::default(),
                            &Default::default(),
                        )?;
                        edits += 1;
                        changes.push(SamplingChange {
                            row,
                            after: 0,
                            values: vec![value],
                        });
                        continue;
                    }
                };
                values.retain(|v| !row.samples.contains(v));
                if action == SamplingAction::Current && !row.samples.is_empty() {
                    let i = view
                        .rows
                        .iter()
                        .position(|r| r.target == row.target)
                        .unwrap();
                    if !view.has_keyform(i) {
                        let cell = view
                            .cell(i)
                            .ok_or_else(|| anyhow::anyhow!("Invalid grid coordinate"))?;
                        cell.apply(commands, None)?;
                        edits += 1;
                    }
                } else {
                    ids.push(row.target.id.clone());
                }
                changes.push(SamplingChange {
                    row,
                    after: 0,
                    values,
                });
            }
            if !ids.is_empty() {
                edits += commands.edit_parameter_keyforms(
                    &ids,
                    axis,
                    view.cursor,
                    match action {
                        SamplingAction::Current => ParameterKeyformAction::AddCurrent,
                        SamplingAction::Endpoints => ParameterKeyformAction::AddEndpoints,
                        SamplingAction::Three => ParameterKeyformAction::AddEndpointsAndMidpoint,
                        _ => unreachable!(),
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
            let result = commands.read_document()?;
            for change in &mut changes {
                let t = &change.row.target;
                let binding = if t.kind == ObjectKind::Glue {
                    result
                        .glue_grid(&t.id)
                        .map(|_| ObjectRef::new(ObjectKind::GlueBinding, &t.id))
                } else if t.kind == ObjectKind::Mesh {
                    result
                        .binding_for_mesh(&t.id)
                        .map(|b| ObjectRef::new(ObjectKind::MeshBinding, &b.id))
                } else {
                    change
                        .row
                        .binding
                        .as_ref()
                        .and_then(|b| result.scene_binding(&b.id))
                        .or_else(|| {
                            let [id] = result.scene_binding_ids(&t.id) else {
                                return None;
                            };
                            result.scene_binding(id)
                        })
                        .map(|b| ObjectRef::new(ObjectKind::SceneBinding, &b.id))
                };
                if let Some(binding) = binding {
                    change.after = OrdinaryGridSource::resolve(&result, &binding, None)
                        .ok_or_else(|| anyhow::anyhow!("Missing resulting grid"))?
                        .size;
                } else {
                    ensure!(
                        matches!(action, SamplingAction::Resample | SamplingAction::KeepSlice),
                        "Missing ordinary binding"
                    );
                }
            }
            Ok((changes, edits > 0))
        })?;
        Ok(SamplingPlan {
            source,
            changed,
            draft: EditPreview::from_candidate(draft, captured.captured.snapshot.clone(), changes)?,
        })
    }
}
impl crate::Editor {
    pub fn execute_parameter_sampling(
        &mut self,
        document: crate::DocumentId,
        plan: &SamplingPlan,
    ) -> Result<()> {
        ensure!(
            self.edit_target() == crate::EditTarget::Character,
            "Choose an editable character axis"
        );
        self.ensure_authoring_session(document, "Function")?;
        ensure!(plan.changed, "All requested samples already exist");
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| {
                let targets = plan
                    .changes()
                    .iter()
                    .map(|c| c.row.target.clone())
                    .collect::<Vec<_>>();
                doc.check_sampling(plan.source, &targets)?;
                let receipt = doc.publish_preview(&plan.draft)?;
                Ok(doc.authoring_result(receipt).with_preview(&plan.draft))
            })
            .map(|_| ())
    }
}
