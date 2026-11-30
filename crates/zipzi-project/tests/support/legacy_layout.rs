use serde_json::{json, Value};

/// Reconstruct the v38 record layout for fixtures built from a current save.
pub fn group_v38_fields(project: &mut Value) {
    let doc = project["document"].as_object_mut().unwrap();
    let mut assets = json!({});
    for field in [
        "motions",
        "expressions",
        "motion_groups",
        "motion_roots",
        "physics",
        "pose",
        "model3_settings",
        "missing_attachments",
        "package_attachments",
    ] {
        assets[field] = doc.remove(field).unwrap();
    }
    assert!(doc.insert("animation_assets".into(), assets).is_none());
    for mesh in doc["meshes"].as_array_mut().unwrap() {
        let mut properties = json!({});
        for field in [
            "texture_repeat",
            "part_id",
            "geometry_parent",
            "appearance",
            "blend_mode",
            "raw_blend_mode",
            "enabled",
            "double_sided",
            "inverted_mask",
            "masks",
            "draw_order",
        ] {
            if let Some(value) = mesh.as_object_mut().unwrap().remove(field) {
                properties[field] = value;
            }
        }
        mesh["properties"] = properties;
    }
    if let Some(bindings) = doc.get_mut("blend_bindings") {
        for binding in bindings.as_array_mut().unwrap() {
            let items = binding["keyforms"].take();
            assert!(items.is_array());
            binding["keyforms"] = json!({"type": binding["target_kind"], "items": items});
        }
    }
}
