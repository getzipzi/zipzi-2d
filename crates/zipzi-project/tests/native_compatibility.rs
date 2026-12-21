#[path = "support/legacy_wire.rs"]
mod legacy_wire;
mod support;

use serde_json::{json, Value};
use std::fs;
use support::*;
use zipzi_core::state::DocumentState;
use zipzi_project::{export_motion3, ProjectIo, ResourceStore};

// Written and exported by the v0.5.0-alpha.1 release with an opaque motion3 field.
const V22: &[u8] = include_bytes!("../../../fixtures/animation_curves/v22-motion.zipzi");
const MOTION3: &str = include_str!("../../../fixtures/animation_curves/v22-motion.motion3.json");
const MOTION: &str = "00000000-0000-4000-8000-000000000c03";
const LEGACY_TRACK: &str = "/document/animation_assets/motions/0/tracks/0";

fn v42_project_json(bytes: &[u8]) -> Value {
    let mut wire = legacy_wire::v48(bytes);
    support::legacy_layout::split_motion_tracks(&mut wire);
    wire["format_version"] = 42.into();
    wire
}

fn stored_track<'a>(wire: &'a Value, kind: &str) -> &'a Value {
    wire["document"]["motions"][0]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|track| track["kind"] == kind)
        .unwrap()
}

#[test]
fn v22_motion_keeps_key_identity_playback_and_export_through_current_save() {
    let original = project_json(V22);
    let document = load_native(V22).unwrap();
    let saved = native_bytes(&document);
    let upgraded = project_json(&saved);
    assert_eq!(original["format_version"], 22);
    assert_eq!(
        upgraded["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let before = original.pointer(LEGACY_TRACK).unwrap();
    let defs = &upgraded["document"]["function_graph"]["functions"];
    let call = &defs[format!("motion/{MOTION}")]["calls"][0];
    let after = &defs[call["function_id"].as_str().unwrap()];
    assert_eq!(before["id"], call["id"]);
    assert_eq!(before["initial"], after["initial"]);
    let old_segments = before["segments"].as_array().unwrap();
    let new_segments = after["segments"].as_array().unwrap();
    assert_eq!(new_segments.len(), old_segments.len());
    for (old, new) in old_segments.iter().zip(new_segments) {
        assert_eq!(new["end"], old["end"]);
        assert_eq!(new["curve"]["kind"], old["kind"]);
        assert_eq!(new["frame_step"], json!({"kind":"off"}));
        if old["kind"] == "bezier" {
            assert_eq!(new["curve"]["control1"], old["control1"]);
            assert_eq!(new["curve"]["control2"], old["control2"]);
            assert_eq!(new["curve"]["preset"], Value::Null);
        }
    }
    let reopened = load_native(&saved).unwrap();
    assert_eq!(document.motion(MOTION), reopened.motion(MOTION));
    let clip = reopened.motion(MOTION).unwrap();
    let digest = clip.opaque_source_content_hash.as_deref().unwrap();
    assert_eq!(digest.len(), 64);
    assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));

    let curve = zipzi_animation::CompiledCurve::from_track(&clip.tracks[0], clip.fps);
    // Subframes and exact segment boundaries sampled by the same v22 release.
    for (t, expected) in [
        (0., 0.),
        (0.125, 0.5),
        (0.25, 1.0000004),
        (0.375, 1.05),
        (0.5, 0.5),
        (0.625, 0.5),
        (0.749, 0.5),
        (0.75, 0.9),
        (0.875, 0.9),
        (1., 0.9),
    ] {
        let actual = zipzi_animation::sample_motion_curve(&curve, t, clip.restricted_beziers);
        assert!(
            (actual - expected).abs() < 1e-6,
            "time={t}, actual={actual}"
        );
    }
    let exported: Value =
        serde_json::from_str(&export_motion3(&reopened, MOTION).unwrap()).unwrap();
    assert_eq!(exported, serde_json::from_str::<Value>(MOTION3).unwrap());
    let assets = &original["document"]["animation_assets"];
    assert_eq!(upgraded["document"]["motion_roots"], assets["motion_roots"]);
    let events = &defs[format!("events/{MOTION}")]["events"];
    assert_eq!(events, &assets["motions"][0]["events"]);
    assert_eq!(project_json(&native_bytes(&reopened)), upgraded);
}

#[test]
fn historical_v22_projects_upgrade_in_place_with_identical_resources() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/observe_inspection/projects");
    let temp = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    for name in [
        "masked-offscreen.zipzi",
        "pixel-binding.zipzi",
        "rotated-warp.zipzi",
    ] {
        let original = fs::read(fixtures.join(name)).unwrap();
        let path = temp.path().join(name);
        fs::write(&path, &original).unwrap();
        let old = io.load(&path, || true).unwrap();
        assert!(old.diagnostics.is_empty());
        assert_eq!(fs::read(&path).unwrap(), original);
        io.save(
            &old.document,
            &old.resources,
            &path,
            Some(&old.metadata.fingerprint),
            || true,
        )
        .unwrap();
        let mut expected = project_json(&original);
        assert_eq!(expected["format_version"], 22);
        expected["format_version"] = 48.into();
        let saved = fs::read(&path).unwrap();
        let mut actual = legacy_wire::v48(&saved);
        move_geometry_parents_to_legacy(&mut actual);
        assert_eq!(actual, expected, "{name}");
        let reopened = io.load(&path, || true).unwrap();
        assert!(reopened.diagnostics.is_empty());
        assert!(reopened.stats.unique_assets > 0);
        assert_eq!(reopened.stats.unique_assets, old.stats.unique_assets);
        assert_eq!(reopened.stats.asset_bytes, old.stats.asset_bytes);
    }
}

