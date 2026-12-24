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
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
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
    fails("INVALID_MOTION_CURVE", "key1", |g| {
        let FunctionDef::Curve(c) = g.functions.get_mut("double").unwrap() else {
            unreachable!()
        };
        Arc::make_mut(&mut c.segments)[0].curve = MotionCurve::Sampled {
            interior: vec![crate::document::MotionPoint {
                time: 0.25,
                value: 0.5,
            }],
            stepped: false,
        };
    });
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

fn blink_product() -> FunctionGraph {
    let mut g = FunctionGraph::default();
    g.functions.insert(
        "timer".into(),
        FunctionDef::AutoEyeBlink(AutoEyeBlinkDef::STANDARD),
    );
    g.functions
        .insert("mix".into(), FunctionDef::Mapping(ScalarMapping::EyeBlink));
    g.functions.insert(
        "fixed".into(),
        FunctionDef::Constant(Constant {
            unit: Unit::Control,
            value: 0.8,
        }),
    );
    let make = |id: &str, def: &str| Call {
        id: id.into(),
        function_id: def.into(),
        ..Default::default()
    };
    let mut product = make("product", "mix");
    product.arguments.insert(
        "base".into(),
        Argument::Constant {
            unit: Unit::Control,
            value: 0.8,
        },
    );
    product.arguments.insert(
        "effect".into(),
        Argument::Output {
            call_id: "blink".into(),
            output_id: "value".into(),
        },
    );
    let calls = vec![make("blink", "timer"), product, make("plain", "fixed")];
    let outputs = calls
        .iter()
        .map(|c| Export {
            id: c.id.clone(),
            call_id: c.id.clone(),
            output_id: "value".into(),
        })
        .collect();
    g.functions.insert(
        "root".into(),
        FunctionDef::Composite(Composite {
            calls,
            outputs,
            ..Default::default()
        }),
    );

    g
}

#[test]
fn session_requirement_follows_sibling_output() {
    let p = compile(blink_product());
    let sample = |ids: &[&str]| p.sample_outputs("root", &Arguments::new(), ids);
    assert!(p.requires_session("root", "blink"));
    assert_eq!(
        p.check_solver_function("root").unwrap_err().code,
        "INVALID_SOLVER_FUNCTION"
    );
    assert!(!p.requires_session("root", "plain"));
    assert_eq!(sample(&["plain"]).unwrap()["plain"].scalar(), Some(0.8));
    for ids in [&["blink"][..], &["product"], &["plain", "product"]] {
        assert_eq!(sample(ids).unwrap_err().code, "FUNCTION_SESSION_REQUIRED");
    }
    assert!(p.requires_session("root", "product"));
}

#[test]
fn session_diagnostics_follow_arguments_without_changing_the_export_owner() {
    let mut g = blink_product();
    edit(&mut g, "root").outputs.remove(0); // timer has no public export
    for (parent, child) in [("middle", "root"), ("outer", "middle")] {
        g.functions.insert(
            parent.into(),
            FunctionDef::Composite(Composite {
                calls: vec![Call {
                    id: "child".into(),
                    function_id: child.into(),
                    ..Default::default()
                }],
                outputs: ["product", "plain"]
                    .map(|id| Export {
                        id: id.into(),
                        call_id: "child".into(),
                        output_id: id.into(),
                    })
                    .into(),
                ..Default::default()
            }),
        );
    }
    let mut messages = vec![];
    for _ in 0..2 {
        let p = compile(g.clone());
        assert!(p.requires_session("outer", "product"));
        assert!(!p.requires_session("outer", "plain"));
        assert_eq!(
            p.output_path("outer", "product").unwrap(),
            ["child", "child", "product"]
        );
        assert_eq!(
            p.sampleable_scalar_outputs("outer", "child"),
            [("plain", Unit::Control)]
        );
        assert_eq!(
            p.sample_outputs("outer", &Arguments::new(), &["plain"])
                .unwrap()["plain"]
                .scalar(),
            Some(0.8)
        );
        let err = p.sample("outer", &Arguments::new()).unwrap_err();
        assert!(
            err.message.contains("product.effect ← blink.value"),
            "{err:?}"
        );
        assert!(err.message.contains("AutoEyeBlink"));
        messages.push(err.message);
        assert_eq!(
            p.arguments_at("root", &Arguments::new(), &["blink".into()])
                .unwrap(),
            Arguments::new()
        );
        for err in [
            p.arguments_at("root", &Arguments::new(), &["product".into()])
                .unwrap_err(),
            p.sample_in_context(
                "root",
                &Arguments::new(),
                &["plain"],
                &["product".into()],
                &Arguments::new(),
            )
            .unwrap_err(),
        ] {
            assert_eq!(err.code, "FUNCTION_SESSION_REQUIRED");
            assert!(err.message.contains("product.effect ← blink.value"));
        }
        assert_eq!(
            p.sample_outputs("root", &Arguments::new(), &["product", "missing"])
                .unwrap_err()
                .code,
            "MISSING_FUNCTION_OUTPUT"
        );
        edit(&mut g, "root").calls.reverse();
    }
    assert_eq!(messages[0], messages[1]);
}

