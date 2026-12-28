use super::*;
use zipzi_animation::MotionPreview;
use zipzi_core::function::*;
#[path = "../examples/function_roundtrip/smile.rs"]
mod smile;
use smile::{CHEEK, RESPONSE, USE};

fn joy(io: &ProjectIo, dir: &Path) -> AuthoringSession {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/playback/joy-v53.zipzi");
    let (mut session, _) = AuthoringSession::open(io, &input, || true).unwrap();
    assert!(session.upgrade_pending());
    prepared(&session, smile::create).unwrap();
    session
        .save_as(io, &dir.join("smile.zipzi"), None, || true)
        .unwrap();
    assert!(!session.upgrade_pending());
    session
}

fn set_strength(k: f32) -> FunctionEdit {
    FunctionEdit::SetArgument {
        owner: CHARACTER_INSTANCE.into(),
        call: USE.into(),
        argument: FunctionArgument {
            port: "strength".into(),
            value: FunctionValue::Constant {
                unit: Unit::Weight,
                value: k,
            },
        },
    }
}

fn check(doc: &DocumentState, joy: f32, eye: f32, expected: f32, cheek: f32) {
    let id = |name: &str| doc.parameter_by_runtime_id(name).unwrap().id.clone();
    let mut args = Arguments::from([(id("Joy"), joy), (id("EyeOpen"), eye)]);
    let frame = doc.apply_character_controls(&mut args).unwrap().unwrap();
    assert_eq!(args[&id("EyeOpen")], expected);
    assert_eq!(args[CHEEK], cheek);
    assert_eq!(frame.contributions.len(), 3);
    let row = frame
        .contributions
        .iter()
        .find(|row| row.application == "apply-NarrowEyes")
        .unwrap();
    assert_eq!(row.before, eye);
    assert_eq!(row.weight, Some(1.));
    assert_eq!(row.source.path, [USE, "eyeRatio"]);
    assert_eq!(row.source.arguments["b"], 1. - 0.4 * joy);
    let mut preview = MotionPreview::new(doc);
    preview.set_base_parameter(&id("Joy"), joy).unwrap();
    preview.set_base_parameter(&id("EyeOpen"), eye).unwrap();
    for time in [0., 0.5, 1., 0.25, 1.] {
        let frame = preview.seek(time).unwrap();
        assert_eq!(frame.parameters[&id("EyeOpen")], expected);
        assert_eq!(frame.parameters[CHEEK], cheek);
    }
}

#[test]
fn smile_drives_both_targets_and_keeps_the_original_particle_trajectory() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let original = session.snapshot().clone();
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    check(session.snapshot().document(), 1., 0.5, 0.4, 0.4);
    session.undo(session.version()).unwrap();
    assert_eq!(session.snapshot().content_id(), original.content_id());
    session.redo(session.version()).unwrap();
    for (strength, eye, result, lift) in [
        (0., 0.5, 0.5, 0.),
        (0.5, 0.5, 0.4, 0.4),
        (1., 0.5, 0.3, 0.8),
        (1., 0., 0., 0.8),
    ] {
        let (_, change) = prepared(&session, |c| c.edit_function(set_strength(strength))).unwrap();
        session.publish(change).unwrap();
        check(session.snapshot().document(), 1., eye, result, lift);
    }
    let doc = session.snapshot().document();
    let mut first = MotionPreview::new(original.document());
    let mut next = MotionPreview::new(doc);
    for preview in [&mut first, &mut next] {
        for (name, value) in [("Joy", 1.), ("EyeOpen", 0.5)] {
            preview
                .set_base_parameter(&doc.parameter_by_runtime_id(name).unwrap().id, value)
                .unwrap();
        }
    }
    for t in [0., 0.5, 1., 0.25, 1.] {
        first.seek(t).unwrap();
        next.seek(t).unwrap();
        assert_eq!(first.physics_snapshot(), next.physics_snapshot());
    }
    let (_, change) = prepared(&session, smile::dynamic).unwrap();
    session.publish(change).unwrap();
    let expected = session.snapshot().document().function_data().unwrap();
    for _ in 0..2 {
        let path = session.save(&io, || true).unwrap().path;
        (session, _) = AuthoringSession::open(&io, &path, || true).unwrap();
        let doc = session.snapshot().document();
        assert_eq!(doc.function_data().unwrap(), expected);
        check(doc, 0.5, 0.5, 0.45, 0.2);
    }
}

