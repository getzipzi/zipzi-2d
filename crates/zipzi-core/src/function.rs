//! Validate the source graph and bind its outputs to one frozen scene.
//! This layer has no clock, session, history or native-format policy.
use crate::document::{maximum_motion_curve_end_time, validate_parameter_range};
use crate::evaluation::function_grid::{validate_cells, validate_grid};
pub use crate::evaluation::function_grid::{GridPoint, MeshSample, PreparedMeshGrid};
use crate::model_validation::{motions, Model};
use crate::{Mesh, Status};
use std::collections::{BTreeMap, HashMap, HashSet};
pub use zipzi_contract::function::*;

/// A single source can have several uses, each with its own target and inputs.
pub enum BoundOutput<'a> {
    Curve {
        curve: &'a Curve,
        fps: f32,
        restricted_beziers: bool,
    },
    Mesh(PreparedMeshGrid<'a>),
    Part {
        grid: &'a OrdinaryGrid<crate::PartKeyform>,
        inputs: Vec<&'a Input>,
    },
    Offscreen(&'a MappedAppearance),
}

pub struct BoundApplication<'a> {
    pub source_id: &'a str,
    pub application: &'a Application,
    pub output: BoundOutput<'a>,
}

/// Only derived data is retained. Borrowing the graph prevents reusing a plan
/// after a definition, connection or layout has changed.
pub struct FunctionPlan<'a> {
    instances: BTreeMap<&'a str, Vec<BoundApplication<'a>>>,
}

struct Route<'a> {
    source_id: &'a str,
    inputs: Vec<&'a Input>,
}

type Routes<'a> = HashMap<(&'a str, &'a str), Route<'a>>;

struct CurveLimits {
    end: f32,
    restricted: bool,
}

fn check(status: Status) -> Result<(), Status> {
    if status.is_ok() {
        Ok(())
    } else {
        Err(status)
    }
}

fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> Result<(), Status> {
    let mut seen = HashSet::new();
    for id in ids {
        if id.is_empty() || !seen.insert(id) {
            return Err(Status::error("INVALID_FUNCTION_ID", id));
        }
    }
    Ok(())
}

fn validate_curve(id: &str, curve: &Curve, end: f32, restricted: bool) -> Result<(), Status> {
    if curve.input_id.is_empty() || curve.output_id.is_empty() {
        return Err(Status::error("INVALID_FUNCTION_PORT", id));
    }
    unique(
        std::iter::once(curve.initial.id.as_str())
            .chain(curve.segments.iter().map(|s| s.end.id.as_str())),
    )?;
    if !curve.initial.time.is_finite()
        || curve.initial.time < 0.
        || !curve.initial.value.is_finite()
    {
        return Err(Status::error("INVALID_MOTION_POINT", &curve.initial.id));
    }
    check(motions::validate_curve_segments(
        &curve.initial,
        &curve.segments,
        end,
        restricted,
        || id.to_owned(),
    ))
}

