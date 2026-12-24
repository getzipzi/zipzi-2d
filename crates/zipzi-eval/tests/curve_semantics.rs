//! Playback contracts that a common motion editing model must preserve.
use zipzi_contract::{
    document::{MotionPoint, MotionSegment},
    skeleton::{ScalarCurve, ScalarSegment},
};
use zipzi_eval::{
    curve::{sample_scalar, sample_scalar_curve},
    motion::{sample_motion_curve, CompiledCurve, CompiledSegment},
};

fn point(time: f32, value: f32) -> MotionPoint {
    MotionPoint { time, value }
}

fn check_authored_intervals(source: &ScalarCurve) {
    let authored: Vec<_> = source
        .segments
        .iter()
        .cloned()
        .map(|s| MotionSegment::try_from(s).unwrap())
        .collect();
    for frame in -1..=201 {
        let t = frame as f32 / 100.;
        assert_eq!(
            sample_scalar(source.initial, &source.segments, t),
            sample_scalar(source.initial, &authored, t),
            "time {t}"
        );
    }
}

#[test]
fn identical_handles_preserve_distinct_ordinary_and_spine_samples() {
    let start = point(0., 0.);
    let end = point(1., 1.);
    let control1 = point(1. / 3., 0.);
    let control2 = point(2. / 3., 1.);
    let ordinary = CompiledCurve::new(
        start,
        vec![CompiledSegment::Bezier {
            control1,
            control2,
            end,
        }]
        .into(),
    );
    let spine = ScalarCurve {
        initial: start,
        segments: vec![ScalarSegment {
            key_id: "end".into(),
            end,
            stepped: false,
            spine_bezier: Some([control1, control2]),
            interior: vec![],
        }]
        .into(),
    };
    check_authored_intervals(&spine);
    // x(t) = t and y(t) = 3t² - 2t³. Spine interpolates the chord between
    // t = 0.2 and t = 0.3 at the quarter mark. Both paths meet at t = 0.5.
    for (time, cubic, sampled) in [
        (0., 0., 0.),
        (0.25, 0.15625, 0.16),
        (0.5, 0.5, 0.5),
        (0.75, 0.84375, 0.84),
        (1., 1., 1.),
    ] {
        assert!((sample_motion_curve(&ordinary, time, false) - cubic).abs() < 1e-6);
        assert!((sample_scalar_curve(&spine, time, 0.) - sampled).abs() < 1e-6);
    }
}

#[test]
fn skeletal_sampling_keeps_baseline_tied_keys_and_source_edge_order() {
    let curve = ScalarCurve {
        initial: point(1., 2.),
        segments: vec![
            ScalarSegment {
                key_id: "same-time".into(),
                end: point(1., 4.),
                stepped: false,
                spine_bezier: None,
                interior: vec![],
            },
            ScalarSegment {
                key_id: "end".into(),
                end: point(2., 12.),
                stepped: false,
                spine_bezier: None,
                interior: vec![point(1.75, 10.), point(1.25, 0.)],
            },
        ]
        .into(),
    };
    check_authored_intervals(&curve);
    assert_eq!(sample_scalar(curve.initial, &curve.segments, 0.5), None);
    assert_eq!(sample_scalar_curve(&curve, 0.5, 1.), 1.);
    assert_eq!(sample_scalar_curve(&curve, 1., 1.), 4.);
    // The first forward edge reaching 1.5 is (1, 4) -> (1.75, 10).
    assert_eq!(sample_scalar_curve(&curve, 1.5, 1.), 8.);
    assert_eq!(sample_scalar_curve(&curve, 2., 1.), 12.);
}
