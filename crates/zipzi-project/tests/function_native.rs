//! Exercise the production graph reader and writer via the archive boundary.
#[path = "function_native/calls.rs"]
mod calls;
#[path = "function_native/controls.rs"]
mod controls;
#[path = "function_native/edits.rs"]
mod edits;
#[path = "function_native/samples.rs"]
mod samples;
#[path = "function_native/shape_columns.rs"]
mod shape_columns;
#[path = "function_native/slider.rs"]
mod slider;
#[path = "function_native/stages.rs"]
mod stages;
mod support;
use serde_json::json;
use support::*;
use zipzi_core::state::DocumentState;
use zipzi_project::{codec::CURRENT_DOCUMENT_VERSION, ProjectIo, ResourceStore, ResourceView};

const BLINK: &[u8] = include_bytes!("../../../fixtures/function/legacy/blink-v48.zipzi");
const NEARBY: &[u8] = include_bytes!("../../../fixtures/function/legacy/nearby-v48.zipzi");
const SHARED: &[u8] = include_bytes!("../../../fixtures/function/legacy/shared-table-v48.zipzi");
const V22: &[u8] = include_bytes!("../../../fixtures/animation_curves/v22-motion.zipzi");

fn upgrade(doc: &DocumentState, resources: &ResourceView) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.zipzi");
    ProjectIo::new(dir.path(), ResourceStore::default())
        .save(doc, resources, &path, None, || true)
        .unwrap();
    std::fs::read(path).unwrap()
}

