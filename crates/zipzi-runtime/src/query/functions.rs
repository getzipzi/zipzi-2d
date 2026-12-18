//! Read the same definitions and resolved values from a Draft or a publication.
use super::*;
use zipzi_contract::kernel_wire::FunctionCallAddress;
use zipzi_core::function::{
    Application, Argument, Call, FunctionDef, FunctionProgram, Instance, StageBinding,
};

pub(super) fn page<T: Serialize>(
    records: impl Iterator<Item = T>,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    if !(1..=256).contains(&limit) {
        return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
    }
    let mut records = records.skip(offset);
    let rows: Vec<_> = records.by_ref().take(limit).collect();
    let next = records.next().map(|_| offset + rows.len());
    Ok(json!({"records":bounded(&rows,remaining)?,"next_offset":next}))
}

pub(super) fn catalog(
    s: &DocumentState,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    #[derive(Serialize)]
    struct Entry<'a> {
        definition: &'a str,
        name: &'a str,
        instance_count: usize,
        reusable: bool,
    }
    let program = s.function_snapshot()?;
    let mut counts = std::collections::HashMap::new();
    for (id, i) in program.instances() {
        let entry = counts.entry(&i.function_id).or_insert((0, id));
        entry.0 += 1;
    }
    let entries = program.graph().functions.iter().filter_map(|(id, d)| {
        if !matches!(d, FunctionDef::Composite(_)) {
            return None;
        }
        let count = counts.get(id);
        // A host name can only label a definition when there is one unambiguous root.
        let root = count.filter(|(n, _)| *n == 1).map(|(_, id)| id.as_str());
        let template = s.function_catalog().get(id);
        let motion = root.and_then(|m| s.motion_source(m));
        let name = template
            .map(|t| &t.name)
            .or_else(|| motion.map(|m| &m.name))
            .or_else(|| {
                s.expression(root?.strip_prefix("expression/")?)
                    .map(|e| &e.name)
            })
            .unwrap_or(id);
        Some(Entry {
            definition: id,
            name,
            instance_count: count.map_or(0, |v| v.0),
            reusable: template.is_some() || motion.is_some(),
        })
    });
    page(entries, offset, limit, remaining)
}

fn body<'a>(program: &'a FunctionProgram, id: &str) -> Result<&'a FunctionDef, Status> {
    program
        .definition(id)
        .ok_or_else(|| Status::error("MISSING_FUNCTION", id))
}

// QueryFunctionDefinition exposes the public flat fields. Borrow the rows so
// bounded() can measure the reply before allocating its JSON representation.
fn serialize_body<S: serde::Serializer>(
    body: &FunctionDef,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    macro_rules! ordinary {
        ($kind:literal, $grid:ident $(, $extra:ident)?) => {{
            let mut record = serializer.serialize_map(None)?;
            record.serialize_entry("kind", $kind)?;
            record.serialize_entry("output_id", &$grid.output_id)?;
            record.serialize_entry("axes", &$grid.table.axes)?;
            $(record.serialize_entry(stringify!($extra), &$grid.$extra)?;)?
            record.serialize_entry("keyforms", &$grid.table.rows)?;
            record.end()
        }};
    }
    match body {
        FunctionDef::MeshGrid(g) => ordinary!("mesh_grid", g, vertex_ids),
        FunctionDef::PartGrid(g) => ordinary!("part_grid", g),
        FunctionDef::WarpGrid(g) => ordinary!("warp_grid", g),
        FunctionDef::RotationGrid(g) => ordinary!("rotation_grid", g),
        FunctionDef::BoneGrid(g) => ordinary!("bone_grid", g),
        FunctionDef::GlueGrid(g) => ordinary!("glue_grid", g),
        FunctionDef::ScalarGrid(g) => {
            let mut record = serializer.serialize_map(Some(4))?;
            record.serialize_entry("kind", "scalar_grid")?;
            record.serialize_entry("unit", &g.unit)?;
            record.serialize_entry("axes", &g.table.axes)?;
            record.serialize_entry("cells", &g.table.rows)?;
            record.end()
        }
        _ => body.serialize(serializer),
    }
}

