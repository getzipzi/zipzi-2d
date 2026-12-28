//! Only the v53 reader knows about retired Bone reflection switches.
//! Borrow the affected records so geometry still goes through the typed decoder.
use super::{invalid, stages, MotionProperties, Project, Status};
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::collections::{BTreeMap, BTreeSet};
use zipzi_core::{
    document::MotionCurve,
    function::{
        Argument, FunctionDef, FunctionGraph, GridAxis, Instance, SampleTable, Sampling, ScalarOp,
        Unit, MAX_CALL_DEPTH,
    },
    skeleton::BoneRecord,
    state::function_data::FunctionCatalog,
};

fn unsupported(id: &str, location: &str) -> Status {
    Status::error(
        "UNSUPPORTED_FEATURE",
        format!("Unsupported Bone reflection in {id} ({location})"),
    )
}

fn switches(text: &str) -> bool {
    [
        "\"reflect_x\"",
        "\"reflect_y\"",
        "\"reflection\"",
        "\"ReflectX\"",
        "\"ReflectY\"",
        "\\u",
    ]
    .iter()
    .any(|token| text.contains(token))
}

pub(super) fn decode(text: &str) -> Result<Project, Status> {
    if !switches(text) {
        return serde_json::from_str(text).map_err(invalid);
    }
    let p: Project<stages::Staged<&RawValue, &RawValue, &RawValue>> =
        serde_json::from_str(text).map_err(invalid)?;
    Ok(Project {
        extra: p.extra,
        format: p.format,
        format_version: p.format_version,
        texture_origin: p.texture_origin,
        document: stages::decode_switches(p.document)?,
    })
}

pub(super) fn bone(raw: &RawValue) -> Result<BoneRecord, Status> {
    if switches(raw.get()) {
        let record: Value = serde_json::from_str(raw.get()).map_err(invalid)?;
        let b = &record["bone"];
        for path in ["/setup", "/original_shape/snapshot/shape/pose"] {
            if let Some(pose) = b.pointer(path) {
                for field in ["reflect_x", "reflect_y"] {
                    if pose.get(field).is_some_and(|v| v != false) {
                        return Err(unsupported(b["id"].as_str().unwrap_or("bone"), path));
                    }
                }
            }
        }
    }
    serde_json::from_str(raw.get()).map_err(invalid)
}

type Port = (String, String);
type Definitions = BTreeMap<String, FunctionDef>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Graph<'a> {
    #[serde(borrow)]
    functions: BTreeMap<String, &'a RawValue>,
    #[serde(borrow)]
    instances: BTreeMap<String, &'a RawValue>,
}

#[derive(Deserialize)]
struct Kind {
    kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table<'a> {
    #[serde(rename = "kind")]
    _kind: String,
    axes: Vec<GridAxis>,
    sampling: Sampling,
    #[serde(borrow)]
    outputs: BTreeMap<String, &'a RawValue>,
}

// Keep large position and lattice columns out of serde_json::Value, even
// when a table contains both legacy and current columns.
fn definition(
    id: &str,
    raw: &RawValue,
    disabled: &mut BTreeSet<Port>,
) -> Result<FunctionDef, Status> {
    if !switches(raw.get())
        || serde_json::from_str::<Kind>(raw.get())
            .map_err(invalid)?
            .kind
            != "table"
    {
        return serde_json::from_str(raw.get()).map_err(invalid);
    }
    let table: Table = serde_json::from_str(raw.get()).map_err(invalid)?;
    let mut outputs = BTreeMap::new();
    for (name, col) in table.outputs {
        if switches(col.get())
            && serde_json::from_str::<Kind>(col.get())
                .map_err(invalid)?
                .kind
                == "reflection"
        {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Switches {
                #[serde(rename = "kind")]
                _kind: String,
                values: Vec<bool>,
            }
            let data: Switches = serde_json::from_str(col.get()).map_err(invalid)?;
            if data.values.iter().any(|v| *v) {
                return Err(unsupported(id, &name));
            }
            disabled.insert((id.to_owned(), name));
        } else {
            outputs.insert(name, serde_json::from_str(col.get()).map_err(invalid)?);
        }
    }
    Ok(FunctionDef::Table(SampleTable {
        axes: table.axes.into(),
        sampling: table.sampling,
        outputs,
    }))
}

