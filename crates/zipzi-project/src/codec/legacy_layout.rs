//! Read the grouped document layout used in v22–24. Borrow unchanged JSON
//! fields so geometry and motions still decode directly into their typed records.
use std::collections::BTreeMap;

use serde::de::{value::MapDeserializer, DeserializeOwned, Error};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use zipzi_core::{document::MotionClipView, BlendShapeTargetKind, Status};

use super::state_decode::{decode_wire, DecodedState};
use super::types::{BlendShapeBindingWire, DocumentWire, MeshWire, ProjectWire};

type Fields<'a> = BTreeMap<String, &'a RawValue>;

fn take<'a>(fields: &mut Fields<'a>, name: &'static str) -> serde_json::Result<&'a RawValue> {
    fields
        .remove(name)
        .ok_or_else(|| serde_json::Error::missing_field(name))
}

const ANIMATION_FIELDS: &[&str] = &[
    "expressions",
    "motions",
    "motion_groups",
    "motion_roots",
    "pose",
    "physics",
    "missing_attachments",
    "model3_settings",
    "package_attachments",
];

fn unpack<'a>(
    fields: &mut Fields<'a>,
    group: &'static str,
    names: &[&str],
    strict: bool,
) -> serde_json::Result<()> {
    let nested = Fields::deserialize(take(fields, group)?)?;
    if let Some(key) = names.iter().find(|key| fields.contains_key(**key)) {
        return Err(serde_json::Error::custom(format!(
            "Legacy field {key} must be inside {group}"
        )));
    }
    for (key, value) in nested {
        if names.contains(&key.as_str()) {
            fields.insert(key, value);
        } else if strict {
            return Err(serde_json::Error::custom(format!(
                "Unknown {group} field: {key}"
            )));
        }
    }
    Ok(())
}

const MESH_PROPERTIES: &[&str] = &[
    "texture_repeat",
    "part_id",
    "geometry_parent",
    "deformer_id",
    "appearance",
    "blend_mode",
    "raw_blend_mode",
    "enabled",
    "double_sided",
    "inverted_mask",
    "masks",
    "draw_order",
];

struct LegacyMesh(MeshWire);
impl From<LegacyMesh> for MeshWire {
    fn from(value: LegacyMesh) -> Self {
        value.0
    }
}
impl<'de> Deserialize<'de> for LegacyMesh {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let mut fields = Fields::deserialize(de)?;
        unpack(&mut fields, "properties", MESH_PROPERTIES, false).map_err(D::Error::custom)?;
        // Older Mesh records ignored extension fields outside their properties.
        fields.retain(|name, _| {
            MESH_PROPERTIES.contains(&name.as_str())
                || matches!(
                    name.as_str(),
                    "id" | "runtime_id"
                        | "name"
                        | "texture_asset_id"
                        | "vertex_ids"
                        | "base_positions"
                        | "uvs"
                        | "triangles"
                        | "meshing"
                        | "skinning"
                )
        });
        MeshWire::deserialize(MapDeserializer::new(fields.into_iter()))
            .map(Self)
            .map_err(D::Error::custom)
    }
}

struct LegacyBlend(BlendShapeBindingWire);
impl From<LegacyBlend> for BlendShapeBindingWire {
    fn from(value: LegacyBlend) -> Self {
        value.0
    }
}
impl<'de> Deserialize<'de> for LegacyBlend {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Keyforms<'a> {
            #[serde(rename = "type")]
            kind: BlendShapeTargetKind,
            #[serde(borrow)]
            items: &'a RawValue,
        }
        let mut fields = Fields::deserialize(de)?;
        let kind = fields
            .get("target_kind")
            .ok_or_else(|| D::Error::missing_field("target_kind"))?;
        let kind = BlendShapeTargetKind::deserialize(*kind).map_err(D::Error::custom)?;
        let forms = Keyforms::deserialize(take(&mut fields, "keyforms").map_err(D::Error::custom)?)
            .map_err(D::Error::custom)?;
        if kind != forms.kind {
            return Err(D::Error::custom(
                "BlendShape target_kind differs from keyforms.type",
            ));
        }
        fields.insert("keyforms".into(), forms.items);
        BlendShapeBindingWire::deserialize(MapDeserializer::new(fields.into_iter()))
            .map(Self)
            .map_err(D::Error::custom)
    }
}

type LegacyDocument<M> = DocumentWire<M, LegacyMesh, LegacyBlend>;

pub(super) fn decode<M: DeserializeOwned + Into<MotionClipView>>(
    text: &str,
) -> Result<DecodedState, Status> {
    let parse = || -> serde_json::Result<_> {
        let root: ProjectWire<&RawValue> = serde_json::from_str(text)?;
        let mut fields = Fields::deserialize(root.document)?;
        unpack(&mut fields, "animation_assets", ANIMATION_FIELDS, true)?;
        Ok(ProjectWire {
            format: root.format,
            format_version: root.format_version,
            document: LegacyDocument::<M>::deserialize(MapDeserializer::new(fields.into_iter()))?,
            extra: root.extra,
        })
    };
    decode_wire(parse().map_err(|e| Status::error("INVALID_PROJECT", e.to_string()))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn target_kind_selects_each_keyform_array_even_when_empty() {
        for (kind, form) in [
            ("mesh", json!({"sample_id":"s","positions":[[1.0,2.0]]})),
            ("warp", json!({"sample_id":"s","points":[[2.0,1.0]]})),
            ("rotation", json!({"sample_id":"s","angle":1.5})),
            ("part", json!({"sample_id":"s","draw_order":2.0})),
            ("glue", json!({"sample_id":"s","intensity":0.5})),
            ("offscreen", json!({"sample_id":"s","opacity":0.25})),
        ] {
            for items in [json!([]), json!([form])] {
                let current = json!({
                    "id":"binding", "target_id":"target", "key_table_id":"table",
                    "constraint_ids":[], "target_kind":kind, "keyforms":items,
                });
                let mut legacy = current.clone();
                legacy["keyforms"] = json!({"items":items, "type":kind});
                let upgraded: LegacyBlend = serde_json::from_str(&legacy.to_string()).unwrap();
                assert_eq!(serde_json::to_value(upgraded.0).unwrap(), current);
                let reopened: BlendShapeBindingWire =
                    serde_json::from_value(current.clone()).unwrap();
                assert_eq!(serde_json::to_value(reopened).unwrap(), current);
            }
        }
    }
}
