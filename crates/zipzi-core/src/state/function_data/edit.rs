//! Authoring at a composite boundary. A call has no playback state and
//! never implicitly acquires event cursors or a second constraint solver.
use super::*;
mod columns;
mod extract;
#[cfg(test)]
mod insertion_tests;
mod shape;
mod shared;
use crate::document::{GridInsertion, MotionCurve, MotionKey, MotionSegment};
use crate::skeleton::{BoneChannel, Channel};
use crate::state::ConversionControl;
use std::collections::HashSet;

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn argument(value: FunctionValue) -> Argument {
    match value {
        FunctionValue::Constant { unit, value } => Argument::Constant { unit, value },
        FunctionValue::Input { input } => Argument::Input(input),
        FunctionValue::Output { call, output } => Argument::Output {
            call_id: call,
            output_id: output,
        },
    }
}

fn deform_mut<'a>(
    graph: &'a mut FunctionGraph,
    id: &str,
) -> Result<(&'a mut Call, &'a mut SampleTable, String), Status> {
    let (call, FunctionDef::Table(grid), port) = owned_property(
        graph,
        id,
        |a| a.mesh_deform().is_some(),
        "MISSING_DEFORM_GRID",
    )?
    else {
        return Err(Status::error("MISSING_DEFORM_GRID", id));
    };
    if grid.offsets(&port).is_none() {
        return Err(Status::error("MISSING_DEFORM_GRID", id));
    }
    Ok((call, grid, port))
}
fn owned_property<'a>(
    graph: &'a mut FunctionGraph,
    id: &str,
    accept: impl Fn(&Application) -> bool,
    code: &'static str,
) -> Result<(&'a mut Call, &'a mut FunctionDef, String), Status> {
    let missing = || Status::error(code, id);
    let (apps, exports) = character_links(graph)?;
    let app = apps
        .iter()
        .find(|a| a.id == id && accept(a))
        .ok_or_else(missing)?;
    if apps
        .iter()
        .any(|a| a.id != id && a.output_id == app.output_id)
    {
        return Err(Status::error("SHARED_FUNCTION_SOURCE", id));
    }
    let export = exports
        .iter()
        .find(|e| e.id == app.output_id)
        .ok_or_else(missing)?;
    let port = export.output_id.clone();
    let call_id = export.call_id.clone();
    let root = definition(graph, CHARACTER_INSTANCE)?;
    let function = root
        .calls
        .iter()
        .find(|c| c.id == call_id)
        .ok_or_else(missing)?
        .function_id
        .clone();
    if root.outputs.iter().filter(|e| e.call_id == call_id).count() != 1
        || graph
            .functions
            .values()
            .filter_map(|d| {
                if let FunctionDef::Composite(c) = d {
                    Some(&c.calls)
                } else {
                    None
                }
            })
            .flatten()
            .filter(|c| c.function_id == function)
            .count()
            != 1
    {
        return Err(Status::error("SHARED_FUNCTION_SOURCE", id));
    }
    // The graph owns both entries. The caller updates arguments and axes atomically.
    let mut entries = graph
        .functions
        .iter_mut()
        .filter(|(key, _)| key.as_str() == CHARACTER_INSTANCE || **key == function);
    let (_, a) = entries.next().ok_or_else(missing)?;
    let (_, b) = entries.next().ok_or_else(missing)?;
    let (root, grid) = match (a, b) {
        (FunctionDef::Composite(c), g) | (g, FunctionDef::Composite(c)) => (c, g),
        _ => return Err(missing()),
    };
    Ok((
        root.calls.iter_mut().find(|c| c.id == call_id).unwrap(),
        grid,
        port,
    ))
}

/// Combine the insertions of one gesture without moving any value write
/// or source change across a structural edit.
fn collect_insertions(
    axis: String,
    id: String,
    value: f32,
    edits: &mut std::iter::Peekable<impl Iterator<Item = FunctionEdit>>,
    operation: impl Fn(&FunctionEdit) -> Option<&crate::document::GridOperation>,
) -> crate::document::GridOperation {
    use crate::document::GridOperation;
    let mut samples = vec![GridInsertion {
        axis_id: axis,
        sample: crate::BindingSample { id, value },
    }];
    while let Some(GridOperation::InsertSample { axis_id, id, value }) =
        edits.peek().and_then(&operation)
    {
        samples.push(GridInsertion {
            axis_id: axis_id.clone(),
            sample: crate::BindingSample {
                id: id.clone(),
                value: *value,
            },
        });
        edits.next();
    }
    GridOperation::InsertSamples { samples }
}

fn edit_scalar(
    control: &ConversionControl,
    graph: &mut FunctionGraph,
    function: String,
    op: crate::document::GridOperation,
) -> Result<(), Status> {
    let Some(FunctionDef::Table(grid)) = graph.functions.get_mut(&function) else {
        return Err(Status::error("MISSING_SCALAR_GRID", function));
    };
    crate::evaluation::function_grid::edit_scalar_grid(control, &function, grid, op)
}

fn definition<'a>(graph: &'a FunctionGraph, owner: &str) -> Result<&'a Composite, Status> {
    match graph.functions.get(owner) {
        Some(FunctionDef::Composite(c)) => Ok(c),
        _ => Err(Status::error("MISSING_COMPOSITE", owner)),
    }
}
fn definition_mut<'a>(
    graph: &'a mut FunctionGraph,
    owner: &str,
) -> Result<&'a mut Composite, Status> {
    match graph.functions.get_mut(owner) {
        Some(FunctionDef::Composite(c)) => Ok(c),
        _ => Err(Status::error("MISSING_COMPOSITE", owner)),
    }
}
fn targets_mut<'a>(
    graph: &'a mut FunctionGraph,
    catalog: &'a mut FunctionCatalog,
    owner: &str,
) -> Result<&'a mut Vec<Application>, Status> {
    if let Some(instance) = graph
        .instances
        .values_mut()
        .find(|i| i.function_id == owner)
    {
        return Ok(&mut instance.applications);
    }
    catalog
        .get_mut(owner)
        .map(|t| &mut t.applications)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", owner))
}
fn insert(graph: &mut FunctionGraph, name: String, body: FunctionDef) -> Result<(), Status> {
    if name.trim().is_empty() || graph.functions.contains_key(&name) {
        return Err(Status::error("DUPLICATE_ID", name));
    }
    graph.functions.insert(name, body);
    Ok(())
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

fn create_composite(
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

fn set_argument(
    graph: &mut FunctionGraph,
    owner: &str,
    call: &str,
    port: &str,
    value: Argument,
) -> Result<(), Status> {
    let slot = definition_mut(graph, owner)?
        .calls
        .iter_mut()
        .find(|c| c.id == call)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call))?
        .arguments
        .get_mut(port)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", port))?;
    *slot = value;
    Ok(())
}

