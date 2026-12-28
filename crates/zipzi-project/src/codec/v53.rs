//! The first Function writer stored Rotation and Warp under Transform.
//! Preserve IDs and graph calls while splitting their rows into property columns.
use super::{legacy_geometry as old, types::RotationPoseWire, DecodedState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use zipzi_core::{
    function::{GridAxis, GridLayout},
    skeleton::{BoneChannel, BoneDisplay, BoneRecord},
    Appearance, DeformerOriginal, ShapeSamples, Status, WarpShape,
};

type Result<T> = std::result::Result<T, Status>;
fn invalid(reason: impl ToString) -> Status {
    Status::error("INVALID_PROJECT", reason.to_string())
}
fn read<T: serde::de::DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(invalid)
}
fn id(v: &Value) -> Result<String> {
    v.as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid("Expected v53 identifier"))
}
fn array(v: &mut Value) -> Result<&mut Vec<Value>> {
    v.as_array_mut()
        .ok_or_else(|| invalid("Expected v53 array"))
}
fn pose(v: Value, appearance: Appearance) -> Result<zipzi_core::skeleton::BoneLocal> {
    let p: old::CanvasPose = read(v)?;
    if p.reflect_x || p.reflect_y {
        return Err(Status::error(
            "UNSUPPORTED_FEATURE",
            "Mirrored v53 rotation",
        ));
    }
    Ok(RotationPoseWire {
        origin: [p.origin.x, p.origin.y],
        angle: p.angle,
        scale: p.scale,
        reflect_x: false,
        reflect_y: false,
    }
    .local(appearance))
}

