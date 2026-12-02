use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Spine 4.2 recovers a no-scale bone's applied rotation relative to its authored
/// basis. Later local constraints can read that pose directly, and updating an
/// ancestor can reapply it. Spine 4.3 reconstructs a different local rotation.
pub(super) fn mark(bones: &[Value], constraints: &mut [(u64, Value)]) {
    let bones: HashMap<_, _> = bones
        .iter()
        .filter_map(|bone| Some((bone["name"].as_str()?, bone)))
        .collect();
    let mut later_driven = HashSet::<String>::new();
    let mut later_local_inputs = HashSet::<String>::new();
    for (_, constraint) in constraints.iter_mut().rev() {
        if constraint.get("type").and_then(Value::as_str) == Some("transform")
            && constraint.get("localTarget").and_then(Value::as_bool) != Some(true)
            && driven(constraint).any(|bone| {
                let Some(data) = bones.get(bone) else {
                    return false;
                };
                if !matches!(
                    data["inherit"].as_str(),
                    Some("noScale" | "noScaleOrReflection")
                ) {
                    return false;
                }
                if later_local_inputs.contains(bone) {
                    return true;
                }
                let mut parent = data["parent"].as_str();
                for _ in 0..bones.len() {
                    let Some(name) = parent else { break };
                    if later_driven.contains(name) {
                        return true;
                    }
                    parent = bones.get(name).and_then(|parent| parent["parent"].as_str());
                }
                false
            })
        {
            constraint["zipziLegacySpine42"] = json!(true);
        }
        if constraint["localSource"].as_bool() == Some(true) {
            if let Some(source) = constraint["source"].as_str() {
                later_local_inputs.insert(source.to_owned());
            }
        }
        if constraint["localTarget"].as_bool() == Some(true) || constraint["type"] == "ik" {
            later_local_inputs.extend(driven(constraint).map(str::to_owned));
        }
        later_driven.extend(driven(constraint).map(str::to_owned));
    }
}

fn driven(constraint: &Value) -> impl Iterator<Item = &str> {
    constraint
        .get("bones")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(constraint.get("bone").and_then(Value::as_str))
}