#[test]
fn legacy_transform_hierarchy_roundtrips_as_typed_geometry_parents() {
    let archive =
        include_bytes!("../../../fixtures/observe_inspection/projects/rotated-warp.zipzi");
    let mut old = project_json(archive);
    let rotation = old["document"]["transforms"][0]["id"].clone();
    let warp = old["document"]["transforms"][1]["id"].clone();
    let mesh = old["document"]["meshes"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for version in 22..=35 {
        old["format_version"] = version.into();
        let loaded = load_native_with_resources(&replace_project_json(archive, &old)).unwrap();
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let wire = legacy_wire::v48(&saved);
        assert_eq!(
            project_json(&saved)["format_version"],
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        let transforms = wire["document"]["transforms"].as_array().unwrap();
        assert!(transforms.iter().all(|t| t.get("parent_id").is_none()));
        assert!(transforms[0].get("geometry_parent").is_none());
        assert_eq!(
            transforms[1]["geometry_parent"],
            json!({"kind":"transform","id":rotation})
        );
        let properties = &wire["document"]["meshes"][0];
        assert!(properties.get("properties").is_none());
        assert!(properties.get("deformer_id").is_none());
        assert_eq!(
            properties["geometry_parent"],
            json!({"kind":"transform","id":warp})
        );
        let reopened = load_native(&saved).unwrap();
        for id in loaded.document.transform_order() {
            assert_eq!(reopened.transform(id), loaded.document.transform(id));
        }
        assert_eq!(reopened.mesh(&mesh), loaded.document.mesh(&mesh));
    }
}

#[test]
fn geometry_parent_fields_must_match_the_document_version() {
    let archive =
        include_bytes!("../../../fixtures/observe_inspection/projects/rotated-warp.zipzi");
    let loaded = load_native_with_resources(archive).unwrap();
    let current = legacy_wire::v48(&native_bytes_with_resources(
        &loaded.document,
        &loaded.resources,
    ));
    let mut old = project_json(archive);
    old["format_version"] = 35.into();
    for (path, legacy_key) in [
        ("/document/meshes/0/properties", "deformer_id"),
        ("/document/transforms/1", "parent_id"),
    ] {
        let current_path = path.trim_end_matches("/properties");
        let tagged = &current.pointer(current_path).unwrap()["geometry_parent"];
        let id = &tagged["id"];
        let rejected = |wire: &Value| {
            assert_eq!(
                load_native(&replace_project_json(archive, wire))
                    .unwrap_err()
                    .code,
                "INVALID_PROJECT",
                "{path}"
            );
        };
        for malformed in [
            Value::Null,
            json!(""),
            id.clone(),
            json!({"bone_id": id}),
            json!({"kind":"transform"}),
            json!({"kind":"transform","id":""}),
            json!({"kind":"bone","id":id}),
            json!({"kind":"part","id":id}),
            json!({"kind":{"transform":null},"id":id}),
            json!({"kind":"transform","id":id,"extra":true}),
            json!(["transform", id]),
        ] {
            let mut invalid = current.clone();
            invalid.pointer_mut(current_path).unwrap()["geometry_parent"] = malformed;
            rejected(&invalid);
        }
        for (base, geometry_parent, legacy_parent) in [
            (&current, Some(tagged), Some(id)),
            (&current, None, Some(id)),
            (&old, Some(tagged), Some(id)),
            (&old, Some(tagged), None),
            (&old, None, Some(tagged)),
            (&old, None, None),
        ] {
            let mut invalid = base.clone();
            let path = if base["format_version"] == 35 {
                path
            } else {
                current_path
            };
            let fields = invalid.pointer_mut(path).unwrap().as_object_mut().unwrap();
            for (key, value) in [
                ("geometry_parent", geometry_parent),
                (legacy_key, legacy_parent),
            ] {
                fields.remove(key);
                if let Some(value) = value {
                    fields.insert(key.into(), value.clone());
                }
            }
            rejected(&invalid);
        }
    }
}

#[test]
fn each_native_version_enforces_its_own_segment_schema() {
    let original = project_json(V22);
    let current = legacy_wire::v48(&native_bytes(&load_native(V22).unwrap()));
    let segment_path = format!("{LEGACY_TRACK}/segments/0");
    let old_segment = original.pointer(&segment_path).unwrap();
    let current_path = "/document/motions/0/tracks/0/segments/0";
    let new_segment = current.pointer(current_path).unwrap();
    let end = &old_segment["end"];
    let mut missing_id = old_segment.clone();
    missing_id["end"].as_object_mut().unwrap().remove("id");
    for (base, replacement) in [
        (&original, missing_id),
        (&original, json!({"kind":"auto_smooth","end":end})),
        (&original, new_segment.clone()),
        (
            &original,
            json!({"kind":"linear","frame_step":{"kind":"off"},"end":end}),
        ),
        (&current, old_segment.clone()),
    ] {
        let mut invalid = base.clone();
        let path = if base["format_version"] == 22 {
            &segment_path
        } else {
            current_path
        };
        *invalid.pointer_mut(path).unwrap() = replacement;
        assert_eq!(
            load_native(&replace_project_json(V22, &invalid))
                .unwrap_err()
                .code,
            "INVALID_PROJECT"
        );
    }
    {
        let version = zipzi_project::codec::CURRENT_DOCUMENT_VERSION;
        let mut mislabeled = original.clone();
        mislabeled["format_version"] = version.into();
        assert_eq!(
            load_native(&replace_project_json(V22, &mislabeled))
                .unwrap_err()
                .code,
            "INVALID_PROJECT"
        );
    }
    for version in [
        21,
        40,
        49,
        50,
        51,
        52,
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION + 1,
    ] {
        let mut unsupported = original.clone();
        unsupported["format_version"] = version.into();
        assert_eq!(
            load_native(&replace_project_json(V22, &unsupported))
                .unwrap_err()
                .code,
            "UNSUPPORTED_VERSION"
        );
    }
}

#[test]
fn v22_opaque_provenance_survives_edits_and_restoration() {
    let mut old = project_json(V22);
    old.pointer_mut(LEGACY_TRACK).unwrap()["initial"]["value"] = 0.125.into();
    let imported = load_native(&replace_project_json(V22, &old)).unwrap();
    let reopened = roundtrip(&imported);
    assert_eq!(
        export_motion3(&reopened, MOTION).unwrap_err().code,
        "OPAQUE_CONTENT_CHANGED"
    );
    let mut clip = reopened.motion(MOTION).unwrap().clone();
    clip.tracks[0].initial.value = 0.;
    let restored = prepare(&reopened, |builder| builder.replace_motion(clip.clone()));
    assert!(export_motion3(&restored, MOTION).is_ok());
    std::sync::Arc::make_mut(&mut clip.tracks[0].segments)[0].frame_step =
        zipzi_contract::motion_curve::MotionFrameStep::EveryFrames { frames: 2 };
    let stepped = prepare(&restored, |builder| builder.replace_motion(clip));
    assert_eq!(
        export_motion3(&stepped, MOTION).unwrap_err().code,
        "OPAQUE_CONTENT_CHANGED"
    );

    let mut old = project_json(V22);
    old["document"]["parameters"][0]["runtime_id"] = "Renamed".into();
    let renamed = load_native(&replace_project_json(V22, &old)).unwrap();
    assert_eq!(
        export_motion3(&roundtrip(&renamed), MOTION)
            .unwrap_err()
            .code,
        "OPAQUE_NAMESPACE_CHANGED"
    );
}

#[test]
fn v23_meshes_retain_legacy_sampling_and_v24_preserves_explicit_addressing() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/observe_inspection/projects/pixel-binding.zipzi");
    let archive = fs::read(source).unwrap();
    let mut wire = project_json(&archive);
    wire["format_version"] = 23.into();
    let path = tempfile::tempdir().unwrap();
    let file = path.path().join("sampling.zipzi");
    fs::write(&file, replace_project_json(&archive, &wire)).unwrap();
    let io = ProjectIo::new(path.path().join("cache"), ResourceStore::default());
    let old = io.load(&file, || true).unwrap();
    let id = old.document.mesh_order()[0].clone();
    let mut mesh = old.document.mesh(&id).unwrap().clone();
    assert_eq!(mesh.texture_repeat, None);
    let mut builder = old.document.builder();
    mesh.texture_repeat = Some(false);
    builder.replace_mesh(mesh).unwrap();
    let updated = builder.freeze().unwrap().state;
    io.save(
        &updated,
        &old.resources,
        &file,
        Some(&old.metadata.fingerprint),
        || true,
    )
    .unwrap();
    assert_eq!(
        project_json(&fs::read(&file).unwrap())["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let reopened = io.load(&file, || true).unwrap();
    assert_eq!(
        reopened.document.mesh(&id).unwrap().texture_repeat,
        Some(false)
    );
}

#[test]
fn v24_document_opens_saves_as_current_and_reopens() {
    let archive = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/observe_inspection/projects/pixel-binding.zipzi"),
    )
    .unwrap();
    let mut wire = project_json(&archive);
    wire["format_version"] = 24.into();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("old.zipzi");
    std::fs::write(&path, replace_project_json(&archive, &wire)).unwrap();
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    let old = io.load(&path, || true).unwrap();
    let bytes = native_bytes_with_resources(&old.document, &old.resources);
    assert_eq!(
        project_json(&bytes)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let reopened = load_native(&bytes).unwrap();
    assert_eq!(old.document.mesh_order(), reopened.mesh_order());
    for id in reopened.mesh_order() {
        assert_eq!(old.document.mesh(id), reopened.mesh(id));
    }
}

#[test]
fn v26_bone_parents_roundtrip_as_explicit_geometry() {
    let imported = actor_without_slot_members("neutral-tint.json");
    let archive = native_bytes_with_resources(&imported.document, &imported.resources);
    let mut wire = legacy_wire::v48(&archive);
    move_channels_to_legacy_rig(&mut wire);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("legacy.zipzi");
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    wire["format_version"] = 26.into();
    fs::write(&path, replace_project_json(&archive, &wire)).unwrap();
    let loaded = io.load(&path, || true).unwrap();
    let old = loaded.document;
    assert_eq!(old.rig(), imported.document.rig());
    let rig = old.rig().unwrap();
    let bone = &rig.bones[0].id;
    let mut mesh = old.mesh(&old.mesh_order()[0]).unwrap().clone();
    mesh.id = "00000000-0000-4000-8000-000000000070".into();
    mesh.runtime_id = "hat".into();
    mesh.parent_id = Some(zipzi_core::SpaceParentId::Bone(bone.clone()));
    let mut builder = old.builder();
    builder.create_mesh(mesh.clone()).unwrap();
    let updated = builder.freeze().unwrap().state;
    let bytes = native_bytes_with_resources(&updated, &loaded.resources);
    let current = legacy_wire::v48(&bytes);
    let meshes = current["document"]["meshes"].as_array().unwrap();
    let i = meshes.iter().position(|m| m["id"] == mesh.id).unwrap();
    let properties = format!("/document/meshes/{i}");
    assert_eq!(
        project_json(&bytes)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert_eq!(
        current.pointer(&properties).unwrap()["geometry_parent"],
        json!({"kind": "bone", "id": bone})
    );
    assert!(current
        .pointer(&properties)
        .unwrap()
        .get("deformer_id")
        .is_none());
    let reopened = load_native(&bytes).unwrap();
    assert_eq!(reopened.mesh(&mesh.id), Some(&mesh));
    assert_eq!(reopened.rig(), old.rig());
    let mut v35 = current.clone();
    move_geometry_parents_to_legacy(&mut v35);
    v35["format_version"] = 35.into();
    let previous = load_native_with_resources(&replace_project_json(&bytes, &v35)).unwrap();
    let saved = native_bytes_with_resources(&previous.document, &previous.resources);
    assert_eq!(legacy_wire::v48(&saved), current);
    assert_eq!(load_native(&saved).unwrap().mesh(&mesh.id), Some(&mesh));
    let mut v26 = current.clone();
    v26["format_version"] = 26.into();
    move_channels_to_legacy_rig(&mut v26);
    let old_with_hat = load_native(&replace_project_json(&bytes, &v26)).unwrap();
    assert_eq!(old_with_hat.mesh(&mesh.id), Some(&mesh));
    for (version, value) in [
        (25, json!({"bone_id":bone})),
        (26, json!(bone)),
        (26, json!({"bone_id":mesh.id})),
        (26, json!({"bone_id":bone,"extra":true})),
    ] {
        let mut invalid = current.clone();
        invalid["format_version"] = version.into();
        move_channels_to_legacy_rig(&mut invalid);
        for m in invalid["document"]["meshes"].as_array_mut().unwrap() {
            if m["id"] != mesh.id {
                m["properties"]["deformer_id"] = json!("");
            }
        }
        invalid.pointer_mut(&properties).unwrap()["properties"]["deformer_id"] = value;
        assert!(load_native(&replace_project_json(&bytes, &invalid)).is_err());
    }
}

/// Keep the fixture's bones, slots, placeholders and motions, with ordinary meshes
/// and no switchable geometry. These records can roundtrip through older formats.
fn actor_without_slot_members(fixture: &str) -> zipzi_project::LoadedProject {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating")
        .join(fixture);
    let actor = zipzi_project::ProjectImporter::default()
        .import_spine(&path)
        .unwrap();
    let archive = native_bytes_with_resources(&actor.document, &actor.resources);
    let mut wire = v42_project_json(&archive);
    let doc = &mut wire["document"];
    for slot in doc["slots"].as_array_mut().unwrap() {
        slot.as_object_mut().unwrap().remove("members");
    }
    for skin in doc["skins"].as_array_mut().unwrap() {
        skin["skin"]["entries"] = json!([]);
    }
    for motion in doc["motions"].as_array_mut().unwrap() {
        let channels = motion["skeletal"]["channels"].as_object_mut().unwrap();
        channels.remove("sequences");
        channels.remove("source_deforms");
        // Build a genuine historical scalar payload with the old importer's nine knots.
        for track in channels["scalars"].as_array_mut().unwrap() {
            let mut curve: zipzi_core::skeleton::ScalarCurve =
                serde_json::from_value(track["curve"].take()).unwrap();
            let mut start = curve.initial;
            for segment in std::sync::Arc::make_mut(&mut curve.segments) {
                if segment.spine_bezier.is_some() {
                    let samples = segment.samples(start).collect();
                    segment.spine_bezier = None;
                    segment.interior = samples;
                }
                start = segment.end;
            }
            track["curve"] = json!(curve);
        }
    }
    load_native_with_resources(&replace_project_json(&archive, &wire)).unwrap()
}

/// Rebuild the parent fields shared by documents through v35.
fn move_geometry_parents_to_legacy(wire: &mut Value) {
    support::legacy_layout::group_v38_fields(wire);
    fn downgrade(record: &mut Value, legacy_key: &str) {
        let record = record.as_object_mut().unwrap();
        let parent = match record.remove("geometry_parent") {
            None => json!(""),
            Some(parent) => match parent["kind"].as_str().unwrap() {
                "transform" => parent["id"].clone(),
                "bone" => json!({ "bone_id": parent["id"] }),
                kind => panic!("unexpected parent kind {kind}"),
            },
        };
        assert!(record.insert(legacy_key.into(), parent).is_none());
    }
    for mesh in wire["document"]["meshes"].as_array_mut().unwrap() {
        downgrade(&mut mesh["properties"], "deformer_id");
    }
    for transform in wire["document"]["transforms"].as_array_mut().unwrap() {
        downgrade(transform, "parent_id");
    }
}

/// Rebuild the v34 layout before applying a test's version-specific downgrades.
fn move_records_to_legacy_rig(wire: &mut Value) {
    if wire["document"].get("rig").is_some() {
        return;
    }
    move_geometry_parents_to_legacy(wire);
    let document = wire["document"].as_object_mut().unwrap();
    let mut rig = json!({
        "id": "00000000-0000-4000-8000-000000000099",
        "bone_display": {}, "bones": [], "skin_required": [],
        "slots": document.remove("slots").unwrap_or(json!([])),
        "skins": [], "skin_bones": {}, "skin_constraints": {},
        "attachments": [], "controls": {}, "sequences": {}, "timeline_sources": {},
        "constraints": document.remove("skeletal_constraints").unwrap_or(json!([])),
        "region_attachments": [],
    });
    let mut settings = document.remove("skin_settings").unwrap_or_default();
    rig["default_skin_id"] = settings["default_skin_id"].take();
    if settings.get("setup_skins").is_some() {
        rig["setup_skins"] = settings["setup_skins"].take();
    }
    for mut record in document
        .remove("bones")
        .unwrap()
        .as_array_mut()
        .unwrap()
        .drain(..)
    {
        let bone = record["bone"].take();
        let id = bone["id"].as_str().unwrap();
        rig["part_id"] = record["part_id"].take();
        if record["skin_required"] == true {
            rig["skin_required"].as_array_mut().unwrap().push(id.into());
        }
        if !record["display"].is_null() {
            rig["bone_display"][id] = record["display"].take();
        }
        rig["bones"].as_array_mut().unwrap().push(bone);
    }
    for mut record in document
        .remove("skins")
        .unwrap_or(json!([]))
        .as_array_mut()
        .unwrap()
        .drain(..)
    {
        let skin = record["skin"].take();
        let id = skin["id"].as_str().unwrap();
        for (field, dest) in [("bones", "skin_bones"), ("constraints", "skin_constraints")] {
            if !record[field].is_null() {
                rig[dest][id] = record[field].take();
            }
        }
        rig["skins"].as_array_mut().unwrap().push(skin);
    }
    document.insert("rig".into(), rig);
}

fn move_channels_to_legacy_rig(wire: &mut Value) {
    move_records_to_legacy_rig(wire);
    let mut clips = serde_json::Map::new();
    for motion in wire["document"]["animation_assets"]["motions"]
        .as_array_mut()
        .unwrap()
    {
        if let Some(skeletal) = motion.as_object_mut().unwrap().remove("skeletal") {
            let mut channels = skeletal["channels"].clone();
            flatten_timed_tracks(&mut channels);
            channels["motion_id"] = motion["id"].clone();
            let mut events = Vec::new();
            for event in motion["events"].as_array_mut().unwrap() {
                if let Some(mut payload) = event.as_object_mut().unwrap().remove("skeletal") {
                    payload
                        .as_object_mut()
                        .unwrap()
                        .remove("legacy_direct_only");
                    payload.as_object_mut().unwrap().remove("legacy_order");
                    payload["time"] = event["time"].clone();
                    payload["name"] = event["value"].clone();
                    events.push(payload);
                }
            }
            channels["events"] = events.into();
            clips.insert(skeletal["binding_name"].as_str().unwrap().into(), channels);
        }
    }
    wire["document"]["rig"]["clips"] = clips.into();
}

fn remove_skeletal_timeline_ids(channels: &mut Value) {
    for track in channels["scalars"].as_array_mut().unwrap() {
        let fields = track.as_object_mut().unwrap();
        fields.remove("id");
        fields.remove("initial_key_id");
        for segment in track["curve"]["segments"].as_array_mut().unwrap() {
            segment.as_object_mut().unwrap().remove("key_id");
        }
    }
    for track in channels["attachments"].as_array_mut().unwrap() {
        track.as_object_mut().unwrap().remove("id");
        for key in track["keys"].as_array_mut().unwrap() {
            key.as_object_mut().unwrap().remove("id");
        }
    }
}

fn flatten_timed_tracks(channels: &mut Value) {
    fn key_array(track: &mut Value) -> Vec<Value> {
        let Value::Array(mut keys) = track["keys"].take() else {
            panic!("Expected timed track keys");
        };
        for key in &mut keys {
            key.as_object_mut().unwrap().remove("id");
        }
        keys
    }
    channels["draw_order"] = if channels.get("draw_order").is_some() {
        key_array(&mut channels["draw_order"]).into()
    } else {
        json!([])
    };
    for kind in ["sequences", "deforms", "source_deforms"] {
        if channels.get(kind).is_none() {
            continue;
        }
        for track in channels[kind].as_object_mut().unwrap().values_mut() {
            *track = key_array(track).into();
        }
    }
    for track in channels["physics_resets"]
        .as_object_mut()
        .unwrap()
        .values_mut()
    {
        *track = Value::Array(
            key_array(track)
                .into_iter()
                .map(|mut key| key["time"].take())
                .collect(),
        );
    }
}

#[test]
fn v27_skeletal_channels_move_to_existing_and_unregistered_motions() {
    let imported = actor_without_slot_members("neutral-tint.json");
    let bytes = native_bytes_with_resources(&imported.document, &imported.resources);
    let mut wire = legacy_wire::v48(&bytes);
    let id = &imported.document.motion_order()[0];
    let original = imported.document.motion(id).unwrap();
    let skeletal = original.skeletal.as_ref().unwrap();
    move_channels_to_legacy_rig(&mut wire);
    let clips = &mut wire["document"]["rig"]["clips"];
    let mut unregistered = clips[&skeletal.binding_name].clone();
    unregistered.as_object_mut().unwrap().remove("motion_id");
    remove_skeletal_timeline_ids(&mut unregistered);
    clips["legacy-only"] = unregistered;
    assert!(load_native(&replace_project_json(&bytes, &wire)).is_err());
    wire["format_version"] = 27.into();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("legacy.zipzi");
    fs::write(&path, replace_project_json(&bytes, &wire)).unwrap();
    let loaded = ProjectIo::new(temp.path(), ResourceStore::default())
        .load(&path, || true)
        .unwrap();
    let moved = loaded.document;
    assert_eq!(moved.motion(id), Some(original));
    let standalone = moved.skeletal_motion_by_name("legacy-only").unwrap();
    let standalone_channels = &standalone.skeletal.as_ref().unwrap().channels;
    let mut standalone_ids = standalone_channels.timeline_ids();
    let mut expected = skeletal.channels.as_ref().clone();
    expected.assign_timeline_ids(true, || standalone_ids.next().unwrap().to_owned());
    assert_eq!(&expected, standalone_channels.as_ref());
    assert_ne!(&standalone.id, id);
    assert!(moved
        .motion_roots()
        .iter()
        .any(|entry| entry.clip_id == standalone.id));
    let saved = native_bytes_with_resources(&moved, &loaded.resources);
    assert!(project_json(&saved)["document"].get("rig").is_none());
    let reopened = load_native(&saved).unwrap();
    assert_eq!(reopened.motion(id), Some(original));
    assert_eq!(reopened.motion(&standalone.id), Some(standalone));

    let mut dark = wire.clone();
    let scalars = dark["document"]["rig"]["clips"]["fade"]["scalars"]
        .as_array_mut()
        .unwrap();
    scalars[0]["channel"] = json!("SlotDarkRed");
    let error = load_native(&replace_project_json(&bytes, &dark)).unwrap_err();
    assert_eq!(error.code, "INVALID_RIG");
    assert!(error.message.contains("v48"));

    let mut colliding = wire.clone();
    colliding["document"]["rig"]["id"] = json!(id);
    let error = load_native(&replace_project_json(&bytes, &colliding)).unwrap_err();
    assert_eq!(error.code, "DUPLICATE_ID");
    assert_eq!(&error.message, id);

    let mut rootless = wire.clone();
    for bone in rootless["document"]["rig"]["bones"].as_array_mut().unwrap() {
        bone["parent_id"] = bone["id"].clone();
    }
    let error = load_native(&replace_project_json(&bytes, &rootless)).unwrap_err();
    assert_eq!(error.code, "INVALID_BONE_ROOT");

    let unique_id = "00000000-0000-4000-8000-000000000071";
    let mut unique = wire.clone();
    unique["document"]["animation_assets"]["motions"][0]["events"] = json!([
        {"id":unique_id,"time":0.1,"value":"single","extensions":{}}
    ]);
    unique["document"]["rig"]["clips"][&skeletal.binding_name]["events"] = json!([
        {"time":0.1,"name":"single","int":4,"float":0.0,"string":""}
    ]);
    let unique = load_native(&replace_project_json(&bytes, &unique)).unwrap();
    let events = &unique.motion(id).unwrap().events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].id, unique_id);
    assert_eq!(events[0].skeletal.as_ref().unwrap().int, 4);
    assert!(events[0].fires_in_motion_preview());

    // Two legacy data events can share a name and time. Keep their occurrence
    // order and preserve a third event whose ordinary timeline was edited.
    let event_ids = [
        "00000000-0000-4000-8000-000000000072",
        "00000000-0000-4000-8000-000000000073",
    ];
    wire["document"]["animation_assets"]["motions"][0]["events"] = json!([
        {"id":event_ids[0],"time":0.1,"value":"pulse","extensions":{}},
        {"id":event_ids[1],"time":0.1,"value":"pulse","extensions":{}}
    ]);
    wire["document"]["rig"]["clips"][&skeletal.binding_name]["events"] = json!([
        {"time":0.1,"name":"pulse","int":1,"float":0.0,"string":""},
        {"time":0.1,"name":"pulse","int":2,"float":0.0,"string":""},
        {"time":0.1,"name":"old-name","int":3,"float":0.0,"string":""}
    ]);
    fs::write(&path, replace_project_json(&bytes, &wire)).unwrap();
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    let loaded = io.load(&path, || true).unwrap();
    let ambiguity = loaded
        .diagnostics
        .iter()
        .find(|d| d.code == "AMBIGUOUS_LEGACY_MOTION_EVENT")
        .unwrap();
    assert_eq!(&ambiguity.asset_id, id);
    assert!(ambiguity.message.contains("pulse"));
    let upgraded = temp.path().join("upgraded.zipzi");
    io.save(&loaded.document, &loaded.resources, &upgraded, None, || {
        true
    })
    .unwrap();
    let reopened = io.load(&upgraded, || true).unwrap();
    assert!(reopened
        .diagnostics
        .iter()
        .all(|d| d.code != "AMBIGUOUS_LEGACY_MOTION_EVENT"));
    assert_eq!(loaded.document.motion(id), reopened.document.motion(id));
    let legacy = reopened.document;
    let events = &legacy.motion(id).unwrap().events;
    assert_eq!(events.len(), 5);
    for (index, event_id) in event_ids.iter().enumerate() {
        assert_eq!(&events[index].id, event_id);
        assert!(events[index].skeletal.is_none());
        assert!(events[index].fires_in_motion_preview());
    }
    assert!(events[2..].iter().all(|e| !e.fires_in_motion_preview()));
    let mut preview = zipzi_animation::MotionPreview::new(&legacy);
    preview.schedule_motion(id, 0.).unwrap();
    preview.advance(0.).unwrap();
    assert_eq!(preview.advance(0.2).unwrap().fired_events.len(), 2);
    let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(&legacy, id).unwrap();
    let payloads: Vec<_> = clip
        .events_between(None, 0.2)
        .unwrap()
        .iter()
        .map(|event| event.int)
        .collect();
    assert_eq!(payloads, [1, 2, 3]);

    // An ordinary rename is indistinguishable from unrelated events present in only one stream.
    wire["document"]["animation_assets"]["motions"][0]["events"][0]["value"] = json!("edited");
    fs::write(&path, replace_project_json(&bytes, &wire)).unwrap();
    let changed = io.load(&path, || true).unwrap();
    assert!(changed
        .diagnostics
        .iter()
        .any(|d| d.asset_id == *id && d.code == "UNMATCHED_LEGACY_MOTION_EVENTS"));
    assert!(changed
        .document
        .motion(id)
        .unwrap()
        .events
        .iter()
        .any(|e| e.id == event_ids[0] && e.value == "edited"));
}

#[test]
fn v28_skeletal_track_and_key_ids_are_assigned_and_persisted() {
    let imported = actor_without_slot_members("neutral-tint.json");
    let bytes = native_bytes_with_resources(&imported.document, &imported.resources);
    let mut wire = v42_project_json(&bytes);
    let motions = wire["document"]["motions"].as_array_mut().unwrap();
    for motion in motions {
        remove_skeletal_timeline_ids(&mut motion["skeletal"]["channels"]);
    }
    assert_eq!(
        load_native(&replace_project_json(&bytes, &wire))
            .unwrap_err()
            .code,
        "INVALID_PROJECT"
    );
    move_records_to_legacy_rig(&mut wire);
    wire["format_version"] = 28.into();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("legacy.zipzi");
    fs::write(&path, replace_project_json(&bytes, &wire)).unwrap();
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    let loaded = io.load(&path, || true).unwrap();
    let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
    let mut upgraded = legacy_wire::v48(&saved);
    assert_eq!(
        project_json(&saved)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let reopened = load_native(&saved).unwrap();
    let mut ids = std::collections::HashSet::new();
    for id in loaded.document.motion_order() {
        let motion = loaded.document.motion(id).unwrap();
        assert_eq!(reopened.motion(id), Some(motion));
        for id in motion.skeletal.as_ref().unwrap().channels.timeline_ids() {
            assert!(uuid::Uuid::parse_str(id).is_ok() && ids.insert(id));
        }
    }
    assert!(!ids.is_empty());
    move_records_to_legacy_rig(&mut upgraded);
    upgraded["format_version"] = 28.into();
    for motion in upgraded["document"]["animation_assets"]["motions"]
        .as_array_mut()
        .unwrap()
    {
        remove_skeletal_timeline_ids(&mut motion["skeletal"]["channels"]);
    }
    assert_eq!(upgraded, wire);
}

#[test]
fn v29_timed_tracks_gain_ids_without_changing_existing_keys_or_samples() {
    let imported = actor_without_slot_members("timed-tracks.json");
    let id = &imported.document.motion_order()[0];
    let motion = imported.document.motion(id).unwrap();
    let original_clip =
        zipzi_animation::skeletal::SkeletalClip::bind_motion(&imported.document, id).unwrap();
    let archive = native_bytes_with_resources(&imported.document, &imported.resources);
    let channels_path = "/document/motions/0/skeletal/channels";
    let mut historical = v42_project_json(&archive);
    let mut missing_reset_id = historical.clone();
    let resets = missing_reset_id.pointer_mut(channels_path).unwrap()["physics_resets"]
        .as_object_mut()
        .unwrap();
    let key = &mut resets.values_mut().next().unwrap()["keys"][0];
    key.as_object_mut().unwrap().remove("id");
    assert_eq!(
        load_native(&replace_project_json(&archive, &missing_reset_id))
            .unwrap_err()
            .code,
        "INVALID_PROJECT",
    );
    flatten_timed_tracks(historical.pointer_mut(channels_path).unwrap());
    assert_eq!(
        load_native(&replace_project_json(&archive, &historical))
            .unwrap_err()
            .code,
        "INVALID_PROJECT",
    );
    move_records_to_legacy_rig(&mut historical);
    historical["format_version"] = 29.into();
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("timed-tracks-v29.zipzi");
    fs::write(&file, replace_project_json(&archive, &historical)).unwrap();
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    let loaded = io.load(&file, || true).unwrap();
    let upgraded = native_bytes_with_resources(&loaded.document, &loaded.resources);
    let mut wire = legacy_wire::v48(&upgraded);
    assert_eq!(
        project_json(&upgraded)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let reopened = load_native(&upgraded).unwrap();
    let saved_motion = loaded.document.motion(id).unwrap();
    assert_eq!(reopened.motion(id), Some(saved_motion));
    let channels = &saved_motion.skeletal.as_ref().unwrap().channels;
    assert!(channels.scalar_and_attachment_ids().eq(motion
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .scalar_and_attachment_ids()));
    assert_eq!(channels.draw_order.keys.len(), 1);
    assert_eq!(
        channels.physics_resets.values().next().unwrap().keys.len(),
        1
    );
    let ids: Vec<_> = channels.timeline_ids().collect();
    assert!(ids.iter().all(|id| uuid::Uuid::parse_str(id).is_ok()));
    assert_eq!(
        ids.iter()
            .copied()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        ids.len()
    );

    let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(&reopened, id).unwrap();
    for time in [0.25, 0.5, 0.625, 1.] {
        let expected = original_clip.sample(time).unwrap();
        let actual = clip.sample(time).unwrap();
        assert_eq!(actual.locals, expected.locals);
        assert_eq!(actual.channels.draw_order, expected.channels.draw_order);
        assert_eq!(actual.channels.sequences, expected.channels.sequences);
        assert_eq!(actual.channels.deforms, expected.channels.deforms);
        assert_eq!(
            actual.channels.source_deforms,
            expected.channels.source_deforms
        );
        assert_eq!(actual.channels.physics, expected.channels.physics);
    }
    support::legacy_layout::split_motion_tracks(&mut wire);
    flatten_timed_tracks(wire.pointer_mut(channels_path).unwrap());
    move_records_to_legacy_rig(&mut wire);
    wire["format_version"] = 29.into();
    assert_eq!(wire, historical);

    for version in [30, 31, 32] {
        let mut older = legacy_wire::v48(&archive);
        move_records_to_legacy_rig(&mut older);
        older["format_version"] = version.into();
        let file = temp.path().join(format!("timed-tracks-v{version}.zipzi"));
        fs::write(&file, replace_project_json(&archive, &older)).unwrap();
        let loaded = io.load(&file, || true).unwrap();
        let current = native_bytes_with_resources(&loaded.document, &loaded.resources);
        assert_eq!(
            project_json(&current)["format_version"],
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        assert_eq!(load_native(&current).unwrap().motion(id), Some(motion));
    }
}

#[test]
fn legacy_direct_only_events_do_not_consume_the_motion_queues_loop_budget() {
    let actor = actor_without_slot_members("neutral-tint.json");
    let bytes = native_bytes_with_resources(&actor.document, &actor.resources);
    let mut wire = legacy_wire::v48(&bytes);
    move_channels_to_legacy_rig(&mut wire);
    wire["format_version"] = 27.into();
    let motion = &mut wire["document"]["animation_assets"]["motions"][0];
    let id = motion["id"].as_str().unwrap().to_owned();
    motion["events"] = json!([]);
    motion["looping"] = true.into();
    let clips = wire["document"]["rig"]["clips"].as_object_mut().unwrap();
    let clip = clips.values_mut().find(|c| c["motion_id"] == id).unwrap();
    clip["events"] = json!([{"time":0.0,"name":"direct","int":1,"float":0.0,"string":""}]);
    let document = load_native(&replace_project_json(&bytes, &wire)).unwrap();
    let mut queue = zipzi_animation::MotionPreview::new(&document);
    queue.schedule_motion(&id, 0.).unwrap();
    queue.advance(0.).unwrap();
    let motion = document.motion(&id).unwrap();
    let cycles = (motion.duration + 1. / motion.fps) * 1_100_000.;
    assert!(queue.advance(cycles).unwrap().fired_events.is_empty());
}

#[test]
fn migrated_legacy_events_block_loss_and_preserve_the_opaque_baseline_after_removal() {
    let actor = actor_without_slot_members("neutral-tint.json");
    let imported = zipzi_project::import_motion3(&actor.document, MOTION, "Opaque", MOTION3)
        .unwrap()
        .candidate;
    let export = |doc: &DocumentState| {
        zipzi_project::export_motion3_with_summary(doc, MOTION, &Default::default()).unwrap()
    };
    let before = export(&imported);
    let bytes = native_bytes_with_resources(&imported, &actor.resources);
    let mut wire = legacy_wire::v48(&bytes);
    move_channels_to_legacy_rig(&mut wire);
    wire["format_version"] = 27.into();
    wire["document"]["rig"]["clips"]["opaque"] = json!({
        "motion_id":MOTION, "scalars":[], "attachments":[],
        "events":[
            {"time":0.5,"name":"direct","int":2,"float":0.0,"string":""},
            {"time":0.75,"name":"你好","int":1,"float":0.0,"string":"details"}
        ]
    });
    let migrated = load_native(&replace_project_json(&bytes, &wire)).unwrap();
    let error = export_motion3(&migrated, MOTION).unwrap_err();
    assert_eq!(error.code, "EVENT_PAYLOAD_NOT_REPRESENTABLE");
    let mut cleaned = migrated.motion(MOTION).unwrap().clone();
    for event in cleaned.events.iter().filter(|e| e.skeletal.is_some()) {
        assert!(error.message.contains(&event.id));
    }
    // Explicitly drop the direct-only event and remove the typed payload from
    // the remaining motion3 event. This recovers the original opaque baseline.
    cleaned.events.retain(|e| e.fires_in_motion_preview());
    for event in cleaned.events.iter_mut() {
        event.skeletal = None;
    }
    let mut edit = migrated.builder();
    edit.replace_motion(cleaned).unwrap();
    let ordinary = edit.freeze().unwrap().state;
    let after = export(&ordinary);
    assert_eq!(after.json, before.json);
    assert_eq!(
        after.summary.estimated_workspace_bytes,
        before.summary.estimated_workspace_bytes
    );
    let mut edit = ordinary.builder();
    let mut changed = ordinary.motion(MOTION).unwrap().clone();
    changed
        .events
        .iter_mut()
        .find(|event| event.fires_in_motion_preview())
        .unwrap()
        .value
        .push('!');
    edit.replace_motion(changed).unwrap();
    assert_eq!(
        export_motion3(&edit.freeze().unwrap().state, MOTION)
            .unwrap_err()
            .code,
        "OPAQUE_CONTENT_CHANGED"
    );
}

#[test]
fn current_weighted_mesh_roundtrips_with_imported_and_native_deforms() {
    use zipzi_animation::skeletal::SkeletalClip;
    use zipzi_core::skeleton::{DeformKey, MeshInfluenceOffset, SkeletalKeyTrack};
    use zipzi_core::{DrawableFrame, FrameEvaluator, Vec2};

    let temp = tempfile::tempdir().unwrap();
    let importer = zipzi_project::ProjectImporter::default();
    let png = importer
        .resources
        .prepare_rgba(1, 1, vec![255; 4].into())
        .unwrap()
        .read_asset()
        .unwrap()
        .bytes;
    fs::write(temp.path().join("p.png"), png).unwrap();
    fs::write(
        temp.path().join("actor.atlas"),
        "p.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
    )
    .unwrap();
    let source = json!({
        "skeleton": {"spine":"4.3.26"},
        "bones": [{"name":"root"}, {"name":"child","parent":"root"}],
        "slots": [{"name":"sprite","bone":"child","attachment":"tile"}],
        "skins": [{"name":"default","attachments":{"sprite":{"tile":{
            "type":"mesh", "uvs":[0,0,1,0,0,1], "triangles":[0,1,2],
            "vertices":[2,0,0,0,0.5,1,0,0,0.5,1,0,1,0,1,1,0,0,1,1]
        }}}}],
        "animations": {"shift":{"attachments":{"default":{"sprite":{"tile":{"deform":[
            {"vertices":[1,0,3,0]}, {"time":1,"vertices":[3,0,5,0]}
        ]}}}}}}
    });
    let path = temp.path().join("actor.json");
    fs::write(&path, source.to_string()).unwrap();
    let imported = importer.import_spine(&path).unwrap();
    verify_function_archive(&imported.document, &imported.resources);
    let archive = native_bytes_with_resources(&imported.document, &imported.resources);
    let loaded = load_native_with_resources(&archive).unwrap();
    let binding = loaded
        .document
        .mesh(&loaded.document.mesh_order()[0])
        .unwrap()
        .skinning
        .as_ref()
        .unwrap();
    let mesh = loaded.document.mesh_order()[0].clone();
    let vertex = loaded.document.mesh(&mesh).unwrap().vertex_ids[0];
    let influence = binding.vertex(vertex).unwrap().influences[1].id;
    assert_eq!(influence, 1);

    let motion = &loaded.document.motion_order()[0];
    let sample = |doc: &DocumentState, time| {
        let mut frame = DrawableFrame::default();
        SkeletalClip::bind_motion(doc, motion)
            .unwrap()
            .evaluate(
                time,
                None,
                &Default::default(),
                &mut FrameEvaluator::default(),
                &mut frame,
            )
            .unwrap();
        frame.drawables[0].positions[0]
    };
    assert_eq!(sample(&loaded.document, 0.), Vec2::new(2., 0.));
    assert_eq!(sample(&loaded.document, 0.5), Vec2::new(3., 0.));
    let current = native_bytes_with_resources(&loaded.document, &loaded.resources);
    let wire = project_json(&current);
    assert_eq!(
        wire["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert!(wire["document"].get("rig").is_none());
    assert!(wire["document"].get("attachments").is_none());
    assert_eq!(
        wire["document"]["scene"]["skeletal"]["slots"][0]["members"][0]["Mesh"]["mesh_id"],
        mesh
    );
    assert!(wire["document"]["scene"]["meshes"][0]["skinning"].is_object());

    let reopened_project = load_native_with_resources(&current).unwrap();
    let reopened = reopened_project.document;
    assert_eq!(reopened.mesh(&mesh), loaded.document.mesh(&mesh));
    assert_eq!(sample(&reopened, 0.5), Vec2::new(3., 0.));
    let mut changed = reopened.motion(motion).unwrap().clone();
    let channels = std::sync::Arc::make_mut(&mut changed.skeletal.as_mut().unwrap().channels);
    channels.deforms.insert(
        mesh,
        SkeletalKeyTrack {
            id: uuid::Uuid::new_v4().to_string(),
            keys: vec![DeformKey {
                id: uuid::Uuid::new_v4().to_string(),
                time: 0.5,
                offset: 0,
                values: Default::default(),
                interpolation: None,
                vertex_offsets: None,
                influence_offsets: Some(
                    vec![MeshInfluenceOffset {
                        vertex_id: vertex,
                        influence_id: influence,
                        offset: Vec2::new(2., 0.),
                    }]
                    .into(),
                ),
            }]
            .into(),
        },
    );
    let mut draft = reopened.builder();
    draft.replace_motion(changed).unwrap();
    let updated = draft.freeze().unwrap().state;
    assert_eq!(sample(&updated, 0.), Vec2::new(2., 0.));
    assert_eq!(sample(&updated, 0.5), Vec2::new(4., 0.));

    let mesh_id = &updated.mesh_order()[0];
    let previous = updated.mesh(mesh_id).unwrap();
    let mut mesh = previous.clone();
    let next_vertex = 100;
    mesh.vertex_ids[0] = next_vertex;
    for corner in mesh.triangles.iter_mut().flatten() {
        if *corner == vertex {
            *corner = next_vertex;
        }
    }
    mesh.vertex_ids.rotate_left(1);
    mesh.base_positions.rotate_left(1);
    mesh.uvs.rotate_left(1);
    let mapping: std::collections::HashMap<_, _> = previous
        .vertex_ids
        .iter()
        .map(|&id| (id, Some(if id == vertex { next_vertex } else { id })))
        .collect();
    let attachment = updated
        .rig()
        .unwrap()
        .members()
        .next()
        .unwrap()
        .target_id()
        .to_owned();
    let old_motion = updated.motion(motion).unwrap();
    let old_track = &old_motion
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .source_deforms[&attachment];

    let mut editor = updated.editor_state().clone();
    editor
        .objects
        .entry(old_track.keys[0].id.clone())
        .or_default()
        .locked = true;
    let mut locked = updated.builder();
    locked.set_editor_state(editor).unwrap();
    assert_eq!(
        locked
            .replace_mesh_topology(mesh.clone(), None, vec![], vec![], mapping.clone())
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );

    let mut edit = updated.builder();
    edit.replace_mesh_topology(mesh.clone(), None, vec![], vec![], mapping.clone())
        .unwrap();
    let reindexed = edit.freeze().unwrap().state;
    let deforms = &reindexed
        .motion(motion)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms;
    assert_eq!(
        deforms[mesh_id].keys[0].influence_offsets.as_ref().unwrap()[0].vertex_id,
        next_vertex
    );
    let deforms = &reindexed
        .motion(motion)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .source_deforms;
    assert_eq!(deforms[&attachment].id, old_track.id);
    assert_eq!(deforms[&attachment].keys[0].id, old_track.keys[0].id);
    let mut frame = DrawableFrame::default();
    SkeletalClip::bind_motion(&reindexed, motion)
        .unwrap()
        .evaluate(
            0.5,
            None,
            &Default::default(),
            &mut FrameEvaluator::default(),
            &mut frame,
        )
        .unwrap();
    assert_eq!(frame.drawables[0].positions[2], Vec2::new(4., 0.));

    let mut other = previous.clone();
    other.id = uuid::Uuid::new_v4().to_string();
    other.runtime_id = other.id.clone();
    let linked =
        json!({"Mesh":{"mesh_id":other.id,"name":other.name,"timeline_source":attachment}});
    let mut edit = updated.builder();
    edit.create_mesh(other).unwrap();
    let with_other = edit.freeze().unwrap().state;
    let bytes = native_bytes_with_resources(&with_other, &reopened_project.resources);
    let mut wire = project_json(&bytes);
    wire["document"]["scene"]["skeletal"]["slots"][0]["members"]
        .as_array_mut()
        .unwrap()
        .push(linked);
    let linked = load_native(&replace_project_json(&bytes, &wire)).unwrap();
    let mut edit = linked.builder();
    assert_eq!(
        edit.replace_mesh_topology(mesh, None, vec![], vec![], mapping)
            .unwrap_err()
            .code,
        "SHARED_ATTACHMENT_DEFORM_LAYOUT"
    );
    assert_eq!(linked.motion(motion), Some(old_motion));
}

#[test]
fn current_weighted_path_roundtrips_with_packed_deform() {
    use zipzi_animation::skeletal::SkeletalClip;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("path.json");
    let vertices: Vec<f32> = [-4., 0., 4., 8., 12., 16.]
        .into_iter()
        .flat_map(|x| [2., 0., x, 0., 0.5, 1., x, 0., 0.5])
        .collect();
    let lift = [0., 3.].repeat(12);
    let source = json!({
        "skeleton":{"spine":"4.3.26","images":"."},
        "bones":[{"name":"root"},{"name":"guide","parent":"root"},{"name":"tip","parent":"root","length":2}],
        "slots":[{"name":"guideSlot","bone":"root","attachment":"curve"}],
        "constraints":[{"type":"path","name":"follow","slot":"guideSlot","bones":["tip"],"position":0.5}],
        "skins":[{"name":"default","attachments":{"guideSlot":{"curve":{"type":"path","vertexCount":6,"vertices":vertices}}}}],
        "animations":{"lift":{"attachments":{"default":{"guideSlot":{"curve":{"deform":[{},{"time":1,"vertices":lift}]}}}}}}
    });
    fs::write(&path, source.to_string()).unwrap();
    let imported = zipzi_project::ProjectImporter::default()
        .import_spine(&path)
        .unwrap();
    verify_function_archive(&imported.document, &imported.resources);
    let archive = native_bytes_with_resources(&imported.document, &imported.resources);
    let reopened = load_native(&archive).unwrap();
    let id = imported
        .document
        .rig()
        .unwrap()
        .members()
        .next()
        .unwrap()
        .target_id()
        .to_owned();
    for doc in [&imported.document, &reopened] {
        let control = doc.control_shape(&id).unwrap();
        let skinning = control.skinning.as_ref().unwrap();
        assert_eq!(control.vertex_ids, [1, 2, 3, 4, 5, 6]);
        assert_eq!(skinning.influence_count(), 12);
        assert_eq!(skinning.vertices[0].influences[1].id, 1);
        assert!(doc.slot_member(&id).unwrap().1.control().is_some());
        let mut reordered = control.clone();
        reordered.vertex_ids.swap(0, 1);
        reordered.vertices.swap(0, 1);
        let mut draft = doc.builder();
        assert_eq!(
            draft
                .update_control_shape(&id, reordered, None)
                .unwrap_err()
                .code,
            "ATTACHMENT_INFLUENCE_LAYOUT_IN_USE"
        );
        let clip = SkeletalClip::bind(doc, "lift").unwrap();
        let prepared = doc.prepared_rig().unwrap().unwrap();
        for time in [0., 0.5, 1.] {
            let pose = clip.sample(time).unwrap();
            let tip = prepared.pose_worlds(pose.pose(None)).unwrap()[2];
            let mut result = zipzi_core::evaluation::EvaluatedRigPose {
                function_trace: Some(Default::default()),
                ..Default::default()
            };
            let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
                doc,
                &Default::default(),
                pose.pose(None),
                &mut Default::default(),
                &mut result,
            );
            assert!(status.is_ok(), "{status:?}");
            let functions = result.function_trace.unwrap();
            let step = &functions.solvers[0];
            assert_eq!(step.applied.path_member_id.as_ref(), Some(&id));
            assert_eq!(step.after[0].world, tip);
            assert_eq!(step.path.len(), 6);
            assert!(step
                .path
                .iter()
                .all(|point| (point[1] - f64::from(time) * 3.).abs() < 1e-5));
            assert!(
                (tip.origin[1] - f64::from(time) * 3.).abs() < 1e-5,
                "{:?}",
                tip.origin
            );
        }
    }
}

#[test]
fn v34_skeletal_records_and_object_locks_roundtrip_without_a_rig_identity() {
    use zipzi_contract::authoring::ObjectKind;
    use zipzi_core::document::ObjectEditorState;
    let imported = actor_without_slot_members("timed-tracks.json");
    let archive = native_bytes_with_resources(&imported.document, &imported.resources);
    let current = legacy_wire::v48(&archive);
    let mut old = current.clone();
    move_records_to_legacy_rig(&mut old);
    old["format_version"] = 34.into();
    let rig_id = old["document"]["rig"]["id"].as_str().unwrap().to_owned();
    let bone = imported.document.bone_order()[0].clone();
    let part = imported
        .document
        .bone_record(&bone)
        .unwrap()
        .part_id
        .clone();
    let orphan = "00000000-0000-4000-8000-000000007777";

    for locked in [bone.as_str(), part.as_str()] {
        let mut old = old.clone();
        old["document"]["editor_state"] = json!({"objects": {
            (locked): {"locked":true, "hidden_in_editor":true}
        }});
        let loaded = load_native_with_resources(&replace_project_json(&archive, &old)).unwrap();
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let wire = project_json(&saved);
        assert_eq!(
            wire["format_version"],
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        assert!(wire["document"].get("rig").is_none());
        let reopened_project = load_native_with_resources(&saved).unwrap();
        let reopened = reopened_project.document;
        let frames = |document: &DocumentState| {
            use zipzi_animation::{skeletal::SkeletalClip, MotionPreview};
            let id = &document.motion_order()[0];
            let clip = SkeletalClip::bind_motion(document, id).unwrap();
            let prepared = document.prepared_rig().unwrap().unwrap();
            let mut player = clip.player();
            let mut preview = MotionPreview::new(document);
            preview.schedule_motion(id, 0.).unwrap();
            [0., 0.125, 0.5, 0.875, 0.25, 0.5].map(|time| {
                let sample = player.advance_to(time, None).unwrap();
                let world = prepared.pose_worlds(sample.pose(None)).unwrap();
                let active = prepared.slot_members(None, &sample.slots).unwrap();
                let events = preview.seek(time).unwrap().fired_events.clone();
                (world, active, events, preview.evaluate_drawables().unwrap())
            })
        };
        assert_eq!(frames(&reopened), frames(&imported.document));
        assert_eq!(reopened.rig(), imported.document.rig());
        assert_eq!(reopened.motion_order(), imported.document.motion_order());
        for id in reopened.motion_order() {
            assert_eq!(reopened.motion(id), imported.document.motion(id));
        }
        assert_eq!(
            reopened.editor_state().get(locked),
            ObjectEditorState {
                locked: true,
                hidden_in_editor: true,
                display_color: None,
            }
        );
        assert!(!reopened.contains_object(ObjectKind::Bone, &rig_id));
        let mut edit = reopened.builder();
        let mut updated = reopened.bone(&bone).unwrap().clone();
        updated.setup.x += 1.;
        assert_eq!(
            edit.replace_bone(updated, None).unwrap_err().code,
            "OBJECT_LOCKED"
        );
        assert_eq!(
            project_json(&native_bytes_with_resources(
                &reopened,
                &reopened_project.resources
            )),
            wire
        );
    }
    let mut orphaned = old.clone();
    let rig = &mut orphaned["document"]["rig"];
    rig["bone_display"][orphan] =
        serde_json::to_value(zipzi_core::skeleton::BoneDisplay::default()).unwrap();
    let skin = imported.document.skin_order()[0].clone();
    rig["skin_constraints"][&skin] = json!([orphan]);
    let migrated = load_native(&replace_project_json(&archive, &orphaned)).unwrap();
    assert!(!migrated.rig().unwrap().bone_display.contains_key(orphan));
    assert!(migrated.slot_member(orphan).is_none());
    assert_eq!(
        migrated.skin_record(&skin).unwrap().constraints.as_deref(),
        Some([].as_slice())
    );
    for legacy_field in [Value::Null, old["document"]["rig"].clone()] {
        let mut invalid = current.clone();
        invalid["document"]["rig"] = legacy_field;
        assert_eq!(
            load_native(&replace_project_json(&archive, &invalid))
                .unwrap_err()
                .code,
            "INVALID_PROJECT"
        );
    }
    let mut duplicate = old.clone();
    duplicate["document"]["rig"]["id"] = old["document"]["animation_assets"]["motions"][0]
        ["skeletal"]["channels"]["scalars"][0]["id"]
        .clone();
    assert_eq!(
        load_native(&replace_project_json(&archive, &duplicate))
            .unwrap_err()
            .code,
        "DUPLICATE_ID"
    );
    for invalid_owner in [rig_id.as_str(), imported.document.slot_order()[0].as_str()] {
        let mut invalid = old.clone();
        invalid["document"]["editor_state"] =
            json!({"objects": {(invalid_owner): {"locked": true, "hidden_in_editor": false}}});
        assert_eq!(
            load_native(&replace_project_json(&archive, &invalid))
                .unwrap_err()
                .code,
            "INVALID_EDITOR_STATE"
        );
    }
}

#[test]
fn slot_editor_state_opens_from_v43_and_survives_current_save() {
    let actor = actor_without_slot_members("timed-tracks.json");
    let slot = &actor.document.slot_order()[0];
    let archive = native_bytes_with_resources(&actor.document, &actor.resources);
    let flags = json!({"objects": {(slot): {"locked": true, "hidden_in_editor": true}}});
    let mut v42 = v42_project_json(&archive);
    v42["document"]["editor_state"] = flags.clone();
    assert_eq!(
        load_native(&replace_project_json(&archive, &v42))
            .unwrap_err()
            .code,
        "INVALID_EDITOR_STATE"
    );
    let mut v43 = legacy_wire::v48(&archive);
    v43["format_version"] = 43.into();
    v43["document"]["editor_state"] = flags;
    let loaded = load_native_with_resources(&replace_project_json(&archive, &v43)).unwrap();
    let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
    assert_eq!(
        project_json(&saved)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let reopened = load_native(&saved).unwrap();
    let state = reopened.editor_state().get(slot);
    assert!(state.locked && state.hidden_in_editor);
}

#[test]
fn object_display_colors_save_in_v47_and_legacy_bone_color_survives() {
    let actor = actor_without_slot_members("timed-tracks.json");
    let bone = &actor.document.bone_order()[0];
    let part = actor.document.bone_record(bone).unwrap().part_id.as_str();
    let slot = &actor.document.slot_order()[0];
    let placeholder = actor
        .document
        .slot_order()
        .iter()
        .find_map(|id| {
            actor
                .document
                .slot(id)?
                .placeholders
                .first()
                .map(|placeholder| placeholder.id.as_str())
        })
        .unwrap();
    let archive = native_bytes_with_resources(&actor.document, &actor.resources);
    let mut old = legacy_wire::v48(&archive);
    old["format_version"] = 46.into();
    old["document"]["bones"][0]["display"] = json!({"color": 0x2176a280u32});
    let loaded = load_native_with_resources(&replace_project_json(&archive, &old)).unwrap();
    assert_eq!(loaded.document.editor_state().get(part).display_color, None);
    let mut editor = loaded.document.editor_state().clone();
    editor
        .objects
        .entry(part.to_string())
        .or_default()
        .display_color = Some([10, 20, 30]);
    editor
        .objects
        .entry(slot.clone())
        .or_default()
        .display_color = Some([240, 150, 60]);
    editor
        .objects
        .entry(placeholder.to_owned())
        .or_default()
        .display_color = Some([20, 80, 120]);
    let mut edit = loaded.document.builder();
    edit.replace_editor_state(editor).unwrap();
    let project = edit.freeze().unwrap().state;
    let saved = native_bytes_with_resources(&project, &loaded.resources);
    let reopened = load_native(&saved).unwrap();
    assert_eq!(
        reopened.editor_state().get(part).display_color,
        Some([10, 20, 30])
    );
    assert_eq!(
        reopened.editor_state().get(slot).display_color,
        Some([240, 150, 60])
    );
    assert_eq!(
        reopened.editor_state().get(placeholder).display_color,
        Some([20, 80, 120])
    );
    assert_eq!(
        reopened
            .bone_record(bone)
            .unwrap()
            .display
            .as_ref()
            .unwrap()
            .color,
        Some(0x2176a280),
    );

    let mut mislabeled = legacy_wire::v48(&saved);
    assert_eq!(mislabeled["format_version"], 48);
    mislabeled["format_version"] = 46.into();
    assert_eq!(
        load_native(&replace_project_json(&saved, &mislabeled))
            .unwrap_err()
            .code,
        "INVALID_EDITOR_STATE",
    );
}

#[test]
fn slot_dark_tint_saves_in_v48_and_rejects_mislabeled_v47() {
    for (fixture, expect_setup_dark) in [
        ("setup-dark.json", Some([1., 1., 1.])),
        ("animated-dark.json", None),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/spine_compat/dating")
            .join(fixture);
        let imported = zipzi_project::ProjectImporter::default()
            .import_spine(&path)
            .unwrap();
        verify_function_archive(&imported.document, &imported.resources);
        let saved = native_bytes_with_resources(&imported.document, &imported.resources);
        let reopened = load_native(&saved).unwrap();
        assert_eq!(
            reopened.rig().unwrap().slots[0].dark_color,
            expect_setup_dark
        );
        if fixture == "animated-dark.json" {
            let clip = zipzi_animation::skeletal::SkeletalClip::bind(&reopened, "tint").unwrap();
            let sample = clip.sample(0.0).unwrap();
            let slot_id = &reopened.rig().unwrap().slots[0].id;
            let dark = sample.channels.dark_colors[slot_id];
            assert!((dark[0] - 0x6a as f32 / 255.).abs() < 1e-4);

            let mut wire = legacy_wire::v48(&saved);
            let doc = &mut wire["document"];
            let scene = doc["motions"].as_array_mut().unwrap().pop().unwrap();
            doc["motion_roots"] = json!([]);
            doc["expressions"] = json!([{
                "id": scene["id"], "name": "Tint", "entries": [],
                "extensions": {"ZipziSourceScene": scene}
            }]);
            let current = load_native_with_resources(&replace_project_json(&saved, &wire)).unwrap();
            let roundtrip = native_bytes_with_resources(&current.document, &current.resources);
            let restored = load_native(&roundtrip).unwrap();
            let id = &reopened.motion_order()[0];
            assert_eq!(
                restored.expression(id).unwrap().source_scene(),
                reopened.motion(id)
            );
            wire["format_version"] = 47.into();
            let error = load_native(&replace_project_json(&saved, &wire)).unwrap_err();
            assert_eq!(error.code, "INVALID_RIG");
            assert!(error.message.contains("v48"));
        }

        let mut mislabeled = legacy_wire::v48(&saved);
        assert_eq!(mislabeled["format_version"], 48);
        mislabeled["format_version"] = 47.into();
        assert_eq!(
            load_native(&replace_project_json(&saved, &mislabeled))
                .unwrap_err()
                .code,
            "INVALID_RIG",
            "{fixture}",
        );
    }
}

#[test]
fn legacy_skeletal_attachment_tables_are_rejected_while_empty_tables_roundtrip() {
    let actor = actor_without_slot_members("neutral-tint.json");
    let archive = native_bytes_with_resources(&actor.document, &actor.resources);
    for version in 25..=38 {
        let mut wire = legacy_wire::v48(&archive);
        wire["format_version"] = version.into();
        match version {
            25..=27 => move_channels_to_legacy_rig(&mut wire),
            28..=34 => move_records_to_legacy_rig(&mut wire),
            35 => move_geometry_parents_to_legacy(&mut wire),
            _ => support::legacy_layout::group_v38_fields(&mut wire),
        }
        if version == 25 {
            for mesh in wire["document"]["meshes"].as_array_mut().unwrap() {
                mesh["properties"]["deformer_id"] = json!("");
            }
        }
        let path = if version < 35 {
            "/document/rig"
        } else {
            "/document"
        };
        let slot_id = &actor.document.slot_order()[0];
        let slot = actor.document.slot(slot_id).unwrap();
        let old_id = "00000000-0000-4000-8000-000000007771";
        let record = json!({
            "id":old_id, "name":"tile", "slot_id":slot_id,
            "mesh_id":actor.document.mesh_order()[0], "weights":null
        });
        let mut with_geometry = wire.clone();
        let (table, skin) = if version < 35 {
            (json!([record]), "/document/rig/skins/0")
        } else {
            (json!([{"attachment":record}]), "/document/skins/0/skin")
        };
        with_geometry.pointer_mut(path).unwrap()["attachments"] = table;
        with_geometry.pointer_mut(skin).unwrap()["entries"] = json!([{
            "slot_id":slot_id, "placeholder_id":slot.placeholders[0].id, "attachment_id":old_id
        }]);
        let rejected = load_native(&replace_project_json(&archive, &with_geometry)).unwrap_err();
        assert_eq!(rejected.code, "INVALID_PROJECT", "v{version}");
        assert!(
            rejected.message.contains("Legacy skeletal attachment"),
            "v{version}: {rejected:?}"
        );

        wire.pointer_mut(path).unwrap()["attachments"] = json!([]);
        let loaded = load_native_with_resources(&replace_project_json(&archive, &wire)).unwrap();
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let current = project_json(&saved);
        assert_eq!(
            current["format_version"],
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        assert!(current["document"].get("attachments").is_none());
        assert_eq!(load_native(&saved).unwrap().rig(), loaded.document.rig());
    }
}

#[test]
fn v36_slot_ranks_and_permutations_reopen_as_numeric_priorities() {
    let imported = actor_without_slot_members("timed-tracks.json");
    let archive = native_bytes_with_resources(&imported.document, &imported.resources);
    let mut old = legacy_wire::v48(&archive);
    support::legacy_layout::group_v38_fields(&mut old);
    old["format_version"] = 36.into();
    let slots = old
        .pointer_mut("/document/slots")
        .unwrap()
        .as_array_mut()
        .unwrap();
    for slot in slots {
        slot.as_object_mut().unwrap().remove("draw_order");
    }
    let path = "/document/animation_assets/motions/0/skeletal/channels/draw_order/keys/0";
    let key = old.pointer_mut(path).unwrap().as_object_mut().unwrap();
    let values = key.remove("values").unwrap();
    let mut permutation: Vec<_> = values.as_object().unwrap().iter().collect();
    permutation.sort_by_key(|(_, rank)| rank.as_i64().unwrap());
    key.insert(
        "slots".into(),
        json!(permutation
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()),
    );
    let loaded = load_native_with_resources(&replace_project_json(&archive, &old)).unwrap();
    let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
    let current = legacy_wire::v48(&saved);
    assert_eq!(
        project_json(&saved)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let key = &stored_track(&current, "draw_order")["keys"][0];
    assert_eq!(key["values"], values);
    assert!(key.get("slots").is_none());
    let reopened_project = load_native_with_resources(&saved).unwrap();
    let reopened = &reopened_project.document;
    let rig = reopened.rig().unwrap();
    for (i, slot) in rig.slots.iter().enumerate() {
        assert_eq!(slot.draw_order, i as i32);
    }
    let motion_id = &reopened.motion_order()[0];
    assert_eq!(
        reopened.motion(motion_id),
        imported.document.motion(motion_id)
    );
    let mut edit = reopened.builder();
    let mut moved = rig.slots[0].clone();
    moved.draw_order = -450;
    edit.replace_slot(moved.clone()).unwrap();
    let edited = edit.freeze().unwrap().state;
    let saved = native_bytes_with_resources(&edited, &reopened_project.resources);
    assert_eq!(load_native(&saved).unwrap().slot(&moved.id), Some(&moved));
}

#[test]
fn spine_handles_and_v39_ordered_samples_keep_the_same_playback_through_save() {
    use zipzi_animation::skeletal::sample_scalar_curve;
    use zipzi_core::document::MotionPoint;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("curve.json");
    fs::write(
        &path,
        json!({
            "skeleton":{"spine":"4.3.26","images":"."}, "bones":[{"name":"root"}],
            "animations":{"move":{"bones":{"root":{"translatex":[
                {"curve":[2,0,-1,10]}, {"time":1,"value":10}
            ]}}}}
        })
        .to_string(),
    )
    .unwrap();
    let actor = zipzi_project::ProjectImporter::default()
        .import_spine(&path)
        .unwrap();
    let motion_id = actor.document.motion_order()[0].clone();
    let bytes = native_bytes_with_resources(&actor.document, &actor.resources);
    let current = legacy_wire::v48(&bytes);
    let pointer = "/document/motions/0/tracks/0/curve/segments/0";
    let controls = json!([{"time":2.,"value":0.},{"time":-1.,"value":10.}]);
    assert_eq!(current.pointer(pointer).unwrap()["spine_bezier"], controls);
    assert!(current.pointer(pointer).unwrap().get("interior").is_none());
    let points = [
        (0.46, 0.28),
        (0.68, 1.04),
        (0.72, 2.16),
        (0.64, 3.52),
        (0.5, 5.),
        (0.36, 6.48),
        (0.28, 7.84),
        (0.32, 8.96),
        (0.54, 9.72),
    ]
    .map(|(time, value)| MotionPoint { time, value });
    let mut conflicting = current.clone();
    conflicting.pointer_mut(pointer).unwrap()["interior"] = json!(points);
    assert_eq!(
        load_native(&replace_project_json(&bytes, &conflicting))
            .unwrap_err()
            .code,
        "INVALID_SKELETAL_CLIP"
    );
    let mut legacy = v42_project_json(&bytes);
    legacy["format_version"] = 39.into();
    assert_eq!(
        load_native(&replace_project_json(&bytes, &legacy))
            .unwrap_err()
            .code,
        "INVALID_PROJECT"
    );
    let segment = legacy
        .pointer_mut("/document/motions/0/skeletal/channels/scalars/0/curve/segments/0")
        .unwrap()
        .as_object_mut()
        .unwrap();
    segment.remove("spine_bezier");
    segment.insert("interior".into(), json!(points));
    let legacy = load_native(&replace_project_json(&bytes, &legacy)).unwrap();
    for (state, has_handles) in [(actor.document, true), (legacy, false)] {
        let saved = native_bytes(&state);
        let reopened = load_native(&saved).unwrap();
        let clip = reopened.motion(&motion_id).unwrap();
        assert_eq!(Some(clip), state.motion(&motion_id));
        let scalar = &clip.skeletal.as_ref().unwrap().channels.scalars[0];
        let source = reopened.motion_source(&motion_id).unwrap();
        let usage = source
            .skeletal
            .as_ref()
            .unwrap()
            .timelines
            .get(&scalar.id)
            .unwrap();
        let zipzi_core::function::Timeline::Scalar {
            initial_key_id,
            curve,
        } = usage.definition.as_ref()
        else {
            panic!("scalar timeline")
        };
        assert_eq!(initial_key_id, &scalar.initial_key_id);
        assert!(std::sync::Arc::ptr_eq(
            &curve.segments,
            &scalar.curve.segments
        ));
        let interval = &curve.segments[0];
        assert_eq!(interval.spine_bezier.is_some(), has_handles);
        assert_eq!(interval.samples(curve.initial).collect::<Vec<_>>(), points);
        for tick in -1..=101 {
            let time = tick as f32 / 100.;
            let mut previous = curve.initial;
            let expected = if time < 0. {
                -1.
            } else {
                points
                    .iter()
                    .chain([&interval.end])
                    .find_map(|right| {
                        let left = previous;
                        previous = *right;
                        (right.time >= time && right.time > left.time).then(|| {
                            left.value
                                + (right.value - left.value)
                                    * ((time - left.time) / (right.time - left.time))
                        })
                    })
                    .unwrap_or(interval.end.value)
            };
            assert_eq!(
                sample_scalar_curve(curve, time, -1.),
                expected,
                "time={time}"
            );
        }
    }
}

#[test]
fn v41_slot_keys_and_v42_mixed_keys_roundtrip_with_sparse_resets() {
    let original = actor_without_slot_members("timed-tracks.json");
    let bytes = native_bytes_with_resources(&original.document, &original.resources);
    let mut wire = v42_project_json(&bytes);
    let path = "/document/motions/0/skeletal/channels/draw_order/keys";
    wire["format_version"] = 41.into();
    let old = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let saved = native_bytes_with_resources(&old.document, &old.resources);
    let current = legacy_wire::v48(&saved);
    assert_eq!(
        project_json(&saved)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert_eq!(
        wire.pointer(path).unwrap(),
        &stored_track(&current, "draw_order")["keys"]
    );
    assert!(load_native(&saved).is_ok());

    let mesh = &original.document.mesh_order()[0];
    let slot = &original.document.slot_order()[0];
    let keys = wire.pointer_mut(path).unwrap().as_array_mut().unwrap();
    keys[0]["values"] = json!({slot: 75});
    keys[0]["mesh_values"] = json!({mesh: -80});
    let reset_id = uuid::Uuid::new_v4().to_string();
    keys.push(json!({"id":reset_id,"time":0.75,"values":{}}));
    assert!(load_native(&replace_project_json(&bytes, &wire)).is_err());
    wire["format_version"] = 42.into();
    let mixed = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let saved = native_bytes_with_resources(&mixed.document, &mixed.resources);
    let reopened = load_native(&saved).unwrap();
    let id = &reopened.motion_order()[0];
    assert_eq!(reopened.motion(id), mixed.document.motion(id));
    let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(&reopened, id).unwrap();
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let mut frame = zipzi_core::DrawableFrame::default();
    let base = reopened.mesh(mesh).unwrap().draw_order.unwrap_or_default() as i32;
    let setup = reopened.slot(slot).unwrap().draw_order;
    for (time, priority, slot_priority) in [
        (0.25, base, setup),
        (0.5, -80, 75),
        (0.75, base, setup),
        (0.6, -80, 75),
        (0., base, setup),
    ] {
        clip.evaluate(time, None, &Default::default(), &mut evaluator, &mut frame)
            .unwrap();
        assert_eq!(frame.drawables[0].draw_order, priority);
        assert_eq!(frame.slot_draw_orders[0], slot_priority);
    }
    wire.pointer_mut(path).unwrap()[0]["mesh_values"] = json!({slot: 2});
    assert!(load_native(&replace_project_json(&bytes, &wire)).is_err());
}

#[test]
fn v42_mixed_tracks_save_in_one_v43_collection_and_reopen_with_stable_ids() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let actor = zipzi_project::ProjectImporter::default()
        .import_spine(&path)
        .unwrap();
    let bytes = native_bytes_with_resources(&actor.document, &actor.resources);
    let mut legacy = legacy_wire::v48(&bytes);
    legacy["format_version"] = 42.into();
    let motion_id = &actor.document.motion_order()[0];
    // The SDK's typed authoring record still serializes to the v42 layout.
    let motion = &mut legacy["document"]["motions"][0];
    *motion = serde_json::to_value(actor.document.motion(motion_id).unwrap()).unwrap();
    let uuid = || uuid::Uuid::new_v4().to_string();
    let curve = |value| {
        json!({
            "id": uuid(), "target": {"kind": "model", "runtime_id": "Opacity"},
            "initial": {"id": uuid(), "time": 0., "value": value}, "segments": [], "extensions": {}
        })
    };
    motion["tracks"] = json!([curve(0.25), curve(0.75)]);
    motion["track_order"] = json!([motion["tracks"][1]["id"], motion["tracks"][0]["id"]]);
    let channels = &mut motion["skeletal"]["channels"];
    channels["attachments"] =
        json!([{"id":uuid(), "slot": actor.document.slot_order()[0], "keys": []}]);
    let mesh = actor
        .document
        .mesh(&actor.document.mesh_order()[0])
        .unwrap();
    let offsets = if mesh.skinning.is_some() {
        "influence_offsets"
    } else {
        "vertex_offsets"
    };
    channels["deforms"][&mesh.id] = json!({
        "id": uuid(), "keys":[{"id": uuid(), "time": 0., "offset": 0, "values": [], (offsets): []}]
    });
    let loaded = load_native_with_resources(&replace_project_json(&bytes, &legacy)).unwrap();
    let before = loaded.document.motion(motion_id).unwrap();
    let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
    let current = legacy_wire::v48(&saved);
    let motion = &current["document"]["motions"][0];
    assert_eq!(
        project_json(&saved)["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert!(motion.get("skeletal").is_none());
    assert_eq!(
        motion["binding_name"],
        before.skeletal.as_ref().unwrap().binding_name
    );
    let tracks = motion["tracks"].as_array().unwrap();
    assert!(tracks
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .eq(before.all_tracks().map(|t| t.id())));
    assert_eq!(
        tracks
            .iter()
            .map(|t| t["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "curve",
            "curve",
            "scalar",
            "attachment",
            "draw_order",
            "physics_reset",
            "sequence",
            "mesh_deform",
            "source_deform"
        ]
    );
    assert_eq!(
        motion["track_order"],
        legacy["document"]["motions"][0]["track_order"]
    );
    assert_eq!(stored_track(&current, "attachment")["keys"], json!([]));
    let reopened = load_native_with_resources(&saved).unwrap();
    assert_eq!(reopened.document.motion(motion_id), Some(before));
    assert_eq!(
        legacy_wire::v48(&native_bytes_with_resources(
            &reopened.document,
            &reopened.resources
        )),
        current
    );

    for kind in [
        "draw_order",
        "physics_reset",
        "sequence",
        "mesh_deform",
        "source_deform",
    ] {
        let mut invalid = current.clone();
        let mut extra = stored_track(&current, kind).clone();
        extra["id"] = uuid().into();
        extra["keys"] = json!([]);
        invalid["document"]["motions"][0]["tracks"]
            .as_array_mut()
            .unwrap()
            .push(extra);
        assert_eq!(
            load_native(&replace_project_json(&bytes, &invalid))
                .unwrap_err()
                .code,
            "INVALID_PROJECT"
        );
    }
    let mut invalid = current.clone();
    invalid["document"]["motions"][0]
        .as_object_mut()
        .unwrap()
        .remove("binding_name");
    assert!(load_native(&replace_project_json(&bytes, &invalid)).is_err());
    let empty_order = json!({"kind":"draw_order", "id":uuid(), "keys":[]});
    for tracks in [json!([]), json!([empty_order])] {
        let mut empty = current.clone();
        empty["document"]["motions"][0]["tracks"] = tracks;
        empty["document"]["motions"][0]["track_order"] = json!([]);
        let loaded = load_native_with_resources(&replace_project_json(&bytes, &empty)).unwrap();
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        assert_eq!(legacy_wire::v48(&saved), empty);
    }
    let mut invalid = legacy;
    invalid["format_version"] = 43.into();
    assert!(load_native(&replace_project_json(&bytes, &invalid)).is_err());
    let mut invalid = current;
    invalid["format_version"] = 42.into();
    assert!(load_native(&replace_project_json(&bytes, &invalid)).is_err());
}

#[test]
fn standalone_mesh_order_keys_can_play_without_a_rig() {
    use zipzi_core::skeleton::SkeletalChannels;
    use zipzi_core::state::OwnedDocument;
    let actor = actor_without_slot_members("timed-tracks.json");
    let source = &actor.document;
    let mut mesh = source.mesh(&source.mesh_order()[0]).unwrap().clone();
    mesh.parent_id = None;
    mesh.draw_order = Some(21.);
    let mut motion = source.motion(&source.motion_order()[0]).unwrap().clone();
    let payload = motion.skeletal.as_mut().unwrap();
    let mut track = payload.channels.draw_order.clone();
    track.keys[0].values.clear();
    track.keys[0].mesh_values.insert(mesh.id.clone(), -191);
    payload.channels = std::sync::Arc::new(SkeletalChannels {
        draw_order: track,
        ..Default::default()
    });
    let doc = DocumentState::from_owned(OwnedDocument {
        id: source.id().into(),
        parts: vec![source.part(&mesh.part_id).unwrap().clone()],
        assets: source
            .asset_order()
            .iter()
            .map(|id| source.asset(id).unwrap().clone())
            .collect(),
        meshes: vec![mesh],
        motions: vec![motion.clone()],
        ..Default::default()
    })
    .unwrap();
    let doc = load_native(&native_bytes_with_resources(&doc, &actor.resources)).unwrap();
    let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(&doc, &motion.id).unwrap();
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let mut frame = zipzi_core::DrawableFrame::default();
    for (time, order) in [(0., 21), (1., -191), (0., 21)] {
        clip.evaluate(time, None, &Default::default(), &mut evaluator, &mut frame)
            .unwrap();
        assert_eq!(frame.drawables[0].draw_order, order);
    }
    // Rebinding to an edited snapshot keeps the same targets and picks up new values.
    let mut edit = doc.builder();
    let channels = &mut motion.skeletal.as_mut().unwrap().channels;
    let key = &mut std::sync::Arc::make_mut(channels).draw_order.keys[0];
    *key.mesh_values.values_mut().next().unwrap() = 82;
    edit.replace_authored_motion(motion.clone()).unwrap();
    let edited = edit.freeze().unwrap().state;
    clip.evaluate_on(
        &edited,
        1.,
        None,
        &Default::default(),
        &mut evaluator,
        &mut frame,
    )
    .unwrap();
    assert_eq!(frame.drawables[0].draw_order, 82);
    let mut edit = edited.builder();
    std::sync::Arc::make_mut(&mut motion.skeletal.as_mut().unwrap().channels)
        .draw_order
        .keys[0]
        .mesh_values
        .clear();
    edit.replace_authored_motion(motion).unwrap();
    let edited = edit.freeze().unwrap().state;
    assert_eq!(
        clip.evaluate_on(
            &edited,
            1.,
            None,
            &Default::default(),
            &mut evaluator,
            &mut frame
        )
        .unwrap_err()
        .code,
        "STALE_CLIP_BINDING"
    );
}

#[test]
fn sequence_has_one_owner_in_v48_and_v53_and_rejects_duplicate_tables() {
    let p = zipzi_project::ProjectImporter::default()
        .import_spine(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/spine_compat/dating/sequence.json"),
        )
        .unwrap();
    let doc = &p.document;
    let id = doc
        .mesh_order()
        .iter()
        .find(|id| doc.mesh_sequence(id).is_some())
        .unwrap();
    let bytes = native_bytes_with_resources(doc, &p.resources);
    let mut wire = project_json(&bytes);
    let scene = &mut wire["document"]["scene"];
    let table = scene["skeletal"]["slots"][0]["members"][0]["Mesh"]["sequence"].clone();
    assert_eq!(table["frames"].as_array().unwrap().len(), 2);
    let meshes = scene["meshes"].as_array_mut().unwrap();
    assert!(meshes.iter().all(|m| m.get("sequence").is_none()));
    meshes.iter_mut().find(|m| m["id"] == *id).unwrap()["sequence"] = table.clone();
    assert_eq!(
        load_native(&replace_project_json(&bytes, &wire))
            .unwrap_err()
            .code,
        "INVALID_PROJECT"
    );
    let legacy = legacy_wire::v48(&bytes);
    let mut old_table = table.clone();
    for frame in old_table["frames"].as_array_mut().unwrap() {
        for uv in frame["uvs"].as_array_mut().unwrap() {
            uv["y"] = json!(1.0 - uv["y"].as_f64().unwrap());
        }
    }
    assert_eq!(
        legacy["document"]["slots"][0]["members"][0]["Mesh"]["sequence"],
        old_table
    );
    let mut bytes = replace_project_json(&bytes, &legacy);
    for _ in 0..3 {
        let opened = load_native_with_resources(&bytes).unwrap();
        assert_eq!(opened.document.mesh_sequence(id), doc.mesh_sequence(id));
        bytes = native_bytes_with_resources(&opened.document, &opened.resources);
        assert_eq!(
            project_json(&bytes)["document"]["scene"]["skeletal"]["slots"][0]["members"][0]["Mesh"]
                ["sequence"],
            table
        );
    }
}
