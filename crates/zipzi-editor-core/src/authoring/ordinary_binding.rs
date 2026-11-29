//! Ordinary binding workflow. SDK plans own all grid conversion and validation.
use super::*;
use anyhow::{Result, ensure};
use zipzi_contract::authoring::BindingAuthoringEdit;
use zipzi_contract::document::BindingGridEdit;
use zipzi_contract::document::BindingGridTarget;
use zipzi_contract::document::GridOperation;
use zipzi_core::BindingAxisEditing;

#[derive(Clone, Debug)]
pub enum OrdinaryBindingAction {
    Create(ObjectRef),
    AddAxis {
        binding: ObjectRef,
        parameter: String,
    },
    SetParameter {
        axis: ObjectRef,
        parameter: String,
        reduction: Option<f32>,
    },
    InsertSample {
        axis: ObjectRef,
        value: f32,
    },
    MoveSample {
        sample: ObjectRef,
        value: f32,
    },
    DeleteSample(ObjectRef),
    RemoveAxis {
        axis: ObjectRef,
        reduction: Option<f32>,
    },
    Delete(ObjectRef),
    PartDrawOrder {
        binding: ObjectRef,
        value: f32,
    },
}

/// Parameter-panel shortcut applied to every directly selected ordinary target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterKeyformAction {
    AddCurrent,
    DeleteCurrent,
    AddEndpoints,
    AddEndpointsAndMidpoint,
    DeleteAll,
}
impl ParameterKeyformAction {
    fn adds_samples(self) -> bool {
        matches!(
            self,
            Self::AddCurrent | Self::AddEndpoints | Self::AddEndpointsAndMidpoint
        )
    }
}
#[derive(Clone, Debug)]
enum Native {
    Request {
        source: crate::runtime_host::HostedSource,
        edit: BindingAuthoringEdit,
        limits: zipzi_core::state::ConversionLimits,
    },
    Grid(crate::EditPreview<zipzi_core::state::ConversionOutcome>),
    Part(crate::EditPreview<()>),
}
#[derive(Clone, Debug)]
pub struct OrdinaryBindingPlan {
    native: Native,
    control: zipzi_sdk::ConversionControl,
    version: zipzi_sdk::Version,
    preview: Vec<(String, f32)>,
    pub binding: ObjectRef,
    pub target: ObjectRef,
    pub selection: ObjectRef,
    pub deleted_binding: bool,
    pub report: Option<zipzi_sdk::ConversionReport>,
    pub cost: zipzi_core::state::ConversionWork,
}
#[derive(Clone, Debug)]
pub struct OrdinaryBindingCapture(OrdinaryBindingPlan);
impl OrdinaryBindingCapture {
    pub fn plan(&self, control: &zipzi_sdk::ConversionControl) -> Result<OrdinaryBindingPlan> {
        control
            .check()
            .map_err(|s| anyhow::anyhow!("{}: {}", s.code, s.message))?;
        let mut plan = self.0.clone();
        plan.control = control.clone();
        if let Native::Request {
            source,
            edit,
            limits,
        } = &plan.native
        {
            let edit = edit.clone();
            let limits = *limits;
            let native = crate::EditPreview::convert(
                source,
                "Edit binding",
                limits,
                control,
                move |commands, control| {
                    super::binding::apply_binding(commands, edit, limits, control)
                },
            )?;
            plan.cost = native.outcome.work;
            plan.report = Some(native.outcome.report.clone());
            plan.native = Native::Grid(native);
        }
        Ok(plan)
    }
}
impl Document {
    pub fn capture_ordinary_binding(
        &self,
        action: &OrdinaryBindingAction,
    ) -> Result<OrdinaryBindingCapture> {
        Ok(OrdinaryBindingCapture(
            self.prepare_ordinary_binding(action)?,
        ))
    }
    pub fn plan_ordinary_binding(
        &self,
        action: &OrdinaryBindingAction,
    ) -> Result<OrdinaryBindingPlan> {
        self.capture_ordinary_binding(action)?
            .plan(&Default::default())
    }

