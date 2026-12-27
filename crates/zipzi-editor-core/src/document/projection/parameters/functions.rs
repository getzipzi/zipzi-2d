//! Trace an application from its actual output port. Forwarding through a
//! composite preserves the sampled axis. Arithmetic after a source sample
//! preserves its location for navigation, not for local key editing.
use super::*;
use crate::TimelineChannelId;
use zipzi_core::function::{
    Argument, CHARACTER_INSTANCE as ROOT, FunctionDef, PropertyKey as P, StepTarget, Target,
};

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
        let properties = crate::timeline::parameter_sources(model, None, &program.output_readers());
        let scalars = properties
            .properties
            .iter()
            .map(|p| (p.application.as_str(), p))
            .collect::<HashMap<_, _>>();
        for app in model.function_applications(ROOT) {
            let target = match &app.target {
                Target::MeshDomain { mesh_id } => Some(ObjectRef::new(K::Mesh, mesh_id)),
                Target::ShapeDomain { target, .. } => Some(ObjectRef::from_parent(target)),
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
            let Ok((first, port)) = program.output_call(ROOT, &app.output_id) else {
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
            let grouped = app
                .target
                .table_property()
                .and_then(|key| model.property_group(key))
                .is_some_and(|group| {
                    let domain = wired
                        .get(group.application.id.as_str())
                        .copied()
                        .unwrap_or(&group.application.output_id);
                    matches!(
                        program.shared_output_ports(ROOT, domain, &app.output_id),
                        Ok(Some(_))
                    )
                });
            let sequence = matches!(app.target.selection(), Some(StepTarget::Sequence { .. }));
            let mut project = |call, port, row, label: &str| {
                let source = self.source(target.clone(), row);
                crate::timeline::trace_inputs(model, program, ROOT, call, port, |input| {
                    let (axis, direct, owner) = (input.axis, input.direct, input.owner);
                    // Keep imported dependencies visible without exposing editable diamonds.
                    let imported =
                        matches!(input.definition, FunctionDef::Curve(c) if c.signature.is_none());
                    let samples = if !sequence && !imported && (direct || owner.is_some()) {
                        input.samples()
                    } else {
                        None
                    };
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
                project(first, port, Some(row.clone()), &label);
            }
            let weight = format!("{label} · Weight");
            match app.weight() {
                Some(Argument::Input(axis)) => {
                    let source = self.source(target, Some(row));
                    self.axis(source, axis, [], &weight, None);
                }
                Some(Argument::Output { call_id, output_id }) => {
                    if let Some(call) = program.call(ROOT, call_id) {
                        project(call, output_id, Some(row), &weight);
                    }
                }
                _ => {}
            }
        }
    }
}