pub(super) fn definition(
    s: &DocumentState,
    id: &str,
    remaining: &mut usize,
) -> Result<Value, Status> {
    #[derive(Serialize)]
    struct Detail<'a> {
        #[serde(serialize_with = "serialize_body")]
        body: &'a FunctionDef,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_names: Option<&'a std::collections::BTreeMap<String, String>>,
        scalar_inputs: Vec<(&'a str, zipzi_core::function::Unit)>,
        scalar_outputs: Vec<(&'a str, zipzi_core::function::Unit)>,
        session_outputs: Vec<&'a str>,
        value_inputs: std::collections::BTreeMap<&'a str, Vec<&'a str>>,
        presets: &'a [Application],
    }
    let program = s.function_snapshot()?;
    let body = body(&program, id)?;
    let template = s.function_catalog().get(id);
    bounded(
        &Detail {
            body,
            output_names: template
                .map(|t| &t.output_names)
                .filter(|names| !names.is_empty()),
            scalar_inputs: program.scalar_inputs(id),
            scalar_outputs: program.scalar_outputs(id),
            value_inputs: program.value_inputs(id),
            session_outputs: match body {
                FunctionDef::Composite(c) => c
                    .outputs
                    .iter()
                    .filter(|o| program.requires_session(id, &o.id))
                    .map(|o| o.id.as_str())
                    .collect(),
                _ => vec![],
            },
            presets: template.map_or(&[], |t| t.applications.as_slice()),
        },
        remaining,
    )
}

fn binding(s: &DocumentState, id: &str) -> Option<StageBinding> {
    s.physics_binding()
        .filter(|b| b.instance_id == id)
        .or_else(|| s.pose_binding().filter(|b| b.instance_id == id))
        .or_else(|| {
            s.effects()
                .find(|g| g.binding.instance_id == id)
                .map(|g| &g.binding)
        })
        .or_else(|| s.expression_binding(id.strip_prefix("expression/")?))
        .cloned()
        .or_else(|| {
            s.constraint_binding(
                id.strip_prefix("slider/")
                    .or_else(|| id.strip_prefix("rig/"))?,
            )
        })
        .or_else(|| s.cursor_binding(id.strip_prefix("interactive/cursor/")?))
        .or_else(|| s.blink_binding().filter(|b| b.instance_id == id))
        .or_else(|| s.breath_binding().filter(|b| b.instance_id == id))
        .filter(|b| b.instance_id == id)
}

#[derive(Serialize)]
struct Root<'a> {
    instance: &'a str,
    definition: &'a str,
    drivers: &'a std::collections::BTreeMap<String, zipzi_core::function::Driver>,
    applications: &'a [Application],
    binding: Option<StageBinding>,
}

fn root<'a>(s: &DocumentState, id: &'a str, i: &'a Instance) -> Root<'a> {
    Root {
        instance: id,
        definition: &i.function_id,
        drivers: &i.drivers,
        applications: &i.applications,
        binding: binding(s, id),
    }
}

fn lookup<'a>(p: &'a FunctionProgram, id: &str) -> Result<&'a Instance, Status> {
    p.instances()
        .get(id)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_INSTANCE", id))
}

pub(super) fn instance(
    s: &DocumentState,
    id: &str,
    remaining: &mut usize,
) -> Result<Value, Status> {
    let p = s.function_snapshot()?;
    bounded(&root(s, id, lookup(&p, id)?), remaining)
}

pub(super) fn instances(
    s: &DocumentState,
    id: &str,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    let p = s.function_snapshot()?;
    body(&p, id)?;
    page(
        p.instances()
            .iter()
            .filter(|(_, i)| i.function_id == id)
            .map(|(key, i)| root(s, key, i)),
        offset,
        limit,
        remaining,
    )
}

