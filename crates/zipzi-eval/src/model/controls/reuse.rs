//! Two motions call the same child through a wrapper. The first motion
//! calls it twice. A third motion uses a separate curve.
use super::{CompiledModel, ControlInput, ModelInput, MotionInput};
use zipzi_contract::{
    document::{ExpressionBlend, MotionCurve, MotionKey, MotionSegment},
    function::*,
    model::Parameter,
};

fn curve(end: f32) -> FunctionDef {
    FunctionDef::Curve(Curve {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        signature: None,
        input_id: "t".into(),
        output_id: "value".into(),
        initial: MotionKey {
            id: "zero".into(),
            time: 0.,
            value: 0.,
        },
        segments: vec![MotionSegment::new(
            MotionKey {
                id: "end".into(),
                time: 1.,
                value: end,
            },
            MotionCurve::Linear {},
        )]
        .into(),
    })
}

fn input(end: f32, second: f32, rewire: bool) -> ModelInput {
    let mut graph = FunctionGraph::default();
    graph.functions.insert("shared".into(), curve(end));
    graph.functions.insert("other".into(), curve(0.75));
    let time = Input {
        id: "t".into(),
        name: "t".into(),
        domain: Domain::Seconds {
            duration: 1.,
            fps: 60.,
            restricted_beziers: false,
        },
    };
    let call = |id: &str, target: &str, arg: Argument| Call {
        id: id.into(),
        function_id: target.into(),
        arguments: [("t".into(), arg)].into(),
        ..Default::default()
    };
    let export = |id: &str| Export {
        id: id.into(),
        call_id: id.into(),
        output_id: "value".into(),
    };
    let clock = || Argument::Input("t".into());
    let mut unused = time.clone();
    unused.id = "unused".into();
    graph.functions.insert(
        "wrapper".into(),
        FunctionDef::Composite(Composite {
            inputs: vec![time.clone(), unused],
            calls: vec![
                call("value", "shared", clock()),
                call("extra", "other", Argument::Input("unused".into())),
            ],
            outputs: vec![export("value"), export("extra")],
        }),
    );
    let mut controls = ControlInput::default();
    controls.parameters = ["x", "y"]
        .map(|id| Parameter {
            id: id.into(),
            maximum: 1.,
            ..Default::default()
        })
        .into();
    let mut motions = vec![];
    for id in ["a", "b", "unrelated"] {
        let target = if id == "unrelated" || (rewire && id == "b") {
            "other"
        } else {
            "wrapper"
        };
        let mut calls = vec![call("x", target, clock())];
        if id == "a" {
            calls.push(call(
                "y",
                "wrapper",
                Argument::Constant {
                    unit: Unit::Seconds,
                    value: second,
                },
            ));
        }
        // The second input is wired, but only used by an unconsumed export.
        for c in calls.iter_mut().filter(|c| c.function_id == "wrapper") {
            c.arguments.insert(
                "unused".into(),
                Argument::Output {
                    call_id: "unused_source".into(),
                    output_id: "value".into(),
                },
            );
        }
        let outputs = calls.iter().map(|c| export(&c.id)).collect();
        let applications = calls
            .iter()
            .map(|c| Application {
                weight: None,
                id: c.id.clone(),
                output_id: c.id.clone(),
                target: Target::parameter(c.id.clone(), ExpressionBlend::Overwrite),
            })
            .collect();
        calls.push(call("unused_source", "other", clock()));
        graph.functions.insert(
            id.into(),
            FunctionDef::Composite(Composite {
                inputs: vec![time.clone()],
                calls,
                outputs,
            }),
        );
        graph.instances.insert(
            id.into(),
            Instance {
                function_id: id.into(),
                mix_modes: Default::default(),
                drivers: Default::default(),
                applications,
            },
        );
        let apps = graph.instances[id]
            .applications
            .iter()
            .map(|a| (a, MixMode::Override));
        controls
            .functions
            .insert(id.into(), crate::function::lower(&graph, id, apps).unwrap());
        motions.push(MotionInput {
            id: id.into(),
            mode: MixMode::Override,
            name: id.into(),
            duration: 1.,
            fps: 60.,
            looping: false,
            fade_in: None,
            fade_out: None,
            bone_fades: Default::default(),
            scalar_tracks: vec![],
            restricted: false,
            events: vec![],
            channels: Default::default(),
        });
    }
    ModelInput {
        metadata: Default::default(),
        controls,
        namespace: "graph".into(),
        rig: Default::default(),
        meshes: vec![],
        textures: vec![],
        groups: vec![vec![]],
        motions,
        registrations: vec![],
    }
}

