//! Authoring at a composite boundary. A call has no playback state and
//! never implicitly acquires event cursors or a second constraint solver.
mod batch;
mod calls;
mod character;
mod columns;
mod extract;
#[cfg(test)]
mod insertion_tests;
mod keys;
mod shape;
mod shared;

use super::*;
use crate::document::{GridInsertion, MotionCurve, MotionKey, MotionSegment};
use crate::skeleton::{BoneChannel, Channel};
use crate::state::ConversionControl;
use calls::apply_preset;
use character::{apply_character, remove_character, set_setup_channel, CharacterTarget};
use columns::AxisChange;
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

// Property planning produces a complete application. Only the addressed
// field may replace an earlier write to the same application in this batch.
#[derive(Clone, Copy, PartialEq)]
enum ApplicationUpdate {
    Whole,
    Source,
    Weight,
}

pub(super) fn argument_sources(call: &Call) -> impl Iterator<Item = &str> {
    call.arguments.values().filter_map(|arg| match arg {
        Argument::Output { call_id, .. } => Some(call_id.as_str()),
        _ => None,
    })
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

fn curve_call(id: String, function_id: String, axis: String) -> Call {
    Call {
        id,
        function_id,
        arguments: BTreeMap::from([("x".into(), axis.into())]),
        weights: None,
    }
}

/// All graph operations in a batch share the same candidate and write set.
struct GraphEditor<'a> {
    graph: &'a mut FunctionGraph,
    catalog: &'a mut FunctionCatalog,
    writes: BatchWrites,
}