#[test]
fn edit_signature_and_exports_atomically_including_dormant_callers() {
    use FunctionEdit::*;
    let dir = tempfile::tempdir().unwrap();
    let mut session = joy(&io(dir.path()), dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let mut dormant_args = vec![
        FunctionArgument {
            port: "smile".into(),
            value: FunctionValue::Constant {
                unit: Unit::Control,
                value: 0.8,
            },
        },
        FunctionArgument {
            port: "strength".into(),
            value: FunctionValue::Constant {
                unit: Unit::Weight,
                value: 1.,
            },
        },
    ];
    let (_, change) = prepared(&session, |c| {
        c.edit_function_batch(vec![
            CreateComposite {
                id: "unused".into(),
                name: "Unused".into(),
                inputs: vec![],
            },
            AddCall {
                owner: "unused".into(),
                id: "other".into(),
                function: RESPONSE.into(),
                arguments: dormant_args.clone(),
            },
            ExportOutput {
                owner: "unused".into(),
                id: "result".into(),
                call: "other".into(),
                output: "cheek".into(),
            },
        ])
    })
    .unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let Some(FunctionDef::Composite(response)) = doc.function_definition(RESPONSE) else {
        panic!()
    };
    let mut inputs = response.inputs.clone();
    inputs.reverse();
    inputs.push(Input {
        id: "extra".into(),
        name: "Extra".into(),
        domain: Domain::Weight,
    });
    let signature = EditInputs {
        owner: RESPONSE.into(),
        inputs,
    };
    let history = session.history_state();
    for invalid in [
        signature.clone(),
        RemoveOutput {
            owner: RESPONSE.into(),
            id: "eyeRatio".into(),
        },
        ReplaceOutput {
            owner: RESPONSE.into(),
            id: "eyeRatio".into(),
            call: "cheek".into(),
            output: "value".into(),
        },
        RenameOutput {
            owner: RESPONSE.into(),
            id: "eyeRatio".into(),
            name: Some(" ".into()),
        },
    ] {
        assert!(prepared(&session, |c| c.edit_function(invalid)).is_err());
        assert_eq!(session.history_state(), history);
    }
    let smile = doc.parameter_by_runtime_id("Smile").unwrap().id.clone();
    let args = vec![
        FunctionArgument {
            port: "smile".into(),
            value: FunctionValue::Input { input: smile },
        },
        FunctionArgument {
            port: "strength".into(),
            value: FunctionValue::Constant {
                unit: Unit::Weight,
                value: 0.5,
            },
        },
        FunctionArgument {
            port: "extra".into(),
            value: FunctionValue::Constant {
                unit: Unit::Weight,
                value: 0.,
            },
        },
    ];
    dormant_args.push(args[2].clone());
    let active = SetArguments {
        owner: CHARACTER_INSTANCE.into(),
        call: USE.into(),
        arguments: args,
    };
    let error = prepared(&session, |c| {
        c.edit_function_batch(vec![signature.clone(), active.clone()])
    })
    .err()
    .unwrap();
    assert_eq!(error.code, "MISSING_FUNCTION_INPUT");
    assert!(error.message.contains("unused/other"));
    let edits = vec![
        signature,
        active,
        SetArguments {
            owner: "unused".into(),
            call: "other".into(),
            arguments: dormant_args,
        },
        RenameOutput {
            owner: RESPONSE.into(),
            id: "eyeRatio".into(),
            name: Some("Eyes".into()),
        },
        AddCall {
            owner: RESPONSE.into(),
            id: "alt".into(),
            function: "lerp-eyeRatio".into(),
            arguments: vec![
                FunctionArgument {
                    port: "a".into(),
                    value: FunctionValue::Constant {
                        unit: Unit::Ratio,
                        value: 1.,
                    },
                },
                FunctionArgument {
                    port: "b".into(),
                    value: FunctionValue::Output {
                        call: "narrow".into(),
                        output: "gain".into(),
                    },
                },
                FunctionArgument {
                    port: "k".into(),
                    value: FunctionValue::Input {
                        input: "extra".into(),
                    },
                },
            ],
        },
        ExportOutput {
            owner: RESPONSE.into(),
            id: "spare".into(),
            call: "alt".into(),
            output: "value".into(),
        },
        ReplaceOutput {
            owner: RESPONSE.into(),
            id: "spare".into(),
            call: "eyeRatio".into(),
            output: "value".into(),
        },
        RemoveOutput {
            owner: RESPONSE.into(),
            id: "spare".into(),
        },
    ];
    let (_, change) = prepared(&session, |c| c.edit_function_batch(edits)).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    check(doc, 1., 0.5, 0.4, 0.4);
    assert_eq!(
        doc.function_snapshot()
            .unwrap()
            .sample("unused", &Arguments::new())
            .unwrap()["result"]
            .scalar(),
        Some(0.8)
    );
    assert_eq!(
        doc.function_catalog()[RESPONSE].output_names["eyeRatio"],
        "Eyes"
    );
    assert_eq!(
        doc.function_data()
            .unwrap()
            .function_references("lerp-eyeRatio")
            .len(),
        2
    );
}

#[test]
fn connection_pages_explain_type_and_control_cycles_without_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = joy(&io(dir.path()), dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let history = session.history_state();
    let first = doc
        .function_connections(
            &PropertyAddress::Argument {
                owner: RESPONSE.into(),
                call: "eyeRatio".into(),
                port: "b".into(),
            },
            0,
            2,
        )
        .unwrap();
    assert_eq!(first.slot.unit, Unit::Ratio);
    assert_eq!(first.next_offset, Some(2));
    assert_eq!(
        first.records[0].error.as_ref().unwrap().code,
        "INCOMPATIBLE_FUNCTION_INPUT"
    );
    assert_eq!(
        first.records[0].suggested_mapping,
        Some(ScalarOp::Remap {
            input: Unit::Control,
            unit: Unit::Ratio
        })
    );
    let rest = doc
        .function_connections(
            &PropertyAddress::Argument {
                owner: RESPONSE.into(),
                call: "eyeRatio".into(),
                port: "b".into(),
            },
            2,
            8,
        )
        .unwrap();
    assert_eq!(rest.next_offset, None);
    assert_eq!(Some(rest.records[0].value.clone()), first.slot.current);
    assert!(rest.records[0].error.is_none());
    assert_eq!(
        rest.records[1].error.as_ref().unwrap().code,
        "FUNCTION_OUTPUT_CYCLE"
    );
    let links = doc
        .function_connections(
            &PropertyAddress::Argument {
                owner: CHARACTER_INSTANCE.into(),
                call: USE.into(),
                port: "smile".into(),
            },
            0,
            32,
        )
        .unwrap();
    let eye = doc.parameter_by_runtime_id("EyeOpen").unwrap();
    let cycle = links
        .records
        .iter()
        .find(|row| matches!(&row.value,FunctionValue::Input { input } if *input==eye.id))
        .unwrap();
    assert_eq!(cycle.error.as_ref().unwrap().code, "CONTROL_CYCLE");
    assert!(doc
        .function_connections(
            &PropertyAddress::Argument {
                owner: RESPONSE.into(),
                call: "eyeRatio".into(),
                port: "b".into()
            },
            0,
            33
        )
        .is_err());
    assert!(doc
        .function_connections(
            &PropertyAddress::Argument {
                owner: RESPONSE.into(),
                call: "eyeRatio".into(),
                port: "ghost".into()
            },
            0,
            1
        )
        .is_err());
    assert_eq!(session.history_state(), history);
}

#[test]
fn property_driver_maps_a_control_to_weight_and_rejects_feedback() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let original = doc.function_data().unwrap();
    let eye = doc.parameter_by_runtime_id("EyeOpen").unwrap().id.clone();
    let joy = doc.parameter_by_runtime_id("Joy").unwrap().id.clone();
    let application = "apply-NarrowEyes";
    let page = doc
        .function_connections(
            &PropertyAddress::ApplicationWeight {
                application: application.into(),
            },
            0,
            32,
        )
        .unwrap();
    assert_eq!(page.slot.unit, Unit::Weight);
    let source = |id: &str| {
        page.records
            .iter()
            .find(|r| matches!(&r.value,FunctionValue::Input{input} if input==id))
            .unwrap()
    };
    assert_eq!(source(&eye).error.as_ref().unwrap().code, "CONTROL_CYCLE");
    assert!(source(&eye).suggested_mapping.is_none());
    assert_eq!(
        source(&joy).suggested_mapping,
        Some(ScalarOp::Remap {
            input: Unit::Control,
            unit: Unit::Weight
        })
    );
    let plan = |id: &str| FunctionEdit::MapProperty {
        address: page.slot.address.clone(),
        source: source(id).value.clone(),
        input: source(id).unit,
        from: [0., 1.],
        to: [0., 0.5],
    };
    let baseline = session.history_state();
    assert!(prepared(&session, |c| c.edit_function(plan(&eye))).is_err());
    assert_eq!(session.history_state(), baseline);
    let (_, change) = prepared(&session, |c| c.edit_function(plan(&joy))).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let value = |joy_value| {
        let mut values = Arguments::from([(joy.clone(), joy_value), (eye.clone(), 0.5)]);
        let frame = doc.apply_character_controls(&mut values).unwrap().unwrap();
        let actual = frame
            .contributions
            .iter()
            .find(|c| c.application == application)
            .unwrap();
        assert_eq!(actual.weight, Some(0.5 * joy_value));
        values[&eye]
    };
    assert!((value(1.) - 0.45).abs() < 1e-5);
    assert!((value(0.5) - 0.4875).abs() < 1e-5);
    let mapped = doc
        .function_program()
        .unwrap()
        .weight_binding(application)
        .unwrap();
    assert!(mapped.before_mapping.is_none());
    let (_, change) = prepared(&session, |c| {
        c.edit_function(FunctionEdit::SetProperty {
            address: page.slot.address,
            source: None,
        })
    })
    .unwrap();
    session.publish(change).unwrap();
    check(session.snapshot().document(), 1., 0.5, 0.4, 0.4);
    session.undo(session.version()).unwrap();
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        original
    );
}

