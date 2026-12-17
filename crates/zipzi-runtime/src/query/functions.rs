//! Read the same definitions and resolved values from a Draft or a publication.
use super::*;
use zipzi_core::function::{Application, FunctionDef, FunctionLocation};

pub(super) fn catalog(
    s: &DocumentState,
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    if !(1..=256).contains(&limit) {
        return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
    }
    #[derive(Serialize)]
    struct Entry<'a> {
        definition: &'a str,
        name: &'a str,
        instance: Option<&'a str>,
    }
    let program = s.function_snapshot()?;
    let graph = program.graph();
    let roots = graph
        .instances
        .iter()
        .map(|(id, i)| (i.function_id.as_str(), id.as_str()))
        .collect::<std::collections::HashMap<_, _>>();
    let mut all = graph
        .functions
        .iter()
        .filter(|(_, d)| matches!(d, FunctionDef::Composite(_)))
        .skip(offset);
    let mut entries = Vec::new();
    for (id, _) in all.by_ref().take(limit) {
        let instance = roots.get(id.as_str()).copied();
        let name = instance
            .and_then(|m| s.motion_source(m))
            .map(|m| &m.name)
            .or_else(|| {
                instance?
                    .strip_prefix("expression/")
                    .and_then(|id| s.expression(id))
                    .map(|a| &a.name)
            })
            .or_else(|| s.function_catalog().get(id).map(|t| &t.name))
            .unwrap_or(id);
        entries.push(Entry {
            definition: id,
            name,
            instance,
        });
    }
    let next = all.next().map(|_| offset + entries.len());
    Ok(json!({"records":bounded(&entries,remaining)?,"next_offset":next}))
}

pub(super) fn definition(
    s: &DocumentState,
    id: &str,
    remaining: &mut usize,
) -> Result<Value, Status> {
    #[derive(Serialize)]
    struct Detail<'a> {
        body: &'a FunctionDef,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_names: Option<&'a std::collections::BTreeMap<String, String>>,
        scalar_inputs: Vec<(&'a str, zipzi_core::function::Unit)>,
        scalar_outputs: Vec<(&'a str, zipzi_core::function::Unit)>,
        #[serde(skip_serializing_if = "Option::is_none")]
        binding: Option<&'a zipzi_core::function::StageBinding>,
        #[serde(skip_serializing_if = "Option::is_none")]
        drivers: Option<&'a std::collections::BTreeMap<String, zipzi_core::function::Driver>>,
        session_outputs: Vec<&'a str>,
        applications: &'a [Application],
        locations: Vec<FunctionLocation>,
    }
    let cursor = id
        .strip_prefix("interactive/cursor/")
        .and_then(|id| s.cursor_binding(id));
    let breath = s.breath_binding();
    let blink = s.blink_binding();
    let constraint = id
        .strip_prefix("slider/")
        .or_else(|| id.strip_prefix("rig/"))
        .and_then(|id| s.constraint_binding(id));
    let program = s.function_snapshot()?;
    let g = program.graph();
    let body = g
        .functions
        .get(id)
        .ok_or_else(|| Status::error("MISSING_FUNCTION", id))?;
    let applications = g
        .instances
        .values()
        .find(|i| i.function_id == id)
        .map(|i| &i.applications)
        .or_else(|| s.function_catalog().get(id).map(|t| &t.applications))
        .map_or(&[][..], Vec::as_slice);
    bounded(
        &Detail {
            body,
            output_names: s
                .function_catalog()
                .get(id)
                .map(|t| &t.output_names)
                .filter(|names| !names.is_empty()),
            scalar_inputs: match body {
                FunctionDef::ScalarOp(op) => op.ports().collect(),
                FunctionDef::Composite(c) => c
                    .inputs
                    .iter()
                    .map(|input| (input.id.as_str(), input.domain.unit()))
                    .collect(),
                FunctionDef::Curve(curve) => curve
                    .signature
                    .map(|sig| (curve.input_id.as_str(), sig.domain.unit()))
                    .into_iter()
                    .collect(),
                _ => vec![],
            },
            scalar_outputs: program.scalar_outputs(id),
            binding: s
                .physics_binding()
                .filter(|b| b.instance_id == id)
                .or_else(|| {
                    s.effects()
                        .find(|g| g.binding.instance_id == id)
                        .map(|g| &g.binding)
                })
                .or_else(|| constraint.as_ref().filter(|b| b.instance_id == id))
                .or(cursor.as_ref())
                .or_else(|| blink.as_ref().filter(|b| b.instance_id == id))
                .or_else(|| breath.as_ref().filter(|b| b.instance_id == id))
                .or_else(|| s.pose_binding().filter(|b| b.instance_id == id))
                .or_else(|| {
                    s.expression_binding(id.strip_prefix("expression/")?)
                        .filter(|b| b.instance_id == id)
                }),
            drivers: g.instances.get(id).map(|i| &i.drivers),
            session_outputs: match body {
                FunctionDef::Composite(c) => c
                    .outputs
                    .iter()
                    .filter(|o| program.requires_session(id, &o.id))
                    .map(|o| o.id.as_str())
                    .collect(),
                _ => vec![],
            },
            applications,
            locations: program.locations(id),
        },
        remaining,
    )
}
