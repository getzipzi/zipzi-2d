//! Resolve ordinary membership by occurrence. Two uses of the same definition
//! can have distinct parameter mappings and entirely different destinations.
use super::*;
use crate::document::MeshAppearanceChannel as Channel;
use crate::{Appearance, Vec2};
use std::sync::Arc;

pub const POSITIONS: &str = "positions";
pub const ORDER: &str = "order";
pub const COMPONENTS: [&str; 7] = [
    "opacity",
    "multiply_r",
    "multiply_g",
    "multiply_b",
    "screen_r",
    "screen_g",
    "screen_b",
];

/// Property to local port. Only the group has a domain, and it can outlive
/// all of its member applications.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PropertyPorts(pub BTreeMap<String, String>);

impl PropertyPorts {
    pub fn all() -> Self {
        Self(
            std::iter::once(POSITIONS)
                .chain(COMPONENTS)
                .chain([ORDER])
                .map(|p| (p.into(), p.into()))
                .collect(),
        )
    }
    pub fn group_edges(&self, group: &Application) -> Vec<(Export, Application)> {
        match &group.target {
            Target::MeshDomain { mesh_id } => self.edges(&group.id, mesh_id).collect(),
            Target::ShapeDomain { target, .. } => {
                let samples = ShapeSamples::empty(target.clone(), false);
                self.0
                    .iter()
                    .map(|(field, port)| {
                        let id = format!("{}/{}", group.id, field);
                        let key = samples.property(field).expect("validated property port");
                        (
                            Export {
                                id: id.clone(),
                                call_id: group.id.clone(),
                                output_id: port.clone(),
                            },
                            Application {
                                id: id.clone(),
                                output_id: id,
                                weight: None,
                                target: Target::Property {
                                    key,
                                    contribution: Contribution::Absolute,
                                },
                            },
                        )
                    })
                    .collect()
            }
            _ => unreachable!("a table group always exposes its domain"),
        }
    }
    pub fn edges<'a>(
        &'a self,
        binding: &'a str,
        mesh: &'a str,
    ) -> impl Iterator<Item = (Export, Application)> + 'a {
        self.0.iter().map(move |(field, port)| {
            let id = format!("{binding}/{field}");
            let mesh = mesh.to_owned();
            let key = match field.as_str() {
                POSITIONS => PropertyKey::MeshGeometry { mesh },
                ORDER => PropertyKey::MeshOrder { mesh },
                _ => PropertyKey::MeshAppearance {
                    mesh,
                    channel: Channel::ALL[COMPONENTS.iter().position(|p| p == field).unwrap()],
                },
            };
            (
                Export {
                    id: id.clone(),
                    call_id: binding.into(),
                    output_id: port.clone(),
                },
                Application {
                    id: id.clone(),
                    output_id: id,
                    weight: None,
                    target: Target::Property {
                        key,
                        contribution: Contribution::Absolute,
                    },
                },
            )
        })
    }
    pub fn columns<'a>(&self, table: &'a SampleTable) -> MeshColumns<'a> {
        let at = |field: &str| table.outputs.get(self.0.get(field)?);
        MeshColumns {
            positions: match at(POSITIONS) {
                Some(Column::Positions { values, .. }) => Some(values),
                _ => None,
            },
            order: match at(ORDER) {
                Some(Column::OptionalOrder { values }) => Some(values),
                _ => None,
            },
            components: COMPONENTS.map(|key| match at(key) {
                Some(Column::Scalar { values, .. }) => Some(&values[..]),
                _ => None,
            }),
        }
    }
}

#[derive(Clone, Copy)]
pub struct MeshColumns<'a> {
    pub positions: Option<&'a [Arc<Vec<Vec2>>]>,
    pub components: [Option<&'a [f32]>; 7],
    pub order: Option<&'a [Option<f32>]>,
}

impl MeshColumns<'_> {
    pub fn appearance(&self, i: usize, mut base: Appearance) -> Appearance {
        for (ch, values) in Channel::ALL.into_iter().zip(self.components) {
            if let Some(v) = values {
                ch.set(&mut base, v[i]);
            }
        }
        base
    }
}

