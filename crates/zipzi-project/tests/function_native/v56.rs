use super::*;
use zipzi_project::codec::STAGE_DOCUMENT_VERSION;

pub(super) fn check_copy(old: &zipzi_project::LoadedProject) {
    let upgraded = old.document.clone().with_stage_format();
    let expected = old.document.function_snapshot().unwrap();
    let mut bytes = upgrade(&upgraded, &old.resources);
    for _ in 0..2 {
        let wire = project_json(&bytes);
        assert_eq!(wire["format_version"], STAGE_DOCUMENT_VERSION);
        let copy = load_native_with_resources(&bytes).unwrap();
        assert_eq!(copy.document_version, STAGE_DOCUMENT_VERSION);
        assert!(copy.document.stage_format());
        assert_eq!(
            copy.document.function_snapshot().unwrap().graph(),
            expected.graph()
        );
        assert_eq!(
            copy.document.function_data().unwrap(),
            old.document.function_data().unwrap()
        );
        assert_eq!(copy.document.physics(), old.document.physics());
        assert_eq!(copy.document.pose(), old.document.pose());
        assert_eq!(copy.document.rig(), old.document.rig());
        assert_eq!(copy.document.editor_state(), old.document.editor_state());
        assert_eq!(
            copy.document.model3_settings(),
            old.document.model3_settings()
        );
        assert_eq!(copy.stats.asset_bytes, old.stats.asset_bytes);
        assert_eq!(copy.stats.unique_assets, old.stats.unique_assets);
        for id in old.document.mesh_order() {
            assert_eq!(copy.document.mesh(id), old.document.mesh(id));
        }
        bytes = upgrade(&copy.document, &copy.resources);
    }
}

#[test]
fn staged_archive_retains_all_function_generations() {
    for source in [
        v53::SINGLE,
        v53::SHARED,
        v53::CAT,
        v53::FACE,
        include_bytes!("../../../../fixtures/function_v2/blink-v54.zipzi"),
        include_bytes!("../../../../fixtures/function_v3/joy-v55.zipzi"),
        include_bytes!("../../../../fixtures/function_v3/hair-v55.zipzi"),
        include_bytes!("../../../../fixtures/function_v3/slider-v55.zipzi"),
    ] {
        check_copy(&load_native_with_resources(source).unwrap());
    }
}

#[test]
fn stage_storage_has_one_owner_and_rejects_tampering() {
    let old = load_native_with_resources(include_bytes!(
        "../../../../fixtures/function_v3/hair-v55.zipzi"
    ))
    .unwrap();
    let mut doc = old.document.clone().with_stage_format();
    let mut prefs = doc.editor_state().clone();
    let param = &doc.parameter_order()[0];
    prefs.breath_preview_parameters = Some(vec![param.clone()]);
    prefs.cursor_preview_bindings = Some(
        [(
            param.clone(),
            zipzi_core::document::CursorPreviewBinding {
                axis: zipzi_core::document::CursorPreviewAxis::X,
                reversed: true,
                influence_percent: 35.,
            },
        )]
        .into(),
    );
    let settings = zipzi_project::model3::import_settings(
        &doc,
        &json!({"Groups":[{"Target":"Parameter","Name":"EyeBlink","Ids":["ParamX"]}]}),
    )
    .unwrap();
    doc = prepare(&doc, |b| {
        b.set_editor_state(prefs)?;
        b.set_model3_settings(settings)
    });
    let bytes = upgrade(&doc, &old.resources);
    let wire = project_json(&bytes);
    let d = &wire["document"];
    let root = d["physics"]["binding"]["instance_id"].as_str().unwrap();
    let defs = &d["function_graph"]["functions"];
    let group = defs[root]["calls"][0]["function_id"].as_str().unwrap();
    assert!(defs[group]["nodes"].is_array());
    assert!(d["physics"].get("data").is_none());
    assert!(d["pose"].get("groups").is_none());
    assert!(d["expressions"][0].get("fields").is_none());
    let copy = load_native_with_resources(&bytes).unwrap();
    assert_eq!(copy.document.editor_state(), doc.editor_state());
    assert_eq!(copy.document.model3_settings(), doc.model3_settings());
    check_copy(&copy);
    for change in 0..7 {
        let mut bad = wire.clone();
        let doc = &mut bad["document"];
        match change {
            0 => bad["format_version"] = json!(55),
            1 => doc["physics"]["data"] = json!({}),
            2 => doc["expressions"][0]["entries"] = json!([]),
            3 => {
                doc["function_graph"]["functions"][root]["calls"][0]["function_id"] =
                    json!("missing")
            }
            4 => {
                doc["function_graph"]["functions"][root]["outputs"][0]["output_id"] =
                    json!("missing")
            }
            5 => {
                doc["function_graph"]["functions"][group]["nodes"][1]["id"] =
                    defs[group]["nodes"][0]["id"].clone()
            }
            _ => doc["pose"]["binding"] = d["physics"]["binding"].clone(),
        }
        assert!(
            load_native(&replace_project_json(&bytes, &bad)).is_err(),
            "{change}"
        );
    }
}