#[test]
fn scalar_grid_insertion_preserves_addresses_across_both_strides_and_undo() {
    use smile::grid_id;
    use zipzi_core::BindingSample;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/scalar/smile-v53.zipzi");
    let (mut session, _) = AuthoringSession::open(&io, &input, || true).unwrap();
    let (_, change) = prepared(&session, smile::grid).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let original = doc.function_data().unwrap();
    let check = |doc: &DocumentState| {
        let joy = doc.parameter_by_runtime_id("Joy").unwrap().id.clone();
        for (x, y, expected) in [
            (-30., -30., 0.),
            (30., -30., 0.2),
            (-30., 30., 0.6),
            (30., 30., 0.8),
            (0., 0., 0.4),
            (15., -15., 0.3),
        ] {
            let mut values =
                Arguments::from([(joy.clone(), 1.), (grid_id(10), x), (grid_id(20), y)]);
            let frame = doc.apply_character_controls(&mut values).unwrap().unwrap();
            let row = frame
                .contributions
                .iter()
                .find(|r| r.application == "apply-NarrowEyes")
                .unwrap();
            assert!((row.weight.unwrap() - expected).abs() < 1e-6);
            assert!((row.after - (1. - 0.2 * expected)).abs() < 1e-6);
            assert_eq!(values[CHEEK], 0.4);
        }
    };
    check(doc);
    let insert = |n: u32, value| FunctionEdit::InsertScalarSample {
        function: "eye-weight".into(),
        axis: grid_id(n + 1),
        sample: BindingSample {
            id: grid_id(n + 4),
            value,
        },
    };
    let stale = FunctionEdit::SetScalarCell {
        output: "value".into(),
        function: "eye-weight".into(),
        samples: [(grid_id(11), grid_id(14)), (grid_id(21), grid_id(24))].into(),
        value: 1.,
    };
    assert!(prepared(&session, |c| c.edit_function(stale.clone())).is_err());
    for x in [-31., -30., 30., 31.] {
        assert!(prepared(&session, |c| c.edit_function(insert(10, x))).is_err());
    }
    let (_, plan) = prepared(&session, |c| {
        c.edit_function_batch(vec![insert(20, 0.), insert(10, 0.)])
    })
    .unwrap();
    session.publish(plan).unwrap();
    let expanded = session.snapshot().document();
    check(expanded);
    let graph = expanded.function_data().unwrap();
    let Some(FunctionDef::Table(table)) = graph.function_graph.functions.get("eye-weight") else {
        panic!()
    };
    let values = table.scalar("value").unwrap().1;
    assert_eq!(values.len(), 9);
    let FunctionDef::Table(old) = &original.function_graph.functions["eye-weight"] else {
        panic!()
    };
    let layout = zipzi_core::function::GridLayout::new(&table.axes);
    for (i, value) in old.scalar("value").unwrap().1.iter().enumerate() {
        let key = zipzi_core::function::GridLayout::new(&old.axes)
            .address(i)
            .unwrap();
        assert_eq!(
            values[layout.resolve_address(&key, values.len()).unwrap()],
            *value
        );
    }
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        original
    );
    session.redo(session.version()).unwrap();
    let (_, plan) = prepared(&session, |c| c.edit_function(stale)).unwrap();
    session.publish(plan).unwrap();
    let path = dir.path().join("grid.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let reopened = io.load(&path, || true).unwrap();
    assert_eq!(
        reopened.document_version,
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    let Some(FunctionDef::Table(table)) = reopened.document.function_definition("eye-weight")
    else {
        panic!()
    };
    assert_eq!(table.scalar("value").unwrap().1[4], 1.);
    assert_eq!(
        reopened.document.function_data().unwrap(),
        session.snapshot().document().function_data().unwrap()
    );
    session.undo(session.version()).unwrap();
    check(session.snapshot().document());
}

#[test]
fn extract_pure_keeps_public_ports_and_independent_occurrence_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let before = session.snapshot().document().clone();
    let extract = |calls: Vec<&str>| FunctionEdit::ExtractPure {
        owner: RESPONSE.into(),
        definition: "shared-smile".into(),
        name: "Shared smile".into(),
        call: "nested-smile".into(),
        scope: ExtractionScope::Upstream,
        calls: calls.into_iter().map(str::to_owned).collect(),
    };
    for calls in [vec![], vec!["missing"]] {
        assert!(prepared(&session, |c| c.edit_function(extract(calls))).is_err());
    }
    let (_, change) = prepared(&session, |c| {
        c.edit_function(extract(vec!["eyeRatio", "cheek"]))
    })
    .unwrap();
    session.publish(change).unwrap();
    let graph = session.snapshot().document();
    let FunctionDef::Composite(outer) = graph.function_definition(RESPONSE).unwrap() else {
        panic!()
    };
    let FunctionDef::Composite(inner) = graph.function_definition("shared-smile").unwrap() else {
        panic!()
    };
    assert_eq!(outer.calls.len(), 1);
    assert_eq!(inner.calls.len(), 3);
    assert_eq!(
        inner
            .inputs
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["smile", "strength"]
    );
    assert!(inner.inputs.iter().all(|p| !p.domain.is_axis()));
    assert_eq!(
        graph.function_catalog()[RESPONSE],
        before.function_catalog()[RESPONSE]
    );
    assert_eq!(
        graph.function_catalog()["shared-smile"].output_names,
        graph.function_catalog()[RESPONSE].output_names
    );
    for x in [0., 0.25, 1.] {
        let args = [("smile".into(), x), ("strength".into(), 0.5)].into();
        let sample = |doc: &DocumentState| {
            doc.function_program()
                .unwrap()
                .sample(RESPONSE, &args)
                .unwrap()
        };
        for (id, v) in sample(&before) {
            let row = sample(graph);
            assert_eq!(v.scalar(), row[&id].scalar());
            assert_eq!(row[&id].path[0], "nested-smile");
        }
    }
    let arguments = vec![
        FunctionArgument {
            port: "smile".into(),
            value: FunctionValue::Input {
                input: "smile".into(),
            },
        },
        FunctionArgument {
            port: "strength".into(),
            value: FunctionValue::Constant {
                unit: Unit::Weight,
                value: 1.,
            },
        },
    ];
    session
        .edit("reuse", |c| {
            c.edit_function_batch(vec![
                FunctionEdit::AddCall {
                    owner: RESPONSE.into(),
                    id: "second".into(),
                    function: "shared-smile".into(),
                    arguments,
                },
                FunctionEdit::ReplaceOutput {
                    owner: RESPONSE.into(),
                    id: "cheek".into(),
                    call: "second".into(),
                    output: "cheek".into(),
                },
            ])
        })
        .unwrap();
    let sample = |doc: &DocumentState| {
        let p = doc.function_program().unwrap();
        let result = p
            .sample(
                RESPONSE,
                &[("smile".into(), 0.8), ("strength".into(), 0.5)].into(),
            )
            .unwrap();
        assert_eq!(result["eyeRatio"].path, ["nested-smile", "eyeRatio"]);
        assert_eq!(result["cheek"].path, ["second", "cheek"]);
        assert_eq!(result["eyeRatio"].scalar(), Some(0.8));
        result["cheek"].scalar()
    };
    assert_eq!(sample(session.snapshot().document()), Some(0.8));
    session
        .edit("edit second only", |c| {
            c.edit_function(FunctionEdit::SetArgument {
                owner: RESPONSE.into(),
                call: "second".into(),
                argument: FunctionArgument {
                    port: "strength".into(),
                    value: FunctionValue::Constant {
                        unit: Unit::Weight,
                        value: 0.25,
                    },
                },
            })
        })
        .unwrap();
    assert_eq!(
        sample(crate::support::roundtrip(session.snapshot()).document()),
        Some(0.2)
    );
    session.undo(session.version()).unwrap();
    assert_eq!(sample(session.snapshot().document()), Some(0.8));
    for _ in 0..2 {
        session.undo(session.version()).unwrap();
    }
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        before.function_data().unwrap()
    );
    // A consumer outside the selection receives a new port for the
    // intermediate Ratio instead of a copied curve or a guessed domain.
    session
        .edit("extract narrow", |c| {
            c.edit_function(extract(vec!["narrow"]))
        })
        .unwrap();
    check(session.snapshot().document(), 1., 0.5, 0.4, 0.4);
}

#[test]
fn exact_and_upstream_extraction_keep_the_same_pose_and_distinct_boundaries() {
    for scope in [ExtractionScope::Selected, ExtractionScope::Upstream] {
        let dir = tempfile::tempdir().unwrap();
        let io = io(dir.path());
        let mut session = joy(&io, dir.path());
        let (_, change) = prepared(&session, smile::create).unwrap();
        session.publish(change).unwrap();
        let base = session.snapshot().document().clone();
        session
            .edit("Extract", |c| {
                c.edit_function(FunctionEdit::ExtractPure {
                    owner: RESPONSE.into(),
                    definition: "Soften".into(),
                    name: "Soften".into(),
                    call: "soft".into(),
                    calls: vec!["eyeRatio".into()],
                    scope,
                })
            })
            .unwrap();
        let verify = |doc: &DocumentState| {
            let p = doc.function_program().unwrap();
            let Some(FunctionDef::Composite(child)) = p.definition("Soften") else {
                panic!()
            };
            assert!(doc.function_catalog()["Soften"].applications.is_empty());
            assert_eq!(
                p.instances()[CHARACTER_INSTANCE].applications,
                base.function_program().unwrap().instances()[CHARACTER_INSTANCE].applications
            );
            assert!(child.inputs.iter().all(|i| !i.domain.is_axis()));
            if scope == ExtractionScope::Selected {
                assert_eq!(child.calls.len(), 1);
                assert_eq!(
                    p.scalar_inputs("Soften"),
                    [("gain", Unit::Ratio), ("strength", Unit::Weight)]
                );
                for (gain, expected) in [(0.6, 0.8), (1.4, 1.2)] {
                    let values = Arguments::from([("gain".into(), gain), ("strength".into(), 0.5)]);
                    assert_eq!(
                        p.sample("Soften", &values).unwrap()["result"].scalar(),
                        Some(expected)
                    );
                }
            } else {
                assert_eq!(child.calls.len(), 2);
                assert_eq!(
                    p.scalar_inputs("Soften"),
                    [("smile", Unit::Control), ("strength", Unit::Weight)]
                );
            }
            let values = Arguments::from([("smile".into(), 1.), ("strength".into(), 0.5)]);
            let sample = p.sample(RESPONSE, &values).unwrap();
            assert_eq!(sample["eyeRatio"].path, ["soft", "eyeRatio"]);
            assert_eq!(sample["eyeRatio"].scalar(), Some(0.75));
            assert_eq!(sample["cheek"].scalar(), Some(0.5));
            let id = |name: &str| doc.parameter_by_runtime_id(name).unwrap().id.clone();
            let mut args =
                Arguments::from([(id("Joy"), 1.), (id("Smile"), 0.), (id("EyeOpen"), 0.5)]);
            doc.apply_character_controls(&mut args).unwrap();
            assert_eq!(
                (args[&id("Smile")], args[&id("EyeOpen")], args[CHEEK]),
                (0.8, 0.4, 0.4)
            );
        };
        verify(session.snapshot().document());
        verify(crate::support::roundtrip(session.snapshot()).document());
        session.undo(session.version()).unwrap();
        assert_eq!(
            session.snapshot().document().function_data().unwrap(),
            base.function_data().unwrap()
        );
        session.redo(session.version()).unwrap();
        verify(session.snapshot().document());
    }
}

