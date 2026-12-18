use super::*;

fn literal(unit: Unit, value: f32) -> Argument {
    Argument::Constant { unit, value }
}

fn op_call(id: &str, args: &[(&str, Argument)]) -> Call {
    Call {
        id: id.into(),
        function_id: id.into(),
        arguments: args
            .iter()
            .map(|(key, arg)| ((*key).into(), arg.clone()))
            .collect(),
        ..Default::default()
    }
}

fn smile() -> FunctionGraph {
    let mut g = FunctionGraph::default();
    for (id, unit) in [("eye", Unit::Ratio), ("cheek", Unit::Control)] {
        g.functions
            .insert(id.into(), FunctionDef::ScalarOp(ScalarOp::Lerp { unit }));
    }
    g.functions.insert(
        "gain".into(),
        curve(CONTROL, Unit::Ratio, &[(0., 1.), (1., 0.5)]),
    );
    let eye = op_call(
        "eye",
        &[
            ("a", literal(Unit::Ratio, 1.)),
            ("b", output("gain")),
            ("k", "strength".into()),
        ],
    );
    let cheek = op_call(
        "cheek",
        &[
            ("a", literal(Unit::Control, 0.)),
            ("b", "x".into()),
            ("k", "strength".into()),
        ],
    );
    g.functions.insert(
        "smile".into(),
        composite(
            CONTROL,
            vec![eye, cheek, call("gain", "gain", "x".into())],
            &[("ratio", "eye", "value"), ("lift", "cheek", "value")],
        ),
    );
    edit(&mut g, "smile").inputs.push(Input {
        id: "strength".into(),
        name: "Strength".into(),
        domain: Domain::Weight,
    });
    g
}

#[test]
fn two_units_and_two_outputs_ignore_call_order() {
    let mut graph = smile();
    for _ in 0..2 {
        let p = compile(graph.clone());
        assert_eq!(
            p.scalar_outputs("smile"),
            [("ratio", Unit::Ratio), ("lift", Unit::Control)]
        );
        for (k, ratio, lift) in [(0., 1., 0.), (0.5, 0.8, 0.4), (1., 0.6, 0.8)] {
            let args = Arguments::from([("strength".into(), k), ("x".into(), 0.8)]);
            let both = p.sample("smile", &args).unwrap();
            assert_eq!(both["ratio"].scalar(), Some(ratio));
            assert_eq!(both["lift"].scalar(), Some(lift));
            for port in ["ratio", "lift"] {
                assert_eq!(
                    p.sample_outputs("smile", &args, &[port]).unwrap()[port],
                    both[port]
                );
            }
        }
        edit(&mut graph, "smile").calls.reverse();
    }
}

#[test]
fn checks_weight_and_unit_even_in_unused_definitions() {
    for (k, code) in [
        (literal(Unit::Control, 0.5), "INCOMPATIBLE_FUNCTION_INPUT"),
        (literal(Unit::Weight, 1.1), "INVALID_FUNCTION_CONSTANT"),
    ] {
        let mut graph = smile();
        edit(&mut graph, "smile").calls[0]
            .arguments
            .insert("k".into(), k);
        let e = FunctionProgram::compile(Arc::new(graph)).unwrap_err();
        assert_eq!(e.code, code);
        assert!(e.message.contains("eye/k"));
    }
}

#[test]
fn sparse_input_does_not_turn_into_a_zero_or_disable_a_sibling() {
    let mut g = smile();
    g.functions.insert(
        "track".into(),
        FunctionDef::Timeline(Timeline::Scalar {
            initial_key_id: "first".into(),
            curve: crate::skeleton::ScalarCurve {
                initial: crate::document::MotionPoint {
                    time: 1.,
                    value: 0.6,
                },
                segments: Default::default(),
            },
        }),
    );
    let root = edit(&mut g, "smile");
    root.calls.push(op_call("track", &[("t", constant(0.))]));
    root.calls[1].arguments.insert(
        "b".into(),
        Argument::Output {
            call_id: "track".into(),
            output_id: "value".into(),
        },
    );
    let program = compile(g);
    let args = Arguments::from([("strength".into(), 0.), ("x".into(), 0.8)]);
    let values = program.sample("smile", &args).unwrap();
    let plan = ScalarPlan::compile(&program, "smile", &["lift", "ratio", "lift"], &[]).unwrap();
    assert_eq!(
        plan.sample(&program, "smile", &args).unwrap(),
        [None, Some(1.), None]
    );
    assert_eq!(values["lift"].value, SampleValue::Inactive);
    assert_eq!(values["ratio"].scalar(), Some(1.));
}

