use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use zipzi_core::{DrawableFrame, Vec2, state::DocumentState};
use zipzi_project::content_sha256;
use zipzi_sdk::AuthoringSession;

#[derive(Default, Serialize)]
pub(super) struct Difference {
    pub changed: usize,
    pub fields: BTreeMap<String, usize>,
    pub max_numeric_error: f64,
    pub examples: Vec<Value>,
}

impl Difference {
    fn record(&mut self, path: &str, before: &Value, after: &Value) {
        self.changed += 1;
        let field = path.split('/').nth(1).unwrap_or(path).to_owned();
        let count = self.fields.entry(field).or_default();
        *count += 1;
        if *count <= 3 && self.examples.len() < 64 {
            fn brief(value: &Value) -> Value {
                match value {
                    Value::Array(items) => json!({"array_length": items.len()}),
                    Value::Object(items) => json!({"keys": items.keys().collect::<Vec<_>>()}),
                    _ => value.clone(),
                }
            }
            self.examples
                .push(json!({"path": path, "before": brief(before), "after": brief(after)}));
        }
    }
}

pub(super) fn difference(before: &Value, after: &Value, tolerance: f64) -> Difference {
    fn visit(a: &Value, b: &Value, path: &str, epsilon: f64, result: &mut Difference) {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
                for key in keys {
                    let next = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
                    match (a.get(key), b.get(key)) {
                        (Some(a), Some(b)) => visit(a, b, &next, epsilon, result),
                        (a, b) => result.record(
                            &next,
                            a.unwrap_or(&Value::Null),
                            b.unwrap_or(&Value::Null),
                        ),
                    }
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                if a.len() != b.len() {
                    result.record(&format!("{path}/length"), &json!(a.len()), &json!(b.len()));
                }
                for (index, (a, b)) in a.iter().zip(b).enumerate() {
                    visit(a, b, &format!("{path}/{index}"), epsilon, result);
                }
            }
            (Value::Number(a), Value::Number(b)) => {
                let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
                let delta = (a - b).abs();
                result.max_numeric_error = result.max_numeric_error.max(delta);
                if delta > epsilon {
                    result.record(path, &json!(a), &json!(b));
                }
            }
            _ if a != b => result.record(path, a, b),
            _ => {}
        }
    }
    let mut result = Difference::default();
    visit(before, after, "", tolerance, &mut result);
    result
}