    /// Add or remove the current parameter coordinate for all selected ordinary
    /// targets. The candidate composes every target edit and publishes once, so
    /// the whole shortcut is one undo step and cannot leave a partial result.
    pub fn edit_selected_parameter_keyforms(
        &mut self,
        parameter_id: &str,
        action: ParameterKeyformAction,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        let source = self.session.capture_authoring();
        let document = source.captured.snapshot.document();
        let parameter = document
            .parameter(parameter_id)
            .ok_or_else(|| anyhow::anyhow!("Parameter no longer exists"))?;
        ensure!(
            parameter.kind == zipzi_core::ParameterKind::Normal,
            "Only normal parameters support ordinary keyforms"
        );
        let targets: Vec<_> = self
            .context()
            .selections
            .iter()
            .filter(|target| {
                matches!(
                    target.kind,
                    ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Part | ObjectKind::Bone
                )
            })
            .cloned()
            .collect();
        ensure!(!targets.is_empty(), "Select an editable object first");

        let mut edit = source.begin_draft(match action {
            ParameterKeyformAction::AddCurrent => "Add parameter keyform",
            ParameterKeyformAction::DeleteCurrent => "Delete parameter keyform",
            ParameterKeyformAction::AddEndpoints => "Add parameter endpoint keyforms",
            ParameterKeyformAction::AddEndpointsAndMidpoint => {
                "Add parameter endpoint and midpoint keyforms"
            }
            ParameterKeyformAction::DeleteAll => "Delete all parameter keyforms",
        })?;
        let value = self
            .session
            .preview_values()
            .get(parameter_id)
            .copied()
            .unwrap_or(parameter.default_value)
            .clamp(parameter.minimum, parameter.maximum);
        let mut added_values = match action {
            ParameterKeyformAction::AddCurrent => vec![value],
            ParameterKeyformAction::AddEndpoints => {
                vec![parameter.minimum, parameter.maximum]
            }
            ParameterKeyformAction::AddEndpointsAndMidpoint => vec![
                parameter.minimum,
                parameter.minimum + (parameter.maximum - parameter.minimum) / 2.,
                parameter.maximum,
            ],
            ParameterKeyformAction::DeleteCurrent | ParameterKeyformAction::DeleteAll => Vec::new(),
        };
        added_values.sort_by(f32::total_cmp);
        added_values.dedup();
        let changed = edit.apply(|candidate| {
            let mut changed = 0usize;
            for target in &targets {
                // Each distinct selected target owns its grid. Earlier target edits in
                // this batch cannot change the binding or axes looked up here.
                let existing = match target.kind {
                    ObjectKind::Mesh => document
                        .binding_for_mesh(&target.id)
                        .map(|binding| (binding.id.clone(), binding.axes.as_slice())),
                    ObjectKind::Deformer | ObjectKind::Part | ObjectKind::Bone => document
                        .binding_for_scene(&target.id)
                        .map(|binding| (binding.id.clone(), binding.axes.as_slice())),
                    _ => None,
                };
                let (binding_id, axes) = if let Some(existing) = existing {
                    existing
                } else if action.adds_samples() {
                    let id = Uuid::new_v4().to_string();
                    candidate.edit_binding_grid(
                        BindingGridEdit::Create {
                            id: id.clone(),
                            target: if target.kind == ObjectKind::Mesh {
                                BindingGridTarget::Mesh(target.id.clone())
                            } else {
                                BindingGridTarget::Scene(target.id.clone())
                            },
                        },
                        Default::default(),
                        &Default::default(),
                    )?;
                    (id, &[][..])
                } else {
                    continue;
                };

                let axis = axes.iter().find(|axis| axis.parameter_id == parameter_id);
                let operations = match (action, axis) {
                    (
                        ParameterKeyformAction::AddCurrent
                        | ParameterKeyformAction::AddEndpoints
                        | ParameterKeyformAction::AddEndpointsAndMidpoint,
                        None,
                    ) => vec![GridOperation::AddAxis {
                        axis: zipzi_core::BindingAxis::new(parameter_id, added_values.clone()),
                    }],
                    (
                        ParameterKeyformAction::AddCurrent
                        | ParameterKeyformAction::AddEndpoints
                        | ParameterKeyformAction::AddEndpointsAndMidpoint,
                        Some(axis),
                    ) => added_values
                        .iter()
                        .filter(|value| !axis.keys.contains(value))
                        .map(|&value| GridOperation::InsertSample {
                            axis_id: axis.id.clone(),
                            id: Uuid::new_v4().to_string(),
                            value,
                        })
                        .collect(),
                    (ParameterKeyformAction::DeleteCurrent, Some(axis)) => axis
                        .samples
                        .iter()
                        .find(|sample| sample.value == value)
                        .map(|sample| {
                            if axis.samples.len() == 1 {
                                GridOperation::RemoveAxis {
                                    axis_id: axis.id.clone(),
                                    reduction: Some(
                                        zipzi_contract::document::AxisReduction::Slice(value),
                                    ),
                                    keep_pending: false,
                                }
                            } else {
                                GridOperation::DeleteSample {
                                    sample_id: sample.id.clone(),
                                }
                            }
                        })
                        .into_iter()
                        .collect(),
                    (ParameterKeyformAction::DeleteAll, Some(axis)) => {
                        let reduction = value.clamp(axis.keys[0], *axis.keys.last().unwrap());
                        vec![GridOperation::RemoveAxis {
                            axis_id: axis.id.clone(),
                            reduction: Some(zipzi_contract::document::AxisReduction::Resample(
                                reduction,
                            )),
                            keep_pending: false,
                        }]
                    }
                    (
                        ParameterKeyformAction::DeleteCurrent | ParameterKeyformAction::DeleteAll,
                        None,
                    ) => Vec::new(),
                };
                for operation in operations {
                    candidate.edit_binding_grid(
                        BindingGridEdit::Edit {
                            owner: binding_id.clone(),
                            operation,
                        },
                        Default::default(),
                        &Default::default(),
                    )?;
                    changed += 1;
                }
            }
            Ok(changed)
        })?;
        ensure!(
            changed > 0,
            "The selected objects already have the requested keyform state"
        );
        let receipt = edit.commit_to(&mut self.session)?;
        self.pristine_blank = None;
        self.consume_authoring_receipt(&receipt, None);
        self.context.reconcile(&self.object_index());
        Ok(self.authoring_result(receipt))
    }

