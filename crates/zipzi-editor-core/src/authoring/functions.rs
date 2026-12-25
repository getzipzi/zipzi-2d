//! The confirmation and the publication refer to the same hosted Draft.
use super::*;
use anyhow::{Result, ensure};
use zipzi_core::function::FunctionEdit;
use zipzi_core::function::PropertyKey as StateProperty;

/// A hosted draft can survive a tab change without a document revision change.
#[derive(Clone, Debug)]
pub struct FunctionTarget(u64, Option<String>, bool);

impl Document {
    pub(super) fn parameter_function_target(&self) -> FunctionTarget {
        FunctionTarget(self.tabs.generation, None, false)
    }
    pub fn plan_function(&self, edit: FunctionEdit) -> Result<EditPreview<FunctionTarget>> {
        self.plan_functions(vec![edit])
    }
    pub fn plan_functions(&self, edits: Vec<FunctionEdit>) -> Result<EditPreview<FunctionTarget>> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "Finish the pending edit before changing calls"
        );
        use zipzi_core::function::{CHARACTER_INSTANCE, PropertyAddress};
        let model = self.model();
        let application_bone = |id: &str| {
            model
                .function_applications(CHARACTER_INSTANCE)
                .find(|app| app.id == id)
                .and_then(|app| app.bone_channel())
                .map(|(bone, _)| bone)
        };
        for edit in &edits {
            match edit {
                FunctionEdit::SetStep { property, .. } => {
                    self.ensure_editable(&[crate::TimelineChannelId::Property(
                        StateProperty::Selection {
                            member: property.clone(),
                        },
                    )
                    .object()
                    .unwrap()])?
                }
                FunctionEdit::RemoveStep { id, .. } | FunctionEdit::RemoveDiscrete { id } => {
                    if let Some(property) = model
                        .function_applications(CHARACTER_INSTANCE)
                        .find(|a| a.id == *id)
                        .and_then(|a| a.target.selection())
                    {
                        self.ensure_editable(&[crate::TimelineChannelId::Property(
                            StateProperty::Selection {
                                member: property.clone(),
                            },
                        )
                        .object()
                        .unwrap()])?
                    }
                }
                FunctionEdit::SetSlotColor { slot, .. }
                | FunctionEdit::SetProperty {
                    address:
                        PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::SlotColor { slot, .. },
                            ..
                        },
                    ..
                }
                | FunctionEdit::MapProperty {
                    address:
                        PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::SlotColor { slot, .. },
                            ..
                        },
                    ..
                } => self.ensure_editable(&[ObjectRef::new(ObjectKind::Slot, slot)])?,
                FunctionEdit::SetConstraintInput { constraint, .. }
                | FunctionEdit::SetProperty {
                    address:
                        PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::Constraint { constraint, .. },
                            ..
                        },
                    ..
                }
                | FunctionEdit::MapProperty {
                    address:
                        PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::Constraint { constraint, .. },
                            ..
                        },
                    ..
                } => {
                    self.ensure_editable(&[ObjectRef::new(ObjectKind::RigConstraint, constraint)])?
                }
                _ => {}
            }
            let mesh = match edit {
                FunctionEdit::SetDeformCell { id, .. }
                | FunctionEdit::EditDeformGrid { id, .. }
                | FunctionEdit::RemoveDeformGrid { id } => model
                    .function_applications(CHARACTER_INSTANCE)
                    .find(|a| a.id == *id)
                    .and_then(|a| a.mesh_deform()),
                FunctionEdit::AddDeformGrid { mesh, .. }
                | FunctionEdit::ApplyMeshAppearance { mesh, .. }
                | FunctionEdit::SetProperty {
                    address:
                        PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::MeshAppearance { mesh, .. },
                            ..
                        },
                    ..
                }
                | FunctionEdit::MapProperty {
                    address:
                        PropertyAddress::State {
                            key: zipzi_core::function::PropertyKey::MeshAppearance { mesh, .. },
                            ..
                        },
                    ..
                } => Some(mesh.as_str()),
                FunctionEdit::RemoveMeshAppearance { id } => model
                    .function_applications(CHARACTER_INSTANCE)
                    .find(|app| app.id == *id)
                    .and_then(|app| app.mesh_appearance())
                    .map(|(id, _)| id),
                _ => None,
            };
            if let Some(mesh) = mesh {
                self.ensure_editable(&[ObjectRef::new(ObjectKind::Mesh, mesh)])?;
            }
            let bone = match edit {
                FunctionEdit::ApplyBone { bone, .. } | FunctionEdit::BoneKey { bone, .. } => {
                    Some(bone.as_str())
                }
                FunctionEdit::RemoveBone { id } => application_bone(id),
                FunctionEdit::SetProperty { address, .. }
                | FunctionEdit::MapProperty { address, .. } => match address {
                    PropertyAddress::State {
                        key: zipzi_core::function::PropertyKey::Bone { bone, .. },
                        ..
                    } => Some(bone.as_str()),
                    PropertyAddress::ApplicationWeight { application } => {
                        application_bone(application)
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(bone) = bone {
                self.ensure_editable(&[ObjectRef::new(ObjectKind::Bone, bone)])?;
            }
        }
        let property = !edits.is_empty()
            && edits.iter().all(|e| {
                matches!(
                    e,
                    FunctionEdit::SetProperty { .. } | FunctionEdit::MapProperty { .. }
                )
            });
        let expression = match edits.as_slice() {
            [FunctionEdit::BindExpression { expression, .. }] => Some(expression.clone()),
            [FunctionEdit::DisconnectExpression { entry }]
            | [FunctionEdit::ExpressionCurve { entry, .. }] => self
                .model()
                .expression_entry(entry)
                .map(|(e, _)| e.id.clone()),
            _ => None,
        };
        Ok(EditPreview::prepare(
            &self.session,
            "Edit function",
            None,
            |c| {
                c.edit_function_batch(edits)
                    .map(|_| FunctionTarget(self.tabs.generation, expression, property))
            },
        )?)
    }

    /// Compare the published and proposed final parameters from the same raw
    /// inputs. A contribution's "before" is only the previous mix in that pass.
    /// Evaluate each snapshot once even when the draft rewires several outputs.
    pub fn planned_control_changes(
        &self,
        plan: &EditPreview<FunctionTarget>,
    ) -> Result<std::collections::HashMap<String, (f32, f32)>> {
        let baseline = plan.baseline().document();
        let candidate = plan.snapshot().snapshot.document();
        let mut before: zipzi_core::function::Arguments = baseline
            .parameter_order()
            .iter()
            .filter_map(|id| baseline.parameter(id))
            .map(|p| (p.id.clone(), self.authoring_input_value(p)))
            .collect();
        let mut after = before.clone();
        baseline.apply_character_controls(&mut before)?;
        let frame = candidate.apply_character_controls(&mut after)?;
        Ok(frame
            .iter()
            .flat_map(|f| &f.contributions)
            .map(|c| {
                (
                    c.application.clone(),
                    (before[&c.parameter], after[&c.parameter]),
                )
            })
            .collect())
    }

    pub fn planned_control_values(
        &self,
        plan: &EditPreview<FunctionTarget>,
        application: &str,
    ) -> Result<(f32, f32)> {
        self.planned_control_changes(plan)?
            .get(application)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("Control contribution unavailable"))
    }

    pub fn execute_function(
        &mut self,
        plan: &EditPreview<FunctionTarget>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "The Timeline has an active gesture"
        );
        ensure!(
            self.tabs.generation == plan.outcome.0,
            "Function target changed"
        );
        let receipt = self.publish_preview(plan)?;
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
}
impl crate::Editor {
    pub fn execute_function(
        &mut self,
        document: crate::DocumentId,
        plan: &EditPreview<FunctionTarget>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_session(document, "Function")?;
        ensure!(
            matches!(
                self.edit_target(),
                crate::EditTarget::Motion
                    | crate::EditTarget::Character
                    | crate::EditTarget::Definition
            ) || (plan.outcome.2 && self.edit_target() == crate::EditTarget::Setup)
                || (self.expression_target().is_some()
                    && self.expression_target() == plan.outcome.1.as_deref()),
            "Choose an editable function"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.execute_function(plan))
    }
}

