//! Lower demanded ports into an ordered, portable call list.
//! Every occurrence owns its arguments. Only completed ports can be read.
use std::collections::HashMap;
use zipzi_contract::{function::*, model::Status};
/// Match the same chain, mapping and clock conditions as the Motion picker.
pub fn constraint_input_unit(
    constraint: &zipzi_contract::skeleton::RigConstraint,
    channel: zipzi_contract::skeleton::ConstraintChannel,
) -> Option<Unit> {
    use zipzi_contract::skeleton::{ConstraintChannel as C, ConstraintKind as K, PathSpacing};
    constraint
        .setup_channels()
        .into_iter()
        .find(|(ch, _)| *ch == channel)?;
    Some(match (&constraint.kind, channel) {
        (
            K::Path {
                position_percent: true,
                ..
            },
            C::Position,
        )
        | (
            K::Path {
                spacing: PathSpacing::Proportional | PathSpacing::Percent,
                ..
            },
            C::Spacing,
        ) => Unit::Ratio,
        _ => channel.input_unit(),
    })
}

pub fn check_constraint_value(ch: zipzi_contract::skeleton::ConstraintChannel, value: f32) -> bool {
    ch.input_unit().accepts(value)
        && ch.accepts_key_value(value)
        && (!ch.is_discrete() || matches!(value, 0. | 1.))
        && (ch != zipzi_contract::skeleton::ConstraintChannel::Softness || value >= 0.)
}

/// A character write changes the base pose below motion and host inputs.
/// Absolute writes use the original base even after a prior contribution.
pub fn character_bone(
    channel: zipzi_contract::skeleton::BoneChannel,
    setup: f32,
    current: f32,
    value: f32,
    weight: f32,
    mode: MixMode,
) -> f32 {
    if weight == 0. {
        return current;
    }
    let base = if mode.for_delta(Contribution::bone(channel)) == MixMode::Override {
        setup
    } else {
        current
    };
    channel.compose_weighted(base, value, weight)
}

pub fn character_color(setup: f32, current: f32, driven: f32, weight: f32) -> f32 {
    if weight == 0. {
        driven
    } else if weight == 1. {
        current
    } else {
        (current + (driven - setup) * (1. - weight)).clamp(0., 1.)
    }
}

pub fn coordinate(domain: Domain, v: f32) -> f32 {
    match domain {
        Domain::Value { .. } => v,
        Domain::Control(c) | Domain::Degrees(c) => crate::parameters::normalize(&c, v).0,
        Domain::Weight => v.clamp(0., 1.),
        Domain::Seconds { duration, .. } => v.clamp(0., duration),
    }
}

pub fn timing(scope: &Composite, call: &Call, curve: &Curve) -> (f32, bool) {
    let domain = curve
        .signature
        .map(|s| s.domain)
        .or_else(|| {
            call.arguments
                .get(&curve.input_id)?
                .input()
                .and_then(|id| scope.inputs.iter().find(|p| p.id == id))
                .map(|p| p.domain)
        })
        .or_else(|| {
            scope
                .inputs
                .iter()
                .find(|p| p.domain.unit() == Unit::Seconds)
                .map(|p| p.domain)
        });
    match domain {
        Some(Domain::Seconds {
            fps,
            restricted_beziers,
            ..
        }) => (fps, restricted_beziers),
        _ => (1., false),
    }
}

use crate::model::unsupported;
use playback::{Operator, Port, Script, Source, Statement};
use std::{collections::HashSet, sync::Arc};

fn missing(id: &str) -> Status {
    Status::error("INVALID_FUNCTION_PORT", id)
}
fn child(path: &str, id: &str) -> String {
    format!("{path}/{}:{id}", id.len())
}

