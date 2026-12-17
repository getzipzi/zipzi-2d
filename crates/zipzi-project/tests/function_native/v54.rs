use super::*;
use std::{collections::BTreeMap, sync::Arc};
use zipzi_animation::{MotionEditingPreview, MotionPreview};
use zipzi_core::{
    document::{MotionCurve, MotionKey, MotionSegment},
    function::*,
    state::function_data::FunctionTemplate,
};

const HAPPY: &str = "30000000-0000-4000-8000-000000000099";

fn add_calls(base: &DocumentState) -> DocumentState {
    let source = base.motion_source(HAPPY).unwrap();
    let target = source
        .curves
        .iter()
        .next()
        .unwrap()
        .application
        .target
        .clone();
    let time = source.time.clone();
    let key = |id: &str, t: f32, v: f32| MotionKey {
        id: id.into(),
        time: t,
        value: v,
    };
    let curve = |unit: Unit, start, end| {
        FunctionDef::Curve(Curve {
            signature: Some(CurveSignature {
                domain: time.domain,
                output: unit,
            }),
            input_id: "x".into(),
            output_id: "y".into(),
            initial: start,
            segments: Arc::new(vec![MotionSegment::new(end, MotionCurve::Linear {})]),
        })
    };
    let call = |id: &str, body: &str, input: &str, argument: Argument| Call {
        id: id.into(),
        function_id: body.into(),
        weights: None,
        arguments: BTreeMap::from([(input.into(), argument)]),
    };
    let app = Application {
        control: None,
        id: "apply".into(),
        output_id: "result".into(),
        target: target.clone(),
    };
    prepare(base, |b| {
        b.edit_functions(|graph, catalog| {
            graph.functions.insert(
                "pace".into(),
                curve(Unit::Seconds, key("a", 0., 0.), key("b", 2., 1.)),
            );
            graph.functions.insert(
                "open".into(),
                curve(Unit::Control, key("o", 0., 1.), key("c", 1., 0.)),
            );
            graph.functions.insert(
                "unbound".into(),
                curve(Unit::Control, key("o", 0., 1.), key("c", 1., 0.)),
            );
            graph.functions.insert(
                "blink".into(),
                FunctionDef::Composite(Composite {
                    inputs: vec![time.clone()],
                    calls: vec![call("eye", "open", "x", time.id.clone().into())],
                    outputs: vec![Export {
                        id: "open".into(),
                        call_id: "eye".into(),
                        output_id: "y".into(),
                    }],
                }),
            );
            catalog.insert(
                "blink".into(),
                FunctionTemplate {
                    output_names: Default::default(),
                    name: "Blink".into(),
                    applications: vec![Application {
                        control: None,
                        id: "eye".into(),
                        output_id: "open".into(),
                        target,
                    }],
                },
            );
            let instance = graph.instances.get_mut(HAPPY).unwrap();
            let FunctionDef::Composite(root) =
                graph.functions.get_mut(&instance.function_id).unwrap()
            else {
                unreachable!()
            };
            root.calls.push(call(
                "blink",
                "blink",
                &time.id,
                Argument::Output {
                    call_id: "speed".into(),
                    output_id: "y".into(),
                },
            ));
            root.calls
                .push(call("speed", "pace", "x", time.id.clone().into()));
            root.outputs.push(Export {
                id: "result".into(),
                call_id: "blink".into(),
                output_id: "open".into(),
            });
            instance.applications.push(app);
            Ok(())
        })
    })
}

