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
    assert_eq!(after["before_first"], "evaluate");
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
        support::legacy_layout::group_v24_fields(&mut actual);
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
    for version in 22..=24 {
        old["format_version"] = version.into();
        let loaded = load_native_with_resources(&replace_project_json(archive, &old)).unwrap();
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        assert_eq!(old["document"]["transforms"][0]["kind"], 1);
        assert_eq!(old["document"]["transforms"][1]["parent_id"], rotation);
        let wire = project_json(&saved);
        assert_eq!(
            wire["format_version"],
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        let scene = &wire["document"]["scene"];
        let transforms = scene["transforms"].as_array().unwrap();
        assert_eq!(transforms.len(), 1);
        assert_eq!(transforms[0]["id"], warp);
        assert_eq!(
            transforms[0]["parent_id"],
            json!({"kind":"bone","value":rotation})
        );
        let bone = &scene["skeletal"]["bones"][0]["bone"];
        assert_eq!(bone["id"], rotation);
        assert!(bone["parent_id"].is_null());
        assert_eq!(bone["length"], 0.);
        assert_eq!(bone["original_shape"]["snapshot"]["shape"]["kind"], "bone");
        assert_eq!(
            scene["meshes"][0]["parent_id"],
            json!({"kind":"warp","value":warp})
        );
        let reopened = load_native(&saved).unwrap();
        let id = rotation.as_str().unwrap();
        assert_eq!(reopened.bone(id), loaded.document.bone(id));
        assert_eq!(reopened.bone(id).unwrap().setup.rotation, 25.);
        let v48 = legacy_wire::v48(&saved);
        let parents = v48["document"]["transforms"].as_array().unwrap();
        assert!(parents.iter().all(|t| t.get("parent_id").is_none()));
        assert_eq!(
            parents.iter().find(|t| t["id"] == warp).unwrap()["geometry_parent"],
            json!({"kind":"transform","id":rotation})
        );
        let properties = &v48["document"]["meshes"][0];
        assert!(properties.get("properties").is_none() && properties.get("deformer_id").is_none());
        assert_eq!(
            properties["geometry_parent"],
            json!({"kind":"transform","id":warp})
        );
        for id in loaded.document.transform_order() {
            assert_eq!(reopened.transform(id), loaded.document.transform(id));
        }
        assert_eq!(reopened.mesh(&mesh), loaded.document.mesh(&mesh));
        let geometry = |state: &DocumentState| {
            let mut frame = zipzi_core::DrawableFrame::default();
            zipzi_core::evaluation::evaluate_frame_including_hidden(
                state,
                &Default::default(),
                &mut frame,
            )
            .into_result()
            .unwrap();
            let points = frame
                .deformers
                .iter()
                .find(|node| node.id == warp)
                .unwrap()
                .points
                .clone();
            let vertices = frame
                .drawables
                .iter()
                .find(|item| item.id == mesh)
                .unwrap()
                .positions
                .clone();
            assert!(!points.is_empty() && !vertices.is_empty());
            (points, vertices)
        };
        assert_eq!(geometry(&loaded.document), geometry(&reopened));
    }
}

