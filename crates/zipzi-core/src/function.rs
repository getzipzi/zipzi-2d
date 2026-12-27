//! Validate the source graph and bind its outputs to one frozen scene.
//! This layer has no clock, session, history or native-format policy.
use crate::document::{maximum_motion_curve_end_time, validate_parameter_range, MotionSourceRange};
pub use crate::evaluation::function_grid::{GridPoint, MeshSample, PreparedMeshGrid};
use crate::model_validation::{bindings, motions, Model};
use crate::{Mesh, SceneSamples, Status};
pub(crate) use layout::validate_cells;
pub use layout::{GridDimension, GridLayout, GridRow};
use std::collections::{BTreeMap, HashMap, HashSet};
pub use zipzi_contract::function::*;
pub(crate) mod deform;
mod independent;
pub use independent::*;
mod layout;
mod mesh;
mod shape;
pub use mesh::*;
pub use shape::*;
mod program;
mod slider;
pub use slider::{bind_slider_calls, restore_slider_calls, slider_instance};

mod requirements;
use requirements::{session_error, Leaf};
mod table;
pub use table::*;
mod scalar;
mod schedule;
pub use program::*;
mod weights;
use schedule::Schedule;
pub use schedule::{MAX_CALL_DEPTH, MAX_EXPANDED_CALLS};
pub use weights::BoundWeights;

/// Pose solvers share one order with the motion-backed Slider.
pub(crate) fn is_solver_call(kind: &crate::skeleton::ConstraintKind) -> bool {
    use crate::skeleton::ConstraintKind;
    !matches!(
        kind,
        ConstraintKind::Slider { .. } | ConstraintKind::Function { .. }
    )
}

pub fn physics_instance(owner: &str) -> String {
    format!("physics/{owner}")
}

pub const CHARACTER_INSTANCE: &str = "character";

pub(crate) use zipzi_eval::function::check_constraint_value;
pub use zipzi_eval::function::constraint_input_unit;

pub fn constraint_input(app: &Application) -> Option<(&str, crate::skeleton::ConstraintChannel)> {
    match &app.target {
        Target::Property {
            key:
                PropertyKey::Constraint {
                    constraint,
                    channel,
                },
            contribution: Contribution::Absolute,
        } => Some((constraint, *channel)),
        _ => None,
    }
}