fn zero_source(def: &FunctionDef, port: &str) -> bool {
    match def {
        FunctionDef::ScalarOp(ScalarOp::Constant {
            unit: Unit::Weight,
            value,
        }) => port == "value" && *value == 0.,
        FunctionDef::Constant(c) => port == "value" && c.unit == Unit::Weight && c.value == 0.,
        FunctionDef::Curve(c) => {
            c.output_id == port
                && c.initial.value == 0.
                && c.segments.iter().all(|s| {
                    s.end.value == 0.
                        && match &s.curve {
                            MotionCurve::Stepped {}
                            | MotionCurve::InverseStepped {}
                            | MotionCurve::Linear {}
                            | MotionCurve::AutoSmooth {} => true,
                            MotionCurve::Bezier {
                                control1, control2, ..
                            }
                            | MotionCurve::UniformCubic { control1, control2 } => {
                                control1.value == 0. && control2.value == 0.
                            }
                            MotionCurve::Sampled { interior, .. } => {
                                interior.iter().all(|p| p.value == 0.)
                            }
                        }
                })
        }
        _ => false,
    }
}

fn is_mirror(app: &Value) -> bool {
    let key = &app["target"]["key"];
    app["target"]["kind"] == "property"
        && key["kind"] == "bone"
        && matches!(key["channel"].as_str(), Some("ReflectX" | "ReflectY"))
}

// Index the unmodified graph once. A parent motion, a Slider and a catalog
// template may all re-export the same port, in any order.
#[derive(Default)]
struct Wiring {
    sources: BTreeMap<Port, Port>,
    calls: BTreeMap<Port, String>,
    disabled: BTreeSet<Port>,
    empty_tables: BTreeSet<String>,
    remove: BTreeSet<Port>,
    keep: BTreeSet<Port>,
    used_calls: BTreeSet<Port>,
}

impl Wiring {
    fn index(&mut self, defs: &Definitions) {
        for (id, def) in defs {
            let FunctionDef::Composite(body) = def else {
                continue;
            };
            for call in &body.calls {
                self.calls
                    .insert((id.clone(), call.id.clone()), call.function_id.clone());
            }
            for out in &body.outputs {
                if let Some(source) = self.calls.get(&(id.clone(), out.call_id.clone())) {
                    self.sources.insert(
                        (id.clone(), out.id.clone()),
                        (source.clone(), out.output_id.clone()),
                    );
                }
            }
            for call in &body.calls {
                for arg in call.arguments.values() {
                    self.argument(id, arg);
                }
            }
        }
        for (id, _) in &self.disabled {
            if matches!(defs.get(id), Some(FunctionDef::Table(t)) if t.outputs.is_empty()) {
                self.empty_tables.insert(id.clone());
            }
        }
    }

    fn argument(&mut self, root: &str, arg: &Argument) {
        if let Argument::Output { call_id, output_id } = arg {
            let key = (root.to_owned(), call_id.clone());
            if let Some(def) = self.calls.get(&key) {
                self.keep.insert((def.clone(), output_id.clone()));
                self.used_calls.insert(key);
            }
        }
    }

    fn leaf<'a>(&'a self, mut port: &'a Port) -> Option<&'a Port> {
        for _ in 0..=MAX_CALL_DEPTH {
            match self.sources.get(port) {
                Some(next) => port = next,
                None => return Some(port),
            }
        }
        None
    }

    fn applications(
        &mut self,
        defs: &Definitions,
        root: &str,
        owner: &mut Value,
        props: Option<&mut MotionProperties>,
    ) -> Result<(), Status> {
        let Some(apps) = owner.get_mut("applications").and_then(Value::as_array_mut) else {
            return Ok(());
        };
        let mut kept = Vec::new();
        let mut removed_tracks = BTreeSet::new();
        for app in std::mem::take(apps) {
            let output = app["output_id"].as_str().unwrap_or_default();
            let port = (root.to_owned(), output.to_owned());
            let target = &app["target"];
            if is_mirror(&app) {
                let error = || unsupported(target["key"]["bone"].as_str().unwrap_or(root), output);
                let leaf = self.leaf(&port).ok_or_else(error)?;
                if !self.disabled.contains(leaf)
                    && !defs.get(&leaf.0).is_some_and(|f| zero_source(f, &leaf.1))
                {
                    return Err(error());
                }
            } else if !(target["kind"] == "shape_domain"
                && target["enable"] == false
                && self
                    .leaf(&port)
                    .is_some_and(|(f, p)| p == "$domain" && self.empty_tables.contains(f)))
            {
                self.keep.insert(port);
                if let Some(weight) = app.get("weight").filter(|v| !v.is_null()) {
                    self.argument(
                        root,
                        &serde_json::from_value(weight.clone()).map_err(invalid)?,
                    );
                }
                kept.push(app);
                continue;
            }
            self.remove.insert(port);
            if let Some(id) = app["id"].as_str() {
                removed_tracks.insert(id.to_owned());
            }
        }
        if let Some(m) = props {
            m.track_order.retain(|t| !removed_tracks.contains(t));
            for id in removed_tracks {
                m.track_properties.remove(&id);
            }
        }
        *apps = kept;
        Ok(())
    }