impl Document {
    pub fn plan_mapped_key(
        &self,
        call: &str,
        track: &str,
        value: f32,
    ) -> Result<crate::EditPreview<FunctionTarget>> {
        use anyhow::anyhow;
        self.ensure_authoring_idle()?;
        ensure!(!self.has_pending_edit(), "Finish the pending edit first");
        let view = self
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter view"))?;
        let mapping = view
            .mapped_motions(&self.skeletal_document())
            .into_iter()
            .find(|m| m.call == call)
            .ok_or_else(|| anyhow!("Missing motion call"))?;
        let row = mapping
            .tracks
            .iter()
            .find(|r| r.track == track)
            .ok_or_else(|| anyhow!("Missing source track"))?;
        ensure!(
            row.projection.is_some(),
            "Edit this track in its source motion"
        );
        let edit = zipzi_sdk::MotionCurveEdit::WriteBoneKey {
            bone: row.bone.clone(),
            channel: row.channel,
            track_id: row.track.clone(),
            key_id: uuid::Uuid::new_v4().to_string(),
            time: mapping.seconds,
            value: Some(value),
        };
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit mapped source key",
            None,
            |c| {
                c.edit_motion_curve(&mapping.source.clip, edit)
                    .map(|_| FunctionTarget(self.tabs.generation, None, false))
            },
        )?)
    }
}