pub(super) fn decode(text: &str) -> Result<DecodedState> {
    let mut root: Value = serde_json::from_str(text).map_err(invalid)?;
    let doc = root
        .get_mut("document")
        .ok_or_else(|| invalid("Missing document"))?;
    if !doc.is_object() {
        return Err(invalid("Missing document"));
    }
    let mut offsets = BTreeMap::<String, f32>::new();
    if let Some(prefs) = doc
        .pointer_mut("/editor_state/preferences")
        .and_then(Value::as_object_mut)
    {
        prefs.remove("rotation_bone_lengths");
        prefs.remove("rotation_bone_reference_scales");
        if let Some(map) = prefs.remove("rotation_bone_angle_offsets") {
            offsets = read(map)?;
        }
    }
    let scene = &mut doc["scene"];
    if !scene.is_object() {
        return Err(invalid("Missing scene"));
    }
    let transforms = std::mem::take(array(&mut scene["transforms"])?);
    let source_order = transforms
        .iter()
        .map(|t| id(&t["id"]))
        .collect::<Result<_>>()?;
    let rotations: HashSet<_> = transforms
        .iter()
        .filter(|t| t["data"].get("Rotation").is_some())
        .map(|t| id(&t["id"]))
        .collect::<Result<_>>()?;
    let parent = |v: &mut Value| {
        if v["kind"] == "transform" {
            v["kind"] = if v["value"].as_str().is_some_and(|s| rotations.contains(s)) {
                "bone"
            } else {
                "warp"
            }
            .into();
        }
    };
    for mesh in array(&mut scene["meshes"])? {
        if let Some(p) = mesh.get_mut("parent_id") {
            parent(p)
        }
    }
    let mut dimensions = BTreeMap::new();
    let mut warps = vec![];
    let bones = array(
        scene
            .pointer_mut("/skeletal/bones")
            .ok_or_else(|| invalid("Missing bones"))?,
    )?;
    for record in bones.iter_mut() {
        let mut converted = BoneRecord::try_from(read::<old::Record>(record.take())?)?;
        if let Some(anchor) = &mut converted.bone.surface_anchor {
            let source = &mut std::sync::Arc::make_mut(anchor).source;
            if rotations.contains(source.as_str()) {
                *source = zipzi_core::SpaceParentId::Bone(source.as_str().to_owned());
            }
        }
        *record = json!(converted);
    }
    for mut t in transforms {
        let name = id(&t["id"])?;
        if let Some(p) = t.get_mut("parent_id") {
            parent(p)
        }
        let obj = t
            .as_object_mut()
            .ok_or_else(|| invalid("Invalid Transform"))?;
        let mut data = obj
            .remove("data")
            .ok_or_else(|| invalid("Missing v53 Transform data"))?;
        if let Some(w) = data.get_mut("Warp") {
            dimensions.insert(
                name,
                (
                    read::<u32>(w["rows"].clone())?,
                    read::<u32>(w["columns"].clone())?,
                ),
            );
            obj.insert("warp".into(), w.take());
            warps.push(t);
        } else if let Some(r) = data.get_mut("Rotation") {
            if !r.is_object() {
                return Err(invalid("Invalid Rotation"));
            }
            let setup = pose(r["pose"].take(), read(t["appearance"].take())?)?;
            let original = if let Some(o) = t.get_mut("original_shape").filter(|o| !o.is_null()) {
                let original: old::Original = read(o.take())?;
                if matches!(original.snapshot.as_ref().map(|s|&s.shape),Some(old::Shape::Rotation{pose}) if pose.reflect_x||pose.reflect_y)
                {
                    return Err(Status::error(
                        "UNSUPPORTED_FEATURE",
                        "Mirrored v53 original shape",
                    ));
                }
                Some(DeformerOriginal::from(original))
            } else {
                None
            };
            // The display offset never enters the base angle or keyed pose.
            let rotation_display = BoneDisplay {
                icon_rotation: offsets.remove(&name).unwrap_or_default(),
                ..Default::default()
            };
            bones.push(json!({"part_id":t["part_id"],"display":rotation_display,"bone":{
                "id":name,"name":t["name"],"runtime_id":t["runtime_id"],"parent_id":t["parent_id"],
                "base_angle":r["base_angle"],"scale_unit":t.get("rotation_scale_unit").cloned().unwrap_or(json!(1.0)),
                "enabled":t["enabled"],"part_visibility":true,"length":0.0,"inherit":"Direction","setup":setup,"original_shape":original
            }}));
        } else {
            return Err(invalid("Unknown v53 Transform"));
        }
    }
    scene["transforms"] = Value::Array(warps);
    let mut functions = doc["function_graph"].take();
    let owners = graph(
        &mut functions,
        doc.get_mut("function_catalog"),
        &dimensions,
        &rotations,
    )?;
    doc["function_graph"] = functions;
    if let Some(properties) = doc
        .get_mut("motion_properties")
        .and_then(Value::as_object_mut)
    {
        let mut bindings = properties
            .values()
            .filter_map(|p| p["skeletal_binding"].as_str().map(str::to_owned))
            .collect();
        for (owner, props) in properties {
            if owners.contains(owner) && props.is_object() && props["skeletal_binding"].is_null() {
                props["skeletal_binding"] = json!(unique(&mut bindings, id(&props["name"])?));
            }
        }
    }
    let converted = serde_json::to_string(&root).map_err(invalid)?;
    drop(root);
    let mut state = super::functions::decode(&converted)?;
    state.v53_deformers = source_order;
    let (data, _) = state
        .functions
        .as_ref()
        .ok_or_else(|| invalid("Missing v53 graph"))?;
    validate_native_channels(data, &rotations)?;
    Ok(state)
}