    // Walk toward definitions only once per port, including shared paths.
    fn follow(sources: &BTreeMap<Port, Port>, ports: &mut BTreeSet<Port>) {
        let mut pending: Vec<_> = ports.iter().cloned().collect();
        while let Some(p) = pending.pop() {
            if let Some(src) = sources.get(&p) {
                if ports.insert(src.clone()) {
                    pending.push(src.clone());
                }
            }
        }
    }

    fn prune(
        mut self,
        defs: &mut Definitions,
        catalog: &mut FunctionCatalog,
        instances: &BTreeMap<String, Instance>,
    ) {
        // Dormant exports of removed table columns must disappear too.
        if !self.disabled.is_empty() {
            for port in self.sources.keys() {
                if self.leaf(port).is_some_and(|p| self.disabled.contains(p)) {
                    self.remove.insert(port.clone());
                }
            }
        }
        Self::follow(&self.sources, &mut self.remove);
        self.keep.extend(
            self.sources
                .keys()
                .filter(|p| !self.remove.contains(*p))
                .cloned(),
        );
        Self::follow(&self.sources, &mut self.keep);
        // Composite calls can be structural (notably the Slider sample call).
        // Only a retired leaf can lose its last call and definition.
        let leaves: BTreeSet<_> = self
            .remove
            .iter()
            .filter_map(|(id, _)| {
                matches!(
                    defs.get(id),
                    Some(
                        FunctionDef::Curve(_) | FunctionDef::Constant(_) | FunctionDef::ScalarOp(_)
                    )
                )
                .then(|| id.clone())
            })
            .collect();
        // Keep a shared source without keeping a separate, unused call to it.
        self.remove.retain(|p| !self.keep.contains(p));
        let mut candidates = BTreeSet::new();
        let mut live = BTreeSet::new();
        for (id, def) in defs.iter_mut() {
            let FunctionDef::Composite(body) = def else {
                continue;
            };
            let mut dropped = BTreeSet::new();
            body.outputs.retain(|out| {
                if self.remove.contains(&(id.clone(), out.id.clone())) {
                    dropped.insert(out.call_id.clone());
                    if let Some(template) = catalog.get_mut(id) {
                        template.output_names.remove(&out.id);
                    }
                    false
                } else {
                    self.used_calls.insert((id.clone(), out.call_id.clone()));
                    true
                }
            });
            body.calls.retain(|call| {
                let drop = dropped.contains(&call.id)
                    && !self.used_calls.contains(&(id.clone(), call.id.clone()))
                    && !catalog.contains_key(&call.function_id)
                    && (leaves.contains(call.function_id.as_str())
                        || self.empty_tables.contains(&call.function_id));
                if drop {
                    candidates.insert(call.function_id.clone());
                } else {
                    live.insert(call.function_id.clone());
                }
                !drop
            });
        }
        for instance in instances.values() {
            live.insert(instance.function_id.clone());
        }
        for id in candidates.difference(&live) {
            defs.remove(id);
        }
    }
}

