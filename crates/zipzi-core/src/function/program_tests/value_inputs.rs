use super::*;

fn value(id: &str, unit: Unit) -> Input {
    Input {
        id: id.into(),
        name: id.into(),
        domain: Domain::Value { unit },
    }
}

fn source(id: &str, port: &str) -> Argument {
    Argument::Output {
        call_id: id.into(),
        output_id: port.into(),
    }
}

fn add(id: &str, a: Argument, b: Argument) -> Call {
    Call {
        id: id.into(),
        function_id: "add".into(),
        arguments: BTreeMap::from([("a".into(), a), ("b".into(), b)]),
        ..Default::default()
    }
}

fn independent() -> FunctionGraph {
    let mut g = FunctionGraph::default();
    g.functions.insert(
        "add".into(),
        FunctionDef::ScalarOp(ScalarOp::Add {
            unit: Unit::Control,
        }),
    );
    let zero = Argument::Constant {
        unit: Unit::Control,
        value: 0.,
    };
    let mut inner = composite(
        CONTROL,
        vec![
            add("left", "g".into(), zero.clone()),
            add("right", "b".into(), zero),
        ],
        &[("P", "left", "value"), ("Q", "right", "value")],
    );
    let FunctionDef::Composite(c) = &mut inner else {
        unreachable!()
    };
    c.inputs = vec![value("g", Unit::Control), value("b", Unit::Control)];
    g.functions.insert("inner".into(), inner);
    let axis = uuid::Uuid::from_u128(20).to_string();
    let samples: Vec<_> = [0.25, 0.75]
        .into_iter()
        .enumerate()
        .map(|(i, v)| crate::BindingSample {
            value: v,
            id: uuid::Uuid::from_u128(21 + i as u128).to_string(),
        })
        .collect();
    g.functions.insert(
        "grid".into(),
        FunctionDef::ScalarGrid(ScalarGrid {
            unit: Unit::Control,
            table: Grid {
                rows: samples
                    .iter()
                    .map(|s| ScalarCell {
                        samples: vec![s.id.clone()],
                        value: s.value,
                    })
                    .collect(),
                axes: vec![GridAxis {
                    id: axis.clone(),
                    unassigned: false,
                    samples,
                }],
            },
        }),
    );
    let grid = Call {
        id: "grid".into(),
        function_id: "grid".into(),
        arguments: BTreeMap::from([(axis, "x".into())]),
        ..Default::default()
    };
    let wrap = Call {
        id: "wrap".into(),
        function_id: "inner".into(),
        arguments: BTreeMap::from([
            ("g".into(), source("grid", "value")),
            ("b".into(), source("double", "value")),
        ]),
        ..Default::default()
    };
    g.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![wrap, grid, add("double", "x".into(), "x".into())],
            &[("P", "wrap", "P"), ("Q", "wrap", "Q")],
        ),
    );
    g
}

#[test]
fn value_edges_preserve_inactive_siblings_and_unbounded_intermediates() {
    let g = independent();
    let p = compile(g.clone());
    for (v, left, right) in [
        (0.1, None, 0.2),
        (0.5, Some(0.5), 1.),
        (0.7, Some(0.7), 1.4),
    ] {
        for outputs in [&["P", "Q"][..], &["Q", "P"], &["Q"], &["P"]] {
            let result = p
                .sample_outputs(CHARACTER_INSTANCE, &x(v), outputs)
                .unwrap();
            if outputs.contains(&"Q") {
                assert_eq!(result["Q"].scalar(), Some(right));
            }
            if outputs.contains(&"P") {
                assert_eq!(result["P"].scalar(), left);
            }
        }
    }
    let mut original = g;
    for input in &mut edit(&mut original, "inner").inputs {
        input.domain = CONTROL;
    }
    let old = compile(original);
    assert_eq!(
        old.sample(CHARACTER_INSTANCE, &x(0.1)).unwrap()["Q"].scalar(),
        None
    );
    assert_eq!(
        old.sample(CHARACTER_INSTANCE, &x(0.7)).unwrap()["Q"].scalar(),
        Some(1.)
    );
}

