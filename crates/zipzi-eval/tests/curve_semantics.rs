//! Playback contracts that a common motion editing model must preserve.
use zipzi_contract::{
    document::{MotionPoint, MotionSegment},
    skeleton::{LegacyInterval, NumericCurve},
};
use zipzi_eval::{
    curve::{sample_scalar, sample_scalar_curve},
    motion::{sample_motion_curve, CompiledCurve, CompiledSegment},
};

fn point(time: f32, value: f32) -> MotionPoint {
    MotionPoint { time, value }
}

fn check_authored_intervals(source: &NumericCurve) {
    let compiled = CompiledCurve::compile(source.initial, &source.segments, 30.)
        .with_before_first(zipzi_contract::function::BeforeFirst::Inactive);
    for frame in -1..=201 {
        let t = frame as f32 / 100.;
        assert_eq!(
            compiled.sample(t, false),
            sample_scalar(source.initial, &source.segments, t)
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
    let spine = NumericCurve {
        initial: start,
        segments: vec![LegacyInterval {
            key_id: "end".into(),
            end,
            stepped: false,
            continuous: false,
            spine_bezier: Some([control1, control2]),
            interior: vec![],
        }
        .try_into()
        .unwrap()]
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
    let curve = NumericCurve {
        initial: point(1., 2.),
        segments: vec![
            LegacyInterval {
                key_id: "same-time".into(),
                end: point(1., 4.),
                stepped: false,
                continuous: false,
                spine_bezier: None,
                interior: vec![],
            }
            .try_into()
            .unwrap(),
            LegacyInterval {
                key_id: "end".into(),
                end: point(2., 12.),
                stepped: false,
                continuous: false,
                spine_bezier: None,
                interior: vec![point(1.75, 10.), point(1.25, 0.)],
            }
            .try_into()
            .unwrap(),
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

#[test]
fn imported_single_edge_retains_f32_interpolation_order() {
    let initial = point(0.1, 0.);
    let edge = MotionSegment::try_from(LegacyInterval {
        key_id: "end".into(),
        end: point(0.97, 1.),
        stepped: false,
        continuous: false,
        spine_bezier: None,
        interior: vec![],
    })
    .unwrap();
    let curve = CompiledCurve::compile(initial, std::slice::from_ref(&edge), 30.);
    let expected = (0.17_f32 - 0.1) / (0.97 - 0.1);
    assert_eq!(curve.sample(0.17, false), Some(expected));
    assert_eq!(sample_scalar(initial, &[edge], 0.17), Some(expected));
    let native = CompiledCurve::new(
        initial,
        vec![CompiledSegment::Linear {
            end: point(0.97, 1.),
        }]
        .into(),
    );
    assert_ne!(native.sample(0.17, false), Some(expected));
}

#[test]
#[ignore = "release-mode curve compilation and sampling benchmark"]
fn interval_sampling_cost() {
    use std::{hint::black_box, time::Instant};
    use zipzi_contract::{
        document::{MotionCurve, MotionKey},
        function::BeforeFirst,
        skeleton::spine_bezier_samples,
    };

    for kind in ["native", "uniform", "points", "mixed"] {
        let sources: Vec<_> = (0..60)
            .map(|n| {
                let p = |x: f32| point(x / 10. + 0.1, (x + n as f32).sin());
                let segments: Vec<_> = (0..40)
                    .map(|i| {
                        let x = i as f32;
                        let (control1, control2, end) = (p(x + 0.2), p(x + 0.65), p(x + 1.));
                        let curve = match kind {
                            "native" => MotionCurve::Bezier {
                                control1,
                                control2,
                                preset: None,
                            },
                            "uniform" => MotionCurve::UniformCubic { control1, control2 },
                            "mixed" if i % 3 == 0 => MotionCurve::Bezier {
                                control1,
                                control2,
                                preset: None,
                            },
                            "mixed" if i % 3 == 1 => {
                                MotionCurve::UniformCubic { control1, control2 }
                            }
                            _ => MotionCurve::Sampled {
                                interior: spine_bezier_samples(p(x), [control1, control2], end)
                                    .into_iter()
                                    .collect(),
                                stepped: false,
                            },
                        };
                        MotionSegment::new(
                            MotionKey {
                                id: i.to_string(),
                                time: end.time,
                                value: end.value,
                            },
                            curve,
                        )
                    })
                    .collect();
                (p(0.), segments)
            })
            .collect();
        use std::sync::Arc;
        use zipzi_contract::skeleton::{
            Bone, BoneChannel, BoundChannel, Channel, SkeletalChannels, Skeleton,
        };
        use zipzi_eval::model::{PreparedSkeleton, ScalarPlan};
        let rig = Arc::new(Skeleton {
            bones: (0..60)
                .map(|n| Bone {
                    id: format!("00000000-0000-4000-8000-{n:012}"),
                    name: format!("00000000-0000-4000-8000-{n:012}"),
                    parent_id: None,
                    length: 1.,
                    inherit: Default::default(),
                    motion_space: None,
                    surface_anchor: None,
                    setup: Default::default(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        let source = Arc::new(SkeletalChannels {
            scalars: sources
                .into_iter()
                .enumerate()
                .map(|(n, (initial, segments))| BoundChannel {
                    id: format!("00000000-0000-4000-8000-{n:012}"),
                    target: format!("00000000-0000-4000-8000-{n:012}"),
                    channel: Channel::Bone(BoneChannel::Rotation),
                    initial_key_id: String::new(),
                    before_first: BeforeFirst::Inactive,
                    curve: NumericCurve {
                        initial,
                        segments: Arc::new(segments),
                    },
                })
                .collect(),
            ..Default::default()
        });
        let mut edited = source.clone();
        Arc::make_mut(&mut Arc::make_mut(&mut edited).scalars[0].curve.segments)[10]
            .end
            .value += 0.1;
        let mut rows = Vec::new();
        for round in 0..8 {
            let binding =
                PreparedSkeleton::new(&rig, std::iter::empty(), std::iter::empty()).unwrap();
            let compile =
                |input| ScalarPlan::for_clip(Some(&binding), "bench", input, 30.).unwrap();
            let start = Instant::now();
            let original = compile(&source);
            let build = start.elapsed().as_nanos();
            let start = Instant::now();
            for _ in 0..1000 {
                black_box(compile(black_box(&source)));
            }
            let hit = start.elapsed().as_nanos() / 1000;
            let start = Instant::now();
            let curves = compile(&edited);
            let rebuild = start.elapsed().as_nanos();
            let mut row = vec![build, rebuild, hit, curves.retained_bytes() as u128];
            assert!(curves.samples(0., false, |_| true).next().is_none());
            let at_key = |plan: &ScalarPlan| plan.samples(1.2, false, |_| true).next().unwrap().3;
            assert!((at_key(&curves) - at_key(&original) - 0.1).abs() < 1e-5);
            for stride in [1, 317] {
                let mut timings = Vec::with_capacity(4800);
                let mut sum = 0.;
                for frame in 0..4800 {
                    let t = black_box(((frame * stride) % 480) as f32 / 120.);
                    let start = Instant::now();
                    for (_, _, _, value) in curves.samples(t, false, |_| true) {
                        sum += value;
                    }
                    timings.push(start.elapsed().as_nanos());
                }
                assert!(black_box(sum).is_finite());
                timings.sort_unstable();
                row.extend([timings.iter().sum(), timings[4559]]);
            }
            if round != 0 {
                rows.push(row);
            }
        }
        for (i, label) in [
            "build",
            "one_track",
            "cache_hit",
            "resident_bytes",
            "sequential",
            "frame_p95",
            "seek",
            "seek_p95",
        ]
        .iter()
        .enumerate()
        {
            rows.sort_unstable_by_key(|row| row[i]);
            eprintln!(
                "{kind} {label} {} median={} range={}..{}",
                if *label == "resident_bytes" {
                    "bytes"
                } else {
                    "ns"
                },
                rows[3][i],
                rows[0][i],
                rows[6][i]
            );
        }
    }
}

#[test]
fn bound_source_keeps_compiled_progress_and_reuses_output_across_seeks() {
    use zipzi_contract::{
        document::{MotionCurve, MotionKey},
        skeleton::DeformKey,
        SharedVec,
    };
    use zipzi_eval::deformation::BoundSource;
    let control1 = point(1. / 3., 0.);
    let control2 = point(2. / 3., 1.);
    let key = |time, x| DeformKey {
        id: format!("key-{time}"),
        time,
        offset: 0,
        values: vec![x, 0.].into(),
        interpolation: None,
        vertex_offsets: None,
        influence_offsets: None,
    };
    let mut keys: SharedVec<_> = vec![key(0., 0.), key(1., 100.)].into();
    keys[0].interpolation = Some(NumericCurve {
        initial: point(0., 0.),
        segments: vec![MotionSegment::new(
            MotionKey {
                id: String::new(),
                time: 1.,
                value: 1.,
            },
            MotionCurve::UniformCubic { control1, control2 },
        )]
        .into(),
    });
    let old = BoundSource::bind(&keys).unwrap();
    let change = |keys: &mut SharedVec<DeformKey>, curve| {
        std::sync::Arc::make_mut(&mut keys[0].interpolation.as_mut().unwrap().segments)[0].curve =
            curve;
    };
    change(
        &mut keys,
        MotionCurve::Bezier {
            control1,
            control2,
            preset: None,
        },
    );
    let edited = BoundSource::bind(&keys).unwrap();
    let mut out = Vec::with_capacity(2);
    let allocation = out.as_ptr();
    for (plan, expected) in [(&edited, 15.625), (&old, 16.), (&edited, 15.625)] {
        assert!(plan.sample_into(0.25, 1, &mut out).unwrap());
        assert!((out[0] - expected).abs() < 1e-5);
        assert!(!plan.sample_into(-0.25, 1, &mut out).unwrap());
        assert!(out.is_empty());
        assert_eq!(out.as_ptr(), allocation);
    }
    change(&mut keys, MotionCurve::AutoSmooth {});
    assert!(BoundSource::bind(&keys).is_err());
}

#[test]
fn flat_buffers_match_the_preallocation_budget_even_for_empty_and_stepped_edges() {
    use zipzi_contract::document::{MotionCurve, MotionKey};
    let mut source = Vec::new();
    for curve in [
        MotionCurve::Linear {},
        MotionCurve::Sampled {
            interior: vec![],
            stepped: false,
        },
        MotionCurve::UniformCubic {
            control1: point(2.1, 0.),
            control2: point(2.9, 1.),
        },
        MotionCurve::Sampled {
            interior: vec![point(3.1, 1.)],
            stepped: true,
        },
        MotionCurve::Sampled {
            interior: vec![point(4.5, 0.5)],
            stepped: false,
        },
    ] {
        source.push(MotionSegment::new(
            MotionKey {
                id: String::new(),
                time: source.len() as f32 + 1.,
                value: 1.,
            },
            curve,
        ));
        let compiled = CompiledCurve::compile(point(0., 0.), &source, 24.);
        assert_eq!(
            CompiledCurve::storage_bytes(&source),
            compiled.retained_bytes()
        );
        let mut stepped = source.clone();
        stepped[0].frame_step =
            zipzi_contract::motion_curve::MotionFrameStep::EveryFrames { frames: 3 };
        let compiled = CompiledCurve::compile(point(0., 0.), &stepped, 24.);
        assert_eq!(
            CompiledCurve::storage_bytes(&stepped),
            compiled.retained_bytes()
        );
        assert_eq!(compiled.frame_step(0), stepped[0].frame_step);
        assert_eq!(compiled.frame_step(1), Default::default());
    }
}