pub(super) fn graph(
    raw: &RawValue,
    templates: &RawValue,
    motions: &mut BTreeMap<String, MotionProperties>,
) -> Result<(FunctionGraph, FunctionCatalog), Status> {
    if !switches(raw.get()) && !switches(templates.get()) {
        return Ok((
            serde_json::from_str(raw.get()).map_err(invalid)?,
            serde_json::from_str(templates.get()).map_err(invalid)?,
        ));
    }
    let Graph {
        functions,
        instances: owners,
    } = serde_json::from_str(raw.get()).map_err(invalid)?;
    let templates: BTreeMap<String, &RawValue> =
        serde_json::from_str(templates.get()).map_err(invalid)?;
    let mut wiring = Wiring::default();
    let mut defs = Definitions::new();
    let mut invalid_curve = None;
    for (id, raw) in functions {
        match definition(&id, raw, &mut wiring.disabled) {
            Ok(def) => {
                defs.insert(id, def);
            }
            // Resolve the uses first. A malformed reflection driver cannot be
            // proven inactive, while an unrelated invalid curve keeps its error.
            Err(error)
                if error.code == "INVALID_PROJECT"
                    && serde_json::from_str::<Kind>(raw.get()).is_ok_and(|v| v.kind == "curve") =>
            {
                invalid_curve.get_or_insert(error);
            }
            Err(error) => return Err(error),
        }
    }
    wiring.index(&defs);
    let mut instances = BTreeMap::new();
    for (id, owner) in owners {
        let mut instance: Value = serde_json::from_str(owner.get()).map_err(invalid)?;
        let root = instance["function_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        wiring.applications(&defs, &root, &mut instance, motions.get_mut(&id))?;
        instances.insert(id, serde_json::from_value(instance).map_err(invalid)?);
    }
    let mut catalog = FunctionCatalog::new();
    for (id, raw) in templates {
        let mut template = serde_json::from_str(raw.get()).map_err(invalid)?;
        wiring.applications(&defs, &id, &mut template, None)?;
        catalog.insert(id, serde_json::from_value(template).map_err(invalid)?);
    }
    if let Some(error) = invalid_curve {
        return Err(error);
    }
    wiring.prune(&mut defs, &mut catalog, &instances);
    Ok((
        FunctionGraph {
            functions: defs,
            instances,
        },
        catalog,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({
            "functions":{
                "root":{"kind":"composite","inputs":[],
                    "calls":[{"id":"c","function_id":"curve","arguments":{"x":"input"}}],
                    "outputs":[{"id":"shared","call_id":"c","output_id":"value"},
                               {"id":"mirror","call_id":"c","output_id":"value"}]},
                "curve":{"kind":"curve","before_first":"evaluate","input_id":"x","output_id":"value",
                    "initial":{"id":"key","time":0.0,"value":0.0},"segments":[]}
            },
            "instances":{"clip":{"function_id":"root","drivers":{},"applications":[
                {"id":"old_x","output_id":"shared","target":{"kind":"property","key":{"kind":"bone","bone":"b","channel":"ReflectX"},"contribution":"selection"}},
                {"id":"old_y","output_id":"mirror","target":{"kind":"property","key":{"kind":"bone","bone":"b","channel":"ReflectY"},"contribution":"selection"}}
            ]}}
        })
    }

    fn read(input: &Value) -> Result<FunctionGraph, Status> {
        let raw = serde_json::value::to_raw_value(input).unwrap();
        let empty = serde_json::value::to_raw_value(&json!({})).unwrap();
        graph(&raw, &empty, &mut BTreeMap::new()).map(|(g, _)| g)
    }

    #[test]
    fn removing_disabled_track_keeps_shared_curve_and_exports() {
        let mut input = fixture();
        input["instances"]["clip"]["applications"].as_array_mut().unwrap().push(json!({
            "id":"x","output_id":"shared","target":{"kind":"property","key":{"kind":"bone","bone":"b","channel":"X"},"contribution":"offset"}
        }));
        let graph = read(&input).unwrap();
        let FunctionDef::Composite(root) = &graph.functions["root"] else {
            panic!()
        };
        assert_eq!(root.outputs.len(), 1);
        assert_eq!(root.outputs[0].id, "shared");
        assert_eq!(root.calls[0].function_id, "curve");
        assert!(graph.functions.contains_key("curve"));
        assert_eq!(graph.instances["clip"].applications.len(), 1);
        assert_eq!(graph.instances["clip"].applications[0].id, "x");
    }

    #[test]
    fn call_argument_keeps_an_unexported_curve_live() {
        let mut input = fixture();
        input["functions"]["consumer"] =
            json!({"kind":"scalar_op","op":"identity","unit":"weight"});
        input["functions"]["root"]["calls"].as_array_mut().unwrap().push(json!({
            "id":"read","function_id":"consumer","arguments":{"x":{"call_id":"c","output_id":"value"}}
        }));
        let graph = read(&input).unwrap();
        let FunctionDef::Composite(root) = &graph.functions["root"] else {
            panic!()
        };
        assert!(root.outputs.is_empty());
        assert_eq!(root.calls.len(), 2);
        assert!(graph.functions.contains_key("curve"));
    }

    #[test]
    fn active_or_unprovable_drivers_are_not_discarded() {
        let mut input = fixture();
        input["functions"]["curve"]["initial"]["value"] = 1.into();
        assert_eq!(read(&input).unwrap_err().code, "UNSUPPORTED_FEATURE");
        input["functions"]["curve"] =
            json!({"kind":"scalar_op","op":"constant","unit":"weight","value":1.});
        assert_eq!(read(&input).unwrap_err().code, "UNSUPPORTED_FEATURE");
        input["functions"]["root"]["calls"][0]["function_id"] = "root".into();
        input["functions"]["root"]["outputs"][0]["output_id"] = "shared".into();
        assert_eq!(read(&input).unwrap_err().code, "UNSUPPORTED_FEATURE");
    }
}