/// Compare imported documents across formats. Normalize generated identities,
/// texture encodings and the enumeration order of imported BlendShape maps.
/// Native roundtrips also check the unmodified Function graph separately.
pub(super) fn canonical_document(session: &AuthoringSession) -> Result<Value> {
    let snapshot = session.snapshot();
    let document = snapshot.document();
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("capture.zipzi");
    let io = zipzi_sdk::ProjectIo::new(directory.path(), Default::default());
    io.save(document, snapshot.resources(), &path, None, || true)?;
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut wire: Value = serde_json::from_reader(archive.by_name("project.json")?)?;
    let wire = wire.get_mut("document").unwrap();
    let mut ids = BTreeMap::from([(document.id().to_owned(), "@document".to_owned())]);
    for field in ["parts", "transforms", "meshes", "offscreens", "glues"] {
        for item in wire["scene"][field].as_array().into_iter().flatten() {
            ids.insert(
                item["id"].as_str().unwrap().into(),
                format!("@{field}/{}", item["runtime_id"].as_str().unwrap()),
            );
        }
    }
    for id in document.parameter_order() {
        let parameter = document.parameter(id).unwrap();
        ids.insert(id.clone(), format!("@parameters/{}", parameter.runtime_id));
    }
    for id in document.motion_order() {
        let motion = document.motion_source(id).unwrap();
        ids.insert(id.clone(), format!("@motions/{}", motion.name));
    }
    for id in document.expression_order() {
        let expression = document.expression(id).unwrap();
        ids.insert(id.clone(), format!("@expressions/{}", expression.name));
    }
    for asset in wire["assets"].as_array_mut().unwrap() {
        let id = asset["id"].as_str().unwrap();
        let pixels = snapshot
            .resources()
            .read_texture(document.asset(id).unwrap())?;
        let hash = content_sha256(&pixels.rgba);
        ids.insert(id.into(), format!("@texture/{hash}"));
        asset["content"]["source"] = json!(format!("@pixels/{hash}"));
        asset["content"]["sha256"] = json!(hash);
    }
    fn register(value: &Value, path: &str, ids: &mut BTreeMap<String, String>) {
        match value {
            Value::Object(object) => {
                if let Some(id) = object.get("id").and_then(Value::as_str) {
                    if uuid::Uuid::parse_str(id).is_ok() {
                        ids.entry(id.into()).or_insert_with(|| format!("@{path}"));
                    }
                }
                for (key, value) in object {
                    let key = ids.get(key).map_or(key.as_str(), String::as_str);
                    register(value, &format!("{path}/{key}"), ids);
                }
            }
            Value::Array(items) => {
                for (i, value) in items.iter().enumerate() {
                    register(value, &format!("{path}/{i}"), ids);
                }
            }
            _ => {}
        }
    }
    fn replace(value: &mut Value, ids: &BTreeMap<String, String>) {
        match value {
            Value::String(value) => {
                if let Some(id) = ids.get(value) {
                    *value = id.clone();
                }
            }
            Value::Array(items) => {
                for value in items {
                    replace(value, ids);
                }
            }
            Value::Object(object) => {
                *object = std::mem::take(object)
                    .into_iter()
                    .map(|(key, mut value)| {
                        replace(&mut value, ids);
                        (ids.get(&key).cloned().unwrap_or(key), value)
                    })
                    .collect();
            }
            _ => {}
        }
    }
    // Cubism imports enumerate BlendShape tables and constraints from maps.
    // Align each by its driver and the complete set of delta consumers before
    // assigning local path names to calls, definitions and sample IDs.
    let mut consumers: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for id in document.blend_binding_order() {
        let delta = document.blend_binding(id).unwrap();
        let control = document
            .blend_key_table(&delta.key_table_id)
            .map(|t| t.parameter_id.as_str())
            .unwrap_or_default();
        let target = ids.get(&delta.target_id).unwrap_or(&delta.target_id);
        let driver = ids.get(control).map_or(control, String::as_str);
        let user = format!("{target}/{driver}");
        consumers.insert(id, vec![user.clone()]);
        consumers
            .entry(&delta.key_table_id)
            .or_default()
            .push(user.clone());
        for constraint in &delta.constraint_ids {
            consumers.entry(constraint).or_default().push(user.clone());
        }
    }
    for users in consumers.values_mut() {
        users.sort();
    }
    let dependency = |value: &Value| {
        let id = value["id"].as_str().unwrap();
        let control = document
            .blend_constraint(id)
            .and_then(|c| ids.get(&c.parameter_id));
        (consumers.get(id), control)
    };
    let character = wire["character_instance"].as_str().unwrap().to_owned();
    let graph = &mut wire["function_graph"];
    let root = &mut graph["functions"][&character];
    let calls = root["calls"].as_array_mut().unwrap();
    calls.sort_by_cached_key(&dependency);
    for call in calls {
        if let Some(constraints) = call
            .pointer_mut("/weights/constraints")
            .and_then(Value::as_array_mut)
        {
            constraints.sort_by_cached_key(|id| {
                document
                    .blend_constraint(id.as_str().unwrap())
                    .and_then(|c| ids.get(&c.parameter_id))
            });
        }
    }
    root["outputs"]
        .as_array_mut()
        .unwrap()
        .sort_by_cached_key(&dependency);
    graph["instances"][&character]["applications"]
        .as_array_mut()
        .unwrap()
        .sort_by_cached_key(&dependency);
    // v53 uses function IDs as map keys and references them from calls.
    // Walk in instance and execution order, never in random UUID order.
    // The first use names a shared definition. Subsequent uses keep that
    // name, so a change in sharing remains visible in the comparison.
    let character = character.as_str();
    for instance in std::iter::once(character)
        .chain(document.motion_order().iter().map(String::as_str))
        .chain(document.expression_order().iter().map(String::as_str))
    {
        let Some(root) = graph["instances"][instance]["function_id"].as_str() else {
            continue; // Most expressions have no private motion.
        };
        let owner = ids
            .get(instance)
            .map(String::as_str)
            .unwrap_or(instance)
            .to_owned();
        let function = &graph["functions"][root];
        if instance != character {
            ids.insert(root.to_owned(), format!("@root/{owner}"));
        }
        for (index, call) in function["calls"].as_array().unwrap().iter().enumerate() {
            let id = call["id"].as_str().unwrap();
            let definition = call["function_id"].as_str().unwrap();
            let kind = graph["functions"][definition]["kind"].as_str().unwrap();
            let label = format!("{owner}/{index}/{kind}");
            if uuid::Uuid::parse_str(id).is_ok() {
                ids.entry(id.into())
                    .or_insert_with(|| format!("@call/{label}"));
            }
            if definition
                .rsplit_once('/')
                .is_some_and(|(_, id)| uuid::Uuid::parse_str(id).is_ok())
            {
                ids.entry(definition.into())
                    .or_insert_with(|| format!("@function/{label}"));
            }
        }
    }
    register(wire, "document", &mut ids);
    replace(wire, &ids);
    Ok(wire.clone())
}