/// A single source can have several uses, each with its own target and inputs.
pub enum BoundOutput<'a> {
    /// Sample through the enclosing program. A source alone does not identify
    /// its coordinates when any edge on the route is computed.
    Computed,
    Timeline(&'a Timeline),
    Curve {
        curve: &'a Curve,
        fps: f32,
        restricted_beziers: bool,
    },
    Mesh(PreparedMeshGrid<'a>),
    Scene {
        samples: SceneSamples<'a>,
        inputs: Vec<&'a Input>,
    },
    Glue {
        grid: &'a OrdinaryGrid<crate::GlueKeyform>,
        inputs: Vec<&'a Input>,
    },
    Delta {
        grid: &'a DeltaGrid,
        weights: BoundWeights<'a>,
        /// Assigned inputs in table, then constraint order.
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

#[derive(Clone)]
struct Route<'a> {
    port: &'a str,
    computed: bool,
    weights: Option<BoundWeights<'a>>,
    source_id: &'a str,
    inputs: Vec<&'a Input>,
}

type Routes<'a> = HashMap<(&'a str, &'a str), Route<'a>>;

#[derive(Debug, Default)]
struct FunctionUses {
    callers: usize,
    locations: usize,
}

struct LinkedGraph<'a> {
    uses: HashMap<&'a str, FunctionUses>,
    controls: program::ControlPlan,
    routes: Routes<'a>,
    schedules: HashMap<String, Schedule>,
    units: HashMap<&'a str, Unit>,
}

struct CurveLimits {
    end: f32,
    restricted: bool,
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
    if !curve.initial.time.is_finite() || !curve.initial.value.is_finite() {
        return Err(Status::error("INVALID_MOTION_POINT", &curve.initial.id));
    }
    motions::validate_curve_segments(
        &curve.initial,
        &curve.segments,
        end,
        restricted,
        curve.signature.is_none(),
        || id.to_owned(),
    )
    .into_result()
}

fn validate_ordinary_grid<K: GridRow>(
    id: &str,
    grid: &OrdinaryGrid<K>,
    validate: impl Fn(&K) -> Status,
) -> Result<(), Status> {
    if grid.output_id.is_empty() {
        return Err(Status::error("INVALID_FUNCTION_PORT", id));
    }
    validate_cells(id, &grid.table)?;
    grid.table
        .rows
        .iter()
        .try_for_each(|form| validate(form).into_result())
}

/// Process every definition, even without an instance. The dependency order
/// detects cycles without recursively expanding shared subgraphs.
fn routes<'a>(
    graph: &'a FunctionGraph,
    ranges: &HashMap<&str, MotionSourceRange>,
) -> Result<LinkedGraph<'a>, Status> {
    let mut order = Vec::new();
    let mut schedules = HashMap::new();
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
                    schedule::validate_domain(&input.id, input.domain)?;
                }
                for call in &c.calls {
                    if !graph.functions.contains_key(&call.function_id) {
                        return Err(Status::error(
                            "MISSING_FUNCTION",
                            format!("{id}/{} → {}", call.id, call.function_id),
                        ));
                    }
                    callers.entry(&call.function_id).or_default().push(id);
                }
                if !c.calls.is_empty() {
                    pending.insert(id.as_str(), c.calls.len());
                    continue;
                }
            }
            FunctionDef::PoseGroup(group) => {
                unique(group.entries.iter().map(|e| e.id.as_str()))?;
            }
            FunctionDef::PhysicsRig(rig) => {
                unique(rig.inputs.iter().map(|p| p.id.as_str()))?;
                unique(rig.nodes.iter().map(|p| p.id.as_str()))?;
            }
            FunctionDef::RigSolver(def) => {
                if matches!(def.solver, crate::skeleton::ConstraintKind::Slider { .. }) {
                    return Err(Status::error("INVALID_RIG_SOLVER", id));
                }
            }
            FunctionDef::AutoEyeBlink(timing) => {
                if !timing.valid() {
                    return Err(Status::error("INVALID_BLINK_TIMING", id));
                }
            }
            FunctionDef::Mapping(ScalarMapping::Periodic { preset }) if !preset.valid() => {
                return Err(Status::error("INVALID_BREATH_PRESET", id))
            }
            FunctionDef::Mapping(_) => {}
            FunctionDef::Table(grid) => validate_table(id, grid)?,
            FunctionDef::ScalarOp(op) => scalar::validate(id, *op)?,
            FunctionDef::Constant(c) => {
                if !c.value.is_finite() {
                    return Err(Status::error("NON_FINITE", id));
                }
            }
            FunctionDef::Curve(curve) => {
                curves.insert(id.as_str(), (curve, schedule::curve_limits(id, curve)?));
            }
            FunctionDef::Timeline(body) => validate_timeline(body)?,
            FunctionDef::Steps(track) => {
                unique(track.keys.iter().map(|k| k.id.as_str()))?;
                if track.keys.is_empty()
                    || track.keys.len() > 100_000
                    || track.keys.iter().any(|k| !k.coordinate.is_finite())
                    || track
                        .keys
                        .windows(2)
                        .any(|p| p[0].coordinate >= p[1].coordinate)
                {
                    return Err(Status::error("INVALID_KEYS", id));
                }
            }
            FunctionDef::SampleWeights(t) => {
                weights::validate_domain(
                    id,
                    &t.input_id,
                    &t.output_id,
                    t.samples.iter().map(|s| (s.id.as_str(), s.value)),
                )?;
                if !((t.samples.is_empty() && t.base_sample_id.is_empty())
                    || t.samples.iter().any(|s| s.id == t.base_sample_id))
                {
                    return Err(Status::error("INVALID_BASE_KEY", id));
                }
            }
            FunctionDef::WeightConstraint(t) => {
                weights::validate_domain(
                    id,
                    &t.input_id,
                    &t.output_id,
                    t.samples.iter().map(|s| (s.id.as_str(), s.value)),
                )?;
                if t.samples
                    .iter()
                    .any(|s| !s.weight.is_finite() || s.weight < 0.)
                {
                    return Err(Status::error("INVALID_WEIGHT", id));
                }
            }
            FunctionDef::Delta(grid) => weights::validate_delta(id, grid)?,
            FunctionDef::GlueGrid(grid) => validate_ordinary_grid(id, grid, |f| {
                if f.intensity.is_finite() {
                    Status::ok()
                } else {
                    Status::error("INVALID_GLUE", id)
                }
            })?,
            FunctionDef::PartGrid(grid) => validate_ordinary_grid(id, grid, |f| {
                crate::document::validate_draw_order(f.draw_order, id)
            })?,
            FunctionDef::MappedAppearance(mapping) => {
                if mapping.output_id.is_empty() {
                    return Err(Status::error("INVALID_FUNCTION_PORT", id));
                }
                Model::validate_mapped_appearance(
                    id,
                    &mapping.keyforms,
                    &mapping.part_keyform_indices,
                    None,
                )
                .into_result()?;
            }
        }
        ready.push(id.as_str());
    }
    while let Some(id) = ready.pop() {
        if let FunctionDef::Composite(c) = &graph.functions[id] {
            let schedule = Schedule::build(id, c, &schedules)?;
            order.push((id, c));
            schedules.insert(id.to_owned(), schedule);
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
        return Err(schedule::cycle(graph, &pending, id));
    }
    // Each instance starts a path. Walk callers before callees to count every
    // occurrence without expanding shared subgraphs. Unused library definitions
    // have direct callers but no playback interval or import metadata.
    let mut uses = HashMap::<&str, FunctionUses>::new();
    for root in graph.instances.values() {
        uses.entry(&root.function_id).or_default().locations += 1;
    }
    for &(id, body) in order.iter().rev() {
        let paths = uses.get(id).map_or(0, |u| u.locations);
        for call in &body.calls {
            let usage = uses.entry(&call.function_id).or_default();
            usage.callers += 1;
            usage.locations = usage.locations.saturating_add(paths);
        }
    }
    // Resolve forwarded timeline units after bounding the graph, before
    // checking any sibling that consumes a scalar output.
    let units = schedule::timeline_units(graph, &schedules)?;
    let mut routes = Routes::new();
    for (id, c) in order {
        link(
            graph,
            id,
            c,
            &units,
            &mut routes,
            &mut curves,
            ranges.get(id).copied(),
            uses.get(id).is_some_and(|u| u.locations != 0),
        )
        .map_err(|e| Status::error(&e.code, format!("{id}/{}", e.message)))?;
        let needs = requirements::Requirements::build(graph, &schedules, id, c)?;
        schedules.get_mut(id).unwrap().needs = needs;
    }
    // Check all keys once per source, including curves without a caller.
    for (id, (curve, limits)) in curves {
        validate_curve(id, curve, limits.end, limits.restricted)?;
    }
    Ok(LinkedGraph {
        uses,
        controls: program::ControlPlan::compile(graph, &schedules, &routes, &units)?,
        routes,
        schedules,
        units,
    })
}