#[test]
fn reversed_remap_and_runtime_bounds_use_named_operands() {
    let mut graph = FunctionGraph::default();
    graph.functions.insert(
        "convert".into(),
        FunctionDef::ScalarOp(ScalarOp::Remap {
            input: Unit::Degrees,
            unit: Unit::Seconds,
        }),
    );
    let convert = op_call(
        "convert",
        &[
            ("x", "x".into()),
            ("from", literal(Unit::Degrees, 10.)),
            ("to", literal(Unit::Degrees, -10.)),
            ("start", constant(0.)),
            ("end", constant(2.)),
        ],
    );
    graph.functions.insert(
        "root".into(),
        composite(ANGLE, vec![convert], &[("time", "convert", "value")]),
    );
    let p = compile(graph.clone());
    for (angle, time) in [(-30., 2.), (-5., 1.5), (10., 0.), (30., 0.)] {
        assert_eq!(
            p.sample("root", &x(angle)).unwrap()["time"].scalar(),
            Some(time)
        );
    }
    edit(&mut graph, "root").calls[0]
        .arguments
        .insert("to".into(), "x".into());
    let p = compile(graph.clone());
    assert_eq!(
        p.sample("root", &x(10.)).unwrap_err().code,
        "INVALID_FUNCTION_RANGE"
    );
    assert!(p.sample("root", &x(5.)).is_ok());
    edit(&mut graph, "root").calls[0]
        .arguments
        .insert("to".into(), literal(Unit::Degrees, 10.));
    assert_eq!(
        FunctionProgram::compile(Arc::new(graph)).unwrap_err().code,
        "INVALID_FUNCTION_RANGE"
    );
}

#[test]
fn arithmetic_checks_output_and_operand_domains() {
    let unit = Unit::Degrees;
    for (op, args, expected) in [
        (ScalarOp::Add { unit }, &[2., 3.][..], 5.),
        (ScalarOp::Subtract { unit }, &[2., 3.], -1.),
        (ScalarOp::Multiply { unit }, &[2., 3.], 6.),
        (ScalarOp::Min { unit }, &[2., 3.], 2.),
        (ScalarOp::Max { unit }, &[2., 3.], 3.),
        (ScalarOp::Clamp { unit }, &[4., 0., 3.], 3.),
        (ScalarOp::Constant { unit, value: -5. }, &[], -5.),
        (ScalarOp::Lerp { unit }, &[-f32::MAX, f32::MAX, 0.5], 0.),
        // An identity remap must keep a small rotation near the midpoint.
        (
            ScalarOp::Remap { input: unit, unit },
            &[0.00001, -180., 180., -180., 180.],
            0.00001,
        ),
    ] {
        let mut graph = FunctionGraph::default();
        graph
            .functions
            .insert("op".into(), FunctionDef::ScalarOp(op));
        let args = op
            .ports()
            .zip(args)
            .map(|((port, unit), x)| (port, literal(unit, *x)))
            .collect::<Vec<_>>();
        graph.functions.insert(
            "root".into(),
            composite(ANGLE, vec![op_call("op", &args)], &[("out", "op", "value")]),
        );
        assert_eq!(
            compile(graph).sample("root", &x(0.)).unwrap()["out"].value,
            SampleValue::Scalar {
                unit,
                value: expected
            }
        );
    }
    for op in [
        ScalarOp::Add { unit: Unit::Weight },
        ScalarOp::Multiply {
            unit: Unit::Seconds,
        },
        ScalarOp::Constant {
            unit: Unit::Weight,
            value: -1.,
        },
    ] {
        let mut graph = FunctionGraph::default();
        graph
            .functions
            .insert("bad".into(), FunctionDef::ScalarOp(op));
        assert!(FunctionProgram::compile(Arc::new(graph)).is_err());
    }
    assert_eq!(
        scalar::sample("overflow", ScalarOp::Add { unit }, |_| f32::MAX)
            .unwrap_err()
            .code,
        "NON_FINITE"
    );
    assert_eq!(
        scalar::sample("clamp", ScalarOp::Clamp { unit }, |i| [0., 5., -1.][i])
            .unwrap_err()
            .code,
        "INVALID_FUNCTION_RANGE"
    );
}