#[test]
fn upgrade_roundtrip_preserves_middle_calls_source_edits_and_ordinary_tools() {
    let base = load_native_with_resources(v53::CAT).unwrap();
    assert_eq!(base.document_version, 53);
    assert!(base.document.callable_functions_enabled());
    let fresh = base.document;
    let mut doc = add_calls(&fresh);
    let mut resources = base.resources;
    let eye = doc.parameter_order()[0].clone();
    for value in [0.5, 0.125] {
        let data = doc.function_data().unwrap();
        assert_eq!(data.catalog["blink"].name, "Blink");
        assert_eq!(doc.motion(HAPPY), fresh.motion(HAPPY));
        assert_eq!(doc.mesh_order(), fresh.mesh_order());
        let bytes = native_bytes_with_resources(&doc, &resources);
        assert_eq!(
            project_json(&bytes)["format_version"],
            CURRENT_DOCUMENT_VERSION
        );
        let next = load_native_with_resources(&bytes).unwrap();
        resources = next.resources;
        doc = next.document;
        assert_eq!(doc.function_data().unwrap(), data);
        let outputs = doc.sample_motion_calls(HAPPY, 1.).unwrap();
        assert_eq!(outputs[0].1.scalar(), Some(value));
        assert_eq!(outputs[0].1.path, ["blink", "eye"]);
        let mut preview = MotionEditingPreview::new(&doc);
        assert_eq!(
            preview.sample(Some(HAPPY), 1.).unwrap().parameters[&eye],
            value
        );
        let mut runtime = MotionPreview::new(&doc);
        runtime.schedule_motion(HAPPY, 0.).unwrap();
        runtime.set_motion_fades_enabled(false);
        let frame = runtime.seek(1.).unwrap();
        assert_eq!(frame.active_motions, [HAPPY]);
        assert!((frame.parameters[&eye] - value).abs() < 0.01);
        assert!(frame.fired_events.is_empty());
        doc = prepare(&doc, |b| {
            b.edit_functions(|graph, _| {
                let FunctionDef::Curve(c) = graph.functions.get_mut("open").unwrap() else {
                    unreachable!()
                };
                c.initial.value = 0.25;
                Ok(())
            })
        });
    }
    let mut bad = doc.builder();
    let error = bad
        .edit_functions(|g, _| {
            g.functions.remove("pace");
            Ok(())
        })
        .and_then(|()| bad.freeze().map(|_| ()))
        .unwrap_err();
    assert_eq!(error.code, "MISSING_FUNCTION");
    assert_eq!(
        doc.sample_motion_calls(HAPPY, 1.).unwrap()[0].1.scalar(),
        Some(0.125)
    );
}

#[test]
fn default_writer_upgrades_v53_without_changing_the_graph() {
    for bytes in [v53::SINGLE, v53::SHARED, v53::CAT, v53::FACE] {
        let base = load_native_with_resources(bytes).unwrap();
        let mut doc = base.document.clone();
        let mut resources = base.resources.clone();
        for _ in 0..2 {
            let encoded = native_bytes_with_resources(&doc, &resources);
            let next = load_native_with_resources(&encoded).unwrap();
            assert_eq!(next.document_version, CURRENT_DOCUMENT_VERSION);
            resources = next.resources;
            doc = next.document;
            assert!(doc.callable_functions_enabled());
            assert_eq!(
                doc.function_data().unwrap(),
                base.document.function_data().unwrap()
            );
        }
        assert_eq!(
            project_json(&native_bytes_with_resources(
                &base.document,
                &base.resources
            ))["format_version"],
            CURRENT_DOCUMENT_VERSION
        );
    }
}

#[test]
fn version_relabeling_and_corrupt_wires_do_not_reach_a_document() {
    let bytes = include_bytes!("../../../../fixtures/function_v2/blink-v54.zipzi");
    let mut wire = project_json(bytes);
    let before = wire.clone();
    wire["format_version"] = json!(53);
    wire["document"]
        .as_object_mut()
        .unwrap()
        .remove("function_catalog");
    assert_eq!(
        load_native(&replace_project_json(bytes, &wire))
            .unwrap_err()
            .code,
        "INVALID_PROJECT"
    );
    let mut wire = before.clone();
    wire["document"]["function_graph"]["functions"]
        .as_object_mut()
        .unwrap()
        .remove(&format!("pace/{HAPPY}"));
    assert!(load_native(&replace_project_json(bytes, &wire)).is_err());
    let mut wire = before;
    wire["document"]
        .as_object_mut()
        .unwrap()
        .remove("function_catalog");
    assert!(load_native(&replace_project_json(bytes, &wire)).is_err());
}
