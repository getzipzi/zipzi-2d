#[path = "support/legacy_wire.rs"]
mod legacy_wire;
mod support;
use serde_json::Value;
use support::*;
use zipzi_core::document::{MotionGroup, MotionRegistration};
use zipzi_core::state::DocumentState;
use zipzi_core::{Canvas, Parameter, Vec2};
use zipzi_project::{export_motion3, import_motion3};
use zipzi_project::{ProjectImporter, TransferFormat, TransferSnapshot};

const DOC: &str = "00000000-0000-4000-8000-000000000c01";
const PARAM: &str = "00000000-0000-4000-8000-000000000c02";
const MOTION: &str = "00000000-0000-4000-8000-000000000c03";

fn document() -> DocumentState {
    let mut document =
        DocumentState::new(DOC, Canvas::new(100.0, 100.0, Vec2::default(), 10.0).into()).unwrap();
    document = prepare(&document, |builder| {
        builder.create_parameter(Parameter {
            id: PARAM.into(),
            runtime_id: "ParamX".into(),
            name: "X".into(),
            ..Default::default()
        })
    });
    document
}

#[test]
fn motion_import_roundtrips_segments_events_and_project() {
    let source = include_str!("../../../fixtures/animation_cpu/typed.motion3.json");
    let imported = import_motion3(&document(), MOTION, "Idle", source).unwrap();
    assert!(imported.diagnostics.is_empty());
    let mut reopened = roundtrip(&imported.candidate);
    assert_eq!(reopened.motion_order(), &[MOTION]);
    assert!(reopened.builder().freeze().is_ok());
    let exported = export_motion3(&reopened, MOTION).unwrap();
    let output: Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(output["Meta"]["TotalUserDataSize"], 6);
    let original: Value = serde_json::from_str(source).unwrap();
    for (actual, expected) in output["Curves"][0]["Segments"]
        .as_array()
        .unwrap()
        .iter()
        .zip(original["Curves"][0]["Segments"].as_array().unwrap())
    {
        assert!((actual.as_f64().unwrap() - expected.as_f64().unwrap()).abs() < 0.000001);
    }
    assert_eq!(output["UserData"][0]["Value"], "你好");
    let track_id = reopened.motion(MOTION).unwrap().tracks[0].id.clone();
    let changed = reopened.motion(MOTION).unwrap().clone();
    assert_eq!(changed.tracks[0].id, track_id);
    let mut invalid = reopened.builder();
    invalid.remove_parameter(PARAM).unwrap();
    assert!(invalid.freeze().is_err());
    reopened = prepare(&reopened, |builder| {
        builder.edit_motion(zipzi_core::document::MotionEdit::DeleteClip {
            clip: MOTION.into(),
        })
    });
    reopened = prepare(&reopened, |builder| builder.remove_parameter(PARAM));
    assert!(reopened.parameter(PARAM).is_none());
}

#[test]
fn restricted_bezier_preserves_unordered_handle_times_across_save_and_export() {
    let source = serde_json::json!({
        "Version": 3,
        "Meta": {
            "Duration": 1, "Fps": 30, "Loop": false, "AreBeziersRestricted": true,
            "CurveCount": 1, "TotalSegmentCount": 1, "TotalPointCount": 4,
            "UserDataCount": 0, "TotalUserDataSize": 0
        },
        "Curves": [{"Target": "Parameter", "Id": "ParamX",
            "Segments": [0., 0., 1., 1.125, 0.25, 0.375, 0.75, 1., 1.]}]
    });
    let imported = import_motion3(&document(), MOTION, "Idle", &source.to_string()).unwrap();
    let reopened = roundtrip(&imported.candidate);
    let clip = reopened.motion(MOTION).unwrap();
    assert!(clip.restricted_beziers);
    let curve = zipzi_animation::CompiledCurve::from_track(&clip.tracks[0], clip.fps);
    let value = zipzi_animation::sample_motion_curve(&curve, 0.25, true);
    assert!((value - 0.2265625).abs() < 1e-6, "{value}");
    let exported: Value =
        serde_json::from_str(&export_motion3(&reopened, MOTION).unwrap()).unwrap();
    assert_eq!(exported["Meta"]["AreBeziersRestricted"], true);
    assert_eq!(
        exported["Curves"][0]["Segments"],
        source["Curves"][0]["Segments"]
    );
}