struct Lower<'a> {
    graph: &'a FunctionGraph,
    script: Script,
    tracks: HashMap<String, &'a FunctionDef>,
    ready: HashSet<String>,
    visiting: HashSet<String>,
}
struct Scope<'a, 's> {
    path: String,
    body: &'a Composite,
    inputs: Inputs<'a, 's>,
}
enum Inputs<'a, 's> {
    Root(&'a Instance),
    Mapped(&'s Scope<'a, 's>, &'a Call),
}
impl<'a> Lower<'a> {
    fn port(&mut self, id: String, op: Operator, inputs: Vec<Source>) -> Result<Source, Status> {
        if self.ready.len() >= 100_000 {
            return Err(missing("Function expansion limit"));
        }
        if self.ready.insert(id.clone()) {
            self.script.statements.push(Statement::Read(Port {
                id: id.clone(),
                inputs,
                op,
            }));
        }
        Ok(Source::Output(id))
    }
    fn arg(&mut self, s: &Scope<'a, '_>, a: &Argument) -> Result<Source, Status> {
        match a {
            Argument::Input(id) => {
                let p = s
                    .body
                    .inputs
                    .iter()
                    .find(|p| p.id == *id)
                    .ok_or_else(|| missing(id))?;
                match s.inputs {
                    Inputs::Root(instance) => Ok(match p.domain {
                        Domain::Seconds { .. } => Source::Time,
                        Domain::Value {
                            unit: Unit::Seconds,
                        } if matches!(instance.drivers.get(id), Some(Driver::Clock { .. })) => {
                            Source::Time
                        }
                        _ => Source::Parameter(id.strip_prefix("before/").unwrap_or(id).into()),
                    }),
                    Inputs::Mapped(parent, call) => {
                        // Resolve arguments only on a path to a requested export.
                        // A sibling export can have an entirely different producer.
                        let port = child(&format!("{}/in", s.path), id);
                        if self.ready.contains(&port) {
                            return Ok(Source::Output(port));
                        }
                        let value =
                            self.arg(parent, call.arguments.get(id).ok_or_else(|| missing(id))?)?;
                        self.port(port, Operator::Axis(p.domain), vec![value])
                    }
                }
            }
            Argument::Constant { value, .. } => Ok(Source::Constant(*value)),
            Argument::Output { call_id, output_id } => self.call(s, call_id, output_id),
        }
    }
    fn output(&mut self, s: &Scope<'a, '_>, output: &str) -> Result<Source, Status> {
        let e = s
            .body
            .outputs
            .iter()
            .find(|e| e.id == output)
            .ok_or_else(|| missing(output))?;
        self.call(s, &e.call_id, &e.output_id)
    }
    fn call(&mut self, s: &Scope<'a, '_>, name: &str, output: &str) -> Result<Source, Status> {
        let path = child(&s.path, name);
        let id = child(&path, output);
        if self.ready.contains(&id) {
            return Ok(Source::Output(id));
        }
        if self.visiting.len() >= 128 || !self.visiting.insert(id.clone()) {
            return Err(missing(&id));
        }
        let call = s
            .body
            .calls
            .iter()
            .find(|c| c.id == name)
            .ok_or_else(|| missing(name))?;
        let argument = |this: &mut Self, key: &str| {
            this.arg(s, call.arguments.get(key).ok_or_else(|| missing(key))?)
        };
        let (op, args) = match self
            .graph
            .functions
            .get(&call.function_id)
            .ok_or_else(|| missing(name))?
        {
            FunctionDef::Composite(body) => {
                let src = self.output(
                    &Scope {
                        body,
                        inputs: Inputs::Mapped(s, call),
                        path,
                    },
                    output,
                )?;
                if let Source::Output(port) = &src {
                    if let Some(&track) = self.tracks.get(port) {
                        self.tracks.insert(id.clone(), track);
                    }
                }
                (Operator::Pass, vec![src])
            }
            FunctionDef::Constant(c) => (Operator::Pass, vec![Source::Constant(c.value)]),
            FunctionDef::Curve(c) => {
                let (fps, restricted) = timing(s.body, call, c);
                (
                    Operator::Curve {
                        before_first: c.before_first,
                        initial: c.initial.clone(),
                        segments: c.segments.to_vec(),
                        fps,
                        restricted,
                    },
                    vec![argument(self, &c.input_id)?],
                )
            }
            def @ FunctionDef::Steps(_) => {
                self.tracks.insert(id.clone(), def);
                (Operator::Pass, vec![argument(self, StepTrack::INPUT)?])
            }
            def @ FunctionDef::Timeline(_) => {
                self.tracks.insert(id.clone(), def);
                (Operator::Pass, vec![argument(self, Timeline::INPUT)?])
            }
            FunctionDef::Table(table) => {
                let (_, cells) = table.scalar(output).ok_or_else(|| unsupported(&id))?;
                let exact = table.sampling == Sampling::Exact;
                let mut args = Vec::new();
                let mut axes = Vec::new();
                for a in table.axes.iter().filter(|axis| !axis.unassigned) {
                    args.push(argument(self, &a.id)?);
                    let epsilon = match call.arguments.get(&a.id) {
                        Some(Argument::Input(input)) if !exact => {
                            s.body.inputs.iter().find(|v| v.id == *input).and_then(|v| {
                                match v.domain {
                                    Domain::Control(d) => Some(0.1f32.powi(d.decimal_places)),
                                    _ => None,
                                }
                            })
                        }
                        _ => None,
                    };
                    axes.push(playback::TableAxis {
                        keys: a.samples.iter().map(|s| s.value).collect(),
                        epsilon,
                    });
                }
                (
                    Operator::Table {
                        axes,
                        values: cells.to_vec(),
                        exact,
                    },
                    args,
                )
            }
            FunctionDef::ScalarOp(op) => (
                Operator::Scalar(*op),
                op.ports()
                    .map(|(k, _)| argument(self, k))
                    .collect::<Result<_, _>>()?,
            ),
            _ => {
                return Err(unsupported(format!(
                    "Function {id} requires {}",
                    call.function_id
                )))
            }
        };
        self.visiting.remove(&id);
        self.port(id, op, args)
    }
}

/// The source supplies application order, including any writes on which
/// subsequent calls depend. Unrequested exports do not allocate state.
pub fn lower<'a>(
    graph: &'a FunctionGraph,
    root: &str,
    applications: impl IntoIterator<Item = (&'a Application, MixMode)>,
) -> Result<Script, Status> {
    let instance = graph.instances.get(root).ok_or_else(|| missing(root))?;
    let Some(FunctionDef::Composite(body)) = graph.functions.get(&instance.function_id) else {
        return Err(missing(root));
    };
    let s = Scope {
        path: root.into(),
        body,
        inputs: Inputs::Root(instance),
    };
    let mut l = Lower {
        graph,
        script: Default::default(),
        tracks: HashMap::new(),
        ready: HashSet::new(),
        visiting: HashSet::new(),
    };
    for (app, mode) in applications {
        let source = l.output(&s, &app.output_id)?;
        if let Source::Output(port) = &source {
            if let Some(&def) = l.tracks.get(port) {
                use playback::Track;
                let track = match (&app.target, def) {
                    (
                        Target::Property {
                            key: PropertyKey::WarpPoints { deformer },
                            ..
                        },
                        FunctionDef::Timeline(Timeline::Warp(keys)),
                    ) => Track::Warp {
                        deformer: deformer.clone(),
                        keys: keys.clone(),
                    },
                    (
                        Target::Timeline {
                            channel: TimelineTarget::DrawOrder,
                        },
                        FunctionDef::Timeline(Timeline::DrawOrder(keys)),
                    ) => Track::DrawOrder { keys: keys.clone() },
                    (
                        Target::Timeline {
                            channel: TimelineTarget::SourceDeform { attachment },
                        },
                        FunctionDef::Timeline(Timeline::SourceDeform(keys)),
                    ) => Track::Source {
                        attachment: attachment.clone(),
                        keys: keys.clone(),
                    },
                    (
                        Target::Property {
                            key: PropertyKey::MeshGeometry { mesh },
                            ..
                        },
                        FunctionDef::Timeline(Timeline::MeshDeform(keys)),
                    ) => Track::Native {
                        mesh: mesh.clone(),
                        keys: keys.clone(),
                    },
                    (
                        Target::Property {
                            key: PropertyKey::Selection { member: target },
                            ..
                        },
                        FunctionDef::Steps(track),
                    ) => Track::Steps {
                        target: target.clone(),
                        track: track.clone(),
                    },
                    (
                        Target::Property {
                            key:
                                PropertyKey::Selection {
                                    member: StepTarget::Attachment { slot },
                                },
                            ..
                        },
                        FunctionDef::Timeline(Timeline::Attachment(keys)),
                    ) => Track::Attachment {
                        slot: slot.clone(),
                        keys: keys.clone(),
                    },
                    (
                        Target::Property {
                            key:
                                PropertyKey::Selection {
                                    member: StepTarget::Sequence { mesh },
                                },
                            ..
                        },
                        FunctionDef::Timeline(Timeline::Sequence(keys)),
                    ) => Track::Sequence {
                        mesh: mesh.clone(),
                        keys: keys.clone(),
                    },
                    _ => {
                        return Err(unsupported(format!(
                            "{root}/{} output {} target {:?}",
                            app.id, app.output_id, app.target
                        )))
                    }
                };
                l.script.statements.push(Statement::Sample {
                    id: app.id.clone(),
                    source,
                    track: Box::new(track),
                });
                continue;
            }
        }
        let target = match &app.target {
            Target::ModelEffect { runtime_id } => {
                l.script.statements.push(Statement::Effect {
                    id: app.id.clone(),
                    source,
                    runtime_id: runtime_id.clone(),
                });
                continue;
            }
            Target::Property { key, .. } => key.clone(),
            Target::Expression {
                parameter: zipzi_contract::document::ExpressionTarget::Resolved { parameter_id },
                ..
            } => PropertyKey::Parameter {
                parameter: parameter_id.clone(),
            },
            _ => return Err(unsupported(format!("application {}", app.id))),
        };
        let weight = app
            .weight()
            .map(|arg| l.arg(&s, arg))
            .transpose()?
            .unwrap_or(Source::Constant(1.));
        l.script.statements.push(Statement::Write {
            id: app.id.clone(),
            target,
            mode,
            source,
            weight,
        });
    }
    // Nested composites can supply many arguments to independent exports.
    // Keep only reads reachable from a demanded write. Unused arguments may
    // depend on inactive bones or be undefined at the current pose.
    let demand = demand(&l.script, |_| true);
    let mut selected = demand.iter();
    l.script.statements.retain(|_| *selected.next().unwrap());
    Ok(l.script)
}

/// Work backwards from requested writes. The mask preserves port indices
/// when one bound motion is used both by a player and by a slider.
pub(crate) fn demand<'a>(
    script: &'a Script,
    include: impl Fn(&PropertyKey) -> bool,
) -> Box<[bool]> {
    let mut needed = HashSet::new();
    let mut selected = vec![false; script.statements.len()];
    for (step, keep) in script.statements.iter().zip(&mut selected).rev() {
        let requested = matches!(step, Statement::Read(port) if needed.contains(port.id.as_str()));
        let mut require = |src: &'a Source| {
            if let Source::Output(id) = src {
                needed.insert(id.as_str());
            }
        };
        match step {
            Statement::Write {
                target,
                source,
                weight,
                ..
            } if include(target) => {
                require(source);
                require(weight);
            }
            Statement::Effect { source, .. } | Statement::Sample { source, .. } => require(source),
            Statement::Read(port) if requested => port.inputs.iter().for_each(require),
            _ => continue,
        }
        *keep = true;
    }
    selected.into_boxed_slice()
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Param(usize),
    Time,
    Literal(f32),
    Result(usize),
}
impl Slot {
    fn read(self, time: f32, params: &[f32], results: &[Option<f32>]) -> Option<f32> {
        match self {
            Self::Param(i) => Some(params[i]),
            Self::Time => Some(time),
            Self::Literal(x) => Some(x),
            Self::Result(i) => results[i],
        }
    }
}
struct Read {
    args: Vec<Slot>,
    curve: Option<crate::motion::CompiledCurve>,
}
enum Action {
    Read(Arc<Read>),
    Effect(Slot, usize),
    Write(Slot, Slot, Destination),
    Sample(Slot, Box<crate::model::calls::Bound>),
}
enum Destination {
    Parameter(usize),
    Part(usize),
    Scene,
    Bone(
        usize,
        zipzi_contract::skeleton::BoneChannel,
        Option<(Slot, f32)>,
    ),
    Constraint(usize, zipzi_contract::skeleton::ConstraintChannel),
    Color(usize, zipzi_contract::skeleton::SlotColorChannel),
    Mesh(usize, zipzi_contract::document::MeshAppearanceChannel),
    Opacity,
}
/// Compare the actual read blocks, separately from the values flowing through
/// them. Paths include call occurrences, so two invocations never alias.
#[derive(Debug, Default)]
pub struct PortChanges<'a> {
    pub retained: Vec<&'a str>,
    pub rebuilt: Vec<&'a str>,
    pub removed: Vec<&'a str>,
    /// Current readers for which a rebuilt input can change the output,
    /// including downstream operations whose implementation is unchanged.
    pub affected: Vec<&'a str>,
}