/// Resolve each edit to the owning definition and the actual key ID. A
/// coordinate and a key ID can be two views of the same source key.
#[derive(Default)]
struct BatchWrites {
    points: HashMap<(String, String), (f32, f32)>,
    moved: HashMap<String, Vec<f32>>,
    released: BTreeMap<String, HashSet<String>>,
}

impl BatchWrites {
    fn release_control_source(&mut self, call: &str) {
        self.released
            .entry(CHARACTER_INSTANCE.into())
            .or_default()
            .insert(call.into());
    }

    fn release_weight(&mut self, app: &Application) {
        if let Some(Argument::Output { call_id, .. }) = app.weight() {
            self.release_control_source(call_id);
        }
    }

    // A later edit in the same batch can reconnect a producer or explicitly
    // remove it. Only prune property calls that have no final reader or
    // export. Their reusable definitions stay in the library.
    fn finish(self, graph: &mut FunctionGraph) -> Result<(), Status> {
        for (owner, mut unused) in self.released {
            let c = definition(graph, &owner)?;
            for call in &c.calls {
                for input in argument_sources(call) {
                    unused.remove(input);
                }
                if unused.contains(&call.id)
                    && !matches!(
                        graph.functions.get(&call.function_id),
                        Some(FunctionDef::Steps(_) | FunctionDef::Table(_))
                    )
                    && !matches!(
                        graph.functions.get(&call.function_id),
                        Some(FunctionDef::Curve(curve)) if curve.signature.is_some()
                    )
                {
                    unused.remove(&call.id);
                }
            }
            if owner == CHARACTER_INSTANCE {
                for app in &graph.instances[CHARACTER_INSTANCE].applications {
                    if let Some(Argument::Output { call_id, .. }) = app.weight() {
                        unused.remove(call_id);
                    }
                }
            }
            for export in &c.outputs {
                unused.remove(&export.call_id);
            }
            definition_mut(graph, &owner)?
                .calls
                .retain(|c| !unused.contains(&c.id));
        }
        Ok(())
    }

    fn record(&mut self, source: &str, key: &str, time: f32, value: f32) -> Result<(), Status> {
        let point = (time, value);
        if self
            .points
            .insert((source.into(), key.into()), point)
            .is_some_and(|old| old != point)
        {
            return Err(Status::error("CONFLICTING_FUNCTION_KEY", key));
        }
        Ok(())
    }
}

fn apply_preset(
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

// Property planning produces a complete application. Only the addressed
// field may replace an earlier write to the same application in this batch.
#[derive(Clone, Copy, PartialEq)]
enum ApplicationUpdate {
    Whole,
    Source,
    Weight,
}

fn apply_character(
    update: ApplicationUpdate,
    graph: &mut FunctionGraph,
    writes: &mut BatchWrites,
    app_id: String,
    call: String,
    output: String,
    target: Target,
    mut weight: Option<Argument>,
) -> Result<(), Status> {
    let (apps, exports) = character_links(graph)?;
    let previous = apps.iter().position(|a| a.id == app_id);
    if previous.is_none()
        && (matches!(target, Target::Property{key:PropertyKey::Bone{channel:c,..},..} if c!=BoneChannel::Rotation)
            || matches!(
                target,
                Target::Property {
                    key: PropertyKey::MeshAppearance { .. },
                    contribution: Contribution::Offset
                }
            ))
        && apps.iter().any(|a| a.target == target)
    {
        return Err(Status::error("BINDING_CONFLICT", &app_id));
    }
    let mut output_id = None;
    if previous.is_none() && update != ApplicationUpdate::Whole {
        return Err(Status::error("MISSING_FUNCTION_APPLICATION", &app_id));
    }
    if let Some(i) = previous {
        if !(apps[i].target.control_id().is_some() && target.control_id().is_some())
            && !((apps[i].bone_channel().is_some()
                || apps[i].mesh_appearance().is_some()
                || matches!(&target,Target::Property{key,..} if key.is_scene_output()))
                && apps[i].target == target)
        {
            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app_id));
        }
        let old = &apps[i];
        writes.release_weight(old);
        match update {
            ApplicationUpdate::Whole => {}
            ApplicationUpdate::Source => {
                weight = old.weight.clone();
            }
            ApplicationUpdate::Weight => {
                apps[i].weight = weight;
                return Ok(());
            }
        }
        let export = exports
            .iter_mut()
            .find(|e| e.id == old.output_id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &old.output_id))?;
        if export.call_id == call && export.output_id == output {
            output_id = Some(export.id.clone());
        } else if !apps
            .iter()
            .any(|a| a.id != app_id && a.output_id == old.output_id)
        {
            writes.release_control_source(&export.call_id);
            export.call_id.clone_from(&call);
            export.output_id.clone_from(&output);
            output_id = Some(export.id.clone());
        }
    }
    // A shared export belongs to all its readers. Split only the
    // application being rewired, leaving its siblings on the old port.
    let output_id = output_id.unwrap_or_else(|| {
        let key = if exports.iter().any(|e| e.id == app_id) {
            id()
        } else {
            app_id.clone()
        };
        exports.push(Export {
            id: key.clone(),
            call_id: call,
            output_id: output,
        });
        key
    });
    let app = Application {
        id: app_id,
        output_id,
        target,
        weight,
    };
    if let Some(i) = previous {
        apps[i] = app
    } else {
        apps.push(app)
    }
    Ok(())
}