#[test]
fn parameter_property_add_replace_and_remove_are_independent() {
    use zipzi_core::document::ExpressionBlend;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let original = doc.function_data().unwrap();
    let joy = doc.parameter_by_runtime_id("Joy").unwrap().id.clone();
    let address = |application| PropertyAddress::State {
        key: zipzi_core::function::PropertyKey::Parameter {
            parameter: CHEEK.into(),
        },
        application,
        blend: Some(ExpressionBlend::Add),
    };
    let input = |id: &str| Some(FunctionValue::Input { input: id.into() });
    assert!(doc
        .plan_function_source(&address(None), input(CHEEK))
        .is_err());
    let edits = doc
        .plan_function_source(&address(None), input(&joy))
        .unwrap();
    let [FunctionEdit::AddScalarOp {
        operation: ScalarOp::Identity {
            unit: Unit::Control,
        },
        ..
    }, FunctionEdit::ApplyControl { id, .. }] = edits.as_slice()
    else {
        panic!("{edits:?}")
    };
    let dest = address(Some(id.clone()));
    let (_, change) = prepared(&session, |c| c.edit_function_batch(edits)).unwrap();
    session.publish(change).unwrap();
    for (source, expected) in [
        (
            Some(FunctionValue::Constant {
                unit: Unit::Control,
                value: 0.25,
            }),
            0.45,
        ),
        (None, 0.2),
    ] {
        let (_, change) = prepared(&session, |c| {
            c.edit_function(FunctionEdit::SetProperty {
                address: dest.clone(),
                source,
            })
        })
        .unwrap();
        session.publish(change).unwrap();
        let doc = session.snapshot().document();
        let mut args = Arguments::from([(joy.clone(), 0.5)]);
        doc.apply_character_controls(&mut args).unwrap();
        assert!((args[CHEEK] - expected).abs() < 1e-6);
    }
    for _ in 0..3 {
        session.undo(session.version()).unwrap();
    }
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        original
    );
}

#[test]
fn two_targets_share_one_call_but_weights_and_history_are_independent() {
    use smile::{AMOUNT, HEAD};
    use zipzi_core::evaluation::{sample_bone_base, EvaluatedRigPose};
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::turn).unwrap();
    session.publish(change).unwrap();
    let check = |doc: &DocumentState, expected: f32, amount: f32| {
        let index = doc
            .rig()
            .unwrap()
            .bones
            .iter()
            .position(|b| b.id == HEAD)
            .unwrap();
        let rotation = sample_bone_base(doc, |_| None).unwrap()[index].rotation;
        assert!(
            (rotation - expected).abs() < 1e-5,
            "base {rotation} expected {expected}"
        );
        let mut preview = MotionPreview::new(doc);
        let mut pose = EvaluatedRigPose::default();
        preview.seek(0.).unwrap();
        preview.evaluate_drawables_with_pose(&mut pose).unwrap();
        assert_eq!(preview.snapshot().parameters[AMOUNT], amount);
        assert!((pose.locals[index].rotation - expected).abs() < 1e-5);
        let mut traced = EvaluatedRigPose::default();
        let (_, trace) = preview
            .observe_with_trace(0., HEAD, |_, _| true, Some(&mut traced), None)
            .unwrap();
        assert_eq!(traced.locals, pose.locals);
        if expected == 15. && amount == 0.5 {
            let pos = trace
                .sources
                .iter()
                .position(|s| s.record == "turn-link")
                .unwrap();
            let row = trace
                .contributions
                .iter()
                .find(|c| c.source == pos)
                .unwrap();
            assert_eq!(
                (row.before, row.value, row.weight, row.after),
                (Some(10.), Some(10.), Some(0.5), Some(15.))
            );
        }
    };
    let doc = session.snapshot().document();
    check(doc, 15., 0.5);
    let rotation = PropertyAddress::State {
        key: zipzi_core::function::PropertyKey::Bone {
            channel: zipzi_core::skeleton::BoneChannel::Rotation,
            bone: HEAD.into(),
        },
        application: Some("turn-link".into()),
        blend: None,
    };
    let weight = PropertyAddress::ApplicationWeight {
        application: "turn-link".into(),
    };
    let out = |output: &str| {
        Some(FunctionValue::Output {
            call: "head".into(),
            output: output.into(),
        })
    };
    assert_eq!(doc.property_slot(&rotation).unwrap().current, out("turn"));
    assert!(doc.plan_function_source(&rotation, out("amount")).is_err());
    assert!(doc.plan_function_source(&weight, out("turn")).is_err());
    let fixed = |unit, value| Some(FunctionValue::Constant { unit, value });
    let input = PropertyAddress::Argument {
        owner: CHARACTER_INSTANCE.into(),
        call: "head".into(),
        port: "x".into(),
    };
    for (address, source, expected, amount) in [
        (weight.clone(), out("weight"), 15., 0.5),
        (input, fixed(Unit::Control, 0.25), 11.25, 0.25),
        (weight.clone(), None, 15., 0.25),
        (weight.clone(), fixed(Unit::Weight, 0.), 10., 0.25),
        (rotation.clone(), None, 10., 0.25),
    ] {
        let (_, change) = prepared(&session, |c| {
            c.edit_function(FunctionEdit::SetProperty { address, source })
        })
        .unwrap();
        session.publish(change).unwrap();
        check(session.snapshot().document(), expected, amount);
    }
    for _ in 0..5 {
        session.undo(session.version()).unwrap();
    }
    check(session.snapshot().document(), 15., 0.5);
    // Later zero weights retain the last positive offset. Positive offsets
    // use the group's incoming pose and never accumulate the earlier offset.
    for (weight, expected) in [(0., 15.), (0.25, 12.5)] {
        let (_, change) = prepared(&session, |c| {
            c.edit_function(FunctionEdit::ApplyBone {
                channel: zipzi_core::skeleton::BoneChannel::Rotation,
                id: "other-rotation".into(),
                call: "head".into(),
                output: "turn".into(),
                bone: HEAD.into(),
                weight: FunctionValue::Constant {
                    unit: Unit::Weight,
                    value: weight,
                },
            })
        })
        .unwrap();
        session.publish(change).unwrap();
        check(session.snapshot().document(), expected, 0.5);
        session.undo(session.version()).unwrap();
    }
    let path = session
        .save_as(&io, &dir.path().join("turn.zipzi"), None, || true)
        .unwrap()
        .path;
    let (reopened, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    check(reopened.snapshot().document(), 15., 0.5);
}