pub(super) struct Pose {
    pub name: String,
    pub values: BTreeMap<String, f32>,
}

pub(super) fn poses(document: &DocumentState) -> Vec<Pose> {
    let mut result = vec![Pose {
        name: "default".into(),
        values: BTreeMap::new(),
    }];
    for id in document.parameter_order() {
        let p = document.parameter(id).unwrap();
        for (label, value) in [("min", p.minimum), ("max", p.maximum)] {
            result.push(Pose {
                name: format!("{}/{label}", p.runtime_id),
                values: BTreeMap::from([(p.runtime_id.clone(), value)]),
            });
        }
    }
    result.push(Pose {
        name: "combined-head-mouth".into(),
        values: BTreeMap::from([
            ("ParamAngleX".into(), 30.),
            ("ParamAngleY".into(), -30.),
            ("ParamMouthA".into(), 1.),
            ("ParamEyeLOpen".into(), 0.),
            ("ParamEyeROpen".into(), 0.),
        ])
        .into_iter()
        .filter(|(name, _)| {
            document
                .parameter_order()
                .iter()
                .any(|id| document.parameter(id).unwrap().runtime_id == *name)
        })
        .collect(),
    });
    result
}

pub(super) struct Geometry {
    poses: BTreeMap<String, BTreeMap<String, Vec<Vec2>>>,
    pub metadata: Value,
}

pub(super) fn geometry(document: &DocumentState, poses: &[Pose]) -> Result<Geometry> {
    let mut positions = BTreeMap::new();
    let mut metadata = serde_json::Map::new();
    let parameters: BTreeMap<_, _> = document
        .parameter_order()
        .iter()
        .map(|id| {
            (
                document.parameter(id).unwrap().runtime_id.as_str(),
                id.as_str(),
            )
        })
        .collect();
    for pose in poses {
        let values = pose
            .values
            .iter()
            .filter_map(|(name, value)| {
                parameters
                    .get(name.as_str())
                    .map(|id| ((*id).to_owned(), *value))
            })
            .collect();
        let mut frame = DrawableFrame::default();
        let status =
            zipzi_core::evaluation::evaluate_frame_including_hidden(document, &values, &mut frame);
        anyhow::ensure!(status.is_ok(), "{}: {}", status.code, status.message);
        let mut meshes = BTreeMap::new();
        let mut mesh_metadata = serde_json::Map::new();
        for drawable in &frame.drawables {
            meshes.insert(drawable.runtime_id.clone(), drawable.positions.clone());
            let mut data = serde_json::to_value(drawable)?;
            for field in [
                "id",
                "part_id",
                "texture_asset_id",
                "texture_slot",
                "positions",
                "masks",
            ] {
                data.as_object_mut().unwrap().remove(field);
            }
            data["masks"] = json!(
                drawable
                    .masks
                    .iter()
                    .map(|id| document
                        .mesh(id)
                        .map(|m| m.runtime_id.clone())
                        .unwrap_or_else(|| format!("missing:{id}")))
                    .collect::<Vec<_>>()
            );
            // UVs/topology are static; retain them once, appearance/order for every pose.
            if pose.name != "default" {
                data.as_object_mut().unwrap().remove("uvs");
                data.as_object_mut().unwrap().remove("indices");
            }
            mesh_metadata.insert(drawable.runtime_id.clone(), data);
        }
        positions.insert(pose.name.clone(), meshes);
        metadata.insert(pose.name.clone(), Value::Object(mesh_metadata));
    }
    Ok(Geometry {
        poses: positions,
        metadata: Value::Object(metadata),
    })
}