fn link<'a>(
    graph: &'a FunctionGraph,
    id: &'a str,
    c: &'a Composite,
    units: &HashMap<&str, Unit>,
    routes: &mut Routes<'a>,
    curves: &mut BTreeMap<&str, (&Curve, CurveLimits)>,
    range: Option<MotionSourceRange>,
    active: bool,
) -> Result<(), Status> {
    let inputs: HashMap<_, _> = c.inputs.iter().map(|p| (p.id.as_str(), p)).collect();
    let calls: HashMap<_, _> = c
        .calls
        .iter()
        .map(|call| (call.id.as_str(), call))
        .collect();
    let direct = |call: &Call, formal: &str| {
        call.arguments
            .get(formal)
            .and_then(Argument::input)
            .and_then(|id| inputs.get(id))
            .copied()
    };
    let check_argument =
        |call: &Call, formal: &str, unit: Unit, domain: Option<Domain>| -> Result<(), Status> {
            let path = || format!("{}/{}", call.id, formal);
            let missing = || Status::error("MISSING_FUNCTION_INPUT", path());
            let actual = match call.arguments.get(formal).ok_or_else(missing)? {
                Argument::Input(id) => inputs.get(id.as_str()).ok_or_else(missing)?.domain.unit(),
                Argument::Constant { unit, value } => {
                    if !value.is_finite()
                        || domain.is_some_and(|d| !d.contains(*value))
                        || (*unit == Unit::Seconds && *value < 0.)
                    {
                        return Err(Status::error("INVALID_FUNCTION_CONSTANT", path()));
                    }
                    *unit
                }
                Argument::Output { call_id, output_id } => {
                    let producer = calls[call_id.as_str()];
                    schedule::output_unit(graph, routes, units, &producer.function_id, output_id)
                        .map_err(|e| {
                            Status::error(&e.code, format!("{} ← {call_id}/{output_id}", path()))
                        })?
                }
            };
            if unit != actual {
                return Err(Status::error(
                    "INCOMPATIBLE_FUNCTION_INPUT",
                    format!("{} ({actual:?} → {unit:?})", path()),
                ));
            }
            Ok(())
        };
    let mut deltas = HashMap::new();
    for call in &c.calls {
        let def = &graph.functions[&call.function_id];
        if call.weights.is_some() && !matches!(def, FunctionDef::Delta(_)) {
            return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", &call.id));
        }
        let validate_axes = |axes: &[GridAxis]| -> Result<usize, Status> {
            for axis in GridLayout::new(axes).active() {
                check_argument(call, &axis.id, Unit::Control, None)?;
                let Some(input) = direct(call, &axis.id) else {
                    if let Some(Argument::Constant { value, .. }) = call.arguments.get(&axis.id) {
                        if *value < axis.samples[0].value
                            || *value > axis.samples.last().unwrap().value
                        {
                            return Err(Status::error(
                                "INVALID_FUNCTION_CONSTANT",
                                format!("{}/{}", call.id, axis.id),
                            ));
                        }
                    }
                    continue;
                };
                if matches!(def, FunctionDef::Table(_)) && !input.domain.is_axis() {
                    continue;
                }
                let Domain::Control(ControlDomain {
                    minimum, maximum, ..
                }) = input.domain
                else {
                    return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &input.id));
                };
                if axis.samples[0].value < minimum || axis.samples.last().unwrap().value > maximum {
                    return Err(Status::error("INVALID_KEYS", &axis.id));
                }
            }
            Ok(GridLayout::new(axes).active().count())
        };
        let arity = match def {
            FunctionDef::ScalarOp(op) => {
                for (port, unit) in op.ports() {
                    check_argument(call, port, unit, None)?;
                }
                scalar::validate_call(call, *op)?;
                op.ports().len()
            }
            FunctionDef::Mapping(m) => {
                for port in m.inputs() {
                    check_argument(
                        call,
                        port,
                        if matches!(m, ScalarMapping::Breath | ScalarMapping::Periodic { .. }) {
                            Unit::Seconds
                        } else {
                            Unit::Control
                        },
                        None,
                    )?;
                }
                m.inputs().len()
            }
            FunctionDef::PoseGroup(group) => {
                for port in &group.entries {
                    check_argument(call, &port.id, Unit::Control, None)?;
                }
                group.entries.len()
            }
            FunctionDef::PhysicsRig(rig) => {
                for input in &rig.inputs {
                    check_argument(call, &input.id, Unit::Control, None)?;
                }
                rig.inputs.len()
            }
            FunctionDef::SampleWeights(t) => weights::argument(
                call,
                &t.input_id,
                t.samples.iter().map(|s| s.value),
                &inputs,
            )?,
            FunctionDef::WeightConstraint(t) => weights::argument(
                call,
                &t.input_id,
                t.samples.iter().map(|s| s.value),
                &inputs,
            )?,
            FunctionDef::Delta(grid) => {
                deltas.insert(
                    call.id.as_str(),
                    weights::link(graph, &calls, &inputs, call, grid)?,
                );
                0
            }
            FunctionDef::Timeline(body) => {
                check_argument(call, Timeline::INPUT, Unit::Seconds, None)?;
                if let Timeline::Events(events) = body {
                    let Some(Input {
                        domain: Domain::Seconds { duration, .. },
                        ..
                    }) = direct(call, Timeline::INPUT)
                    else {
                        return Err(Status::error("INVALID_EVENT_DRIVER", &call.id));
                    };
                    if events
                        .iter()
                        .any(|e| e.fires_in_motion_preview() && e.time > *duration)
                    {
                        return Err(Status::error("INVALID_MOTION_EVENT_TIME", &call.id));
                    }
                }
                1
            }
            FunctionDef::Curve(curve) => {
                let domain = curve.signature.map(|s| s.domain);
                check_argument(
                    call,
                    &curve.input_id,
                    domain.map_or(Unit::Seconds, Domain::unit),
                    domain,
                )?;
                if curve.signature.is_none() && active {
                    let timing = direct(call, &curve.input_id)
                        .or_else(|| c.inputs.iter().find(|p| p.domain.unit() == Unit::Seconds));
                    if let Some(Domain::Seconds {
                        duration,
                        fps,
                        restricted_beziers,
                    }) = timing.map(|p| p.domain)
                    {
                        let start = range.map_or(0., |r| r.start);
                        let end = range.map_or(duration, |r| duration.max(r.end));
                        if curve.initial.time < start || curve.initial.time > end {
                            return Err(Status::error("INVALID_MOTION_POINT", &curve.initial.id));
                        }
                        let (_, limits) = curves.get_mut(call.function_id.as_str()).unwrap();
                        limits.end = limits.end.min(maximum_motion_curve_end_time(end, fps));
                        limits.restricted |= restricted_beziers;
                    } else if curve.segments.iter().any(|s| {
                        !matches!(
                            s.frame_step,
                            zipzi_contract::motion_curve::MotionFrameStep::Off {}
                        )
                    }) {
                        return Err(Status::error("MISSING_CURVE_DOMAIN", &call.id));
                    }
                }
                1
            }
            FunctionDef::Steps(track) => {
                let input = direct(call, StepTrack::INPUT)
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &call.id))?;
                if id != CHARACTER_INSTANCE
                    || !matches!(input.domain, Domain::Control(_))
                    || track
                        .keys
                        .iter()
                        .any(|k| !input.domain.contains(k.coordinate))
                {
                    return Err(Status::error("INVALID_FUNCTION_COORDINATE", &call.id));
                }
                1
            }
            FunctionDef::Table(table) => validate_axes(&table.axes)?,
            FunctionDef::GlueGrid(OrdinaryGrid {
                table: Grid { axes, .. },
                ..
            })
            | FunctionDef::PartGrid(OrdinaryGrid {
                table: Grid { axes, .. },
                ..
            }) => validate_axes(axes)?,
            FunctionDef::RigSolver(_)
            | FunctionDef::AutoEyeBlink(_)
            | FunctionDef::Constant(_)
            | FunctionDef::MappedAppearance(_) => 0,
            FunctionDef::Composite(child) => {
                for port in &child.inputs {
                    check_argument(call, &port.id, port.domain.unit(), Some(port.domain))?;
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
        let computed = call.arguments.values().any(|a| a.input().is_none());
        let route = match &graph.functions[target] {
            FunctionDef::RigSolver(_) if output == "pose" => Route {
                computed: true,
                weights: None,
                source_id: target,
                port: output,
                inputs: Default::default(),
            },
            FunctionDef::AutoEyeBlink(_) if output == Constant::OUTPUT => Route {
                computed: true,
                weights: None,
                source_id: target,
                port: output,
                inputs: Default::default(),
            },
            FunctionDef::PoseGroup(group) if group.entries.iter().any(|e| e.id == output) => {
                Route {
                    computed: true,
                    weights: None,
                    source_id: target,
                    port: output,
                    inputs: group
                        .entries
                        .iter()
                        .filter_map(|p| direct(call, &p.id))
                        .collect(),
                }
            }
            FunctionDef::PhysicsRig(rig) if rig.nodes.iter().any(|n| n.id == output) => Route {
                computed: true,
                weights: None,
                source_id: target,
                port: output,
                inputs: rig
                    .inputs
                    .iter()
                    .filter_map(|p| direct(call, &p.id))
                    .collect(),
            },
            FunctionDef::Table(table)
                if table.outputs.contains_key(output)
                    || (output == SampleTable::DOMAIN && table.sampling == Sampling::Ordinary) =>
            {
                Route {
                    computed,
                    weights: None,
                    source_id: target,
                    port: output,
                    inputs: GridLayout::new(&table.axes)
                        .active()
                        .filter_map(|a| direct(call, &a.id))
                        .collect(),
                }
            }
            FunctionDef::ScalarOp(op) if output == ScalarOp::OUTPUT => Route {
                computed: true,
                weights: None,
                source_id: target,
                port: output,
                inputs: op.ports().filter_map(|(p, _)| direct(call, p)).collect(),
            },
            FunctionDef::Mapping(m) if output == Constant::OUTPUT => Route {
                computed: true,
                weights: None,
                source_id: target,
                port: output,
                inputs: m.inputs().iter().filter_map(|p| direct(call, p)).collect(),
            },
            FunctionDef::Constant(_) if output == Constant::OUTPUT => Route {
                computed: true,
                weights: None,
                source_id: target,
                port: output,
                inputs: Vec::new(),
            },
            FunctionDef::Delta(grid) if output == grid.output_id => {
                deltas[call.id.as_str()].clone()
            }
            FunctionDef::Timeline(_) if output == Timeline::OUTPUT => Route {
                computed,
                weights: None,
                source_id: target,
                port: output,
                inputs: direct(call, Timeline::INPUT).into_iter().collect(),
            },
            FunctionDef::Steps(_) if output == StepTrack::OUTPUT => Route {
                computed,
                weights: None,
                source_id: target,
                port: output,
                inputs: direct(call, StepTrack::INPUT).into_iter().collect(),
            },
            FunctionDef::Curve(curve) if output == curve.output_id => Route {
                computed,
                weights: None,
                source_id: target,
                port: output,
                inputs: direct(call, &curve.input_id).into_iter().collect(),
            },
            FunctionDef::MappedAppearance(mapping) if output == mapping.output_id => Route {
                computed,
                weights: None,
                source_id: target,
                port: output,
                inputs: Vec::new(),
            },
            FunctionDef::GlueGrid(OrdinaryGrid {
                table: Grid { axes, .. },
                output_id,
                ..
            })
            | FunctionDef::PartGrid(OrdinaryGrid {
                table: Grid { axes, .. },
                output_id,
                ..
            }) if output == output_id => Route {
                computed,
                weights: None,
                source_id: target,
                port: output,
                inputs: GridLayout::new(axes)
                    .active()
                    .filter_map(|a| direct(call, &a.id))
                    .collect(),
            },
            FunctionDef::Composite(_) => {
                let child = routes.get(&(target, output)).ok_or_else(missing)?;
                if child.weights.is_some() && computed {
                    return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &call.id));
                }
                Route {
                    computed: child.computed || computed,
                    weights: child.weights.clone(),
                    source_id: child.source_id,
                    port: child.port,
                    inputs: child
                        .inputs
                        .iter()
                        .filter_map(|p| direct(call, &p.id))
                        .collect(),
                }
            }
            _ => return Err(missing()),
        };
        routes.insert((id, &export.id), route);
    }
    Ok(())
}