fn mixed_bone_fixture() -> (DocumentState, zipzi_project::ResourceView, String) {
    use zipzi_core::{
        skeleton::{Bone, BoneChannel, BoneLocal},
        BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack, ShapeSamples,
        WarpShape,
    };
    let archive =
        include_bytes!("../../../fixtures/observe_inspection/projects/rotated-warp.zipzi");
    let base = load_native_with_resources(archive).unwrap();
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let pivot = base.document.bone_order()[0].clone();
    let warp = base.document.transform_order()[0].clone();
    let native = id(8000);
    let param = id(8001);
    let bone = base.document.bone(&pivot).unwrap();
    let mut pose = bone.setup;
    pose.x += 12.125;
    pose.appearance.opacity = 0.45;
    // Legacy native coordinates were serialized as the shortest decimal for
    // each f32. The neighboring direction pivot was already double precision.
    pose.y += 0.234567890123;
    let native_setup = BoneLocal {
        x: f64::from(-7.83_f32),
        y: f64::from(433.45_f32),
        shear_y: 5.,
        ..Default::default()
    };
    let source = prepare(&base.document, |edit| {
        edit.create_bone(
            base.document.bone_record(&pivot).unwrap().part_id.clone(),
            Bone {
                id: native.clone(),
                name: "Arm".into(),
                setup: native_setup,
                length: 33.,
                ..Default::default()
            },
        )?;
        edit.create_parameter(Parameter {
            id: param.clone(),
            maximum: 1.,
            name: "Bend".into(),
            ..Default::default()
        })?;
        let lattice = &base.document.transform(&warp).unwrap().warp;
        for (n, s) in [
            (
                8002,
                ShapeSamples::bone(
                    native.clone(),
                    false,
                    &BoneChannel::TRANSFORM,
                    &[
                        native_setup,
                        BoneLocal {
                            x: f64::from(1110.313_f32),
                            y: f64::from(-58.45_f32),
                            rotation: 28.,
                            scale_y: 0.7,
                            ..native_setup
                        },
                    ],
                ),
            ),
            (
                8003,
                ShapeSamples::uniform_bone(pivot.clone(), &[bone.setup, pose]),
            ),
            (
                8004,
                ShapeSamples::warp(
                    warp.clone(),
                    lattice.rows,
                    lattice.columns,
                    [0., 3.].map(|dx| {
                        let mut positions = lattice.points.clone();
                        positions[0].x += dx;
                        (
                            WarpShape {
                                positions,
                                bezier: None,
                            },
                            Default::default(),
                        )
                    }),
                ),
            ),
        ] {
            edit.create_scene_binding(SceneBinding {
                id: id(n),
                axes: vec![BindingAxis::new(&param, vec![0., 1.])],
                track: SceneTrack::Properties(s),
            })?;
        }
        Ok(())
    });
    (source, base.resources, pivot)
}

#[test]
fn legacy_rotation_mirrors_rejected_in_setup_snapshot_and_keyforms() {
    let (source, resources, pivot, ..) = mixed_bone_fixture();
    let bytes = native_bytes_with_resources(&source, &resources);
    let current = bytes.as_slice();
    let old = legacy_wire::v48(current);
    let reject = |wire: &Value| {
        let err = load_native(&replace_project_json(current, wire))
            .err()
            .unwrap();
        assert_eq!(err.code, "UNSUPPORTED_FEATURE", "{err:?}");
    };
    let mut legacy = old.clone();
    let rotation = legacy["document"]["transforms"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["id"] == pivot)
        .unwrap();
    rotation["rotation"]["reflect_x"] = true.into();
    reject(&legacy);
    let mut legacy = old.clone();
    let rotation = legacy["document"]["transforms"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["id"] == pivot)
        .unwrap();
    rotation["original_shape"] = json!({"auto_update":false,"first_key_seen":true,"snapshot":{"source":"manual","shape":{"kind":"rotation","pose":{"origin":{"x":0.0,"y":0.0},"angle":0.0,"scale":1.0,"reflect_x":false,"reflect_y":true}}}});
    reject(&legacy);
    let mut legacy = old.clone();
    let binding = legacy["document"]["scene_bindings"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["target_id"] == pivot)
        .unwrap();
    binding["keyforms"][1]["rotation"]["reflect_y"] = true.into();
    reject(&legacy);
}

