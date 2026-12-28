use super::*;
use crate::codec::{decode_state, encode_state};
use serde_json::{json, Value};
use zipzi_core::document::MotionCurve;
use zipzi_core::state::{DocumentState, OwnedDocument};
use zipzi_core::{BindingAxis, BindingAxisEditing, Mesh, MeshBinding, Parameter, Vec2};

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
                columns: (0..forms)
                    .map(|_| (mesh.base_positions.clone(), Default::default(), None))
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
        MotionClipView, MotionEvent, MotionKey, MotionSegment, MotionTrack, MotionTrackTarget,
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
        input.motions.push(MotionClipView {
            id: identity(),
            name: format!("motion{clip}"),
            duration: keys as f32,
            fps: 30.,
            looping: false,
            restricted_beziers: false,
            fade_in: None,
            fade_out: None,
            execution_order: Vec::new(),
            track_order: vec![],
            tracks: (0..tracks)
                .map(|_| MotionTrack {
                    before_first: zipzi_contract::function::BeforeFirst::Evaluate,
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
        let freeze_estimate = document_freeze_workspace(&decoded);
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
        legacy_layout::group_v24_fields(&mut legacy);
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
    legacy_layout::group_v24_fields(&mut document);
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
            Bone, BoneChannel, BoneRecord, BoundChannel, Channel, LegacyInterval, NumericCurve,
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
        part_id: Some(id(5).into()),
        skin_required: false,
        bone: Bone {
            id: id(6),
            name: "root".into(),
            parent_id: None,
            length: 1.,
            surface_anchor: None,
            motion_space: None,
            inherit: Default::default(),
            setup: Default::default(),
            ..Default::default()
        },
        display: None,
    });
    let motion = &mut input.motions[0];
    motion.duration = segments as f32;
    motion.tracks = Default::default();
    motion.skeletal = Some(SkeletalMotion {
        binding_name: "dense".into(),
        channels: std::sync::Arc::new(SkeletalChannels {
            scalars: vec![BoundChannel {
                before_first: zipzi_contract::function::BeforeFirst::Inactive,
                id: id(7),
                initial_key_id: id(8),
                target: id(6),
                channel: Channel::Bone(BoneChannel::Rotation),
                curve: NumericCurve {
                    initial: MotionPoint {
                        time: 0.,
                        value: 0.,
                    },
                    segments: std::sync::Arc::new(
                        (0..segments)
                            .map(|i| {
                                let time = i as f32;
                                LegacyInterval {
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
                                    continuous: false,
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
                                .try_into()
                                .unwrap()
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
        25,
        38,
        39,
        40,
        41,
        42,
        43,
        46,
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
    legacy_layout::group_v24_fields(&mut misplaced);
    assert_eq!(estimate(&misplaced), generic_estimate(&misplaced));
    calibrate(
        "v48_grouped_motions",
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

fn v53_geometry_state(objects: usize, vertices: usize, forms: usize) -> DocumentState {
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
                columns: (0..forms)
                    .map(|_| (mesh.base_positions.clone(), Default::default(), None))
                    .collect(),
            });
        }
        input.meshes.push(mesh);
    }
    DocumentState::from_owned(input).unwrap()
}

fn v53_warps_and_deltas(warps: usize, points: usize, forms: usize) -> Vec<u8> {
    use zipzi_core::{
        BindingSample, BlendShapeBinding, BlendShapeKeyTable, BlendShapeTargetKind, DeltaKeyforms,
        DeltaWarpKeyform, ParameterKind, SceneBinding, SceneTrack, Transform, WarpTransform,
    };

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
    input.parameters.push(Parameter {
        id: id(3),
        runtime_id: "bs".into(),
        minimum: 0.,
        maximum: 1.,
        default_value: 0.,
        kind: ParameterKind::BlendShape,
        ..Default::default()
    });
    let base_sample_id = id(4);
    let active_sample_id = id(5);
    input.blend_key_tables.push(BlendShapeKeyTable {
        id: id(6),
        parameter_id: id(3),
        samples: vec![
            BindingSample {
                id: base_sample_id.clone(),
                value: 0.,
            },
            BindingSample {
                id: active_sample_id.clone(),
                value: 1.,
            },
        ],
        base_sample_id: base_sample_id.clone(),
        keys: vec![],
        base_key_idx: 0,
    });
    let cols = 16u32;
    let rows = (points.max(4) as u32).div_ceil(cols + 1).max(1);
    let total_points = ((rows + 1) * (cols + 1)) as usize;
    let lattice: Vec<Vec2> = (0..total_points).map(|i| Vec2::new(i as f32, 0.)).collect();
    let delta_pts: Vec<Vec2> = (0..total_points).map(|_| Vec2::new(1., -1.)).collect();
    let zero_pts: Vec<Vec2> = vec![Vec2::default(); total_points];
    for n in 0..warps {
        let tid = id(100 + n * 4);
        input.transforms.push(Transform {
            id: tid.clone(),
            runtime_id: format!("warp{n}"),
            warp: WarpTransform {
                bezier: None,
                rows,
                columns: cols,
                quad: false,
                points: lattice.clone(),
            },
            ..Default::default()
        });
        if forms > 0 {
            let axis = BindingAxis::new(id(2), (0..forms).map(|i| i as f32).collect());
            let columns = zipzi_core::ShapeSamples::warp(
                tid.clone(),
                rows,
                cols,
                axis.samples.iter().map(|_| {
                    (
                        zipzi_core::WarpShape {
                            positions: lattice.clone(),
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            );
            input.scene_bindings.push(SceneBinding {
                id: id(101 + n * 4),
                axes: vec![axis],
                track: SceneTrack::Properties(columns),
            });
        }
        input.blend_bindings.push(BlendShapeBinding {
            id: id(102 + n * 4),
            target_id: tid,
            target_kind: BlendShapeTargetKind::Warp,
            key_table_id: id(6),
            constraint_ids: vec![],
            constraint_mix: Default::default(),
            keyforms: DeltaKeyforms::Warp(vec![
                DeltaWarpKeyform {
                    sample_id: base_sample_id.clone(),
                    points: zero_pts.clone(),
                    ..Default::default()
                },
                DeltaWarpKeyform {
                    sample_id: active_sample_id.clone(),
                    points: delta_pts.clone(),
                    ..Default::default()
                },
            ]),
        });
    }
    let state = DocumentState::from_owned(input).unwrap();
    crate::codec::encode_functions(&state, vec![]).unwrap()
}

fn v53_skinned_mesh(vertices: usize, influences_per_vertex: usize) -> Vec<u8> {
    use zipzi_core::{
        skeleton::{
            Bone, BoneInfluence, BoneRecord, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
        },
        Part,
    };

    let mut input = OwnedDocument {
        id: id(1),
        ..Default::default()
    };
    input.parts.push(Part {
        id: id(2),
        runtime_id: "rig".into(),
        ..Default::default()
    });
    for b in 0..influences_per_vertex {
        input.skeletal.bones.push(BoneRecord {
            part_id: Some(id(2).into()),
            skin_required: false,
            bone: Bone {
                id: id(10 + b),
                name: format!("b{b}"),
                parent_id: None,
                length: 1.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: Default::default(),
                ..Default::default()
            },
            display: None,
        });
    }
    let skinning = MeshSkinning {
        reference: None,
        vertices: (0..vertices as u32)
            .map(|vid| MeshSkinVertex {
                vertex_id: vid,
                influences: (0..influences_per_vertex)
                    .map(|b| MeshSkinInfluence {
                        id: b as u32,
                        bind: BoneInfluence {
                            bone_id: id(10 + b),
                            local: Vec2::new(vid as f32, b as f32),
                            weight: 1. / influences_per_vertex as f32,
                        },
                    })
                    .collect(),
            })
            .collect::<Vec<_>>()
            .into(),
    };
    input.meshes.push(Mesh {
        id: id(100),
        runtime_id: "skinned".into(),
        part_id: id(2),
        vertex_ids: (0..vertices as u32).collect(),
        base_positions: (0..vertices).map(|i| Vec2::new(i as f32, 0.)).collect(),
        uvs: vec![Vec2::default(); vertices],
        skinning: Some(std::sync::Arc::new(skinning)),
        ..Default::default()
    });
    let state = DocumentState::from_owned(input).unwrap();
    crate::codec::encode_functions(&state, vec![]).unwrap()
}

#[test]
fn v53_dense_geometry_skinning_and_functions_fit_smaller_decode_budget() {
    let estimate = |bytes: &[u8]| document_decode_workspace(bytes, &mut || true).unwrap();
    let generic_estimate = |bytes: &[u8]| {
        let mut doc: Value = serde_json::from_slice(bytes).unwrap();
        doc["format_version"] = (crate::codec::CURRENT_DOCUMENT_VERSION + 1).into();
        estimate(&serde_json::to_vec(&doc).unwrap())
    };

    // Single giant Table::Positions (tests double serde::Content buffering)
    // and many Table::Positions across definitions.
    for (objects, vertices, forms) in [(1, 8193, 0), (1, 8193, 2), (64, 128, 8)] {
        let state = v53_geometry_state(objects, vertices, forms);
        let bytes = crate::codec::encode_functions(&state, vec![]).unwrap();
        let name = format!("v53_geometry_{objects}_{vertices}_{forms}");
        calibrate(&name, &bytes, None);
        if objects > 1 && forms > 0 {
            assert!(
                estimate(&bytes) < generic_estimate(&bytes) / 3,
                "{name} did not gain expected v53 Vec2 discount"
            );
        }
    }

    // One large Warp lattice column plus deltas, then multiple smaller columns.
    for (warps, points, forms) in [(1, 2048, 8), (32, 100, 8)] {
        let bytes = v53_warps_and_deltas(warps, points, forms);
        let name = format!("v53_warps_deltas_{warps}_{points}_{forms}");
        calibrate(&name, &bytes, None);
        if warps > 1 {
            assert!(
                estimate(&bytes) < generic_estimate(&bytes) / 3,
                "{name} did not gain expected v53 lattice column/Delta discount"
            );
        }
    }

    // Dense MeshSkinning (4097 vertices x 4 influences).
    let skinned = v53_skinned_mesh(4097, 4);
    calibrate("v53_skinned_4097_4", &skinned, None);
    assert!(
        estimate(&skinned) < generic_estimate(&skinned) / 3,
        "v53_skinned_4097_4 did not gain expected skinning discount"
    );

    // Adversarial: escaped typed field names lose the discount and stay sound.
    let multi = crate::codec::encode_functions(&v53_geometry_state(4, 128, 4), vec![]).unwrap();
    let escaped = std::str::from_utf8(&multi)
        .unwrap()
        .replace("\"values\":", "\"\\u0076alues\":");
    assert!(estimate(escaped.as_bytes()) > estimate(&multi));
    calibrate("v53_escaped_values", escaped.as_bytes(), None);

    // Adversarial: unknown key with opaque array inside Vec2 stays at generic rate.
    let mut doc: Value = serde_json::from_slice(&multi).unwrap();
    let extra = json!(vec![0; 8193]);
    doc["document"]["scene"]["meshes"][0]["base_positions"][0]["extra"] = extra;
    let mutated = serde_json::to_vec(&doc).unwrap();
    calibrate("v53_opaque_inside_vec2", &mutated, None);

    // Helper: find matching closing brace for the '{' at `open`.
    let matching_brace = |text: &str, open: usize| {
        let mut depth = 0usize;
        for (i, b) in text.as_bytes()[open..].iter().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return open + i;
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced brace");
    };

    // Single giant Delta::Warp with reversed field order ("items" before "type"
    // forces serde to buffer DeltaKeyforms content a second time) and Table
    // Column with "values" before "kind".
    let big_delta = v53_warps_and_deltas(1, 8193, 0);
    let big_delta_text = std::str::from_utf8(&big_delta).unwrap();
    let rows_needle = "\"rows\":{\"type\":\"warp\",";
    let rows_start = big_delta_text.find(rows_needle).unwrap();
    let rows_close = matching_brace(big_delta_text, rows_start + "\"rows\":".len());
    let reversed_delta = format!(
        "{}\"rows\":{{{},\"type\":\"warp\"{}",
        &big_delta_text[..rows_start],
        &big_delta_text[rows_start + rows_needle.len()..rows_close],
        &big_delta_text[rows_close..]
    );
    calibrate("v53_reversed_delta_8193", reversed_delta.as_bytes(), None);

    // Table::Positions with "values" appearing before "kind".
    let big_table =
        crate::codec::encode_functions(&v53_geometry_state(1, 8193, 2), vec![]).unwrap();
    let big_table_text = std::str::from_utf8(&big_table).unwrap();
    let needle = "{\"kind\":\"positions\",";
    let start = big_table_text.find(needle).unwrap();
    let close = matching_brace(big_table_text, start);
    let reversed_table = format!(
        "{}{{{},\"kind\":\"positions\"{}",
        &big_table_text[..start],
        &big_table_text[start + needle.len()..close],
        &big_table_text[close..]
    );
    calibrate("v53_reversed_table_8193_2", reversed_table.as_bytes(), None);

    // Column::VertexOffsets with 8193 MeshVertexOffset entries.
    let mut offset_doc: Value = serde_json::from_slice(&big_table).unwrap();
    let functions = offset_doc["document"]["function_graph"]["functions"]
        .as_object_mut()
        .unwrap();
    for def in functions.values_mut() {
        if def.get("kind").and_then(Value::as_str) == Some("table") {
            let outputs = def["outputs"].as_object_mut().unwrap();
            if let Some(pos_col) = outputs.get_mut("positions") {
                let offsets: Vec<Value> = (0..8193)
                    .map(|i| json!({"vertex_id": i, "offset": {"x": i as f64, "y": 1.0}}))
                    .collect();
                *pos_col = json!({
                    "kind": "vertex_offsets",
                    "values": [offsets],
                });
            }
        }
    }
    let offset_bytes = serde_json::to_vec(&offset_doc).unwrap();
    // Decode succeeds (freeze rejects port type mismatch for mesh positions,
    // which is expected since we replaced Positions with VertexOffsets).
    let offset_estimate = estimate(&offset_bytes);
    let (offset_res, offset_usage) = allocation::measure(0, || {
        let bytes = offset_bytes.to_vec();
        decode_state(std::str::from_utf8(&bytes).unwrap())
    });
    println!(
        "v53_vertex_offsets_8193: input={}, decode_peak={}, estimate={offset_estimate}",
        offset_bytes.len(),
        offset_usage.peak
    );
    assert!(offset_res.is_ok());
    assert!(
        offset_usage.peak <= offset_estimate,
        "v53_vertex_offsets_8193: {offset_usage:?} exceeds {offset_estimate}"
    );
}

#[test]
fn native_open_releases_decode_scratch_but_preserves_the_reservation_floor() {
    use crate::{ImageMemoryBudget, ProjectIo, ResourceStore, ResourceView};
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("dense.zipzi");
    let budget = ImageMemoryBudget::new(32 << 20);
    budget.bind_host_budget(0, 32 << 20);
    let mut io = ProjectIo::new(
        root.path().join("cache"),
        ResourceStore::new(budget.clone()),
    );
    let state = v53_geometry_state(1, 8193, 2);
    io.save(&state, &ResourceView::default(), &path, None, || true)
        .unwrap();

    // The JSON decoder needs more than 8 MiB. The graph, freeze workspace
    // and ZIP index fit below that once temporary serde buffers are gone.
    let bytes = crate::codec::encode_functions(&state, vec![]).unwrap();
    let floor = 8 << 20;
    assert!(document_decode_workspace(&bytes, &mut || true).unwrap() > floor);
    let memory = Arc::new(budget.reserve_transfer(0).unwrap());
    io.set_open_memory(Some(memory.clone()));
    io.load(&path, || true).unwrap();
    assert!(memory.reserved_bytes() < floor);
    memory.ensure_at_least(floor).unwrap();
    io.load(&path, || true).unwrap();
    assert_eq!(memory.reserved_bytes(), floor);
}

#[test]
fn v53_legacy_switches_do_not_buffer_geometry() {
    use zipzi_core::skeleton::Bone;
    let state = v53_geometry_state(1, 8193, 0);
    let bytes = crate::codec::encode_functions(&state, vec![]).unwrap();
    let mut doc: Value = serde_json::from_slice(&bytes).unwrap();
    doc["document"]["scene"]["meshes"][0]["name"] = "reflection".into();
    calibrate(
        "mesh_named_reflection",
        &serde_json::to_vec(&doc).unwrap(),
        None,
    );

    let mut b = state.builder();
    b.create_bone(
        None,
        Bone {
            id: id(10001),
            runtime_id: "Test".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let bytes = crate::codec::encode_functions(&b.freeze().unwrap().state, vec![]).unwrap();
    let mut doc: Value = serde_json::from_slice(&bytes).unwrap();
    let setup = &mut doc["document"]["scene"]["skeletal"]["bones"][0]["bone"]["setup"];
    setup["reflect_x"] = false.into();
    setup["reflect_y"] = false.into();
    calibrate(
        "disabled_switches",
        &serde_json::to_vec(&doc).unwrap(),
        None,
    );

    // A retired column must not materialize neighboring large position arrays.
    let bytes = crate::codec::encode_functions(&v53_geometry_state(1, 8193, 2), vec![]).unwrap();
    let mut doc: Value = serde_json::from_slice(&bytes).unwrap();
    let table = doc["document"]["function_graph"]["functions"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .find(|v| v["kind"] == "table")
        .unwrap();
    table["outputs"]["reflect_x"] = json!({"kind":"reflection","values":[false,false]});
    calibrate(
        "disabled_column_with_positions",
        &serde_json::to_vec(&doc).unwrap(),
        None,
    );
}
