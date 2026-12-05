//! Read historical exports at the import boundary. The native evaluator only sees
//! one set of bone, attachment and animation semantics.
use super::regions::invalid;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use zipzi_core::Status;
mod curves;
mod legacy_pose;

pub(super) fn version(text: &str) -> Result<u8, Status> {
    let mut parts = text.split('.');
    let v = match (parts.next(), parts.next()) {
        (Some("3"), Some("5")) => 35,
        (Some("3"), Some("6")) => 36,
        (Some("3"), Some("7")) => 37,
        (Some("3"), Some("8")) => 38,
        (Some("4"), Some("0")) => 40,
        (Some("4"), Some("1")) => 41,
        (Some("4"), Some("2")) => 42,
        (Some("4"), Some("3")) => 43,
        _ => return Err(Status::error("UNSUPPORTED_SPINE_VERSION", text)),
    };
    Ok(v)
}
fn json_text(data: &[u8]) -> Option<&str> {
    let text = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data);
    if text.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        std::str::from_utf8(text).ok()
    } else {
        None
    }
}

pub(super) fn data_version(data: &[u8]) -> Result<u8, Status> {
    #[derive(Deserialize)]
    struct SourceVersion {
        spine: String,
    }
    #[derive(Deserialize)]
    struct Source {
        skeleton: SourceVersion,
    }
    if let Some(text) = json_text(data) {
        let source: Source =
            serde_json::from_str(text).map_err(|e| invalid("skeleton", &e.to_string()))?;
        version(&source.skeleton.spine)
    } else {
        super::binary::version(data)
    }
}

pub(super) fn normalize_data(data: &[u8]) -> Result<Cow<'_, str>, Status> {
    if let Some(text) = json_text(data) {
        return normalize(text);
    }
    super::binary::decode(data).map(Cow::Owned)
}

pub(super) fn normalize(text: &str) -> Result<Cow<'_, str>, Status> {
    zipzi_contract::json::validate_json_syntax(text)
        .map_err(|e| invalid("skeleton", &e.to_string()))?;
    #[derive(Deserialize)]
    struct Probe {
        skeleton: super::Header,
        #[serde(default)]
        ik: Option<serde::de::IgnoredAny>,
        #[serde(default)]
        transform: Option<serde::de::IgnoredAny>,
        #[serde(default)]
        path: Option<serde::de::IgnoredAny>,
        #[serde(default)]
        physics: Option<serde::de::IgnoredAny>,
    }
    let p: Probe = serde_json::from_str(text).map_err(|e| invalid("skeleton", &e.to_string()))?;
    let v = version(&p.skeleton.spine)?;
    if v == 43
        && [p.ik, p.transform, p.path, p.physics]
            .iter()
            .all(Option::is_none)
    {
        return Ok(Cow::Borrowed(text));
    }
    let root: Value =
        serde_json::from_str(text).map_err(|e| invalid("skeleton", &e.to_string()))?;
    Ok(Cow::Owned(upgrade(root, v)?))
}