fn character() -> FunctionGraph {
    use crate::document::ExpressionBlend;
    let mut graph = smile();
    graph.functions.insert(
        "mix".into(),
        FunctionDef::ScalarOp(ScalarOp::Remap {
            input: Unit::Control,
            unit: Unit::Weight,
        }),
    );
    let weight = op_call(
        "mix",
        &[
            ("x", "drive".into()),
            ("from", literal(Unit::Control, 0.)),
            ("to", literal(Unit::Control, 1.)),
            ("start", literal(Unit::Weight, 0.)),
            ("end", literal(Unit::Weight, 1.)),
        ],
    );
    let response = op_call(
        "smile",
        &[
            ("x", "x".into()),
            (
                "strength",
                Argument::Output {
                    call_id: "mix".into(),
                    output_id: "value".into(),
                },
            ),
        ],
    );
    graph.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![response, weight],
            &[("eyes", "smile", "ratio"), ("cheeks", "smile", "lift")],
        ),
    );
    let mut actor = control_instance("eyes");
    actor.applications.clear();
    for id in ["drive", "eye", "cheek"] {
        edit(&mut graph, CHARACTER_INSTANCE).inputs.push(Input {
            id: id.into(),
            name: id.into(),
            domain: CONTROL,
        });
        actor.drivers.insert(id.into(), Driver::KeyedValue);
    }
    for (port, target, blend) in [
        ("eyes", "eye", ExpressionBlend::Multiply),
        ("cheeks", "cheek", ExpressionBlend::Overwrite),
    ] {
        actor.applications.push(Application {
            id: target.into(),
            output_id: port.into(),
            target: Target::Control {
                instance_id: CHARACTER_INSTANCE.into(),
                input_id: target.into(),
            },
            bone_weight: None,
            control: Some(ControlMix {
                blend,
                weight: literal(Unit::Weight, 1.),
            }),
        });
    }
    graph.instances.insert(CHARACTER_INSTANCE.into(), actor);
    graph
}

#[test]
fn one_occurrence_drives_two_controls_with_identical_retained_samples() {
    let program = compile(character());
    let mut work = ControlWorkspace::default();
    let mut frame = None;
    let ports = ["eyes".into(), "cheeks".into()];
    for (k, eye, expected, lift) in [
        (0., 0.5, 0.5, 0.),
        (0.5, 0.5, 0.4, 0.4),
        (1., 0.5, 0.3, 0.8),
        (1., 0., 0., 0.8),
    ] {
        let mut fast =
            Arguments::from([("x".into(), 0.8), ("eye".into(), eye), ("drive".into(), k)]);
        let mut detailed = fast.clone();
        work.advance(&program, &mut fast, &mut frame).unwrap();
        let trace = program.apply_controls(&mut detailed).unwrap();
        assert_eq!(fast, detailed);
        assert_eq!((fast["eye"], fast["cheek"]), (expected, lift));
        assert_eq!(trace.contributions.len(), 2);
        let current = frame.as_ref().unwrap();
        assert!(
            current.contributions.is_empty(),
            "unexpected full sampling fallback"
        );
        let retained = program.control_outputs(&fast, &ports, current).unwrap();
        assert_eq!(
            retained,
            program.control_outputs(&detailed, &ports, &trace).unwrap()
        );
        for (port, leaf) in [("eyes", "eye"), ("cheeks", "cheek")] {
            assert_eq!(retained[port].path, ["smile", leaf]);
            assert_eq!(retained[port].arguments["k"], k);
        }
    }
}