impl Document {
    /// Add one required input, materializing its starting value in every
    /// caller (including definitions that have no live instance).
    pub fn plan_function_input(
        &self,
        owner: &str,
        input: zipzi_core::function::Input,
        initial: f32,
    ) -> Result<EditPreview<FunctionTarget>> {
        use zipzi_core::function::{FunctionArgument, FunctionDef, FunctionValue};
        ensure!(input.domain.contains(initial), "Value outside input domain");
        let model = self.skeletal_document();
        let program = model
            .function_program()
            .ok_or_else(|| anyhow::anyhow!("Missing program"))?;
        let Some(FunctionDef::Composite(body)) = program.definition(owner) else {
            anyhow::bail!("Missing function")
        };
        let mut inputs = body.inputs.clone();
        inputs.push(input.clone());
        let mut edits = vec![FunctionEdit::EditInputs {
            owner: owner.into(),
            inputs,
        }];
        for (caller, def) in &program.graph().functions {
            let FunctionDef::Composite(scope) = def else {
                continue;
            };
            for call in scope.calls.iter().filter(|c| c.function_id == owner) {
                let mut arguments = call
                    .arguments
                    .iter()
                    .map(|(port, source)| FunctionArgument {
                        port: port.clone(),
                        value: source.into(),
                    })
                    .collect::<Vec<_>>();
                arguments.push(FunctionArgument {
                    port: input.id.clone(),
                    value: FunctionValue::Constant {
                        unit: input.domain.unit(),
                        value: initial,
                    },
                });
                edits.push(FunctionEdit::SetArguments {
                    owner: caller.clone(),
                    call: call.id.clone(),
                    arguments,
                });
            }
        }
        self.plan_functions(edits)
    }
}

impl Document {
    pub fn plan_delta_links(
        &self,
        id: &str,
        mix: zipzi_core::BlendConstraintMix,
        constraints: Vec<String>,
    ) -> Result<EditPreview<FunctionTarget>> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "Finish the pending edit before changing the delta"
        );
        let mut binding = self
            .model()
            .blend_binding(id)
            .ok_or_else(|| anyhow::anyhow!("MISSING_BINDING"))?
            .clone();
        binding.constraint_mix = mix;
        binding.constraint_ids = constraints;
        Ok(EditPreview::prepare(
            &self.session,
            "Edit delta constraints",
            None,
            |commands| {
                commands
                    .replace_blend_binding(binding)
                    .map(|_| FunctionTarget(self.tabs.generation, None, false))
            },
        )?)
    }
}