#[test]
fn motion_edits_respect_embedded_expression_scenes_before_saving() {
    const EXPRESSION: &str = "00000000-0000-4000-8000-000000000c04";
    const PART: &str = "00000000-0000-4000-8000-000000000c05";
    let state = import_motion3(
        &document(),
        MOTION,
        "Blink",
        include_str!("../../../fixtures/animation_cpu/typed.motion3.json"),
    )
    .unwrap()
    .candidate;
    let state =
        zipzi_project::import_expression3(&state, EXPRESSION, "Face", r#"{"Parameters":[]}"#)
            .unwrap()
            .candidate;
    let state = prepare(&state, |builder| {
        builder.create_part(zipzi_core::Part {
            id: PART.into(),
            runtime_id: "FacePart".into(),
            name: "Face Part".into(),
            ..Default::default()
        })
    });
    let mut scene = state.motion(MOTION).unwrap().clone();
    scene.id = EXPRESSION.into();
    scene.name = "Smile".into();
    scene.tracks.truncate(1);
    scene.track_order.clear();
    scene.tracks[0].id = uuid::Uuid::new_v4().to_string();
    scene.tracks[0].initial.id = uuid::Uuid::new_v4().to_string();
    scene.tracks[0].segments = Default::default();
    scene.events.clear();
    let mut visibility = scene.tracks[0].clone();
    visibility.id = uuid::Uuid::new_v4().to_string();
    visibility.initial.id = uuid::Uuid::new_v4().to_string();
    visibility.initial.value = 0.5;
    visibility.target = zipzi_core::document::MotionTrackTarget::Property {
        key: zipzi_core::function::PropertyKey::PartOpacity { part: PART.into() },
    };
    scene.tracks.push(visibility);
    let mut expression = state.expression(EXPRESSION).unwrap().clone();
    for source_scene in [None, Some(scene.clone().into())] {
        let mut conflicting = expression.clone();
        conflicting.source_scene = source_scene;
        conflicting
            .extensions
            .insert("ZipziSourceScene".into(), "opaque".into());
        let mut builder = state.builder();
        builder.replace_expression(conflicting).unwrap();
        assert_eq!(
            builder.freeze().unwrap_err().code,
            "INVALID_EXPRESSION_SOURCE_SCENE"
        );
    }
    expression.source_scene = Some(scene.clone().into());
    let state = roundtrip(&prepare(&state, |builder| {
        builder.replace_expression(expression)
    }));
    let bytes = native_bytes(&state);
    let wire = legacy_wire::v48(&bytes);
    let scene_path = "/document/expressions/0/extensions/ZipziSourceScene";
    assert_eq!(
        wire.pointer(scene_path).unwrap()["tracks"][0]["kind"],
        "curve"
    );
    let mut old = wire;
    old["format_version"] = 47.into();
    let upgraded = roundtrip(&load_native(&replace_project_json(&bytes, &old)).unwrap());
    assert_eq!(
        upgraded.expression(EXPRESSION).unwrap().source_scene(),
        Some(&scene)
    );
    support::verify_function_archive(&upgraded, &Default::default());
    let source = upgraded.expression_motion_source(EXPRESSION).unwrap();
    assert_eq!(source.id, EXPRESSION);
    assert!(upgraded.motion_source(EXPRESSION).is_none());
    let program = upgraded.function_snapshot().unwrap();
    let root = &upgraded.expression_binding(EXPRESSION).unwrap().instance_id;
    assert_ne!(root, EXPRESSION);
    assert!(program.instances().contains_key(EXPRESSION));
    assert!(program.instances()[root].applications.is_empty());
    assert_eq!(source.tracks.iter().len(), 2);
    assert_eq!(Some(source), state.expression_motion_source(EXPRESSION));
    assert!(!upgraded
        .expression_payload(EXPRESSION)
        .unwrap()
        .extensions
        .contains_key("ZipziSourceScene"));
    assert_eq!(
        upgraded.references_to(PART),
        [format!("expression {EXPRESSION} source scene track 1")]
    );
    let mut deletion = upgraded.builder();
    deletion.remove_part(PART).unwrap();
    assert_eq!(deletion.freeze().unwrap_err().code, "MISSING_PART");

    let extensions = std::collections::BTreeMap::from([
        ("Vendor".to_owned(), serde_json::json!({"label": "保留"})),
        (
            "ZipziSourceScene".to_owned(),
            serde_json::to_value(&scene).unwrap(),
        ),
    ]);
    let mut expression = upgraded.expression(EXPRESSION).unwrap().clone();
    let old_fingerprint = serde_json::to_vec(&(
        &expression.name,
        &expression.file_type,
        expression.fade_in,
        expression.fade_out,
        &expression.entries,
        &extensions,
    ))
    .unwrap();
    expression
        .extensions
        .insert("Vendor".into(), extensions["Vendor"].clone());
    expression.opaque_source_ids = Some([(PARAM.to_owned(), "ParamX".into())].into());
    expression.opaque_source_content_hash = Some(zipzi_project::content_sha256(&old_fingerprint));
    let opaque = roundtrip(&prepare(&upgraded, |builder| {
        builder.replace_expression(expression)
    }));
    let exported = zipzi_project::export_expression3(&opaque, EXPRESSION).unwrap();
    let exported: Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(exported["Vendor"], extensions["Vendor"]);
    assert!(exported.get("ZipziSourceScene").is_none());

    let mut clip = state.motion(MOTION).unwrap().clone();
    clip.name = scene.name.clone();
    let mut builder = state.builder();
    builder.replace_authored_motion(clip.clone()).unwrap();
    assert_eq!(builder.freeze().unwrap_err().code, "DUPLICATE_MOTION_NAME");

    clip.name = "Wink".into();
    let renamed = prepare(&state, |builder| {
        builder.replace_authored_motion(clip.clone())
    });
    assert_eq!(roundtrip(&renamed).motion(MOTION), Some(&clip));
    clip.tracks[0].initial.id = scene.tracks[0].initial.id.clone();
    let mut builder = renamed.builder();
    builder.replace_authored_motion(clip).unwrap();
    assert_eq!(builder.freeze().unwrap_err().code, "DUPLICATE_ID");
}

#[test]
fn key_ids_persist_in_project_and_reimport_allocates_fresh_identities() {
    let source = include_str!("../../../fixtures/animation_cpu/typed.motion3.json");
    let imported = import_motion3(&document(), MOTION, "Idle", source).unwrap();
    let clip = imported.candidate.motion(MOTION).unwrap();
    let ids: Vec<_> = clip.tracks[0].keys().map(|key| key.id.clone()).collect();
    assert_eq!(ids.len(), 5);
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        ids.len()
    );
    let project = native_bytes(&imported.candidate);
    let wire = project_json(&project);
    assert_eq!(
        wire["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let reopened = load_native(&project).unwrap();
    assert_eq!(reopened.motion(MOTION), Some(clip));
    assert_eq!(project_json(&native_bytes(&reopened)), wire);
    let again = import_motion3(&reopened, MOTION, "Idle", source).unwrap();
    assert!(again.candidate.motion(MOTION).unwrap().tracks[0]
        .keys()
        .all(|key| !ids.contains(&key.id)));
    let original: Value =
        serde_json::from_str(&export_motion3(&imported.candidate, MOTION).unwrap()).unwrap();
    let exported: Value =
        serde_json::from_str(&export_motion3(&again.candidate, MOTION).unwrap()).unwrap();
    assert_eq!(exported["Curves"], original["Curves"]);
    let mut old = wire.clone();
    old["format_version"] = 10.into();
    assert_eq!(
        load_native(&replace_project_json(&project, &old))
            .unwrap_err()
            .code,
        "UNSUPPORTED_VERSION"
    );
    let mut missing_id = wire;
    missing_id["document"]["function_graph"]["functions"][format!("curve/{}", clip.tracks[0].id)]
        ["initial"]
        .as_object_mut()
        .unwrap()
        .remove("id");
    assert!(load_native(&replace_project_json(&project, &missing_id)).is_err());
}

#[test]
fn key_identity_is_excluded_from_opaque_content_fingerprint() {
    let mut source: Value = serde_json::from_str(include_str!(
        "../../../fixtures/animation_cpu/typed.motion3.json"
    ))
    .unwrap();
    source["Future"] = serde_json::json!({"label": "preserve"});
    let mut document = import_motion3(&document(), MOTION, "Opaque", &source.to_string())
        .unwrap()
        .candidate;
    let exported = export_motion3(&document, MOTION).unwrap();
    let mut clip = document.motion(MOTION).unwrap().clone();
    clip.tracks[0].initial.id = "00000000-0000-4000-8000-00000000f001".into();
    std::sync::Arc::make_mut(&mut clip.tracks[0].segments)[0]
        .end_mut()
        .id = "00000000-0000-4000-8000-00000000f002".into();
    document = prepare(&document, |builder| builder.replace_motion(clip.clone()));
    assert_eq!(export_motion3(&document, MOTION).unwrap(), exported);
    clip.tracks[0].initial.value += 0.1;
    document = prepare(&document, |builder| builder.replace_motion(clip));
    assert_eq!(
        export_motion3(&document, MOTION).unwrap_err().code,
        "OPAQUE_CONTENT_CHANGED"
    );
}

#[test]
fn motion3_preserves_metadata_named_like_the_spine_zero_duration_marker() {
    const FIELD: &str = "ZipziSpineZeroDuration";
    let mut source: Value = serde_json::from_str(include_str!(
        "../../../fixtures/animation_cpu/typed.motion3.json"
    ))
    .unwrap();
    source["Meta"][FIELD] = Value::Bool(true);
    let imported = import_motion3(&document(), MOTION, "Opaque", &source.to_string())
        .unwrap()
        .candidate;
    for document in [&imported, &roundtrip(&imported)] {
        let clip = document.motion(MOTION).unwrap();
        assert!(!clip.spine_zero_source_duration());
        assert!(clip.has_extensions());
        let exported: Value =
            serde_json::from_str(&export_motion3(document, MOTION).unwrap()).unwrap();
        assert_eq!(exported["Meta"][FIELD], source["Meta"][FIELD]);

        let mut clip = clip.clone();
        clip.tracks[0].initial.value += 0.1;
        let changed = prepare(document, |builder| builder.replace_motion(clip));
        assert_eq!(
            export_motion3(&changed, MOTION).unwrap_err().code,
            "OPAQUE_CONTENT_CHANGED"
        );
    }
}

#[test]
fn virtual_motion_targets_roundtrip_and_opaque_namespace_changes_block_export() {
    let source = include_str!("../../../fixtures/animation_cpu/minimal.motion3.json");
    let imported = import_motion3(&document(), MOTION, "Mixed", source).unwrap();
    assert_eq!(imported.diagnostics.len(), 2);
    let exported: Value =
        serde_json::from_str(&export_motion3(&imported.candidate, MOTION).unwrap()).unwrap();
    assert_eq!(exported["Curves"][2]["Id"], "Part0");

    let source = r#"{"Version":3,"Meta":{"Duration":1,"Fps":30,"Loop":false,"AreBeziersRestricted":true,"CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,"UserDataCount":0,"TotalUserDataSize":0},"Curves":[{"Target":"Parameter","Id":"ParamX","Segments":[0,0,0,1,1]}],"Future":{"Label":"保留"}}"#;
    let mut candidate = import_motion3(&document(), MOTION, "Idle", source)
        .unwrap()
        .candidate;
    assert!(export_motion3(&candidate, MOTION).is_ok());
    let mut parameter = candidate.parameter(PARAM).unwrap().clone();
    parameter.runtime_id = "Changed".into();
    candidate = prepare(&candidate, |builder| builder.replace_parameter(parameter));
    assert_eq!(
        export_motion3(&candidate, MOTION).unwrap_err().code,
        "OPAQUE_NAMESPACE_CHANGED"
    );
}

#[test]
fn motion_group_registration_is_separate_and_roundtrips() {
    let source = include_str!("../../../fixtures/animation_cpu/typed.motion3.json");
    let mut candidate = import_motion3(&document(), MOTION, "Idle", source)
        .unwrap()
        .candidate;
    let registration = MotionRegistration {
        id: uuid::Uuid::new_v4().to_string(),
        clip_id: MOTION.into(),
        fade_in: Some(0.5),
        fade_out: Some(0.25),
        sound: None,
        extensions: Default::default(),
    };
    candidate = prepare(&candidate, |builder| {
        builder.set_motion_groups(vec![
            MotionGroup {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Idle".into(),
                entries: vec![registration.clone()],
            },
            MotionGroup {
                id: uuid::Uuid::new_v4().to_string(),
                name: "".into(),
                entries: vec![MotionRegistration {
                    id: uuid::Uuid::new_v4().to_string(),
                    ..registration
                }],
            },
        ])
    });
    let reopened = roundtrip(&candidate);
    assert_eq!(reopened.motion_order().len(), 1);
    assert_eq!(reopened.motion_groups().len(), 2);
    assert_eq!(reopened.motion_groups()[1].name, "");
    assert_eq!(reopened.motion_groups()[1].entries[0].fade_out, Some(0.25));
    assert!(reopened.builder().freeze().is_ok());
}

#[test]
fn model3_motion_package_preserves_shared_file_registrations_and_atomic_import() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let importer = ProjectImporter::default();
    let (result, session, _) =
        importer.import_model3(&root.join("fixtures/external_v50/model.model3.json"));
    assert!(result.status.is_ok(), "{result:?}");
    let session = session.unwrap();
    assert!(result
        .diagnostics
        .iter()
        .any(|d| d.code == "MISSING_MOTION_ATTACHMENT"));
    let runtime_id = session
        .document
        .parameter(&session.document.parameter_order()[0])
        .unwrap()
        .runtime_id
        .clone();
    let source = serde_json::json!({
        "Version":3,"Meta":{"Duration":1,"Fps":30,"Loop":false,"AreBeziersRestricted":true,
            "CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,"UserDataCount":0,"TotalUserDataSize":0},
        "Curves":[{"Target":"Parameter","Id":runtime_id,"Segments":[0,0,0,1,1]}],"UserData":[]
    }).to_string();
    let mut candidate = import_motion3(&session.document, MOTION, "Idle", &source)
        .unwrap()
        .candidate;
    let entry = MotionRegistration {
        id: uuid::Uuid::new_v4().to_string(),
        clip_id: MOTION.into(),
        fade_in: Some(0.4),
        fade_out: None,
        sound: None,
        extensions: Default::default(),
    };
    candidate = prepare(&candidate, |builder| {
        builder.set_motion_groups(vec![
            MotionGroup {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Idle".into(),
                entries: vec![entry.clone()],
            },
            MotionGroup {
                id: uuid::Uuid::new_v4().to_string(),
                name: "TapBody".into(),
                entries: vec![MotionRegistration {
                    id: uuid::Uuid::new_v4().to_string(),
                    ..entry
                }],
            },
        ])
    });
    candidate = prepare(&candidate, |builder| builder.set_motion_roots(vec![]));
    candidate = prepare(&candidate, |builder| {
        builder.set_missing_attachments(Vec::new())
    });
    let exported_state = candidate;
    let temporary =
        std::env::temp_dir().join(format!("zipzi-motion-model3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temporary);
    std::fs::create_dir_all(&temporary).unwrap();
    let package = temporary.join("package");
    TransferSnapshot::new(exported_state, session.resources, session.protected_paths)
        .unwrap()
        .publish(TransferFormat::Runtime, &package)
        .unwrap();
    let model3: Value =
        serde_json::from_slice(&std::fs::read(package.join("model.model3.json")).unwrap()).unwrap();
    assert!(
        (model3["FileReferences"]["Motions"]["Idle"][0]["FadeInTime"]
            .as_f64()
            .unwrap()
            - 0.4)
            .abs()
            < 0.000001
    );
    assert_eq!(
        model3["FileReferences"]["Motions"]["Idle"][0]["File"],
        model3["FileReferences"]["Motions"]["TapBody"][0]["File"]
    );
    let relative = model3["FileReferences"]["Motions"]["Idle"][0]["File"]
        .as_str()
        .unwrap();
    assert_eq!(relative, "motions/Idle.motion3.json");

    let (result, reopened, _) = importer.import_model3(&package.join("model.model3.json"));
    assert!(result.status.is_ok(), "{result:?}");
    let reopened = reopened.unwrap();
    assert_eq!(reopened.document.motion_order().len(), 1);
    assert_eq!(reopened.document.motion_groups().len(), 2);
    let revision = reopened.document.content_id();

    let mut invalid_registration = model3.clone();
    invalid_registration["FileReferences"]["Motions"]["TapBody"][0]["Sound"] =
        "../invalid.wav".into();
    let model_path = package.join("model.model3.json");
    std::fs::write(&model_path, invalid_registration.to_string()).unwrap();
    let (result, failed, _) = importer.import_model3(&model_path);
    assert_eq!(result.status.code, "INVALID_MOTION_SOUND");
    assert!(result
        .status
        .message
        .contains("Motions.TapBody[0] (motions/Idle.motion3.json)"));
    assert!(failed.is_none());

    std::fs::write(&model_path, model3.to_string()).unwrap();
    let mut invalid_clip: Value = serde_json::from_str(&source).unwrap();
    invalid_clip["Meta"]["ZipziSourceKeyRange"] = "invalid".into();
    std::fs::write(package.join(relative), invalid_clip.to_string()).unwrap();
    let (result, failed, _) = importer.import_model3(&model_path);
    assert_eq!(result.status.code, "INVALID_MOTION_SOURCE_RANGE");
    assert!(result
        .status
        .message
        .contains("Motions.Idle[0] (motions/Idle.motion3.json)"));
    assert!(failed.is_none());

    std::fs::write(package.join(relative), "{broken").unwrap();
    let (result, failed, _) = importer.import_model3(&model_path);
    assert!(!result.status.is_ok());
    assert!(failed.is_none());
    assert_eq!(reopened.document.content_id(), revision);
    std::fs::remove_dir_all(temporary).unwrap();
}

#[path = "motion_tests/curve_authoring.rs"]
mod curve_authoring;

#[test]
fn motion3_groups_targets_without_reordering_curves_within_a_target() {
    let source = include_str!("../../../fixtures/animation_cpu/minimal.motion3.json");
    let mut wire: Value = serde_json::from_str(source).unwrap();
    wire["Curves"].as_array_mut().unwrap().reverse();
    let state = import_motion3(&document(), MOTION, "order", &wire.to_string())
        .unwrap()
        .candidate;
    let result: Value = serde_json::from_str(&export_motion3(&state, MOTION).unwrap()).unwrap();
    let ids: Vec<_> = result["Curves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["Id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["Opacity", "ParamX", "Part1", "Part0"]);
    wire["VendorMetadata"] = serde_json::json!({"index":0});
    let state = import_motion3(&document(), MOTION, "opaque", &wire.to_string())
        .unwrap()
        .candidate;
    assert_eq!(
        export_motion3(&state, MOTION).unwrap_err().code,
        "OPAQUE_CURVE_ORDER_CONFLICT"
    );
}

#[test]
fn motion3_rejects_native_payload_on_event_only_motion() {
    use zipzi_core::skeleton::SkeletalEventPayload;
    let state = import_motion3(
        &document(),
        MOTION,
        "events",
        include_str!("../../../fixtures/animation_cpu/typed.motion3.json"),
    )
    .unwrap()
    .candidate;
    let mut clip = state.motion(MOTION).unwrap().clone();
    clip.tracks.clear();
    clip.track_order.clear();
    clip.events[0].skeletal = Some(SkeletalEventPayload {
        int: 1,
        float: 0.,
        string: String::new(),
        audio: None,
        volume: None,
        balance: None,
        legacy_order: None,
        legacy_direct_only: false,
    });
    let event = clip.events[0].id.clone();
    let state = prepare(&state, |builder| builder.replace_authored_motion(clip));
    let err = export_motion3(&state, MOTION).unwrap_err();
    assert_eq!(err.code, "EVENT_PAYLOAD_NOT_REPRESENTABLE");
    assert!(err.path.contains(&event));
}

#[test]
#[ignore = "requires the locally built official Cubism framework_animation_cpu_probe"]
fn hidden_mesh_phase_is_not_equivalent_under_motion_crossfade() {
    use std::{fs, path::PathBuf, process::Command};
    use zipzi_core::state::{AssetContent, AssetRecord, ResourceKey};
    use zipzi_core::{BindingAxis, BindingAxisEditing, Mesh, MeshBinding};
    let uid = || uuid::Uuid::new_v4().to_string();
    let base = document();
    let asset = uid();
    let target = uid();
    let p = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)];
    let axis = BindingAxis::new(PARAM, vec![0., 0.5, 1.]);
    let doc = prepare(&base, |b| {
        b.create_asset(AssetRecord {
            id: asset.clone(),
            name: "tile".into(),
            content: AssetContent::Image {
                resource: ResourceKey::new(),
                width: 1,
                height: 1,
            },
        })?;
        for (id, name, order) in [(target.clone(), "Animated", 0.), (uid(), "Static", 5.)] {
            b.create_mesh(Mesh {
                id,
                runtime_id: name.into(),
                name: name.into(),
                texture_asset_id: asset.clone().into(),
                vertex_ids: vec![1, 2, 3],
                base_positions: p.clone(),
                uvs: p.clone(),
                triangles: vec![[1, 2, 3]],
                draw_order: Some(order),
                ..Default::default()
            })?;
        }
        b.create_binding(MeshBinding {
            id: uid(),
            mesh_id: target.clone(),
            axes: vec![axis.clone()],
            columns: axis
                .samples
                .iter()
                .zip([(0., 0.), (12., 50.), (0., 100.)])
                .map(|(_, (x, order))| {
                    (
                        p.iter().map(|v| Vec2::new(v.x + x, v.y)).collect(),
                        Default::default(),
                        Some(order),
                    )
                })
                .collect(),
        })
    });
    let dir = tempfile::tempdir().unwrap();
    let moc = dir.path().join("model.moc3");
    fs::write(&moc, zipzi_moc3::encode_moc3(&doc).unwrap().bytes).unwrap();
    let paths=[0.,1.].map(|value| {
        let mut input:Value=serde_json::from_str(include_str!("../../../fixtures/animation_cpu/minimal.motion3.json")).unwrap();
        input["Meta"]["CurveCount"]=1.into();
        input["Meta"]["TotalSegmentCount"]=1.into();
        input["Meta"]["TotalPointCount"]=2.into();
        input["Meta"]["FadeInTime"]=serde_json::json!(0.5);
        input["Meta"]["FadeOutTime"]=serde_json::json!(0.5);
        input["Curves"]=serde_json::json!([{"Target":"Parameter","Id":"ParamX","Segments":[0,value,0,1,value]}]);
        let state=import_motion3(&doc,MOTION,"Phase",&input.to_string()).unwrap().candidate;
        let path=dir.path().join(format!("phase-{value}.motion3.json"));
        fs::write(&path,export_motion3(&state,MOTION).unwrap()).unwrap();path
    });
    let exe = std::env::var_os("ZIPZI_FRAMEWORK_ANIMATION_PROBE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/animation-cpu-probe/zipzi_framework_animation_cpu_probe")
        });
    let output = Command::new(exe)
        .arg("--motion-overlay")
        .arg(moc)
        .args(paths)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let trace: Value =
        serde_json::from_str(stdout.lines().find(|s| s.starts_with('{')).unwrap()).unwrap();
    let samples = trace["samples"].as_array().unwrap();
    let x = |s: &Value| s["vertex_x"].as_f64().unwrap();
    // Both endpoint forms have identical positions. The weighted native offsets
    // stay zero. Interpolating a phase parameter visits the middle shape.
    let sample = samples
        .iter()
        .find(|s| (x(s) - x(&samples[0])).abs() > 10.)
        .unwrap();
    eprintln!(
        "Non-affine phase at {} s: parameter {}, displacement {} px",
        sample["time"],
        sample["param_x"],
        x(sample) - x(&samples[0])
    );
    // Native discrete priorities switch at 50% mix. With a third layer at
    // priority 5 the numeric form crosses that layer much earlier.
    let early = samples
        .iter()
        .find(|s| s["param_x"].as_f64().is_some_and(|w| w > 0.05 && w < 0.5))
        .unwrap();
    assert_ne!(early["order"], samples[0]["order"]);
    eprintln!(
        "Numeric order crossed at {} s, weight {}",
        early["time"], early["param_x"]
    );
}