fn character_with_dynamic_eye_range() -> FunctionGraph {
    let mut graph = character();
    graph.functions.insert(
        "gain".into(),
        FunctionDef::ScalarOp(ScalarOp::Remap {
            input: Unit::Control,
            unit: Unit::Ratio,
        }),
    );
    let scope = edit(&mut graph, "smile");
    scope.calls[2] = op_call(
        "gain",
        &[
            ("x", "x".into()),
            ("from", literal(Unit::Control, 0.)),
            ("to", "x".into()),
            ("start", literal(Unit::Ratio, 1.)),
            ("end", literal(Unit::Ratio, 0.5)),
        ],
    );
    scope.calls[0].arguments.insert(
        "b".into(),
        Argument::Output {
            call_id: "gain".into(),
            output_id: "value".into(),
        },
    );
    graph
}

#[test]
fn dormant_reader_does_not_activate_an_unrequested_eye_branch() {
    let mut graph = character_with_dynamic_eye_range();
    graph
        .instances
        .get_mut(CHARACTER_INSTANCE)
        .unwrap()
        .applications
        .remove(0);
    graph.functions.insert(
        "unused".into(),
        FunctionDef::ScalarOp(ScalarOp::Max { unit: Unit::Ratio }),
    );
    let root = edit(&mut graph, CHARACTER_INSTANCE);
    root.outputs.remove(0);
    root.calls.push(op_call(
        "unused",
        &[
            (
                "a",
                Argument::Output {
                    call_id: "smile".into(),
                    output_id: "ratio".into(),
                },
            ),
            ("b", literal(Unit::Ratio, 0.)),
        ],
    ));
    // At x=0 the eye range is invalid, but only the cheek is consumed.
    let program = compile(graph);
    let mut detailed = x(0.);
    let mut fast = detailed.clone();
    let trace = program.apply_controls(&mut detailed).unwrap();
    assert_eq!(trace.contributions.len(), 1);
    assert_eq!(trace.contributions[0].parameter, "cheek");
    ControlWorkspace::default()
        .advance(&program, &mut fast, &mut None)
        .unwrap();
    assert_eq!(fast, detailed);
}

#[test]
fn prepared_outputs_match_demand_and_nested_errors() {
    let p = compile(character_with_dynamic_eye_range());
    let plan = ScalarPlan::compile(&p, CHARACTER_INSTANCE, &["cheeks"], &[]).unwrap();
    let both = ScalarPlan::compile(&p, CHARACTER_INSTANCE, &["eyes", "cheeks"], &[]).unwrap();
    let mut args = x(0.);
    args.extend([
        ("drive".into(), 0.5),
        ("cheek".into(), 0.),
        ("eye".into(), 0.),
    ]);
    let expected = p
        .sample_outputs(CHARACTER_INSTANCE, &args, &["cheeks"])
        .unwrap();
    assert_eq!(
        plan.sample(&p, CHARACTER_INSTANCE, &args).unwrap(),
        [expected["cheeks"].scalar()]
    );
    for x in [0., 0.8, 1., f32::NAN] {
        args.insert("x".into(), x);
        let actual = both.sample(&p, CHARACTER_INSTANCE, &args);
        match p.sample_outputs(CHARACTER_INSTANCE, &args, &["eyes", "cheeks"]) {
            Ok(out) => assert_eq!(
                actual.unwrap(),
                [out["eyes"].scalar(), out["cheeks"].scalar()]
            ),
            Err(error) => {
                let got = actual.unwrap_err();
                assert_eq!((got.code, got.message), (error.code, error.message));
            }
        }
    }
}

#[test]
fn dynamic_range_failure_preserves_publication_and_reports_nested_path() {
    let program = compile(character_with_dynamic_eye_range());
    let mut work = ControlWorkspace::default();
    let mut frame = None;
    work.advance(&program, &mut x(1.), &mut frame).unwrap();
    let prior = frame.clone().unwrap();
    let mut inputs = x(0.);
    let compact = work.advance(&program, &mut inputs, &mut frame).unwrap_err();
    assert_eq!(inputs, x(0.));
    let detailed = program.apply_controls(&mut inputs).unwrap_err();
    assert_eq!(inputs, x(0.));
    assert_eq!(compact.code, "INVALID_FUNCTION_RANGE");
    assert_eq!(compact.message, "smile/gain/from/to");
    assert_eq!(compact.message, detailed.message);
    assert!(Arc::ptr_eq(&prior, frame.as_ref().unwrap()));
    work.advance(&program, &mut x(0.8), &mut frame).unwrap();
}

