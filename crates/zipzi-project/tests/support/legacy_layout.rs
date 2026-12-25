use serde_json::{json, Value};

/// Reconstruct the grouped v22–24 layout from a v48 test archive.
pub fn group_v24_fields(project: &mut Value) {
    fn split(clip: &mut Value) {
        assert!(clip.get("binding_name").is_none());
        for track in clip["tracks"].as_array_mut().unwrap() {
            if let Some(kind) = track.as_object_mut().unwrap().remove("kind") {
                assert_eq!(kind, "curve");
            }
        }
    }
    let doc = &mut project["document"];
    for clip in doc["motions"].as_array_mut().unwrap() {
        split(clip);
    }
    for expression in doc["expressions"].as_array_mut().unwrap() {
        if let Some(scene) = expression.pointer_mut("/extensions/ZipziSourceScene") {
            split(scene);
        }
    }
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
    fn downgrade(record: &mut Value, legacy_key: &str) {
        let record = record.as_object_mut().unwrap();
        let parent = match record.remove("geometry_parent") {
            None => json!(""),
            Some(parent) => match parent["kind"].as_str().unwrap() {
                "transform" => parent["id"].clone(),
                kind => panic!("unexpected parent kind {kind}"),
            },
        };
        assert!(record.insert(legacy_key.into(), parent).is_none());
    }
    for mesh in doc["meshes"].as_array_mut().unwrap() {
        downgrade(&mut mesh["properties"], "deformer_id");
    }
    for transform in doc["transforms"].as_array_mut().unwrap() {
        downgrade(transform, "parent_id");
    }
}