fn apply(
    control: &ConversionControl,
    update: ApplicationUpdate,
    writes: &mut BatchWrites,
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    edit: FunctionEdit,
    names: &HashMap<String, String>,
) -> Result<(), Status> {
    use FunctionEdit::*;
    match edit {
        IsolateColumn { .. }
        | RejoinColumn { .. }
        | DisconnectColumn { .. }
        | EditColumnLayout { .. }
        | SetColumnScalar { .. }
        | SetSharedScalar { .. }
        | EditSharedLayout { .. }
        | SetShapeScalar { .. }
        | MapProperty { .. }
        | SetProperty { .. }
        | SharePhysics { .. }
        | IndependentPhysics { .. }
        | BindExpression { .. }
        | DisconnectExpression { .. }
        | ExpressionCurve { .. } => {
            unreachable!("stage edits are dispatched to the owning record")
        }
        Create {
            id,
            name,
            domain,
            unit,
        } => {
            let domain = match unit {
                Unit::Control => Domain::Control(domain),
                Unit::Degrees => Domain::Degrees(domain),
                _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &id)),
            };
            create_composite(
                graph,
                catalog,
                id,
                name,
                vec![Input {
                    id: "x".into(),
                    name: "x".into(),
                    domain,
                }],
            )?;
        }
        ExtractPure {
            owner,
            definition,
            name,
            call,
            calls,
            scope,
        } => extract::pure(graph, catalog, owner, definition, name, call, calls, scope)?,
        CreateComposite { id, name, inputs } => create_composite(graph, catalog, id, name, inputs)?,
        EditInputs { owner, inputs } => {
            if !catalog.contains_key(&owner) {
                return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
            }
            check_inputs(&inputs)?;
            definition_mut(graph, &owner)?.inputs = inputs;
        }
        AddScalarGrid {
            owner,
            id,
            function,
            grid,
            arguments,
        } => {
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
            insert(graph, function.clone(), FunctionDef::Table(grid))?;
            definition_mut(graph, &owner)?.calls.push(Call {
                id,
                function_id: function,
                arguments: arguments_by_port(arguments)?,
                weights: None,
            });
        }
        SetScalarCell {
            function,
            output,
            samples,
            value,
        } => {
            let Some(FunctionDef::Table(grid)) = graph.functions.get_mut(&function) else {
                return Err(Status::error("MISSING_SCALAR_GRID", function));
            };
            if grid.sampling != Sampling::Exact {
                return Err(Status::error("INVALID_GRID_OPERATION", function));
            }
            set_table_scalar(grid, &output, &samples, value)?;
        }
        InsertScalarSample {
            function,
            axis,
            sample,
        } => edit_scalar(
            control,
            graph,
            function,
            crate::document::GridOperation::InsertSample {
                axis_id: axis,
                id: sample.id,
                value: sample.value,
            },
        )?,
        ReorderScalarAxes { function, axis_ids } => edit_scalar(
            control,
            graph,
            function,
            crate::document::GridOperation::ReorderAxes { axis_ids },
        )?,
        MoveScalarSample {
            function,
            sample_id,
            value,
        } => edit_scalar(
            control,
            graph,
            function,
            crate::document::GridOperation::MoveSample { sample_id, value },
        )?,
        DeleteScalarSample {
            function,
            sample_id,
        } => edit_scalar(
            control,
            graph,
            function,
            crate::document::GridOperation::DeleteSample { sample_id },
        )?,
        AddScalarOp {
            owner,
            id,
            function,
            operation,
            arguments,
        } => {
            insert(graph, function.clone(), FunctionDef::ScalarOp(operation))?;
            definition_mut(graph, &owner)?.calls.push(Call {
                id,
                function_id: function,
                arguments: arguments_by_port(arguments)?,
                weights: None,
            });
        }
        SetArguments {
            owner,
            call,
            arguments,
        } => {
            let target = definition_mut(graph, &owner)?
                .calls
                .iter_mut()
                .find(|c| c.id == call)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
            target.arguments = arguments_by_port(arguments)?;
        }
        RenameOutput { owner, id, name } => {
            if !definition(graph, &owner)?
                .outputs
                .iter()
                .any(|e| e.id == id)
            {
                return Err(Status::error("MISSING_FUNCTION_OUTPUT", &id));
            }
            let template = catalog
                .get_mut(&owner)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
            if let Some(name) = name {
                template.output_names.insert(id, name);
            } else {
                template.output_names.remove(&id);
            }
        }
        ReplaceOutput {
            owner,
            id,
            call,
            output,
        } => {
            if !catalog.contains_key(&owner) {
                return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
            }
            let export = definition_mut(graph, &owner)?
                .outputs
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &id))?;
            export.call_id = call;
            export.output_id = output;
        }
        RemoveOutput { owner, id } => {
            let template = catalog
                .get_mut(&owner)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
            let outputs = &mut definition_mut(graph, &owner)?.outputs;
            let i = outputs
                .iter()
                .position(|e| e.id == id)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &id))?;
            outputs.remove(i);
            template.output_names.remove(&id);
        }
        AddCall {
            owner,
            id,
            function,
            arguments,
        } => {
            if !matches!(
                graph.functions.get(&function),
                Some(FunctionDef::ScalarOp(_) | FunctionDef::Table(_))
            ) {
                definition(graph, &function)?;
            }
            definition_mut(graph, &owner)?.calls.push(Call {
                id,
                function_id: function,
                arguments: arguments_by_port(arguments)?,
                weights: None,
            });
        }
        ApplyPreset {
            owner,
            call,
            source_instance,
            presets,
        } => {
            apply_preset(
                graph,
                catalog,
                &owner,
                &call,
                source_instance.as_deref(),
                presets,
            )?;
        }
        SetArgument {
            owner,
            call,
            argument: a,
        } => set_argument(graph, &owner, &call, &a.port, argument(a.value))?,
        ArgumentKey {
            owner,
            call,
            port,
            axis,
            curve,
            create,
            coordinate,
            value,
        } => {
            let c = definition(graph, &owner)?;
            let x = c
                .inputs
                .iter()
                .find(|i| i.id == axis)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &axis))?
                .domain;
            let child = c
                .calls
                .iter()
                .find(|a| a.id == call)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
            let y = definition(graph, &child.function_id)?
                .inputs
                .iter()
                .find(|i| i.id == port)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &port))?
                .domain;
            if !x.is_axis() || !x.contains(coordinate) || !y.contains(value) {
                return Err(Status::error("INVALID_FUNCTION_COORDINATE", &call));
            }
            if create {
                if matches!(child.arguments.get(&port), Some(Argument::Output { .. })) {
                    return Err(Status::error("FUNCTION_OUTPUT_CONNECTED", &call));
                }
                let source = id();
                let body = new_curve(x, y.unit(), coordinate, value);
                writes.record(&curve, &body.initial.id, coordinate, value)?;
                insert(graph, curve.clone(), FunctionDef::Curve(body))?;
                definition_mut(graph, &owner)?
                    .calls
                    .push(curve_call(source.clone(), curve, axis));
                set_argument(
                    graph,
                    &owner,
                    &call,
                    &port,
                    Argument::Output {
                        call_id: source,
                        output_id: "value".into(),
                    },
                )?;
            } else {
                let Some(Argument::Output { call_id, output_id }) = child.arguments.get(&port)
                else {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &call));
                };
                let source = c
                    .calls
                    .iter()
                    .find(|a| a.id == *call_id && a.function_id == curve)
                    .ok_or_else(|| Status::error("STALE_FUNCTION_SOURCE", &curve))?;
                let Some(FunctionDef::Curve(body)) = graph.functions.get(&curve) else {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &curve));
                };
                if output_id != &body.output_id
                    || source
                        .arguments
                        .get(&body.input_id)
                        .and_then(Argument::input)
                        != Some(&axis)
                {
                    return Err(Status::error("STALE_FUNCTION_SOURCE", &curve));
                }
                key(writes, graph, &curve, None, coordinate, value)?;
            }
        }
        ScalarKey {
            owner,
            call,
            axis,
            unit,
            coordinate,
            value,
        } => {
            if owner != CHARACTER_INSTANCE && !catalog.contains_key(&owner) {
                return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
            }
            let c = definition(graph, &owner)?;
            let domain = c
                .inputs
                .iter()
                .find(|i| i.id == axis)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &axis))?
                .domain;
            if !domain.is_axis() || !domain.contains(coordinate) || !value.is_finite() {
                return Err(Status::error("INVALID_FUNCTION_COORDINATE", &call));
            }
            if let Some(old) = c.calls.iter().find(|p| p.id == call) {
                let source = old.function_id.clone();
                let Some(FunctionDef::Curve(body)) = graph.functions.get(&source) else {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &call));
                };
                // The axis default and display precision can change without
                // rebinding the call. Both domains still check the coordinate.
                if body
                    .signature
                    .is_none_or(|sig| sig.domain.unit() != domain.unit() || sig.output != unit)
                    || old.arguments.get(&body.input_id).and_then(Argument::input)
                        != Some(axis.as_str())
                {
                    return Err(Status::error("STALE_FUNCTION_SOURCE", &call));
                }
                key(writes, graph, &source, None, coordinate, value)?;
            } else {
                let source = id();
                let body = new_curve(domain, unit, coordinate, value);
                writes.record(&source, &body.initial.id, coordinate, value)?;
                insert(graph, source.clone(), FunctionDef::Curve(body))?;
                let c = definition_mut(graph, &owner)?;
                c.calls.push(curve_call(call.clone(), source, axis));
                // Local root producers stay internal until explicitly applied.
                if owner != CHARACTER_INSTANCE {
                    c.outputs.push(Export {
                        id: call.clone(),
                        call_id: call,
                        output_id: "value".into(),
                    });
                }
            }
        }
        ExportOutput {
            owner,
            id,
            call,
            output,
        } => {
            if !catalog.contains_key(&owner) {
                return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
            }
            definition_mut(graph, &owner)?.outputs.push(Export {
                id,
                call_id: call,
                output_id: output,
            });
        }
        ApplyControl {
            id: app_id,
            call,
            output,
            parameter,
            blend,
            weight,
        } => {
            apply_character(
                update,
                graph,
                writes,
                app_id,
                call,
                output,
                Target::parameter(parameter, blend),
                Some(argument(weight)),
            )?;
        }
        SetStep {
            id: app,
            property,
            axis,
            coordinate,
            value,
        } => {
            let key = StepKey {
                id: id(),
                coordinate,
                value,
            };
            if character_links(graph)?.0.iter().any(|a| a.id == app) {
                let (call, FunctionDef::Steps(track), _) = owned_property(
                    graph,
                    &app,
                    |a| a.target.selection() == Some(&property),
                    "MISSING_STEP_TRACK",
                )?
                else {
                    return Err(Status::error("MISSING_STEP_TRACK", &app));
                };
                if call
                    .arguments
                    .get(StepTrack::INPUT)
                    .and_then(Argument::input)
                    != Some(&axis)
                {
                    return Err(Status::error("STALE_FUNCTION_SOURCE", &app));
                }
                let i = track.keys.partition_point(|k| k.coordinate < coordinate);
                if let Some(prev) = track.keys.get_mut(i).filter(|k| k.coordinate == coordinate) {
                    prev.value = key.value;
                } else {
                    track.keys.insert(i, key);
                }
            } else {
                let call = id();
                let function = id();
                insert(
                    graph,
                    function.clone(),
                    FunctionDef::Steps(StepTrack { keys: vec![key] }),
                )?;
                definition_mut(graph, CHARACTER_INSTANCE)?
                    .calls
                    .push(curve_call(call.clone(), function, axis));
                apply_character(
                    update,
                    graph,
                    writes,
                    app,
                    call,
                    StepTrack::OUTPUT.into(),
                    Target::Property {
                        key: PropertyKey::Selection { member: property },
                        contribution: Contribution::Selection,
                    },
                    None,
                )?;
            }
        }
        RemoveStep { id, key } => {
            let (_, FunctionDef::Steps(track), _) = owned_property(
                graph,
                &id,
                |a| a.target.selection().is_some(),
                "MISSING_STEP_TRACK",
            )?
            else {
                return Err(Status::error("MISSING_STEP_TRACK", &id));
            };
            let index = track
                .keys
                .iter()
                .position(|k| k.id == key)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_KEY", &key))?;
            if track.keys.len() == 1 {
                return Err(Status::error("LAST_FUNCTION_KEY", &key));
            }
            track.keys.remove(index);
        }
        AddDeformGrid {
            id: app,
            mesh,
            axes,
        } => {
            let call = id();
            let function = id();
            let (grid, arguments) = crate::function::deform::create(&function, axes)?;
            insert(graph, function.clone(), FunctionDef::Table(grid))?;
            definition_mut(graph, CHARACTER_INSTANCE)?.calls.push(Call {
                id: call.clone(),
                function_id: function,
                arguments,
                weights: None,
            });
            apply_character(
                update,
                graph,
                writes,
                app,
                call,
                "offsets".into(),
                Target::Property {
                    key: PropertyKey::MeshGeometry { mesh },
                    contribution: Contribution::Offset,
                },
                None,
            )?;
        }
        EditDeformGrid { id, operation } => {
            let (call, grid, _) = deform_mut(graph, &id)?;
            crate::function::deform::edit(control, call, grid, operation)?;
        }
        SetDeformCell {
            id,
            samples,
            mut offsets,
        } => {
            offsets.sort_unstable_by_key(|o| o.vertex_id);
            let (_, grid, port) = deform_mut(graph, &id)?;
            let slot = GridLayout::new(&grid.axes)
                .resolve_address(&samples, grid.outputs[&port].cells())?;
            grid.offsets_mut(&port).unwrap()[slot] = Arc::new(offsets);
            validate_table(&id, grid)?;
        }
        RemoveDeformGrid { id } => remove_character(graph, writes, id, CharacterTarget::Deform)?,
        ApplyMeshAppearance {
            id,
            mesh,
            channel,
            call,
            output,
        } => {
            let target = Target::Property {
                key: PropertyKey::MeshAppearance { mesh, channel },
                contribution: Contribution::Offset,
            };
            apply_character(update, graph, writes, id, call, output, target, None)?;
        }
        RemoveMeshAppearance { id } => {
            remove_character(graph, writes, id, CharacterTarget::MeshAppearance)?
        }
        ApplyBone {
            channel,
            id,
            call,
            output,
            bone,
            weight,
        } => {
            let target = Target::skeletal(bone, Channel::Bone(channel));
            apply_character(
                update,
                graph,
                writes,
                id,
                call,
                output,
                target,
                Some(argument(weight)),
            )?;
        }
        SetSceneScalar { key, source } => {
            if !key.is_scene_output() {
                return Err(Status::error(
                    "INVALID_PROPERTY_ADDRESS",
                    CHARACTER_INSTANCE,
                ));
            }
            let target = Target::Property {
                contribution: key.motion_contribution().unwrap(),
                key,
            };
            let previous = character_links(graph)?
                .0
                .iter()
                .find(|a| a.target == target)
                .map(|a| a.id.clone());
            if let Some(FunctionOutput { call, output }) = source {
                apply_character(
                    update,
                    graph,
                    writes,
                    previous.unwrap_or_else(id),
                    call,
                    output,
                    target,
                    None,
                )?;
            } else {
                remove_character(
                    graph,
                    writes,
                    previous
                        .ok_or_else(|| Status::error("MISSING_APPLICATION", CHARACTER_INSTANCE))?,
                    CharacterTarget::SceneScalar,
                )?;
            }
        }
        SetSlotColor {
            slot,
            channel,
            source,
        } => set_setup_channel(
            graph,
            slot,
            channel.into_channel(),
            source,
            "MISSING_SLOT_INPUT",
        )?,
        SetConstraintInput {
            constraint,
            channel,
            source,
        } => set_setup_channel(
            graph,
            constraint,
            Channel::Constraint(channel),
            source,
            "MISSING_CONSTRAINT_INPUT",
        )?,
        MoveControl { id, before } => {
            let apps = targets_mut(graph, catalog, CHARACTER_INSTANCE)?;
            let index = control_index(apps, &id)?;
            if before.as_deref() == Some(id.as_str()) {
                return Ok(());
            }
            let app = apps.remove(index);
            let at = if let Some(before) = before {
                let at = control_index(apps, &before)?;
                if apps[at].target.control_id() != app.target.control_id() {
                    return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &before));
                }
                at
            } else {
                apps.iter()
                    .rposition(|a| a.target.control_id() == app.target.control_id())
                    .map_or(index, |i| i + 1)
            };
            apps.insert(at, app);
        }
        RemoveControl { id } => remove_character(graph, writes, id, CharacterTarget::Control)?,
        RemoveBone { id } => remove_character(graph, writes, id, CharacterTarget::Bone)?,
        RemoveDiscrete { id } => remove_character(graph, writes, id, CharacterTarget::Discrete)?,
        BoneKey {
            channel,
            owner,
            bone,
            coordinate,
            value,
        } => {
            let target = Target::skeletal(bone, Channel::Bone(channel));
            let t = catalog
                .get(&owner)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
            let c = definition(graph, &owner)?;
            if let Some(a) = t.applications.iter().find(|a| a.target == target) {
                let entry = c
                    .outputs
                    .iter()
                    .find(|e| e.id == a.output_id)
                    .and_then(|e| c.calls.iter().find(|p| p.id == e.call_id))
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &a.id))?;
                let curve = entry.function_id.clone();
                key(writes, graph, &curve, None, coordinate, value)?;
            } else {
                let [x] = c.inputs.as_slice() else {
                    return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", &owner));
                };
                let (axis, domain) = (x.id.clone(), x.domain);
                let curve = id();
                let track = id();
                let body = new_curve(domain, channel.unit(), coordinate, value);
                writes.record(&curve, &body.initial.id, coordinate, value)?;
                insert(graph, curve.clone(), FunctionDef::Curve(body))?;
                let c = definition_mut(graph, &owner)?;
                c.calls.push(curve_call(track.clone(), curve, axis));
                c.outputs.push(Export {
                    id: track.clone(),
                    call_id: track.clone(),
                    output_id: "value".into(),
                });
                targets_mut(graph, catalog, &owner)?.push(Application {
                    weight: None,
                    id: track.clone(),
                    output_id: track,
                    target,
                });
            }
        }
        MoveKey {
            definition,
            key: k,
            coordinate,
            value,
        } => key(writes, graph, &definition, Some(&k), coordinate, value)?,
        ExtractMeshes {
            definition: id,
            name,
            call,
            bindings,
        } => extract_meshes(graph, catalog, id, name, call, bindings)?,
        IndependentKey {
            instance,
            path,
            definition: expected,
            key: k,
            coordinate,
            value,
        } => {
            let source = fork(graph, catalog, &instance, &path, &expected, names)?;
            key(writes, graph, &source, Some(&k), coordinate, value)?;
        }
        RemoveCall { owner, call } => {
            let c = definition_mut(graph, &owner)?;
            let index = c
                .calls
                .iter()
                .position(|p| p.id == call)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
            let removed = c.calls.remove(index);
            for input in argument_sources(&removed) {
                writes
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
            if let Some(template) = catalog.get_mut(&owner) {
                template.output_names.retain(|id, _| !outputs.contains(id));
            }
            targets_mut(graph, catalog, &owner)?.retain(|app| {
                if outputs.contains(&app.output_id) {
                    writes.release_weight(app);
                    false
                } else {
                    true
                }
            });
        }
    }
    Ok(())
}