pub(super) fn locations(
    s: &DocumentState,
    id: &str,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    let p = s.function_snapshot()?;
    body(&p, id)?;
    page(p.locations(id), offset, limit, remaining)
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Reader<'a> {
    Argument {
        call: &'a str,
        port: &'a str,
        output: &'a str,
    },
    Table {
        call: &'a str,
    },
    Constraint {
        call: &'a str,
        index: usize,
    },
    Weight {
        application: &'a str,
        output: &'a str,
    },
    Application {
        application: &'a str,
        export: &'a str,
    },
}

fn readers<'a>(c: &'a Call, id: &'a str) -> impl Iterator<Item = Reader<'a>> {
    let arguments = c.arguments.iter().filter_map(move |(port, arg)| match arg {
        Argument::Output { call_id, output_id } if call_id == id => Some(Reader::Argument {
            call: &c.id,
            port,
            output: output_id,
        }),
        _ => None,
    });
    let weights = c.weights.iter().flat_map(move |w| {
        let table = (w.table.as_deref() == Some(id)).then_some(Reader::Table { call: &c.id });
        table.into_iter().chain(
            w.constraints
                .iter()
                .enumerate()
                .filter_map(move |(index, key)| {
                    (key == id).then_some(Reader::Constraint { call: &c.id, index })
                }),
        )
    });
    arguments.chain(weights)
}

pub(super) fn call(
    s: &DocumentState,
    address: &FunctionCallAddress,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    #[derive(Serialize)]
    struct Scope<'a> {
        owner: &'a str,
        call: &'a str,
        definition: &'a str,
    }
    let p = s.function_snapshot()?;
    let mut scopes = Vec::new();
    let (mut owner, path, instance) = match address {
        FunctionCallAddress::Local { owner, call } => {
            (owner.as_str(), std::slice::from_ref(call), None)
        }
        FunctionCallAddress::Path { instance, path } => {
            let i = lookup(&p, instance)?;
            (i.function_id.as_str(), path.as_slice(), Some(i))
        }
    };
    let (id, parents) = path
        .split_last()
        .ok_or_else(|| error("MISSING_FUNCTION_CALL", "Empty call path"))?;
    for step in parents {
        let next = p.definition_at(owner, std::slice::from_ref(step))?;
        scopes.push(Scope {
            owner,
            call: step,
            definition: next,
        });
        owner = next;
    }
    let FunctionDef::Composite(c) = body(&p, owner)? else {
        return Err(Status::error("MISSING_COMPOSITE", owner));
    };
    let call = c
        .calls
        .iter()
        .find(|call| call.id == *id)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", id))?;
    scopes.push(Scope {
        owner,
        call: id,
        definition: &call.function_id,
    });
    let exports: Vec<_> = c.outputs.iter().filter(|e| e.call_id == *id).collect();
    let exported: std::collections::HashSet<_> = exports.iter().map(|e| &e.id).collect();
    // Applications are instance-owned. A local lookup never guesses a root.
    let uses = instance
        .filter(|_| parents.is_empty())
        .into_iter()
        .flat_map(|i| &i.applications)
        .flat_map(|app| {
            let weight = app.weight().and_then(|weight| match weight {
                Argument::Output { call_id, output_id } if call_id == id => Some(Reader::Weight {
                    application: &app.id,
                    output: output_id,
                }),
                _ => None,
            });
            let target = exported
                .contains(&app.output_id)
                .then_some(Reader::Application {
                    application: &app.id,
                    export: &app.output_id,
                });
            weight.into_iter().chain(target)
        });
    let mut result = page(
        c.calls
            .iter()
            .flat_map(|call| readers(call, id))
            .chain(uses),
        offset,
        limit,
        remaining,
    )?;
    result["scopes"] = bounded(&scopes, remaining)?;
    result["call"] = bounded(call, remaining)?;
    result["exports"] = bounded(&exports, remaining)?;
    Ok(result)
}
