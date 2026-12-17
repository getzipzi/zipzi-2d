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
    let values = compile(g)
        .sample(
            "smile",
            &Arguments::from([("strength".into(), 0.), ("x".into(), 0.8)]),
        )
        .unwrap();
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