    fn ordinary_part_keyform(&self, binding: &ObjectRef) -> Result<zipzi_core::PartKeyform> {
        let model_read_guard_46 = self.model();
        let b = model_read_guard_46
            .scene_binding(&binding.id)
            .ok_or_else(|| anyhow::anyhow!("Expected Part binding"))?;
        let zipzi_core::SceneTrack::Part { keyforms, .. } = &b.track else {
            anyhow::bail!("Expected Part binding")
        };
        let parameters = self.parameters();
        let active: Vec<_> = b
            .axes
            .iter()
            .filter(|a| !a.parameter_id.is_empty())
            .collect();
        ensure!(!active.is_empty(), "Select a stored keyform first");
        keyforms
            .iter()
            .find(|f| {
                f.keys.len() == active.len()
                    && active.iter().zip(&f.keys).all(|(a, k)| {
                        parameters.iter().any(|p| {
                            if p.id != a.parameter_id {
                                return false;
                            }
                            let model_read_guard_47 = self.model();
                            let parameter = model_read_guard_47.parameter(&p.id).unwrap();
                            let value = if parameter.repeat {
                                let range = p.maximum - p.minimum;
                                p.minimum + (p.value - p.minimum).rem_euclid(range)
                            } else {
                                p.value
                            };
                            (value - k).abs() < 1e-6
                        })
                    })
            })
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Select a stored keyform first"))
    }
    pub fn ordinary_part_draw_order(&self, binding: &ObjectRef) -> Result<f32> {
        Ok(self.ordinary_part_keyform(binding)?.draw_order)
    }
    pub fn ordinary_binding(&self, object: &ObjectRef) -> Option<crate::BindingInfo> {
        let index = self.object_index();
        index
            .bindings
            .iter()
            .find(|b| {
                !b.blend
                    && matches!(
                        b.reference.kind,
                        ObjectKind::MeshBinding | ObjectKind::SceneBinding
                    )
                    && (&b.reference == object
                        || &b.target == object
                        || b.axes.iter().any(|a| {
                            a.id == object.id || a.samples.iter().any(|s| s.id == object.id)
                        }))
            })
            .cloned()
    }
    pub fn ordinary_binding_creation_capability(
        &self,
        object: &ObjectRef,
    ) -> Result<zipzi_contract::authoring::CapabilityState> {
        ensure!(
            matches!(
                object.kind,
                ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Part | ObjectKind::Bone
            ),
            "Expected ordinary binding target"
        );
        self.model()
            .require_object(object.kind.sdk_kind().unwrap(), &object.id)?;
        if self.model().binding_for_mesh(&object.id).is_some()
            || self.model().binding_for_scene(&object.id).is_some()
        {
            return Ok(zipzi_contract::authoring::CapabilityState::Unavailable {
                code: "BINDING_CONFLICT",
            });
        }
        Ok(self
            .authoring_capabilities(object)?
            .state(AuthoringAction::Patch))
    }
    fn prepare_ordinary_binding(
        &self,
        action: &OrdinaryBindingAction,
    ) -> Result<OrdinaryBindingPlan> {
        use OrdinaryBindingAction as A;
        self.ensure_authoring_idle()?;
        let captured_source = self.session.capture_authoring();
        let source = match action {
            A::Create(o) | A::Delete(o) | A::DeleteSample(o) => o,
            A::AddAxis { binding, .. } | A::PartDrawOrder { binding, .. } => binding,
            A::SetParameter { axis, .. }
            | A::InsertSample { axis, .. }
            | A::RemoveAxis { axis, .. } => axis,
            A::MoveSample { sample, .. } => sample,
        };
        self.model().require_object(
            source
                .kind
                .sdk_kind()
                .ok_or_else(|| anyhow::anyhow!("Expected binding object"))?,
            &source.id,
        )?;
        let existing = self.ordinary_binding(source);
        let (binding, target) = if let A::Create(target) = action {
            ensure!(
                matches!(
                    self.ordinary_binding_creation_capability(target)?,
                    zipzi_contract::authoring::CapabilityState::Available
                ),
                "Binding target is unavailable"
            );
            (
                ObjectRef::new(
                    if target.kind == ObjectKind::Mesh {
                        ObjectKind::MeshBinding
                    } else {
                        ObjectKind::SceneBinding
                    },
                    Uuid::new_v4().to_string(),
                ),
                target.clone(),
            )
        } else {
            let b = existing
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Ordinary binding no longer exists"))?;
            (b.reference.clone(), b.target.clone())
        };
        let axis = || {
            existing
                .as_ref()
                .and_then(|b| b.axes.iter().find(|a| a.id == source.id))
                .ok_or_else(|| anyhow::anyhow!("Binding axis no longer exists"))
        };
        let mut selection = source.clone();
        let mut preview = vec![];
        let edit = match action {
            A::Create(_) => {
                selection = binding.clone();
                BindingGridEdit::Create {
                    id: binding.id.clone(),
                    target: if target.kind == ObjectKind::Mesh {
                        BindingGridTarget::Mesh(target.id.clone())
                    } else {
                        BindingGridTarget::Scene(target.id.clone())
                    },
                }
            }
            A::Delete(_) => {
                selection = target.clone();
                BindingGridEdit::Delete {
                    owner: binding.id.clone(),
                }
            }
            A::PartDrawOrder { value, .. } => {
                ensure!(value.is_finite(), "Invalid draw order");
                self.ensure_editable(std::slice::from_ref(&binding))?;
                let mut form = self.ordinary_part_keyform(&binding)?;
                preview = self
                    .parameters()
                    .iter()
                    .map(|p| (p.id.clone(), p.value))
                    .collect();
                form.draw_order = *value;
                return Ok(OrdinaryBindingPlan {
                    native: Native::Part(crate::EditPreview::prepare(
                        &self.session,
                        "Edit Part keyform",
                        Some(captured_source.version()),
                        |commands| {
                            commands.set_scene_keyform(
                                &binding.id,
                                zipzi_core::SceneKeyform::Part(form),
                            )
                        },
                    )?),
                    control: Default::default(),
                    version: captured_source.version(),
                    preview,
                    binding: binding.clone(),
                    target,
                    selection: binding,
                    deleted_binding: false,
                    report: None,
                    cost: Default::default(),
                });
            }
            _ => {
                let operation = match action {
                    A::AddAxis { parameter, .. } => {
                        let keys = if parameter.is_empty() {
                            vec![0., 1.]
                        } else {
                            let model = self.model();
                            let p = model
                                .parameter(parameter)
                                .ok_or_else(|| anyhow::anyhow!("Parameter no longer exists"))?;
                            let mut keys = vec![p.minimum, p.default_value, p.maximum];
                            keys.sort_by(f32::total_cmp);
                            keys.dedup();
                            keys
                        };
                        let a = zipzi_core::BindingAxis::new(parameter.clone(), keys);
                        selection = ObjectRef::new(ObjectKind::BindingAxis, &a.id);
                        GridOperation::AddAxis { axis: a }
                    }
                    A::SetParameter {
                        parameter,
                        reduction,
                        ..
                    } => {
                        axis()?;
                        GridOperation::SetParameter {
                            axis_id: source.id.clone(),
                            parameter_id: parameter.clone(),
                            reduction: reduction
                                .map(zipzi_contract::document::AxisReduction::Slice),
                        }
                    }
                    A::InsertSample { value, .. } => {
                        axis()?;
                        let id = Uuid::new_v4().to_string();
                        selection = ObjectRef::new(ObjectKind::BindingSample, &id);
                        GridOperation::InsertSample {
                            axis_id: source.id.clone(),
                            id,
                            value: *value,
                        }
                    }
                    A::MoveSample { value, .. } => GridOperation::MoveSample {
                        sample_id: source.id.clone(),
                        value: *value,
                    },
                    A::DeleteSample(_) => {
                        selection = ObjectRef::new(
                            ObjectKind::BindingAxis,
                            existing
                                .as_ref()
                                .unwrap()
                                .axes
                                .iter()
                                .find(|a| a.samples.iter().any(|s| s.id == source.id))
                                .ok_or_else(|| anyhow::anyhow!("Sample no longer exists"))?
                                .id
                                .clone(),
                        );
                        GridOperation::DeleteSample {
                            sample_id: source.id.clone(),
                        }
                    }
                    A::RemoveAxis { reduction, .. } => {
                        axis()?;
                        selection = binding.clone();
                        GridOperation::RemoveAxis {
                            axis_id: source.id.clone(),
                            reduction: reduction
                                .map(zipzi_contract::document::AxisReduction::Slice),
                            keep_pending: false,
                        }
                    }
                    _ => unreachable!(),
                };
                BindingGridEdit::Edit {
                    owner: binding.id.clone(),
                    operation,
                }
            }
        };
        Ok(OrdinaryBindingPlan {
            version: captured_source.version(),
            report: None,
            cost: Default::default(),
            control: Default::default(),
            native: Native::Request {
                source: captured_source.clone(),
                edit: BindingAuthoringEdit::Grid(edit),
                limits: zipzi_core::state::ConversionLimits::default(),
            },
            preview,
            binding,
            target,
            selection,
            deleted_binding: matches!(action, A::Delete(_)),
        })
    }
    pub fn execute_ordinary_binding(
        &mut self,
        plan: &OrdinaryBindingPlan,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        plan.control
            .check()
            .map_err(|s| anyhow::anyhow!("{}: {}", s.code, s.message))?;
        ensure!(
            plan.version == self.session.version(),
            "Binding plan expired"
        );
        for (id, value) in &plan.preview {
            ensure!(
                self.parameters()
                    .iter()
                    .any(|p| &p.id == id && p.value == *value),
                "Keyform context changed"
            );
        }
        let receipt = match &plan.native {
            Native::Request { .. } => anyhow::bail!("Binding plan has not been built"),
            Native::Grid(p) => p.publish(&mut self.session)?,
            Native::Part(candidate) => candidate.publish(&mut self.session)?,
        };
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.pristine_blank = None;
            self.consume_authoring_receipt(&receipt, None);
            self.context.reconcile(&self.object_index());
        }
        Ok(self.authoring_result(receipt))
    }
}
impl crate::Editor {
    pub fn execute_ordinary_binding(
        &mut self,
        document: crate::DocumentId,
        plan: &OrdinaryBindingPlan,
    ) -> Result<OperationResult> {
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling),
            "Modeling context changed"
        );
        self.ensure_authoring_target(document, "Binding")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|d| d.execute_ordinary_binding(plan))
    }
}