#[test]
fn session_blockers_follow_only_required_values_and_all_axes() {
    let mut g = independent();
    g.functions.insert(
        "timer".into(),
        FunctionDef::AutoEyeBlink(AutoEyeBlinkDef::STANDARD),
    );
    let c = edit(&mut g, CHARACTER_INSTANCE);
    c.calls.push(Call {
        id: "blink".into(),
        function_id: "timer".into(),
        ..Default::default()
    });
    c.calls[0]
        .arguments
        .insert("g".into(), source("blink", "value"));
    let p = compile(g.clone());
    assert!(p.requires_session(CHARACTER_INSTANCE, "P"));
    assert!(!p.requires_session(CHARACTER_INSTANCE, "Q"));
    let right = vec!["wrap".into(), "right".into()];
    assert_eq!(
        p.arguments_at(CHARACTER_INSTANCE, &x(0.7), &right).unwrap()["a"],
        1.4
    );
    assert_eq!(
        p.arguments_at(CHARACTER_INSTANCE, &x(0.7), &right[..1])
            .unwrap_err()
            .code,
        "FUNCTION_SESSION_REQUIRED"
    );
    let sample = p
        .sample_in_context(
            CHARACTER_INSTANCE,
            &x(0.7),
            &["Q"],
            &right,
            &Arguments::from([("a".into(), 1.2), ("b".into(), 0.)]),
        )
        .unwrap();
    assert_eq!(sample["Q"].scalar(), Some(1.2));
    assert_eq!(
        p.sample_outputs(CHARACTER_INSTANCE, &x(0.7), &["Q"])
            .unwrap()["Q"]
            .scalar(),
        Some(1.4)
    );
    let e = p.sample(CHARACTER_INSTANCE, &x(0.7)).unwrap_err();
    assert_eq!(e.code, "FUNCTION_SESSION_REQUIRED");
    assert!(e.message.contains("wrap.g ← blink.value"), "{e:?}");
    edit(&mut g, "inner").inputs[0].domain = CONTROL;
    assert!(compile(g).requires_session(CHARACTER_INSTANCE, "Q"));
}

#[test]
fn control_workspace_and_retained_outputs_obey_value_dependencies() {
    let mut g = independent();
    let c = edit(&mut g, CHARACTER_INSTANCE);
    let mut instance = control_instance("P");
    instance.applications.clear();
    for port in ["P", "Q"] {
        c.inputs.push(Input {
            id: port.into(),
            name: port.into(),
            domain: CONTROL,
        });
        instance.drivers.insert(port.into(), Driver::KeyedValue);
        instance.applications.push(Application {
            id: port.into(),
            output_id: port.into(),
            target: Target::Control {
                instance_id: CHARACTER_INSTANCE.into(),
                input_id: port.into(),
            },
            rotation_weight: None,
            control: None,
        });
    }
    g.instances.insert(CHARACTER_INSTANCE.into(), instance);
    let p = compile(g);
    let mut work = ControlWorkspace::default();
    let mut frame = None;
    for v in [0.1, 0.7, 0.5, 0.1] {
        let mut fast = x(v);
        let mut detailed = fast.clone();
        let trace = p.apply_controls(&mut detailed).unwrap();
        work.advance(&p, &mut fast, &mut frame).unwrap();
        assert_eq!(fast, detailed);
        assert_eq!(fast["Q"], (v * 2.).min(1.));
        assert_eq!(fast["P"], if v < 0.25 { 0. } else { v });
        for f in [&trace, frame.as_deref().unwrap()] {
            let saved = p
                .control_outputs(&fast, &["P".into(), "Q".into()], f)
                .unwrap();
            assert_eq!(saved["Q"].scalar(), Some(v * 2.));
            assert_eq!(saved["P"].scalar(), (v >= 0.25).then_some(v));
        }
    }
}

#[test]
fn control_dependency_is_per_port_even_when_both_outputs_are_used() {
    let mut g = independent();
    let c = edit(&mut g, CHARACTER_INSTANCE);
    c.calls[0].arguments.insert(
        "b".into(),
        Argument::Constant {
            unit: Unit::Control,
            value: 0.5,
        },
    );
    let mut actor = control_instance("Q");
    c.inputs.push(Input {
        id: "y".into(),
        name: "y".into(),
        domain: CONTROL,
    });
    actor.drivers.insert("y".into(), Driver::KeyedValue);
    g.instances.insert(CHARACTER_INSTANCE.into(), actor);
    for both in [false, true] {
        if both {
            let mut app = control_instance("P").applications.pop().unwrap();
            app.id = "other".into();
            app.target = Target::Control {
                instance_id: CHARACTER_INSTANCE.into(),
                input_id: "y".into(),
            };
            g.instances
                .get_mut(CHARACTER_INSTANCE)
                .unwrap()
                .applications
                .push(app);
        }
        let p = compile(g.clone());
        let mut fast = x(0.1);
        let mut detailed = fast.clone();
        let frame = p.apply_controls(&mut detailed).unwrap();
        let mut retained = None;
        ControlWorkspace::default()
            .advance(&p, &mut fast, &mut retained)
            .unwrap();
        assert_eq!(fast, detailed);
        assert_eq!(fast["x"], 0.5);
        if both {
            assert_eq!(fast["y"], 0.5);
        }
        for f in [&frame, retained.as_deref().unwrap()] {
            let samples = p
                .control_outputs(&fast, &["Q".into(), "P".into()], f)
                .unwrap();
            assert_eq!(samples["P"].scalar(), Some(0.5));
            assert_eq!(samples["Q"].scalar(), Some(0.5));
        }
    }
    edit(&mut g, CHARACTER_INSTANCE).calls[0]
        .arguments
        .insert("b".into(), source("double", "value"));
    assert_eq!(
        FunctionProgram::compile(Arc::new(g)).unwrap_err().code,
        "CONTROL_CYCLE"
    );
}