pub(crate) fn validate_mesh_column(
    table: &SampleTable,
    port: &str,
    key: &PropertyKey,
    mesh: &Mesh,
) -> Result<(), Status> {
    match (key, table.outputs.get(port)) {
        (PropertyKey::MeshGeometry { .. }, Some(Column::Positions { vertex_ids, .. })) => {
            if **vertex_ids != mesh.vertex_ids {
                return Err(Status::error("INCOMPATIBLE_MESH_LAYOUT", &mesh.id));
            }
        }
        (
            PropertyKey::MeshAppearance { channel, .. },
            Some(Column::Scalar {
                unit: Unit::Ratio,
                values,
            }),
        ) => {
            if values
                .iter()
                .any(|&v| v < 0. || (*channel != Channel::Opacity && v > 1.))
            {
                return Err(Status::error("INVALID_APPEARANCE", port));
            }
        }
        (PropertyKey::MeshOrder { .. }, Some(Column::OptionalOrder { .. })) => {}
        _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", port)),
    }
    Ok(())
}

pub(crate) struct ShapeRoute<'a> {
    pub path: Vec<&'a Call>,
    pub ports: PropertyPorts,
}

pub(crate) fn property_groups<'a>(
    graph: &'a FunctionGraph,
    instance: &Instance,
) -> Result<HashMap<String, ShapeRoute<'a>>, Status> {
    let mut groups = HashMap::new();
    let mut members = HashMap::<_, PropertyPorts>::new();
    let mut routes = HashMap::new();
    let mut edges = HashMap::new();
    for app in &instance.applications {
        let (mesh, field) = match &app.target {
            Target::MeshDomain { mesh_id } => (mesh_id.as_str(), None),
            Target::ShapeDomain { target, .. } => (target.as_str(), None),
            Target::Property {
                key,
                contribution: Contribution::Absolute,
            } => match key {
                PropertyKey::MeshAppearance { mesh, channel } => {
                    (mesh.as_str(), Some(COMPONENTS[*channel as usize]))
                }
                PropertyKey::MeshOrder { mesh } => (mesh.as_str(), Some(ORDER)),
                PropertyKey::MeshGeometry { mesh } => (mesh.as_str(), Some(POSITIONS)),
                _ if key.shape_field().is_some() => (key.object().unwrap(), key.shape_field()),
                _ => continue,
            },
            _ => continue,
        };
        let mut path = Vec::new();
        let mut owner = instance.function_id.as_str();
        let mut output = app.output_id.as_str();
        let invalid = || Status::error("MISSING_FUNCTION_OUTPUT", &app.id);
        loop {
            let Some(FunctionDef::Composite(c)) = graph.functions.get(owner) else {
                return Err(invalid());
            };
            if path.len() >= MAX_CALL_DEPTH {
                return Err(Status::error("FUNCTION_DEPTH", &app.id));
            }
            let (exports, calls) = edges.entry(owner).or_insert_with(|| {
                (
                    c.outputs
                        .iter()
                        .map(|e| (e.id.as_str(), e))
                        .collect::<HashMap<_, _>>(),
                    c.calls
                        .iter()
                        .map(|c| (c.id.as_str(), c))
                        .collect::<HashMap<_, _>>(),
                )
            });
            let e = exports.get(output).ok_or_else(invalid)?;
            let call = *calls.get(e.call_id.as_str()).ok_or_else(invalid)?;
            path.push(call);
            owner = &call.function_id;
            output = &e.output_id;
            match graph.functions.get(owner) {
                Some(FunctionDef::Composite(_)) => continue,
                Some(FunctionDef::Table(_)) => break,
                _ if field.is_some() => break,
                _ => return Err(invalid()),
            }
        }
        if !matches!(graph.functions.get(owner),Some(FunctionDef::Table(t)) if t.sampling==Sampling::Ordinary)
        {
            continue;
        }
        let use_id = (mesh, path.iter().map(|c| c.id.as_str()).collect::<Vec<_>>());
        if let Some(field) = field {
            members
                .entry(use_id)
                .or_default()
                .0
                .insert(field.into(), output.into());
        } else {
            routes.insert(app.id.clone(), (use_id, path));
        }
    }
    for (id, (key, path)) in routes {
        groups.insert(
            id,
            ShapeRoute {
                path,
                ports: members.remove(&key).unwrap_or_default(),
            },
        );
    }
    Ok(groups)
}