// Released v53 allowed full numeric curves on Rotation deformers. Only
// tracks on the pre-existing rig used the restricted interpolation subset.
fn validate_native_channels(
    data: &zipzi_core::state::FunctionData,
    rotations: &HashSet<String>,
) -> Result<()> {
    use zipzi_core::function::FunctionDef;
    let graph = &data.function_graph;
    for (id, fields) in &data.motion_properties {
        let Some(instance) = graph.instances.get(id) else {
            continue;
        };
        let Some(FunctionDef::Composite(root)) = graph.functions.get(&instance.function_id) else {
            continue;
        };
        let calls: BTreeMap<_, _> = root.calls.iter().map(|c| (&c.id, &c.function_id)).collect();
        for app in &instance.applications {
            let Some((bone, _)) = app.target.skeletal_channel() else {
                continue;
            };
            let Some(props) = fields.track_properties.get(&app.id) else {
                continue;
            };
            if rotations.contains(bone) {
                continue;
            }
            if *props != Default::default() {
                return Err(Status::error("INVALID_FUNCTION_LAYOUT", &app.id));
            }
            if let Some(FunctionDef::Curve(c)) =
                calls.get(&app.id).and_then(|f| graph.functions.get(*f))
            {
                if c.segments.iter().any(|s| !s.has_basic_interpolation()) {
                    return Err(Status::error("INVALID_SKELETAL_CLIP", &app.id));
                }
            }
        }
    }
    Ok(())
}

// v53 motions and reusable function outputs addressed Rotation components
// separately from the ordinary shape grids. Retain the original output IDs.
fn property_channel(
    key: &mut Value,
    rotations: &HashSet<String>,
    warps: &BTreeMap<String, (u32, u32)>,
) -> Result<Option<BoneChannel>> {
    use zipzi_core::document::MeshAppearanceChannel;
    if !matches!(
        key["kind"].as_str(),
        Some("rotation" | "deformer_appearance")
    ) {
        return Ok(None);
    }
    let object = id(&key["deformer"])?;
    let channel = if key["kind"] == "deformer_appearance" {
        if warps.contains_key(&object) {
            key["kind"] = json!("warp_appearance");
            return Ok(None);
        }
        let appearance: MeshAppearanceChannel = read(key["channel"].clone())?;
        BoneChannel::ALL
            .into_iter()
            .find(|c| c.appearance() == Some(appearance))
            .ok_or_else(|| invalid("Invalid v53 appearance"))?
    } else {
        match key["channel"].as_str() {
            Some("origin_x") => BoneChannel::X,
            Some("origin_y") => BoneChannel::Y,
            Some("angle") => BoneChannel::Rotation,
            Some("scale") => BoneChannel::ScaleX,
            Some("reflect_x" | "reflect_y") => {
                return Err(Status::error(
                    "UNSUPPORTED_FEATURE",
                    format!("Unsupported v53 Rotation reflection track on {object}"),
                ))
            }
            _ => return Err(invalid("Invalid v53 Rotation channel")),
        }
    };
    if !rotations.contains(&object) {
        return Err(invalid("Missing v53 Rotation"));
    }
    *key = json!({"kind":"bone","bone":object,"channel":channel});
    Ok(Some(channel))
}

// v53 stored no dimensions on an unbound grid. Prefer an unambiguous
// scene layout, otherwise use the closest rectangular factorization.
// Keep every point in its original linear order.
fn unbound_warp_layout(
    forms: &[(WarpShape, Appearance)],
    dimensions: &BTreeMap<String, (u32, u32)>,
) -> Result<(u32, u32)> {
    let Some((shape, _)) = forms.first() else {
        // With no assigned axes there are no rows or points to reshape.
        return Ok((1, 1));
    };
    let n = shape.positions.len();
    let mut layouts = dimensions
        .values()
        .copied()
        .filter(|&(r, c)| (u64::from(r) + 1).checked_mul(u64::from(c) + 1) == Some(n as u64));
    if let Some(layout) = layouts.next().filter(|first| layouts.all(|v| v == *first)) {
        return Ok(layout);
    }
    for height in (2..=1025).rev() {
        let width = n / height;
        if (height..=1025).contains(&width) && n.is_multiple_of(height) {
            return Ok(((height - 1) as u32, (width - 1) as u32));
        }
    }
    Err(invalid("Invalid unbound Warp lattice"))
}

