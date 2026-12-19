//! Trace an application from its actual output port. Forwarding through a
//! composite preserves the sampled axis. Arithmetic after a source sample
//! preserves its location for navigation, not for local key editing.
use super::*;
use crate::TimelineChannelId;
use zipzi_core::function::{
    Argument, CHARACTER_INSTANCE as ROOT, Call, FunctionDef, FunctionProgram, PropertyKey as P,
    StepTrack, Target,
};

struct Calls<'a> {
    model: &'a DocumentState,
    program: &'a FunctionProgram,
    root: HashMap<&'a str, &'a Call>,
}

impl<'a> Calls<'a> {
    fn call(&self, path: &[&'a Call], id: &str) -> Option<&'a Call> {
        let Some(parent) = path.last() else {
            return self.root.get(id).copied();
        };
        let FunctionDef::Composite(body) = self.program.definition(&parent.function_id)? else {
            return None;
        };
        body.calls.iter().find(|call| call.id == id)
    }

    fn trace(
        &self,
        first: &'a Call,
        port: &'a str,
        mut visit: impl FnMut(&'a str, Option<Vec<f32>>, bool, Option<(&'a str, &'a str)>),
    ) {
        let mut pending = vec![(vec![first], port, true)];
        let mut seen = HashSet::new();
        while let Some((mut path, port, direct)) = pending.pop() {
            let Some(call) = path.last().copied() else {
                continue;
            };
            if !seen.insert((path.iter().map(|c| &c.id).collect::<Vec<_>>(), port, direct)) {
                continue;
            }
            let Some(def) = self.program.definition(&call.function_id) else {
                continue;
            };
            if let FunctionDef::Composite(body) = def {
                if let Some(edge) = body.outputs.iter().find(|e| e.id == port)
                    && let Some(child) = self.call(&path, &edge.call_id)
                {
                    path.push(child);
                    pending.push((path, &edge.output_id, direct));
                }
                continue;
            }
            for (formal, arg) in &call.arguments {
                let mut arg = arg;
                let mut parents = &path[..path.len() - 1];
                let mut owner = None;
                while let (Argument::Input(input), Some((parent, rest))) =
                    (arg, parents.split_last())
                {
                    let Some(value) = parent.arguments.get(input) else {
                        break;
                    };
                    // Only follow unchanged input coordinates to the closest
                    // named definition. Never project a remapped time as an axis key.
                    if owner.is_none()
                        && self
                            .model
                            .function_catalog()
                            .contains_key(&parent.function_id)
                    {
                        owner = Some((parent.function_id.as_str(), input.as_str()));
                    }
                    arg = value;
                    parents = rest;
                }
                match arg {
                    Argument::Output { call_id, output_id } => {
                        if let Some(producer) = self.call(parents, call_id) {
                            let mut next = parents.to_vec();
                            next.push(producer);
                            pending.push((next, output_id, false));
                        }
                    }
                    Argument::Input(axis) if parents.is_empty() => {
                        let samples = if direct || owner.is_some() {
                            match def {
                                FunctionDef::Curve(curve)
                                    if formal == &curve.input_id && curve.signature.is_some() =>
                                {
                                    Some(
                                        std::iter::once(curve.initial.time)
                                            .chain(curve.segments.iter().map(|s| s.end.time))
                                            .collect(),
                                    )
                                }
                                FunctionDef::Steps(track) if formal == StepTrack::INPUT => {
                                    Some(track.keys.iter().map(|k| k.coordinate).collect())
                                }
                                FunctionDef::Table(t) => t
                                    .axes
                                    .iter()
                                    .find(|a| !a.unassigned && a.id == *formal)
                                    .map(|a| a.samples.iter().map(|s| s.value).collect()),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        // Direct sampled layouts still own editable keys and paired-pad cells.
                        if direct && matches!(def, FunctionDef::Table(_) | FunctionDef::Steps(_)) {
                            owner = None;
                        }
                        visit(axis, samples, direct, owner);
                    }
                    _ => {}
                }
            }
        }
    }
}

pub(super) fn target(model: &DocumentState, key: &P) -> Option<ObjectRef> {
    match key {
        P::ModelOpacity => Some(ObjectRef::new(K::Document, model.id())),
        _ => TimelineChannelId::Property(key.clone()).object(),
    }
}

impl Builder {
    pub(super) fn functions(
        &mut self,
        model: &DocumentState,
        objects: &ObjectIndex,
        wired: &HashMap<&str, &str>,
    ) {
        let Some(program) = model.function_program() else {
            return;
        };
        let Some(FunctionDef::Composite(body)) = program.definition(ROOT) else {
            return;
        };
        let calls = Calls {
            model,
            program,
            root: body.calls.iter().map(|c| (c.id.as_str(), c)).collect(),
        };
        let outputs = body
            .outputs
            .iter()
            .map(|e| (e.id.as_str(), e))
            .collect::<HashMap<_, _>>();
        let properties = crate::timeline::parameter_sources(model, None, &program.output_readers());
        let scalars = properties
            .properties
            .iter()
            .map(|p| (p.application.as_str(), p))
            .collect::<HashMap<_, _>>();
        for app in model.function_applications(ROOT) {
            let target = match &app.target {
                Target::MeshDomain { mesh_id } => Some(ObjectRef::new(K::Mesh, mesh_id)),
                Target::Property {
                    key: P::PartOpacity { part },
                    ..
                } => Some(model.real_parameter_for_part(part).map_or_else(
                    || ObjectRef::new(K::Part, part),
                    |p| ObjectRef::new(K::Parameter, &p.id),
                )),
                Target::Property { key, .. } => target(model, key),
                _ => None,
            };
            let Some(target) = target else {
                continue;
            };
            let Some(export) = outputs.get(app.output_id.as_str()) else {
                continue;
            };
            let Some(first) = calls.call(&[], &export.call_id) else {
                continue;
            };
            let scalar = scalars.get(app.id.as_str());
            let row = scalar.map_or_else(|| ParameterRowId::Grid(app.id.clone()), |s| s.id());
            let name = objects.name(&target);
            let label = if let Some(s) = scalar {
                s.property.name.clone()
            } else if let Target::Property { key, .. } = &app.target {
                match key {
                    P::Selection { member } => {
                        crate::timeline::step_label(model, member).unwrap_or_default()
                    }
                    P::MeshGeometry { .. } if app.target.mesh_absolute().is_some() => {
                        format!("{name} · Positions")
                    }
                    P::MeshGeometry { .. } => format!("{name} · Deform"),
                    P::MeshOrder { .. } => format!("{name} · Draw order"),
                    P::MeshAppearance { channel, .. } => format!(
                        "{name} · {}{}",
                        if app.target.mesh_absolute().is_some() {
                            ""
                        } else {
                            "Δ "
                        },
                        channel.label()
                    ),
                    _ => name.into(),
                }
            } else {
                name.into()
            };
            // A column still owned by the ordinary layout inherits that
            // row identity. An isolated column has its own application ID.
            let grouped = app.target.mesh_absolute().is_some()
                && model
                    .mesh_shape_for_target(&target.id)
                    .is_some_and(|group| {
                        let domain = wired
                            .get(target.id.as_str())
                            .copied()
                            .unwrap_or(&group.application.output_id);
                        program.output_path(ROOT, domain).is_ok_and(|path| {
                            program.output_path(ROOT, &app.output_id).ok() == Some(path)
                        })
                    });
            let mut project = |call, port, row, label: &str| {
                let source = self.source(target.clone(), row);
                calls.trace(call, port, |axis, samples, direct, owner| {
                    if let (Some((definition, input)), Some(values)) = (owner, &samples)
                        && let Some(visual) = self.visuals.get_mut(axis)
                        && let Some(FunctionDef::Composite(body)) = program.definition(definition)
                        && let Some(pin) = body
                            .inputs
                            .iter()
                            .find(|p| p.id == input && p.domain.is_axis())
                        && let Some(parameter) = model.parameter(axis)
                    {
                        let sources = &mut visual.function_sources;
                        let index = sources
                            .iter()
                            .position(|s| s.definition == definition && s.input == input)
                            .unwrap_or_else(|| {
                                let name = &model.function_catalog()[definition].name;
                                sources.push(FunctionKeySource {
                                    definition: definition.into(),
                                    input: input.into(),
                                    label: format!("{name} · {input}"),
                                    values: vec![],
                                    targets: vec![],
                                });
                                sources.len() - 1
                            });
                        let entry = &mut sources[index];
                        for &v in values {
                            if pin.domain.contains(v)
                                && (parameter.minimum..=parameter.maximum).contains(&v)
                                && !entry.values.contains(&v)
                            {
                                entry.values.push(v);
                            }
                        }
                        if !entry.targets.iter().any(|t| t == label) {
                            entry.targets.push(label.to_owned());
                        }
                    }
                    if let Some(values) = samples.filter(|_| direct) {
                        // Keep the direct dependency for selection, but the keys
                        // of a library function must only be edited at their source.
                        let values = if owner.is_some() { vec![] } else { values };
                        self.axis(source, axis, values, label, None);
                    } else if self.visuals.contains_key(axis) {
                        self.axes
                            .entry(axis.into())
                            .or_default()
                            .computed_rows
                            .push(source);
                        self.computed
                            .entry(axis.into())
                            .or_default()
                            .push(target.clone());
                    }
                });
            };
            if !grouped {
                project(first, export.output_id.as_str(), Some(row.clone()), &label);
            }
            let weight = format!("{label} · Weight");
            match app.weight() {
                Some(Argument::Input(axis)) => {
                    let source = self.source(target, Some(row));
                    self.axis(source, axis, [], &weight, None);
                }
                Some(Argument::Output { call_id, output_id }) => {
                    if let Some(call) = calls.call(&[], call_id) {
                        project(call, output_id, Some(row), &weight);
                    }
                }
                _ => {}
            }
        }
    }
}
