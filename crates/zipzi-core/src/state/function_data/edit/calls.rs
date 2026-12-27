//! Local composite definitions, calls, exported ports and their presets.
use super::*;

impl GraphEditor<'_> {
    pub(super) fn push_call(
        &mut self,
        owner: String,
        id: String,
        function: String,
        arguments: Vec<FunctionArgument>,
    ) -> Result<(), Status> {
        definition_mut(self.graph, &owner)?.calls.push(Call {
            id,
            function_id: function,
            arguments: arguments_by_port(arguments)?,
            weights: None,
        });
        Ok(())
    }

    pub(super) fn create(
        &mut self,
        id: String,
        name: String,
        domain: ControlDomain,
        unit: Unit,
    ) -> Result<(), Status> {
        let domain = match unit {
            Unit::Control => Domain::Control(domain),
            Unit::Degrees => Domain::Degrees(domain),
            _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &id)),
        };
        create_composite(
            self.graph,
            self.catalog,
            id,
            name,
            vec![Input {
                id: "x".into(),
                name: "x".into(),
                domain,
            }],
        )
    }

    pub(super) fn edit_inputs(&mut self, owner: String, inputs: Vec<Input>) -> Result<(), Status> {
        if !self.catalog.contains_key(&owner) {
            return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
        }
        check_inputs(&inputs)?;
        definition_mut(self.graph, &owner)?.inputs = inputs;
        Ok(())
    }

    pub(super) fn add_scalar_grid(
        &mut self,
        owner: String,
        id: String,
        function: String,
        grid: input::ScalarGrid,
        arguments: Vec<FunctionArgument>,
    ) -> Result<(), Status> {
        let cells = Grid {
            axes: grid.axes,
            rows: grid.cells,
        };
        validate_cells(&function, &cells)?;
        let grid = SampleTable::scalar_table(
            cells.axes,
            grid.unit,
            cells.rows.into_iter().map(|r| r.value).collect(),
        );
        validate_table(&function, &grid)?;
        insert(self.graph, function.clone(), FunctionDef::Table(grid))?;
        self.push_call(owner, id, function, arguments)
    }

    pub(super) fn set_scalar_cell(
        &mut self,
        function: String,
        output: String,
        samples: BTreeMap<String, String>,
        value: f32,
    ) -> Result<(), Status> {
        let Some(FunctionDef::Table(grid)) = self.graph.functions.get_mut(&function) else {
            return Err(Status::error("MISSING_SCALAR_GRID", function));
        };
        if grid.sampling != Sampling::Exact {
            return Err(Status::error("INVALID_GRID_OPERATION", function));
        }
        set_table_scalar(grid, &output, &samples, value.into())
    }

    pub(super) fn set_arguments(
        &mut self,
        owner: String,
        call: String,
        arguments: Vec<FunctionArgument>,
    ) -> Result<(), Status> {
        let target = definition_mut(self.graph, &owner)?
            .calls
            .iter_mut()
            .find(|c| c.id == call)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
        target.arguments = arguments_by_port(arguments)?;
        Ok(())
    }

    pub(super) fn rename_output(
        &mut self,
        owner: String,
        id: String,
        name: Option<String>,
    ) -> Result<(), Status> {
        if !definition(self.graph, &owner)?
            .outputs
            .iter()
            .any(|e| e.id == id)
        {
            return Err(Status::error("MISSING_FUNCTION_OUTPUT", &id));
        }
        let template = self
            .catalog
            .get_mut(&owner)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
        if let Some(name) = name {
            template.output_names.insert(id, name);
        } else {
            template.output_names.remove(&id);
        }
        Ok(())
    }

    pub(super) fn replace_output(
        &mut self,
        owner: String,
        id: String,
        call: String,
        output: String,
    ) -> Result<(), Status> {
        if !self.catalog.contains_key(&owner) {
            return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
        }
        let export = definition_mut(self.graph, &owner)?
            .outputs
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &id))?;
        export.call_id = call;
        export.output_id = output;
        Ok(())
    }

    pub(super) fn remove_output(&mut self, owner: String, id: String) -> Result<(), Status> {
        let template = self
            .catalog
            .get_mut(&owner)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
        let outputs = &mut definition_mut(self.graph, &owner)?.outputs;
        let i = outputs
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &id))?;
        outputs.remove(i);
        template.output_names.remove(&id);
        Ok(())
    }

    pub(super) fn export_output(
        &mut self,
        owner: String,
        id: String,
        call: String,
        output: String,
    ) -> Result<(), Status> {
        if !self.catalog.contains_key(&owner) {
            return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
        }
        definition_mut(self.graph, &owner)?.outputs.push(Export {
            id,
            call_id: call,
            output_id: output,
        });
        Ok(())
    }

    pub(super) fn remove_call(&mut self, owner: String, call: String) -> Result<(), Status> {
        let c = definition_mut(self.graph, &owner)?;
        let index = c
            .calls
            .iter()
            .position(|p| p.id == call)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
        let removed = c.calls.remove(index);
        for input in argument_sources(&removed) {
            self.writes
                .released
                .entry(owner.clone())
                .or_default()
                .insert(input.to_owned());
        }
        let outputs: HashSet<_> = c
            .outputs
            .iter()
            .filter(|e| e.call_id == call)
            .map(|e| e.id.clone())
            .collect();
        c.outputs.retain(|e| e.call_id != call);
        if let Some(template) = self.catalog.get_mut(&owner) {
            template.output_names.retain(|id, _| !outputs.contains(id));
        }
        targets_mut(self.graph, self.catalog, &owner)?.retain(|app| {
            if outputs.contains(&app.output_id) {
                self.writes.release_weight(app);
                false
            } else {
                true
            }
        });
        Ok(())
    }
}

