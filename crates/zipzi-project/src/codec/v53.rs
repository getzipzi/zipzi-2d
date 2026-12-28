//! The first Function writer stored Rotation and Warp under Transform.
//! Preserve IDs and graph calls while splitting their rows into property columns.
use super::{legacy_geometry as old, types::RotationPoseWire, DecodedState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use zipzi_core::{
    function::{GridAxis, GridLayout},
    skeleton::{BoneChannel, BoneRecord},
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
    let scene = &mut doc["scene"];
    if !scene.is_object() {
        return Err(invalid("Missing scene"));
    }
    let transforms = std::mem::take(array(&mut scene["transforms"])?);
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
        // A development writer already emitted typed parents under v53.
        if record["bone"].get("part_visibility").is_none()
            && !record["bone"]["parent_id"].is_object()
        {
            let bone = BoneRecord::try_from(read::<old::Record>(record.take())?)?;
            *record = json!(bone);
        }
    }
    for mut t in transforms {
        let name = id(&t["id"])?;
        if let Some(p) = t.get_mut("parent_id") {
            parent(p)
        }
        let obj = t
            .as_object_mut()
            .ok_or_else(|| invalid("Invalid Transform"))?;
        let Some(mut data) = obj.remove("data") else {
            warps.push(t);
            continue;
        };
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
            bones.push(json!({"part_id":t["part_id"],"display":null,"bone":{
                "id":name,"name":t["name"],"runtime_id":t["runtime_id"],"parent_id":t["parent_id"],
                "base_angle":r["base_angle"],"scale_unit":t.get("rotation_scale_unit").cloned().unwrap_or(json!(1.0)),
                "enabled":t["enabled"],"part_visibility":true,"length":0.0,"inherit":"Direction","setup":setup,"original_shape":original
            }}));
        } else {
            return Err(invalid("Unknown v53 Transform"));
        }
    }
    scene["transforms"] = Value::Array(warps);
    if let Some(prefs) = doc
        .pointer_mut("/editor_state/preferences")
        .and_then(Value::as_object_mut)
    {
        for k in [
            "rotation_bone_lengths",
            "rotation_bone_reference_scales",
            "rotation_bone_angle_offsets",
        ] {
            prefs.remove(k);
        }
    }
    graph(&mut doc["function_graph"], &dimensions)?;
    let converted = serde_json::to_string(&root).map_err(invalid)?;
    drop(root);
    super::functions::decode(&converted)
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
            let &(r, c) = dimensions
                .get(&target)
                .ok_or_else(|| invalid("Missing v53 Warp"))?;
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

fn graph(graph: &mut Value, dimensions: &BTreeMap<String, (u32, u32)>) -> Result<()> {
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
    let mut exports = BTreeMap::new();
    for instance in instances.values_mut() {
        let root = id(&instance["function_id"])?;
        let Some(apps) = instance.get_mut("applications") else {
            continue;
        };
        let apps = array(apps)?;
        for mut app in std::mem::take(apps) {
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
                let mut s = samples(grid, object.clone(), dimensions)?;
                let axes = grid["table"]["axes"].take();
                *grid = json!({"kind":"table","axes":axes,"sampling":"ordinary","outputs":std::mem::take(&mut s.outputs)});
                tables.insert(function.clone(), s);
            }
            let mut s = tables[&function].clone();
            match &mut s.target {
                zipzi_core::SpaceParentId::Warp(id) | zipzi_core::SpaceParentId::Bone(id) => {
                    *id = object
                }
            }
            exports.insert((root.clone(), output.clone()), function);
            let app_id = id(&app["id"])?;
            app["target"] = json!({"kind":"shape_domain","target":s.target,"enable":s.domain});
            apps.push(app);
            for field in s.ports.keys() {
                let key = s
                    .property(field)
                    .ok_or_else(|| invalid("Invalid shape property"))?;
                apps.push(json!({"id":format!("{app_id}/{field}"),"output_id":format!("{output}/{field}"),"target":{"kind":"property","key":key,"contribution":"absolute"}}));
            }
        }
    }
    for (name, def) in defs.iter_mut() {
        if def["kind"] != "composite" {
            continue;
        }
        let Some(out) = def.get_mut("outputs") else {
            continue;
        };
        let out = array(out)?;
        for mut export in std::mem::take(out) {
            let output = id(&export["id"])?;
            if let Some(function) = exports.get(&(name.clone(), output.clone())) {
                export["output_id"] = json!("$domain");
                let call = id(&export["call_id"])?;
                out.push(export);
                // Uniform scale has two property exports reading one column.
                for (field, port) in &tables[function].ports {
                    out.push(
                        json!({"id":format!("{output}/{field}"),"call_id":call,"output_id":port}),
                    );
                }
            } else {
                out.push(export)
            }
        }
    }
    graph["instances"] = Value::Object(instances);
    Ok(())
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
        assert!(graph(&mut duplicate, &BTreeMap::new()).is_err());
        graph(&mut g, &BTreeMap::new()).unwrap();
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