fn shared(a: &CompiledModel, b: &CompiledModel, id: &str) -> usize {
    let left = &a.0.controls.as_ref().unwrap().calls[id];
    let right = &b.0.controls.as_ref().unwrap().calls[id];
    left.shared_reads(right)
}

#[test]
fn relative_function_outputs_do_not_feed_back_into_the_next_tick() {
    let mut source = input(0.5, 0.25, false);
    source.controls.parameters[0].default_value = 0.25;
    let model = source.prepare().unwrap();
    let mut clock = model.timeline();
    let mut action = crate::model::Activation::immediate(model.motion("a").unwrap());
    action.mode = MixMode::Additive;
    clock.schedule(0., action).unwrap();
    for time in [0.25, 0.5, 0.75] {
        clock.advance_to(time).unwrap();
        assert_eq!(clock.parameter("y"), Some(0.125));
        let expected = 0.25 + (time as f32 - 1. / 60.) * 0.5;
        assert!((clock.parameter("x").unwrap() - expected).abs() < 1e-6);
    }
}

#[test]
fn indirect_motion_edits_keep_unrelated_calls_and_reject_stale_history() {
    let mut prior = input(1., 0.25, false).prepare().unwrap();
    for (end, second, rewire, affected) in [
        (0.5, 0.25, false, [true, true, false]),
        (0.5, 0.75, false, [true, false, false]),
        (0.5, 0.75, true, [false, true, false]),
        (1., 0.75, true, [true, false, false]),
        (1., 0.75, false, [false, true, false]),
    ] {
        let source = input(end, second, rewire);
        let fresh = source.clone().prepare().unwrap();
        let updated = source.prepare_reusing(Some(&prior)).unwrap();
        assert!(updated.shares_geometry(&prior));
        for (id, changed) in ["a", "b", "unrelated"].into_iter().zip(affected) {
            let changes = updated.motion_port_changes(&prior, id);
            assert_eq!(changes.affected.is_empty(), !changed, "{id}: {changes:?}");
            if id == "b" && changed && rewire {
                assert_eq!(changes.removed.len(), 2, "{changes:?}");
                assert_eq!(changes.rebuilt.len(), 1);
            }
            if id == "a" && changed {
                assert!(changes.removed.is_empty());
                assert!(changes.affected.len() > changes.rebuilt.len());
                if end == 0.5 && second == 0.75 && !rewire {
                    assert_eq!(changes.rebuilt.len(), 1);
                    assert!(changes.affected.iter().all(|id| id.starts_with("a/1:y/")));
                }
            }
            let retained = shared(&prior, &updated, id);
            assert_eq!(changes.retained.len(), retained);
            assert_eq!(retained < shared(&prior, &prior, id), changed, "{id}");
            if id == "a" {
                assert!(retained > 0);
            }
            let mut old = prior.timeline();
            old.schedule(
                0.,
                crate::model::Activation::immediate(prior.motion(id).unwrap()),
            )
            .unwrap();
            old.advance_to(0.5).unwrap();
            let mut next = updated.timeline();
            assert!(next.restore(&old.snapshot()).is_err());
            let mut a = updated.instance();
            let mut b = fresh.instance();
            a.select(updated.motion(id).unwrap()).unwrap();
            b.select(fresh.motion(id).unwrap()).unwrap();
            for tick in (0..=60).chain([5, 45, 0]) {
                let t = tick as f32 / 60.;
                a.sample(t).unwrap();
                b.sample(t).unwrap();
                assert!(a.motion_ports(0).all(|(path, _)| !path.contains("unused")));
                let gain = if id == "unrelated" || (id == "b" && rewire) {
                    0.75
                } else {
                    end
                };
                assert!((a.parameter("x").unwrap() - t * gain).abs() < 1e-5);
                if id == "a" {
                    assert!((a.parameter("y").unwrap() - second * end).abs() < 1e-5);
                }
                for key in ["x", "y"] {
                    assert_eq!(a.parameter(key), b.parameter(key));
                }
            }
        }
        prior = updated;
    }
}
