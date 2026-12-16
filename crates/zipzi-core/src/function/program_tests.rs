use super::*;
use crate::document::{MotionCurve, MotionKey, MotionSegment};
use std::sync::Arc;

const SECOND: Domain = Domain::Seconds {
    duration: 2.,
    fps: 30.,
    restricted_beziers: false,
};
const SHORT: Domain = Domain::Seconds {
    duration: 1. / 3.,
    fps: 30.,
    restricted_beziers: false,
};
const ANGLE: Domain = Domain::Degrees(ControlDomain {
    minimum: -30.,
    maximum: 30.,
    default_value: 0.,
    decimal_places: 2,
    repeat: false,
});

fn curve(domain: Domain, output: Unit, values: &[(f32, f32)]) -> FunctionDef {
    let mut keys = values
        .iter()
        .enumerate()
        .map(|(i, &(time, value))| MotionKey {
            id: format!("key{i}"),
            time,
            value,
        });
    FunctionDef::Curve(Curve {
        input_id: "x".into(),
        output_id: "y".into(),
        initial: keys.next().unwrap(),
        segments: Arc::new(
            keys.map(|end| MotionSegment::new(end, MotionCurve::Linear {}))
                .collect(),
        ),
        signature: Some(CurveSignature { domain, output }),
    })
}
fn call(id: &str, target: &str, arg: Argument) -> Call {
    Call {
        id: id.into(),
        function_id: target.into(),
        arguments: BTreeMap::from([("x".into(), arg)]),
        weights: None,
    }
}
fn output(call: &str) -> Argument {
    Argument::Output {
        call_id: call.into(),
        output_id: "y".into(),
    }
}
fn constant(value: f32) -> Argument {
    Argument::Constant {
        unit: Unit::Seconds,
        value,
    }
}
fn composite(axis: Domain, calls: Vec<Call>, outputs: &[(&str, &str, &str)]) -> FunctionDef {
    FunctionDef::Composite(Composite {
        inputs: vec![Input {
            id: "x".into(),
            name: "Axis".into(),
            domain: axis,
        }],
        calls,
        outputs: outputs
            .iter()
            .map(|&(id, call, port)| Export {
                id: id.into(),
                call_id: call.into(),
                output_id: port.into(),
            })
            .collect(),
    })
}
fn graph() -> FunctionGraph {
    let mut g = FunctionGraph::default();
    let t = |n: f32| n / 30.;
    for (id, def) in [
        (
            "open",
            curve(SHORT, Unit::Control, &[(0., 1.), (t(10.), 0.)]),
        ),
        (
            "lid",
            curve(SHORT, Unit::Degrees, &[(0., 0.), (t(10.), 18.)]),
        ),
        (
            "Blink",
            composite(
                SHORT,
                vec![
                    call("eye", "open", "x".into()),
                    call("rotate", "lid", "x".into()),
                ],
                &[("open", "eye", "y"), ("lid", "rotate", "y")],
            ),
        ),
        (
            "double",
            curve(
                SECOND,
                Unit::Seconds,
                &[
                    (t(20.), 0.),
                    (t(30.), t(10.)),
                    (t(40.), 0.),
                    (t(44.), 0.),
                    (t(48.), t(10.)),
                    (t(52.), 0.),
                ],
            ),
        ),
        ("remap", curve(SECOND, Unit::Seconds, &[(0., 2.), (2., 0.)])),
        (
            "Happy",
            composite(
                SECOND,
                vec![
                    call("blink", "Blink", output("pace")),
                    call("pace", "double", "x".into()),
                ],
                &[("open", "blink", "open"), ("lid", "blink", "lid")],
            ),
        ),
        (
            "Performance",
            composite(
                SECOND,
                vec![
                    call("happy", "Happy", output("reverse")),
                    call("reverse", "remap", "x".into()),
                ],
                &[("lid", "happy", "lid"), ("open", "happy", "open")],
            ),
        ),
        (
            "Pair",
            composite(
                SECOND,
                vec![
                    call("a", "Blink", constant(0.)),
                    call("b", "Blink", constant(t(10.))),
                ],
                &[
                    ("a", "a", "open"),
                    ("b", "b", "open"),
                    ("second", "b", "lid"),
                ],
            ),
        ),
    ] {
        g.functions.insert(id.into(), def);
    }
    g
}
fn x(value: f32) -> Arguments {
    Arguments::from([("x".to_owned(), value)])
}
fn edit<'a>(g: &'a mut FunctionGraph, id: &str) -> &'a mut Composite {
    let FunctionDef::Composite(c) = g.functions.get_mut(id).unwrap() else {
        panic!()
    };
    c
}
fn compile(g: FunctionGraph) -> FunctionProgram {
    FunctionProgram::compile(Arc::new(g)).unwrap()
}

