//! Boundary conversion between model3 runtime IDs and typed document references.
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use zipzi_core::document::ReferenceEntryAllocation;
use zipzi_core::document::{Model3Settings, ModelHitArea, ModelParameterGroup, ModelTargetRef};
use zipzi_core::{state::DocumentState, types::Status};

pub fn runtime_namespace(document: &DocumentState) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    for id in document.parameter_order() {
        ids.insert(
            id.clone(),
            document
                .parameter(id)
                .expect("parameter")
                .runtime_id
                .clone(),
        );
    }
    for id in document.part_order() {
        ids.insert(
            id.clone(),
            document.part(id).expect("part").runtime_id.clone(),
        );
    }
    for id in document.mesh_order() {
        ids.insert(
            id.clone(),
            document.mesh(id).expect("mesh").runtime_id.clone(),
        );
    }
    ids
}

#[derive(Deserialize)]
struct WireGroup {
    #[serde(rename = "Target")]
    target: String,
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Ids")]
    ids: Vec<String>,
    #[serde(flatten)]
    extensions: BTreeMap<String, Value>,
}
#[derive(Deserialize)]
struct WireHitArea {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Id")]
    id: String,
    #[serde(flatten)]
    extensions: BTreeMap<String, Value>,
}

pub fn import_settings(document: &DocumentState, model3: &Value) -> Result<Model3Settings, Status> {
    import_with_namespace(document, model3, &runtime_namespace(document))
}

