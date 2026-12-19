//! Classify edits once and preserve command order within each group.
use super::*;

#[derive(Default)]
struct EditBatch {
    shared: Vec<FunctionEdit>,
    columns: Vec<FunctionEdit>,
    shapes: Vec<FunctionEdit>,
    ordinary: Vec<FunctionEdit>,
    stages: Vec<FunctionEdit>,
}

impl EditBatch {
    fn plan(edits: Vec<FunctionEdit>) -> Result<Self, Status> {
        use FunctionEdit::*;
        let count = edits.len();
        let mut batch = Self::default();
        for edit in edits {
            let group = match edit {
                BindExpression { .. }
                | DisconnectExpression { .. }
                | ExpressionCurve { .. }
                | SharePhysics { .. }
                | IndependentPhysics { .. } => &mut batch.stages,
                IsolateColumn { .. }
                | RejoinColumn { .. }
                | DisconnectColumn { .. }
                | EditColumnLayout { .. }
                | SetColumnScalar { .. } => &mut batch.columns,
                SetSharedScalar { .. } | EditSharedLayout { .. } => &mut batch.shared,
                SetShapeScalar { .. } => &mut batch.shapes,
                _ => &mut batch.ordinary,
            };
            group.push(edit);
        }
        if !batch.shared.is_empty() && batch.shared.len() != count {
            return Err(Status::error(
                "CONFLICTING_FUNCTION_EDIT",
                "Review shared sources separately",
            ));
        }
        Ok(batch)
    }
}

impl DocumentBuilder {
    pub fn edit_function(&mut self, edit: FunctionEdit) -> Result<(), Status> {
        self.edit_function_batch(vec![edit])
    }

    fn apply_stage_edits(&mut self, edits: Vec<FunctionEdit>) -> Result<(), Status> {
        use FunctionEdit::*;
        let mut stages = BTreeMap::new();
        for edit in edits {
            match edit {
                BindExpression { expression, call } => {
                    self.bind_expression(&expression, call)?;
                    continue;
                }
                DisconnectExpression { entry } => {
                    self.disconnect_expression(&entry)?;
                    continue;
                }
                _ => {}
            }
            let id = match &edit {
                SharePhysics { group, .. } | IndependentPhysics { group, .. } => group.clone(),
                ExpressionCurve { entry, .. } => entry.clone(),
                _ => unreachable!("ordinary edit"),
            };

            if stages.get(&id).is_some_and(|prior| prior != &edit) {
                return Err(Status::error("CONFLICTING_FUNCTION_EDIT", id));
            }
            stages.insert(id, edit);
        }
        // Resolve every source against the same candidate. Ambiguous chains
        // would otherwise depend on how clients sorted their selected rows.
        for edit in stages.values() {
            if let SharePhysics { source, .. } = edit {
                if stages.contains_key(source) {
                    return Err(Status::error("CONFLICTING_FUNCTION_EDIT", source));
                }
            }
        }
        for edit in stages.into_values() {
            match edit {
                SharePhysics { group, source } => self.bind_physics_call(&group, Some(&source))?,
                IndependentPhysics { group, changes } => {
                    self.bind_physics_call(&group, None)?;
                    if !changes.is_empty() {
                        self.patch_physics(&crate::document::PhysicsPatch {
                            asset_id: self.physics().as_ref().unwrap().id.clone(),
                            asset_changes: vec![],
                            rig: Some(crate::document::PhysicsRigPatch {
                                group_id: group,
                                changes,
                            }),
                        })?;
                    }
                }
                ExpressionCurve {
                    entry,
                    fps,
                    segments,
                } => self.drive_contribution(&entry, fps, segments)?,
                _ => unreachable!(),
            }
        }
        Ok(())
    }

    /// Validate a group of dependent edits as one graph. Multiple views of
    /// one source key must agree on its new value and coordinate.
    pub fn edit_function_batch(&mut self, edits: Vec<FunctionEdit>) -> Result<(), Status> {
        self.edit_function_batch_controlled(edits, &ConversionControl::default())
    }

