use serde_json::{json, Value};

/// Convert current track records to the two collections used in legacy test inputs.
pub fn split_motion_tracks(project: &mut Value) {
    fn split(clip: &mut Value) {
        let clip = clip.as_object_mut().unwrap();
        let binding = clip.remove("binding_name");
        let tracks = clip.get_mut("tracks").unwrap().as_array_mut().unwrap();
        if binding.is_none() && tracks.iter().all(|t| t.get("kind").is_none()) {
            return;
        }
        let mut channels = json!({"scalars": [], "attachments": [], "sequences": {}, "deforms": {}, "physics_resets": {}});
        for mut track in std::mem::take(tracks) {
            let kind = track.as_object_mut().unwrap().remove("kind").unwrap();
            match kind.as_str().unwrap() {
                "curve" => tracks.push(track),
                "scalar" => channels["scalars"].as_array_mut().unwrap().push(track),
                "attachment" => channels["attachments"].as_array_mut().unwrap().push(track),
                "draw_order" => channels["draw_order"] = track,
                kind => {
                    let collection = match kind {
                        "physics_reset" => "physics_resets",
                        "sequence" => "sequences",
                        "mesh_deform" => "deforms",
                        "source_deform" => "source_deforms",
                        _ => panic!("unexpected track kind {kind}"),
                    };
                    let target = track.as_object_mut().unwrap().remove("target").unwrap();
                    channels[collection][target.as_str().unwrap()] = track;
                }
            }
        }
        if let Some(name) = binding {
            clip.insert(
                "skeletal".into(),
                json!({"binding_name":name,"channels":channels}),
            );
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
}

/// Reconstruct the v38 record layout for fixtures built from a current save.
pub fn group_v38_fields(project: &mut Value) {
    split_motion_tracks(project);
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