const CONTROL: Domain = Domain::Control(ControlDomain {
    minimum: 0.,
    maximum: 1.,
    default_value: 0.,
    decimal_places: 2,
    repeat: false,
});

fn control_instance(port: &str) -> Instance {
    Instance {
        mix_modes: Default::default(),
        function_id: CHARACTER_INSTANCE.into(),
        drivers: BTreeMap::from([("x".into(), Driver::KeyedValue)]),
        applications: vec![Application {
            id: "apply".into(),
            output_id: port.into(),
            target: Target::parameter("x".into(), crate::document::ExpressionBlend::Overwrite),
            weight: None,
        }],
    }
}

#[test]
fn requirements_are_per_occurrence_and_control_weights_belong_to_the_application() {
    let mut g = blink_product();
    edit(&mut g, "root").inputs.push(Input {
        id: "x".into(),
        name: "x".into(),
        domain: CONTROL,
    });
    g.functions
        .insert("weight".into(), curve(CONTROL, Unit::Weight, &[(0., 1.)]));
    let timer = || Argument::Output {
        call_id: "clock".into(),
        output_id: "value".into(),
    };
    g.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![
                call("dependent", "root", timer()),
                call(
                    "independent",
                    "root",
                    Argument::Constant {
                        unit: Unit::Control,
                        value: 1.,
                    },
                ),
                call("w", "weight", timer()),
                Call {
                    id: "clock".into(),
                    function_id: "timer".into(),
                    ..Default::default()
                },
            ],
            &[
                ("blocked", "dependent", "plain"),
                ("ok", "independent", "plain"),
                ("other", "independent", "product"),
            ],
        ),
    );
    let p = compile(g.clone());
    assert!(p.requires_session(CHARACTER_INSTANCE, "blocked"));
    assert!(!p.requires_session(CHARACTER_INSTANCE, "ok"));
    assert!(p.requires_session(CHARACTER_INSTANCE, "other"));
    assert!(p
        .sampleable_scalar_outputs(CHARACTER_INSTANCE, "dependent")
        .is_empty());
    let actor = control_instance("ok");
    g.instances.insert(CHARACTER_INSTANCE.into(), actor.clone());
    let p = compile(g.clone());
    let mut args = x(0.);
    let frame = p.apply_controls(&mut args).unwrap();
    assert_eq!(args, x(0.8));
    assert_eq!(
        p.control_outputs(&args, &["other".into()], &frame)
            .unwrap_err()
            .code,
        "FUNCTION_SESSION_REQUIRED"
    );
    assert!(p
        .preview_control_call(&mut args, &["independent".into()], &x(0.))
        .is_ok());
    for port in ["blocked", "other"] {
        g.instances
            .insert(CHARACTER_INSTANCE.into(), control_instance(port));
        assert_eq!(
            FunctionProgram::compile(Arc::new(g.clone()))
                .unwrap_err()
                .code,
            "FUNCTION_SESSION_REQUIRED"
        );
    }
    let mut weighted = actor;
    weighted.applications[0].weight = Some(output("w"));
    g.instances.insert(CHARACTER_INSTANCE.into(), weighted);
    let err = FunctionProgram::compile(Arc::new(g)).unwrap_err();
    assert_eq!(err.code, "FUNCTION_SESSION_REQUIRED");
    assert!(
        err.message.contains("apply.weight") && err.message.contains("w.x ← clock.value"),
        "{err:?}"
    );
}