fn weighted_grid() -> FunctionGraph {
    use crate::BindingSample;
    let mut graph = character();
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let axis = |n: u128| GridAxis {
        id: id(n),
        unassigned: false,
        samples: vec![
            BindingSample {
                id: id(n + 1),
                value: 0.25,
            },
            BindingSample {
                id: id(n + 2),
                value: 0.75,
            },
        ],
    };
    let (x, y) = (axis(20), axis(10));
    let cells = [0., 0.2, 0.6, 0.8]
        .into_iter()
        .enumerate()
        .map(|(i, value)| ScalarCell {
            samples: vec![x.samples[i % 2].id.clone(), y.samples[i / 2].id.clone()],
            value,
        })
        .collect();
    let root = edit(&mut graph, CHARACTER_INSTANCE);
    root.calls.push(op_call(
        "table",
        &[(&x.id, "AngleX".into()), (&y.id, "AngleY".into())],
    ));
    root.outputs.push(Export {
        id: "intensity".into(),
        call_id: "table".into(),
        output_id: ScalarGrid::OUTPUT.into(),
    });
    for key in ["AngleX", "AngleY"] {
        root.inputs.push(Input {
            id: key.into(),
            name: key.into(),
            domain: CONTROL,
        });
    }
    let instance = graph.instances.get_mut(CHARACTER_INSTANCE).unwrap();
    for key in ["AngleX", "AngleY"] {
        instance.drivers.insert(key.into(), Driver::KeyedValue);
    }
    instance.applications[0].control.as_mut().unwrap().weight = Argument::Output {
        call_id: "table".into(),
        output_id: ScalarGrid::OUTPUT.into(),
    };
    graph.functions.insert(
        "table".into(),
        FunctionDef::ScalarGrid(ScalarGrid {
            unit: Unit::Weight,
            table: Grid {
                axes: vec![x, y],
                rows: cells,
            },
        }),
    );
    graph
}

#[test]
fn scalar_grid_controls_one_weight_in_range_and_keeps_other_applications_active() {
    let program = compile(weighted_grid());
    let mut work = ControlWorkspace::default();
    let mut frame = None;
    for (x, y, expected) in [
        (0.25, 0.25, Some(0.)),
        (0.75, 0.25, Some(0.2)),
        (0.25, 0.75, Some(0.6)),
        (0.75, 0.75, Some(0.8)),
        (0.5, 0.5, Some(0.4)),
        (0., 0.5, None),
        (0.5, 1., None),
    ] {
        let mut detailed = Arguments::from([
            ("AngleX".into(), x),
            ("AngleY".into(), y),
            ("drive".into(), 1.),
            ("x".into(), 0.8),
            ("eye".into(), 0.5),
            ("cheek".into(), 0.),
        ]);
        let mut fast = detailed.clone();
        assert_eq!(
            program.sample(CHARACTER_INSTANCE, &detailed).unwrap()["intensity"].scalar(),
            expected
        );
        let trace = program.apply_controls(&mut detailed).unwrap();
        work.advance(&program, &mut fast, &mut frame).unwrap();
        assert!(frame.as_ref().unwrap().contributions.is_empty());
        assert_eq!(fast, detailed);
        assert_eq!(
            trace
                .contributions
                .iter()
                .find(|r| r.application == "eye")
                .unwrap()
                .weight,
            expected
        );
        assert!((fast["eye"] - (0.5 - 0.2 * expected.unwrap_or(0.))).abs() < 1e-6);
        assert_eq!(fast["cheek"], 0.8);
    }
}