pub(crate) struct Plan {
    actions: Vec<Action>,
}
pub(crate) type BoneWrite = (
    usize,
    zipzi_contract::skeleton::BoneChannel,
    f32,
    f32,
    MixMode,
);
#[derive(Clone, Default)]
pub(crate) struct RigWrites {
    pub bones: Vec<BoneWrite>,
    pub constraints: Vec<(usize, zipzi_contract::skeleton::ConstraintChannel, f32)>,
    pub colors: Vec<(usize, zipzi_contract::skeleton::SlotColorChannel, f32)>,
    pub steps: crate::model::calls::Writes,
}
impl RigWrites {
    pub fn clear(&mut self) {
        self.bones.clear();
        self.constraints.clear();
        self.colors.clear();
        self.steps.clear();
    }
}

impl Plan {
    pub fn bind(
        script: &Script,
        params: &HashMap<String, usize>,
        bones: &HashMap<String, usize>,
        meshes: &HashMap<String, usize>,
    ) -> Result<Self, Status> {
        Self::bind_reusing(script, params, bones, meshes, None, None)
    }
    /// Paths include the full call occurrence and output port. Bind inputs
    /// again after a rewire, retaining only identical operations and slots.
    pub fn bind_reusing(
        script: &Script,
        params: &HashMap<String, usize>,
        bones: &HashMap<String, usize>,
        meshes: &HashMap<String, usize>,
        bindings: Option<&crate::model::calls::Bindings>,
        prior: Option<(&Script, &Self)>,
    ) -> Result<Self, Status> {
        let previous: HashMap<_, _> = prior
            .into_iter()
            .flat_map(|(s, plan)| s.statements.iter().zip(&plan.actions))
            .filter_map(|(s, a)| match (s, a) {
                (Statement::Read(p), Action::Read(r)) => Some((p.id.as_str(), (p, r))),
                _ => None,
            })
            .collect();
        let mut ports = HashMap::new();
        let mut actions = vec![];
        // Discrete reflections use the mapped time of their leaf, even
        // through pass-through ports in a nested composite.
        let mut first_keys: Vec<Option<(Slot, f32)>> = Vec::new();
        if script.statements.len() > 200_000 {
            return Err(missing("Program size"));
        }
        let mut curve_budget = 256usize << 20;
        for step in &script.statements {
            if let Statement::Read(Port {
                op: Operator::Curve { segments, .. },
                ..
            }) = step
            {
                curve_budget = curve_budget
                    .checked_sub(crate::motion::CompiledCurve::storage_bytes(segments))
                    .ok_or_else(|| missing("Curve budget exceeded"))?;
            }
            if let Statement::Sample { track, .. } = step {
                if let playback::Track::Source { keys, .. } = track.as_ref() {
                    curve_budget = curve_budget
                        .checked_sub(crate::deformation::BoundSource::storage_bytes(keys))
                        .ok_or_else(|| missing("Curve budget exceeded"))?;
                }
            }
            let slot = |src: &Source| match src {
                Source::Parameter(id) => params
                    .get(id)
                    .copied()
                    .map(Slot::Param)
                    .ok_or_else(|| missing(id)),
                Source::Output(id) => ports
                    .get(id.as_str())
                    .copied()
                    .map(Slot::Result)
                    .ok_or_else(|| missing(id)),
                Source::Time => Ok(Slot::Time),
                Source::Constant(v) if v.is_finite() => Ok(Slot::Literal(*v)),
                _ => Err(missing("constant")),
            };
            actions.push(match step {
                Statement::Effect {
                    id,
                    source,
                    runtime_id,
                } => {
                    if bindings.is_none_or(|b| b.character) {
                        return Err(unsupported(id));
                    }
                    let i = match runtime_id.as_str() {
                        "EyeBlink" => 0,
                        "LipSync" => 1,
                        _ => return Err(unsupported(format!("{id} effect {runtime_id}"))),
                    };
                    Action::Effect(slot(source)?, i)
                }
                Statement::Sample { id, source, track } => {
                    let bindings = bindings.ok_or_else(|| unsupported(format!("track {id}")))?;
                    Action::Sample(slot(source)?, Box::new(bindings.bind(id, track)?))
                }
                Statement::Read(p) => {
                    let args = p.inputs.iter().map(slot).collect::<Result<Vec<_>, _>>()?;
                    first_keys.push(match (&p.op, args.as_slice()) {
                        (Operator::Curve { initial, .. }, [clock]) => Some((*clock, initial.time)),
                        (Operator::Pass, [Slot::Result(i)]) => first_keys[*i],
                        _ => None,
                    });
                    if let Some(&(old, read)) = previous.get(p.id.as_str()) {
                        if old == p && read.args == args {
                            if ports.insert(p.id.as_str(), ports.len()).is_some() {
                                return Err(missing(&p.id));
                            }
                            actions.push(Action::Read(read.clone()));
                            continue;
                        }
                    }
                    let n = match &p.op {
                        Operator::Table {
                            axes,
                            values,
                            exact,
                        } => {
                            let mut count = 1usize;
                            if axes.len() > 64 {
                                return Err(missing(&p.id));
                            }
                            for axis in axes {
                                if axis.keys.is_empty()
                                    || axis.keys.iter().any(|k| !k.is_finite())
                                    || axis.keys.windows(2).any(|w| w[0] >= w[1])
                                    || axis
                                        .epsilon
                                        .is_some_and(|e| *exact || !e.is_finite() || e <= 0.)
                                {
                                    return Err(missing(&p.id));
                                }
                                count = count
                                    .checked_mul(axis.keys.len())
                                    .filter(|n| *n <= 65_536)
                                    .ok_or_else(|| missing(&p.id))?;
                            }
                            if (!axes.is_empty() && values.len() != count)
                                || values.iter().any(|x| !x.is_finite())
                            {
                                return Err(missing(&p.id));
                            }
                            axes.len()
                        }
                        Operator::Scalar(op) => {
                            crate::scalar::validate(&p.id, *op)?;
                            op.ports().count()
                        }
                        Operator::Axis(d) => {
                            match *d {
                                Domain::Seconds { duration, fps, .. }
                                    if !duration.is_finite()
                                        || duration < 0.
                                        || !fps.is_finite()
                                        || fps <= 0. =>
                                {
                                    return Err(missing(&p.id))
                                }
                                Domain::Control(c) | Domain::Degrees(c)
                                    if !(c.maximum > c.minimum
                                        && (c.maximum - c.minimum).is_finite()) =>
                                {
                                    return Err(missing(&p.id))
                                }
                                _ => {}
                            }
                            1
                        }
                        _ => 1,
                    };
                    if args.len() != n
                        || p.id.is_empty()
                        || ports.insert(p.id.as_str(), ports.len()).is_some()
                    {
                        return Err(missing(&p.id));
                    }
                    let curve = if let Operator::Curve {
                        before_first,
                        initial,
                        segments,
                        fps,
                        ..
                    } = &p.op
                    {
                        if !(*fps > 0.
                            && fps.is_finite()
                            && initial.time.is_finite()
                            && initial.value.is_finite())
                        {
                            return Err(missing(&p.id));
                        }
                        let mut t = initial.time;
                        for s in segments {
                            if !s.end.time.is_finite()
                                || s.end.time < t
                                || (s.end.time == t
                                    && matches!(
                                        s.curve,
                                        zipzi_contract::document::MotionCurve::AutoSmooth {}
                                    ))
                                || !s.end.value.is_finite()
                                || s.frame_step.normalized().is_none()
                                || !s.curve.valid_samples()
                            {
                                return Err(missing(&p.id));
                            }
                            t = s.end.time;
                        }
                        Some(
                            crate::motion::CompiledCurve::compile(initial.point(), segments, *fps)
                                .with_before_first(*before_first),
                        )
                    } else {
                        None
                    };
                    Action::Read(Arc::new(Read { args, curve }))
                }
                Statement::Write {
                    id,
                    target,
                    source,
                    weight,
                    ..
                } => {
                    let dest = match target {
                        PropertyKey::Parameter { parameter } => Destination::Parameter(
                            *params.get(parameter).ok_or_else(|| missing(parameter))?,
                        ),
                        PropertyKey::Bone { bone, channel } => Destination::Bone(
                            *bones.get(bone).ok_or_else(|| missing(bone))?,
                            *channel,
                            match slot(source)? {
                                Slot::Result(i) if channel.discrete() => first_keys[i],
                                _ => None,
                            },
                        ),
                        PropertyKey::MeshAppearance { mesh, channel } => Destination::Mesh(
                            *meshes.get(mesh).ok_or_else(|| missing(mesh))?,
                            *channel,
                        ),
                        PropertyKey::Constraint {
                            constraint,
                            channel,
                        } => {
                            let crate::model::calls::Bindings { topology, rig, .. } =
                                bindings.ok_or_else(|| unsupported(id))?;
                            let i = topology.scalar_target(
                                zipzi_contract::skeleton::Channel::Constraint(*channel),
                                constraint,
                            )?;
                            constraint_input_unit(&rig.constraints[i], *channel)
                                .ok_or_else(|| missing(id))?;
                            Destination::Constraint(i, *channel)
                        }
                        PropertyKey::SlotColor { slot, channel } => {
                            let crate::model::calls::Bindings { topology, rig, .. } =
                                bindings.ok_or_else(|| unsupported(id))?;
                            let i = topology.scalar_target(channel.into_channel(), slot)?;
                            if !channel.available(&rig.slots[i]) {
                                return Err(missing(id));
                            }
                            Destination::Color(i, *channel)
                        }
                        PropertyKey::PartOpacity { part }
                            if bindings.is_some_and(|b| !b.character) =>
                        {
                            Destination::Part(
                                *bindings
                                    .unwrap()
                                    .parts
                                    .get(part)
                                    .ok_or_else(|| missing(part))?,
                            )
                        }
                        key if key.scene_scalar().is_some()
                            && bindings.is_some_and(|b| !b.character) =>
                        {
                            let b = bindings.unwrap();
                            let target = key.object().ok_or_else(|| missing(id))?;
                            let valid = match key {
                                PropertyKey::PartOrder { .. } => b.parts.contains_key(target),
                                PropertyKey::GlueIntensity { .. } => {
                                    b.input.glue.iter().any(|v| v.id == target)
                                }
                                _ => b.input.transforms.iter().any(|v| v.id == target),
                            };
                            if !valid {
                                return Err(missing(target));
                            }
                            Destination::Scene
                        }
                        PropertyKey::ModelOpacity => Destination::Opacity,
                        _ => return Err(unsupported(id)),
                    };
                    Action::Write(slot(source)?, slot(weight)?, dest)
                }
            });
        }
        Ok(Self { actions })
    }
    pub fn map_bone_targets(&mut self, mut slot: impl FnMut(usize) -> usize) {
        for action in &mut self.actions {
            if let Action::Write(_, _, Destination::Bone(i, _, _)) = action {
                *i = slot(*i);
            }
        }
    }
    /// Compute this diagnostic on demand, outside preparation and playback.
    pub(crate) fn changes<'a>(
        old: Option<(&'a Script, &'a Plan)>,
        new: Option<(&'a Script, &'a Plan)>,
    ) -> PortChanges<'a> {
        fn reads<'p>(
            pair: Option<(&'p Script, &'p Plan)>,
        ) -> impl Iterator<Item = (&'p Port, &'p Arc<Read>)> {
            pair.into_iter()
                .flat_map(|(s, p)| s.statements.iter().zip(&p.actions))
                .filter_map(|(s, a)| match (s, a) {
                    (Statement::Read(port), Action::Read(op)) => Some((port, op)),
                    _ => None,
                })
        }
        let mut prior: HashMap<_, _> = reads(old).map(|(p, op)| (p.id.as_str(), op)).collect();
        let mut report = PortChanges::default();
        let mut affected = HashSet::new();
        for (port, op) in reads(new) {
            let id = port.id.as_str();
            let retained = prior.remove(id).is_some_and(|old| Arc::ptr_eq(old, op));
            if retained {
                report.retained.push(id);
            } else {
                report.rebuilt.push(id);
            }
            if !retained || port.inputs.iter().any(|s|matches!(s,Source::Output(upstream) if affected.contains(upstream.as_str()))){
                affected.insert(id);
                report.affected.push(id);
            }
        }
        report.removed.extend(
            reads(old)
                .map(|(p, _)| p.id.as_str())
                .filter(|id| prior.contains_key(id)),
        );
        report
    }
    pub fn shared_reads(&self, other: &Self) -> usize {
        let reads = |a: &Action| match a {
            Action::Read(r) => Some(Arc::as_ptr(r)),
            _ => None,
        };
        let prior: HashSet<_> = self.actions.iter().filter_map(reads).collect();
        other
            .actions
            .iter()
            .filter_map(reads)
            .filter(|r| prior.contains(r))
            .count()
    }
    pub fn execute(
        &self,
        script: &Script,
        time: f32,
        weight: f32,
        parameters: &[zipzi_contract::model::Parameter],
        values: &mut [f32],
        motion: Option<MixMode>,
        scratch: &mut Vec<Option<f32>>,
        selection: &mut crate::grid::Selection,
        rig: &mut RigWrites,
        meshes: &mut [zipzi_contract::model::Appearance],
        opacity: &mut f32,
        selected: Option<&[bool]>,
    ) -> Result<(), Status> {
        scratch.clear();
        for (i, (step, action)) in script.statements.iter().zip(&self.actions).enumerate() {
            if selected.is_some_and(|mask| !mask[i]) {
                if matches!(action, Action::Read(_)) {
                    scratch.push(None);
                }
                continue;
            }
            let read = |slot: Slot| slot.read(time, values, scratch);
            match (step, action) {
                (Statement::Effect { .. }, Action::Effect(src, group)) => {
                    if let Some(x) = read(*src) {
                        rig.steps.controls.push((
                            i,
                            crate::motion_controls::Target::Effect(*group),
                            x,
                            1.,
                        ));
                    }
                }
                (Statement::Sample { track, .. }, Action::Sample(src, binding)) => {
                    if let Some(x) = read(*src) {
                        binding.sample(i, track, x, &mut rig.steps)?;
                    }
                }
                (Statement::Read(p), Action::Read(op)) => {
                    let Read {
                        args,
                        curve: compiled,
                    } = op.as_ref();
                    if let Operator::Table {
                        axes,
                        values,
                        exact,
                    } = &p.op
                    {
                        if axes.is_empty() || args.iter().any(|slot| read(*slot).is_none()) {
                            scratch.push(None);
                            continue;
                        }
                        crate::grid::expand_grid(
                            axes.iter().zip(args).map(|(axis, slot)| {
                                let x = read(*slot).unwrap();
                                if let Some(e) = axis.epsilon {
                                    (
                                        axis.keys.len(),
                                        crate::keyforms::find_key_segment(
                                            x,
                                            &axis.keys,
                                            e,
                                            1.5 * e,
                                        ),
                                    )
                                } else {
                                    crate::grid::exact_segment(&axis.keys, x, |v| *v)
                                }
                            }),
                            selection,
                        );
                        let result = selection
                            .enabled
                            .then(|| crate::grid::scalar_cell(selection, values, *exact));
                        if result.is_some_and(|x| !x.is_finite()) {
                            return Err(missing(&p.id));
                        }
                        scratch.push(result);
                        continue;
                    }
                    let mut input = [0.; crate::scalar::MAX_OPERANDS];
                    let mut active = true;
                    for (i, &slot) in args.iter().enumerate() {
                        if let Some(x) = read(slot) {
                            input[i] = x;
                        } else {
                            active = false;
                            break;
                        }
                    }
                    if !active {
                        scratch.push(None);
                        continue;
                    }
                    let x = input[0];
                    let result = match &p.op {
                        Operator::Table { .. } => unreachable!(),
                        Operator::Pass => x,
                        Operator::Axis(d) => coordinate(*d, x),
                        Operator::Scalar(op) => crate::scalar::sample(&p.id, *op, |j| input[j])?,
                        Operator::Curve { .. } => {
                            let restricted = matches!(
                                p.op,
                                Operator::Curve {
                                    restricted: true,
                                    ..
                                }
                            );
                            let Some(value) = compiled.as_ref().unwrap().sample(x, restricted)
                            else {
                                scratch.push(None);
                                continue;
                            };
                            value
                        }
                    };
                    if !result.is_finite() {
                        return Err(missing(&p.id));
                    }
                    scratch.push(Some(result));
                }
                (Statement::Write { id, mode, .. }, Action::Write(src, w, dest)) => {
                    let (Some(x), Some(w)) = (read(*src), read(*w)) else {
                        continue;
                    };
                    if !(0. ..=1.).contains(&w) {
                        return Err(missing(id));
                    }
                    let w = w * weight;
                    let mode = motion.unwrap_or(*mode);
                    use crate::motion_controls::Target as Control;
                    if motion.is_some() {
                        // Effects from any requested port apply to this entire layer.
                        // Record the other controls until that set is complete.
                        let target = match *dest {
                            Destination::Parameter(j) => Some(Control::Parameter(j)),
                            Destination::Part(j) => Some(Control::Part(j)),
                            Destination::Mesh(j, ch) => Some(Control::Mesh(j, ch)),
                            Destination::Scene => Some(Control::Scene),
                            Destination::Bone(_, _, Some((key, t)))
                                if read(key).is_none_or(|x| x < t) =>
                            {
                                continue
                            }
                            Destination::Opacity => Some(Control::Opacity),
                            _ => None,
                        };
                        if let Some(target) = target {
                            rig.steps.controls.push((i, target, x, w));
                            continue;
                        }
                    }
                    if selected.is_some() || motion.is_some() {
                        use zipzi_contract::skeleton::Channel;
                        let target = match *dest {
                            Destination::Bone(i, c, _) => Some((Channel::Bone(c), i)),
                            Destination::Constraint(i, c) => Some((Channel::Constraint(c), i)),
                            Destination::Color(i, c) => Some((c.into_channel(), i)),
                            _ => None,
                        };
                        if let Some((channel, index)) = target {
                            if selected.is_some() {
                                // A slider applies each contribution in order against the live pose.
                                rig.steps.scalars.push((channel, index, x));
                            } else {
                                // A motion keeps its last write before layer mixing.
                                rig.steps.scalar(channel, index, x);
                            }
                            continue;
                        }
                    }
                    match *dest {
                        Destination::Parameter(i) => {
                            let next = mode.apply(values[i], x, w);
                            if !next.is_finite() {
                                return Err(missing(id));
                            }
                            values[i] =
                                crate::parameters::normalize(&(&parameters[i]).into(), next).0;
                        }
                        Destination::Bone(i, c, _) => rig.bones.push((i, c, x, w, mode)),
                        Destination::Constraint(i, c) => {
                            if !check_constraint_value(c, x) || w != 1. {
                                return Err(Status::error("INVALID_CONSTRAINT_INPUT", id));
                            }
                            rig.constraints.push((i, c, x));
                        }
                        Destination::Color(i, c) => {
                            if !Unit::Weight.accepts(x) || w != 1. {
                                return Err(Status::error("INVALID_SLOT_COLOR", id));
                            }
                            rig.colors.push((i, c, x));
                        }
                        Destination::Scene | Destination::Part(_) => return Err(missing(id)),
                        Destination::Opacity => *opacity = mode.apply(*opacity, x, w),
                        Destination::Mesh(i, c) => {
                            let y = mode.apply(c.get(meshes[i]), x, w);
                            c.set(&mut meshes[i], y);
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use playback::TableAxis;

    fn program(second: Source) -> Script {
        let axis = TableAxis {
            keys: vec![0., 1.],
            epsilon: None,
        };
        Script {
            statements: vec![Statement::Read(Port {
                id: "cell".into(),
                inputs: vec![Source::Time, second],
                op: Operator::Table {
                    axes: vec![axis.clone(), axis],
                    values: vec![0., 1., 2., 3.],
                    exact: true,
                },
            })],
        }
    }
    #[test]
    fn table_axes_interpolate_in_declaration_order_and_clear_inactive_ports() {
        let script = program(Source::Constant(0.25));
        let plan = Plan::bind(&script, &HashMap::new(), &HashMap::new(), &HashMap::new()).unwrap();
        let mut ports = vec![];
        let mut selection = crate::grid::Selection::default();
        for (t, expected) in [(0.5, Some(1.)), (1.25, None), (0., Some(0.5))] {
            plan.execute(
                &script,
                t,
                1.,
                &[],
                &mut [],
                None,
                &mut ports,
                &mut selection,
                &mut RigWrites::default(),
                &mut [],
                &mut 1.,
                None,
            )
            .unwrap();
            assert_eq!(ports, [expected]);
        }
    }
    #[test]
    fn slider_reads_only_the_dependencies_of_requested_exports() {
        let mut script = program(Source::Constant(0.25));
        script.statements.push(Statement::Write {
            id: "unused".into(),
            target: PropertyKey::Parameter {
                parameter: "control".into(),
            },
            mode: MixMode::Override,
            source: Source::Output("cell".into()),
            weight: Source::Constant(1.),
        });
        for (id, input) in [
            ("mapped", Source::Time),
            ("position", Source::Output("mapped".into())),
        ] {
            script.statements.push(Statement::Read(Port {
                id: id.into(),
                inputs: vec![input],
                op: Operator::Pass,
            }));
        }
        script.statements.push(Statement::Write {
            id: "visible".into(),
            target: PropertyKey::Bone {
                bone: "lid".into(),
                channel: zipzi_contract::skeleton::BoneChannel::Rotation,
            },
            mode: MixMode::Override,
            source: Source::Output("position".into()),
            weight: Source::Constant(1.),
        });
        let plan = Plan::bind(
            &script,
            &[("control".into(), 0)].into(),
            &[("lid".into(), 0)].into(),
            &HashMap::new(),
        )
        .unwrap();
        let mask = demand(&script, |k| matches!(k, PropertyKey::Bone { .. }));
        let mut ports = vec![];
        let mut writes = RigWrites::default();
        let mut values = [0.7];
        plan.execute(
            &script,
            0.25,
            1.,
            &[],
            &mut values,
            None,
            &mut ports,
            &mut Default::default(),
            &mut writes,
            &mut [],
            &mut 1.,
            Some(&mask),
        )
        .unwrap();
        assert_eq!(values, [0.7]);
        assert_eq!(ports, [None, Some(0.25), Some(0.25)]);
        assert_eq!(writes.steps.scalars[0].2, 0.25);
    }

    #[test]
    fn invalid_port_reference_and_truncated_table_fail_before_execution() {
        let reject = |s: &Script| {
            assert!(Plan::bind(s, &HashMap::new(), &HashMap::new(), &HashMap::new()).is_err())
        };
        reject(&program(Source::Output("cell".into())));
        let mut script = program(Source::Time);
        let Statement::Read(Port {
            op: Operator::Table { values, .. },
            ..
        }) = &mut script.statements[0]
        else {
            unreachable!()
        };
        values.pop();
        reject(&script);
    }
}
