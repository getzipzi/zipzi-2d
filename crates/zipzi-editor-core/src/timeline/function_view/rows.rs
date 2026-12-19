//! Structural rows are cached per parameter and committed revision. Cursor
//! values, selection and gesture state are resolved separately on each read.
use super::*;
use crate::timeline::{ParameterSources, parameter_preview, parameter_sources, shared, steps};
use zipzi_core::function::{Application, OutputReaders};
use zipzi_core::state::DocumentState;

impl GridRows {
    pub(super) fn build(
        snapshot: &crate::DocumentView,
        parameter: &str,
        revision: u64,
    ) -> Option<Self> {
        let model = snapshot.model();
        let index = snapshot.object_index();
        let index = index.as_ref();
        let readers = model
            .function_program()
            .map(|p| p.output_readers())
            .unwrap_or_default();
        let mut columns = MeshColumns::collect(model, index, &readers)?;
        let mut rows = columns.ordinary_rows(model, index, parameter);
        let sources = parameter_sources(model, Some(parameter), &readers);
        let independent = columns.independent_rows(model, index, parameter, &sources, &rows)?;
        rows.extend(independent);
        let mut by_target = HashMap::<ObjectRef, Vec<usize>>::new();
        for (index, row) in rows.iter().enumerate() {
            by_target.entry(row.target.clone()).or_default().push(index);
        }
        Some(Self {
            groups: parameter_preview::groups(index, &sources.properties, &rows),
            shared: shared::rows(model, index, &rows, parameter).into(),
            properties: sources.properties.into(),
            other_bone_curves: Arc::new(sources.other_bone_curves),
            revision,
            rows: rows.into(),
            by_target,
        })
    }
}

#[derive(Default)]
struct MeshColumns<'a> {
    applications: HashMap<&'a str, &'a Application>,
    members: HashMap<String, Vec<ShapeMember>>,
    layout_impact: HashMap<&'a str, Option<Arc<str>>>,
    rejoinable: HashSet<&'a str>,
}

impl<'a> MeshColumns<'a> {
    fn collect(
        model: &'a DocumentState,
        index: &crate::ObjectIndex,
        readers: &OutputReaders<'_>,
    ) -> Option<Self> {
        let mut columns = Self::default();
        if let Some(program) = model.function_program() {
            let apps = &program.instances()[CHARACTER_INSTANCE].applications;
            columns.applications = apps
                .iter()
                .map(|a| (a.id.as_str(), a))
                .collect::<HashMap<_, _>>();
            // The domain and the group's members are local. Describe
            // additional readers once per layout, including hidden rows.
            for id in model.binding_order() {
                let group = model.mesh_shape(id)?;
                let def = &group.call.function_id;
                columns.layout_impact.entry(def).or_insert_with(|| {
                    describe_shared_layout(
                        index,
                        &columns.applications,
                        readers.consumers(def, None),
                        group.ports.0.len(),
                    )
                });
            }
            for app in apps {
                let Some(key) = app.target.mesh_absolute() else {
                    continue;
                };
                let Some(mesh) = key.object() else { continue };
                let Some(group) = model.mesh_shape_for_target(mesh) else {
                    continue;
                };
                let (path, leaf, port) = program
                    .output_source(CHARACTER_INSTANCE, &app.output_id)
                    .ok()?;
                let Some(domain) = columns.applications.get(group.application.id.as_str()) else {
                    continue;
                };
                if leaf != group.call.function_id {
                    if program.can_rejoin_column(readers, app, domain) {
                        columns.rejoinable.insert(app.id.as_str());
                    }
                    continue;
                }
                if path
                    != program
                        .output_path(CHARACTER_INSTANCE, &domain.output_id)
                        .ok()?
                {
                    continue;
                }
                let Some((_, label)) = mesh_field(key) else {
                    continue;
                };
                columns
                    .members
                    .entry(group.application.id.clone())
                    .or_default()
                    .push(ShapeMember {
                        label: label.into(),
                        application: app.id.clone(),
                        property: key.clone(),
                        output: port.into(),
                        shared: !readers.private_to(leaf, port, CHARACTER_INSTANCE, &app.id),
                    });
            }
        }

        Some(columns)
    }

