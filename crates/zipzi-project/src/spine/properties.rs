use super::regions::invalid;
use serde::{ser::SerializeMap, Serialize, Serializer};
use serde_json::{json, Value};
use std::collections::HashMap;
use zipzi_core::Status;

// Transform mappings are applied in file order. A serde_json::Value object
// sorts its keys, so serialize these two small ordered maps separately.
#[derive(Default)]
pub(super) struct Ordered<T>(pub(super) Vec<(String, T)>);
impl<T: Serialize> Serialize for Ordered<T> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}
#[derive(Serialize)]
pub(super) struct FromProperty {
    pub(super) offset: f32,
    pub(super) to: Ordered<Value>,
}
pub(super) type Properties = Ordered<FromProperty>;
pub(super) fn legacy_properties() -> Properties {
    Ordered(
        ["rotate", "x", "y", "scaleX", "scaleY", "shearY"]
            .into_iter()
            .map(|field| {
                (
                    field.into(),
                    FromProperty {
                        offset: 0.,
                        to: Ordered(vec![(field.into(), json!({}))]),
                    },
                )
            })
            .collect(),
    )
}
pub(super) fn encode(
    mut root: Value,
    mut ordered: HashMap<String, Properties>,
) -> Result<String, Status> {
    #[derive(Serialize)]
    struct Constraint {
        #[serde(flatten)]
        data: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        properties: Option<Properties>,
    }
    #[derive(Serialize)]
    struct Skeleton {
        #[serde(flatten)]
        data: Value,
        constraints: Vec<Constraint>,
    }
    let mut constraints = Vec::new();
    if ordered.is_empty() {
        return Ok(root.to_string());
    }
    let Some(Value::Array(list)) = root
        .as_object_mut()
        .and_then(|obj| obj.remove("constraints"))
    else {
        return Err(invalid("constraints", "missing constraints"));
    };
    for data in list {
        let properties = if data["type"] == "transform" {
            ordered.remove(data["name"].as_str().unwrap_or(""))
        } else {
            None
        };
        constraints.push(Constraint { data, properties });
    }
    serde_json::to_string(&Skeleton {
        data: root,
        constraints,
    })
    .map_err(|e| invalid("constraints", &e.to_string()))
}
