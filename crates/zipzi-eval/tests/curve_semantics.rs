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
    let compiled = CompiledCurve::from_scalar(source.initial, &source.segments);
    for frame in -1..=201 {
        let t = frame as f32 / 100.;
        assert_eq!(
            compiled.sample(t, false),
            sample_scalar(source.initial, &source.segments, t)
        );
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
            continuous: false,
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
                continuous: false,
                spine_bezier: None,
                interior: vec![],
            },
            ScalarSegment {
                key_id: "end".into(),
                end: point(2., 12.),
                stepped: false,
                continuous: false,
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

#[test]
fn before_first_and_exact_key_use_the_outgoing_interval() {
    let curve = CompiledCurve::new(
        point(1., 3.),
        vec![
            CompiledSegment::InverseStepped { end: point(2., 7.) },
            CompiledSegment::InverseStepped {
                end: point(3., 11.),
            },
        ]
        .into(),
    );
    for (time, value) in [(0., 7.), (1., 7.), (2., 11.), (4., 11.)] {
        assert_eq!(sample_motion_curve(&curve, time, false), value);
    }
}

#[test]
#[ignore = "manual timing, run with --release --ignored --nocapture"]
fn dense_curve_sampling_cost() {
    use std::{hint::black_box, time::Instant};
    let curves: Vec<_> = (0..60)
        .map(|n| {
            let p = |i: f32| point(i / 10., (i + n as f32).sin());
            CompiledCurve::new(
                p(0.),
                (0..40)
                    .map(|i| {
                        let x = i as f32;
                        CompiledSegment::Bezier {
                            control1: p(x + 0.2),
                            control2: p(x + 0.65),
                            end: p(x + 1.),
                        }
                    })
                    .collect::<Vec<_>>()
                    .into(),
            )
        })
        .collect();
    let mut times = Vec::new();
    for _ in 0..8 {
        let start = Instant::now();
        let mut sum = 0.;
        for f in 0..4800 {
            for c in &curves {
                sum += sample_motion_curve(c, black_box((f % 480) as f32 / 120.), false);
            }
        }
        assert!(black_box(sum).is_finite());
        times.push(start.elapsed());
    }
    times.remove(0);
    times.sort();
    eprintln!("288000 samples median {:?}", times[3]);
}

#[test]
fn adjacent_cubics_keep_their_own_math_under_either_activation_policy() {
    use zipzi_contract::{
        document::{MotionCurve, MotionKey},
        function::BeforeFirst,
    };
    let key = |x: f32| MotionKey {
        id: x.to_string(),
        time: x,
        value: x,
    };
    let segments = [
        MotionSegment::new(
            key(1.),
            MotionCurve::Bezier {
                control1: point(1. / 3., 0.),
                control2: point(2. / 3., 1.),
                preset: None,
            },
        ),
        MotionSegment::new(
            key(2.),
            MotionCurve::UniformCubic {
                control1: point(4. / 3., 1.),
                control2: point(5. / 3., 2.),
            },
        ),
    ];
    let base = CompiledCurve::compile(point(0., 0.), &segments, 30.);
    for rule in [BeforeFirst::Evaluate, BeforeFirst::Inactive] {
        let curve = base.clone().with_before_first(rule);
        assert_eq!(
            curve.sample(-0.1, false),
            (rule == BeforeFirst::Evaluate).then_some(0.)
        );
        for (time, want) in [(0.25, 0.15625), (1., 1.), (1.25, 1.16), (2.5, 2.)] {
            assert!((curve.sample(time, false).unwrap() - want).abs() < 1e-6);
        }
    }
}