pub(super) fn argument_sources(call: &Call) -> impl Iterator<Item = &str> {
    call.arguments.values().filter_map(|arg| match arg {
        Argument::Output { call_id, .. } => Some(call_id.as_str()),
        _ => None,
    })
}

fn set_setup_channel(
    graph: &mut FunctionGraph,
    object: String,
    channel: Channel,
    source: Option<FunctionOutput>,
    missing: &'static str,
) -> Result<(), Status> {
    let target = Target::skeletal(object.clone(), channel);
    let (apps, exports) = character_links(graph)?;
    let previous = apps.iter().position(|a| a.target == target);
    let mut export = None;
    if let Some(index) = previous {
        let old = &apps[index];
        if !apps
            .iter()
            .any(|a| a.id != old.id && a.output_id == old.output_id)
        {
            let i = exports
                .iter()
                .position(|e| e.id == old.output_id)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &old.output_id))?;
            if source.is_none() {
                exports.remove(i);
            } else {
                export = Some(i);
            }
        }
    }
    match source {
        Some(FunctionOutput { call, output }) => {
            let key = if let Some(slot) = export {
                exports[slot].call_id = call;
                exports[slot].output_id = output;
                exports[slot].id.clone()
            } else {
                let key = id();
                exports.push(Export {
                    id: key.clone(),
                    call_id: call,
                    output_id: output,
                });
                key
            };
            if let Some(i) = previous {
                apps[i].output_id = key;
            } else {
                apps.push(Application {
                    id: id(),
                    output_id: key,
                    target,
                    weight: None,
                });
            }
        }
        None => {
            let i = previous.ok_or_else(|| Status::error(missing, &object))?;
            apps.remove(i);
        }
    }
    Ok(())
}
fn character_links(
    graph: &mut FunctionGraph,
) -> Result<(&mut Vec<Application>, &mut Vec<Export>), Status> {
    let actor = graph
        .instances
        .get_mut(CHARACTER_INSTANCE)
        .ok_or_else(|| Status::error("MISSING_INSTANCE", CHARACTER_INSTANCE))?;
    let Some(FunctionDef::Composite(root)) = graph.functions.get_mut(&actor.function_id) else {
        return Err(Status::error("MISSING_COMPOSITE", &actor.function_id));
    };
    Ok((&mut actor.applications, &mut root.outputs))
}