impl GraphEditor<'_> {
    fn apply(
        &mut self,
        control: &ConversionControl,
        update: ApplicationUpdate,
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
                unreachable!("batch and property edits must be resolved before graph writes")
            }
            Create {
                id,
                name,
                domain,
                unit,
            } => self.create(id, name, domain, unit)?,
            ExtractPure {
                owner,
                definition,
                name,
                call,
                calls,
                scope,
            } => extract::pure(
                self.graph,
                self.catalog,
                owner,
                definition,
                name,
                call,
                calls,
                scope,
            )?,
            CreateComposite { id, name, inputs } => {
                calls::create_composite(self.graph, self.catalog, id, name, inputs)?
            }
            EditInputs { owner, inputs } => self.edit_inputs(owner, inputs)?,
            AddScalarGrid {
                owner,
                id,
                function,
                grid,
                arguments,
            } => self.add_scalar_grid(owner, id, function, grid, arguments)?,
            SetScalarCell {
                function,
                output,
                samples,
                value,
            } => self.set_scalar_cell(function, output, samples, value)?,
            InsertScalarSample {
                function,
                axis,
                sample,
            } => edit_scalar(
                control,
                self.graph,
                function,
                crate::document::GridOperation::InsertSample {
                    axis_id: axis,
                    id: sample.id,
                    value: sample.value,
                },
            )?,
            ReorderScalarAxes { function, axis_ids } => edit_scalar(
                control,
                self.graph,
                function,
                crate::document::GridOperation::ReorderAxes { axis_ids },
            )?,
            MoveScalarSample {
                function,
                sample_id,
                value,
            } => edit_scalar(
                control,
                self.graph,
                function,
                crate::document::GridOperation::MoveSample { sample_id, value },
            )?,
            DeleteScalarSample {
                function,
                sample_id,
            } => edit_scalar(
                control,
                self.graph,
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
                insert(
                    self.graph,
                    function.clone(),
                    FunctionDef::ScalarOp(operation),
                )?;
                self.push_call(owner, id, function, arguments)?;
            }
            SetArguments {
                owner,
                call,
                arguments,
            } => self.set_arguments(owner, call, arguments)?,
            RenameOutput { owner, id, name } => self.rename_output(owner, id, name)?,
            ReplaceOutput {
                owner,
                id,
                call,
                output,
            } => self.replace_output(owner, id, call, output)?,
            RemoveOutput { owner, id } => self.remove_output(owner, id)?,
            AddCall {
                owner,
                id,
                function,
                arguments,
            } => {
                if !matches!(
                    self.graph.functions.get(&function),
                    Some(FunctionDef::ScalarOp(_) | FunctionDef::Table(_))
                ) {
                    definition(self.graph, &function)?;
                }
                self.push_call(owner, id, function, arguments)?;
            }
            ApplyPreset {
                owner,
                call,
                source_instance,
                presets,
            } => {
                apply_preset(
                    self.graph,
                    self.catalog,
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
            } => set_argument(self.graph, &owner, &call, &a.port, argument(a.value))?,
            ArgumentKey {
                owner,
                call,
                port,
                axis,
                curve,
                create,
                coordinate,
                value,
            } => self.argument_key(owner, call, port, axis, curve, create, coordinate, value)?,
            ScalarKey {
                owner,
                call,
                axis,
                unit,
                coordinate,
                value,
            } => self.scalar_key(owner, call, axis, unit, coordinate, value)?,
            ExportOutput {
                owner,
                id,
                call,
                output,
            } => self.export_output(owner, id, call, output)?,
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
                    self.graph,
                    &mut self.writes,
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
            } => self.set_step(update, app, property, axis, coordinate, value)?,
            RemoveStep { id, key } => self.remove_step(id, key)?,
            AddDeformGrid {
                id: app,
                mesh,
                axes,
            } => self.add_deform_grid(update, app, mesh, axes)?,
            EditDeformGrid { id, operation } => {
                let (call, grid, _) = deform_mut(self.graph, &id)?;
                crate::function::deform::edit(control, call, grid, operation)?;
            }
            SetDeformCell {
                id,
                samples,
                offsets,
            } => self.set_deform_cell(id, samples, offsets)?,
            RemoveDeformGrid { id } => {
                remove_character(self.graph, &mut self.writes, id, CharacterTarget::Deform)?
            }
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
                apply_character(
                    update,
                    self.graph,
                    &mut self.writes,
                    id,
                    call,
                    output,
                    target,
                    None,
                )?;
            }
            RemoveMeshAppearance { id } => remove_character(
                self.graph,
                &mut self.writes,
                id,
                CharacterTarget::MeshAppearance,
            )?,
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
                    self.graph,
                    &mut self.writes,
                    id,
                    call,
                    output,
                    target,
                    Some(argument(weight)),
                )?;
            }
            SetSceneScalar { key, source } => self.set_scene_scalar(update, key, source)?,
            SetSlotColor {
                slot,
                channel,
                source,
            } => set_setup_channel(
                self.graph,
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
                self.graph,
                constraint,
                Channel::Constraint(channel),
                source,
                "MISSING_CONSTRAINT_INPUT",
            )?,
            MoveControl { id, before } => self.move_control(id, before)?,
            RemoveControl { id } => {
                remove_character(self.graph, &mut self.writes, id, CharacterTarget::Control)?
            }
            RemoveBone { id } => {
                remove_character(self.graph, &mut self.writes, id, CharacterTarget::Bone)?
            }
            RemoveDiscrete { id } => {
                remove_character(self.graph, &mut self.writes, id, CharacterTarget::Discrete)?
            }
            BoneKey {
                channel,
                owner,
                bone,
                coordinate,
                value,
            } => self.bone_key(channel, owner, bone, coordinate, value)?,
            MoveKey {
                definition,
                key: k,
                coordinate,
                value,
            } => keys::key(
                &mut self.writes,
                self.graph,
                &definition,
                Some(&k),
                coordinate,
                value,
            )?,
            ExtractShapes {
                definition: id,
                name,
                call,
                bindings,
            } => extract::shapes(self.graph, self.catalog, id, name, call, bindings)?,
            IndependentKey {
                instance,
                path,
                definition: expected,
                key: k,
                coordinate,
                value,
            } => {
                let source =
                    keys::fork(self.graph, self.catalog, &instance, &path, &expected, names)?;
                keys::key(
                    &mut self.writes,
                    self.graph,
                    &source,
                    Some(&k),
                    coordinate,
                    value,
                )?;
            }
            RemoveCall { owner, call } => self.remove_call(owner, call)?,
        }
        Ok(())
    }
}