    fn ordinary_rows(
        &mut self,
        model: &DocumentState,
        index: &crate::ObjectIndex,
        parameter: &str,
    ) -> Vec<GridRow> {
        index
            .bindings
            .iter()
            .filter_map(|binding| {
                let id = &binding.reference.id;
                let source = OrdinaryGridSource::resolve(model, &binding.reference, None)?;
                if !source
                    .call
                    .arguments
                    .values()
                    .any(|p| p.input() == Some(parameter))
                {
                    return None;
                }
                // The native projection preserves the grid for its owning
                // tools. A remapped or fixed input isn't that grid's axis.
                let mut extracted = false;
                if let Some(program) = model.function_program() {
                    let domain = self.applications.get(id.as_str())?;
                    let path = program
                        .output_path(CHARACTER_INSTANCE, &domain.output_id)
                        .ok()?;
                    if path.len() > 1 {
                        extracted = true;
                        let edge = model
                            .function_calls(CHARACTER_INSTANCE)
                            .find(|a| a.id == path[0])?;
                        if source
                            .call
                            .arguments
                            .values()
                            .filter_map(|a| a.input())
                            .any(|p| edge.arguments.get(p).and_then(|v| v.input()) != Some(p))
                        {
                            return None;
                        }
                    }
                }
                let axes: Vec<_> = binding
                    .axes
                    .iter()
                    .filter(|a| !a.parameter_id.is_empty())
                    .cloned()
                    .collect();
                let horizontal = axes.iter().position(|a| a.parameter_id == parameter)?;
                let mut children = self.members.remove(id).unwrap_or_default();
                if model.function_program().is_none()
                    && let Some(shape) = model.mesh_shape(id)
                {
                    for (e, a) in shape.ports.edges(id, &binding.target.id) {
                        let key = a.target.property_key()?;
                        let Some((_, label)) = mesh_field(&key) else {
                            continue;
                        };
                        children.push(ShapeMember {
                            application: a.id,
                            label: label.into(),
                            property: key,
                            shared: shape
                                .ports
                                .0
                                .values()
                                .filter(|v| **v == e.output_id)
                                .count()
                                > 1,
                            output: e.output_id,
                        });
                    }
                }
                children.sort_by_key(|m| match &m.property {
                    zipzi_core::function::PropertyKey::MeshAppearance { channel, .. } => {
                        *channel as usize
                    }
                    zipzi_core::function::PropertyKey::MeshGeometry { .. } => 7,
                    _ => 8,
                });
                if matches!(
                    binding.target.kind,
                    ObjectKind::Part | ObjectKind::Glue | ObjectKind::Deformer
                ) {
                    for property in model.scene_fields(&binding.target.id) {
                        let label = property
                            .scene_scalar()
                            .map_or("Control points", |f| f.label);
                        children.push(ShapeMember {
                            property,
                            label: label.into(),
                            application: id.clone(),
                            output: source.output.to_owned(),
                            shared: extracted,
                        });
                    }
                }
                Some(GridRow {
                    can_rejoin: false,
                    layout_impact: self
                        .layout_impact
                        .get(source.call.function_id.as_str())
                        .cloned()
                        .flatten(),
                    members: children,
                    target: binding.target.clone(),
                    label: if binding.target.kind == ObjectKind::Glue {
                        format!("{} · Strength", index.name(&binding.target))
                    } else {
                        index.name(&binding.target).to_owned()
                    },
                    binding: id.clone(),
                    kind: ParameterGridKind::Ordinary,
                    extracted,
                    call: source.call.id.clone(),
                    definition: source.call.function_id.clone(),
                    output: source.output.to_owned(),
                    axes,
                    horizontal,
                    size: source.size,
                })
            })
            .collect()
    }