enum CharacterTarget {
    SceneScalar,
    Deform,
    Control,
    Bone,
    MeshAppearance,
    Discrete,
}

fn remove_character(
    graph: &mut FunctionGraph,
    writes: &mut BatchWrites,
    id: String,
    target: CharacterTarget,
) -> Result<(), Status> {
    let (apps, exports) = character_links(graph)?;
    let index = match target {
        CharacterTarget::SceneScalar => apps
            .iter()
            .position(|a| {
                a.id == id && matches!(&a.target,Target::Property{key,..} if key.is_scene_output())
            })
            .ok_or_else(|| Status::error("MISSING_APPLICATION", &id))?,
        CharacterTarget::Control => control_index(apps, &id)?,
        CharacterTarget::Deform => apps
            .iter()
            .position(|a| a.id == id && a.mesh_deform().is_some())
            .ok_or_else(|| Status::error("MISSING_DEFORM_GRID", &id))?,
        CharacterTarget::MeshAppearance => apps
            .iter()
            .position(|a| a.id == id && a.mesh_appearance().is_some())
            .ok_or_else(|| Status::error("MISSING_APPEARANCE_APPLICATION", &id))?,
        CharacterTarget::Bone => apps
            .iter()
            .position(|a| a.id == id && a.bone_channel().is_some())
            .ok_or_else(|| Status::error("MISSING_BONE_APPLICATION", &id))?,
        CharacterTarget::Discrete => apps
            .iter()
            .position(|a| {
                a.id == id
                    && matches!(
                        a.target,
                        Target::Property {
                            key: PropertyKey::Selection { .. },
                            contribution: Contribution::Selection
                        }
                    )
            })
            .ok_or_else(|| Status::error("MISSING_DISCRETE_APPLICATION", &id))?,
    };

    let app = apps.remove(index);
    writes.release_weight(&app);
    if !apps.iter().any(|a| a.output_id == app.output_id) {
        let slot = exports
            .iter()
            .position(|e| e.id == app.output_id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &app.output_id))?;
        writes.release_control_source(&exports.remove(slot).call_id);
    }
    Ok(())
}