/// Process every definition, even without an instance. The dependency order
/// detects cycles without recursively expanding shared subgraphs.
fn routes(graph: &FunctionGraph) -> Result<Routes<'_>, Status> {
    let mut pending = HashMap::new();
    let mut callers: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut curves = BTreeMap::new();
    let mut ready = Vec::new();
    for (id, def) in &graph.functions {
        if id.is_empty() {
            return Err(Status::error("INVALID_FUNCTION_ID", id));
        }
        match def {
            FunctionDef::Composite(c) => {
                unique(c.inputs.iter().map(|p| p.id.as_str()))?;
                unique(c.calls.iter().map(|c| c.id.as_str()))?;
                unique(c.outputs.iter().map(|o| o.id.as_str()))?;
                for input in &c.inputs {
                    match input.domain {
                        Domain::Seconds { duration, fps, .. } => {
                            check(motions::validate_properties(
                                &input.id, duration, fps, None, None,
                            ))?;
                        }
                        Domain::Control(ControlDomain {
                            minimum,
                            maximum,
                            default_value,
                            decimal_places,
                            ..
                        }) => {
                            if validate_parameter_range(minimum, maximum, default_value).is_err()
                                || !(0..=9).contains(&decimal_places)
                            {
                                return Err(Status::error("INVALID_PARAMETER", &input.id));
                            }
                        }
                    }
                }
                for call in &c.calls {
                    if !graph.functions.contains_key(&call.function_id) {
                        return Err(Status::error("MISSING_FUNCTION", &call.function_id));
                    }
                    callers.entry(&call.function_id).or_default().push(id);
                }
                if !c.calls.is_empty() {
                    pending.insert(id.as_str(), c.calls.len());
                    continue;
                }
            }
            FunctionDef::Curve(curve) => {
                curves.insert(
                    id.as_str(),
                    (
                        curve,
                        CurveLimits {
                            end: f32::MAX,
                            restricted: false,
                        },
                    ),
                );
            }
            FunctionDef::MeshGrid(grid) => validate_grid(id, grid)?,
            FunctionDef::PartGrid(grid) => {
                if grid.output_id.is_empty() {
                    return Err(Status::error("INVALID_FUNCTION_PORT", id));
                }
                validate_cells(id, &grid.axes, &grid.keyforms, |form| {
                    (&form.keys, &form.samples)
                })?;
                for form in &grid.keyforms {
                    check(crate::document::validate_draw_order(form.draw_order, id))?;
                }
            }
            FunctionDef::MappedAppearance(mapping) => {
                if mapping.output_id.is_empty() {
                    return Err(Status::error("INVALID_FUNCTION_PORT", id));
                }
                check(Model::validate_mapped_appearance(
                    id,
                    &mapping.keyforms,
                    &mapping.part_keyform_indices,
                    None,
                ))?;
            }
        }
        ready.push(id.as_str());
    }
    let mut routes = Routes::new();
    while let Some(id) = ready.pop() {
        if let FunctionDef::Composite(c) = &graph.functions[id] {
            link(graph, id, c, &mut routes, &mut curves)?;
        }
        for &caller in callers.get(id).into_iter().flatten() {
            let count = pending.get_mut(caller).unwrap();
            *count -= 1;
            if *count == 0 {
                pending.remove(caller);
                ready.push(caller);
            }
        }
    }
    if let Some(id) = pending.keys().min() {
        return Err(Status::error("FUNCTION_CYCLE", *id));
    }
    // Check all keys once per source, including curves without a caller.
    for (id, (curve, limits)) in curves {
        validate_curve(id, curve, limits.end, limits.restricted)?;
    }
    Ok(routes)
}

fn link<'a>(
    graph: &'a FunctionGraph,
    id: &'a str,
    c: &'a Composite,
    routes: &mut Routes<'a>,
    curves: &mut BTreeMap<&str, (&Curve, CurveLimits)>,
) -> Result<(), Status> {
    let inputs: HashMap<_, _> = c.inputs.iter().map(|p| (p.id.as_str(), p)).collect();
    let calls: HashMap<_, _> = c
        .calls
        .iter()
        .map(|call| (call.id.as_str(), call))
        .collect();
    let argument = |call: &Call, formal: &str| {
        call.arguments
            .get(formal)
            .and_then(|actual| inputs.get(actual.as_str()))
            .copied()
            .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", formal))
    };
    for call in &c.calls {
        let arity = match &graph.functions[&call.function_id] {
            FunctionDef::Curve(curve) => {
                let input = argument(call, &curve.input_id)?;
                let Domain::Seconds {
                    duration,
                    fps,
                    restricted_beziers,
                } = input.domain
                else {
                    return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &input.id));
                };
                if curve.initial.time > duration {
                    return Err(Status::error("INVALID_MOTION_POINT", &curve.initial.id));
                }
                let (_, limits) = curves.get_mut(call.function_id.as_str()).unwrap();
                limits.end = limits.end.min(maximum_motion_curve_end_time(duration, fps));
                limits.restricted |= restricted_beziers;
                1
            }
            FunctionDef::MeshGrid(MeshGrid { axes, .. })
            | FunctionDef::PartGrid(OrdinaryGrid { axes, .. }) => {
                for axis in axes.iter().filter(|a| !a.unassigned) {
                    let input = argument(call, &axis.id)?;
                    let Domain::Control(ControlDomain {
                        minimum, maximum, ..
                    }) = input.domain
                    else {
                        return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &input.id));
                    };
                    if axis.samples[0].value < minimum
                        || axis.samples.last().unwrap().value > maximum
                    {
                        return Err(Status::error("INVALID_KEYS", &axis.id));
                    }
                }
                axes.iter().filter(|a| !a.unassigned).count()
            }
            FunctionDef::MappedAppearance(_) => 0,
            FunctionDef::Composite(child) => {
                for port in &child.inputs {
                    if argument(call, &port.id)?.domain != port.domain {
                        return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &port.id));
                    }
                }
                child.inputs.len()
            }
        };
        if call.arguments.len() != arity {
            return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", &call.id));
        }
    }
    for export in &c.outputs {
        let call = calls
            .get(export.call_id.as_str())
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &export.call_id))?;
        let target = call.function_id.as_str();
        let output = export.output_id.as_str();
        let missing = || Status::error("MISSING_FUNCTION_OUTPUT", output);
        let route = match &graph.functions[target] {
            FunctionDef::Curve(curve) if output == curve.output_id => Route {
                source_id: target,
                inputs: vec![argument(call, &curve.input_id)?],
            },
            FunctionDef::MappedAppearance(mapping) if output == mapping.output_id => Route {
                source_id: target,
                inputs: Vec::new(),
            },
            FunctionDef::MeshGrid(MeshGrid {
                axes, output_id, ..
            })
            | FunctionDef::PartGrid(OrdinaryGrid {
                axes, output_id, ..
            }) if output == output_id => Route {
                source_id: target,
                inputs: axes
                    .iter()
                    .filter(|a| !a.unassigned)
                    .map(|a| argument(call, &a.id))
                    .collect::<Result<_, _>>()?,
            },
            FunctionDef::Composite(_) => {
                let child = routes.get(&(target, output)).ok_or_else(missing)?;
                Route {
                    source_id: child.source_id,
                    inputs: child
                        .inputs
                        .iter()
                        .map(|p| argument(call, &p.id))
                        .collect::<Result<_, _>>()?,
                }
            }
            _ => return Err(missing()),
        };
        routes.insert((id, &export.id), route);
    }
    Ok(())
}

