use serde_json::Value;
use zipzi_core::document::AllocateModelMetadata;
use zipzi_project::{ProjectImporter, ProjectIo, TransferFormat, TransferSnapshot};

#[test]
fn moc3_entry_prefers_the_matching_filename_then_a_unique_named_entry() {
    use std::fs;
    use zipzi_project::resolve_model3_entry;

    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let moc = root.join("model.moc3");
    fs::write(&moc, []).unwrap();
    fs::write(root.join("other.moc3"), []).unwrap();

    let unnamed = root.join(".model3.json");
    let named = root.join("runtime.model3.json");
    let preferred = root.join("model.model3.json");
    let reference = r#"{"FileReferences":{"Moc":"model.moc3"}}"#;
    fs::write(&unnamed, reference).unwrap();
    fs::write(&preferred, r#"{"FileReferences":{"Moc":"other.moc3"}}"#).unwrap();
    assert_eq!(resolve_model3_entry(&moc).unwrap(), unnamed);

    fs::write(&named, reference).unwrap();
    assert_eq!(resolve_model3_entry(&moc).unwrap(), named);
    assert_eq!(resolve_model3_entry(&unnamed).unwrap(), unnamed);

    fs::write(root.join("alternate.model3.json"), reference).unwrap();
    assert_eq!(resolve_model3_entry(&moc).unwrap_err().code, "MODEL3_ENTRY");

    fs::write(&preferred, reference).unwrap();
    assert_eq!(resolve_model3_entry(&moc).unwrap(), preferred);
}

#[test]
fn null_optional_file_references_import_as_absent() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let source = root.join("fixtures/external_v50");
    let temporary = std::env::temp_dir().join(format!(
        "zipzi-model3-null-references-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temporary);
    std::fs::create_dir_all(&temporary).unwrap();
    std::fs::copy(source.join("model.moc3"), temporary.join("model.moc3")).unwrap();
    std::fs::copy(
        source.join("texture_00.png"),
        temporary.join("texture_00.png"),
    )
    .unwrap();
    let mut model3: Value =
        serde_json::from_slice(&std::fs::read(source.join("model.model3.json")).unwrap()).unwrap();
    for key in [
        "Physics",
        "Pose",
        "DisplayInfo",
        "Expressions",
        "Motions",
        "UserData",
        "MotionSync",
    ] {
        model3["FileReferences"][key] = Value::Null;
    }
    let path = temporary.join("model.model3.json");
    std::fs::write(&path, serde_json::to_vec(&model3).unwrap()).unwrap();

    let importer = ProjectImporter::default();
    let (result, imported, report) = importer.import_model3(&path);
    assert!(imported.is_some());
    assert!(result.status.is_ok(), "{result:?}");
    assert!(result.diagnostics.is_empty(), "{result:?}");
    assert!(result.warnings.is_empty(), "{result:?}");
    assert!(report.unwrap().unimported_attachments.is_empty());
    std::fs::remove_dir_all(temporary).unwrap();
}

#[test]
fn identical_expression_registrations_import_once() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let source = root.join("fixtures/external_v50");
    let temporary = std::env::temp_dir().join(format!(
        "zipzi-model3-duplicate-expressions-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temporary);
    std::fs::create_dir_all(&temporary).unwrap();
    std::fs::copy(source.join("model.moc3"), temporary.join("model.moc3")).unwrap();
    std::fs::copy(
        source.join("texture_00.png"),
        temporary.join("texture_00.png"),
    )
    .unwrap();
    std::fs::write(
        temporary.join("smile.exp3.json"),
        r#"{"Type":"Live2D Expression","Parameters":[{"Id":"ParamX","Value":0.5}]}"#,
    )
    .unwrap();
    let mut model3: Value =
        serde_json::from_slice(&std::fs::read(source.join("model.model3.json")).unwrap()).unwrap();
    model3["FileReferences"]["Physics"] = Value::Null;
    model3["FileReferences"]["Motions"] = Value::Null;
    model3["FileReferences"]["Expressions"] = serde_json::json!([
        {"Name":"Smile","File":"smile.exp3.json"},
        {"Name":"Smile","File":"smile.exp3.json"},
        {"Name":"Grin","File":"smile.exp3.json"}
    ]);
    let path = temporary.join("model.model3.json");
    std::fs::write(&path, serde_json::to_vec(&model3).unwrap()).unwrap();

    let importer = ProjectImporter::default();
    let (result, imported, _) = importer.import_model3(&path);
    assert!(result.status.is_ok(), "{result:?}");
    let document = imported.unwrap().document;
    let names: Vec<_> = document
        .expression_order()
        .iter()
        .map(|id| document.expression(id).unwrap().name.as_str())
        .collect();
    assert_eq!(names, ["Smile", "Grin"]);

    model3["FileReferences"]["Expressions"][1]["File"] = "other.exp3.json".into();
    std::fs::write(&path, serde_json::to_vec(&model3).unwrap()).unwrap();
    let (result, imported, _) = importer.import_model3(&path);
    assert_eq!(result.status.code, "DUPLICATE_EXPRESSION_NAME");
    assert!(imported.is_none());

    std::fs::write(temporary.join("invalid.exp3.json"), r#"{"Type":"\u0000"}"#).unwrap();
    model3["FileReferences"]["Expressions"][1]["File"] = "smile.exp3.json".into();
    model3["FileReferences"]["Expressions"][2]["File"] = "invalid.exp3.json".into();
    std::fs::write(&path, serde_json::to_vec(&model3).unwrap()).unwrap();
    let (result, imported, _) = importer.import_model3(&path);
    assert_eq!(result.status.code, "INVALID_EXPRESSION_TYPE");
    assert!(result
        .status
        .message
        .contains("Expressions[2] (invalid.exp3.json)"));
    assert!(imported.is_none());
    std::fs::remove_dir_all(temporary).unwrap();
}

#[test]
fn model3_import_discovers_unreferenced_animation_sidecars() {
    use std::{fs, path::Path};

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let source = fixtures.join("external_v50");
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    for file in ["model.moc3", "texture_00.png"] {
        fs::copy(source.join(file), root.join(file)).unwrap();
    }
    fs::create_dir_all(root.join("Animation/nested")).unwrap();
    let expression = include_str!("../../../fixtures/animation_cpu/default.exp3.json");
    let motion = include_str!("../../../fixtures/animation_cpu/minimal.motion3.json");
    let discovered_expression = root.join("Smile.exp3.json");
    let discovered_motion = root.join("Animation/nested/待机.MOTION3.JSON");
    fs::write(&discovered_expression, expression).unwrap();
    fs::write(&discovered_motion, motion).unwrap();
    fs::write(root.join("Animation/待机.motion3.json"), motion).unwrap();
    fs::write(root.join("registered.exp3.json"), expression).unwrap();
    fs::write(root.join("Animation/registered.motion3.json"), motion).unwrap();
    fs::write(root.join("Animation/broken.motion3.json"), "{broken").unwrap();
    fs::write(root.join("unrelated.json"), "{}").unwrap();
    let other = root.join("Other");
    fs::create_dir_all(&other).unwrap();
    for file in ["model.moc3", "texture_00.png"] {
        fs::copy(source.join(file), other.join(file)).unwrap();
    }
    let foreign_motion = other.join("foreign.motion3.json");
    let foreign_expression = other.join("foreign.exp3.json");
    fs::write(&foreign_motion, motion).unwrap();
    fs::write(&foreign_expression, expression).unwrap();
    let mut other_model3 = serde_json::json!({
        "Version": 3,
        "FileReferences": {
            "Moc": "model.moc3",
            "Textures": ["texture_00.png"],
            "Expressions": [{"Name": "Foreign", "File": "foreign.exp3.json"}],
            "Motions": {"Idle": [{"File": "foreign.motion3.json"}]}
        }
    });
    fs::write(other.join("other.model3.json"), other_model3.to_string()).unwrap();
    let model3 = serde_json::json!({
        "Version": 3,
        "FileReferences": {
            "Moc": "model.moc3",
            "Textures": ["texture_00.png"],
            "Expressions": [{"Name": "Smile", "File": "./registered.exp3.json"}],
            "Motions": {
                "Idle": [{"File": "./Animation/registered.motion3.json", "FadeInTime": 0.25}]
            }
        }
    });
    fs::write(root.join("model.model3.json"), model3.to_string()).unwrap();
    let path = zipzi_project::resolve_model3_entry(&root.join("model.moc3")).unwrap();
    let (result, imported, _) = ProjectImporter::default().import_model3(&path);
    assert!(result.status.is_ok(), "{result:?}");
    assert!(result
        .diagnostics
        .iter()
        .any(|diagnostic| { diagnostic.asset_id.ends_with("broken.motion3.json") }));

    let imported = imported.unwrap();
    let doc = &imported.document;
    let expressions = doc.expression_order();
    assert_eq!(expressions.len(), 2);
    assert_eq!(doc.expression(&expressions[0]).unwrap().name, "Smile");
    assert!(doc
        .expression(&expressions[1])
        .unwrap()
        .name
        .starts_with("Smile-"));
    assert_eq!(doc.motion_order().len(), 3);
    assert_eq!(doc.motion_groups().len(), 1);
    let idle = &doc.motion_groups()[0];
    assert_eq!(idle.name, "Idle");
    assert_eq!(idle.entries.len(), 1);
    assert_eq!(idle.entries[0].fade_in, Some(0.25));
    assert_eq!(doc.motion_roots().len(), 2);
    assert_eq!(
        doc.motion(&doc.motion_roots()[0].clip_id).unwrap().name,
        "待机"
    );
    assert!(doc
        .motion(&doc.motion_roots()[1].clip_id)
        .unwrap()
        .name
        .starts_with("待机-"));
    assert!(doc.missing_attachments().is_empty());
    for path in [discovered_expression, discovered_motion] {
        assert!(imported
            .protected_paths
            .contains(&path.canonicalize().unwrap()));
    }
    for path in [foreign_expression, foreign_motion] {
        assert!(!imported
            .protected_paths
            .contains(&path.canonicalize().unwrap()));
    }

    let mut invalid_motion: Value = serde_json::from_str(motion).unwrap();
    invalid_motion["Meta"]["ZipziSourceKeyRange"] = "invalid".into();
    fs::write(
        root.join("Animation/invalid.motion3.json"),
        invalid_motion.to_string(),
    )
    .unwrap();
    fs::write(root.join("invalid.exp3.json"), r#"{"Type":"\u0000"}"#).unwrap();
    let (result, imported, _) = ProjectImporter::default().import_model3(&path);
    assert!(result.status.is_ok(), "{result:?}");
    assert!(result.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "INVALID_MOTION_SOURCE_RANGE"
            && diagnostic.asset_id.ends_with("invalid.motion3.json")
    }));
    assert!(result.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "INVALID_EXPRESSION_TYPE" && diagnostic.asset_id == "invalid.exp3.json"
    }));
    let document = imported.unwrap().document;
    assert_eq!(document.motion_order().len(), 3);
    assert_eq!(document.expression_order().len(), 2);

    other_model3["FileReferences"]["Expressions"][0]["File"] = "Other/foreign.exp3.json".into();
    other_model3["FileReferences"]["Motions"]["Idle"][0]["File"] =
        "Other/foreign.motion3.json".into();
    fs::write(root.join("shared.model3.json"), other_model3.to_string()).unwrap();
    let (result, imported, _) = ProjectImporter::default().import_model3(&path);
    assert!(result.status.is_ok(), "{result:?}");
    let doc = imported.unwrap().document;
    assert_eq!(doc.expression_order().len(), 1);
    assert_eq!(doc.motion_order().len(), 1);
    assert!(doc.motion_roots().is_empty());
}

#[test]
fn model3_groups_layout_and_hit_areas_survive_project_and_package() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let source = root.join("fixtures/external_v50");
    let temporary =
        std::env::temp_dir().join(format!("zipzi-model3-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temporary);
    std::fs::create_dir_all(&temporary).unwrap();
    std::fs::copy(source.join("model.moc3"), temporary.join("model.moc3")).unwrap();
    std::fs::copy(
        source.join("texture_00.png"),
        temporary.join("texture_00.png"),
    )
    .unwrap();
    let mut model3: Value =
        serde_json::from_slice(&std::fs::read(source.join("model.model3.json")).unwrap()).unwrap();
    model3["FileReferences"]
        .as_object_mut()
        .unwrap()
        .remove("Physics");
    model3["FileReferences"]
        .as_object_mut()
        .unwrap()
        .remove("Motions");
    model3["Groups"] =
        serde_json::json!([{"Target":"Parameter","Name":"EyeBlink","Ids":["ParamX"]}]);
    model3["Layout"] = serde_json::json!({"CenterX":0.0,"Width":2.0});
    model3["HitAreas"] = serde_json::json!([{"Id":"Mesh0","Name":""}]);
    std::fs::write(
        temporary.join("model.model3.json"),
        serde_json::to_vec_pretty(&model3).unwrap(),
    )
    .unwrap();
    let importer = ProjectImporter::default();
    let (result, imported, _) = importer.import_model3(&temporary.join("model.model3.json"));
    assert!(result.status.is_ok(), "{result:?}");
    let imported = imported.unwrap();
    assert!(
        imported.document.missing_attachments().is_empty(),
        "{:?}",
        imported.document.missing_attachments()
    );
    let mesh_runtime = imported
        .document
        .mesh(&imported.document.mesh_order()[0])
        .unwrap()
        .runtime_id
        .clone();
    let mut settings = imported.document.model3_settings().clone();
    settings.hit_areas = Some(vec![zipzi_core::document::ModelHitArea {
        id: zipzi_core::document::ModelHitArea::allocate().id,
        name: "".into(),
        mesh: zipzi_core::document::ModelTargetRef::Resolved {
            object_id: imported.document.mesh_order()[0].clone(),
        },
        extensions: Default::default(),
    }]);
    let mut builder = imported.document.builder();
    builder.set_model3_settings(settings).unwrap();
    let edited = builder.freeze().unwrap().state;
    let io = ProjectIo::new(temporary.join("cache"), importer.resources.clone());
    let project = temporary.join("project.zipzi");
    assert!(
        io.save(&edited, &imported.resources, &project, None, || true)
            .unwrap()
            .published
    );
    let reopened = io.load(&project, || true).unwrap();
    let package = temporary.join("package");
    let transfer =
        TransferSnapshot::new(reopened.document, reopened.resources, vec![project]).unwrap();
    transfer.publish(TransferFormat::Runtime, &package).unwrap();
    let output: Value =
        serde_json::from_slice(&std::fs::read(package.join("model.model3.json")).unwrap()).unwrap();
    assert_eq!(output["Groups"], model3["Groups"]);
    assert_eq!(output["Layout"], model3["Layout"]);
    assert_eq!(
        output["HitAreas"],
        serde_json::json!([{"Id": mesh_runtime, "Name": ""}])
    );
    let mut invalid = output;
    invalid["FileReferences"]["Physics"] = "../outside.physics3.json".into();
    std::fs::write(
        package.join("model.model3.json"),
        serde_json::to_vec(&invalid).unwrap(),
    )
    .unwrap();
    let (result, imported, _) = importer.import_model3(&package.join("model.model3.json"));
    assert!(imported.is_none());
    assert_eq!(result.status.code, "INVALID_ATTACHMENT_PATH");
    std::fs::remove_dir_all(temporary).unwrap();
}

#[test]
fn sound_userdata_and_motion_sync_are_managed_after_source_is_removed() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let source = root.join("fixtures/external_v50");
    let temporary =
        std::env::temp_dir().join(format!("zipzi-managed-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temporary);
    std::fs::create_dir_all(temporary.join("motions/audio")).unwrap();
    std::fs::copy(source.join("model.moc3"), temporary.join("model.moc3")).unwrap();
    std::fs::copy(
        source.join("texture_00.png"),
        temporary.join("texture_00.png"),
    )
    .unwrap();
    std::fs::copy(
        root.join("fixtures/animation_cpu/loop.motion3.json"),
        temporary.join("idle.motion3.json"),
    )
    .unwrap();
    let sound = b"RIFF\0\0\0\0WAVE";
    let user_data = br#"{"Version":3,"UserData":[]}"#;
    let motion_sync = b"\xef\xbb\xbf{\"Version\":1,\"Meta\":{\"SettingCount\":0},\"Settings\":[]}";
    std::fs::write(temporary.join("motions/audio/a.wav"), sound).unwrap();
    std::fs::write(temporary.join("data.userdata3.json"), user_data).unwrap();
    std::fs::write(temporary.join("data.motionsync3.json"), motion_sync).unwrap();
    let mut model3: Value =
        serde_json::from_slice(&std::fs::read(source.join("model.model3.json")).unwrap()).unwrap();
    model3["FileReferences"]
        .as_object_mut()
        .unwrap()
        .remove("Physics");
    model3["FileReferences"]["Motions"] =
        serde_json::json!({"Idle":[{"File":"idle.motion3.json","Sound":"motions/audio/a.wav"}]});
    model3["FileReferences"]["UserData"] = "data.userdata3.json".into();
    model3["FileReferences"]["MotionSync"] = "data.motionsync3.json".into();
    std::fs::write(
        temporary.join("model.model3.json"),
        serde_json::to_vec_pretty(&model3).unwrap(),
    )
    .unwrap();
    let importer = ProjectImporter::default();
    let (result, imported, _) = importer.import_model3(&temporary.join("model.model3.json"));
    assert!(result.status.is_ok(), "{result:?}");
    let imported = imported.unwrap();
    assert!(
        imported.document.missing_attachments().is_empty(),
        "{:?}",
        imported.document.missing_attachments()
    );
    assert_eq!(imported.document.package_attachments().len(), 3);
    for reference in [
        &imported.document.motion_groups()[0].entries[0].sound,
        &imported.document.model3_settings().user_data,
        &imported.document.model3_settings().motion_sync,
    ] {
        assert!(matches!(
            reference,
            Some(zipzi_core::document::AttachmentRef::Resolved { .. })
        ));
    }
    let io = ProjectIo::new(temporary.join("cache"), importer.resources.clone());
    let project = temporary.join("project.zipzi");
    assert!(
        io.save(
            &imported.document,
            &imported.resources,
            &project,
            None,
            || true
        )
        .unwrap()
        .published
    );
    for path in [
        "model.moc3",
        "texture_00.png",
        "idle.motion3.json",
        "motions/audio/a.wav",
        "data.userdata3.json",
        "data.motionsync3.json",
    ] {
        std::fs::remove_file(temporary.join(path)).unwrap();
    }
    let reopened = io.load(&project, || true).unwrap();
    let package = temporary.join("package");
    let transfer =
        TransferSnapshot::new(reopened.document, reopened.resources, vec![project]).unwrap();
    transfer.publish(TransferFormat::Runtime, &package).unwrap();
    assert_eq!(
        std::fs::read(package.join("motions/audio/a.wav")).unwrap(),
        sound
    );
    assert_eq!(
        std::fs::read(package.join("data.userdata3.json")).unwrap(),
        user_data
    );
    assert_eq!(
        std::fs::read(package.join("data.motionsync3.json")).unwrap(),
        motion_sync
    );
    let model_path = package.join("model.model3.json");
    let exported: Value = serde_json::from_slice(&std::fs::read(&model_path).unwrap()).unwrap();
    assert_eq!(
        exported["FileReferences"]["MotionSync"],
        "data.motionsync3.json"
    );
    let (result, imported, _) = importer.import_model3(&package.join("model.model3.json"));
    assert!(result.status.is_ok(), "{result:?}");
    assert!(imported.unwrap().document.missing_attachments().is_empty());
    std::fs::write(package.join("data.motionsync3.json"), "[]").unwrap();
    let (result, invalid, _) = importer.import_model3(&model_path);
    assert_eq!(result.status.code, "INVALID_MOTIONSYNC_JSON");
    assert!(invalid.is_none());
    std::fs::remove_file(package.join("data.motionsync3.json")).unwrap();
    let (result, missing, _) = importer.import_model3(&model_path);
    assert!(result.status.is_ok());
    let missing = missing.unwrap();
    let failure = match zipzi_project::build_export_plan(&missing.document, &missing.resources) {
        Ok(_) => panic!("published a missing MotionSync attachment"),
        Err(status) => status,
    };
    assert_eq!(failure.code, "MISSING_PACKAGE_ATTACHMENT");
    std::fs::remove_dir_all(temporary).unwrap();
}

#[test]
fn runtime_package_retains_virtual_expression_motion_and_display_ids() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/external_v50");
    for name in ["model.moc3", "texture_00.png"] {
        fs::copy(fixture.join(name), root.join(name)).unwrap();
    }
    let expression = serde_json::json!({"Type":"Live2D Expression","Parameters":[
        {"Id":"ParamVirtual","Value":0.5,"Blend":"Multiply","Note":"keep"}
    ]});
    let cdi = serde_json::json!({"Version":3,"Parts":[{"Id":"UnusedSketch","Name":"Sketch"}]});
    let mut motion: Value = serde_json::from_str(include_str!(
        "../../../fixtures/animation_cpu/minimal.motion3.json"
    ))
    .unwrap();
    motion["Curves"][1]["Id"] = "ParamVirtual".into();
    let refs = serde_json::json!({"Moc":"model.moc3","Textures":["texture_00.png"],
        "DisplayInfo":"source.cdi3.json","Motions":{"Idle":[{"File":"idle.motion3.json"}]},
        "Expressions":[{"Name":"Smile","File":"smile.exp3.json"}]});
    let mut path = root.join("source.model3.json");
    for (name, value) in [
        ("smile.exp3.json", &expression),
        ("source.cdi3.json", &cdi),
        ("idle.motion3.json", &motion),
    ] {
        fs::write(root.join(name), value.to_string()).unwrap();
    }
    fs::write(
        &path,
        serde_json::json!({"Version":3,"FileReferences":refs}).to_string(),
    )
    .unwrap();
    let importer = ProjectImporter::default();
    for generation in 1..=3 {
        let (result, model, _) = importer.import_model3(&path);
        assert!(result.resources_complete(), "{result:?}");
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.code == "UNRESOLVED_PARAMETER"));
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.code == "UNRESOLVED_PART"));
        let model = model.unwrap();
        assert!(model
            .document
            .parameter_by_runtime_id("ParamVirtual")
            .is_none());
        let out = root.join(format!("round-{generation}"));
        TransferSnapshot::new(model.document, model.resources, model.protected_paths)
            .unwrap()
            .publish(TransferFormat::Runtime, &out)
            .unwrap();
        let read = |name: &str| {
            serde_json::from_slice::<Value>(&fs::read(out.join(name)).unwrap()).unwrap()
        };
        let published = read("model.model3.json");
        let files = &published["FileReferences"];
        assert_eq!(
            read(files["DisplayInfo"].as_str().unwrap())["Parts"],
            cdi["Parts"]
        );
        assert_eq!(
            read(files["Expressions"][0]["File"].as_str().unwrap())["Parameters"],
            expression["Parameters"]
        );
        let published_motion = read(files["Motions"]["Idle"][0]["File"].as_str().unwrap());
        let virtual_curve = published_motion["Curves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["Id"] == "ParamVirtual")
            .unwrap();
        assert_eq!(virtual_curve["Target"], "Parameter");
        let segments =
            |curve: &Value| serde_json::from_value::<Vec<f32>>(curve["Segments"].clone()).unwrap();
        assert_eq!(segments(virtual_curve), segments(&motion["Curves"][1]));
        path = out.join("model.model3.json");
    }
}