pub(super) fn geometry_difference(before: &Geometry, after: &Geometry) -> Value {
    let mut max_error = 0_f64;
    let mut exceeding = 0usize;
    let mut missing = Vec::new();
    let mut worst = Value::Null;
    for (pose, meshes) in &before.poses {
        for (mesh, vertices) in meshes {
            let Some(other) = after.poses.get(pose).and_then(|m| m.get(mesh)) else {
                missing.push(format!("{pose}/{mesh}"));
                continue;
            };
            if vertices.len() != other.len() {
                missing.push(format!("{pose}/{mesh}/vertex_count"));
                continue;
            }
            for (index, (a, b)) in vertices.iter().zip(other).enumerate() {
                let error = f64::from(a.x - b.x).hypot(f64::from(a.y - b.y));
                if error > 0.1 {
                    exceeding += 1;
                }
                if error > max_error {
                    max_error = error;
                    worst = json!({"pose":pose,"mesh":mesh,"vertex":index,"before":a,"after":b});
                }
            }
        }
    }
    json!({"max_vertex_error_px":max_error,"vertices_over_0_1px":exceeding,"missing":missing,"worst":worst,"appearance_topology":difference(&before.metadata,&after.metadata,1e-6)})
}

#[test]
fn geometry_comparison_detects_displacement_and_appearance_loss() {
    let make = |x, opacity| Geometry {
        poses: BTreeMap::from([(
            "default".into(),
            BTreeMap::from([("mesh".into(), vec![Vec2::new(x, 0.)])]),
        )]),
        metadata: json!({"default":{"mesh":{"opacity":opacity}}}),
    };
    let baseline = make(0., 1.);
    let within = geometry_difference(&baseline, &make(0.05, 1.));
    assert_eq!(within["vertices_over_0_1px"], 0);
    assert!(within["max_vertex_error_px"].as_f64().unwrap() > 0.);
    let changed = geometry_difference(&baseline, &make(0.2, 0.5));
    assert_eq!(changed["vertices_over_0_1px"], 1);
    assert_eq!(changed["appearance_topology"]["changed"], 1);
}

#[test]
fn transfer_audit_keeps_native_curve_edits_visible_without_local_models() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("blink.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../../fixtures/function/legacy/blink-v48.zipzi"),
    )?;
    let mut session = super::load(&path, "K")?;
    let before = canonical_document(&session)?;
    let (reopened, diagnostics) = super::transfer(&mut session, "K", &dir.path().join("copy"))?;
    assert!(diagnostics.is_empty());
    assert_eq!(canonical_document(&reopened)?, before);
    let snapshot = reopened.snapshot();
    let state = snapshot.document();
    let mut draft = state.builder();
    let mut clip = state.motion(&state.motion_order()[0]).unwrap().clone();
    clip.tracks[0].initial.value = 0.375;
    draft.replace_authored_motion(clip)?;
    let edited = AuthoringSession::new(zipzi_sdk::Snapshot::new(
        draft.freeze()?.state,
        snapshot.resources().clone(),
    )?);
    let diff = difference(&before, &canonical_document(&edited)?, 0.);
    assert_eq!(diff.changed, 1);
    assert_eq!(diff.fields["function_graph"], 1);
    Ok(())
}