#[test]
fn multiple_outputs_reverse_hold_same_frame_and_isolated_edit() {
    let mut g = graph();
    let p = compile(g.clone());
    for (frame, closed) in [
        (20., false),
        (30., true),
        (40., false),
        (44., false),
        (48., true),
        (52., false),
    ] {
        let outputs = p.sample("Happy", &x(frame / 30.)).unwrap();
        assert_eq!(outputs["open"].scalar(), Some(if closed { 0. } else { 1. }));
        assert_eq!(outputs["lid"].scalar(), Some(if closed { 18. } else { 0. }));
        assert_eq!(outputs["lid"].path, ["blink", "rotate"]);
    }
    let outputs = p.sample("Pair", &x(1.)).unwrap();
    assert_eq!(outputs["a"].scalar(), Some(1.));
    assert_eq!(outputs["b"].scalar(), Some(0.));
    assert_eq!(outputs["second"].scalar(), Some(18.));
    let pose = p.sample_outputs("Performance", &x(1.), &["lid"]).unwrap();
    assert_eq!(pose.len(), 1);
    assert_eq!(pose["lid"].path, ["happy", "blink", "rotate"]);
    let path = ["happy".into(), "blink".into()];
    assert_eq!(p.definition_at("Performance", &path).unwrap(), "Blink");
    assert_eq!(
        p.arguments_at("Performance", &x(1.), &path).unwrap(),
        x(1. / 3.)
    );
    let preview = p
        .sample_in_context("Performance", &x(1.), &["lid"], &path, &x(1. / 6.))
        .unwrap();
    assert_eq!(preview["lid"].scalar(), Some(9.));
    assert_eq!(
        p.sample("Performance", &x(1.)).unwrap()["lid"].scalar(),
        Some(18.)
    );
    assert!(p
        .arguments_at("Performance", &x(1.), &["blink".into()])
        .is_err());
    assert!(p.sample("Happy", &Arguments::new()).is_err());
    let FunctionDef::Curve(c) = g.functions.get_mut("double").unwrap() else {
        unreachable!()
    };
    Arc::make_mut(&mut c.segments)[3].end.value = 5. / 30.;
    let edited = compile(g);
    let pose = edited.sample("Happy", &x(48. / 30.)).unwrap();
    assert_eq!(pose["open"].scalar(), Some(0.5));
    assert_eq!(pose["lid"].scalar(), Some(9.));
    assert_eq!(
        edited.sample("Happy", &x(1.)).unwrap()["open"].scalar(),
        Some(0.)
    );
    assert_eq!(
        p.sample("Happy", &x(48. / 30.)).unwrap()["open"].scalar(),
        Some(0.)
    );
}

#[test]
fn negative_nonuniform_axis_and_output_routing_through_a_sibling() {
    let mut g = graph();
    g.functions.insert(
        "left".into(),
        curve(ANGLE, Unit::Degrees, &[(-30., -5.), (0., 0.), (30., 5.)]),
    );
    g.functions.insert(
        "right".into(),
        curve(ANGLE, Unit::Degrees, &[(-30., -10.), (10., 10.)]),
    );
    g.functions.insert(
        "Turn".into(),
        composite(
            ANGLE,
            vec![
                call("l", "left", "x".into()),
                call("r", "right", "x".into()),
            ],
            &[("left", "l", "y"), ("right", "r", "y")],
        ),
    );
    g.functions.insert(
        "Follow".into(),
        composite(
            SHORT,
            vec![
                call(
                    "turn",
                    "Turn",
                    Argument::Output {
                        call_id: "b".into(),
                        output_id: "lid".into(),
                    },
                ),
                call("b", "Blink", "x".into()),
            ],
            &[("ear", "turn", "right"), ("eye", "b", "open")],
        ),
    );
    let p = compile(g);
    let pose = p.sample("Turn", &x(-10.)).unwrap();
    assert_eq!(pose["right"].scalar(), Some(0.));
    assert!((pose["left"].scalar().unwrap() + 5. / 3.).abs() < 1e-5);
    let pose = p.sample("Follow", &x(1. / 6.)).unwrap();
    assert_eq!(pose["ear"].scalar(), Some(9.5));
    assert_eq!(pose["eye"].scalar(), Some(0.5));
}