#[test]
fn imported_part_and_parameter_writers_keep_order_on_create_replace_and_reopen() {
    let doc = prepare(&document(), |builder| {
        builder.create_part(zipzi_core::Part {
            id: uuid::Uuid::new_v4().to_string(),
            runtime_id: "ParamX".into(),
            ..Default::default()
        })
    });
    let mut wire: Value = serde_json::from_str(include_str!(
        "../../../fixtures/animation_cpu/minimal.motion3.json"
    ))
    .unwrap();
    wire["Curves"][2]["Id"] = "ParamX".into();
    wire["Curves"][3]["Id"] = "ParamX".into();
    let created = import_motion3(&doc, MOTION, "Imported", &wire.to_string())
        .unwrap()
        .candidate;
    let roots = created.motion_roots().clone();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].clip_id, MOTION);
    // Creating the same pair interactively must still reject the new alias.
    let mut builder = doc.builder();
    assert_eq!(
        builder
            .create_authored_motion(created.motion(MOTION).unwrap().clone())
            .unwrap_err()
            .code,
        "BINDING_CONFLICT"
    );
    for replace in [false, true] {
        let source = if replace {
            wire["Curves"][3]["Segments"][1] = 0.25.into();
            let locked = prepare(&created, |b| {
                let mut editor = created.editor_state().clone();
                editor.objects.entry(MOTION.into()).or_default().locked = true;
                b.set_editor_state(editor)
            });
            let err = import_motion3(&locked, MOTION, "Replaced", &wire.to_string())
                .err()
                .expect("import must honor the motion lock");
            assert_eq!(err.code, "OBJECT_LOCKED");
            import_motion3(&created, MOTION, "Replaced", &wire.to_string())
                .unwrap()
                .candidate
        } else {
            created.clone()
        };
        let reopened = roundtrip(&source);
        assert_eq!(reopened.motion_roots(), &roots);
        let result: Value =
            serde_json::from_str(&export_motion3(&reopened, MOTION).unwrap()).unwrap();
        for i in 1..=3 {
            assert_eq!(result["Curves"][i]["Target"], wire["Curves"][i]["Target"]);
            assert_eq!(result["Curves"][i]["Id"], "ParamX");
            assert_eq!(
                result["Curves"][i]["Segments"][1].as_f64(),
                wire["Curves"][i]["Segments"][1].as_f64()
            );
        }
    }
}