#[test]
fn scalar_grid_rejects_invalid_cells_and_units_before_sampling() {
    for (code, change) in [
        (
            "INVALID_GRID_VALUE",
            (|g: &mut ScalarGrid| g.table.rows[0].value = 1.01) as fn(&mut ScalarGrid),
        ),
        ("INVALID_GRID_VALUE", |g| g.table.rows[0].value = f32::NAN),
        ("INVALID_LENGTH", |g| {
            g.table.rows.pop();
        }),
        ("INVALID_KEY_COMBINATION", |g| g.table.rows.swap(1, 2)),
        // Seconds is a legal grid unit but cannot drive a control weight.
        ("INVALID_CONTROL_WEIGHT", |g| g.unit = Unit::Seconds),
        ("INVALID_GRID_VALUE", |g| {
            g.unit = Unit::Seconds;
            g.table.rows[0].value = -1.;
        }),
    ] {
        let mut graph = weighted_grid();
        let Some(FunctionDef::ScalarGrid(grid)) = graph.functions.get_mut("table") else {
            unreachable!()
        };
        change(grid);
        assert_eq!(
            FunctionProgram::compile(Arc::new(graph)).unwrap_err().code,
            code
        );
    }
}

#[test]
fn bone_stage_consumes_both_retained_ports_without_reinvocation() {
    use crate::function::program::counters::INVOCATIONS;
    let mut g = character();
    g.functions.insert(
        "eye".into(),
        FunctionDef::ScalarOp(ScalarOp::Lerp {
            unit: Unit::Degrees,
        }),
    );
    let eye = &mut edit(&mut g, "smile").calls[0];
    eye.arguments.insert("a".into(), literal(Unit::Degrees, 0.));
    // Only the bone output needs this extra producer. It must not split
    // the shared invocation or move the read of drive past physics.
    eye.arguments.insert("b".into(), "end".into());
    edit(&mut g, "smile").inputs.push(Input {
        id: "end".into(),
        name: "End".into(),
        domain: Domain::Value {
            unit: Unit::Degrees,
        },
    });
    g.functions.insert(
        "twenty".into(),
        FunctionDef::ScalarOp(ScalarOp::Constant {
            unit: Unit::Degrees,
            value: 20.,
        }),
    );
    let root = edit(&mut g, CHARACTER_INSTANCE);
    root.calls[0].arguments.insert(
        "end".into(),
        Argument::Output {
            call_id: "twenty".into(),
            output_id: "value".into(),
        },
    );
    root.calls.push(op_call("twenty", &[]));
    let app = &mut g
        .instances
        .get_mut(CHARACTER_INSTANCE)
        .unwrap()
        .applications[0];
    app.control = None;
    app.bone_weight = Some(Argument::Output {
        call_id: "mix".into(),
        output_id: "value".into(),
    });
    app.target = Target::Timeline {
        channel: TimelineTarget::Scalar {
            target: "head".into(),
            channel: crate::skeleton::Channel::Bone(crate::skeleton::BoneChannel::Rotation),
        },
    };
    let p = compile(g);
    let mut args = Arguments::from([("x".into(), 0.5), ("drive".into(), 0.5)]);
    let mut fast = args.clone();
    let mut compact = None;
    ControlWorkspace::default()
        .advance(&p, &mut fast, &mut compact)
        .unwrap();
    INVOCATIONS.set(0);
    let detailed = p.apply_controls(&mut args).unwrap();
    assert_eq!(
        INVOCATIONS.get(),
        5,
        "twenty, mix, smile, eye and cheek each run once"
    );
    let app = &p.instances()[CHARACTER_INSTANCE].applications[0];
    // Unretained bone outputs can use fixed slots, including the local
    // weight producer. Each call must read the current inputs.
    for drive in [0.25, 0.5, 1.] {
        args.insert("drive".into(), drive);
        INVOCATIONS.set(0);
        let rows = p.sample_bone_applications(&args, vec![app], None).unwrap();
        assert_eq!((rows[0].1, rows[0].2), (Some(20. * drive), Some(drive)));
        assert_eq!(INVOCATIONS.get(), 0);
    }
    let repeated = p
        .sample_bone_applications(&args, vec![app, app], None)
        .unwrap();
    assert_eq!(repeated[0], repeated[1]);
    args.insert("drive".into(), 0.);
    for f in [compact.as_ref().unwrap(), &detailed] {
        INVOCATIONS.set(0);
        let rows = p
            .sample_bone_applications(&args, vec![app], Some(f))
            .unwrap();
        assert_eq!((rows[0].1, rows[0].2), (Some(10.), Some(0.5)));
        assert_eq!(INVOCATIONS.get(), 0);
    }
}
