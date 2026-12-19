use super::keys::{key, new_curve};
use super::*;
use crate::curve::{sample_motion_curve, CompiledCurve};
use crate::document::MotionPoint;

fn graph(mode: MotionCurve) -> FunctionGraph {
    let mut curve = new_curve(Domain::Weight, Unit::Control, 0., 0.);
    curve.initial.id = "start".into();
    curve.segments = Arc::new(vec![MotionSegment::new(
        MotionKey {
            id: "end".into(),
            time: 1.,
            value: 1.,
        },
        mode,
    )]);
    let mut graph = FunctionGraph::default();
    graph
        .functions
        .insert("source".into(), FunctionDef::Curve(curve));
    graph
}

fn curve(graph: &FunctionGraph) -> &Curve {
    let FunctionDef::Curve(c) = &graph.functions["source"] else {
        unreachable!()
    };
    c
}

fn compiled(graph: &FunctionGraph) -> CompiledCurve {
    let c = curve(graph);
    CompiledCurve::compile(c.initial.point(), &c.segments, 1.)
}

fn bezier() -> MotionCurve {
    MotionCurve::Bezier {
        control1: MotionPoint {
            time: 0.1,
            value: 0.8,
        },
        control2: MotionPoint {
            time: 0.6,
            value: 0.9,
        },
        preset: None,
    }
}

#[test]
fn sampled_key_preserves_shape_and_endpoints() {
    for mode in [
        MotionCurve::Linear {},
        MotionCurve::Stepped {},
        MotionCurve::InverseStepped {},
        bezier(),
    ] {
        let mut g = graph(mode.clone());
        let before = compiled(&g);
        let value = sample_motion_curve(&before, 0.375, false);
        key(
            &mut BatchWrites::default(),
            &mut g,
            "source",
            None,
            0.375,
            value,
        )
        .unwrap();
        let after = compiled(&g);
        let c = curve(&g);
        assert_eq!(c.initial.id, "start");
        assert_eq!(c.segments.len(), 2);
        assert_eq!(c.segments[1].end.id, "end");
        assert_eq!(c.segments[0].end.value, value);
        for i in 0..=256 {
            let time = i as f32 / 256.;
            let expected = sample_motion_curve(&before, time, false);
            let actual = sample_motion_curve(&after, time, false);
            assert!(
                (expected - actual).abs() < 1e-5,
                "{mode:?} at {time}: {expected} vs {actual}"
            );
        }
    }
}

#[test]
fn explicit_bezier_value_moves_only_the_inserted_handles() {
    let mut g = graph(bezier());
    let mut numeric = g.clone();
    let v = sample_motion_curve(&compiled(&g), 0.5, false);
    for (graph, value) in [(&mut g, v), (&mut numeric, v + 0.25)] {
        key(
            &mut BatchWrites::default(),
            graph,
            "source",
            None,
            0.5,
            value,
        )
        .unwrap();
    }
    assert_eq!(curve(&numeric).segments[0].end.value, v + 0.25);
    for i in 0..2 {
        let handles = |g: &FunctionGraph| {
            let MotionCurve::Bezier {
                control1, control2, ..
            } = curve(g).segments[i].curve
            else {
                panic!()
            };
            [control1, control2]
        };
        let a = handles(&g);
        let b = handles(&numeric);
        assert_eq!(a[i], b[i]);
        assert_eq!(a[1 - i].time, b[1 - i].time);
        assert!((b[1 - i].value - a[1 - i].value - 0.25).abs() < 1e-6);
    }
}

#[test]
fn automatic_insert_rejects_shape_changes_without_mutating_the_group() {
    let mut g = graph(MotionCurve::AutoSmooth {});
    let original = g.clone();
    let value = sample_motion_curve(&compiled(&g), 0.5, false);
    let err = key(
        &mut BatchWrites::default(),
        &mut g,
        "source",
        None,
        0.5,
        value,
    )
    .unwrap_err();
    assert_eq!(err.code, "FUNCTION_AUTO_SMOOTH_INSERT");
    assert_eq!(g, original);
    let Some(FunctionDef::Curve(c)) = g.functions.get_mut("source") else {
        panic!()
    };
    c.initial.value = 1.;
    key(&mut BatchWrites::default(), &mut g, "source", None, 0.5, 1.).unwrap();
    assert!(curve(&g)
        .segments
        .iter()
        .all(|s| matches!(s.curve, MotionCurve::AutoSmooth {})));
}