#[test]
#[ignore = "requires ZIPZI_FRAMEWORK_ANIMATION_PROBE built with the official Cubism SDK"]
fn grouped_motion3_matches_official_pose_with_duplicate_and_real_part_controls() {
    use std::{fs, path::Path, process::Command};
    let probe = std::env::var_os("ZIPZI_FRAMEWORK_ANIMATION_PROBE").unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/animation_cpu");
    let dir = tempfile::tempdir().unwrap();
    let baseline = dir.path().join("grouped.motion3.json");
    let mixed = dir.path().join("mixed.motion3.json");
    let encoded = dir.path().join("export.motion3.json");
    let mut wire: Value = serde_json::from_str(include_str!(
        "../../../fixtures/animation_cpu/minimal.motion3.json"
    ))
    .unwrap();
    // Moving the second ParamX ahead of the first changes last-writer behavior.
    let mut curves = wire["Curves"].as_array().unwrap().clone();
    let mut first = curves[1].clone();
    first["Segments"] = serde_json::json!([0, 0.9, 0, 1, 0.9]);
    curves.insert(1, first);
    let mut part = curves[1].clone();
    part["Id"] = "Part0".into();
    curves.insert(3, part);
    wire["Meta"]["CurveCount"] = 6.into();
    wire["Meta"]["TotalSegmentCount"] = 6.into();
    wire["Meta"]["TotalPointCount"] = 12.into();
    wire["Curves"] = curves.clone().into();
    fs::write(&baseline, serde_json::to_string_pretty(&wire).unwrap()).unwrap();
    wire["Curves"] = [4, 1, 5, 2, 0, 3]
        .map(|n| curves[n].clone())
        .to_vec()
        .into();
    fs::write(&mixed, serde_json::to_string_pretty(&wire).unwrap()).unwrap();
    for real in [false, true] {
        let doc = prepare(&document(), |edit| {
            for runtime in ["Part0", "Part1"] {
                edit.create_part(zipzi_core::Part {
                    id: uuid::Uuid::new_v4().to_string(),
                    runtime_id: runtime.into(),
                    ..Default::default()
                })?;
            }
            if real {
                edit.create_parameter(Parameter {
                    id: uuid::Uuid::new_v4().to_string(),
                    runtime_id: "Part0".into(),
                    ..Default::default()
                })?;
            }
            Ok(())
        });
        let doc = import_motion3(&doc, MOTION, "Grouped", &wire.to_string())
            .unwrap()
            .candidate;
        fs::write(&encoded, export_motion3(&doc, MOTION).unwrap()).unwrap();
        let trace = |path: &Path| {
            let mut command = Command::new(&probe);
            let moc = if real {
                command.arg("--real-control");
                "model_real_part_control.moc3"
            } else {
                "model.moc3"
            };
            let run = command
                .arg(fixtures.join(moc))
                .arg(path)
                .arg(fixtures.join("minimal.pose3.json"))
                .output()
                .unwrap();
            assert!(
                run.status.success(),
                "{}: {}",
                path.display(),
                String::from_utf8_lossy(&run.stderr)
            );
            let stdout = String::from_utf8(run.stdout).unwrap();
            serde_json::from_str::<Value>(stdout.lines().find(|s| s.starts_with('{')).unwrap())
                .unwrap()
        };
        let reference = trace(&baseline);
        assert_ne!(trace(&mixed), reference);
        assert_eq!(trace(&encoded), reference);
    }
}

#[test]
fn motion3_rejects_delayed_activation_in_preflight_and_publication() {
    use zipzi_core::function::BeforeFirst;
    use zipzi_project::motion::preflight_motion3;
    let state = import_motion3(
        &document(),
        MOTION,
        "activation",
        include_str!("../../../fixtures/animation_cpu/minimal.motion3.json"),
    )
    .unwrap()
    .candidate;
    let mut clip = state.motion(MOTION).unwrap().clone();
    let track = &mut clip.tracks[0];
    track.before_first = BeforeFirst::Inactive;
    let track_id = track.id.clone();
    let at_zero = prepare(&state, |b| b.replace_authored_motion(clip.clone()));
    assert!(export_motion3(&at_zero, MOTION).is_ok());
    clip.tracks[0].initial.time = 0.5;
    let delayed = prepare(&state, |b| b.replace_authored_motion(clip));
    for error in [
        preflight_motion3(&delayed, MOTION, &Default::default()).unwrap_err(),
        export_motion3(&delayed, MOTION).unwrap_err(),
    ] {
        assert_eq!(error.code, "MOTION_ACTIVATION_NOT_REPRESENTABLE");
        assert!(error.path.contains(&track_id));
    }
}