#[test]
fn expression_library_edits_are_shared_but_argument_changes_and_disconnection_are_local() {
    use smile::happy_id as id;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let (_, change) = prepared(&session, smile::happy).unwrap();
    session.publish(change).unwrap();
    let check = |doc: &DocumentState, n, expected: f32, cheek: f32| {
        let mut p = MotionPreview::new(doc);
        let eye = &doc.parameter_by_runtime_id("EyeOpen").unwrap().id;
        let smile = &doc.parameter_by_runtime_id("Smile").unwrap().id;
        p.set_base_parameter(eye, 1.).unwrap();
        p.set_base_parameter(smile, 0.8).unwrap();
        p.schedule_expression(&id(n), 0.).unwrap();
        let sample = p.seek(1.).unwrap();
        assert!(
            (sample.parameters[eye] - expected).abs() < 1e-6,
            "{}",
            sample.parameters[eye]
        );
        assert!((sample.parameters[CHEEK] - cheek).abs() < 1e-6);
        let mut timeline = zipzi_animation::playback::model_input(doc)
            .unwrap()
            .prepare()
            .unwrap()
            .timeline();
        timeline.set_parameter(0., eye, Some(1.)).unwrap();
        timeline.set_parameter(0., smile, Some(0.8)).unwrap();
        timeline.set_expression(0., &id(n), Some(1.)).unwrap();
        timeline.advance_to(1.).unwrap();
        for key in [eye.as_str(), CHEEK] {
            assert!((timeline.parameter(key).unwrap() - sample.parameters[key]).abs() < 1e-6);
        }
    };
    let doc = session.snapshot().document();
    for n in [10, 20] {
        check(doc, n, 0.6, 0.8);
    }
    assert!(doc.check_expression_export(&id(10)).is_err());
    let mut asset = doc.expression(&id(10)).unwrap().clone();
    asset.entries[0].value = 0.25;
    assert!(prepared(&session, |c| c.replace_expression(asset)).is_err());
    let original = session.snapshot().compile_playback().unwrap();
    let mut usage = doc.expression_calls(&id(10)).next().unwrap().clone();
    usage.arguments.insert(
        "strength".into(),
        ExpressionInput::Constant {
            unit: Unit::Weight,
            value: 0.5,
        },
    );
    let apply = |session: &mut AuthoringSession, edit| {
        let (_, plan) = prepared(session, |c| c.edit_function(edit)).unwrap();
        session.publish(plan).unwrap();
    };
    assert!(
        prepared(&session, |c| c.edit_function(FunctionEdit::RemoveOutput {
            owner: RESPONSE.into(),
            id: "eyeRatio".into()
        }))
        .is_err()
    );
    apply(
        &mut session,
        FunctionEdit::BindExpression {
            expression: id(10),
            call: usage,
        },
    );
    check(session.snapshot().document(), 10, 0.8, 0.4);
    check(session.snapshot().document(), 20, 0.6, 0.8);
    let changed = session.snapshot().compile_playback().unwrap();
    for n in [10, 20] {
        let shared = original.shared_expression_ports(&changed, &id(n));
        let all = original.shared_expression_ports(&original, &id(n));
        assert!(shared > 0);
        assert_eq!(shared == all, n == 20);
    }
    apply(
        &mut session,
        FunctionEdit::ScalarKey {
            owner: "NarrowEyes".into(),
            call: "gain".into(),
            axis: "x".into(),
            unit: Unit::Ratio,
            coordinate: 1.,
            value: 0.25,
        },
    );
    check(session.snapshot().document(), 10, 0.7, 0.4);
    check(session.snapshot().document(), 20, 0.4, 0.8);
    let shared_curve = session.snapshot().compile_playback().unwrap();
    for n in [10, 20] {
        let shared = changed.shared_expression_ports(&shared_curve, &id(n));
        assert!(shared > 0 && shared < changed.shared_expression_ports(&changed, &id(n)));
    }
    apply(
        &mut session,
        FunctionEdit::DisconnectExpression { entry: id(11) },
    );
    check(session.snapshot().document(), 10, 1., 0.4);
    session.undo(session.version()).unwrap();
    check(session.snapshot().document(), 10, 0.7, 0.4);
    let path = session
        .save_as(&io, &dir.path().join("happy.zipzi"), None, || true)
        .unwrap()
        .path;
    let (again, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    check(again.snapshot().document(), 10, 0.7, 0.4);
    check(again.snapshot().document(), 20, 0.4, 0.8);
}

#[path = "../examples/function_roundtrip/look.rs"]
mod look;

#[test]
fn ordered_look_at_reads_the_current_local_and_updates_the_next_world_solver() {
    use look::id;
    use zipzi_core::{evaluation::EvaluatedRigPose, skeleton::*};
    use zipzi_sdk::RigEdit::*;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, look::create).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    for (bone, solver) in [(2, 10), (4, 11), (6, 12)] {
        let rotation = Some(Channel::Bone(BoneChannel::Rotation));
        let writers = doc.function_sources_for(&id(bone), rotation).unwrap();
        assert!(writers
            .iter()
            .any(|s| s.owner == id(solver) && s.channel == rotation));
        assert!(doc
            .function_sources_for(&id(bone), Some(Channel::Bone(BoneChannel::X)))
            .unwrap()
            .is_empty());
    }
    let check = |doc: &DocumentState, pos: usize, head: f32, eye: f32| {
        let mut preview = MotionPreview::new(doc);
        let mut pose = EvaluatedRigPose::default();
        preview.seek(0.).unwrap();
        preview.evaluate_drawables_with_pose(&mut pose).unwrap();
        let mut traced = EvaluatedRigPose::default();
        let (_, trace) = preview
            .observe_with_trace(0., &id(4), |_, _| true, Some(&mut traced), None)
            .unwrap();
        assert_eq!(pose.worlds, traced.worlds);
        let mut player = zipzi_animation::playback::model_input(doc)
            .unwrap()
            .prepare()
            .unwrap()
            .instance();
        player.sample(0.).unwrap();
        assert_eq!(player.worlds(), pose.worlds);
        let close = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "got {a}, expected {b}");
        let rig = doc.rig().unwrap();
        for (bone, expected) in [(2, 15.), (4, eye), (5, eye / 2.), (6, eye)] {
            let n = rig.bones.iter().position(|b| b.id == id(bone)).unwrap();
            let [x, y] = pose.worlds[n].x_axis;
            close(y.atan2(x).to_degrees() as f32, expected);
        }
        let step = &trace.rig.as_ref().unwrap().function_steps[0];
        assert_eq!((step.position, &step.constraint), (pos, &id(11)));
        close(step.inputs["angle"].unwrap(), head);
        assert_eq!(step.inputs["amount"], Some(0.5));
        let i = trace
            .sources
            .iter()
            .position(|s| s.owner == id(11))
            .unwrap();
        let source = &trace.sources[i];
        assert_eq!(source.inputs, [id(2)]);
        assert!(source.path.starts_with(&["apply".into()]));
        let row = trace.contributions.iter().find(|w| w.source == i).unwrap();
        assert_eq!((row.weight, row.before), (Some(1.), Some(0.)));
        close(row.value.unwrap(), eye);
        close(row.after.unwrap(), eye);
        preview.seek(1.).unwrap();
        preview.seek(0.).unwrap();
        preview.evaluate_drawables_with_pose(&mut traced).unwrap();
        assert_eq!(pose.worlds, traced.worlds);
    };
    check(session.snapshot().document(), 1, 15., 10.);
    let first = || MoveConstraint {
        id: id(11),
        index: 0,
    };
    let (_, change) = prepared(&session, |c| c.edit_rig(first())).unwrap();
    session.publish(change).unwrap();
    check(session.snapshot().document(), 0, 0., 2.5);
    session.undo(session.version()).unwrap();
    check(session.snapshot().document(), 1, 15., 10.);
    let path = dir.path().join("look.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let (mut session, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    check(session.snapshot().document(), 1, 15., 10.);
    let step = session
        .snapshot()
        .document()
        .skeletal_constraint(&id(11))
        .unwrap()
        .clone();
    for case in 0..7 {
        let mut constraint = step.clone();
        let ConstraintKind::Function {
            inputs,
            outputs,
            after,
        } = &mut constraint.kind
        else {
            unreachable!()
        };
        match case {
            0 => constraint.bones[1] = id(4),
            1 => constraint.bones[1] = id(91),
            2 => *after = Some(id(12)),
            3 => outputs[1].weight = 1.1,
            4 => {
                inputs.insert("amount".into(), SolverSource::LocalRotation { bone: id(2) });
            }
            5 => {
                inputs.insert("angle".into(), SolverSource::LocalRotation { bone: id(92) });
            }
            _ => outputs[1].port = "absent".into(),
        }
        assert!(
            prepared(&session, |c| c.edit_rig(PutConstraint { constraint })).is_err(),
            "bad step {case}"
        );
    }
    let mut constraint = step.clone();
    let ConstraintKind::Function { after, .. } = &mut constraint.kind else {
        unreachable!()
    };
    *after = Some(id(10));
    let (_, change) = prepared(&session, |c| c.edit_rig(PutConstraint { constraint })).unwrap();
    session.publish(change).unwrap();
    assert!(prepared(&session, |c| c.edit_rig(first())).is_err());
    assert!(prepared(&session, |c| c.edit_rig(RemoveConstraint {
        id: id(10),
        remove_references: true
    }))
    .is_err());
    check(session.snapshot().document(), 1, 15., 10.);
    let mut constraint = step;
    constraint.skin_required = true;
    let (_, change) = prepared(&session, |c| c.edit_rig(PutConstraint { constraint })).unwrap();
    session.publish(change).unwrap();
    let mut preview = MotionPreview::new(session.snapshot().document());
    let mut pose = EvaluatedRigPose::default();
    let (_, trace) = preview
        .observe_with_trace(0., &id(4), |_, _| true, Some(&mut pose), None)
        .unwrap();
    let trace = trace.rig.unwrap();
    assert!(trace.function_steps.is_empty());
    assert!(trace.disabled.contains(&id(11)));
}