#[test]
fn workspace_retries_without_overwriting_the_last_frame_and_rejects_stale_results() {
    let mut g = FunctionGraph::default();
    let value = |v| curve(CONTROL, Unit::Control, &[(0., v)]);
    g.functions.insert("leaf".into(), value(0.2));
    g.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![call(
                "c",
                "leaf",
                Argument::Constant {
                    unit: Unit::Control,
                    value: 0.5,
                },
            )],
            &[("ok", "c", "y")],
        ),
    );
    g.instances
        .insert(CHARACTER_INSTANCE.into(), control_instance("ok"));
    let p = compile(g);
    let mut work = ControlWorkspace::default();
    let mut frame = None;
    let mut inputs = x(0.);
    work.advance(&p, &mut inputs, &mut frame).unwrap();
    let prior = frame.clone().unwrap();
    assert_eq!(inputs, x(0.2));
    let edited = p
        .with_numeric_edits(BTreeMap::from([("leaf".into(), value(0.7))]))
        .unwrap();
    let ports = ["ok".into()];
    assert_eq!(
        edited
            .control_outputs(&inputs, &ports, &prior)
            .unwrap_err()
            .code,
        "STALE_CONTROL_FRAME"
    );
    assert_eq!(
        work.advance(&edited, &mut x(f32::NAN), &mut frame)
            .unwrap_err()
            .code,
        "NON_FINITE"
    );
    assert!(Arc::ptr_eq(frame.as_ref().unwrap(), &prior));
    work.advance(&edited, &mut inputs, &mut frame).unwrap();
    assert_eq!(inputs, x(0.7));
    assert_eq!(
        edited
            .control_outputs(&inputs, &ports, frame.as_ref().unwrap())
            .unwrap()["ok"]
            .scalar(),
        Some(0.7)
    );
    assert_eq!(
        p.control_outputs(&inputs, &ports, &prior).unwrap()["ok"].scalar(),
        Some(0.2)
    );
    work.advance(&compile(graph()), &mut Arguments::new(), &mut frame)
        .unwrap();
    assert!(frame.is_none());
}

#[test]
fn inactive_composite_preserves_the_unconverted_argument_prefix() {
    let mut g = FunctionGraph::default();
    g.functions.insert(
        "high".into(),
        FunctionDef::Constant(Constant {
            unit: Unit::Control,
            value: 2.,
        }),
    );
    g.functions.insert(
        "later".into(),
        FunctionDef::Curve(Curve {
            before_first: BeforeFirst::Inactive,
            input_id: "t".into(),
            output_id: "value".into(),
            signature: None,
            initial: crate::document::MotionKey {
                id: "first".into(),
                time: 1.,
                value: 0.5,
            },
            segments: Default::default(),
        }),
    );
    g.functions.insert(
        "leaf".into(),
        curve(CONTROL, Unit::Control, &[(0., 0.), (1., 1.)]),
    );
    g.functions.insert(
        "nested".into(),
        composite(
            CONTROL,
            vec![call("c", "leaf", "x".into())],
            &[("y", "c", "y")],
        ),
    );
    edit(&mut g, "nested").inputs.push(Input {
        id: "z".into(),
        name: "Z".into(),
        domain: CONTROL,
    });
    let mut nested = call(
        "outer",
        "nested",
        Argument::Output {
            call_id: "high".into(),
            output_id: "value".into(),
        },
    );
    nested.arguments.insert(
        "z".into(),
        Argument::Output {
            call_id: "later".into(),
            output_id: Timeline::OUTPUT.into(),
        },
    );
    g.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![
                Call {
                    id: "high".into(),
                    function_id: "high".into(),
                    ..Default::default()
                },
                Call {
                    id: "later".into(),
                    function_id: "later".into(),
                    arguments: [(Timeline::INPUT.into(), constant(0.))].into(),
                    ..Default::default()
                },
                nested,
            ],
            &[("ok", "outer", "y")],
        ),
    );
    g.instances
        .insert(CHARACTER_INSTANCE.into(), control_instance("ok"));
    let p = compile(g);
    let mut inputs = x(0.25);
    let reference = p.apply_controls(&mut inputs).unwrap();
    let mut frame = None;
    ControlWorkspace::default()
        .advance(&p, &mut inputs, &mut frame)
        .unwrap();
    assert_eq!(inputs, x(0.25));
    let ports = ["ok".into()];
    let detailed = p.control_outputs(&inputs, &ports, &reference).unwrap();
    assert_eq!(detailed["ok"].arguments, x(2.));
    assert_eq!(detailed["ok"].value, SampleValue::Inactive);
    assert_eq!(
        p.control_outputs(&inputs, &ports, frame.as_ref().unwrap())
            .unwrap(),
        detailed
    );
}