fn arguments_by_port(args: Vec<FunctionArgument>) -> Result<BTreeMap<String, Argument>, Status> {
    let mut inputs = BTreeMap::new();
    for a in args {
        if inputs.insert(a.port.clone(), argument(a.value)).is_some() {
            return Err(Status::error("DUPLICATE_FUNCTION_INPUT", a.port));
        }
    }
    Ok(inputs)
}

fn check_inputs(inputs: &[Input]) -> Result<(), Status> {
    for port in inputs {
        if port.id.trim().is_empty()
            || port.id.contains('\0')
            || port.name.trim().is_empty()
            || port.name.contains('\0')
        {
            return Err(Status::error("INVALID_FUNCTION_INPUT", &port.id));
        }
    }
    Ok(())
}

pub(super) fn create_composite(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    id: String,
    name: String,
    inputs: Vec<Input>,
) -> Result<(), Status> {
    check_inputs(&inputs)?;
    insert(
        graph,
        id.clone(),
        FunctionDef::Composite(Composite {
            inputs,
            ..Default::default()
        }),
    )?;
    catalog.insert(
        id,
        FunctionTemplate {
            name,
            output_names: Default::default(),
            applications: vec![],
        },
    );
    Ok(())
}

pub(super) fn apply_preset(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    owner: &str,
    call: &str,
    source_instance: Option<&str>,
    presets: Option<Vec<String>>,
) -> Result<(), Status> {
    let c = definition(graph, owner)?;
    let source = &c
        .calls
        .iter()
        .find(|a| a.id == call)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call))?
        .function_id;
    let targets = if let Some(instance) = source_instance {
        &graph
            .instances
            .get(instance)
            .filter(|i| i.function_id == *source)
            .ok_or_else(|| Status::error("INVALID_PRESET_SOURCE", instance))?
            .applications
    } else {
        &catalog
            .get(source)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_PRESET", source))?
            .applications
    };
    let applicable = |a: &&Application| {
        !matches!(
            a.target,
            Target::Timeline {
                channel: TimelineTarget::Events | TimelineTarget::PhysicsReset { .. }
            }
        )
    };
    let choices = if let Some(ids) = presets {
        let by_id: HashMap<_, _> = targets
            .iter()
            .filter(applicable)
            .map(|a| (a.id.as_str(), a))
            .collect();
        let mut seen = HashSet::new();
        ids.iter()
            .map(|id| {
                if !seen.insert(id) {
                    return Err(Status::error("DUPLICATE_PRESET", id));
                }
                by_id
                    .get(id.as_str())
                    .copied()
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_PRESET", id))
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        targets.iter().filter(applicable).collect()
    };
    if choices.is_empty() {
        return Err(Status::error("MISSING_FUNCTION_PRESET", source));
    }
    let mut outputs = HashMap::new();
    for export in c.outputs.iter().filter(|e| e.call_id == call) {
        outputs
            .entry(export.output_id.clone())
            .or_insert_with(|| export.id.clone());
    }
    let mut exports = vec![];
    let mut apps = vec![];
    for app in choices {
        if app
            .weight()
            .is_some_and(|weight| !matches!(weight, Argument::Constant { .. }))
        {
            return Err(Status::error("PRESET_WEIGHT_SOURCE_REQUIRED", &app.id));
        }
        let output = outputs.entry(app.output_id.clone()).or_insert_with(|| {
            let id = format!("{call}/{}", app.output_id);
            exports.push(Export {
                id: id.clone(),
                call_id: call.into(),
                output_id: app.output_id.clone(),
            });
            id
        });
        apps.push(Application {
            id: format!("{call}/{}", app.id),
            output_id: output.clone(),
            target: app.target.clone(),
            weight: app.weight.clone(),
        });
    }
    definition_mut(graph, owner)?.outputs.extend(exports);
    let dest = targets_mut(graph, catalog, owner)?;
    for app in apps {
        if let Some(existing) = dest.iter().find(|a| a.id == app.id) {
            if existing != &app {
                return Err(Status::error("DUPLICATE_ID", &app.id));
            }
        } else {
            dest.push(app);
        }
    }
    Ok(())
}