#[test]
fn ordered_look_at_skips_only_unavailable_inputs_and_uses_the_published_parameter() {
    use look::id;
    use zipzi_core::{
        evaluation::EvaluatedRigPose, skeleton::*, state::OwnedDocument, Parameter, Part,
    };
    use zipzi_sdk::RigEdit::*;
    use FunctionEdit::*;
    let mut scene = OwnedDocument {
        id: id(99),
        parts: [0, 9]
            .map(|n| Part {
                id: id(n),
                runtime_id: format!("part{n}"),
                ..Default::default()
            })
            .into(),
        parameters: vec![Parameter {
            id: id(20),
            name: "Drive".into(),
            runtime_id: "Drive".into(),
            maximum: 1.,
            ..Default::default()
        }],
        ..Default::default()
    };
    for n in 1..=5 {
        scene.skeletal.bones.push(BoneRecord {
            part_id: Some(id(if n == 5 { 9 } else { 0 }).into()),
            skin_required: n == 2,
            display: None,
            bone: Bone {
                id: id(n),
                name: format!("B{n}"),
                parent_id: (matches!(n, 2..=4).then(|| id(1))).map(zipzi_core::SpaceParentId::Bone),
                length: 1.,
                surface_anchor: None,
                motion_space: None,
                inherit: Inherit::Normal,
                setup: BoneLocal {
                    scale_x: if n == 1 { -1. } else { 1. },
                    rotation: if n == 2 { 23. } else { 0. },
                    ..Default::default()
                },
                ..Default::default()
            },
        });
    }
    let doc = DocumentState::from_owned(scene).unwrap();
    let mut session = AuthoringSession::new(Snapshot::new(doc, Default::default()).unwrap());
    let owner = "Independent";
    let arg = |port: &str, value| FunctionArgument {
        port: port.into(),
        value,
    };
    let input = |name: &str| FunctionValue::Input { input: name.into() };
    let number = |unit, value| FunctionValue::Constant { unit, value };
    let export = |call: &str| ExportOutput {
        owner: owner.into(),
        id: call.into(),
        call: call.into(),
        output: "value".into(),
    };
    let edits = vec![
        CreateComposite {
            id: owner.into(),
            name: owner.into(),
            inputs: [("angle", Unit::Degrees), ("x", Unit::Control)]
                .map(|(key, unit)| Input {
                    id: key.into(),
                    name: key.into(),
                    domain: Domain::Value { unit },
                })
                .into(),
        },
        AddScalarOp {
            owner: owner.into(),
            id: "eye".into(),
            function: "direct".into(),
            operation: ScalarOp::Identity {
                unit: Unit::Degrees,
            },
            arguments: vec![arg("x", input("angle"))],
        },
        AddScalarOp {
            owner: owner.into(),
            id: "lid".into(),
            function: "convert".into(),
            operation: ScalarOp::Remap {
                input: Unit::Control,
                unit: Unit::Degrees,
            },
            arguments: vec![
                arg("x", input("x")),
                arg("from", number(Unit::Control, 0.)),
                arg("to", number(Unit::Control, 1.)),
                arg("start", number(Unit::Degrees, 0.)),
                arg("end", number(Unit::Degrees, 20.)),
            ],
        },
        export("eye"),
        export("lid"),
    ];
    let step = RigConstraint {
        id: id(11),
        name: "Isolated".into(),
        target: owner.into(),
        bones: vec![id(3), id(4)],
        setup: Default::default(),
        globals: vec![],
        skin_required: false,
        legacy_spine_42: false,
        kind: ConstraintKind::Function {
            inputs: [
                ("x".into(), SolverSource::Parameter { parameter: id(20) }),
                ("angle".into(), SolverSource::LocalRotation { bone: id(2) }),
            ]
            .into(),
            after: None,
            outputs: ["eye", "lid"]
                .map(|port| RotationOutput {
                    port: port.into(),
                    weight: 0.5,
                })
                .into(),
        },
    };
    let (_, change) = prepared(&session, |c| {
        c.edit_function_batch(edits)?;
        c.edit_rig(CreateConstraint {
            constraint: step.clone(),
        })
    })
    .unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    assert!(doc.check_flat_export(None).is_err());
    let mut preview = MotionPreview::new(doc);
    preview.set_base_parameter(&id(20), 0.8).unwrap();
    let mut pose = EvaluatedRigPose::default();
    let (_, trace) = preview
        .observe_with_trace(0., &id(4), |_, _| true, Some(&mut pose), None)
        .unwrap();
    let observed = &trace.rig.as_ref().unwrap().function_steps[0];
    assert_eq!(observed.inputs["angle"], None);
    assert_eq!(observed.inputs["x"], Some(0.8));
    assert_eq!(observed.outputs[0].value, None);
    assert_eq!(observed.outputs[1].after, 8.);
    let mut player = session.snapshot().compile_playback().unwrap().instance();
    player.set_parameter(&id(20), Some(0.8)).unwrap();
    player.sample(0.).unwrap();
    assert_eq!(player.worlds(), pose.worlds);
    let [x, y] = pose.worlds[3].x_axis;
    assert!((y.atan2(x).to_degrees() - 172.).abs() < 1e-5);
    for output in [true, false] {
        let mut constraint = step.clone();
        if output {
            constraint.bones[1] = id(5);
        } else if let ConstraintKind::Function { inputs, .. } = &mut constraint.kind {
            inputs.insert("angle".into(), SolverSource::LocalRotation { bone: id(5) });
        }
        assert!(prepared(&session, |c| c.edit_rig(PutConstraint { constraint })).is_err());
    }
    let mut b = doc.builder();
    let mut flags = b.editor_state().clone();
    flags.objects.entry(id(11)).or_default().locked = true;
    b.set_editor_state(flags).unwrap();
    let locked = AuthoringSession::new(
        Snapshot::new(b.freeze().unwrap().state, Default::default()).unwrap(),
    );
    let change = || SetArgument {
        owner: owner.into(),
        call: "lid".into(),
        argument: arg("end", number(Unit::Degrees, 40.)),
    };
    assert!(prepared(&locked, |c| c.edit_function(change())).is_err());
    let (_, change) = prepared(&session, |c| c.edit_function(change())).unwrap();
    session.publish(change).unwrap();
    let mut preview = MotionPreview::new(session.snapshot().document());
    preview.set_base_parameter(&id(20), 0.8).unwrap();
    let (_, trace) = preview
        .observe_with_trace(0., &id(4), |_, _| true, Some(&mut pose), None)
        .unwrap();
    assert_eq!(trace.rig.unwrap().function_steps[0].outputs[1].after, 16.);
}