#[test]
fn pure_curve_does_not_sample_an_independent_pose_or_spring() {
    use crate::skeleton::{ConstraintKind, PhysicsConfig};
    let mut g = FunctionGraph::default();
    let mut body = Composite::default();
    for (id, solver) in [
        (
            "ik",
            ConstraintKind::Ik {
                scale_y: Default::default(),
            },
        ),
        (
            "spring",
            ConstraintKind::Physics(PhysicsConfig {
                translation: [1., 1.],
                rotate: 0.,
                shear: 0.,
                scale: 0.,
                scale_y: Default::default(),
                limit: 1.,
                fps: 60.,
                reference_scale: 1.,
            }),
        ),
    ] {
        g.functions.insert(
            id.into(),
            FunctionDef::RigSolver(Arc::new(RigSolverDef {
                solver,
                legacy_spine_42: false,
            })),
        );
        body.calls.push(Call {
            id: id.into(),
            function_id: id.into(),
            ..Default::default()
        });
        body.outputs.push(Export {
            id: id.into(),
            call_id: id.into(),
            output_id: "pose".into(),
        });
    }
    g.functions
        .insert("curve".into(), curve(SECOND, Unit::Control, &[(0., 0.5)]));
    body.calls.push(call("read", "curve", constant(0.)));
    body.outputs.push(Export {
        id: "curve".into(),
        call_id: "read".into(),
        output_id: "y".into(),
    });
    g.functions
        .insert("mixed".into(), FunctionDef::Composite(body));
    let program = compile(g);
    let sample = |ports: &[&str]| program.sample_outputs("mixed", &Arguments::new(), ports);
    assert!(!program.requires_session("mixed", "curve"));
    // Even an unused solver would give this definition access to host state.
    assert_eq!(
        program.check_solver_function("mixed").unwrap_err().code,
        "INVALID_SOLVER_FUNCTION"
    );
    assert_eq!(sample(&["curve"]).unwrap()["curve"].scalar(), Some(0.5));
    for id in ["ik", "spring"] {
        assert!(program.requires_session("mixed", id));
        let error = sample(&["curve", id]).unwrap_err();
        assert_eq!(error.code, "FUNCTION_SESSION_REQUIRED");
        assert!(error.message.contains("current rig pose"));
        assert_eq!(error.message.contains("history"), id == "spring");
    }
}

mod scalar_ops;

#[test]
fn occurrence_pages_preserve_repeated_local_names_and_multiple_roots() {
    let mut g = graph();
    for root in ["first", "second"] {
        g.instances.insert(
            root.into(),
            Instance {
                mix_modes: Default::default(),
                function_id: "Pair".into(),
                drivers: BTreeMap::from([(
                    "x".into(),
                    Driver::Clock {
                        looping: root == "first",
                    },
                )]),
                applications: vec![],
            },
        );
    }
    let p = compile(g);
    let locations = |id| {
        p.locations(id)
            .map(|l| (l.instance, l.path))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        locations("Pair"),
        [("first".into(), vec![]), ("second".into(), vec![])]
    );
    assert_eq!(
        locations("open"),
        [
            ("first".into(), vec!["a".into(), "eye".into()]),
            ("first".into(), vec!["b".into(), "eye".into()]),
            ("second".into(), vec!["a".into(), "eye".into()]),
            ("second".into(), vec!["b".into(), "eye".into()]),
        ]
    );
    assert!(locations("Performance").is_empty());
    for id in p.graph().functions.keys() {
        assert_eq!(p.location_count(id), p.locations(id).count(), "{id}");
        assert_eq!(p.caller_count(id), p.call_sites(id).count(), "{id}");
    }
    assert_eq!(p.caller_count("Blink"), 3);
    assert_eq!(p.location_count("Blink"), 4);
    assert_eq!(p.location_count("missing"), 0);
}

mod value_inputs;