fn samples(
    grid: &mut Value,
    target: String,
    dimensions: &BTreeMap<String, (u32, u32)>,
) -> Result<ShapeSamples> {
    let axes: Vec<GridAxis> = read(grid["table"]["axes"].clone())?;
    let layout = GridLayout::new(&axes);
    let rows = array(&mut grid["table"]["rows"])?;
    if layout.row_count()? != rows.len() {
        return Err(invalid("Incomplete v53 grid"));
    }
    let mut sorted = vec![Value::Null; rows.len()];
    for row in rows {
        let address: Vec<String> = read(
            row.get_mut("samples")
                .ok_or_else(|| invalid("Missing samples"))?
                .take(),
        )?;
        let slot = layout
            .column_slot(&address)
            .ok_or_else(|| invalid("Invalid v53 sample"))?;
        if !sorted[slot].is_null() {
            return Err(invalid("Duplicate v53 sample"));
        }
        sorted[slot] = row.take();
    }
    match grid["kind"].as_str() {
        Some("warp_grid") => {
            let forms = sorted
                .into_iter()
                .map(|mut row| {
                    let obj = row
                        .as_object_mut()
                        .ok_or_else(|| invalid("Invalid Warp row"))?;
                    obj.remove("samples");
                    let a = read::<Appearance>(
                        obj.remove("appearance")
                            .ok_or_else(|| invalid("Missing appearance"))?,
                    )?;
                    Ok((read::<WarpShape>(row)?, a))
                })
                .collect::<Result<Vec<_>>>()?;
            let (r, c) = if target.is_empty() {
                unbound_warp_layout(&forms, dimensions)?
            } else {
                *dimensions
                    .get(&target)
                    .ok_or_else(|| invalid("Missing v53 Warp"))?
            };
            Ok(ShapeSamples::warp(target, r, c, forms))
        }
        Some("rotation_grid") => {
            let poses = sorted
                .into_iter()
                .map(|mut row| pose(row["rotation"].take(), read(row["appearance"].take())?))
                .collect::<Result<Vec<_>>>()?;
            Ok(ShapeSamples::uniform_bone(target, &poses))
        }
        Some("bone_grid") => {
            let poses = sorted
                .into_iter()
                .map(|mut row| read::<old::Local>(row["local"].take()).map(Into::into))
                .collect::<Result<Vec<_>>>()?;
            Ok(ShapeSamples::bone(
                target,
                false,
                &BoneChannel::TRANSFORM,
                &poses,
            ))
        }
        _ => Err(invalid("Expected v53 shape grid")),
    }
}