#[test]
fn mixed_track_execution_order_survives_key_edits_and_reopen() {
    let bytes = include_bytes!("../../../fixtures/function/calls/blink-v53.zipzi");
    let mut wire = project_json(bytes);
    let motion = "54000000-0000-4000-8000-000000000003";
    let graph = &mut wire["document"]["function_graph"];
    let root = &mut graph["functions"][format!("motion/{motion}")];
    for key in ["calls", "outputs"] {
        root[key].as_array_mut().unwrap().swap(0, 1);
    }
    graph["instances"][motion]["applications"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    let loaded = load_native_with_resources(&replace_project_json(bytes, &wire)).unwrap();
    let source = loaded.document.motion_source(motion).unwrap();
    let order = |s: &zipzi_core::state::MotionSource| {
        s.tracks
            .iter()
            .map(|u| u.call.id.clone())
            .collect::<Vec<_>>()
    };
    let expected = order(source);
    assert_eq!(expected[0], "54000000-0000-4000-8000-000000000008");
    let mut clip = loaded.document.motion(motion).unwrap().clone();
    clip.tracks[0].initial.value = 0.6;
    let edited = prepare(&loaded.document, |b| b.replace_motion(clip));
    assert_eq!(order(edited.motion_source(motion).unwrap()), expected);
    let saved = native_bytes_with_resources(&edited, &loaded.resources);
    let reopened = load_native_with_resources(&saved).unwrap();
    assert_eq!(
        order(reopened.document.motion_source(motion).unwrap()),
        expected
    );
    assert_eq!(
        reopened.document.motion(motion).unwrap().tracks[0]
            .initial
            .value,
        0.6
    );
}

#[test]
fn current_motion_graph_requires_sampling_and_explicit_track_membership() {
    let bytes = include_bytes!("../../../fixtures/function/calls/blink-v53.zipzi");
    let wire = project_json(bytes);
    let motion = "54000000-0000-4000-8000-000000000003";
    let lid = "54000000-0000-4000-8000-000000000008";
    let doc = &wire["document"];
    let root = &doc["function_graph"]["functions"][format!("motion/{motion}")];
    let call = root["calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == lid)
        .unwrap();
    let leaf = call["function_id"].as_str().unwrap();
    assert_eq!(
        doc["function_graph"]["functions"][leaf]["before_first"],
        "inactive"
    );
    assert_eq!(
        doc["motion_properties"][motion]["track_properties"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    assert!(load_native_with_resources(bytes).is_ok());
    for case in [
        "missing_rule",
        "old_layout",
        "invalid_step",
        "dangling_track",
        "missing_table",
    ] {
        let mut changed = wire.clone();
        let doc = &mut changed["document"];
        let curve = &mut doc["function_graph"]["functions"][leaf];
        match case {
            "missing_rule" => {
                curve.as_object_mut().unwrap().remove("before_first");
            }
            "old_layout" => {
                doc["motion_properties"][motion]["curve_properties"] = json!({});
            }
            "invalid_step" => {
                curve["segments"][0]["frame_step"] = json!({"kind":"every_frames","frames":2});
            }
            "dangling_track" => {
                doc["motion_properties"][motion]["track_properties"]["unknown"] = json!({});
            }
            "missing_table" => {
                doc["motion_properties"][motion]
                    .as_object_mut()
                    .unwrap()
                    .remove("track_properties");
            }
            _ => unreachable!(),
        }
        assert!(
            load_native_with_resources(&replace_project_json(bytes, &changed)).is_err(),
            "{case}"
        );
    }
}

#[test]
fn frozen_projects_keep_graph_resources_and_order_through_two_saves() {
    for source in [
        V22,
        BLINK,
        NEARBY,
        SHARED,
        samples::SINGLE,
        samples::SHARED,
        samples::CAT,
        samples::FACE,
        include_bytes!("../../../fixtures/function/calls/blink-v53.zipzi"),
        include_bytes!("../../../fixtures/function/legacy/shared-bone-v54.zipzi"),
    ] {
        let base = load_native_with_resources(source).unwrap();
        let graph = base.document.function_data().unwrap();
        let original = project_json(source);
        assert_eq!(original["format_version"], base.document_version);
        let mut bytes = upgrade(&base.document, &base.resources);
        for _ in 0..2 {
            let wire = project_json(&bytes);
            assert_eq!(wire["format_version"], CURRENT_DOCUMENT_VERSION);
            let doc = &wire["document"];
            assert!(doc["function_graph"]["functions"].is_object());
            if base.document_version == CURRENT_DOCUMENT_VERSION {
                for field in ["function_graph", "motion_properties"] {
                    assert_eq!(doc[field], original["document"][field], "{field}");
                }
            }
            for name in [
                "bindings",
                "parameters",
                "scene_bindings",
                "blend_key_tables",
                "blend_bindings",
                "blend_constraints",
                "motions",
            ] {
                assert!(doc.get(name).is_none(), "{name}");
            }
            let opened = load_native_with_resources(&bytes).unwrap();
            assert_eq!(opened.document_version, CURRENT_DOCUMENT_VERSION);
            assert_eq!(opened.diagnostics, base.diagnostics);
            assert_eq!(opened.document.function_data().unwrap(), graph);
            assert_eq!(opened.document.motion_order(), base.document.motion_order());
            assert_eq!(opened.document.mesh_order(), base.document.mesh_order());
            for id in base.document.motion_order() {
                assert_eq!(opened.document.motion(id), base.document.motion(id));
            }
            for id in base.document.mesh_order() {
                assert_eq!(opened.document.mesh(id), base.document.mesh(id));
            }
            // Resource keys are local to the store that loaded the file.
            // The descriptor carries the persisted ID, name, dimensions and digest.
            assert_eq!(doc["assets"], original["document"]["assets"]);
            assert_eq!(opened.stats.unique_assets, base.stats.unique_assets);
            assert_eq!(opened.stats.asset_bytes, base.stats.asset_bytes);
            bytes = native_bytes_with_resources(&opened.document, &opened.resources);
        }
    }
}

#[test]
fn graph_only_key_edit_preserves_unreferenced_definitions_and_has_no_legacy_fallback() {
    let base = load_native_with_resources(BLINK).unwrap();
    let bytes = upgrade(&base.document, &base.resources);
    let mut wire = project_json(&bytes);
    let clip_id = &base.document.motion_order()[0];
    let source = base.document.motion_source(clip_id).unwrap();
    let usage = source.tracks.iter().next().unwrap();
    let id = &usage.call.function_id;
    let functions = &mut wire["document"]["function_graph"]["functions"];
    functions["detached"] = functions[id].clone();
    functions[id]["initial"]["value"] = json!(0.25);
    let loaded = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let mut clip = loaded.document.motion(clip_id).unwrap().clone();
    assert_eq!(clip.tracks[0].initial.value, 0.25);
    clip.tracks[0].initial.value = 0.6;
    let edited = prepare(&loaded.document, |b| b.replace_motion(clip));
    let saved = native_bytes_with_resources(&edited, &loaded.resources);
    let reopened = load_native(&saved).unwrap();
    assert_eq!(
        reopened.motion(clip_id).unwrap().tracks[0].initial.value,
        0.6
    );
    assert_eq!(
        project_json(&saved)["document"]["function_graph"]["functions"]["detached"],
        wire["document"]["function_graph"]["functions"]["detached"]
    );
    let mut data = reopened.function_data().unwrap();
    assert_eq!(data.function_references(id).len(), 1);
    assert_eq!(
        data.remove_unreferenced_function(id).unwrap_err().code,
        "FUNCTION_IN_USE"
    );
    assert!(data.function_references("detached").is_empty());
    data.remove_unreferenced_function("detached").unwrap();
    assert!(!data.function_graph.functions.contains_key("detached"));
    for key in ["motions", "bindings", "parameters", "scene_bindings"] {
        let mut invalid = wire.clone();
        invalid["document"][key] = json!([]);
        assert_eq!(
            load_native(&replace_project_json(&bytes, &invalid))
                .unwrap_err()
                .code,
            "INVALID_PROJECT"
        );
    }
    let mut bad = wire;
    bad["document"]["function_graph"]["functions"][&source.function_id]["calls"][0]
        ["function_id"] = json!("missing");
    assert_eq!(
        load_native(&replace_project_json(&bytes, &bad))
            .unwrap_err()
            .code,
        "MISSING_FUNCTION"
    );
}

// Append only. Keep this independent of the production decoder and writer so
// changing either cannot silently change the compatibility contract.
const PROTECTED_DOCUMENT_VERSIONS: &[u64] = &[22, 23, 24, 47, 48, 53, 54];

#[test]
fn every_supported_document_version_opens_upgrades_and_reopens_twice() {
    assert_eq!(
        PROTECTED_DOCUMENT_VERSIONS.last(),
        Some(&CURRENT_DOCUMENT_VERSION),
        "A new write version needs a documented incompatibility and a frozen fixture"
    );
    let oldest = include_bytes!("../../../fixtures/observe_inspection/projects/rotated-warp.zipzi");
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("historical.zipzi");
    let copy = dir.path().join("upgraded.zipzi");
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    for &version in PROTECTED_DOCUMENT_VERSIONS {
        let original =
            match version {
                // These pre-Function layouts share the fields exercised by each seed.
                22..=24 | 47..=48 => {
                    let seed: &[u8] = if version <= 24 { oldest } else { BLINK };
                    let mut wire = project_json(seed);
                    wire["format_version"] = version.into();
                    replace_project_json(seed, &wire)
                }
                53 => include_bytes!("../../../fixtures/function/legacy/rotated-warp-v53.zipzi")
                    .to_vec(),
                54 => include_bytes!("../../../fixtures/function/legacy/rotated-warp-v54.zipzi")
                    .to_vec(),
                _ => panic!("Missing frozen project for v{version}"),
            };
        let wire = project_json(&original);
        assert_eq!(wire["format_version"], version);
        std::fs::write(&input, &original).unwrap();
        let old = io
            .load(&input, || true)
            .unwrap_or_else(|e| panic!("v{version} {e:?}"));
        assert_eq!(old.document_version, version);
        // Only the pre-Function wire stores bottom-left UVs.
        if version <= 48 {
            for mesh in wire["document"]["meshes"].as_array().unwrap() {
                let opened = old.document.mesh(mesh["id"].as_str().unwrap()).unwrap();
                let uvs = mesh["uvs"].as_array().unwrap();
                assert_eq!(uvs.len(), opened.uvs.len());
                for (source, uv) in uvs.iter().zip(&opened.uvs) {
                    assert_eq!(uv.x, source[0].as_f64().unwrap() as f32);
                    assert_eq!(uv.y, 1. - source[1].as_f64().unwrap() as f32);
                }
            }
        }
        let data = old.document.function_data().unwrap();
        stages::check_copy(&old);
        io.save(&old.document, &old.resources, &copy, None, || true)
            .unwrap();
        // Compare against the frozen writer as well as our own reader. A
        // simultaneous change on both sides must not reuse the version.
        if version == CURRENT_DOCUMENT_VERSION {
            let written = project_json(&std::fs::read(&copy).unwrap());
            assert_eq!(written["document"]["scene"], wire["document"]["scene"]);
        }
        let first = io
            .load(&copy, || true)
            .unwrap_or_else(|e| panic!("v{version} -> v{CURRENT_DOCUMENT_VERSION} {e:?}"));
        assert_eq!(first.document_version, CURRENT_DOCUMENT_VERSION);
        io.save(
            &first.document,
            &first.resources,
            &copy,
            Some(&first.metadata.fingerprint),
            || true,
        )
        .unwrap();
        let second = io.load(&copy, || true).unwrap();
        for loaded in [&first, &second] {
            assert_eq!(loaded.document_version, CURRENT_DOCUMENT_VERSION);
            assert_eq!(loaded.document.function_data().unwrap(), data, "v{version}");
            assert_eq!(loaded.diagnostics, old.diagnostics);
            assert_eq!(loaded.stats.unique_assets, old.stats.unique_assets);
            assert_eq!(loaded.stats.asset_bytes, old.stats.asset_bytes);
            assert_eq!(loaded.document.editor_state(), old.document.editor_state());
            assert_eq!(
                loaded.document.hierarchy_order(),
                old.document.hierarchy_order()
            );
            for id in old.document.mesh_order() {
                assert_eq!(loaded.document.mesh(id), old.document.mesh(id));
            }
            assert_eq!(loaded.document.bone_order(), old.document.bone_order());
            for id in old.document.bone_order() {
                assert_eq!(
                    loaded.document.bone_record(id),
                    old.document.bone_record(id)
                );
            }
            for id in old.document.transform_order() {
                assert_eq!(loaded.document.transform(id), old.document.transform(id));
            }
        }
        assert_eq!(std::fs::read(&input).unwrap(), original);
        std::fs::remove_file(&copy).unwrap();
    }
}

#[test]
fn reader_preserves_shared_keys_through_existing_motion_edits_and_rollback_save() {
    let base = load_native_with_resources(BLINK).unwrap();
    let idle = &base.document.motion_order()[0];
    let (state, happy) = duplicate_blink(&base.document);
    let a = state
        .motion_source(idle)
        .unwrap()
        .tracks
        .iter()
        .next()
        .unwrap();
    let b = state
        .motion_source(happy)
        .unwrap()
        .tracks
        .iter()
        .next()
        .unwrap();
    assert_ne!(a.call.function_id, b.call.function_id);
    let bytes = upgrade(&state, &base.resources);
    let mut wire = project_json(&bytes);
    let doc = &mut wire["document"];
    let root = &state.motion_source(happy).unwrap().function_id;
    doc["function_graph"]["functions"][root]["calls"][0]["function_id"] =
        json!(&a.call.function_id);
    let keys = |id: &str| {
        let t = &state.motion(id).unwrap().tracks[0];
        std::iter::once(t.initial.id.clone())
            .chain(t.segments.iter().map(|s| s.end.id.clone()))
            .collect::<Vec<_>>()
    };
    let aliases: std::collections::BTreeMap<_, _> =
        keys(idle).into_iter().zip(keys(happy)).collect();
    doc["motion_properties"][happy]["track_properties"][&b.call.id]["key_aliases"] =
        json!(&aliases);
    let linked = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let usage = linked
        .document
        .motion_source(happy)
        .unwrap()
        .tracks
        .get(&b.call.id)
        .unwrap();
    let local = keys(happy);
    for (index, pair) in local.windows(2).enumerate() {
        let page = usage.data_page(index, 1).unwrap();
        let zipzi_core::document::TrackContent::Numeric {
            initial, segments, ..
        } = page.content
        else {
            panic!("expected numeric track")
        };
        assert_eq!(initial.id, pair[0]);
        assert_eq!(segments[0].end.id, pair[1]);
    }
    let mut editor = linked.document.editor_state().clone();
    editor
        .objects
        .entry(a.curve().unwrap().initial.id.clone())
        .or_default()
        .locked = true;
    let mut draft = linked.document.builder();
    draft.set_editor_state(editor).unwrap();
    let mut clip = linked.document.motion(happy).unwrap().clone();
    clip.tracks[0].initial.value = 0.4;
    assert_eq!(
        draft
            .replace_authored_motion(clip.clone())
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
    assert!(draft.freeze().is_err());

    let edited = prepare(&linked.document, |b| b.replace_authored_motion(clip));
    let output = native_bytes_with_resources(&edited, &linked.resources);
    let reloaded = load_native(&output).unwrap();
    for id in [idle.as_str(), happy] {
        let track = &reloaded.motion(id).unwrap().tracks[0];
        assert_eq!(track.initial.id, keys(id)[0]);
        assert_eq!(track.initial.value, 0.4);
    }
    let left = reloaded
        .motion_source(idle)
        .unwrap()
        .tracks
        .iter()
        .next()
        .unwrap();
    let right = reloaded
        .motion_source(happy)
        .unwrap()
        .tracks
        .iter()
        .next()
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&left.definition, &right.definition));
    assert_eq!(
        reloaded.function_data().unwrap(),
        edited.function_data().unwrap()
    );
}

#[test]
fn runtime_export_discloses_curve_copies_and_keeps_the_native_links() {
    use zipzi_project::{TransferFormat, TransferSnapshot};
    let base = load_native_with_resources(BLINK).unwrap();
    let idle = &base.document.motion_order()[0];
    let (state, happy) = duplicate_blink(&base.document);
    let source = &state.motion(idle).unwrap().tracks[0].id;
    let other = &state.motion(happy).unwrap().tracks[0].id;
    let linked = prepare(&state, |b| b.link_motion_curve(happy, other, Some(source)));
    let dir = tempfile::tempdir().unwrap();
    let snapshot = TransferSnapshot::new(linked, base.resources, vec![]).unwrap();
    let receipt = snapshot
        .publish(TransferFormat::Runtime, &dir.path().join("export"))
        .unwrap();
    assert!(receipt
        .notices
        .iter()
        .any(|note| note.contains("motion3 stores shared curves")));
    assert_eq!(
        snapshot.document().motion_curve_users(other).unwrap(),
        [source, other]
    );
}

fn duplicate_blink(document: &DocumentState) -> (DocumentState, &'static str) {
    use zipzi_core::document::{MotionContainer, MotionEdit};
    let idle = &document.motion_order()[0];
    let happy = "30000000-0000-4000-8000-000000000099";
    let state = prepare(document, |b| {
        b.edit_motion(MotionEdit::DuplicateClip {
            source: idle.clone(),
            id: happy.into(),
            name: "Happy".into(),
            registration_id: "30000000-0000-4000-8000-000000000098".into(),
            destination: MotionContainer::Root,
        })
    });
    (state, happy)
}

#[test]
fn linking_rejects_a_curve_longer_than_the_destination_clip() {
    let base = load_native(BLINK).unwrap();
    let (state, happy) = duplicate_blink(&base);
    let idle = &base.motion_order()[0];
    let source = &state.motion(idle).unwrap().tracks[0].id;
    let mut target = state.motion(happy).unwrap().clone();
    target.duration = 0.5;
    std::sync::Arc::make_mut(&mut target.tracks[0].segments)[0]
        .end
        .time = 0.5;
    let shorter = prepare(&state, |b| b.replace_authored_motion(target));
    let other = &shorter.motion(happy).unwrap().tracks[0].id;
    let mut draft = shorter.builder();
    let result = draft
        .link_motion_curve(happy, other, Some(source))
        .and_then(|_| draft.freeze().map(|_| ()));
    assert_eq!(result.unwrap_err().code, "INVALID_MOTION_POINT");
    assert_eq!(shorter.motion_curve_users(other).unwrap(), [other]);
}

#[test]
fn removing_a_private_binding_releases_the_grid_and_allows_reattachment() {
    let base = load_native_with_resources(BLINK).unwrap();
    let doc = &base.document;
    let id = &doc.binding_order()[0];
    let grid = doc.mesh_shape(id).unwrap();
    let detached = prepare(doc, |b| b.remove_binding(id));
    let detached = load_native_with_resources(&upgrade(&detached, &base.resources)).unwrap();
    assert!(detached.document.binding(id).is_none());
    let data = detached.document.function_data().unwrap();
    let name = &grid.call.function_id;
    assert!(data.function_references(name).is_empty());
    assert!(!data.function_graph.functions.contains_key(name));
    assert!(doc
        .function_data()
        .unwrap()
        .function_graph
        .functions
        .contains_key(name));
    let mut binding = doc.binding(id).unwrap().clone();
    std::sync::Arc::make_mut(binding.columns.components[0].as_mut().unwrap())[0] = 0.25;
    let reattached = prepare(&detached.document, |b| b.create_binding(binding.clone()));
    let saved = load_native(&upgrade(&reattached, &detached.resources)).unwrap();
    assert_eq!(saved.binding(id), Some(&binding));
    assert_eq!(
        saved
            .function_data()
            .unwrap()
            .function_references(name)
            .len(),
        1
    );
}

#[test]
fn editing_an_imported_grid_keeps_its_definition_and_port_names() {
    let base = load_native_with_resources(BLINK).unwrap();
    let id = &base.document.binding_order()[0];
    let original = &base.document.mesh_shape(id).unwrap().call.function_id;
    let bytes = upgrade(&base.document, &base.resources);
    let mut wire = project_json(&bytes);
    let functions = wire["document"]["function_graph"]["functions"]
        .as_object_mut()
        .unwrap();
    let mut body = functions.remove(original).unwrap();
    let opacity = body["outputs"]
        .as_object_mut()
        .unwrap()
        .remove("opacity")
        .unwrap();
    body["outputs"]["alpha"] = opacity;
    functions.insert("Lid".into(), body);
    let root = functions.get_mut("character").unwrap();
    let call = root["calls"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|call| call["id"] == *id)
        .unwrap();
    call["function_id"] = json!("Lid");
    let port = root["outputs"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|port| port["call_id"] == *id && port["output_id"] == "opacity")
        .unwrap();
    port["output_id"] = json!("alpha");
    let opened = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let mut binding = opened.document.binding(id).unwrap().clone();
    std::sync::Arc::make_mut(binding.columns.components[0].as_mut().unwrap())[0] = 0.25;
    let edited = prepare(&opened.document, |b| b.replace_binding(binding.clone()));
    let saved = load_native(&upgrade(&edited, &opened.resources)).unwrap();
    assert_eq!(saved.binding(id), Some(&binding));
    let grid = saved.mesh_shape(id).unwrap();
    assert_eq!(grid.call.function_id, "Lid");
    assert_eq!(grid.ports.0["opacity"], "alpha");
    let detached = prepare(&edited, |b| b.remove_binding(id));
    let saved = load_native(&upgrade(&detached, &opened.resources)).unwrap();
    assert!(saved
        .function_data()
        .unwrap()
        .function_graph
        .functions
        .contains_key("Lid"));
}

#[test]
fn grid_v53_validates_unused_columns_and_ordinary_rows() {
    use std::collections::BTreeSet;
    use zipzi_core::PartKeyform;
    let seed = include_bytes!("../../../fixtures/function/scalar/grid-v53.zipzi");
    let mut raw = project_json(seed);
    let functions = &mut raw["document"]["function_graph"]["functions"];
    let scalar = functions["eye-weight"].clone();
    assert_eq!(scalar["sampling"], "exact");
    let axes = scalar["axes"].as_array().unwrap();
    let cells = scalar["outputs"]["value"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(mut i, _)| {
            let samples = axes
                .iter()
                .filter(|a| a["unassigned"] != true)
                .map(|a| {
                    let keys = a["samples"].as_array().unwrap();
                    let key = &keys[i % keys.len()];
                    i /= keys.len();
                    key["id"].clone()
                })
                .collect::<Vec<_>>();
            json!({"samples":samples})
        })
        .collect::<Vec<_>>();
    let mut names = vec!["eye-weight", "shape"];
    let points = vec![json!({"x":1.,"y":0.}); 4];
    functions["shape"] = json!({"kind":"table","sampling":"ordinary","axes":scalar["axes"],"outputs":{
        "pivot":{"kind":"coordinate","values":vec![0.123456789012345f64;cells.len()]},
        "lattice":{"kind":"warp_points","rows":1,"columns":1,"values":vec![json!({"positions":points});cells.len()]}
    }});
    functions["dormant"] = json!({"kind":"table","sampling":"ordinary","axes":scalar["axes"],"outputs":{"draw":{"kind":"optional_order","values":vec![None::<f32>;cells.len()]}}});
    // Inject dormant definitions using the actual v53 field names. Deliberately
    // do not serialize a Grid here: a simultaneous reader/writer rename must fail.
    for (name, mut payload) in [
        ("part_grid", json!(PartKeyform::default())),
        ("glue_grid", json!({"intensity":0.5})),
    ] {
        let rows = cells
            .iter()
            .map(|cell| {
                payload["samples"] = cell["samples"].clone();
                payload.clone()
            })
            .collect::<Vec<_>>();
        functions[name] =
            json!({"kind":name,"output_id":"value","table":{"axes":scalar["axes"],"rows":rows}});
        names.push(name);
    }
    let mut corrupt = raw.clone();
    corrupt["document"]["function_graph"]["functions"]["dormant"]["outputs"]["draw"]["values"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(load_native(&replace_project_json(seed, &corrupt)).is_err());
    let mut bytes = replace_project_json(seed, &raw);
    for _ in 0..2 {
        let project = load_native_with_resources(&bytes).unwrap();
        bytes = upgrade(&project.document, &project.resources);
        let wire = project_json(&bytes);
        assert_eq!(
            wire["format_version"],
            zipzi_project::codec::CURRENT_DOCUMENT_VERSION
        );
        for name in &names {
            let expected = &raw["document"]["function_graph"]["functions"][*name];
            let actual = &wire["document"]["function_graph"]["functions"][*name];
            let keys = |v: &serde_json::Value| {
                v.as_object()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect::<BTreeSet<_>>()
            };
            assert_eq!(keys(actual), keys(expected));
            if *name == "eye-weight" || *name == "shape" {
                assert_eq!(actual, expected);
                continue;
            }
            assert_eq!(
                keys(&actual["table"]),
                BTreeSet::from(["axes".into(), "rows".into()])
            );
            assert_eq!(actual["table"]["axes"], scalar["axes"]);
            for (i, cell) in cells.iter().enumerate() {
                assert_eq!(actual["table"]["rows"][i]["samples"], cell["samples"]);
            }
        }
    }
    for name in names {
        let mut corrupt = raw.clone();
        let defs = &mut corrupt["document"]["function_graph"]["functions"];
        defs["unused"] = defs[name].clone();
        if name == "eye-weight" || name == "shape" {
            let port = if name == "shape" { "lattice" } else { "value" };
            defs["unused"]["outputs"][port]["values"]
                .as_array_mut()
                .unwrap()
                .pop();
            assert!(load_native(&replace_project_json(seed, &corrupt)).is_err());
            let mut mixed = raw.clone();
            mixed["document"]["function_graph"]["functions"][name]["table"] =
                json!({"axes":axes,"rows":cells});
            assert!(load_native(&replace_project_json(seed, &mixed)).is_err());
            continue;
        }
        defs["unused"]["table"]["rows"]
            .as_array_mut()
            .unwrap()
            .swap(0, 1);
        assert!(
            load_native(&replace_project_json(seed, &corrupt)).is_err(),
            "{name}"
        );
        let mut mixed = raw.clone();
        let def = &mut mixed["document"]["function_graph"]["functions"][name];
        def["axes"] = def["table"]["axes"].clone();
        def["keyforms"] = def["table"]["rows"].clone();
        assert!(
            load_native(&replace_project_json(seed, &mixed)).is_err(),
            "{name}"
        );
        mixed["document"]["function_graph"]["functions"][name]
            .as_object_mut()
            .unwrap()
            .remove("table");
        assert!(
            load_native(&replace_project_json(seed, &mixed)).is_err(),
            "{name}"
        );
    }
}

#[test]
fn nested_shape_axis_removal_preserves_local_port_names_and_call_ids() {
    use zipzi_core::{
        document::{AxisReduction, BindingGridEdit, GridOperation},
        function::*,
    };
    let mut archive = project_json(samples::FACE);
    let defs = &mut archive["document"]["function_graph"]["functions"];
    let FunctionDef::Composite(mut child) =
        serde_json::from_value(defs["character"].clone()).unwrap()
    else {
        panic!()
    };
    let original = child.calls[0].id.clone();
    child.calls[0].id = "leaf".into();
    for out in &mut child.outputs {
        if out.call_id == original {
            out.call_id = "leaf".into();
        }
    }
    for (scope, call_id) in [("inner", "a"), ("middle", "b")] {
        let mut parent = child.clone();
        let mut args = std::collections::BTreeMap::new();
        for (i, input) in child.inputs.iter_mut().enumerate() {
            let old = input.id.clone();
            input.id = format!("{scope}-{i}");
            args.insert(input.id.clone(), Argument::Input(old.clone()));
            for arg in child
                .calls
                .iter_mut()
                .flat_map(|c| c.arguments.values_mut())
            {
                if arg.input() == Some(old.as_str()) {
                    *arg = Argument::Input(input.id.clone());
                }
            }
        }
        parent.calls = vec![Call {
            id: call_id.into(),
            function_id: scope.into(),
            arguments: args,
            weights: None,
        }];
        for e in &mut parent.outputs {
            e.call_id = call_id.into();
            e.output_id = e.id.clone();
        }
        defs[scope] = json!(FunctionDef::Composite(child));
        child = parent;
    }
    defs["character"] = json!(FunctionDef::Composite(child));
    let loaded =
        load_native_with_resources(&replace_project_json(samples::FACE, &archive)).unwrap();
    let doc = loaded.document;
    let binding = &doc.binding_order()[0];
    let axis = doc.binding(binding).unwrap().axes[1].id.clone();
    let edited = prepare(&doc, |b| {
        b.edit_binding_grid(
            BindingGridEdit::Edit {
                owner: binding.clone(),
                operation: GridOperation::RemoveAxis {
                    axis_id: axis.clone(),
                    reduction: Some(AxisReduction::Slice(0.)),
                    keep_pending: false,
                },
            },
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
    });
    let reopened = load_native_with_resources(&upgrade(&edited, &loaded.resources))
        .unwrap()
        .document;
    let FunctionDef::Composite(inner) = reopened.function_definition("inner").unwrap() else {
        panic!()
    };
    assert_eq!(inner.calls[0].id, "leaf");
    assert_eq!(inner.calls[0].arguments.len(), 1);
    assert_eq!(
        inner.calls[0].arguments.values().next().unwrap().input(),
        Some("inner-0")
    );
    assert_eq!(reopened.binding(binding).unwrap().axes.len(), 1);
}
