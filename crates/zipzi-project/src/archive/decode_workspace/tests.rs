use super::*;
use crate::codec::{decode_state, encode_state};
use serde_json::{json, Value};
use zipzi_core::document::MotionCurve;
use zipzi_core::state::{DocumentState, OwnedDocument};
use zipzi_core::{
    BindingAxis, BindingAxisEditing, Mesh, MeshBinding, MeshKeyform, Parameter, Vec2,
};

mod allocation;
#[path = "../../../tests/support/legacy_layout.rs"]
mod legacy_layout;

fn id(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

fn geometry(objects: usize, vertices: usize, forms: usize) -> Vec<u8> {
    let mut input = OwnedDocument {
        id: id(1),
        ..Default::default()
    };
    input.parameters.push(Parameter {
        id: id(2),
        runtime_id: "p".into(),
        minimum: 0.,
        maximum: forms.max(1) as f32,
        default_value: 0.,
        ..Default::default()
    });
    for n in 0..objects {
        let mesh = Mesh {
            id: id(3 + n * 2),
            runtime_id: format!("mesh{n}"),
            vertex_ids: (0..vertices as u32).collect(),
            base_positions: (0..vertices).map(|i| Vec2::new(i as f32, 0.)).collect(),
            uvs: vec![Vec2::default(); vertices],
            ..Default::default()
        };
        if forms > 0 {
            input.bindings.push(MeshBinding {
                id: id(4 + n * 2),
                mesh_id: mesh.id.clone(),
                axes: vec![BindingAxis::new(
                    id(2),
                    (0..forms).map(|i| i as f32).collect(),
                )],
                keyforms: (0..forms)
                    .map(|i| MeshKeyform {
                        keys: vec![i as f32],
                        positions: mesh.base_positions.clone(),
                        ..Default::default()
                    })
                    .collect(),
            });
        }
        input.meshes.push(mesh);
    }
    encode_state(&DocumentState::from_owned(input).unwrap(), vec![]).unwrap()
}

fn with_metadata(value: Value) -> Vec<u8> {
    let mut root: Value = serde_json::from_slice(&geometry(0, 0, 0)).unwrap();
    root["document"]["model3_settings"]["extensions"]["calibration"] = value;
    serde_json::to_vec(&root).unwrap()
}

fn motions(clips: usize, tracks: usize, keys: usize) -> Vec<u8> {
    use zipzi_core::document::{
        MotionClip, MotionEvent, MotionKey, MotionSegment, MotionTrack, MotionTrackTarget,
    };
    let bytes = geometry(0, 0, 0);
    let mut input = decode_state(std::str::from_utf8(&bytes).unwrap())
        .unwrap()
        .model;
    let mut next = 100;
    let mut identity = || {
        next += 1;
        id(next)
    };
    for clip in 0..clips {
        input.motions.push(MotionClip {
            id: identity(),
            name: format!("motion{clip}"),
            duration: keys as f32,
            fps: 30.,
            looping: false,
            restricted_beziers: false,
            fade_in: None,
            fade_out: None,
            track_order: vec![],
            tracks: (0..tracks)
                .map(|_| MotionTrack {
                    id: identity(),
                    target: MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::Parameter { parameter: id(2) },
                    },
                    initial: MotionKey {
                        id: identity(),
                        time: 0.,
                        value: 0.,
                    },
                    segments: std::sync::Arc::new(
                        (1..=keys)
                            .map(|k| {
                                MotionSegment::new(
                                    MotionKey {
                                        id: identity(),
                                        time: k as f32,
                                        value: (k % 2) as f32,
                                    },
                                    MotionCurve::Linear {},
                                )
                            })
                            .collect(),
                    ),
                    fade_in: None,
                    fade_out: None,
                    extensions: Default::default(),
                })
                .collect::<Vec<_>>()
                .into(),
            events: vec![MotionEvent {
                id: identity(),
                time: 0.5,
                value: "event".into(),
                extensions: Default::default(),
                skeletal: None,
            }]
            .into(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        });
    }
    encode_state(&DocumentState::from_owned(input).unwrap(), vec![]).unwrap()
}

fn calibrate(name: &str, input: &[u8], expected_error: Option<&str>) {
    let estimate = document_decode_workspace(input, &mut || true).unwrap();
    let (result, decoded_usage) = allocation::measure(0, || {
        // The input buffer is part of the estimate. Fixture generation is not.
        let bytes = input.to_vec();
        decode_state(std::str::from_utf8(&bytes).unwrap())
    });
    println!(
        "{name}: input={}, decode_peak={}, estimate={estimate}",
        input.len(),
        decoded_usage.peak
    );
    assert!(
        decoded_usage.peak <= estimate,
        "{name}: {decoded_usage:?} exceeds {estimate}"
    );
    if let Some(code) = expected_error {
        assert_eq!(result.err().expect("invalid fixture accepted").code, code);
    } else {
        let decoded = result.unwrap();
        let mut freeze_estimate = document_freeze_workspace(&decoded);
        if decoded.functions.is_some() {
            freeze_estimate = freeze_estimate.max(estimate.saturating_sub(input.len()));
        }
        assert!(decoded_usage.live >= 0);
        let (frozen, freeze_usage) =
            allocation::measure(decoded_usage.live as usize, || decoded.freeze());
        frozen.unwrap();
        println!(
            "{name}: freeze_peak={}, estimate={freeze_estimate}",
            freeze_usage.peak
        );
        assert!(
            freeze_usage.peak <= freeze_estimate,
            "{name}: freeze {freeze_usage:?} exceeds {freeze_estimate}"
        );
    }
}

#[test]
fn shared_stages_fit_the_decode_and_freeze_budgets() {
    use std::io::{Cursor, Read};

    let fixture = include_bytes!("../../../../../fixtures/function/playback/strands-v53.zipzi");
    let mut zip = zip::ZipArchive::new(Cursor::new(fixture)).unwrap();
    let mut bytes = Vec::new();
    zip.by_name("project.json")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    calibrate("shared_stages", &bytes, None);
}

#[test]
fn legacy_skeletal_event_migration_fits_the_decode_and_freeze_budgets() {
    use zipzi_core::skeleton::{Bone, Skeleton};
    use zipzi_core::Part;

    let mut wire: Value = serde_json::from_slice(&motions(1, 1, 2)).unwrap();
    wire["format_version"] = json!(27);
    legacy_layout::group_v38_fields(&mut wire);
    let document = &mut wire["document"];
    document["parts"] = json!([Part {
        id: id(10),
        runtime_id: "actor".into(),
        ..Default::default()
    }]);
    let motion = &mut document["animation_assets"]["motions"][0];
    let ordinary_events: Vec<_> = (0..512)
        .map(|i| {
            json!({"id":id(1000 + i),"time":0.5,"value":format!("pulse{}", i / 2),"extensions":{}})
        })
        .collect();
    motion["events"] = json!(ordinary_events);
    let legacy_events: Vec<_> = (0..256)
        .map(|i| json!({"time":0.5,"name":format!("pulse{i}"),"int":i,"float":0.,"string":""}))
        .collect();
    let mut rig = json!(Skeleton {
        bones: vec![Bone {
            id: id(11),
            name: "root".into(),
            parent_id: None,
            length: 1.,
            inherit: Default::default(),
            setup: Default::default(),
        }],
        ..Default::default()
    });
    rig["id"] = json!(id(12));
    rig["part_id"] = json!(id(10));
    rig["clips"]["legacy"] = json!({
        "motion_id": motion["id"],
        "scalars": [],
        "attachments": [],
        "events": legacy_events,
    });
    document["rig"] = rig;
    let bytes = serde_json::to_vec(&wire).unwrap();
    let decoded = decode_state(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(decoded.migration.unwrap().diagnostics.len(), 256);
    calibrate("v27 ambiguous skeletal events", &bytes, None);
}

#[test]
fn decode_estimate_covers_numeric_strings_and_metadata_at_multiple_sizes() {
    calibrate("empty", &geometry(0, 0, 0), None);
    // Include both sides of Vec growth boundaries, not only exact capacities.
    for count in [128, 129, 8192, 8193] {
        calibrate(
            &format!("numeric_{count}"),
            &with_metadata(json!(vec![0; count])),
            None,
        );
        // Quotes, backslashes, punctuation and multibyte UTF-8 must remain inside
        // strings in the scanner; serde also needs scratch for escaped values.
        calibrate(
            &format!("escaped_strings_{count}"),
            &with_metadata(json!("中文\\\"{},[]:".repeat(count))),
            None,
        );
        let members: serde_json::Map<String, Value> = (0..count)
            .map(|i| (format!("key{i}"), json!({"x": i, "tag": "label"})))
            .collect();
        calibrate(
            &format!("metadata_objects_{count}"),
            &with_metadata(Value::Object(members)),
            None,
        );
    }
    let mut padded = vec![b' '; 1 << 20];
    padded.extend(geometry(0, 0, 0));
    calibrate("whitespace", &padded, None);
}

#[test]
fn decode_estimate_covers_geometry_and_keyforms_at_multiple_sizes() {
    for (objects, vertices, forms) in [
        (1, 128, 0),
        (1, 8192, 0),
        (1, 8193, 0),
        (8, 16, 4),
        (64, 128, 8),
    ] {
        calibrate(
            &format!("geometry_{objects}_{vertices}_{forms}"),
            &geometry(objects, vertices, forms),
            None,
        );
    }
}

#[test]
fn decode_estimate_covers_motion_tracks_and_keys_at_multiple_sizes() {
    for (clips, tracks, keys) in [(1, 1, 4), (8, 4, 64)] {
        let bytes = motions(clips, tracks, keys);
        calibrate(&format!("motions_{clips}_{tracks}_{keys}"), &bytes, None);
        let mut legacy: Value = serde_json::from_slice(&bytes).unwrap();
        legacy_layout::group_v38_fields(&mut legacy);
        legacy["format_version"] = 22.into();
        for clip in legacy["document"]["animation_assets"]["motions"]
            .as_array_mut()
            .unwrap()
        {
            clip["opaque_source_content_hash"] = json!("0".repeat(64));
            for track in clip["tracks"].as_array_mut().unwrap() {
                for segment in track["segments"].as_array_mut().unwrap() {
                    *segment = json!({"kind":"linear","end":segment["end"].take()});
                }
            }
        }
        calibrate(
            &format!("v22_motions_{clips}_{tracks}_{keys}"),
            &serde_json::to_vec(&legacy).unwrap(),
            None,
        );
    }
}

#[test]
fn decode_estimate_covers_dense_bezier_motions() {
    let mut document: Value = serde_json::from_slice(&motions(1, 1, 8193)).unwrap();
    let segments = &mut document["document"]["motions"][0]["tracks"][0]["segments"];
    for (index, segment) in segments.as_array_mut().unwrap().iter_mut().enumerate() {
        let time = index as f64;
        segment["curve"] = json!({
            "kind": "bezier", "control1": {"time": time + 0.2, "value": 0.1},
            "control2": {"time": time + 0.8, "value": 0.9}, "preset": null
        });
        segment["frame_step"] = json!({"kind": "every_frames", "frames": 3});
    }
    let current = serde_json::to_vec(&document).unwrap();
    let estimate = document_decode_workspace(&current, &mut || true).unwrap();
    calibrate("typed_bezier_8193", &current, None);
    legacy_layout::group_v38_fields(&mut document);
    document["format_version"] = 23.into();
    let previous = serde_json::to_vec(&document).unwrap();
    let previous_estimate = document_decode_workspace(&previous, &mut || true).unwrap();
    assert!(previous_estimate.abs_diff(estimate) < OBJECT_ALLOWANCE + 2 * MEMBER_ALLOWANCE);
    calibrate("v23_bezier_8193", &previous, None);
}

fn skeletal_scalar_motion(segments: usize, samples: usize) -> DocumentState {
    use zipzi_core::{
        document::MotionPoint,
        skeleton::{
            Bone, BoneChannel, BoneRecord, Channel, ScalarCurve, ScalarSegment, ScalarTrack,
            SkeletalChannels, SkeletalMotion,
        },
        Part,
    };

    let bytes = motions(1, 1, 4);
    let mut input = decode_state(std::str::from_utf8(&bytes).unwrap())
        .unwrap()
        .model;
    input.parts.push(Part {
        id: id(5),
        runtime_id: "rig".into(),
        ..Default::default()
    });
    input.skeletal.bones.push(BoneRecord {
        part_id: id(5).into(),
        skin_required: false,
        bone: Bone {
            id: id(6),
            name: "root".into(),
            parent_id: None,
            length: 1.,
            inherit: Default::default(),
            setup: Default::default(),
        },
        display: None,
    });
    let motion = &mut input.motions[0];
    motion.duration = segments as f32;
    motion.tracks = Default::default();
    motion.skeletal = Some(SkeletalMotion {
        binding_name: "dense".into(),
        channels: std::sync::Arc::new(SkeletalChannels {
            scalars: vec![ScalarTrack {
                id: id(7),
                initial_key_id: id(8),
                target: id(6),
                channel: Channel::Bone(BoneChannel::Rotation),
                curve: ScalarCurve {
                    initial: MotionPoint {
                        time: 0.,
                        value: 0.,
                    },
                    segments: std::sync::Arc::new(
                        (0..segments)
                            .map(|i| {
                                let time = i as f32;
                                ScalarSegment {
                                    key_id: id(1000 + i),
                                    end: MotionPoint {
                                        time: time + 1.,
                                        value: 1.,
                                    },
                                    stepped: false,
                                    interior: (1..=samples)
                                        .map(|sample| MotionPoint {
                                            time: time + sample as f32 / (samples + 1) as f32,
                                            value: 0.5,
                                        })
                                        .collect(),
                                    spine_bezier: (samples == 0).then_some([
                                        MotionPoint {
                                            time: time + 0.2,
                                            value: 0.1,
                                        },
                                        MotionPoint {
                                            time: time + 0.7,
                                            value: 0.9,
                                        },
                                    ]),
                                }
                            })
                            .collect(),
                    ),
                },
            }],
            ..Default::default()
        }),
    });
    DocumentState::from_owned(input).unwrap()
}

#[test]
fn dense_skeletal_scalar_curves_fit_a_smaller_decode_budget() {
    use crate::{ImageMemoryBudget, ProjectIo, ResourceStore, ResourceView};
    use std::sync::Arc;

    let document = skeletal_scalar_motion(8193, 0);
    let bytes = encode_state(&document, vec![]).unwrap();
    calibrate("skeletal_bezier_8193", &bytes, None);
    let with_samples = skeletal_scalar_motion(1, 8193);
    let bytes = encode_state(&with_samples, vec![]).unwrap();
    calibrate("skeletal_interior_8193", &bytes, None);
    for (name, state) in [
        ("function_bezier_8193", &document),
        ("function_interior_8193", &with_samples),
    ] {
        calibrate(
            name,
            &crate::codec::encode_functions(state, vec![]).unwrap(),
            None,
        );
    }

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("dense-skeletal.zipzi");
    let budget = ImageMemoryBudget::new(32 << 20);
    let mut io = ProjectIo::new(
        root.path().join("cache"),
        ResourceStore::new(budget.clone()),
    );
    io.save(&document, &ResourceView::default(), &path, None, || true)
        .unwrap();
    budget.bind_host_budget(0, 32 << 20);
    io.set_open_memory(Some(Arc::new(budget.reserve_transfer(0).unwrap())));
    let loaded = io.load(&path, || true).unwrap();
    let id = &document.motion_order()[0];
    assert_eq!(loaded.document.motion(id), document.motion(id));
}

#[test]
fn typed_motion_estimate_keeps_opaque_fields_at_the_generic_rate() {
    let mut document: Value = serde_json::from_slice(&motions(2, 2, 64)).unwrap();
    let estimate = |doc: &Value| {
        document_decode_workspace(&serde_json::to_vec(doc).unwrap(), &mut || true).unwrap()
    };
    let generic_estimate = |doc: &Value| {
        let mut generic = doc.clone();
        // v22 materializes a whole clip as serde_json::Value during conversion.
        generic["format_version"] = 22.into();
        estimate(&generic)
    };
    let initial = estimate(&document);
    let initial_generic = generic_estimate(&document);
    assert!(initial < initial_generic * 3 / 4);

    // The typed legacy layout only applies to accepted versions. Files with a
    // newer header cannot claim its discount by embedding legacy track arrays.
    for version in [
        40,
        49,
        50,
        51,
        52,
        crate::codec::CURRENT_DOCUMENT_VERSION,
        crate::codec::CURRENT_DOCUMENT_VERSION + 1,
    ] {
        let mut unknown_layout = document.clone();
        unknown_layout["format_version"] = version.into();
        assert_eq!(estimate(&unknown_layout), initial_generic, "v{version}");
    }

    let mut misplaced = document.clone();
    legacy_layout::group_v38_fields(&mut misplaced);
    assert_eq!(estimate(&misplaced), generic_estimate(&misplaced));
    calibrate(
        "v39_grouped_motions",
        &serde_json::to_vec(&misplaced).unwrap(),
        Some("UNSUPPORTED_VERSION"),
    );

    let motion = &mut document["document"]["motions"][0];
    motion["extensions"]["data"] = json!(vec![json!({"shape":{"kind":"linear"}}); 8193]);
    assert_eq!(
        estimate(&document) - initial,
        generic_estimate(&document) - initial_generic
    );
    let bytes = serde_json::to_vec(&document).unwrap();
    calibrate("typed_motion_with_opaque_metadata", &bytes, None);

    let escaped = std::str::from_utf8(&bytes)
        .unwrap()
        .replace("\"segments\":", "\"\\u0073egments\":");
    assert!(
        document_decode_workspace(escaped.as_bytes(), &mut || true).unwrap() > estimate(&document)
    );
    calibrate("escaped_typed_field", escaped.as_bytes(), None);
}

#[test]
fn decode_estimate_covers_rejected_documents() {
    let mut root: Value = serde_json::from_slice(&geometry(0, 0, 0)).unwrap();
    root["unknown"] = json!(vec![0; 32768]);
    calibrate(
        "unknown_dense_field",
        &serde_json::to_vec(&root).unwrap(),
        Some("UNSUPPORTED_VERSION"),
    );
    calibrate(
        "duplicate_member",
        br#"{"format":"zipzi-project","format":"zipzi-project"}"#,
        Some("INVALID_PROJECT"),
    );
    let deep = format!("{}0{}", "[".repeat(130), "]".repeat(130));
    calibrate("excessive_depth", deep.as_bytes(), Some("INVALID_PROJECT"));
}

#[test]
fn scanner_ignores_string_punctuation_and_checks_cancellation_between_chunks() {
    for string in [
        "{}[],:".to_owned(),
        format!("{}\\\"{{}}[],:", "x".repeat((64 << 10) - 2)),
    ] {
        let literal = serde_json::to_vec(&string).unwrap();
        assert_eq!(
            document_decode_workspace(&literal, &mut || true).unwrap(),
            literal.len() + (literal.len() - 1) * STRING_BYTE_ALLOWANCE
        );
    }
    let bytes = vec![b' '; (64 << 10) + 1];
    let mut checks = 0;
    let error = document_decode_workspace(&bytes, &mut || {
        checks += 1;
        checks < 2
    })
    .unwrap_err();
    assert!(matches!(error, super::super::ArchiveError::Cancelled));
    assert_eq!(checks, 2);
}
