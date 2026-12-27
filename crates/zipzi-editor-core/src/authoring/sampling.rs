//! The review strip owns the same draft that will be published on confirmation.
use super::*;
use crate::{OrdinaryGridSource, ParameterTimelineSource};
use anyhow::{Result, ensure};
use zipzi_contract::document::{AxisReduction, BindingGridEdit, GridOperation};
use zipzi_core::{BindingAxisEditing, function::PropertyKey as Key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplingAction {
    Current,
    Endpoints,
    Three,
    KeepSlice,
    Resample,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SamplingTarget {
    pub target: ObjectRef,
    pub name: String,
    pub binding: Option<ObjectRef>,
    pub before: usize,
    pub samples: Vec<f32>,
    /// One free property per picker row. Selected properties on the same
    /// target are submitted as a single new group.
    pub properties: Vec<Key>,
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

pub(super) fn create_property_group(
    commands: &mut zipzi_sdk::Commands<'_>,
    id: &str,
    properties: Vec<zipzi_core::function::PropertyKey>,
    axes: Vec<zipzi_core::BindingAxis>,
) -> Result<(), zipzi_core::Status> {
    commands.edit_binding_grid(
        BindingGridEdit::CreateProperties {
            id: id.into(),
            properties,
        },
        Default::default(),
        &Default::default(),
    )?;
    for axis in axes {
        commands.edit_binding_grid(
            BindingGridEdit::Edit {
                owner: id.into(),
                operation: GridOperation::AddAxis { axis },
            },
            Default::default(),
            &Default::default(),
        )?;
    }
    Ok(())
}

impl Document {
    pub(crate) fn plan_property_group(
        &self,
        id: &str,
        properties: Vec<zipzi_core::function::PropertyKey>,
        axes: Vec<zipzi_core::BindingAxis>,
    ) -> Result<EditPreview<FunctionTarget>> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit() && self.character_axis_active() && !self.linked_preview(),
            "Choose an editable parameter slice"
        );
        Ok(EditPreview::prepare(
            &self.session,
            "Create property samples",
            None,
            |cmd| {
                create_property_group(cmd, id, properties, axes)?;
                Ok(self.parameter_function_target())
            },
        )?)
    }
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
        let mut rows = Vec::new();
        for t in &self.context().selections {
            if !matches!(
                t.kind,
                ObjectKind::Mesh
                    | ObjectKind::Deformer
                    | ObjectKind::Bone
                    | ObjectKind::Part
                    | ObjectKind::Glue
            ) {
                continue;
            }
            let name = index.name(t);
            let mut existing = false;
            for b in index.bindings.iter().filter(|b| {
                !b.blend
                    && b.target == *t
                    && matches!(
                        b.reference.kind,
                        ObjectKind::MeshBinding
                            | ObjectKind::SceneBinding
                            | ObjectKind::GlueBinding
                    )
            }) {
                existing = true;
                let mut label = name.to_owned();
                if let Some(group) = model.property_table(&b.reference.id) {
                    let names = group
                        .ports
                        .group_edges(&group.application)
                        .into_iter()
                        .filter_map(|(_, a)| {
                            crate::timeline::shape_member_label(a.target.table_property()?)
                        })
                        .collect::<Vec<_>>();
                    if !names.is_empty() {
                        label.push_str(&format!(" · {}", names.join(", ")));
                    }
                }
                rows.push(SamplingTarget {
                    target: t.clone(),
                    name: label,
                    binding: Some(b.reference.clone()),
                    before: OrdinaryGridSource::resolve(&model, &b.reference, None)
                        .map_or(b.points.len(), |g| g.size),
                    samples: b
                        .axes
                        .iter()
                        .find(|a| a.parameter_id == *parameter)
                        .map_or_else(Vec::new, |a| a.keys.clone()),
                    properties: vec![],
                });
            }
            if matches!(t.kind, ObjectKind::Bone | ObjectKind::Deformer) {
                for key in model.scene_fields(&t.id) {
                    if model.binding_for_property(&key).is_some() {
                        continue;
                    }
                    let Some(label) = crate::timeline::shape_member_label(&key) else {
                        continue;
                    };
                    rows.push(SamplingTarget {
                        target: t.clone(),
                        name: format!("{name} · {label}"),
                        binding: None,
                        before: 0,
                        samples: vec![],
                        properties: vec![key],
                    });
                }
            } else if !existing {
                rows.push(SamplingTarget {
                    target: t.clone(),
                    name: name.to_owned(),
                    binding: None,
                    before: 0,
                    samples: vec![],
                    properties: vec![],
                });
            }
        }
        rows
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
        Ok(())
    }

    pub fn plan_parameter_sampling(
        &self,
        source: ParameterTimelineSource,
        targets: &[ObjectRef],
        action: SamplingAction,
    ) -> Result<SamplingPlan> {
        self.check_sampling(source, targets)?;
        let options = self.sampling_targets();
        let mut rows = Vec::new();
        for t in targets {
            let mut found = options.iter().filter(|r| r.target == *t);
            let first = found
                .next()
                .ok_or_else(|| anyhow::anyhow!("Select an ordinary shape target"))?;
            ensure!(
                found.all(|b| b.binding.is_none()),
                "Choose a specific property group"
            );
            if first.binding.is_some() {
                rows.push(first.clone());
            } else {
                rows.extend(options.iter().filter(|r| r.target == *t).cloned());
            }
        }
        self.plan_sampling_rows(source, &rows, action)
    }

    pub fn plan_sampling_rows(
        &self,
        source: ParameterTimelineSource,
        picked: &[SamplingTarget],
        action: SamplingAction,
    ) -> Result<SamplingPlan> {
        let mut rows: Vec<SamplingTarget> = Vec::new();
        let mut targets = vec![];
        let choices = self.sampling_targets();
        for (i, pick) in picked.iter().enumerate() {
            ensure!(
                choices.contains(pick) && !picked[..i].contains(pick),
                "Sampling selection changed"
            );
            if !targets.contains(&pick.target) {
                targets.push(pick.target.clone());
            }
            if let Some(binding) = &pick.binding {
                self.ensure_editable(std::slice::from_ref(binding))?;
            } else if !pick.properties.is_empty()
                && let Some(group) = rows
                    .iter_mut()
                    .find(|r| r.target == pick.target && r.binding.is_none())
            {
                group.properties.extend_from_slice(&pick.properties);
                continue;
            }
            rows.push(pick.clone());
        }
        self.check_sampling(source, &targets)?;
        let view = self.parameter_timeline().unwrap();
        let axis = &view.context.axis.id;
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
                    if !matches!(row.target.kind, ObjectKind::Bone | ObjectKind::Deformer)
                        && let Some(program) = model.function_program()
                    {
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
                                .any(|r| r.binding == binding.id && r.editable_grid()),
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
                        let binding = view
                            .rows
                            .iter()
                            .find(|r| Some(&r.binding) == row.binding.as_ref().map(|b| &b.id))
                            .unwrap();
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
                if !row.properties.is_empty() {
                    let id = Uuid::new_v4().to_string();
                    let mut keys = values.clone();
                    keys.dedup();
                    create_property_group(
                        commands,
                        &id,
                        row.properties.clone(),
                        vec![zipzi_core::BindingAxis::new(axis, keys)],
                    )?;
                    edits += 1;
                } else if action == SamplingAction::Current && !row.samples.is_empty() {
                    let i = view
                        .rows
                        .iter()
                        .position(|r| Some(&r.binding) == row.binding.as_ref().map(|b| &b.id))
                        .unwrap();
                    if !view.has_keyform(i) {
                        let cell = view
                            .cell(i)
                            .ok_or_else(|| anyhow::anyhow!("Invalid grid coordinate"))?;
                        cell.apply(commands, None)?;
                        edits += 1;
                    }
                } else {
                    ids.push(
                        row.binding
                            .as_ref()
                            .filter(|b| b.kind == ObjectKind::SceneBinding)
                            .unwrap_or(&row.target)
                            .id
                            .clone(),
                    );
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
                            change
                                .row
                                .properties
                                .first()
                                .and_then(|p| result.binding_for_property(p))
                        })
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
                let mut targets = plan
                    .changes()
                    .iter()
                    .map(|c| c.row.target.clone())
                    .collect::<Vec<_>>();
                targets.sort();
                targets.dedup();
                doc.check_sampling(plan.source, &targets)?;
                let receipt = doc.publish_preview(&plan.draft)?;
                Ok(doc.authoring_result(receipt).with_preview(&plan.draft))
            })
            .map(|_| ())
    }
}