    fn independent_rows(
        &self,
        model: &DocumentState,
        index: &crate::ObjectIndex,
        parameter: &str,
        sources: &ParameterSources<'_>,
        ordinary: &[GridRow],
    ) -> Option<Vec<GridRow>> {
        let mut rows = Vec::new();
        let Some(program) = model.function_program() else {
            return Some(rows);
        };
        use zipzi_core::function::FunctionDef;
        // A normal shape call can also feed an independent property.
        // Such calls live in the assembled root, outside the extra wiring.
        let FunctionDef::Composite(root) = program.definition(CHARACTER_INSTANCE)? else {
            return None;
        };
        let calls = root
            .calls
            .iter()
            .map(|call| (&call.id, call))
            .collect::<HashMap<_, _>>();
        let members = ordinary
            .iter()
            .flat_map(|row| row.members.iter().map(|m| m.application.as_str()))
            .collect::<HashSet<_>>();
        for app in model.function_applications(CHARACTER_INSTANCE) {
            if let Some(property) = app.target.selection() {
                let path = program
                    .output_path(CHARACTER_INSTANCE, &app.output_id)
                    .ok()?;
                let [id] = path.as_slice() else { continue };
                let call = *calls.get(id)?;
                if !matches!(
                    model.function_definition(&call.function_id),
                    Some(FunctionDef::Steps(_))
                ) {
                    continue;
                }
                if let Some(row) = steps::row(
                    model,
                    property,
                    &app.id,
                    call,
                    parameter,
                    sources.local_applications.contains(app.id.as_str()),
                ) {
                    rows.push(row);
                }
                continue;
            }
            use zipzi_core::function::PropertyKey as K;
            let column = if let Some(key) = app.target.mesh_absolute() {
                if members.contains(app.id.as_str()) {
                    continue;
                }
                Some(key)
            } else {
                None
            };
            let Some(mesh) = column
                .and_then(K::object)
                .or_else(|| app.mesh_deform())
                .or_else(|| app.mesh_appearance().map(|(mesh, _)| mesh))
            else {
                continue;
            };
            let (path, leaf, output) = program
                .output_source(CHARACTER_INSTANCE, &app.output_id)
                .ok()?;
            let [id] = path.as_slice() else { continue };
            let call = *calls.get(id)?;
            let Some(FunctionDef::Table(table)) = program.definition(leaf) else {
                continue;
            };
            let (kind, size, label) = if let Some(key) = column {
                let Some((_, label)) = mesh_field(key) else {
                    continue;
                };
                let channel = match key {
                    K::MeshAppearance { channel, .. } => Some(*channel),
                    _ => None,
                };
                (
                    ParameterGridKind::Column(channel),
                    table.outputs[output].cells(),
                    label.to_owned(),
                )
            } else if let Some((_, channel)) = app.mesh_appearance() {
                (
                    ParameterGridKind::Appearance(channel),
                    table.scalar(output)?.1.len(),
                    format!("Δ {}", channel.label()),
                )
            } else {
                (
                    ParameterGridKind::Deform,
                    table.offsets(output)?.len(),
                    "Deform".into(),
                )
            };
            let Some(axes) = table
                .axes
                .iter()
                .filter(|a| !a.unassigned)
                .map(|a| {
                    Some(BindingAxis {
                        id: a.id.clone(),
                        parameter_id: call.arguments.get(&a.id)?.input()?.into(),
                        samples: a.samples.clone(),
                        keys: a.samples.iter().map(|s| s.value).collect(),
                    })
                })
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let Some(horizontal) = axes.iter().position(|a| a.parameter_id == parameter) else {
                continue;
            };
            let target = ObjectRef::new(ObjectKind::Mesh, mesh);
            rows.push(GridRow {
                members: vec![],
                layout_impact: None,
                label: format!("{} · {}", index.name(&target), label),
                target,
                binding: app.id.clone(),
                kind,
                can_rejoin: self.rejoinable.contains(app.id.as_str()),
                extracted: !sources.local_applications.contains(app.id.as_str())
                    || (column.is_none()
                        && table.sampling == zipzi_core::function::Sampling::Ordinary),
                call: id.clone(),
                definition: call.function_id.clone(),
                output: output.into(),
                axes,
                horizontal,
                size,
            });
        }

        Some(rows)
    }
}

fn mesh_field(key: &zipzi_core::function::PropertyKey) -> Option<(&str, &'static str)> {
    use zipzi_core::function::PropertyKey as K;
    Some(match key {
        K::MeshAppearance { mesh, channel } => (mesh, channel.label()),
        K::MeshGeometry { mesh } => (mesh, "Positions"),
        K::MeshOrder { mesh } => (mesh, "Draw order"),
        _ => return None,
    })
}

fn describe_shared_layout(
    index: &crate::ObjectIndex,
    apps: &HashMap<&str, &zipzi_core::function::Application>,
    uses: Vec<zipzi_core::function::Reader<'_>>,
    members: usize,
) -> Option<Arc<str>> {
    use zipzi_core::function::{Reader, Target};
    if uses.len() <= members + 1 {
        return None;
    }
    let mut names = BTreeMap::<&str, Vec<_>>::new();
    let mut labels = Vec::new();
    for reader in uses {
        let Reader::Application {
            instance: CHARACTER_INSTANCE,
            application,
        } = reader
        else {
            labels.push(format!("{reader:?}"));
            continue;
        };
        match &apps[application].target {
            Target::MeshDomain { mesh_id } => {
                names.entry(mesh_id).or_default();
            }
            Target::Property { key, .. } if let Some((mesh, field)) = mesh_field(key) => {
                names.entry(mesh).or_default().push(field);
            }
            target => labels.push(format!("{application} · {target:?}")),
        }
    }
    for (mesh, mut fields) in names {
        fields.sort();
        let target = ObjectRef::new(ObjectKind::Mesh, mesh);
        let name = index.name(&target);
        labels.push(if fields.is_empty() {
            name.to_owned()
        } else {
            format!("{name} · {}", fields.join(", "))
        });
    }
    labels.sort();
    Some(labels.join(" · ").into())
}