#[test]
fn mixed_v47_v48_upgrade_separates_columns_discards_gizmos_and_keeps_authored_lengths() {
    let (source, resources, pivot) = mixed_bone_fixture();
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let native = id(8000);
    let param = id(8001);
    let native_setup = source.bone(&native).unwrap().setup;
    let playback = |doc: &DocumentState| {
        [0., 0.25, 0.5, 0.75, 1.].map(|v| {
            let mut frame = zipzi_core::DrawableFrame::default();
            zipzi_core::evaluation::evaluate_frame_including_hidden(
                doc,
                &zipzi_core::PreviewValues::from([(param.clone(), v)]),
                &mut frame,
            )
            .into_result()
            .unwrap();
            let pose = |id: &str| frame.bones.iter().find(|b| b.id == id).unwrap().clone();
            (
                pose(&native),
                pose(&pivot),
                frame.deformers[0].points.clone(),
                frame.drawables[0].positions.clone(),
                frame.drawables[0].opacity,
            )
        })
    };
    let expected = playback(&source);
    assert_ne!(expected[0].3, expected[4].3);
    let current = native_bytes_with_resources(&source, &resources);
    let old = legacy_wire::v48(&current);
    assert_eq!(old["document"]["bones"].as_array().unwrap().len(), 1);
    assert_eq!(
        old["document"]["bones"][0]["bone"]["setup"]["x"],
        json!(-7.83)
    );
    assert_eq!(old["document"]["transforms"].as_array().unwrap().len(), 2);
    let preferences = [
        "rotation_bone_lengths",
        "rotation_bone_reference_scales",
        "rotation_bone_angle_offsets",
    ];
    for version in [47, 48] {
        for settings in [None, Some([64., 1., 0.]), Some([123., 1.75, -41.])] {
            let mut input = old.clone();
            input["format_version"] = version.into();
            if let Some(values) = settings {
                for (field, value) in preferences.into_iter().zip(values) {
                    input["document"]["editor_state"][field] = json!({(pivot.as_str()):value});
                }
            }
            let loaded =
                load_native_with_resources(&replace_project_json(&current, &input)).unwrap();
            assert_eq!(loaded.document.bone(&pivot).unwrap().length, 0.);
            assert_eq!(
                loaded
                    .document
                    .bone_record(&pivot)
                    .unwrap()
                    .display
                    .as_ref()
                    .map(|d| d.icon_rotation),
                settings.map(|values| values[2] as f32)
            );
            assert_eq!(loaded.document.bone(&native).unwrap().length, 33.);
            assert_eq!(loaded.document.bone(&native).unwrap().setup, native_setup);
            assert_eq!(playback(&loaded.document), expected);
            let changed = prepare(&loaded.document, |e| {
                let mut b = loaded.document.bone(&pivot).unwrap().clone();
                b.length = 8.5;
                e.replace_bone(b, None)
            });
            let bytes = native_bytes_with_resources(&changed, &loaded.resources);
            let json = project_json(&bytes);
            let text = json.to_string();
            for field in preferences {
                assert!(!text.contains(field));
            }
            let reopened = load_native(&bytes).unwrap();
            assert_eq!(reopened.bone(&native).unwrap().length, 33.);
            assert_eq!(reopened.bone(&pivot).unwrap().length, 8.5);
            for n in 8002..=8004 {
                let binding = reopened.scene_binding(&id(n)).unwrap();
                assert_eq!(binding, source.scene_binding(&id(n)).unwrap());
                let samples = binding.track.properties().unwrap();
                assert_eq!(samples.outputs.len(), [7, 11, 8][(n - 8002) as usize]);
                if n == 8003 {
                    assert_eq!(samples.ports["scale_x"], samples.ports["scale_y"]);
                }
            }
            assert_eq!(playback(&reopened), expected);
        }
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
    old["format_version"] = 24.into();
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
            let path = if base["format_version"] == 24 {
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
    for version in [21, zipzi_project::codec::CURRENT_DOCUMENT_VERSION + 1]
        .into_iter()
        .chain(25..=46)
        .chain(49..=52)
    {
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
    let mut wire = legacy_wire::v48(&archive);
    let doc = &mut wire["document"];
    for slot in doc["slots"].as_array_mut().unwrap() {
        slot.as_object_mut().unwrap().remove("members");
    }
    for skin in doc["skins"].as_array_mut().unwrap() {
        skin["skin"]["entries"] = json!([]);
    }
    for motion in doc["motions"].as_array_mut().unwrap() {
        motion["tracks"]
            .as_array_mut()
            .unwrap()
            .retain(|t| t["kind"] != "sequence" && t["kind"] != "source_deform");
    }
    load_native_with_resources(&replace_project_json(&archive, &wire)).unwrap()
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
fn slot_editor_state_opens_from_v47_and_survives_current_save() {
    let actor = actor_without_slot_members("timed-tracks.json");
    let slot = &actor.document.slot_order()[0];
    let archive = native_bytes_with_resources(&actor.document, &actor.resources);
    let flags = json!({"objects": {(slot): {"locked": true, "hidden_in_editor": true}}});
    let mut v47 = legacy_wire::v48(&archive);
    v47["format_version"] = 47.into();
    v47["document"]["editor_state"] = flags;
    let loaded = load_native_with_resources(&replace_project_json(&archive, &v47)).unwrap();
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
    let part = actor.document.bone_record(bone).unwrap().part();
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
    old["format_version"] = 47.into();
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
fn spine_handles_and_v48_ordered_samples_keep_the_same_playback_through_save() {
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
    // The released flat record must not accept fields of the Function layout.
    for version in [47, 48] {
        let mut mixed = current.clone();
        mixed["format_version"] = json!(version);
        mixed["document"]["motions"][0]["tracks"][0]["sampling"] = json!("spine");
        assert_eq!(
            load_native(&replace_project_json(&bytes, &mixed))
                .unwrap_err()
                .code,
            "INVALID_PROJECT"
        );
    }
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
        "INVALID_PROJECT"
    );
    let mut legacy = current.clone();
    let segment = legacy
        .pointer_mut(pointer)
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
        let usage = source.tracks.get(&scalar.id).unwrap();
        let zipzi_core::function::FunctionDef::Curve(definition) = usage.definition.as_ref() else {
            panic!("expected a numeric curve")
        };
        assert_eq!(
            definition.before_first,
            zipzi_core::function::BeforeFirst::Inactive
        );
        let json = project_json(&saved);
        let graph = &json["document"]["function_graph"];
        let record = &graph["functions"][&usage.call.function_id];
        assert_eq!(record["kind"], "curve");
        assert_eq!(record["before_first"], "inactive");
        assert!(record.get("scalar").is_none());
        assert_eq!(record["initial"]["id"], scalar.initial_key_id);
        let stored = &record["segments"][0];
        assert_eq!(stored["end"]["id"], scalar.curve.segments[0].end.id);
        let rule = &stored["curve"];
        if has_handles {
            assert_eq!(rule["kind"], "uniform_cubic");
            assert_eq!(rule["control1"], controls[0]);
            assert_eq!(rule["control2"], controls[1]);
            assert!(rule.get("interior").is_none());
        } else {
            assert_eq!(rule["kind"], "sampled");
            assert_eq!(
                serde_json::from_value::<Vec<MotionPoint>>(rule["interior"].clone()).unwrap(),
                points
            );
        }
        assert_eq!(definition.initial.id, scalar.initial_key_id);
        assert_eq!(
            definition.segments[0].end.id,
            scalar.curve.segments[0].end.id
        );
        assert_eq!(definition.channel_curve().unwrap(), scalar.curve);
        let curve = &scalar.curve;
        let interval = &curve.segments[0];
        assert_eq!(interval.handles().is_some(), has_handles);
        assert_eq!(interval.samples(curve.initial).collect::<Vec<_>>(), points);
        for tick in -1..=101 {
            let time = tick as f32 / 100.;
            let mut previous = curve.initial;
            let expected = if time < 0. {
                -1.
            } else {
                points
                    .iter()
                    .chain([&interval.end.point()])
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
fn v48_slot_keys_and_mixed_keys_roundtrip_with_sparse_resets() {
    let original = actor_without_slot_members("timed-tracks.json");
    let bytes = native_bytes_with_resources(&original.document, &original.resources);
    let mut wire = legacy_wire::v48(&bytes);
    let index = wire["document"]["motions"][0]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .position(|t| t["kind"] == "draw_order")
        .unwrap();
    let path = &format!("/document/motions/0/tracks/{index}/keys");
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
fn v47_mixed_tracks_save_as_functions_and_reopen_with_stable_ids() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let actor = zipzi_project::ProjectImporter::default()
        .import_spine(&path)
        .unwrap();
    let bytes = native_bytes_with_resources(&actor.document, &actor.resources);
    let mut legacy = legacy_wire::v48(&bytes);
    legacy["format_version"] = 47.into();
    let motion_id = &actor.document.motion_order()[0];
    let motion = &mut legacy["document"]["motions"][0];
    let uuid = || uuid::Uuid::new_v4().to_string();
    let curve = |value| {
        json!({
            "kind":"curve", "id": uuid(), "target": {"kind": "model", "runtime_id": "Opacity"},
            "initial": {"id": uuid(), "time": 0., "value": value}, "segments": [], "extensions": {}
        })
    };
    let tracks = motion["tracks"].as_array_mut().unwrap();
    tracks.retain(|t| t["kind"] != "attachment");
    tracks.splice(0..0, [curve(0.25), curve(0.75)]);
    tracks.push(json!({"kind":"attachment","id":uuid(), "slot": actor.document.slot_order()[0], "keys": []}));
    let mesh = actor
        .document
        .mesh(&actor.document.mesh_order()[0])
        .unwrap();
    let offsets = if mesh.skinning.is_some() {
        "influence_offsets"
    } else {
        "vertex_offsets"
    };
    tracks.push(json!({"kind":"mesh_deform","target":mesh.id,
        "id": uuid(), "keys":[{"id": uuid(), "time": 0., "offset": 0, "values": [], (offsets): []}]
    }));
    motion["track_order"] = json!([motion["tracks"][1]["id"], motion["tracks"][0]["id"]]);
    let loaded = load_native_with_resources(&replace_project_json(&bytes, &legacy)).unwrap();
    let before = loaded.document.motion(motion_id).unwrap();
    let mut expected: Vec<String> =
        serde_json::from_value(legacy["document"]["motions"][0]["track_order"].clone()).unwrap();
    expected.extend(
        before
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .tracks()
            .map(|t| t.id().to_owned()),
    );
    assert_eq!(before.track_order, expected);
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

#[test]
fn v53_rejects_mislabeled_unified_bones_and_warps() {
    let bytes = include_bytes!("../../../fixtures/function/legacy/rotated-warp-v54.zipzi");
    let mut wire = project_json(bytes);
    wire["format_version"] = 53.into();
    for field in [
        "/document/scene/transforms",
        "/document/scene/skeletal/bones",
    ] {
        let mut bad = wire.clone();
        *bad.pointer_mut(field).unwrap() = json!([]);
        let error = load_native(&replace_project_json(bytes, &bad))
            .err()
            .unwrap();
        assert_eq!(error.code, "INVALID_PROJECT", "{error:?}");
    }
}

#[test]
fn v54_shared_and_nested_wiring_roundtrips() {
    for name in [
        "direct",
        "nested",
        "split",
        "caller-before-child",
        "caller-after-child",
        "graph-only",
        "graph-shared",
        "graph-constant",
    ] {
        let bytes = fs::read(format!(
            "{}/../../fixtures/function/v54-wiring/{name}.zipzi",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let loaded = load_native_with_resources(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(loaded.document_version, 54);
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let doc = project_json(&saved);
        let graph = &doc["document"]["function_graph"];
        let text = doc.to_string();
        for token in ["ReflectX", "ReflectY", "reflect_x", "reflect_y"] {
            assert!(!text.contains(token), "{name}: {token}");
        }
        if name == "graph-shared" {
            let app = &graph["instances"]["character"]["applications"][0];
            assert_eq!(app["weight"]["call_id"], "switch");
            assert!(graph["functions"]["character"]["calls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == "switch"));
        }
        if name == "nested" {
            assert!(
                !doc["document"]["function_catalog"]["poses"]["applications"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
        }
        let reopened = load_native_with_resources(&saved).unwrap();
        assert_eq!(
            loaded.document.function_data().unwrap(),
            reopened.document.function_data().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn v53_rotated_warp_preserves_display_and_pose_on_upgrade() {
    let bytes = include_bytes!("../../../fixtures/function/legacy/rotated-warp-v53.zipzi");
    let source = project_json(bytes);
    let transforms = &source["document"]["scene"]["transforms"];
    let opened = load_native_with_resources(bytes).unwrap();
    assert_eq!(opened.document_version, 53);
    let saved = native_bytes_with_resources(&opened.document, &opened.resources);
    let wire = project_json(&saved);
    assert_eq!(
        wire["format_version"],
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let scene = &wire["document"]["scene"];
    let bone = &scene["skeletal"]["bones"][0]["bone"];
    assert_eq!(bone["id"], transforms[0]["id"]);
    assert_eq!(bone["setup"]["rotation"], 25.0);
    assert_eq!(
        bone["base_angle"],
        transforms[0]["data"]["Rotation"]["base_angle"]
    );
    assert_eq!(
        scene["skeletal"]["bones"][0]["display"]["icon_rotation"],
        0.0
    );
    assert_eq!(
        scene["transforms"][0]["parent_id"],
        json!({"kind":"bone","value":bone["id"]})
    );
    assert_eq!(
        scene["transforms"][0]["warp"],
        transforms[1]["data"]["Warp"]
    );
    let reopened = load_native_with_resources(&saved).unwrap();
    assert_eq!(
        reopened.document_version,
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    assert_eq!(opened.document.rig(), reopened.document.rig());
    assert_eq!(
        opened.document.function_data().unwrap(),
        reopened.document.function_data().unwrap()
    );
}

#[test]
fn v53_explicit_rotation_display_angle_survives_once() {
    let source = include_bytes!("../../../fixtures/function/legacy/rotated-warp-v53.zipzi");
    let mut wire = project_json(source);
    let pivot = wire["document"]["scene"]["transforms"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for angle in [0., 90., -41.] {
        wire["document"]["editor_state"]["preferences"]["rotation_bone_angle_offsets"] =
            json!({(pivot.as_str()):angle});
        let loaded = load_native_with_resources(&replace_project_json(source, &wire)).unwrap();
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let reopened = load_native(&saved).unwrap();
        let record = reopened.bone_record(&pivot).unwrap();
        assert_eq!(record.display.as_ref().unwrap().icon_rotation, angle);
        assert_eq!(record.bone.setup.rotation, 25.);
        assert_eq!(record.bone.base_angle, 0.);
    }
}

#[test]
fn v54_display_changes_leave_pivot_pose_and_mesh_unchanged() {
    let source = include_bytes!("../../../fixtures/function/legacy/rotated-warp-v53.zipzi");
    let project = load_native_with_resources(source).unwrap();
    let saved = native_bytes_with_resources(&project.document, &project.resources);
    let mut wire = project_json(&saved);
    for (display, expected) in [
        (Value::Null, None),
        (json!({"icon_rotation":17.}), Some(17.)),
    ] {
        wire["document"]["scene"]["skeletal"]["bones"][0]["display"] = display;
        let doc = load_native(&replace_project_json(&saved, &wire)).unwrap();
        let id = &doc.bone_order()[0];
        assert_eq!(
            doc.bone_record(id)
                .unwrap()
                .display
                .as_ref()
                .map(|d| d.icon_rotation),
            expected
        );
        assert_eq!(doc.bone(id), project.document.bone(id));
        let evaluate = |doc: &DocumentState| {
            let mut frame = zipzi_core::DrawableFrame::default();
            zipzi_core::evaluation::evaluate_frame(doc, &Default::default(), &mut frame)
                .into_result()
                .unwrap();
            (frame.bones, frame.drawables[0].positions.clone())
        };
        assert_eq!(evaluate(&doc), evaluate(&project.document));
    }
}

#[test]
fn v53_rotation_motion_properties_reopen_as_bone_channels() {
    let source = include_bytes!("../../../fixtures/function/legacy/rotated-warp-v53.zipzi");
    let template = project_json(include_bytes!(
        "../../../fixtures/function/playback/slider-v53.zipzi"
    ));
    let t = &template["document"];
    let motion = t["motion_instances"][1].as_str().unwrap();
    let instance = &t["function_graph"]["instances"][motion];
    let root = instance["function_id"].as_str().unwrap();
    let composite = &t["function_graph"]["functions"][root];
    let leaf = composite["calls"][0]["function_id"].as_str().unwrap();
    for (kind, channel, contribution, want) in [
        ("rotation", "origin_x", "offset", vec!["X"]),
        ("rotation", "origin_y", "offset", vec!["Y"]),
        ("rotation", "angle", "offset", vec!["Rotation"]),
        ("rotation", "scale", "factor", vec!["ScaleX", "ScaleY"]),
        ("deformer_appearance", "opacity", "offset", vec!["Opacity"]),
        ("rotation", "reflect_y", "selection", vec![]),
    ] {
        let mut wire = project_json(source);
        let doc = &mut wire["document"];
        doc["motion_instances"] = json!([motion]);
        doc["motion_roots"] = json!([t["motion_roots"][1]]);
        doc["motion_properties"][motion] = t["motion_properties"][motion].clone();
        doc["motion_properties"][motion]["skeletal_binding"] = Value::Null;
        let pivot = doc["scene"]["transforms"][0]["id"].clone();
        let graph = &mut doc["function_graph"];
        graph["instances"][motion] = instance.clone();
        graph["instances"][motion]["applications"][0]["target"] = json!({"kind":"property","key":{"kind":kind,"deformer":pivot,"channel":channel},"contribution":contribution});
        graph["functions"][root] = composite.clone();
        graph["functions"][leaf] = t["function_graph"]["functions"][leaf].clone();
        let loaded = load_native_with_resources(&replace_project_json(source, &wire));
        if want.is_empty() {
            assert_eq!(loaded.err().unwrap().code, "UNSUPPORTED_FEATURE");
            continue;
        }
        let loaded = loaded.unwrap_or_else(|err| panic!("{channel}: {err:?}"));
        let saved = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let reopened = load_native(&saved).unwrap();
        for state in [&loaded.document, &reopened] {
            let mut preview = zipzi_animation::MotionEditingPreview::new(state);
            preview.sample(Some(motion), 0.5).unwrap();
            let frame = preview.evaluate_drawables().unwrap();
            let pose = &frame.bones[0];
            // The source curve is linear from 10 to 20. The setup is
            // (37, 62), 25 degrees and unit scale. No display offset enters FK.
            let angle = if channel == "angle" { 40_f64 } else { 25_f64 }.to_radians();
            let scale = if channel == "scale" { 15. } else { 1. };
            assert_eq!(
                pose.origin,
                [
                    if channel == "origin_x" { 52. } else { 37. },
                    if channel == "origin_y" { 77. } else { 62. }
                ]
            );
            for (actual, expected) in [
                (pose.x_axis, [angle.cos() * scale, angle.sin() * scale]),
                (pose.y_axis, [-angle.sin() * scale, angle.cos() * scale]),
            ] {
                assert!(
                    (actual[0] - expected[0]).hypot(actual[1] - expected[1]) < 0.0001,
                    "{channel}: {actual:?} vs {expected:?}"
                );
            }
        }
        let current = project_json(&saved);
        let apps = current["document"]["function_graph"]["instances"][motion]["applications"]
            .as_array()
            .unwrap();
        assert_eq!(
            apps.iter()
                .map(|app| app["target"]["key"]["channel"].as_str().unwrap())
                .collect::<Vec<_>>(),
            want
        );
        assert_eq!(
            loaded.document.function_data().unwrap(),
            reopened.function_data().unwrap()
        );
    }
}

#[path = "native_compatibility/v53.rs"]
mod v53;