fn control_index(apps: &[Application], id: &str) -> Result<usize, Status> {
    apps.iter()
        .position(|a| a.id == id && a.target.control_id().is_some())
        .ok_or_else(|| Status::error("MISSING_CONTROL_APPLICATION", id))
}

fn new_curve(domain: Domain, output: Unit, time: f32, value: f32) -> Curve {
    Curve {
        signature: Some(CurveSignature { domain, output }),
        input_id: "x".into(),
        output_id: "value".into(),
        initial: MotionKey {
            id: id(),
            time,
            value,
        },
        segments: Arc::default(),
    }
}
fn curve_call(id: String, function_id: String, axis: String) -> Call {
    Call {
        id,
        function_id,
        arguments: BTreeMap::from([("x".into(), axis.into())]),
        weights: None,
    }
}
/// Follow only the exported result. A switch holds until the next parameter key.
fn switch_source(graph: &FunctionGraph, source: &str) -> bool {
    let Some(root) = graph.instances.get(CHARACTER_INSTANCE) else {
        return false;
    };
    root.applications.iter().any(|app| {
        if !crate::function::constraint_input(app).is_some_and(|(_, ch)| ch.is_discrete())
            && !matches!(&app.target,Target::Property{key,..} if key.is_reflection())
        {
            return false;
        }
        let mut function = &root.function_id;
        let mut port = &app.output_id;
        for _ in 0..=crate::function::MAX_CALL_DEPTH {
            if function == source {
                return true;
            }
            let Some(FunctionDef::Composite(c)) = graph.functions.get(function) else {
                return false;
            };
            let Some(export) = c.outputs.iter().find(|e| e.id == *port) else {
                return false;
            };
            let Some(call) = c.calls.iter().find(|a| a.id == export.call_id) else {
                return false;
            };
            function = &call.function_id;
            port = &export.output_id;
        }
        false
    })
}
fn key(
    writes: &mut BatchWrites,
    graph: &mut FunctionGraph,
    source: &str,
    existing: Option<&str>,
    time: f32,
    value: f32,
) -> Result<(), Status> {
    if !time.is_finite() || !value.is_finite() {
        return Err(Status::error("INVALID_FUNCTION_COORDINATE", source));
    }
    if let Some(FunctionDef::Timeline(Timeline::Scalar {
        initial_key_id,
        curve,
    })) = graph.functions.get_mut(source)
    {
        let key = existing.ok_or_else(|| Status::error("FUNCTION_SOURCE_REQUIRED", source))?;
        let point = if initial_key_id == key {
            &mut curve.initial
        } else {
            &mut Arc::make_mut(&mut curve.segments)
                .iter_mut()
                .find(|s| s.key_id == key)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_KEY", key))?
                .end
        };
        writes.record(source, key, time, value)?;
        point.value = value;
        point.time = time;
        return Ok(());
    }
    let edge = if existing.is_none() && switch_source(graph, source) {
        MotionCurve::Stepped {}
    } else {
        MotionCurve::Linear {}
    };
    let Some(FunctionDef::Curve(curve)) = graph.functions.get_mut(source) else {
        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", source));
    };
    if curve.signature.is_none() && existing.is_none() {
        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", source));
    }
    if curve
        .signature
        .is_some_and(|sig| !sig.domain.contains(time))
    {
        return Err(Status::error("INVALID_FUNCTION_COORDINATE", source));
    }
    // Another view may still refer to the original position of a moved
    // key. Do not silently create a second key there if the move ran first.
    if existing.is_none()
        && writes
            .moved
            .get(source)
            .is_some_and(|old| old.contains(&time))
    {
        return Err(Status::error("CONFLICTING_FUNCTION_KEY", source));
    }
    let segments = Arc::make_mut(&mut curve.segments);
    let mut keys =
        std::iter::once(&mut curve.initial).chain(segments.iter_mut().map(|s| &mut s.end));
    if let Some(k) = keys.find(|k| existing.map_or(k.time == time, |id| k.id == id)) {
        writes.record(source, &k.id, time, value)?;
        if k.time != time {
            writes.moved.entry(source.into()).or_default().push(k.time);
        }
        k.time = time;
        k.value = value;
    } else if let Some(missing) = existing {
        return Err(Status::error("MISSING_FUNCTION_KEY", missing));
    } else {
        let mut k = MotionKey {
            id: id(),
            time,
            value,
        };
        writes.record(source, &k.id, time, value)?;
        let index = segments.partition_point(|s| s.end.time < time);
        if time < curve.initial.time {
            std::mem::swap(&mut k, &mut curve.initial);
            segments.insert(0, MotionSegment::new(k, edge));
        } else if index == segments.len() {
            segments.push(MotionSegment::new(k, edge));
        } else {
            let restricted = matches!(
                curve.signature.map(|s| s.domain),
                Some(Domain::Seconds {
                    restricted_beziers: true,
                    ..
                })
            );
            if matches!(segments[index].curve, MotionCurve::AutoSmooth {}) {
                crate::curve::editing::check_auto_insert(
                    curve.initial.point(),
                    segments,
                    index,
                    &k,
                    restricted,
                )?;
            }
            let start = index
                .checked_sub(1)
                .map_or(curve.initial.point(), |i| segments[i].end.point());
            let (mut left, mut right) =
                crate::curve::editing::split(start, &segments[index], k, restricted)?;
            // A numeric edit can explicitly request a different value than the
            // sampled split. Translate only the two handles owned by this key.
            if let (MotionCurve::Bezier { control2, .. }, MotionCurve::Bezier { control1, .. }) =
                (&mut left.curve, &mut right.curve)
            {
                let delta = f64::from(value) - f64::from(left.end.value);
                for handle in [control2, control1] {
                    handle.value = (f64::from(handle.value) + delta) as f32;
                }
                left.end.value = value;
            }
            segments.splice(index..=index, [left, right]);
        }
    }
    Ok(())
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
        use FunctionEdit::*;
        let (stages, ordinary): (Vec<_>, Vec<_>) = edits.into_iter().partition(|edit| {
            matches!(
                edit,
                BindExpression { .. }
                    | DisconnectExpression { .. }
                    | ExpressionCurve { .. }
                    | SharePhysics { .. }
                    | IndependentPhysics { .. }
            )
        });
        self.write(|this| {
            // edit_functions takes a preview before changing the library. Install
            // stage references afterwards so they only see the finished graph.
            control.check()?;
            let (columns, ordinary): (Vec<_>, Vec<_>) = ordinary.into_iter().partition(|e| {
                matches!(
                    e,
                    IsolateColumn { .. }
                        | RejoinColumn { .. }
                        | DisconnectColumn { .. }
                        | EditColumnLayout { .. }
                        | SetColumnScalar { .. }
                )
            });
            let (shared, ordinary): (Vec<_>, Vec<_>) = ordinary
                .into_iter()
                .partition(|e| matches!(e, SetSharedScalar { .. } | EditSharedLayout { .. }));
            if !shared.is_empty()
                && (!columns.is_empty() || !ordinary.is_empty() || !stages.is_empty())
            {
                return Err(Status::error(
                    "CONFLICTING_FUNCTION_EDIT",
                    "Review shared sources separately",
                ));
            }
            for edit in shared {
                this.edit_shared_table(edit, control)?;
            }
            this.edit_columns(columns, control)?;
            let (shapes, ordinary): (Vec<_>, Vec<_>) = ordinary
                .into_iter()
                .partition(|e| matches!(e, SetShapeScalar { .. }));
            this.edit_shape_fields(shapes, control)?;
            this.apply_ordinary_edits(ordinary, control)?;
            control.check()?;
            this.apply_stage_edits(stages)?;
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
            let mut writes = BatchWrites::default();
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
                            |e| matches!(e,InsertScalarSample{function:f,..} if *f==function),
                        ) {
                            samples.push(GridInsertion {
                                axis_id: axis,
                                sample,
                            });
                        }
                        edit_scalar(
                            control,
                            graph,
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
                        let (call, grid, _) = deform_mut(graph, &id)?;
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
                        apply(
                            control,
                            ApplicationUpdate::Whole,
                            &mut writes,
                            graph,
                            catalog,
                            edit,
                            &names,
                        )?;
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
                    apply(control, update, &mut writes, graph, catalog, edit, &names)?;
                }
            }
            control.check()?;
            writes.finish(graph)
        })
    }
}