fn import_with_namespace(
    document: &DocumentState,
    model3: &Value,
    namespace: &BTreeMap<String, String>,
) -> Result<Model3Settings, Status> {
    let resolve = |runtime_id: String, parameter: bool| {
        let order = if parameter {
            document.parameter_order()
        } else {
            document.mesh_order()
        };
        order
            .iter()
            .find(|id| namespace.get(*id) == Some(&runtime_id))
            .map(|id| ModelTargetRef::Resolved {
                object_id: id.clone(),
            })
            .unwrap_or(ModelTargetRef::Unresolved { runtime_id })
    };
    let groups = model3
        .get("Groups")
        .map(|value| -> Result<_, Status> {
            let groups: Vec<WireGroup> = serde_json::from_value(value.clone())
                .map_err(|e| Status::error("INVALID_MODEL3_GROUPS", e.to_string()))?;
            groups
                .into_iter()
                .map(|group| {
                    if group.target != "Parameter" {
                        return Err(Status::error("INVALID_MODEL3_GROUPS", group.target));
                    }
                    Ok(ModelParameterGroup {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: group.name,
                        parameters: group
                            .ids
                            .into_iter()
                            .map(|id| zipzi_core::document::ReferenceEntry::new(resolve(id, true)))
                            .collect(),
                        extensions: group.extensions,
                    })
                })
                .collect::<Result<Vec<_>, Status>>()
        })
        .transpose()?;
    let hit_areas = model3
        .get("HitAreas")
        .map(|value| -> Result<_, Status> {
            let areas: Vec<WireHitArea> = serde_json::from_value(value.clone())
                .map_err(|e| Status::error("INVALID_MODEL3_HIT_AREAS", e.to_string()))?;
            Ok(areas
                .into_iter()
                .map(|area| ModelHitArea {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: area.name,
                    mesh: resolve(area.id, false),
                    extensions: area.extensions,
                })
                .collect())
        })
        .transpose()?;
    let layout = model3
        .get("Layout")
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|e| Status::error("INVALID_MODEL3_LAYOUT", e.to_string()))
        })
        .transpose()?;
    let attachment = |kind: &str| {
        model3["FileReferences"]
            .get(kind)
            .filter(|value| !value.is_null())
            .map(|value| {
                value
                    .as_str()
                    .map(|path| path.to_owned().into())
                    .ok_or_else(|| {
                        Status::error("INVALID_MODEL3_JSON", format!("{kind} must be a string"))
                    })
            })
            .transpose()
    };
    let mut settings = Model3Settings {
        groups,
        hit_areas,
        layout,
        user_data: attachment("UserData")?,
        motion_sync: attachment("MotionSync")?,
        extensions: model3
            .as_object()
            .into_iter()
            .flat_map(|object| object.iter())
            .filter(|(key, _)| {
                key.as_str() != zipzi_moc3::CURSOR_PREVIEW_MODEL3_FIELD
                    && !matches!(
                        key.as_str(),
                        "Version" | "FileReferences" | "Groups" | "Layout" | "HitAreas"
                    )
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        ..Default::default()
    };
    if let Some(references) = model3.get("FileReferences").and_then(Value::as_object) {
        let extensions: Map<String, Value> = references
            .iter()
            .filter(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "Moc"
                        | "Textures"
                        | "Physics"
                        | "Pose"
                        | "DisplayInfo"
                        | "Expressions"
                        | "Motions"
                        | "UserData"
                        | "MotionSync"
                )
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !extensions.is_empty() {
            settings
                .extensions
                .insert("FileReferences".into(), Value::Object(extensions));
        }
    }
    if settings.has_extensions() || settings.runtime_attachment_refs().next().is_some() {
        settings.source_runtime_ids = Some(namespace.clone());
    }
    // Native editing owns one asset per name. Keep the original declaration
    // order for playback when several entries refer to that same asset.
    let repeated = model3["FileReferences"]["Expressions"]
        .as_array()
        .is_some_and(|entries| entries.len() > document.expression_order().len());
    if settings.has_extensions() || repeated {
        settings.source_content = Some(serde_json::to_string(model3).expect("JSON content"));
    }
    Ok(settings)
}

/// Shared, allocation-free opaque-field classification used by export preflight.
fn has_opaque_fields(settings: &Model3Settings) -> bool {
    // Name is a label with no embedded runtime IDs. Other extension payloads
    // remain opaque and must still pass the namespace and strict-export guards.
    settings
        .extensions
        .iter()
        .any(|(key, value)| key != "Name" || !value.is_string())
        || settings
            .groups
            .iter()
            .flatten()
            .any(|group| !group.extensions.is_empty())
        || settings
            .hit_areas
            .iter()
            .flatten()
            .any(|area| !area.extensions.is_empty())
}

/// Check a frozen or prospective namespace without encoding an export file.
/// This does not rebase provenance or relax the export guard.
pub fn validate_settings_namespace(
    settings: &Model3Settings,
    namespace: &BTreeMap<String, String>,
) -> Result<(), Status> {
    // Known fields are remapped by identity. Only opaque payloads need a
    // namespace-wide guard because their embedded IDs cannot be rewritten.
    if (has_opaque_fields(settings) || settings.runtime_attachment_refs().next().is_some())
        && settings
            .source_runtime_ids
            .as_ref()
            .is_some_and(|source| source != namespace)
    {
        return Err(Status::error(
            "MODEL3_NAMESPACE_CHANGED",
            "Opaque model3 metadata or attachment namespace changed",
        ));
    }
    Ok(())
}

pub(crate) fn model_runtime_id(
    document: &DocumentState,
    target: &ModelTargetRef,
    parameter: bool,
) -> Result<String, Status> {
    if let ModelTargetRef::Resolved { object_id } = target {
        let id = if parameter {
            document.parameter(object_id).map(|p| &p.runtime_id)
        } else {
            document.mesh(object_id).map(|m| &m.runtime_id)
        };
        if let Some(id) = id {
            return Ok(id.clone());
        }
    }
    Err(Status::error(
        "UNRESOLVED_MODEL3_TARGET",
        format!("{target:?}"),
    ))
}

pub fn export_settings(document: &DocumentState) -> Result<Map<String, Value>, Status> {
    let settings = document.model3_settings();
    let opaque = has_opaque_fields(settings);
    if opaque || settings.runtime_attachment_refs().next().is_some() {
        validate_settings_namespace(settings, &runtime_namespace(document))?;
    }
    if opaque {
        return Err(Status::error(
            "UNSUPPORTED_MODEL3_FIELD",
            "Unmodeled model3 fields require explicit resolution",
        ));
    }
    let mut output = Map::new();
    if let Some(name) = settings.extensions.get("Name") {
        output.insert("Name".into(), name.clone());
    }
    if let Some(groups) = &settings.groups {
        let wire = groups
            .iter()
            .map(|group| {
                let ids = group
                    .parameters
                    .iter()
                    .map(|target| {
                        model_runtime_id(document, &target.target, true).map_err(|s| {
                            Status::error(
                                s.code,
                                format!("group {} member {}: {}", group.id, target.id, s.message),
                            )
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(serde_json::json!({"Target": "Parameter", "Name": group.name, "Ids": ids}))
            })
            .collect::<Result<Vec<Value>, Status>>()?;
        output.insert("Groups".into(), Value::Array(wire));
    }
    if let Some(layout) = &settings.layout {
        output.insert(
            "Layout".into(),
            serde_json::to_value(layout)
                .map_err(|e| Status::error("INVALID_MODEL3_LAYOUT", e.to_string()))?,
        );
    }
    if let Some(areas) = &settings.hit_areas {
        let wire = areas
            .iter()
            .map(|area| {
                Ok(serde_json::json!({"Name": area.name, "Id": model_runtime_id(document,&area.mesh, false).map_err(|s|Status::error(s.code,format!("hit area {}: {}",area.id,s.message)))?}))
            })
            .collect::<Result<Vec<Value>, Status>>()?;
        output.insert("HitAreas".into(), Value::Array(wire));
    }
    Ok(output)
}

pub(crate) fn validate_motion_sync(bytes: &[u8], path: &str) -> Result<(), Status> {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if serde_json::from_slice::<Map<String, Value>>(text).is_err() {
        return Err(Status::error("INVALID_MOTIONSYNC_JSON", path));
    }
    Ok(())
}

pub fn validate_user_data(document: &DocumentState, bytes: &[u8]) -> Result<(), Status> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| Status::error("INVALID_USERDATA_JSON", error.to_string()))?;
    let items = value
        .get("UserData")
        .and_then(Value::as_array)
        .ok_or_else(|| Status::error("INVALID_USERDATA_JSON", "UserData must be an array"))?;
    let drawables: HashSet<_> = document
        .mesh_order()
        .iter()
        .map(|id| document.mesh(id).expect("mesh").runtime_id.as_str())
        .collect();
    for (index, item) in items.iter().enumerate() {
        if item.get("Target").and_then(Value::as_str) != Some("ArtMesh")
            || !item
                .get("Id")
                .and_then(Value::as_str)
                .is_some_and(|id| drawables.contains(id))
        {
            return Err(Status::error(
                "UNRESOLVED_USERDATA_TARGET",
                format!("UserData[{index}]"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_name_exports_after_runtime_namespace_changes_but_unknown_fields_stay_strict() {
        let mut document = DocumentState::new(
            "00000000-0000-4000-8000-000000000001",
            zipzi_core::ModelSetup::default().into(),
        )
        .unwrap()
        .builder();
        let source = serde_json::json!({"Name":"Original label"});
        let settings = import_settings(&document.preview().unwrap(), &source).unwrap();
        assert!(document.set_model3_settings(settings).is_ok());
        // A label is independent of the parameter namespace captured on import.
        assert!(document
            .create_parameter(zipzi_core::Parameter {
                id: "00000000-0000-4000-8000-000000000002".into(),
                runtime_id: "ParamX".into(),
                name: "X".into(),
                ..Default::default()
            })
            .is_ok());
        assert_eq!(
            export_settings(&document.preview().unwrap()).unwrap()["Name"],
            source["Name"]
        );
        for source in [
            serde_json::json!({"Name":42}),
            serde_json::json!({"Name":"Original label", "Unknown":true}),
        ] {
            let settings = import_settings(&document.preview().unwrap(), &source).unwrap();
            assert!(document.set_model3_settings(settings).is_ok());
            assert_eq!(
                export_settings(&document.preview().unwrap())
                    .unwrap_err()
                    .code,
                "UNSUPPORTED_MODEL3_FIELD"
            );
        }
    }

    #[test]
    fn unknown_file_references_are_preserved_and_block_strict_export() {
        let mut document = DocumentState::new(
            "00000000-0000-4000-8000-000000000001",
            zipzi_core::Canvas::new(100.0, 100.0, zipzi_core::Vec2::default(), 10.0).into(),
        )
        .unwrap()
        .builder();
        let source = serde_json::json!({"FileReferences": {
            "Moc": "model.moc3", "VendorAsset": {"File": "vendor.bin"}
        }});
        let settings = import_settings(&document.preview().unwrap(), &source).unwrap();
        assert_eq!(
            settings.extensions["FileReferences"],
            serde_json::json!({
                "VendorAsset": {"File": "vendor.bin"}
            })
        );
        assert!(document.set_model3_settings(settings).is_ok());
        assert_eq!(
            export_settings(&document.preview().unwrap())
                .unwrap_err()
                .code,
            "UNSUPPORTED_MODEL3_FIELD"
        );
    }
}
