use super::*;

pub(super) fn check_copy(old: &zipzi_project::LoadedProject) {
    check_roundtrip(old, upgrade(&old.document, &old.resources));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upgrade.zipzi");
    ProjectIo::new(dir.path(), ResourceStore::default())
        .for_upgrade_copy()
        .save(&old.document, &old.resources, &path, None, || true)
        .unwrap();
    check_roundtrip(old, std::fs::read(path).unwrap());
}

fn check_roundtrip(old: &zipzi_project::LoadedProject, mut bytes: Vec<u8>) {
    let expected = old.document.function_snapshot().unwrap();
    for _ in 0..2 {
        let wire = project_json(&bytes);
        assert_eq!(wire["format_version"], CURRENT_DOCUMENT_VERSION);
        let copy = load_native_with_resources(&bytes).unwrap();
        assert_eq!(copy.document_version, CURRENT_DOCUMENT_VERSION);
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
fn all_function_fixtures_share_one_format_and_preserve_stage_bindings() {
    for source in [
        samples::SINGLE,
        samples::SHARED,
        samples::CAT,
        samples::FACE,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/controls/joy-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/playback/joy-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/playback/hair-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/playback/slider-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/playback/strands-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/scalar/grid-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/properties/look-at-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/properties/happy-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/properties/turn-v53.zipzi"),
        include_bytes!("../../../../fixtures/function/properties/soften-v53.zipzi"),
    ] {
        let loaded = load_native_with_resources(source).unwrap();
        assert_eq!(loaded.document_version, CURRENT_DOCUMENT_VERSION);
        check_copy(&loaded);
    }
}

#[test]
fn stage_storage_has_one_owner_and_rejects_tampering() {
    let old = load_native_with_resources(include_bytes!(
        "../../../../fixtures/function/playback/hair-v53.zipzi"
    ))
    .unwrap();
    let mut doc = old.document.clone();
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
            0 => doc["model3_settings"] = d["model3_settings"]["registration"].clone(),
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

#[test]
fn shared_rig_roundtrip_and_legacy_edits_keep_local_ports() {
    use std::sync::Arc;
    let old = load_native_with_resources(include_bytes!(
        "../../../../fixtures/function/playback/hair-v53.zipzi"
    ))
    .unwrap();
    let base = zipzi_project::import_physics3(
        &old.document,
        &old.document.physics().as_ref().unwrap().id,
        include_str!("../../../../fixtures/animation_cpu/multi.physics3.json"),
    )
    .unwrap()
    .candidate;
    let bytes = upgrade(&base, &old.resources);
    let mut wire = project_json(&bytes);
    let d = &mut wire["document"];
    let root = d["physics"]["binding"]["instance_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let groups = &base.physics().as_ref().unwrap().data.settings;
    let (left, right) = (&groups[0], &groups[1]);
    let defs = &mut d["function_graph"]["functions"];
    let id = defs[&root]["calls"][1]["function_id"]
        .as_str()
        .unwrap()
        .to_string();
    defs.as_object_mut().unwrap().remove(&id);
    defs[&root]["calls"][1]["function_id"] = defs[&root]["calls"][0]["function_id"].clone();
    defs[&root]["calls"][1]["arguments"] = json!({&left.inputs[0].id: right.inputs[0].id});
    defs[&root]["outputs"][1]["output_id"] = json!(left.vertices[1].id);
    d["physics"]["registrations"][&right.id]["node_ids"] =
        json!(right.vertices.iter().map(|v| &v.id).collect::<Vec<_>>());
    let mut bad = wire.clone();
    bad["document"]["physics"]["registrations"][&right.id]["node_ids"] = json!([]);
    assert!(load_native(&replace_project_json(&bytes, &bad)).is_err());
    let loaded = load_native_with_resources(&replace_project_json(&bytes, &wire)).unwrap();
    let doc = loaded.document;
    assert_eq!(doc.physics_links().get(&right.id), Some(&left.id));
    assert_eq!(
        doc.check_flat_export(None).unwrap_err().code,
        "FUNCTION_EXPORT_UNSUPPORTED"
    );
    assert_eq!(
        zipzi_project::export_available_physics3(&doc)
            .unwrap_err()
            .code,
        "FUNCTION_EXPORT_UNSUPPORTED"
    );
    assert!(zipzi_project::export_physics3(&doc)
        .unwrap_err()
        .message
        .contains(&right.id));
    let mut asset = doc.physics().as_deref().unwrap().clone();
    let g = Arc::make_mut(&mut asset.data.settings[1]);
    assert_eq!(g.inputs[0].source, right.inputs[0].source);
    assert_eq!(g.inputs[0].kind, left.inputs[0].kind);
    assert_eq!(g.vertices[1].id, right.vertices[1].id);
    assert_eq!(g.outputs, right.outputs);
    g.vertices[1].mobility = 0.39;
    g.enabled = false;
    let edited = prepare(&doc, |b| b.replace_physics(Some(asset)));
    let updated = &edited.physics().as_ref().unwrap().data.settings;
    assert_eq!(updated[0].vertices[1].mobility, 0.39);
    assert!(updated[0].enabled && !updated[1].enabled);
    let reopened = load_native_with_resources(&upgrade(&edited, &loaded.resources)).unwrap();
    check_copy(&reopened);
    assert_eq!(reopened.document.physics(), edited.physics());
    let mut invalid = edited.physics().as_deref().unwrap().clone();
    Arc::make_mut(&mut invalid.data.settings[1]).vertices.pop();
    assert_eq!(
        edited
            .builder()
            .set_physics(Some(Arc::new(invalid)))
            .unwrap_err()
            .code,
        "SHARED_PHYSICS_LAYOUT"
    );
}

#[test]
fn copy_preserves_stage_bindings_and_blocks_lossy_publication() {
    use zipzi_project::{TransferFormat, TransferSnapshot};
    let source = include_bytes!("../../../../fixtures/function/playback/strands-v53.zipzi");
    let loaded = load_native_with_resources(source).unwrap();
    check_copy(&loaded);
    let dir = tempfile::tempdir().unwrap();
    let io = ProjectIo::new(dir.path(), ResourceStore::default()).for_upgrade_copy();
    let dest = dir.path().join("copy.zipzi");
    io.save(&loaded.document, &loaded.resources, &dest, None, || true)
        .unwrap();
    let first = std::fs::read(&dest).unwrap();
    assert!(io
        .save(&loaded.document, &loaded.resources, &dest, None, || true)
        .is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), first);
    let copy = io.load(&dest, || true).unwrap();
    let links = copy.document.physics_links();
    let right = links.keys().next().unwrap();
    let transfer =
        TransferSnapshot::new(copy.document.clone(), copy.resources.clone(), vec![]).unwrap();
    for format in [
        TransferFormat::Runtime,
        TransferFormat::Cubism,
        TransferFormat::Spine,
    ] {
        for allow in [false, true] {
            let error = transfer.check_export(format, allow).unwrap_err();
            assert_eq!(error.code, "FUNCTION_EXPORT_UNSUPPORTED");
            assert!(error.message.contains(right));
        }
    }
}

#[test]
fn standalone_encoders_cannot_flatten_stages_even_when_loss_is_allowed() {
    use zipzi_cmo3::{Can3Options, Cmo3Error, DiagnosticSeverity, LossPolicy};
    let doc = load_native(include_bytes!(
        "../../../../fixtures/function/playback/strands-v53.zipzi"
    ))
    .unwrap();
    let blocked = |report: &zipzi_cmo3::Cmo3Report, id: &str| {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "FUNCTION_EXPORT_UNSUPPORTED"
                    && d.severity == DiagnosticSeverity::Blocker
                    && d.object_id == id),
            "{report:?}"
        );
    };
    let expression = &doc.expression_order()[0];
    let physics = &doc.physics().as_ref().unwrap().id;
    blocked(&zipzi_cmo3::inspect_export(&doc).unwrap(), physics);
    blocked(&zipzi_cmo3::inspect_can3(&doc).unwrap(), expression);
    let err = zipzi_cmo3::encode_can3(
        &doc,
        &Can3Options {
            loss_policy: LossPolicy::Allow,
            ..Default::default()
        },
    )
    .unwrap_err();
    let Cmo3Error::Unsupported(report) = err else {
        panic!("{err}")
    };
    blocked(&report, expression);
    let Err(issues) = zipzi_spine::export::plan(&doc) else {
        panic!("lossy Spine export")
    };
    for id in [expression, physics] {
        assert!(
            issues
                .iter()
                .any(|i| i.code == "FUNCTION_EXPORT_UNSUPPORTED" && i.object_id == *id),
            "{issues:?}"
        );
    }
}

#[test]
fn ordinary_drafts_cannot_publish_stage_definitions_or_shadow_registered_sources() {
    use zipzi_core::function::*;
    let doc = load_native(include_bytes!(
        "../../../../fixtures/function/playback/strands-v53.zipzi"
    ))
    .unwrap();
    let root = &doc.physics_binding().unwrap().instance_id;
    let mut b = doc.builder();
    b.edit_function(FunctionEdit::Create {
        id: root.clone(),
        name: "Shadow".into(),
        domain: doc.parameter(&doc.parameter_order()[0]).unwrap().into(),
        unit: Unit::Control,
    })
    .unwrap();
    let Err(error) = b.freeze() else {
        panic!("duplicate stage name accepted")
    };
    assert_eq!(error.code, "CONFLICTING_FUNCTION");
    let mut b = doc.builder();
    let error = b
        .edit_functions(|g, _| {
            g.functions.insert(
                "orphan".into(),
                FunctionDef::AutoEyeBlink(AutoEyeBlinkDef::STANDARD),
            );
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.code, "INVALID_PROJECT");
    assert!(b.freeze().is_err());
    doc.function_snapshot().unwrap();
}

#[test]
fn ordered_steps_reject_forged_drivers_ports_and_weights_before_open() {
    let bytes = include_bytes!("../../../../fixtures/function/properties/look-at-v53.zipzi");
    let wire = project_json(bytes);
    let root = "rig/61000000-0000-4000-8000-000000000011";
    for change in 0..7 {
        let mut bad = wire.clone();
        let g = &mut bad["document"]["function_graph"];
        let step = &mut g["instances"][root];
        match change {
            0 => step["drivers"]["angle"]["bone"] = json!("unknown"),
            1 => step["applications"][1]["bone_weight"]["value"] = json!(1.1),
            2 => step["applications"][1]["id"] = step["applications"][0]["id"].clone(),
            3 => step["applications"][1]["target"] = step["applications"][0]["target"].clone(),
            4 => g["functions"][root]["calls"][0]["id"] = json!("forged"),
            5 => step["applications"][1]["target"]["contribution"] = json!("factor"),
            _ => g["functions"][root]["calls"][0]["arguments"]["amount"]["unit"] = json!("seconds"),
        }
        assert!(
            load_native(&replace_project_json(bytes, &bad)).is_err(),
            "{change}"
        );
    }
}

#[test]
fn locked_expression_calls_roundtrip_and_still_reject_edits() {
    use zipzi_core::function::FunctionEdit;
    let mut loaded = load_native_with_resources(include_bytes!(
        "../../../../fixtures/function/properties/happy-v53.zipzi"
    ))
    .unwrap();
    let original = loaded.document.clone();
    let expression = &original.expression_order()[0];
    let link = original.expression_calls(expression).next().unwrap();
    let entry = link.outputs.keys().next().unwrap();
    for locked in [expression, entry] {
        let mut editor = original.editor_state().clone();
        editor.objects.entry(locked.clone()).or_default().locked = true;
        loaded.document = prepare(&original, |b| b.set_editor_state(editor));
        check_copy(&loaded);
        let copy = load_native(&upgrade(&loaded.document, &loaded.resources)).unwrap();
        assert_eq!(copy.expression_calls(expression).next(), Some(link));
        assert_eq!(
            copy.builder()
                .edit_function(FunctionEdit::DisconnectExpression {
                    entry: entry.clone(),
                })
                .unwrap_err()
                .code,
            "OBJECT_LOCKED"
        );
    }
}

#[test]
fn duplicating_after_disconnect_copies_the_remaining_expression_outputs() {
    use zipzi_core::{document::ExpressionEdit, function::FunctionEdit};
    let loaded = load_native_with_resources(include_bytes!(
        "../../../../fixtures/function/properties/happy-v53.zipzi"
    ))
    .unwrap();
    let id = |i| format!("60000000-0000-4000-8000-{i:012}");
    let mut b = loaded.document.builder();
    b.edit_function(FunctionEdit::DisconnectExpression { entry: id(11) })
        .unwrap();
    b.edit_expression(ExpressionEdit::Duplicate {
        source: id(10),
        id: id(30),
        name: "Copy".into(),
        entry_ids: vec![id(31), id(32)],
    })
    .unwrap();
    let doc = b.freeze().unwrap().state;
    for (owner, entry) in [(10, 12), (30, 32)] {
        let link = doc.expression_calls(&id(owner)).next().unwrap();
        assert_eq!(link.outputs.keys().collect::<Vec<_>>(), [&id(entry)]);
    }
}