#[test]
fn property_batch_keeps_source_and_weight_in_either_order() {
    use smile::{AMOUNT, HEAD};
    use zipzi_core::document::ExpressionBlend;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::turn).unwrap();
    session.publish(change).unwrap();
    let set = |address, unit, value| FunctionEdit::SetProperty {
        address,
        source: Some(FunctionValue::Constant { unit, value }),
    };
    for reverse in [false, true] {
        let mut edits = vec![
            set(
                PropertyAddress::State {
                    key: zipzi_core::function::PropertyKey::Bone {
                        channel: zipzi_core::skeleton::BoneChannel::Rotation,
                        bone: HEAD.into(),
                    },
                    application: Some("turn-link".into()),
                    blend: None,
                },
                Unit::Degrees,
                12.,
            ),
            set(
                PropertyAddress::State {
                    key: zipzi_core::function::PropertyKey::Parameter {
                        parameter: AMOUNT.into(),
                    },
                    application: Some("amount-link".into()),
                    blend: Some(ExpressionBlend::Overwrite),
                },
                Unit::Control,
                0.8,
            ),
            set(
                PropertyAddress::ApplicationWeight {
                    application: "turn-link".into(),
                },
                Unit::Weight,
                0.25,
            ),
            set(
                PropertyAddress::ApplicationWeight {
                    application: "amount-link".into(),
                },
                Unit::Weight,
                0.25,
            ),
        ];
        if reverse {
            edits.reverse();
        }
        let (_, change) = prepared(&session, |c| c.edit_function_batch(edits)).unwrap();
        session.publish(change).unwrap();
        let doc = session.snapshot().document();
        let mut preview = MotionPreview::new(doc);
        preview.seek(0.).unwrap();
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        preview.evaluate_drawables_with_pose(&mut pose).unwrap();
        let index = doc
            .rig()
            .unwrap()
            .bones
            .iter()
            .position(|b| b.id == HEAD)
            .unwrap();
        assert_eq!(pose.locals[index].rotation, 13.);
        assert_eq!(preview.snapshot().parameters[AMOUNT], 0.2);
        session.undo(session.version()).unwrap();
    }
    let (_, change) = prepared(&session, |c| {
        c.edit_function(set(
            PropertyAddress::ApplicationWeight {
                application: "amount-link".into(),
            },
            Unit::Weight,
            0.,
        ))
    })
    .unwrap();
    session.publish(change).unwrap();
    let mut preview = MotionPreview::new(session.snapshot().document());
    let trace = preview.seek_with_trace(0., AMOUNT, |_, _| true).unwrap();
    let index = trace
        .sources
        .iter()
        .position(|s| s.record == "amount-link")
        .unwrap();
    let row = trace
        .contributions
        .iter()
        .find(|c| c.source == index)
        .unwrap();
    assert_eq!(
        trace.participation[index],
        zipzi_animation::Participation::ZeroWeight
    );
    assert_eq!(
        (row.value, row.weight, row.before, row.after),
        (Some(0.5), Some(0.), Some(0.), Some(0.))
    );
}

#[test]
fn scalar_grid_draft_preserves_addresses_and_rejects_stale_and_shared_edits() {
    use smile::grid_id as id;
    use zipzi_core::BindingSample;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/function/scalar/grid-v53.zipzi");
    let (mut session, _) = AuthoringSession::open(&io, &input, || true).unwrap();
    let start = session.snapshot().document().function_data().unwrap();
    let point = GridPoint {
        function_id: "eye-weight".into(),
        output_id: "value".into(),
        samples: [(id(11), id(13)), (id(21), id(22))].into(),
    };
    let inspect = |doc: &DocumentState, slot: usize, expected: &[f32]| {
        let graph = doc.function_program().unwrap().graph();
        assert_eq!(point.resolve_slot(graph).unwrap(), slot);
        let FunctionDef::Table(g) = &graph.functions["eye-weight"] else {
            panic!()
        };
        assert_eq!(g.scalar("value").unwrap().1.len(), expected.len());
        for (row, &value) in g.scalar("value").unwrap().1.iter().zip(expected) {
            assert!((row - value).abs() < 1e-6);
        }
        let joy = doc.parameter_by_runtime_id("Joy").unwrap().id.clone();
        let eye = doc.parameter_by_runtime_id("EyeOpen").unwrap().id.clone();
        let mut values =
            Arguments::from([(joy, 1.), (eye.clone(), 1.), (id(10), 0.), (id(20), 0.)]);
        let frame = doc.apply_character_controls(&mut values).unwrap().unwrap();
        let row = frame
            .contributions
            .iter()
            .find(|r| r.application == "apply-NarrowEyes")
            .unwrap();
        assert!((row.weight.unwrap() - 0.4).abs() < 1e-6);
        assert!((values[&eye] - 0.92).abs() < 1e-6);
        assert_eq!(values[CHEEK], 0.4);
    };
    let insert = |n: u32| FunctionEdit::InsertScalarSample {
        function: "eye-weight".into(),
        axis: id(n + 1),
        sample: BindingSample {
            id: id(n + 4),
            value: 0.,
        },
    };
    let reorder = FunctionEdit::ReorderScalarAxes {
        function: "eye-weight".into(),
        axis_ids: vec![id(21), id(11)],
    };
    let nine = [0., 0.3, 0.6, 0.1, 0.4, 0.7, 0.2, 0.5, 0.8];
    inspect(session.snapshot().document(), 1, &[0., 0.2, 0.6, 0.8]);
    let (_, change) = prepared(&session, |c| {
        c.edit_function(insert(10))?;
        inspect(&c.read_document()?, 2, &[0., 0.1, 0.2, 0.6, 0.7, 0.8]);
        c.edit_function(insert(20))?;
        inspect(
            &c.read_document()?,
            2,
            &[0., 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8],
        );
        c.edit_function(reorder.clone())?;
        inspect(&c.read_document()?, 6, &nine);
        Ok(())
    })
    .unwrap();
    let (_, stale) = prepared(&session, |c| c.edit_function(insert(10))).unwrap();
    session.publish(change).unwrap();
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        start
    );
    assert!(session.publish(stale).is_err());
    session.redo(session.version()).unwrap();
    let version = session.version();
    let (_, noop) = prepared(&session, |c| c.edit_function(reorder)).unwrap();
    session.publish(noop).unwrap();
    assert_eq!(session.version(), version);
    let path = dir.path().join("grid.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let (mut session, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    inspect(session.snapshot().document(), 6, &nine);
    let move_to = |n, value| FunctionEdit::MoveScalarSample {
        function: "eye-weight".into(),
        sample_id: id(n),
        value,
    };
    let delete = |n| FunctionEdit::DeleteScalarSample {
        function: "eye-weight".into(),
        sample_id: id(n),
    };
    let (_, change) = prepared(&session, |c| c.edit_function(move_to(14, 10.))).unwrap();
    session.publish(change).unwrap();
    let sample = |x| {
        let doc = session.snapshot().document();
        let joy = doc.parameter_by_runtime_id("Joy").unwrap().id.clone();
        let mut values = Arguments::from([(joy, 1.), (id(10), x), (id(20), 0.)]);
        let frame = doc.apply_character_controls(&mut values).unwrap().unwrap();
        frame
            .contributions
            .iter()
            .find(|r| r.application == "apply-NarrowEyes")
            .unwrap()
            .weight
            .unwrap()
    };
    assert!((sample(10.) - 0.4).abs() < 1e-6);
    assert!((sample(0.) - 0.375).abs() < 1e-6);
    let (_, change) = prepared(&session, |c| c.edit_function(delete(14))).unwrap();
    session.publish(change).unwrap();
    inspect(
        session.snapshot().document(),
        3,
        &[0., 0.3, 0.6, 0.2, 0.5, 0.8],
    );
    let gone = FunctionEdit::SetScalarCell {
        output: "value".into(),
        function: "eye-weight".into(),
        samples: [(id(11), id(14)), (id(21), id(24))].into(),
        value: 1.,
    };
    assert!(prepared(&session, |c| c.edit_function(gone)).is_err());

    let (_, change) = prepared(&session, |c| {
        c.edit_function_batch(vec![
            FunctionEdit::CreateComposite {
                id: "unused".into(),
                name: "Unused".into(),
                inputs: vec![],
            },
            FunctionEdit::AddCall {
                owner: "unused".into(),
                id: "other".into(),
                function: "eye-weight".into(),
                arguments: [11, 21]
                    .map(|n| FunctionArgument {
                        port: id(n),
                        value: FunctionValue::Constant {
                            unit: Unit::Control,
                            value: -30.,
                        },
                    })
                    .into(),
            },
            FunctionEdit::ExportOutput {
                owner: "unused".into(),
                id: "weight".into(),
                call: "other".into(),
                output: "value".into(),
            },
        ])
    })
    .unwrap();
    session.publish(change).unwrap();
    let version = session.version();
    let before = session.snapshot().document().function_data().unwrap();
    assert_eq!(before.function_references("eye-weight").len(), 2);
    for op in [move_to(12, -20.), delete(12)] {
        let err = prepared(&session, |c| c.edit_function_batch(vec![insert(10), op]))
            .err()
            .unwrap();
        assert_eq!(err.code, "INVALID_FUNCTION_CONSTANT");
        assert!(
            err.message.contains("unused/other") && err.message.contains(&id(11)),
            "{err:?}"
        );
        assert_eq!(session.version(), version);
        assert_eq!(
            session.snapshot().document().function_data().unwrap(),
            before
        );
    }
}