#[test]
fn six_units_preserve_raw_values_and_validate_root_signature() {
    for (unit, v) in [
        (Unit::Control, 1.4),
        (Unit::Weight, 0.123456),
        (Unit::Distance, -9.),
        (Unit::Degrees, -750.),
        (Unit::Ratio, 1.4),
        (Unit::Seconds, 15.),
    ] {
        let mut g = FunctionGraph::default();
        g.functions
            .insert("min".into(), FunctionDef::ScalarOp(ScalarOp::Min { unit }));
        let mut edge = add("read", "x".into(), "x".into());
        edge.function_id = "min".into();
        g.functions.insert(
            "root".into(),
            composite(
                Domain::Value { unit },
                vec![edge],
                &[("out", "read", "value")],
            ),
        );
        let p = compile(g);
        assert_eq!(p.sample("root", &x(v)).unwrap()["out"].scalar(), Some(v));
        assert!(p.sample("root", &x(f32::NAN)).is_err());
        assert!(p.sample_outputs("root", &Arguments::new(), &[]).is_err());
        if unit == Unit::Weight {
            assert!(p.sample("root", &x(1.01)).is_err());
        }
        if matches!(unit, Unit::Weight | Unit::Seconds) {
            assert!(p.sample("root", &x(-0.01)).is_err());
        }
    }
    let mut g = independent();
    edit(&mut g, CHARACTER_INSTANCE).inputs[0].domain = Domain::Value {
        unit: Unit::Control,
    };
    let p = compile(g);
    let samples = p.sample(CHARACTER_INSTANCE, &x(1.4)).unwrap();
    assert_eq!(samples["P"].scalar(), None);
    assert_eq!(samples["Q"].scalar(), Some(2.8));
    assert_eq!(p.output_inputs("inner", "P").unwrap(), ["g"]);
    assert_eq!(p.output_inputs("inner", "Q").unwrap(), ["b"]);
}

#[test]
fn seconds_only_clamp_at_the_curve_and_empty_calls_need_no_axis() {
    let mut g = FunctionGraph::default();
    g.functions.insert(
        "clip".into(),
        curve(SECOND, Unit::Control, &[(0., 0.), (2., 1.)]),
    );
    g.functions.insert(
        "wrap".into(),
        composite(
            Domain::Value {
                unit: Unit::Seconds,
            },
            vec![call("sample", "clip", "x".into())],
            &[("result", "sample", "y")],
        ),
    );
    g.functions.insert(
        "root".into(),
        composite(
            CONTROL,
            vec![call("wrap", "wrap", constant(12.5))],
            &[("out", "wrap", "result")],
        ),
    );
    edit(&mut g, "root").inputs.clear();
    let p = compile(g);
    assert_eq!(
        p.arguments_at("root", &Arguments::new(), &["wrap".into()])
            .unwrap(),
        x(12.5)
    );
    let sample = p.sample("root", &Arguments::new()).unwrap();
    assert_eq!(sample["out"].arguments, x(2.));
    assert_eq!(sample["out"].scalar(), Some(1.));
}

#[test]
fn identity_forwards_negative_and_out_of_axis_values() {
    let mut g = FunctionGraph::default();
    let unit = Unit::Control;
    g.functions.insert(
        "id".into(),
        FunctionDef::ScalarOp(ScalarOp::Identity { unit }),
    );
    g.functions.insert(
        "root".into(),
        composite(
            Domain::Value { unit },
            vec![call("pass", "id", "x".into())],
            &[("out", "pass", "value")],
        ),
    );
    let program = compile(g);
    for v in [-0.8, 1.4] {
        assert_eq!(
            program.sample("root", &x(v)).unwrap()["out"].scalar(),
            Some(v)
        );
    }
}

#[test]
fn periodic_uses_only_the_supplied_seconds() {
    let preset = BreathDef {
        period: 4.,
        center: 0.5,
        amplitude: 0.25,
        phase: 0.,
    };
    let mut g = FunctionGraph::default();
    g.functions.insert(
        "wave".into(),
        FunctionDef::ScalarOp(ScalarOp::Periodic { preset }),
    );
    let mut edge = call("osc", "wave", "x".into());
    edge.arguments = BTreeMap::from([("time".into(), "x".into())]);
    g.functions.insert(
        "root".into(),
        composite(
            Domain::Value {
                unit: Unit::Seconds,
            },
            vec![edge],
            &[("phase", "osc", "value")],
        ),
    );
    let p = compile(g.clone());
    for (time, v) in [
        (0., 0.5),
        (1., 0.75),
        (2., 0.5),
        (3., 0.25),
        (4., 0.5),
        (1., 0.75),
    ] {
        let value = p.sample("root", &x(time)).unwrap()["phase"]
            .scalar()
            .unwrap();
        assert!((value - v).abs() < 1e-6);
        assert_eq!(value, preset.sample(time));
    }
    for bad in [
        BreathDef {
            period: 0.,
            ..preset
        },
        BreathDef {
            phase: f32::INFINITY,
            ..preset
        },
        BreathDef {
            amplitude: -1.,
            ..preset
        },
    ] {
        g.functions.insert(
            "wave".into(),
            FunctionDef::ScalarOp(ScalarOp::Periodic { preset: bad }),
        );
        assert!(FunctionProgram::compile(Arc::new(g.clone())).is_err());
    }
}