#[test]
fn direct_output_call_keeps_the_local_port_and_the_selected_occurrence() {
    let p = compile(graph());
    let (call, port) = p.output_call("Pair", "second").unwrap();
    assert_eq!(
        (call.id.as_str(), call.function_id.as_str(), port),
        ("b", "Blink", "lid")
    );
    assert_eq!(call.arguments["x"], constant(10. / 30.));
    let (path, definition, leaf_port) = p.output_source("Pair", "second").unwrap();
    assert_eq!(path, ["b", "rotate"]);
    assert_eq!((definition, leaf_port), ("lid", "y"));
    assert_eq!(
        p.output_leaf("Pair", "second").unwrap(),
        (definition, leaf_port)
    );
    assert_eq!(
        p.output_call("Pair", "missing").unwrap_err().code.as_str(),
        "MISSING_FUNCTION_OUTPUT"
    );
}

#[test]
fn ports_follow_nested_forwarding_and_count_distinct_consumers() {
    let p = compile(graph());
    let (path, definition, port) = p.output_source("Performance", "lid").unwrap();
    assert_eq!(path, ["happy", "blink", "rotate"]);
    assert_eq!((definition, port), ("lid", "y"));
    let uses = p.output_readers();
    assert_eq!(uses.consumers("Blink", Some("lid")).len(), 2);
    assert_eq!(uses.consumers("Blink", Some("open")).len(), 3);
    assert_eq!(uses.consumers("Blink", None).len(), 5);
    assert_eq!(
        uses.direct("double", "y"),
        [Reader::Argument {
            owner: "Happy",
            call: "blink",
            input: "x"
        }]
    );
    assert_eq!(
        uses.consumers("lid", Some("y")),
        uses.consumers("Blink", Some("lid"))
    );
}
mod tables;

#[test]
fn weighted_bone_only_graph_keeps_the_source_mix_mode() {
    use crate::skeleton::{BoneChannel, Channel};
    let mut g = FunctionGraph::default();
    g.functions
        .insert("angle".into(), curve(CONTROL, Unit::Degrees, &[(0., 20.)]));
    g.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![call("rotate", "angle", "x".into())],
            &[("rotation", "rotate", "y")],
        ),
    );
    let mut actor = control_instance("rotation");
    actor.mix_modes.insert("x".into(), MixMode::Additive);
    actor.applications[0].target =
        Target::skeletal("lid".into(), Channel::Bone(BoneChannel::Rotation));
    actor.applications[0].weight = Some(Argument::Constant {
        unit: Unit::Weight,
        value: 0.5,
    });
    g.instances.insert(CHARACTER_INSTANCE.into(), actor);
    let p = compile(g);
    assert!(!p.drives_controls());
    assert_eq!(p.character_mix("rotation"), Some(MixMode::Additive));
}

#[test]
fn function_mix_follows_value_links_but_never_picks_a_joint_axis() {
    let mut g = FunctionGraph::default();
    g.functions
        .insert("map".into(), curve(CONTROL, Unit::Control, &[(0., 0.25)]));
    g.functions.insert(
        "sum".into(),
        FunctionDef::ScalarOp(ScalarOp::Add {
            unit: Unit::Control,
        }),
    );
    g.functions.insert(
        CHARACTER_INSTANCE.into(),
        composite(
            CONTROL,
            vec![
                call("first", "map", "a".into()),
                call("second", "map", output("first")),
                Call {
                    id: "joint".into(),
                    function_id: "sum".into(),
                    arguments: BTreeMap::from([
                        ("a".into(), output("first")),
                        ("b".into(), "b".into()),
                    ]),
                    weights: None,
                },
            ],
            &[("single", "second", "y"), ("combined", "joint", "value")],
        ),
    );
    let mut actor = control_instance("single");
    for (axis, mode) in [("a", MixMode::Additive), ("b", MixMode::Multiply)] {
        edit(&mut g, CHARACTER_INSTANCE).inputs.push(Input {
            id: axis.into(),
            name: axis.into(),
            domain: CONTROL,
        });
        actor.drivers.insert(axis.into(), Driver::KeyedValue);
        actor.mix_modes.insert(axis.into(), mode);
    }
    g.instances.insert(CHARACTER_INSTANCE.into(), actor);
    let p = compile(g);
    assert_eq!(p.character_mix("single"), Some(MixMode::Additive));
    assert_eq!(p.character_call_mix("joint", "value"), None);
    let mut args = x(0.5);
    p.apply_controls(&mut args).unwrap();
    assert_eq!(args["x"], 0.75);
}