impl Document {
    /// Keep the interactive preview configuration on one undoable editor-state
    /// write. Sampling a definition never enables the interactive player.
    pub fn plan_interactive_preset(
        &self,
        breath: Option<zipzi_core::function::BreathDef>,
        blink: Option<zipzi_core::function::AutoEyeBlinkDef>,
    ) -> Result<EditPreview<FunctionTarget>> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "Finish the active edit before changing preview settings"
        );
        let mut state = self.model().editor_state().clone();
        state.breath_preset = breath;
        state.blink_timing = blink;
        Ok(EditPreview::prepare(
            &self.session,
            "Edit interactive preview",
            None,
            |commands| {
                commands
                    .replace_editor_state(state)
                    .map(|_| FunctionTarget(self.tabs.generation, None, true))
            },
        )?)
    }
}

impl crate::Editor {
    /// Check the complete published graph (including dormant and stage callers)
    /// at commit time, even when the dialog was opened on an unused function.
    pub fn edit_definition_asset(
        &mut self,
        document: crate::DocumentId,
        action: crate::DefinitionEdit,
        name: &str,
    ) -> Result<String> {
        use crate::DefinitionEdit::*;
        use zipzi_core::function::FunctionDef;
        self.ensure_authoring_session(document, "Function")?;
        let doc = self.document().unwrap();
        doc.ensure_authoring_idle()?;
        ensure!(!doc.has_pending_edit(), "Finish the pending edit first");
        let name = name.trim().to_owned();
        ensure!(
            matches!(action, Delete(_)) || (!name.is_empty() && !name.contains('\0')),
            "Invalid name"
        );
        let id = match &action {
            Rename(id) | Delete(id) => id.clone(),
            _ => uuid::Uuid::new_v4().to_string(),
        };
        let assets = doc.asset_index();
        if let Delete(source) = &action {
            ensure!(
                assets.direct_count(source) == Some(0),
                "Function is in use or its references could not be checked"
            );
        }
        let plan = EditPreview::prepare(&doc.session, "Edit function catalog", None, |commands| {
            if matches!(action, Create) {
                return commands.edit_function_batch(vec![FunctionEdit::CreateComposite {
                    id: id.clone(),
                    name,
                    inputs: vec![],
                }]);
            }
            commands.edit_functions(|graph, catalog| {
                let source = match &action {
                    Rename(k) | Delete(k) | Duplicate(k) => k,
                    Create => unreachable!(),
                };
                let Some(template) = catalog.get_mut(source) else {
                    return Err(zipzi_sdk::Status::error(
                        "MISSING_FUNCTION_TEMPLATE",
                        source,
                    ));
                };
                match action {
                    Rename(_) => template.name = name,
                    Delete(_) => {
                        if graph.instances.values().any(|i| i.function_id == *source) {
                            return Err(zipzi_sdk::Status::error("FUNCTION_IN_USE", source));
                        }
                        graph.functions.remove(source);
                        catalog.remove(source);
                    }
                    Duplicate(_) => {
                        let mut copy = template.clone();
                        copy.name = name;
                        // Copy private operations and keys. Retain explicit references
                        // to published definitions, motion sources and shared leaves.
                        let mut todo = vec![(source.clone(), id.clone())];
                        while let Some((old, new)) = todo.pop() {
                            let Some(mut def) = graph.functions.get(&old).cloned() else {
                                return Err(zipzi_sdk::Status::error("MISSING_FUNCTION", old));
                            };
                            if let FunctionDef::Composite(c) = &mut def {
                                for call in &mut c.calls {
                                    let key = &call.function_id;
                                    if assets.direct_count(key) == Some(1)
                                        && !assets
                                            .rows
                                            .iter()
                                            .any(|r| r.definition.as_ref() == Some(key))
                                        && !graph.instances.values().any(|i| i.function_id == *key)
                                    {
                                        let fresh = uuid::Uuid::new_v4().to_string();
                                        todo.push((key.clone(), fresh.clone()));
                                        call.function_id = fresh;
                                    }
                                }
                            }
                            graph.functions.insert(new, def);
                        }
                        catalog.insert(id.clone(), copy);
                    }
                    Create => unreachable!(),
                }
                Ok(())
            })
        })?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| {
                let receipt = doc.publish_preview(&plan)?;
                Ok(doc.authoring_result(receipt).with_preview(&plan))
            })?;
        Ok(id)
    }
}
