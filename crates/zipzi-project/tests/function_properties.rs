//! An independent reference for the two outputs of SmileResponse. The Joy
//! fixture already has the equivalent eye mix and a downstream particle rig.
mod support;

use support::{load_native, prepare};
use zipzi_animation::MotionPreview;
use zipzi_core::{document::ExpressionBlend, function::*, state::DocumentState};
use zipzi_project::codec::CURRENT_DOCUMENT_VERSION;

const JOY: &[u8] = include_bytes!("../../../fixtures/function/playback/joy-v53.zipzi");

fn reference(doc: &DocumentState, strength: f32) -> DocumentState {
    prepare(doc, |b| {
        b.edit_function(FunctionEdit::ApplyControl {
            id: "apply-NarrowEyes".into(),
            call: "use-NarrowEyes".into(),
            output: "gain".into(),
            parameter: doc.parameter_by_runtime_id("EyeOpen").unwrap().id.clone(),
            blend: ExpressionBlend::Multiply,
            weight: FunctionValue::Constant {
                unit: Unit::Weight,
                value: strength,
            },
        })
    })
}

#[test]
fn original_joy_eye_mix_reaches_physics_once() {
    let doc = load_native(JOY).unwrap();
    let id = |name: &str| doc.parameter_by_runtime_id(name).unwrap().id.as_str();
    let direct = prepare(&doc, |b| {
        b.edit_function(FunctionEdit::RemoveControl {
            id: "apply-NarrowEyes".into(),
        })
    });
    for (joy, eye, k, expected) in [
        (1., 0.5, 0., 0.5),
        (1., 0.5, 0.5, 0.4),
        (1., 0.5, 1., 0.3),
        (1., 0., 1., 0.),
        (0.5, 0.5, 0.5, 0.45),
    ] {
        let linked = reference(&doc, k);
        let mut a = MotionPreview::new(&linked);
        let mut b = MotionPreview::new(&direct);
        for (preview, value) in [(&mut a, eye), (&mut b, expected)] {
            preview.set_base_parameter(id("EyeOpen"), value).unwrap();
            preview.set_base_parameter(id("Joy"), joy).unwrap();
        }
        for t in [0., 0.5, 1., 0.25, 1.] {
            let frame = a.seek(t).unwrap();
            assert_eq!(frame.parameters[id("EyeOpen")], expected);
            assert_eq!(frame.parameters, b.seek(t).unwrap().parameters);
            if t > 0. {
                assert_eq!(a.physics_snapshot().len(), 1, "at {t}s");
            }
            assert_eq!(a.physics_snapshot(), b.physics_snapshot());
        }
    }
}

use serde_json::json;
use support::{
    load_native_with_resources, native_bytes_with_resources, project_json, replace_project_json,
};

#[test]
fn legacy_files_accept_new_edits_in_memory_but_not_new_fields_on_disk() {
    let seed = include_bytes!("../../../fixtures/function/legacy/blink-v48.zipzi");
    let source = load_native_with_resources(seed).unwrap();
    assert_eq!(source.document_version, 48);
    let mut prefs = source.document.editor_state().clone();
    prefs.breath_preset = Some(BreathDef::STANDARD);
    prefs.blink_timing = Some(AutoEyeBlinkDef::STANDARD);
    let edited = prepare(&source.document, |b| b.set_editor_state(prefs.clone()));
    let bytes = native_bytes_with_resources(&edited, &source.resources);
    let reopened = load_native_with_resources(&bytes).unwrap();
    assert_eq!(reopened.document_version, CURRENT_DOCUMENT_VERSION);
    assert_eq!(reopened.document.editor_state(), &prefs);
    for field in ["breath_preset", "blink_timing"] {
        let mut wire = project_json(seed);
        wire["document"]["editor_state"][field] = json!(prefs)[field].clone();
        assert_eq!(
            load_native(&replace_project_json(seed, &wire))
                .unwrap_err()
                .code,
            "PROJECT_VERSION_REQUIRED"
        );
    }
}

#[test]
fn scalar_operations_and_labels_roundtrip_and_reject_malformed_records() {
    let source = load_native_with_resources(JOY).unwrap();
    let add = |b: &mut zipzi_core::state::DocumentBuilder| {
        b.edit_functions(|graph, catalog| {
            catalog
                .get_mut("NarrowEyes")
                .unwrap()
                .output_names
                .insert("gain".into(), "眼睛比例".into());
            graph.functions.insert(
                "lerp".into(),
                FunctionDef::ScalarOp(ScalarOp::Lerp { unit: Unit::Ratio }),
            );
            Ok(())
        })
    };
    let edited = prepare(&source.document, add);
    let saved = native_bytes_with_resources(&edited, &source.resources);
    assert_eq!(
        project_json(&saved)["format_version"],
        CURRENT_DOCUMENT_VERSION
    );
    assert_eq!(
        load_native(&saved).unwrap().function_data().unwrap(),
        edited.function_data().unwrap()
    );
    let mut loaded = load_native_with_resources(&saved).unwrap();
    let expected = json!({"kind":"scalar_op","op":"lerp","unit":"ratio"});
    for _ in 0..2 {
        let bytes = native_bytes_with_resources(&loaded.document, &loaded.resources);
        let wire = project_json(&bytes);
        assert_eq!(wire["format_version"], CURRENT_DOCUMENT_VERSION);
        assert_eq!(
            wire["document"]["function_graph"]["functions"]["lerp"],
            expected
        );
        loaded = load_native_with_resources(&bytes).unwrap();
        assert_eq!(
            loaded.document.function_catalog()["NarrowEyes"].output_names["gain"],
            "眼睛比例"
        );
        let mut dangling = wire.clone();
        dangling["document"]["function_catalog"]["NarrowEyes"]["output_names"]["ghost"] =
            json!("unknown");
        assert!(load_native(&replace_project_json(&bytes, &dangling)).is_err());
        let mut bad = wire.clone();
        bad["document"]["function_graph"]["functions"]["lerp"]["extra"] = json!(3);
        assert!(load_native(&replace_project_json(&bytes, &bad)).is_err());
    }
}