#[test]
fn nested_motion_output_rejects_incompatible_units_in_either_order() {
    use crate::skeleton::{BoneChannel, Channel};
    for reverse in [false, true] {
        let mut g = graph();
        let FunctionDef::Curve(c) = g.functions.get_mut("lid").unwrap() else {
            unreachable!()
        };
        c.signature = None;
        let bone = Target::skeletal("root".into(), Channel::Bone(BoneChannel::Rotation));
        let opacity = Target::Property {
            key: PropertyKey::ModelOpacity,
            contribution: Contribution::Absolute,
        };
        for (name, root, target) in [("a", "Blink", bone.clone()), ("z", "Performance", opacity)] {
            let id = if reverse {
                if name == "a" {
                    "z"
                } else {
                    "a"
                }
            } else {
                name
            };
            g.instances.insert(
                id.into(),
                Instance {
                    function_id: root.into(),
                    mix_modes: Default::default(),
                    drivers: [("x".into(), Driver::Clock { looping: false })].into(),
                    applications: vec![Application {
                        id: id.into(),
                        weight: None,
                        output_id: "lid".into(),
                        target,
                    }],
                },
            );
        }
        assert_eq!(
            FunctionProgram::compile(Arc::new(g.clone()))
                .err()
                .unwrap()
                .code,
            "INCOMPATIBLE_FUNCTION_TARGET"
        );
        for inst in g.instances.values_mut() {
            inst.applications[0].target = bone.clone();
        }
        let result = compile(g).sample("Performance", &x(1.)).unwrap();
        assert!(matches!(
            result["lid"].value,
            SampleValue::Scalar {
                unit: Unit::Degrees,
                ..
            }
        ));
    }
}

#[test]
fn compilation_counts_shared_definitions_once_per_effective_fps() {
    use zipzi_contract::motion_curve::MotionFrameStep;
    let mut g = FunctionGraph::default();
    let mut leaf = curve(SECOND, Unit::Control, &[(0., 0.), (2., 2.)]);
    let FunctionDef::Curve(c) = &mut leaf else {
        unreachable!()
    };
    c.signature = None;
    g.functions.insert("leaf".into(), leaf);
    for (name, fps) in [("slow", 24.), ("fast", 60.), ("other", 60.)] {
        g.functions.insert(
            name.into(),
            composite(
                Domain::Seconds {
                    duration: 2.,
                    fps,
                    restricted_beziers: name == "other",
                },
                vec![call("use", "leaf", "x".into())],
                &[("out", "use", "y")],
            ),
        );
    }
    let bytes = FunctionProgram::compiled_curve_bytes(&g);
    let first = compile(g.clone());
    assert_eq!(first.compiled_curves().count(), 1);
    let FunctionDef::Curve(c) = g.functions.get_mut("leaf").unwrap() else {
        unreachable!()
    };
    Arc::make_mut(&mut c.segments)[0].frame_step = MotionFrameStep::EveryFrames { frames: 3 };
    assert!(first
        .with_numeric_edits(BTreeMap::from([(
            "leaf".into(),
            g.functions["leaf"].clone()
        )]))
        .is_none());
    // The stepped variants each own a frame-step buffer. Compare the
    // estimate to the observed capacities, including the Arc allocation.
    let expected = FunctionProgram::compiled_curve_bytes(&g);
    let updated = compile(g);
    assert_eq!(updated.compiled_curves().count(), 2);
    let retained = |p: &FunctionProgram| {
        p.compiled_curves()
            .map(|curve| {
                std::mem::size_of_val(curve.as_ref())
                    + 2 * std::mem::size_of::<usize>()
                    + curve.retained_bytes()
            })
            .sum::<usize>()
    };
    assert_eq!(bytes, retained(&first));
    assert_eq!(expected, retained(&updated));
    let mut one_domain = updated.graph().clone();
    one_domain.functions.remove("slow");
    assert_eq!(
        expected,
        FunctionProgram::compiled_curve_bytes(&one_domain) * 2
    );
    assert_eq!(
        updated.sample("slow", &x(0.11)).unwrap()["out"].scalar(),
        Some(0.)
    );
    assert_eq!(
        updated.sample("fast", &x(0.11)).unwrap()["out"].scalar(),
        Some(0.1)
    );
    assert_eq!(
        first.sample("slow", &x(0.11)).unwrap()["out"].scalar(),
        Some(0.11)
    );
}