/// Copy just the spine of the path. Each copy retains the call and key IDs
/// local to that definition. An unchanged sibling still refers to its original.
fn fork(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    instance: &str,
    path: &[String],
    expected: &str,
    names: &HashMap<String, String>,
) -> Result<String, Status> {
    if path.is_empty() || path.len() > MAX_CALL_DEPTH {
        return Err(Status::error("INVALID_FUNCTION_PATH", instance));
    }
    let mut owner = graph
        .instances
        .get(instance)
        .ok_or_else(|| Status::error("MISSING_INSTANCE", instance))?
        .function_id
        .clone();
    for step in path {
        let c = definition(graph, &owner)?;
        let source = c
            .calls
            .iter()
            .find(|c| c.id == *step)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", step))?
            .function_id
            .clone();
        let new_id = id();
        let body = graph
            .functions
            .get(&source)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_FUNCTION", &source))?;
        if matches!(body, FunctionDef::Composite(_)) {
            let name = catalog
                .get(&source)
                .map(|t| t.name.clone())
                .or_else(|| {
                    graph
                        .instances
                        .iter()
                        .find(|(_, i)| i.function_id == source)
                        .and_then(|(id, _)| names.get(id).cloned())
                })
                .or_else(|| {
                    definition(graph, &source)
                        .ok()?
                        .inputs
                        .first()
                        .map(|i| i.name.clone())
                })
                .unwrap_or_else(|| source.clone());
            let applications = targets_mut(graph, catalog, &source)?.clone();
            catalog.insert(
                new_id.clone(),
                FunctionTemplate {
                    name: format!("{name} · {}", &new_id[..6]),
                    output_names: catalog
                        .get(&source)
                        .map(|t| t.output_names.clone())
                        .unwrap_or_default(),
                    applications,
                },
            );
        } else if source != expected {
            return Err(Status::error("STALE_FUNCTION_SOURCE", step));
        }
        insert(graph, new_id.clone(), body)?;
        let c = definition_mut(graph, &owner)?;
        c.calls
            .iter_mut()
            .find(|c| c.id == *step)
            .unwrap()
            .function_id = new_id.clone();
        owner = new_id;
    }
    Ok(owner)
}