/// Scene objects used to check application ownership and output layouts.
#[derive(Clone, Copy, Default)]
pub struct SceneTargets<'a> {
    pub meshes: &'a [Mesh],
    pub parts: &'a [crate::Part],
    pub glues: &'a [crate::Glue],
    pub offscreens: &'a [crate::Offscreen],
    pub transforms: &'a [crate::Transform],
    pub rig: Option<&'a crate::skeleton::Skeleton>,
}

impl<'a> FunctionPlan<'a> {
    pub fn compile(
        graph: &'a FunctionGraph,
        character: &str,
        motions: &[String],
        meshes: &'a [Mesh],
    ) -> Result<Self, Status> {
        Self::compile_scene(
            graph,
            character,
            motions,
            SceneTargets {
                meshes,
                ..Default::default()
            },
        )
    }

    pub fn compile_scene(
        graph: &'a FunctionGraph,
        character: &str,
        motions: &[String],
        targets: SceneTargets<'a>,
    ) -> Result<Self, Status> {
        Self::compile_with_ranges(graph, character, motions, targets, &HashMap::new())
    }

    /// Imported sources may retain keys outside the playback interval. The
    /// constraint belongs to each caller, including every use of a shared curve.
    pub(crate) fn compile_with_ranges(
        graph: &'a FunctionGraph,
        character: &str,
        motions: &[String],
        targets: SceneTargets<'a>,
        ranges: &HashMap<&str, MotionSourceRange>,
    ) -> Result<Self, Status> {
        let SceneTargets {
            meshes,
            parts,
            glues,
            offscreens,
            transforms,
            rig,
        } = targets;
        let LinkedGraph {
            routes,
            schedules,
            units,
            ..
        } = routes(graph, ranges)?;
        unique(transforms.iter().map(|t| t.id.as_str()))?;
        let transforms: HashMap<_, _> = transforms.iter().map(|t| (t.id.as_str(), t)).collect();
        let mut scene_uses = HashSet::new();
        unique(glues.iter().map(|g| g.id.as_str()))?;
        let glues: HashSet<_> = glues.iter().map(|g| g.id.as_str()).collect();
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
        let mut timelines = Vec::new();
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
                    Model::validate_parameter_record(&parameter).into_result()?;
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
            let mut mesh_channels = HashSet::new();
            let mut deform_targets = HashSet::new();
            let mut domains = HashSet::new();
            let groups = if id == character {
                property_groups(graph, instance)?
            } else {
                HashMap::new()
            };
            let mut absolutes = HashSet::new();
            for app in &instance.applications {
                if let Some((mesh, channel)) = app.mesh_appearance() {
                    if !scene.contains_key(mesh) {
                        return Err(Status::error("MISSING_MESH", mesh));
                    }
                    if !mesh_channels.insert((mesh, channel)) {
                        return Err(Status::error("BINDING_CONFLICT", mesh));
                    }
                }
            }
            let mut bound = Vec::new();
            let nested: HashSet<_> = def
                .calls
                .iter()
                .filter(|c| {
                    matches!(
                        graph.functions.get(&c.function_id),
                        Some(FunctionDef::Composite(_))
                    )
                })
                .map(|c| &c.id)
                .collect();
            let nested_outputs: HashSet<_> = def
                .outputs
                .iter()
                .filter(|e| nested.contains(&e.call_id))
                .map(|e| &e.id)
                .collect();
            let mut constraint_inputs = HashSet::new();
            let mut color_inputs = HashSet::new();
            let mut channels = None;
            let mut events = false;
            for app in &instance.applications {
                let route = routes
                    .get(&(instance.function_id.as_str(), app.output_id.as_str()))
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &app.output_id))?;
                let schedule = &schedules[&instance.function_id];
                if schedule.requires_session(&app.output_id) {
                    let (call, e) = schedule.export(def, &app.output_id)?;
                    return Err(session_error(
                        graph,
                        &schedules,
                        &instance.function_id,
                        &e.id,
                        call,
                        &e.output_id,
                    ));
                }
                let mut bind_inputs = |target: &'a str| {
                    if !scene_uses.insert(target) {
                        return Err(Status::error("BINDING_CONFLICT", target));
                    }
                    let mut seen = HashSet::new();
                    for input in &route.inputs {
                        if controls
                            .get(input.id.as_str())
                            .is_none_or(|p| p.kind != crate::ParameterKind::Normal)
                            || !seen.insert(&input.id)
                        {
                            return Err(Status::error("INVALID_GRID_INPUT", &input.id));
                        }
                    }
                    Ok(route.inputs.clone())
                };
                let leaf = &graph.functions[route.source_id];
                if let Some(expected) = schedule::application_unit(app)
                    .filter(|_| id != CHARACTER_INSTANCE || constraint_input(app).is_none())
                {
                    if let FunctionDef::Curve(Curve {
                        signature: Some(signature),
                        ..
                    }) = leaf
                    {
                        if signature.output != expected {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                    }
                }
                if let Target::Property { key, .. } = &app.target {
                    if key.is_reflection()
                        && !match leaf {
                            FunctionDef::Table(t)
                                if matches!(
                                    t.outputs.get(route.port),
                                    Some(Column::Reflection { .. })
                                ) =>
                            {
                                true
                            }
                            FunctionDef::Curve(c) => {
                                motions::reflection_curve(c.initial.value, &c.segments)
                            }
                            FunctionDef::ScalarOp(ScalarOp::Constant { value, .. }) => {
                                matches!(*value, 0. | 1.)
                            }
                            _ => false,
                        }
                    {
                        return Err(Status::error("INVALID_REFLECTION_KEYS", &app.id));
                    }
                }
                let output = match (leaf, &app.target) {
                    (FunctionDef::Table(table), Target::ShapeDomain { target, enable })
                        if id == character
                            && route.port == SampleTable::DOMAIN
                            && table.sampling == Sampling::Ordinary =>
                    {
                        if *enable && !domains.insert(target.as_str()) {
                            return Err(Status::error("BINDING_CONFLICT", target.as_str()));
                        }
                        let size = match target {
                            crate::SpaceParentId::Warp(id) => {
                                let w = &transforms
                                    .get(id.as_str())
                                    .ok_or_else(|| Status::error("INVALID_BINDING_TARGET", id))?
                                    .warp;
                                Some((w.rows, w.columns))
                            }
                            crate::SpaceParentId::Bone(id) => {
                                if rig.and_then(|r| r.bone(id)).is_none() {
                                    return Err(Status::error("INVALID_BINDING_TARGET", id));
                                }
                                None
                            }
                        };
                        let group = groups
                            .get(&app.id)
                            .ok_or_else(|| Status::error("MISSING_BINDING", &app.id))?;
                        let samples = ShapeSamples {
                            target: target.clone(),
                            domain: *enable,
                            ports: group.ports.0.clone(),
                            outputs: table.outputs.clone(),
                        };
                        validate_shape_samples(&app.id, &samples, size)?;
                        if let Some(rows) = samples.lattices() {
                            for row in rows {
                                bindings::validate_warp_shape(
                                    &app.id,
                                    transforms[target.as_str()],
                                    row,
                                )
                                .into_result()?;
                            }
                        }
                        bind_inputs(&app.id)?;
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::Table(table),
                        Target::Property {
                            key,
                            contribution: Contribution::Absolute,
                        },
                    ) if id == character
                        && table.sampling == Sampling::Ordinary
                        && key.shape_field().is_some() =>
                    {
                        if !absolutes.insert(key) {
                            return Err(Status::error("BINDING_CONFLICT", &app.id));
                        }
                        let size = match key {
                            PropertyKey::Bone { bone, .. }
                                if rig.and_then(|r| r.bone(bone)).is_some() =>
                            {
                                None
                            }
                            PropertyKey::WarpPoints { deformer }
                            | PropertyKey::WarpAppearance { deformer, .. } => {
                                let w = &transforms
                                    .get(deformer.as_str())
                                    .ok_or_else(|| {
                                        Status::error("INVALID_BINDING_TARGET", deformer)
                                    })?
                                    .warp;
                                Some((w.rows, w.columns))
                            }
                            _ => return Err(Status::error("INVALID_BINDING_TARGET", &app.id)),
                        };
                        validate_shape_column(key, &table.outputs[route.port], size)?;
                        BoundOutput::Computed
                    }
                    (_, Target::Property { key, contribution })
                        if id == CHARACTER_INSTANCE && key.is_scene_output() =>
                    {
                        if Some(*contribution) != key.motion_contribution() {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                        if let Some(code) = motions::channel_error(
                            &crate::document::MotionTrackTarget::Property { key: key.clone() },
                            |_| false,
                            |id| part_ids.contains(id),
                            |_| false,
                            |id| transforms.get(id).is_some(),
                            |id| glues.contains(id),
                        ) {
                            return Err(Status::error(code, &app.id));
                        }
                        if !absolutes.insert(key) {
                            return Err(Status::error("BINDING_CONFLICT", &app.id));
                        }
                        if !matches!(
                            leaf,
                            FunctionDef::Curve(Curve {
                                signature: Some(_),
                                ..
                            }) | FunctionDef::ScalarOp(_)
                                | FunctionDef::Table(_)
                        ) || schedule::output_unit(
                            graph,
                            &routes,
                            &units,
                            &instance.function_id,
                            &app.output_id,
                        )? != schedule::application_unit(app).unwrap()
                            || schedules[&instance.function_id].requires_session(&app.output_id)
                        {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::Steps(track),
                        Target::Property {
                            key: PropertyKey::Selection { member: property },
                            contribution: Contribution::Selection,
                        },
                    ) if id == CHARACTER_INSTANCE && id == character => {
                        let invalid = || Status::error("INVALID_STEP_TARGET", property.object());
                        match property {
                            StepTarget::Attachment { slot } | StepTarget::SlotOrder { slot } => {
                                let s = rig
                                    .and_then(|r| r.slots.iter().find(|s| s.id == *slot))
                                    .ok_or_else(invalid)?;
                                let placeholders = s
                                    .placeholders
                                    .iter()
                                    .map(|p| p.id.as_str())
                                    .collect::<HashSet<_>>();
                                for k in &track.keys {
                                    match (property, &k.value) {
                                        (
                                            StepTarget::Attachment { .. },
                                            StepValue::Attachment { placeholder_id },
                                        ) if placeholder_id
                                            .as_ref()
                                            .is_none_or(|p| placeholders.contains(p.as_str())) => {}
                                        (StepTarget::SlotOrder { .. }, StepValue::Order { .. }) => {
                                        }
                                        _ => return Err(invalid()),
                                    }
                                }
                            }
                            StepTarget::Sequence { mesh } => {
                                let table = scene
                                    .get(mesh.as_str())
                                    .and_then(|(_, m)| m.sequence.as_ref())
                                    .ok_or_else(invalid)?;
                                if track.keys.iter().any(|k|!matches!(k.value,StepValue::Sequence{frame} if frame<table.frames.len())){return Err(invalid())}
                            }
                            StepTarget::MeshOrder { mesh } => {
                                if !scene.contains_key(mesh.as_str())
                                    || rig.is_some_and(|r| r.slot_member(mesh).is_some())
                                    || track
                                        .keys
                                        .iter()
                                        .any(|k| !matches!(k.value, StepValue::Order { .. }))
                                {
                                    return Err(invalid());
                                }
                            }
                        }
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::ScalarOp(_)
                        | FunctionDef::Table(_)
                        | FunctionDef::Curve(Curve {
                            signature: Some(_), ..
                        }),
                        _,
                    ) if id == character
                        && id == CHARACTER_INSTANCE
                        && app.slot_color().is_some() =>
                    {
                        let (target, channel) = app.slot_color().unwrap();
                        let slot = rig
                            .and_then(|r| r.slots.iter().find(|s| s.id == target))
                            .ok_or_else(|| Status::error("MISSING_SLOT", target))?;
                        if !channel.available(slot) {
                            return Err(Status::error("UNSUPPORTED_SLOT_CHANNEL", target));
                        }
                        if !color_inputs.insert((target, channel)) {
                            return Err(Status::error("BINDING_CONFLICT", target));
                        }
                        if schedule::output_unit(
                            graph,
                            &routes,
                            &units,
                            &instance.function_id,
                            &app.output_id,
                        )? != Unit::Weight
                        {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                        BoundOutput::Computed
                    }
                    (
                        _,
                        Target::Property {
                            key:
                                PropertyKey::Constraint {
                                    constraint: target,
                                    channel: ch,
                                },
                            contribution: Contribution::Absolute,
                        },
                    ) if id == character && id == CHARACTER_INSTANCE => {
                        let constraint = rig
                            .and_then(|rig| rig.constraints.iter().find(|c| c.id == *target))
                            .ok_or_else(|| Status::error("MISSING_CONSTRAINT", target))?;
                        let expected = constraint_input_unit(constraint, *ch)
                            .ok_or_else(|| Status::error("UNSUPPORTED_CONSTRAINT_INPUT", target))?;
                        let unit = schedule::output_unit(
                            graph,
                            &routes,
                            &units,
                            &instance.function_id,
                            &app.output_id,
                        )?;
                        if unit != expected
                            || matches!(
                                leaf,
                                FunctionDef::Curve(Curve {
                                    signature: None,
                                    ..
                                })
                            )
                        {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                        if let FunctionDef::Curve(curve) = leaf {
                            if !check_constraint_value(*ch, curve.initial.value)
                                || curve.segments.iter().any(|s| {
                                    !check_constraint_value(*ch, s.end.value)
                                        || (ch.is_discrete()
                                            && !matches!(
                                                s.curve,
                                                crate::document::MotionCurve::Stepped {}
                                            ))
                                })
                            {
                                return Err(Status::error("INVALID_CONSTRAINT_INPUT", target));
                            }
                        } else if let FunctionDef::ScalarOp(ScalarOp::Constant { value, .. }) = leaf
                        {
                            if !check_constraint_value(*ch, *value) {
                                return Err(Status::error("INVALID_CONSTRAINT_INPUT", target));
                            }
                        } else if ch.is_discrete() {
                            return Err(Status::error("INVALID_CONSTRAINT_INPUT", target));
                        }
                        if !constraint_inputs.insert((target, *ch)) {
                            return Err(Status::error("BINDING_CONFLICT", target));
                        }
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::ScalarOp(_)
                        | FunctionDef::Table(_)
                        | FunctionDef::Curve(Curve {
                            signature: Some(_), ..
                        }),
                        _,
                    ) if id == character
                        && id == CHARACTER_INSTANCE
                        && app.bone_channel().is_some() =>
                    {
                        let (target, component) = app.bone_channel().unwrap();
                        if rig.and_then(|r| r.bone(target)).is_none() {
                            return Err(Status::error("MISSING_BONE", target));
                        }
                        if schedule::output_unit(
                            graph,
                            &routes,
                            &units,
                            &instance.function_id,
                            &app.output_id,
                        )? != component.unit()
                        {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::Curve(curve),
                        Target::Property {
                            key: PropertyKey::Bone { bone: target, .. },
                            ..
                        },
                    ) if curve.signature.is_some()
                        && app.bone_channel().is_some()
                        && rig.and_then(|r| r.bone(target)).is_some() =>
                    {
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::Timeline(body @ Timeline::Events(_)),
                        Target::Timeline {
                            channel: TimelineTarget::Events,
                        },
                    ) if !events => {
                        events = true;
                        BoundOutput::Timeline(body)
                    }
                    (FunctionDef::Curve(curve), channel)
                        if curve.signature.is_none() && channel.skeletal_channel().is_some() =>
                    {
                        let target = if nested_outputs.contains(&app.output_id) {
                            timelines.push(Default::default());
                            timelines.last_mut().unwrap()
                        } else {
                            channels.get_or_insert_with(Default::default)
                        };
                        crate::state::bind_channel_curve(target, &app.id, channel, curve)?;
                        BoundOutput::Computed
                    }
                    (FunctionDef::Timeline(body), channel) => {
                        // Independent calls may intentionally write the same target.
                        // Validate each such application separately. The host applies
                        // them in declaration order after the direct tracks.
                        let target = if nested_outputs.contains(&app.output_id) {
                            timelines.push(Default::default());
                            timelines.last_mut().unwrap()
                        } else {
                            channels.get_or_insert_with(Default::default)
                        };
                        crate::state::apply_timeline(target, &app.id, channel, body)?;
                        BoundOutput::Timeline(body)
                    }
                    (
                        FunctionDef::ScalarOp(_) | FunctionDef::Table(_),
                        Target::Property {
                            key:
                                PropertyKey::Parameter {
                                    parameter: input_id,
                                },
                            ..
                        },
                    ) if id == character
                        && id == CHARACTER_INSTANCE
                        && app.target.control_id().is_some() =>
                    {
                        // ControlPlan already validated the output unit and blend.
                        if !matches!(actor.drivers.get(input_id), Some(Driver::Control { .. })) {
                            return Err(Status::error("MISSING_CONTROL", input_id));
                        }
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::ScalarOp(_)
                        | FunctionDef::Table(_)
                        | FunctionDef::Curve(Curve {
                            signature: Some(_), ..
                        }),
                        _,
                    ) if id == CHARACTER_INSTANCE && app.mesh_appearance().is_some() => {
                        if schedule::output_unit(
                            graph,
                            &routes,
                            &units,
                            &instance.function_id,
                            &app.output_id,
                        )? != Unit::Ratio
                            || schedules[&instance.function_id].requires_session(&app.output_id)
                        {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
                        }
                        BoundOutput::Computed
                    }
                    (FunctionDef::Curve(curve), target)
                        if target.control_id().is_some() || target.motion_channel().is_some() =>
                    {
                        match target {
                            Target::Property {
                                key:
                                    PropertyKey::Parameter {
                                        parameter: input_id,
                                    },
                                ..
                            } => {
                                if !matches!(
                                    actor.drivers.get(input_id),
                                    Some(Driver::Control { .. })
                                ) {
                                    return Err(Status::error("MISSING_CONTROL", input_id));
                                }
                            }
                            t if let Some(channel) = t.motion_channel() => {
                                // Resolved parameters must be connected to a character input.
                                if let Some(code) = motions::channel_error(
                                    &channel,
                                    |_| false,
                                    |id| part_ids.contains(id),
                                    |id| scene.contains_key(id),
                                    |id| transforms.get(id).is_some(),
                                    |id| glues.contains(id),
                                ) {
                                    return Err(Status::error(code, &app.id));
                                }
                            }
                            _ => unreachable!(),
                        }
                        if route.computed || curve.signature.is_some() {
                            BoundOutput::Computed
                        } else if let Domain::Seconds {
                            fps,
                            restricted_beziers,
                            ..
                        } = route.inputs[0].domain
                        {
                            BoundOutput::Curve {
                                curve,
                                fps,
                                restricted_beziers,
                            }
                        } else {
                            return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &app.id));
                        }
                    }
                    (
                        FunctionDef::Delta(grid),
                        Target::Delta {
                            target_id,
                            target_kind,
                        },
                    ) if id == character => {
                        let weights = route.weights.as_ref().expect("linked delta");
                        if weights.table.is_some_and(|t| t.input_id.is_some())
                            && controls
                                .get(route.inputs[0].id.as_str())
                                .is_none_or(|p| p.kind != crate::ParameterKind::BlendShape)
                        {
                            return Err(Status::error(
                                "INVALID_PARAMETER_KIND",
                                &route.inputs[0].id,
                            ));
                        }
                        weights::validate_target(targets, *target_kind, target_id, grid)?;
                        BoundOutput::Delta {
                            grid,
                            weights: weights.clone(),
                            inputs: route.inputs.clone(),
                        }
                    }
                    (FunctionDef::GlueGrid(grid), Target::Glue { glue_id }) if id == character => {
                        if !glues.contains(glue_id.as_str()) {
                            return Err(Status::error("MISSING_GLUE", glue_id));
                        }
                        BoundOutput::Glue {
                            grid,
                            inputs: bind_inputs(glue_id)?,
                        }
                    }
                    (FunctionDef::PartGrid(grid), Target::Part { part_id }) if id == character => {
                        if !part_ids.contains(part_id.as_str()) {
                            return Err(Status::error("MISSING_PART", part_id));
                        }
                        part_counts.insert(part_id.as_str(), grid.table.rows.len().max(1));
                        BoundOutput::Scene {
                            samples: SceneSamples::Part(&grid.table.rows),
                            inputs: bind_inputs(part_id)?,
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
                    (
                        FunctionDef::Table(grid),
                        Target::Property {
                            key: PropertyKey::MeshGeometry { mesh },
                            contribution: Contribution::Offset,
                        },
                    ) if id == CHARACTER_INSTANCE => {
                        if !deform_targets.insert(mesh) {
                            return Err(Status::error("BINDING_CONFLICT", mesh));
                        }
                        let (_, target) = scene
                            .get(mesh.as_str())
                            .ok_or_else(|| Status::error("MISSING_MESH", mesh))?;
                        let ids = target.vertex_ids.iter().copied().collect::<HashSet<_>>();
                        let values = grid.offsets(route.port).ok_or_else(|| {
                            Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id)
                        })?;
                        if values
                            .iter()
                            .flat_map(|r| r.iter())
                            .any(|o| !ids.contains(&o.vertex_id))
                        {
                            return Err(Status::error("MISSING_VERTEX", mesh));
                        }
                        BoundOutput::Computed
                    }
                    (
                        FunctionDef::Table(grid),
                        Target::Property {
                            key,
                            contribution: Contribution::Absolute,
                        },
                    ) if id == character && app.target.mesh_absolute().is_some() => {
                        if !absolutes.insert(key) {
                            return Err(Status::error("BINDING_CONFLICT", &app.id));
                        }
                        let mesh_id = key.object().ok_or_else(|| {
                            Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id)
                        })?;
                        let (_, mesh) = scene
                            .get(mesh_id)
                            .ok_or_else(|| Status::error("MISSING_MESH", mesh_id))?;
                        validate_mesh_column(grid, route.port, key, mesh)?;
                        BoundOutput::Computed
                    }
                    (FunctionDef::Table(grid), Target::MeshDomain { mesh_id })
                        if id == character && route.port == SampleTable::DOMAIN =>
                    {
                        if !domains.insert(mesh_id) {
                            return Err(Status::error("BINDING_CONFLICT", mesh_id));
                        }
                        let &(index, mesh) = scene
                            .get(mesh_id.as_str())
                            .ok_or_else(|| Status::error("MISSING_MESH", mesh_id))?;
                        if route.computed {
                            BoundOutput::Computed
                        } else {
                            let inputs = route
                                .inputs
                                .iter()
                                .map(|p| controls[p.id.as_str()].clone())
                                .collect();
                            BoundOutput::Mesh(PreparedMeshGrid::bind(
                                route.source_id,
                                grid,
                                groups[&app.id].ports.clone(),
                                inputs,
                                mesh,
                                mesh.draw_order.unwrap_or(index as f32),
                            )?)
                        }
                    }
                    _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id)),
                };
                bound.push(BoundApplication {
                    source_id: route.source_id,
                    application: app,
                    output: if route.computed {
                        BoundOutput::Computed
                    } else {
                        output
                    },
                });
            }
            timelines.extend(channels);
            instances.insert(id.as_str(), bound);
        }
        if !timelines.is_empty() {
            crate::skeleton::animation::validate_timelines(
                timelines.iter().map(Ok),
                rig,
                |id| scene.get(id).map(|(_, m)| *m),
                |id| transforms.get(id).copied(),
            )?;
        }
        let mut mapped = HashSet::new();
        for (part_id, id, mapping) in mappings {
            if !mapped.insert(part_id) {
                return Err(Status::error("DUPLICATE_OWNER", part_id));
            }
            Model::validate_mapped_appearance(
                id,
                &mapping.keyforms,
                &mapping.part_keyform_indices,
                Some(part_counts.get(part_id).copied().unwrap_or(1)),
            )
            .into_result()?;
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

fn validate_timeline(body: &Timeline) -> Result<(), Status> {
    macro_rules! check_keys {
        ($keys:expr) => {{
            unique($keys.iter().map(|k| k.id.as_str()))?;
            crate::skeleton::animation::times($keys.iter().map(|k| k.time))?;
        }};
    }
    match body {
        Timeline::Attachment(keys) => check_keys!(keys),
        Timeline::PhysicsReset(keys) => check_keys!(keys),
        Timeline::Sequence(keys) => check_keys!(keys),
        Timeline::DrawOrder(keys) => check_keys!(keys),
        Timeline::Warp(keys) => check_keys!(keys),
        Timeline::MeshDeform(keys) | Timeline::SourceDeform(keys) => check_keys!(keys),
        Timeline::Events(keys) => {
            unique(keys.iter().map(|k| k.id.as_str()))?;
            for event in keys.iter() {
                motions::validate_event(event, f32::MAX, || event.id.clone()).into_result()?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod program_tests;