#[test]
fn character_bone_units_weights_zero_scale_and_shared_exports_survive_reopen() {
    use zipzi_core::{
        evaluation::{sample_bone_base, EvaluatedRigPose},
        skeleton::{Bone, BoneChannel as B, BoneLocal, Inherit},
    };
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let bone = "59000000-0000-4000-8000-000000000099";
    let base = BoneLocal {
        x: 12.,
        rotation: 10.,
        scale_x: 2.,
        scale_y: 0.,
        ..Default::default()
    };
    let address = |channel, application| PropertyAddress::State {
        key: zipzi_core::function::PropertyKey::Bone {
            bone: bone.into(),
            channel,
        },
        application,
        blend: None,
    };
    let constant = |unit, value| FunctionValue::Constant { unit, value };
    let set = |channel, value| FunctionEdit::SetProperty {
        address: address(channel, None),
        source: Some(constant(channel.unit(), value)),
    };
    let (_, change) = prepared(&session, |c| {
        smile::turn(c)?;
        c.create_bone(
            Some("59000000-0000-4000-8000-000000000001".into()),
            Bone {
                id: bone.into(),
                name: "Pose".into(),
                length: 10.,
                parent_id: None,
                surface_anchor: None,
                motion_space: None,
                inherit: Inherit::Normal,
                setup: base,
                ..Default::default()
            },
        )?;
        c.edit_function_batch(vec![
            set(B::X, 5.),
            set(B::Rotation, 6.),
            set(B::ScaleX, 2.),
            set(B::ScaleY, 3.),
            set(B::ShearX, -3.),
        ])
    })
    .unwrap();
    session.publish(change).unwrap();
    let find = |doc: &DocumentState, channel| {
        doc.function_applications(CHARACTER_INSTANCE)
            .find(|a| a.bone_channel() == Some((bone, channel)))
            .unwrap()
            .id
            .clone()
    };
    let doc = session.snapshot().document();
    let scale = find(doc, B::ScaleX);
    let x = find(doc, B::X);
    let src = doc
        .property_slot(&address(B::X, Some(x.clone())))
        .unwrap()
        .current;
    assert!(doc
        .property_slot(&address(B::Rotation, Some(x.clone())))
        .is_err());
    assert!(prepared(&session, |c| c.edit_function(set(B::X, 1.))).is_err());
    assert!(
        prepared(&session, |c| c.edit_function(FunctionEdit::SetProperty {
            address: address(B::Y, None),
            source: Some(constant(Unit::Degrees, 1.))
        }))
        .is_err()
    );
    let (_, change) = prepared(&session, |c| {
        c.edit_function_batch(vec![
            FunctionEdit::SetProperty {
                address: PropertyAddress::ApplicationWeight {
                    application: scale.clone(),
                },
                source: Some(constant(Unit::Weight, 0.5)),
            },
            FunctionEdit::SetProperty {
                address: address(B::Y, None),
                source: src,
            },
        ])
    })
    .unwrap();
    session.publish(change).unwrap();
    let check = |doc: &DocumentState, expected_x: f32| {
        let i = doc
            .rig()
            .unwrap()
            .bones
            .iter()
            .position(|b| b.id == bone)
            .unwrap();
        let pose = sample_bone_base(doc, |_| None).unwrap()[i];
        assert_eq!(
            pose,
            BoneLocal {
                x: expected_x.into(),
                y: 5.,
                rotation: 16.,
                scale_x: 3.,
                scale_y: 0.,
                shear_x: -3.,
                ..Default::default()
            }
        );
        let mut preview = MotionPreview::new(doc);
        let mut traced = EvaluatedRigPose::default();
        let (_, trace) = preview
            .observe_with_trace(0., bone, |_, _| true, Some(&mut traced), None)
            .unwrap();
        assert_eq!(traced.locals[i], pose);
        let pos = trace
            .sources
            .iter()
            .position(|s| s.record == scale)
            .unwrap();
        let contribution = trace
            .contributions
            .iter()
            .find(|c| c.source == pos)
            .unwrap();
        assert_eq!(
            (contribution.before, contribution.weight, contribution.after),
            (Some(2.), Some(0.5), Some(3.))
        );
    };
    check(session.snapshot().document(), 17.);
    let (_, change) = prepared(&session, |c| {
        c.edit_function(FunctionEdit::SetProperty {
            address: address(B::X, Some(x)),
            source: None,
        })
    })
    .unwrap();
    session.publish(change).unwrap();
    check(session.snapshot().document(), 12.);
    let path = session
        .save_as(&io, &dir.path().join("bone-components.zipzi"), None, || {
            true
        })
        .unwrap()
        .path;
    let (again, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    check(again.snapshot().document(), 12.);
}

#[test]
fn setup_and_motion_previews_reuse_only_the_unchanged_solver_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = joy(&io(dir.path()), dir.path());
    let (_, change) = prepared(&session, look::create).unwrap();
    session.publish(change).unwrap();
    let base = session.snapshot().document();
    let before = base.prepared_rig().unwrap().unwrap();
    let mut b = base.builder();
    let mut bone = b.bone(&look::id(1)).unwrap().clone();
    bone.setup.x += 7.;
    b.replace_bone(bone, None).unwrap();
    let moved = b.preview().unwrap();
    let posed = moved.prepared_rig().unwrap().unwrap();
    assert_ne!(before.setup_worlds(), posed.setup_worlds());
    assert!(std::ptr::eq(
        base.function_program().unwrap(),
        moved.function_program().unwrap()
    ));

    let mut b = base.builder();
    let mut motion = base.motion(&base.motion_order()[0]).unwrap().clone();
    motion.name.push_str("-preview");
    b.replace_motion(motion).unwrap();
    let renamed = b.preview().unwrap();
    assert!(std::ptr::eq(
        before,
        renamed.prepared_rig().unwrap().unwrap()
    ));
    assert_eq!(base.evaluation_layout_id(), renamed.evaluation_layout_id());
}

#[test]
fn function_mix_uses_the_source_in_both_control_plans() {
    use zipzi_core::state::PropertyHost;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = joy(&io, dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let joy = &doc.parameter_by_runtime_id("Joy").unwrap().id;
    let smile = &doc.parameter_by_runtime_id("Smile").unwrap().id;
    for (mode, expected) in [
        (MixMode::Override, 0.4),
        (MixMode::Additive, 0.9),
        (MixMode::Multiply, 0.2),
    ] {
        let mut b = doc.builder();
        b.set_function_mix(PropertyHost::Parameter(smile), Some(mode))
            .unwrap();
        b.set_function_mix(PropertyHost::Parameter(CHEEK), Some(MixMode::Override))
            .unwrap();
        let state = b.freeze().unwrap().state;
        let mut args = Arguments::from([(joy.clone(), 1.), (CHEEK.into(), 0.5)]);
        let frame = state.apply_character_controls(&mut args).unwrap().unwrap();
        let write = frame
            .contributions
            .iter()
            .find(|row| row.application == "apply-Cheek")
            .unwrap();
        assert_eq!(MixMode::from(write.blend), mode);
        assert!((args[CHEEK] - expected).abs() < 1e-6);
        let mut preview = MotionPreview::new(&state);
        preview.set_base_parameter(joy, 1.).unwrap();
        preview.set_base_parameter(CHEEK, 0.5).unwrap();
        assert!((preview.seek(0.5).unwrap().parameters[CHEEK] - expected).abs() < 1e-6);
    }
}

#[test]
fn changing_source_mix_respects_locked_control_targets() {
    use zipzi_core::state::PropertyHost;
    let dir = tempfile::tempdir().unwrap();
    let mut session = joy(&io(dir.path()), dir.path());
    let (_, change) = prepared(&session, smile::create).unwrap();
    session.publish(change).unwrap();
    let mut builder = session.snapshot().document().builder();
    let mut flags = builder.editor_state().clone();
    flags.objects.entry(CHEEK.into()).or_default().locked = true;
    builder.set_editor_state(flags).unwrap();
    let doc = builder.freeze().unwrap().state;
    let smile = &doc.parameter_by_runtime_id("Smile").unwrap().id;

    // Making an existing overwrite explicit leaves the locked output unchanged.
    let mut builder = doc.builder();
    builder
        .set_function_mix(PropertyHost::Parameter(smile), Some(MixMode::Override))
        .unwrap();
    let doc = builder.freeze().unwrap().state;
    let mut builder = doc.builder();
    builder
        .set_function_mix(PropertyHost::Parameter(smile), Some(MixMode::Additive))
        .unwrap();
    assert_eq!(
        builder
            .freeze()
            .expect_err("locked target must reject mix changes")
            .code
            .as_str(),
        "OBJECT_LOCKED"
    );
}