fn unique(used: &mut HashSet<String>, base: String) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    for i in 2.. {
        let candidate = format!("{base}/{i}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

fn convert_grid(
    grid: &mut Value,
    target: String,
    dimensions: &BTreeMap<String, (u32, u32)>,
) -> Result<ShapeSamples> {
    let mut s = samples(grid, target, dimensions)?;
    let axes = grid["table"]["axes"].take();
    *grid = json!({"kind":"table","axes":axes,"sampling":"ordinary","outputs":std::mem::take(&mut s.outputs)});
    Ok(s)
}

fn graph(
    graph: &mut Value,
    catalog: Option<&mut Value>,
    dimensions: &BTreeMap<String, (u32, u32)>,
    rotations: &HashSet<String>,
) -> Result<HashSet<String>> {
    let mut owners = HashSet::new();
    let mut expanded = BTreeMap::new();
    let mut instances = graph
        .get_mut("instances")
        .and_then(Value::as_object_mut)
        .map(std::mem::take)
        .ok_or_else(|| invalid("Missing instances"))?;
    let defs = graph
        .get_mut("functions")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("Missing functions"))?;
    for def in defs.values_mut() {
        if def["kind"] == "delta" && def["rows"]["type"] == "rotation" {
            def["rows"]["type"] = json!("bone");
        }
    }
    let mut tables = BTreeMap::<String, ShapeSamples>::new();
    let mut outputs = BTreeMap::<String, HashSet<String>>::new();
    let templates = catalog.and_then(Value::as_object_mut).into_iter().flatten();
    for (is_instance, (owner, instance)) in instances
        .iter_mut()
        .map(|entry| (true, entry))
        .chain(templates.map(|entry| (false, entry)))
    {
        let root = if is_instance {
            id(&instance["function_id"])?
        } else {
            owner.clone()
        };
        let Some(apps) = instance.get_mut("applications") else {
            continue;
        };
        let apps = array(apps)?;
        let mut used = apps
            .iter()
            .map(|a| id(&a["id"]))
            .collect::<Result<HashSet<_>>>()?;
        let ports = outputs.entry(root.clone()).or_insert_with(|| {
            defs.get(&root)
                .and_then(|d| d["outputs"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|o| o["id"].as_str().map(str::to_owned))
                .collect()
        });
        // A template and its instances must reuse exactly the same exports.
        let mut expand = |output: &str, field: &str, port: Option<&str>| {
            let fields = expanded
                .entry((root.clone(), output.to_owned()))
                .or_insert_with(BTreeMap::new);
            let (name, _) = fields.entry(field.to_owned()).or_insert_with(|| {
                (
                    unique(ports, format!("{output}/{field}")),
                    port.map(str::to_owned),
                )
            });
            name.clone()
        };
        for mut app in std::mem::take(apps) {
            if app["target"]["kind"] == "property" {
                if let Some(channel) =
                    property_channel(&mut app["target"]["key"], rotations, dimensions)?
                {
                    if is_instance {
                        owners.insert(owner.clone());
                    }
                    if channel == BoneChannel::ScaleX {
                        // One factor drives both axes. Leave the existing track,
                        // keys and source intact and add a second export.
                        let output = id(&app["output_id"])?;
                        let mut y = app.clone();
                        y["id"] = json!(unique(&mut used, format!("{}/scale_y", id(&app["id"])?)));
                        y["output_id"] = json!(expand(&output, "scale_y", None));
                        y["target"]["key"]["channel"] = json!(BoneChannel::ScaleY);
                        apps.push(app);
                        apps.push(y);
                        continue;
                    }
                }
                apps.push(app);
                continue;
            }
            let target = &app["target"];
            let object = match target["kind"].as_str() {
                Some("rotation" | "warp") => id(&target["transform_id"])?,
                Some("bone") => id(&target["bone_id"])?,
                _ => {
                    if target["kind"] == "delta" && target["target_kind"] == "rotation" {
                        app["target"]["target_kind"] = json!("bone")
                    }
                    apps.push(app);
                    continue;
                }
            };
            let output = id(&app["output_id"])?;
            let composite = defs
                .get(&root)
                .ok_or_else(|| invalid("Missing composite"))?;
            let find = |field: &str, key: &str| {
                composite[field]
                    .as_array()
                    .and_then(|a| a.iter().find(|x| x["id"] == key))
                    .ok_or_else(|| invalid("Missing v53 shape call"))
            };
            let export = find("outputs", &output)?;
            let call = id(&export["call_id"])?;
            let function = id(&find("calls", &call)?["function_id"])?;
            let source = id(&export["output_id"])?;
            if !tables.contains_key(&function) {
                let grid = defs
                    .get_mut(&function)
                    .ok_or_else(|| invalid("Missing grid"))?;
                if grid["output_id"] != source
                    || !matches!(
                        grid["kind"].as_str(),
                        Some("warp_grid" | "rotation_grid" | "bone_grid")
                    )
                {
                    return Err(invalid("Invalid shape grid"));
                }
                tables.insert(
                    function.clone(),
                    convert_grid(grid, object.clone(), dimensions)?,
                );
            }
            let mut s = tables[&function].clone();
            match &mut s.target {
                zipzi_core::SpaceParentId::Warp(id) | zipzi_core::SpaceParentId::Bone(id) => {
                    *id = object
                }
            }
            let app_id = id(&app["id"])?;
            app["target"] = json!({"kind":"shape_domain","target":s.target,"enable":s.domain});
            apps.push(app);
            for (field, port) in &s.ports {
                let key = s
                    .property(field)
                    .ok_or_else(|| invalid("Invalid shape property"))?;
                apps.push(json!({
                    "id": unique(&mut used, format!("{app_id}/{field}")),
                    "output_id": expand(&output, field, Some(port)),
                    "target": {"kind":"property","key":key,"contribution":"absolute"}
                }));
            }
        }
    }
    // Definitions survive deleting the last instance or application.
    for (name, def) in defs.iter_mut() {
        if matches!(
            def["kind"].as_str(),
            Some("warp_grid" | "rotation_grid" | "bone_grid")
        ) {
            tables.insert(name.clone(), convert_grid(def, String::new(), dimensions)?);
        }
    }
    for (name, def) in defs.iter_mut() {
        if def["kind"] != "composite" {
            continue;
        }
        let grid_calls = def["calls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| {
                c["function_id"]
                    .as_str()
                    .is_some_and(|f| tables.contains_key(f))
            })
            .map(|c| id(&c["id"]))
            .collect::<Result<HashSet<_>>>()?;
        let Some(out) = def.get_mut("outputs") else {
            continue;
        };
        let out = array(out)?;
        for mut export in std::mem::take(out) {
            let output = id(&export["id"])?;
            if grid_calls.contains(&id(&export["call_id"])?) {
                export["output_id"] = json!("$domain");
            }
            let fields = expanded.remove(&(name.clone(), output));
            out.push(export);
            if let Some(fields) = fields {
                let source = out.last().unwrap().clone();
                for (name, port) in fields.into_values() {
                    let mut extra = source.clone();
                    extra["id"] = json!(name);
                    if let Some(port) = port {
                        extra["output_id"] = json!(port);
                    }
                    out.push(extra);
                }
            }
        }
    }
    graph["instances"] = Value::Object(instances);
    Ok(owners)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_rows_follow_sample_ids_and_share_the_uniform_scale_column() {
        let row = |sample, scale| {
            json!({
                "samples":[sample], "appearance":Appearance::default(),
                "rotation":{"origin":{"x":1.25,"y":2.0},"angle":5.0,"scale":scale,
                            "reflect_x":false,"reflect_y":false}
            })
        };
        let mut g = json!({
            "functions":{
                "root":{"kind":"composite","calls":[{"id":"call","function_id":"grid"}],
                    "outputs":[{"id":"out","call_id":"call","output_id":"pose"}]},
                "grid":{"kind":"rotation_grid","output_id":"pose","table":{
                    "axes":[{"id":"x","unassigned":false,"samples":[{"id":"a","value":0.0},{"id":"b","value":1.0}]}],
                    "rows":[row("b",2.0),row("a",1.0)]}}
            },
            "instances":{"main":{"function_id":"root","applications":[
                {"id":"apply","output_id":"out","target":{"kind":"rotation","transform_id":"pivot"}}
            ]}}
        });
        let mut duplicate = g.clone();
        duplicate["functions"]["grid"]["table"]["rows"][0] = row("a", 3.0);
        assert!(graph(&mut duplicate, None, &BTreeMap::new(), &HashSet::new()).is_err());
        graph(&mut g, None, &BTreeMap::new(), &HashSet::new()).unwrap();
        let defs = &g["functions"];
        assert_eq!(
            defs["grid"]["outputs"]["scale_x"]["values"],
            json!([1.0, 2.0])
        );
        for field in ["scale_x", "scale_y"] {
            assert!(defs["root"]["outputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["id"] == format!("out/{field}") && e["output_id"] == "scale_x"));
        }
    }
}