impl<'a> FunctionPlan<'a> {
    pub fn compile(
        graph: &'a FunctionGraph,
        character: &str,
        motions: &[String],
        meshes: &'a [Mesh],
    ) -> Result<Self, Status> {
        Self::compile_scene(graph, character, motions, meshes, &[], &[])
    }

    pub fn compile_scene(
        graph: &'a FunctionGraph,
        character: &str,
        motions: &[String],
        meshes: &'a [Mesh],
        parts: &[crate::Part],
        offscreens: &[crate::Offscreen],
    ) -> Result<Self, Status> {
        let routes = routes(graph)?;
        unique(parts.iter().map(|p| p.id.as_str()))?;
        unique(offscreens.iter().map(|o| o.id.as_str()))?;
        let part_ids: HashSet<_> = parts.iter().map(|p| p.id.as_str()).collect();
        let owners: HashMap<_, _> = offscreens
            .iter()
            .map(|o| (o.id.as_str(), o.part_id.as_str()))
            .collect();
        let mut part_counts = HashMap::new();
        let mut mappings = Vec::new();
        let actor = graph
            .instances
            .get(character)
            .ok_or_else(|| Status::error("MISSING_INSTANCE", character))?;
        unique(motions.iter().map(String::as_str))?;
        for id in motions {
            let instance = graph
                .instances
                .get(id)
                .ok_or_else(|| Status::error("MISSING_INSTANCE", id))?;
            if instance.drivers.len() != 1
                || !matches!(instance.drivers.values().next(), Some(Driver::Clock { .. }))
            {
                return Err(Status::error("INVALID_MOTION_INSTANCE", id));
            }
        }
        unique(meshes.iter().map(|m| m.id.as_str()))?;
        let scene: HashMap<_, _> = meshes
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.as_str(), (i, m)))
            .collect();
        let mut instances = BTreeMap::new();
        for (id, instance) in &graph.instances {
            let Some(FunctionDef::Composite(def)) = graph.functions.get(&instance.function_id)
            else {
                return Err(Status::error("MISSING_COMPOSITE", &instance.function_id));
            };
            if id.is_empty() || instance.drivers.len() != def.inputs.len() {
                return Err(Status::error("INVALID_FUNCTION_DRIVERS", id));
            }
            let mut runtime_ids = HashSet::new();
            let mut controls = HashMap::new();
            for input in &def.inputs {
                let driver = instance
                    .drivers
                    .get(&input.id)
                    .ok_or_else(|| Status::error("MISSING_DRIVER", &input.id))?;
                if let Some(parameter) = input.parameter(driver) {
                    check(Model::validate_parameter_record(&parameter))?;
                    if !runtime_ids.insert(parameter.runtime_id.clone()) {
                        return Err(Status::error("DUPLICATE_RUNTIME_ID", &parameter.runtime_id));
                    }
                    controls.insert(input.id.as_str(), parameter);
                } else if id == character
                    || !matches!(
                        (input.domain, driver),
                        (Domain::Seconds { .. }, Driver::Clock { .. })
                    )
                {
                    return Err(Status::error("INCOMPATIBLE_DRIVER", &input.id));
                }
            }
            unique(instance.applications.iter().map(|a| a.id.as_str()))?;
            let mut bound = Vec::new();
            for app in &instance.applications {
                let route = routes
                    .get(&(instance.function_id.as_str(), app.output_id.as_str()))
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &app.output_id))?;
                let output = match (&graph.functions[route.source_id], &app.target) {
                    (
                        FunctionDef::Curve(curve),
                        Target::Control {
                            instance_id,
                            input_id,
                        },
                    ) => {
                        if instance_id != character
                            || !matches!(actor.drivers.get(input_id), Some(Driver::Control { .. }))
                        {
                            return Err(Status::error("MISSING_CONTROL", input_id));
                        }
                        let Domain::Seconds {
                            fps,
                            restricted_beziers,
                            ..
                        } = route.inputs[0].domain
                        else {
                            unreachable!()
                        };
                        BoundOutput::Curve {
                            curve,
                            fps,
                            restricted_beziers,
                        }
                    }
                    (FunctionDef::PartGrid(grid), Target::Part { part_id }) if id == character => {
                        if !part_ids.contains(part_id.as_str()) {
                            return Err(Status::error("MISSING_PART", part_id));
                        }
                        if part_counts
                            .insert(part_id.as_str(), grid.keyforms.len().max(1))
                            .is_some()
                        {
                            return Err(Status::error("BINDING_CONFLICT", part_id));
                        }
                        let mut seen = HashSet::new();
                        for input in &route.inputs {
                            if controls[input.id.as_str()].kind != crate::ParameterKind::Normal
                                || !seen.insert(&input.id)
                            {
                                return Err(Status::error("INVALID_GRID_INPUT", &input.id));
                            }
                        }
                        BoundOutput::Part {
                            grid,
                            inputs: route.inputs.clone(),
                        }
                    }
                    (
                        FunctionDef::MappedAppearance(mapping),
                        Target::Offscreen {
                            offscreen_id,
                            part_id,
                        },
                    ) if id == character => {
                        if !part_ids.contains(part_id.as_str())
                            || owners.get(offscreen_id.as_str()).copied() != Some(part_id.as_str())
                        {
                            return Err(Status::error("INVALID_OFFSCREEN_OWNER", offscreen_id));
                        }
                        mappings.push((part_id.as_str(), offscreen_id, mapping));
                        BoundOutput::Offscreen(mapping)
                    }
                    (FunctionDef::MeshGrid(grid), Target::Mesh { mesh_id }) => {
                        let &(index, mesh) = scene
                            .get(mesh_id.as_str())
                            .ok_or_else(|| Status::error("MISSING_MESH", mesh_id))?;
                        if mesh.vertex_ids != grid.vertex_ids {
                            return Err(Status::error("INCOMPATIBLE_MESH_LAYOUT", mesh_id));
                        }
                        let inputs = route
                            .inputs
                            .iter()
                            .map(|p| controls[p.id.as_str()].clone())
                            .collect();
                        BoundOutput::Mesh(PreparedMeshGrid::bind(
                            route.source_id,
                            grid,
                            inputs,
                            mesh.draw_order.unwrap_or(index as f32),
                        )?)
                    }
                    _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id)),
                };
                bound.push(BoundApplication {
                    source_id: route.source_id,
                    application: app,
                    output,
                });
            }
            instances.insert(id.as_str(), bound);
        }
        let mut mapped = HashSet::new();
        for (part_id, id, mapping) in mappings {
            if !mapped.insert(part_id) {
                return Err(Status::error("DUPLICATE_OWNER", part_id));
            }
            check(Model::validate_mapped_appearance(
                id,
                &mapping.keyforms,
                &mapping.part_keyform_indices,
                Some(part_counts.get(part_id).copied().unwrap_or(1)),
            ))?;
        }
        Ok(Self { instances })
    }

    /// Instance application IDs are local to their owner, unlike source IDs.
    pub fn applications(&self, instance: &str) -> Result<&[BoundApplication<'a>], Status> {
        self.instances
            .get(instance)
            .map(Vec::as_slice)
            .ok_or_else(|| Status::error("MISSING_INSTANCE", instance))
    }
}