    pub fn edit_function_batch_controlled(
        &mut self,
        edits: Vec<FunctionEdit>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.write(|this| {
            control.check()?;
            let batch = EditBatch::plan(edits)?;
            this.edit_shared_tables(batch.shared, control)?;
            this.edit_columns(batch.columns, control)?;
            this.edit_shape_fields(batch.shapes, control)?;
            this.apply_ordinary_edits(batch.ordinary, control)?;
            // Library edits read a preview first. Install stage references
            // only after the entire graph is ready for them.
            control.check()?;
            this.apply_stage_edits(batch.stages)?;
            control.check()
        })
    }

    fn apply_ordinary_edits(
        &mut self,
        edits: Vec<FunctionEdit>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        use FunctionEdit::*;
        if edits.is_empty() {
            return Ok(());
        }
        let properties = edits
            .iter()
            .any(|e| matches!(e, MapProperty { .. } | SetProperty { .. }))
            .then(|| self.preview())
            .transpose()?;
        let mut names = HashMap::new();
        if edits
            .iter()
            .any(|e| matches!(e, FunctionEdit::IndependentKey { .. }))
        {
            for id in self.motion_order() {
                if let Some(m) = self.motion(id) {
                    names.insert(id.clone(), m.name.clone());
                }
            }
        }
        self.edit_functions(|graph, catalog| {
            let mut editor = GraphEditor {
                graph,
                catalog,
                writes: BatchWrites::default(),
            };
            let mut edits = edits.into_iter().peekable();
            while let Some(edit) = edits.next() {
                control.check()?;
                use crate::document::GridOperation;
                match edit {
                    InsertScalarSample {
                        function,
                        axis,
                        sample,
                    } => {
                        let mut samples = vec![GridInsertion {
                            axis_id: axis,
                            sample,
                        }];
                        while let Some(InsertScalarSample { axis, sample, .. }) = edits.next_if(
                            |e| matches!(e, InsertScalarSample { function: f, .. } if *f == function),
                        ) {
                            samples.push(GridInsertion {
                                axis_id: axis,
                                sample,
                            });
                        }
                        edit_scalar(
                            control,
                            editor.graph,
                            function,
                            GridOperation::InsertSamples { samples },
                        )?;
                        continue;
                    }
                    EditDeformGrid {
                        id,
                        operation:
                            GridOperation::InsertSample {
                                axis_id,
                                id: sample,
                                value,
                            },
                    } => {
                        let operation =
                            collect_insertions(axis_id, sample, value, &mut edits, |e| match e {
                                EditDeformGrid { id: key, operation } if *key == id => {
                                    Some(operation)
                                }
                                _ => None,
                            });
                        let (call, grid, _) = deform_mut(editor.graph, &id)?;
                        crate::function::deform::edit(control, call, grid, operation)?;
                        continue;
                    }
                    _ => {}
                }
                let (address, plan) = match edit {
                    MapProperty {
                        address,
                        source,
                        input,
                        from,
                        to,
                    } => {
                        let slot = properties.as_ref().unwrap().property_slot(&address)?;
                        (address, slot.remap(source, input, from, to)?)
                    }
                    SetProperty { address, source } => {
                        let slot = properties.as_ref().unwrap().property_slot(&address)?;
                        (address, slot.edits(source)?)
                    }
                    edit => {
                        editor.apply(control, ApplicationUpdate::Whole, edit, &names)?;
                        continue;
                    }
                };
                let update = match address {
                    PropertyAddress::ApplicationWeight { .. } => ApplicationUpdate::Weight,
                    PropertyAddress::State {
                        application: Some(_),
                        ..
                    } => ApplicationUpdate::Source,
                    _ => ApplicationUpdate::Whole,
                };
                for edit in plan {
                    editor.apply(control, update, edit, &names)?;
                }
            }
            control.check()?;
            editor.writes.finish(editor.graph)
        })
    }
}