#[test]
fn bad_graphs_report_the_offending_call_even_when_unused() {
    fn fails(code: &str, path: &str, modify: impl FnOnce(&mut FunctionGraph)) {
        let mut g = graph();
        modify(&mut g);
        let e = FunctionProgram::compile(Arc::new(g)).unwrap_err();
        assert_eq!(e.code, code, "{e:?}");
        assert!(e.message.contains(path), "{e:?}");
    }
    fails("INCOMPATIBLE_FUNCTION_INPUT", "Happy/blink", |g| {
        let FunctionDef::Curve(c) = g.functions.get_mut("double").unwrap() else {
            unreachable!()
        };
        c.signature.as_mut().unwrap().output = Unit::Degrees;
    });
    fails("MISSING_FUNCTION_INPUT", "Happy/blink", |g| {
        edit(g, "Happy").calls[0].arguments.clear()
    });
    fails("MISSING_FUNCTION_CALL", "Happy/blink", |g| {
        edit(g, "Happy").calls[0] = call("blink", "Blink", output("absent"))
    });
    fails("MISSING_FUNCTION_OUTPUT", "Happy/blink", |g| {
        edit(g, "Happy").calls[0] = call(
            "blink",
            "Blink",
            Argument::Output {
                call_id: "pace".into(),
                output_id: "internal".into(),
            },
        )
    });
    for v in [f32::NAN, 1., -1.] {
        fails("INVALID_FUNCTION_CONSTANT", "Pair/a", |g| {
            edit(g, "Pair").calls[0] = call("a", "Blink", constant(v))
        });
    }
    fails("FUNCTION_CYCLE", "Happy/blink", |g| {
        edit(g, "Happy").calls[0].function_id = "Performance".into()
    });
    fails("FUNCTION_OUTPUT_CYCLE", "blink", |g| {
        edit(g, "Happy").calls[1] = call("pace", "double", output("blink"))
    });
    for (count, fanout) in [(MAX_CALL_DEPTH + 1, 1), (18, 2)] {
        fails("FUNCTION_BUDGET", "group", |g| {
            let mut target = String::from("Blink");
            for i in 0..count {
                let def = composite(
                    SHORT,
                    (0..fanout)
                        .map(|j| call(&format!("call{j}"), &target, "x".into()))
                        .collect(),
                    &[],
                );
                target = format!("group{i}");
                g.functions.insert(target.clone(), def);
            }
        });
    }
}

#[test]
fn ordinary_numeric_updates_keep_the_call_schedule_and_do_not_mutate_old_samples() {
    let first = compile(graph());
    assert_eq!(
        first.scalar_outputs("Blink"),
        [("open", Unit::Control), ("lid", Unit::Degrees)]
    );
    assert_eq!(first.scalar_outputs("lid"), [("y", Unit::Degrees)]);
    let mut before = first.definition("lid").unwrap().clone();
    let FunctionDef::Curve(lid) = &mut before else {
        unreachable!()
    };
    Arc::make_mut(&mut lid.segments)[0].end.value = 24.;
    let second = first
        .with_numeric_edits(BTreeMap::from([("lid".into(), before.clone())]))
        .unwrap();
    let third = second
        .with_numeric_edits(BTreeMap::from([("open".into(), curve_at_half())]))
        .unwrap();
    assert_eq!(
        first.sample("Happy", &x(1.)).unwrap()["lid"].scalar(),
        Some(18.)
    );
    assert_eq!(
        second.sample("Happy", &x(1.)).unwrap()["lid"].scalar(),
        Some(24.)
    );
    assert_eq!(
        third.sample("Happy", &x(1.)).unwrap()["open"].scalar(),
        Some(0.5)
    );
    assert_eq!(
        third.sample("Happy", &x(1.)).unwrap()["lid"].scalar(),
        Some(24.)
    );
    assert_eq!(&third.graph().functions["lid"], &before);
    assert!(first.same_output(&second, "Happy", "open", None));
    assert!(!first.same_output(&second, "Happy", "lid", None));
    assert!(second.same_output(&third, "Happy", "lid", None));
    assert_eq!(third.instances(), first.instances());

    fn curve_at_half() -> FunctionDef {
        curve(SHORT, Unit::Control, &[(0., 1.), (10. / 30., 0.5)])
    }
}