#[test]
fn moc3_entry_reports_unreadable_json_only_when_no_match_exists() {
    use std::fs;
    use zipzi_project::resolve_model3_entry;

    let dir = tempfile::tempdir().unwrap();
    let moc = dir.path().join("actor.moc3");
    let config = dir.path().join("actor.model3.json");
    fs::write(&moc, []).unwrap();
    // A directory fails a file read even under elevated test runners.
    fs::create_dir(&config).unwrap();
    let error = resolve_model3_entry(&moc).unwrap_err();
    assert_eq!(error.code, "MODEL3_IO");
    assert!(error
        .message
        .starts_with(&format!("Read model3 JSON {}: ", config.display())));

    let other = dir.path().join("other.model3.json");
    fs::write(&other, r#"{"FileReferences":{"Moc":"actor.moc3"}}"#).unwrap();
    assert_eq!(resolve_model3_entry(&moc).unwrap(), other);
}

#[test]
fn model3_read_error_includes_operation_path_and_os_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.model3.json");
    let error = std::fs::read_to_string(&path).unwrap_err();
    let (result, _, _) = ProjectImporter::default().import_model3(&path);
    assert_eq!(result.status.code, "PROJECT_IO");
    assert_eq!(
        result.status.message,
        format!("Read model3 JSON {}: {error}", path.display())
    );
}