fn extract_meshes(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    source: String,
    name: String,
    call: String,
    bindings: Vec<String>,
) -> Result<(), Status> {
    let bindings: HashSet<_> = bindings.iter().collect();
    let outputs: HashSet<_> = graph.instances[CHARACTER_INSTANCE]
        .applications
        .iter()
        .filter(|a| bindings.contains(&a.id) && matches!(a.target, Target::MeshDomain { .. }))
        .map(|a| &a.output_id)
        .collect();
    let selected: HashSet<_> = definition(graph, CHARACTER_INSTANCE)?
        .outputs
        .iter()
        .filter(|e| outputs.contains(&e.id))
        .map(|e| e.call_id.clone())
        .collect();
    let root = definition(graph, CHARACTER_INSTANCE)?;
    let calls: Vec<_> = root
        .calls
        .iter()
        .filter(|c| {
            selected.contains(&c.id)
                && matches!(
                    graph.functions.get(&c.function_id),
                    Some(FunctionDef::Table(_))
                )
        })
        .cloned()
        .collect();
    if calls.is_empty() || calls.len() != bindings.len() {
        return Err(Status::error("INVALID_FUNCTION_SELECTION", source));
    }
    let dependencies: HashSet<_> = calls
        .iter()
        .flat_map(|c| c.arguments.values().filter_map(Argument::input))
        .collect();
    let inputs: Vec<_> = root
        .inputs
        .iter()
        .filter(|i| dependencies.contains(i.id.as_str()))
        .cloned()
        .collect();
    let arguments = inputs
        .iter()
        .map(|p| (p.id.clone(), p.id.clone().into()))
        .collect();
    let outputs = root
        .outputs
        .iter()
        .filter(|e| selected.contains(&e.call_id))
        .cloned()
        .collect();
    let exported: HashSet<_> = root
        .outputs
        .iter()
        .filter(|e| selected.contains(&e.call_id))
        .map(|e| &e.id)
        .collect();
    let applications = graph.instances[CHARACTER_INSTANCE]
        .applications
        .iter()
        .filter(|a| exported.contains(&a.output_id))
        .cloned()
        .collect();
    insert(
        graph,
        source.clone(),
        FunctionDef::Composite(Composite {
            inputs,
            calls,
            outputs,
        }),
    )?;
    catalog.insert(
        source.clone(),
        FunctionTemplate {
            name,
            applications,
            output_names: Default::default(),
        },
    );
    let root = definition_mut(graph, CHARACTER_INSTANCE)?;
    root.calls.retain(|a| !selected.contains(&a.id));
    root.calls.push(Call {
        id: call.clone(),
        function_id: source,
        arguments,
        weights: None,
    });
    for e in root
        .outputs
        .iter_mut()
        .filter(|e| selected.contains(&e.call_id))
    {
        e.call_id = call.clone();
        e.output_id = e.id.clone();
    }
    Ok(())
}