type Obj = Map<String, Value>;
fn object<'a>(v: &'a mut Value, key: &str) -> Result<&'a mut Obj, Status> {
    v.as_object_mut()
        .ok_or_else(|| invalid(key, "expected an object"))
}
fn array<'a>(v: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>, Status> {
    v.as_array_mut()
        .ok_or_else(|| invalid(key, "expected an array"))
}
fn rename(o: &mut Obj, from: &str, to: &str) -> Result<(), Status> {
    if let Some(v) = o.remove(from) {
        if o.insert(to.into(), v).is_some() {
            return Err(invalid(from, &format!("conflicts with {to}")));
        }
    }
    Ok(())
}
fn groups(
    o: &mut Obj,
    group: &str,
    mut f: impl FnMut(&str, &mut Value) -> Result<(), Status>,
) -> Result<(), Status> {
    if let Some(v) = o.get_mut(group) {
        for (name, items) in object(v, group)? {
            f(name, items)?;
        }
    }
    Ok(())
}
fn mix(o: &mut Obj) -> Result<(), Status> {
    rename(o, "rotateMix", "mixRotate")?;
    rename(o, "translateMix", "mixX")?;
    rename(o, "scaleMix", "mixScaleX")?;
    rename(o, "shearMix", "mixShearY")?;
    Ok(())
}
pub(super) fn upgrade(mut root: Value, v: u8) -> Result<String, Status> {
    let r = object(&mut root, "skeleton data")?;
    if let Some(b) = r.get_mut("bones") {
        for bone in array(b, "bones")? {
            rename(object(bone, "bone")?, "transform", "inherit")?;
        }
    }
    let mut ordered = vec![];
    let mut mappings = std::collections::HashMap::new();
    for kind in ["ik", "transform", "path", "physics"] {
        let Some(mut items) = r.remove(kind) else {
            continue;
        };
        for (index, item) in array(&mut items, kind)?.drain(..).enumerate() {
            let mut c = item
                .as_object()
                .cloned()
                .ok_or_else(|| invalid(kind, "expected constraint"))?;
            let order = c
                .remove("order")
                .map_or(Some(index as u64), |v| v.as_u64())
                .ok_or_else(|| invalid(kind, "invalid constraint order"))?;
            c.insert("type".into(), json!(kind));
            if v < 40 {
                mix(&mut c)?;
            }
            match kind {
                "ik" => {
                    if c.remove("uniform") == Some(Value::Bool(true)) {
                        c.insert("scaleY".into(), json!("uniform"));
                    }
                }
                "transform" => {
                    rename(&mut c, "target", "source")?;
                    rename(&mut c, "relative", "additive")?;
                    if let Some(local) = c.remove("local") {
                        c.insert("localTarget".into(), local.clone());
                        c.insert("localSource".into(), local);
                    }
                    if !c.contains_key("properties") {
                        let name = c
                            .get("name")
                            .and_then(Value::as_str)
                            .ok_or_else(|| invalid("transform", "missing name"))?;
                        mappings.insert(name.to_owned(), super::properties::legacy_properties());
                    }
                }
                "path" => rename(&mut c, "target", "slot")?,
                _ => {}
            }
            ordered.push((order, Value::Object(c)));
        }
    }
    if !ordered.is_empty() {
        if r.contains_key("constraints") {
            return Err(invalid("constraints", "mixed constraint layouts"));
        }
        ordered.sort_by_key(|x| x.0);
        if v == 42 {
            if let Some(bones) = r.get("bones").and_then(Value::as_array) {
                legacy_pose::mark(bones, &mut ordered);
            }
        }
        r.insert(
            "constraints".into(),
            Value::Array(ordered.into_iter().map(|x| x.1).collect()),
        );
    }
    if let Some(skins) = r.get_mut("skins") {
        if v < 38 && skins.is_object() {
            let old = std::mem::take(object(skins, "skins")?);
            *skins = Value::Array(
                old.into_iter()
                    .map(|(name, a)| json!({"name":name,"attachments":a}))
                    .collect(),
            );
        }
        for skin in array(skins, "skins")? {
            groups(object(skin, "skin")?, "attachments", |slot, items| {
                for (name, item) in object(items, slot)? {
                    let o = object(item, name)?;
                    if o.get("type").and_then(Value::as_str) == Some("linkedmesh")
                        || o.contains_key("parent")
                    {
                        rename(o, "parent", "source")?;
                        rename(o, "deform", "timelines")?;
                    }
                }
                Ok(())
            })?;
        }
    }
    groups(r, "animations", |name, anim| {
        curves::animation(object(anim, name)?, v)
    })?;
    object(
        r.get_mut("skeleton")
            .ok_or_else(|| invalid("skeleton", "missing header"))?,
        "skeleton",
    )?
    .insert("spine".into(), json!("4.3.0"));
    super::properties::encode(root, mappings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spine_38_uses_negative_half_turn_and_converts_curve_handles() {
        let source = json!({
            "skeleton":{"spine":"3.8.99"},
            "animations":{"move":{"bones":{"root":{"rotate":[
                {"angle":0,"curve":[0.25,0.25,0.75,0.75]},
                {"time":1,"angle":180},
                {"time":2,"angle":0}
            ]}}}}
        });
        let normalized: Value = serde_json::from_str(&upgrade(source, 38).unwrap()).unwrap();
        let keys = &normalized["animations"]["move"]["bones"]["root"]["rotate"];
        assert_eq!(keys[0]["curve"], json!([0.25, -45., 0.75, -135.]));
        assert_eq!(keys[1]["value"], json!(-180.));
        assert_eq!(keys[2]["value"], json!(-360.));
    }

    #[test]
    fn preserves_solve_order_skin_links_and_half_turns() {
        let skeleton = json!({
            "skeleton":{"spine":"3.7.94"},
            "bones":[{"name":"root","transform":"noScale"}],
            "ik":[{"name":"arm","order":2,"uniform":true}],
            "transform":[{"name":"follow","order":0,"target":"root","local":true,"translateMix":0.5}],
            "path":[{"name":"curve","order":1,"target":"rail"}],
            "skins":{"coat":{"hand":{"glove":{"type":"linkedmesh","parent":"base","deform":false}}}},
            "animations":{"move":{"bones":{"root":{"rotate":[{"angle":0},{"time":1,"angle":-30},{"time":2,"angle":150}]}},
            "deform":{"coat":{"hand":{"glove":[{"curve":[0.25,0.5,0.75,1]},{"time":2}]}}}}}
        });
        let native: Value = serde_json::from_str(&upgrade(skeleton, 37).unwrap()).unwrap();
        assert_eq!(native["bones"][0]["inherit"], "noScale");
        let constraints = native["constraints"].as_array().unwrap();
        assert_eq!(
            constraints.iter().map(|c| &c["name"]).collect::<Vec<_>>(),
            [&json!("follow"), &json!("curve"), &json!("arm")]
        );
        assert_eq!(constraints[0]["source"], "root");
        assert_eq!(constraints[0]["localTarget"], true);
        assert_eq!(constraints[0]["mixX"], 0.5);
        assert_eq!(constraints[1]["slot"], "rail");
        assert_eq!(constraints[2]["scaleY"], "uniform");
        let link = &native["skins"][0]["attachments"]["hand"]["glove"];
        assert_eq!(link["source"], "base");
        assert_eq!(link["timelines"], false);
        let clip = &native["animations"]["move"];
        assert_eq!(clip["bones"]["root"]["rotate"][2]["value"], -210.0);
        assert_eq!(
            clip["attachments"]["coat"]["hand"]["glove"]["deform"][0]["curve"],
            json!([0.5, 0.5, 1.5, 1.0])
        );
    }
}
