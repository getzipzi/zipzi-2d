//! Exercise the production graph reader and writer via the archive boundary.
mod support;
use serde_json::json;
use support::*;
use zipzi_core::state::DocumentState;
use zipzi_project::{codec::FUNCTION_DOCUMENT_VERSION, ProjectIo, ResourceStore, ResourceView};

const BLINK: &[u8] = include_bytes!("../../../fixtures/function_v1/blink-v48.zipzi");
const NEARBY: &[u8] = include_bytes!("../../../fixtures/function_v1/nearby-v48.zipzi");
const SHARED: &[u8] = include_bytes!("../../../fixtures/function_v1/shared-table-v48.zipzi");
const V22: &[u8] = include_bytes!("../../../fixtures/animation_curves/v22-motion.zipzi");

fn upgrade(doc: &DocumentState, resources: &ResourceView) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.zipzi");
    ProjectIo::new(dir.path(), ResourceStore::default())
        .with_function_format()
        .save(doc, resources, &path, None, || true)
        .unwrap();
    std::fs::read(path).unwrap()
}

#[test]
fn frozen_projects_keep_graph_resources_and_order_through_two_saves() {
    for source in [V22, BLINK, NEARBY, SHARED] {
        let base = load_native_with_resources(source).unwrap();
        let graph = base.document.function_data().unwrap();
        assert_eq!(
            project_json(source)["format_version"],
            base.document_version
        );
        let mut bytes = upgrade(&base.document, &base.resources);
        for _ in 0..2 {
            let wire = project_json(&bytes);
            assert_eq!(wire["format_version"], FUNCTION_DOCUMENT_VERSION);
            let doc = &wire["document"];
            assert!(doc["function_graph"]["functions"].is_object());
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
            assert_eq!(opened.document_version, FUNCTION_DOCUMENT_VERSION);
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
            assert_eq!(doc["assets"], project_json(source)["document"]["assets"]);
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
    let usage = source.curves.iter().next().unwrap();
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

#[test]
fn every_supported_document_version_opens_upgrades_and_reopens_twice() {
    // Both seeds are frozen pre-Function files, independent of the current writer.
    let oldest = include_bytes!("../../../fixtures/observe_inspection/projects/rotated-warp.zipzi");
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("historical.zipzi");
    let copy = dir.path().join("upgraded.zipzi");
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let upgrade = io.clone().with_function_format();
    for version in (22..=39).chain(41..=48) {
        let seed: &[u8] = if version <= 35 { oldest } else { BLINK };
        let mut wire = project_json(seed);
        match version {
            36..=38 => legacy_layout::group_v38_fields(&mut wire),
            39 | 41 | 42 => legacy_layout::split_motion_tracks(&mut wire),
            _ => {}
        }
        wire["format_version"] = version.into();
        let original = replace_project_json(seed, &wire);
        std::fs::write(&input, &original).unwrap();
        let old = io
            .load(&input, || true)
            .unwrap_or_else(|e| panic!("v{version} {e:?}"));
        assert_eq!(old.document_version, version);
        let data = old.document.function_data().unwrap();
        upgrade
            .save(&old.document, &old.resources, &copy, None, || true)
            .unwrap();
        let first = io
            .load(&copy, || true)
            .unwrap_or_else(|e| panic!("v{version} -> v53 {e:?}"));
        assert_eq!(
            io.target_version(&first.document),
            FUNCTION_DOCUMENT_VERSION
        );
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
            assert_eq!(loaded.document_version, FUNCTION_DOCUMENT_VERSION);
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
            for id in old.document.transform_order() {
                assert_eq!(loaded.document.transform(id), old.document.transform(id));
            }
        }
        assert_eq!(std::fs::read(&input).unwrap(), original);
        std::fs::remove_file(&copy).unwrap();
    }
}