#[test]
fn intermediate_headers_cannot_open_a_function_graph() {
    let mut wire = project_json(JOY);
    for version in 54..=61 {
        wire["format_version"] = json!(version);
        assert_eq!(
            load_native(&replace_project_json(JOY, &wire))
                .unwrap_err()
                .code,
            "UNSUPPORTED_VERSION"
        );
    }
}

#[test]
fn flat_exports_report_both_lerp_paths_before_writing() {
    use zipzi_project::{TransferFormat, TransferSnapshot};
    let loaded = load_native_with_resources(include_bytes!(
        "../../../fixtures/function/scalar/smile-v53.zipzi"
    ))
    .unwrap();
    let doc = &loaded.document;
    let both = |message: &str| {
        for (port, name, blend) in [
            ("eyeRatio", "EyeOpen", "Multiply"),
            ("cheek", "Cheek", "Overwrite"),
        ] {
            let target = &doc.parameter_by_runtime_id(name).unwrap().id;
            assert!(
                message
                    .lines()
                    .any(|l| l.contains(&format!("use-SmileResponse / {port}"))
                        && l.contains(target)
                        && l.contains("Lerp")
                        && l.contains(blend)),
                "{message}"
            );
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("output");
    for format in [
        TransferFormat::Runtime,
        TransferFormat::Cubism,
        TransferFormat::Spine,
    ] {
        let transfer =
            TransferSnapshot::new(doc.clone(), loaded.resources.clone(), vec![]).unwrap();
        for allow in [true, false] {
            let err = transfer.check_export(format, allow).unwrap_err();
            assert_eq!(err.code, "FUNCTION_EXPORT_UNSUPPORTED");
            both(&err.message);
        }
        let err = transfer.publish(format, &destination).err().unwrap();
        assert_eq!(err.code, "FUNCTION_EXPORT_UNSUPPORTED");
        both(&err.message);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
    let report = zipzi_cmo3::inspect_export(doc).unwrap();
    both(
        &report
            .diagnostics
            .iter()
            .find(|d| {
                d.code == "FUNCTION_EXPORT_UNSUPPORTED"
                    && d.severity == zipzi_cmo3::DiagnosticSeverity::Blocker
            })
            .unwrap()
            .message,
    );
    let issues = zipzi_spine::export::plan(doc).err().unwrap();
    both(
        &issues
            .iter()
            .find(|d| d.object_id == doc.id() && d.code == "FUNCTION_EXPORT_UNSUPPORTED")
            .unwrap()
            .message,
    );
}

#[test]
fn scalar_grid_keeps_samples_and_rejects_damaged_tables_even_when_unused() {
    let bytes = include_bytes!("../../../fixtures/function/scalar/grid-v53.zipzi");
    let loaded = load_native_with_resources(bytes).unwrap();
    assert_eq!(loaded.document_version, CURRENT_DOCUMENT_VERSION);
    support::verify_function_archive(&loaded.document, &loaded.resources);
    let original = project_json(bytes);
    for key in ["order", "length", "value", "id"] {
        let mut damaged = original.clone();
        let table = &mut damaged["document"]["function_graph"]["functions"]["eye-weight"];
        let cells = &mut table["outputs"]["value"]["values"];
        assert_eq!(cells.as_array().unwrap().len(), 4);
        match key {
            "length" => {
                cells.as_array_mut().unwrap().pop();
            }
            "value" => cells[1] = json!(1.1),
            "order" => table["axes"][0]["samples"]
                .as_array_mut()
                .unwrap()
                .swap(0, 1),
            _ => table["axes"][0]["samples"][0]["id"] = json!("unknown"),
        }
        assert!(load_native(&replace_project_json(bytes, &damaged)).is_err());
    }
    let seed = include_bytes!("../../../fixtures/function/playback/strands-v53.zipzi");
    let mut dormant = project_json(seed);
    dormant["document"]["function_graph"]["functions"]["unused"] =
        original["document"]["function_graph"]["functions"]["eye-weight"].clone();
    let bytes = replace_project_json(seed, &dormant);
    let loaded = load_native_with_resources(&bytes).unwrap();
    support::verify_function_archive(&loaded.document, &loaded.resources);
    dormant["document"]["function_graph"]["functions"]["unused"]["outputs"]["value"]["values"][0] =
        json!(1.1);
    assert!(load_native(&replace_project_json(seed, &dormant)).is_err());
}
