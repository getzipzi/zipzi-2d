use std::sync::Arc;
use zipzi_core::document::MotionCurve;

use crate as zipzi_sdk;
use crate::motion_curve::CurveWorkspace;
use crate::{
    AuthoringSession, MotionBezierHandle, MotionCurveEdit, MotionInterpolation, MotionKeyMove,
    MotionKeyRef,
};
use zipzi_animation::MotionPreview;
use zipzi_animation::{sample_motion_curve, CompiledCurve};
use zipzi_core::document::{
    MotionClipView, MotionEvent, MotionKey, MotionPoint, MotionSegment, MotionTrack,
    MotionTrackTarget,
};
use zipzi_core::{Canvas, Parameter, Vec2};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

fn key(n: u32, time: f32, value: f32) -> MotionKey {
    MotionKey {
        id: id(n),
        time,
        value,
    }
}

fn session() -> AuthoringSession {
    let canvas = Canvas::new(100., 100., Vec2::default(), 1.);
    let document = zipzi_core::state::DocumentState::new(id(1), canvas.into()).unwrap();
    let mut s =
        AuthoringSession::new(zipzi_sdk::Snapshot::new(document, Default::default()).unwrap());
    s.edit("Fixture", |e| {
        e.create_parameter(Parameter {
            id: id(2),
            runtime_id: "ParamX".into(),
            minimum: -2.,
            maximum: 2.,
            ..Default::default()
        })?;
        e.create_motion(MotionClipView {
            execution_order: Vec::new(),
            track_order: Vec::new(),
            id: id(3),
            name: "Motion".into(),
            duration: 1.,
            fps: 30.,
            looping: false,
            restricted_beziers: false,
            fade_in: Some(0.),
            fade_out: Some(0.),
            tracks: (0..2)
                .map(|index| MotionTrack {
                    before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                    id: id(10 + index),
                    target: MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::Parameter { parameter: id(2) },
                    },
                    initial: key(100 + index * 10, 0., 0.),
                    segments: Arc::new(
                        (1..=4)
                            .map(|i| {
                                MotionSegment::new(
                                    key(100 + index * 10 + i, i as f32 * 0.25, (i % 2) as f32),
                                    MotionCurve::Linear {},
                                )
                            })
                            .collect(),
                    ),
                    fade_in: None,
                    fade_out: None,
                    extensions: Default::default(),
                })
                .collect(),
            events: vec![MotionEvent {
                id: id(20),
                time: 0.5,
                value: "cue".into(),
                extensions: Default::default(),
                skeletal: None,
            }]
            .into(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        })
    })
    .unwrap();
    s
}

// Imported data can include source times, values and channels that an
// authoring command cannot introduce. Load it before starting the session.
fn imported_motion(s: &AuthoringSession, clip: MotionClipView) -> AuthoringSession {
    let mut builder = s.snapshot().document().builder();
    builder.replace_motion(clip).unwrap();
    AuthoringSession::new(
        zipzi_sdk::Snapshot::new(
            builder.freeze().unwrap().state,
            s.snapshot().resources().clone(),
        )
        .unwrap(),
    )
}

fn candidate(s: &AuthoringSession) -> CurveWorkspace {
    CurveWorkspace::new(
        &s.snapshot().document().builder(),
        s.snapshot().document().motion(&id(3)).cloned().unwrap(),
    )
    .unwrap()
}

fn reference(track: u32, key: u32) -> MotionKeyRef {
    MotionKeyRef {
        track_id: id(10 + track),
        key_id: id(100 + track * 10 + key),
    }
}

fn movement(track: u32, key: u32, time: f32, value: f32) -> MotionKeyMove {
    MotionKeyMove {
        key: reference(track, key),
        point: MotionPoint { time, value },
    }
}

fn bezier_session(restricted: bool) -> AuthoringSession {
    let mut s = session();
    let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    clip.restricted_beziers = restricted;
    clip.tracks[0].segments = Arc::new(vec![MotionSegment::new(
        key(104, 1., 1.),
        MotionCurve::Bezier {
            control1: MotionPoint {
                time: 0.2,
                value: 1.8,
            },
            control2: MotionPoint {
                time: 0.9,
                value: -1.2,
            },
            preset: None,
        },
    )]);
    s.edit("Bezier fixture", |e| e.replace_motion(clip))
        .unwrap();
    s
}

fn samples(clip: &MotionClipView) -> Vec<f32> {
    let curve = CompiledCurve::from_track(&clip.tracks[0], clip.fps);
    (0..=1000)
        .map(|i| sample_motion_curve(&curve, i as f32 / 1000., clip.restricted_beziers))
        .collect()
}

fn assert_samples_equal(a: &[f32], b: &[f32]) {
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!((a - b).abs() < 0.0003, "at sample {i}: {a} != {b}");
    }
}

#[test]
fn simultaneous_moves_cross_original_positions_and_commit_one_history_step() {
    let mut s = session();
    let original = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    s.edit("Move keys", |e| {
        e.edit_motion_curve(
            &id(3),
            MotionCurveEdit::MoveKeys(
                (&[movement(0, 1, 0.6, 1.), movement(0, 2, 0.65, 0.)]).to_vec(),
            ),
        )
    })
    .unwrap();
    let changed = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    assert_eq!(changed.tracks[0].segments[0].end().time, 0.6);
    assert_eq!(changed.tracks[0].segments[1].end().time, 0.65);
    assert!(Arc::ptr_eq(
        &original.tracks[1].segments,
        &changed.tracks[1].segments
    ));
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        (history.0 + 1, 0)
    );
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().motion(&id(3)).cloned().unwrap(),
        original
    );
    s.redo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().motion(&id(3)).cloned().unwrap(),
        changed
    );
}

#[test]
fn collisions_are_atomic_across_tracks_and_candidate_can_recover() {
    let mut s = session();
    let original = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    let version = s.version();
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    let moves = [movement(0, 1, 0.3, 0.9), movement(1, 1, 0.5, 0.8)];
    let mut c = candidate(&s);
    assert_eq!(
        c.move_keys(&s.snapshot().document().builder(), &moves)
            .unwrap_err()
            .code
            .as_str(),
        "MOTION_KEY_COLLISION"
    );
    assert_eq!(c.clip(), &original);
    c.move_keys(&s.snapshot().document().builder(), &moves[..1])
        .unwrap();
    let last_legal = c.clone();
    assert!(c
        .move_keys(&s.snapshot().document().builder(), &moves)
        .is_err());
    assert_eq!(c, last_legal);
    assert!(s
        .edit("Collision", |e| {
            e.edit_motion_curve(&id(3), MotionCurveEdit::MoveKeys((&moves).to_vec()))
        })
        .is_err());
    assert_eq!(
        s.snapshot().document().motion(&id(3)).cloned().unwrap(),
        original
    );
    assert_eq!(s.version(), version);
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
}

#[test]
fn no_op_commit_keeps_history_version_redo_and_shared_curves() {
    let mut s = session();
    s.edit("Move", |e| {
        e.edit_motion_curve(
            &id(3),
            MotionCurveEdit::MoveKeys((&[movement(0, 1, 0.3, 1.)]).to_vec()),
        )
    })
    .unwrap();
    s.undo(s.version()).unwrap();
    let version = s.version();
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    let c = candidate(&s);
    s.edit("No change", |e| e.replace_motion(c.into_clip()))
        .unwrap();
    assert_eq!(s.version(), version);
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
}

#[test]
fn insertion_preserves_all_four_interpolations_including_step_boundaries() {
    for kind in [
        MotionInterpolation::Linear,
        MotionInterpolation::Bezier,
        MotionInterpolation::Stepped,
        MotionInterpolation::InverseStepped,
    ] {
        let s = session();
        let mut c = candidate(&s);
        c.set_interpolation(&s.snapshot().document().builder(), &[reference(0, 0)], kind)
            .unwrap();
        let before = samples(c.clip());
        c.insert_key(
            &s.snapshot().document().builder(),
            &id(10),
            &id(500),
            0.1137,
            None,
        )
        .unwrap();
        assert_samples_equal(&before, &samples(c.clip()));
        assert_eq!(c.clip().tracks[0].segments[0].end().id, id(500));
        assert_eq!(c.clip().tracks[0].segments[1].end().id, id(101));
        let curve = CompiledCurve::from_track(&c.clip().tracks[0], c.clip().fps);
        assert_eq!(sample_motion_curve(&curve, 0.25, false), before[250]);
    }
}

#[test]
fn de_casteljau_preserves_restricted_and_ordinary_bezier_samples() {
    for restricted in [false, true] {
        for time in [0.0137, 0.137, 0.501, 0.89, 0.987] {
            let s = bezier_session(restricted);
            let mut c = candidate(&s);
            let before = samples(c.clip());
            c.insert_key(
                &s.snapshot().document().builder(),
                &id(10),
                &id(500),
                time,
                None,
            )
            .unwrap();
            assert_samples_equal(&before, &samples(c.clip()));
            assert_eq!(c.clip().tracks[0].segments[1].end().id, id(104));
            if restricted {
                let mut start = 0.;
                for segment in c.clip().tracks[0].segments.iter() {
                    let MotionSegment {
                        end,
                        curve:
                            MotionCurve::Bezier {
                                control1, control2, ..
                            },
                        ..
                    } = segment
                    else {
                        panic!()
                    };
                    assert!((control1.time - (start + (end.time - start) / 3.)).abs() < 0.000001);
                    start = end.time;
                    assert!(control2.time <= end.time);
                }
            }
        }
    }
}

#[test]
fn insertion_value_change_moves_only_adjoining_handles() {
    let s = bezier_session(false);
    let mut c = candidate(&s);
    c.insert_key(
        &s.snapshot().document().builder(),
        &id(10),
        &id(500),
        0.4,
        None,
    )
    .unwrap();
    let split = c.clone();
    let old_value = c.clip().tracks[0].segments[0].end().value;
    let mut written = candidate(&s);
    written
        .insert_key(
            &s.snapshot().document().builder(),
            &id(10),
            &id(500),
            0.4,
            Some(0.8),
        )
        .unwrap();
    let [MotionSegment {
        curve:
            MotionCurve::Bezier {
                control1: a1,
                control2: a2,
                ..
            },
        ..
    }, MotionSegment {
        curve:
            MotionCurve::Bezier {
                control1: b1,
                control2: b2,
                ..
            },
        ..
    }] = written.clip().tracks[0].segments.as_slice()
    else {
        panic!()
    };
    let [MotionSegment {
        curve:
            MotionCurve::Bezier {
                control1: x1,
                control2: x2,
                ..
            },
        ..
    }, MotionSegment {
        curve:
            MotionCurve::Bezier {
                control1: y1,
                control2: y2,
                ..
            },
        ..
    }] = split.clip().tracks[0].segments.as_slice()
    else {
        panic!()
    };
    assert_eq!(a1, x1);
    assert_eq!(b2, y2);
    assert!((a2.value - x2.value - (0.8 - old_value)).abs() < 0.000001);
    assert!((b1.value - y1.value - (0.8 - old_value)).abs() < 0.000001);
}

#[test]
fn endpoint_insertion_holds_endpoint_and_initial_promotion_preserves_ids() {
    let s = session();
    let mut c = candidate(&s);
    c.delete_keys(
        &s.snapshot().document().builder(),
        &[reference(0, 0), reference(0, 4)],
    )
    .unwrap();
    assert_eq!(c.clip().tracks[0].initial.id, id(101));
    c.insert_key(
        &s.snapshot().document().builder(),
        &id(10),
        &id(500),
        0.125,
        None,
    )
    .unwrap();
    assert_eq!(c.clip().tracks[0].initial.id, id(500));
    assert_eq!(c.clip().tracks[0].initial.value, 1.);
    assert_eq!(c.clip().tracks[0].segments[0].end().id, id(101));
    c.insert_key(
        &s.snapshot().document().builder(),
        &id(10),
        &id(501),
        0.9,
        None,
    )
    .unwrap();
    assert_eq!(c.clip().tracks[0].segments.last().unwrap().end().value, 1.);
}

#[test]
fn multi_delete_uses_final_survivors_and_removes_empty_track() {
    for kind in [
        MotionInterpolation::Linear,
        MotionInterpolation::Bezier,
        MotionInterpolation::Stepped,
        MotionInterpolation::InverseStepped,
    ] {
        let s = session();
        let mut c = candidate(&s);
        c.set_interpolation(
            &s.snapshot().document().builder(),
            &(0..4).map(|i| reference(0, i)).collect::<Vec<_>>(),
            kind,
        )
        .unwrap();
        let mut reverse = c.clone();
        c.delete_keys(
            &s.snapshot().document().builder(),
            &[reference(0, 1), reference(0, 2)],
        )
        .unwrap();
        reverse
            .delete_keys(
                &s.snapshot().document().builder(),
                &[reference(0, 2), reference(0, 1)],
            )
            .unwrap();
        assert_eq!(c, reverse);
        assert_eq!(c.clip().tracks[0].segments[0].end().id, id(103));
        assert_eq!(
            std::mem::discriminant(&c.clip().tracks[0].segments[0].curve),
            std::mem::discriminant(&c.clip().tracks[0].segments[1].curve)
        );
        c.delete_keys(
            &s.snapshot().document().builder(),
            &[reference(0, 0), reference(0, 3), reference(0, 4)],
        )
        .unwrap();
        assert_eq!(c.clip().tracks.len(), 1);
        assert_eq!(c.clip().tracks[0].id, id(11));
    }
}

#[test]
fn deletion_inherits_the_left_curve_and_keeps_outer_bezier_values_when_merging() {
    let s = session();
    let mut c = candidate(&s);
    c.set_interpolation(
        &s.snapshot().document().builder(),
        &[reference(0, 0)],
        MotionInterpolation::Bezier,
    )
    .unwrap();
    c.delete_keys(&s.snapshot().document().builder(), &[reference(0, 1)])
        .unwrap();
    assert!(matches!(
        c.clip().tracks[0].segments[0],
        MotionSegment {
            curve: MotionCurve::Bezier { .. },
            ..
        }
    ));
    let mut c = candidate(&s);
    c.set_interpolation(
        &s.snapshot().document().builder(),
        &[reference(0, 0), reference(0, 1)],
        MotionInterpolation::Bezier,
    )
    .unwrap();
    let MotionSegment {
        curve: MotionCurve::Bezier { control1, .. },
        ..
    } = c.clip().tracks[0].segments[0]
    else {
        panic!()
    };
    let MotionSegment {
        curve: MotionCurve::Bezier { control2, .. },
        ..
    } = c.clip().tracks[0].segments[1]
    else {
        panic!()
    };
    c.delete_keys(&s.snapshot().document().builder(), &[reference(0, 1)])
        .unwrap();
    let MotionSegment {
        curve:
            MotionCurve::Bezier {
                control1: first,
                control2: second,
                ..
            },
        ..
    } = c.clip().tracks[0].segments[0]
    else {
        panic!()
    };
    assert_eq!(first, control1);
    assert_eq!(second, control2);
}

#[test]
fn restricted_handle_time_is_locked_and_endpoint_edits_normalize_only_touched_segments() {
    let s = bezier_session(true);
    let mut c = candidate(&s);
    let original = c.clone();
    assert_eq!(
        c.set_handle(
            &s.snapshot().document().builder(),
            &reference(0, 4),
            MotionBezierHandle::Control1,
            MotionPoint {
                time: 0.2,
                value: 4.
            }
        )
        .unwrap_err()
        .code
        .as_str(),
        "RESTRICTED_BEZIER_TIME"
    );
    assert_eq!(c, original);
    let expected = (1f64 / 3.) as f32;
    c.set_handle(
        &s.snapshot().document().builder(),
        &reference(0, 4),
        MotionBezierHandle::Control1,
        MotionPoint {
            time: expected,
            value: 4.,
        },
    )
    .unwrap();
    let MotionSegment {
        curve: MotionCurve::Bezier {
            control1, control2, ..
        },
        ..
    } = c.clip().tracks[0].segments[0]
    else {
        panic!()
    };
    assert_eq!(control1.value, 4.); // Values can overshoot the model range.
    assert_eq!(control1.time, expected);
    assert_eq!(control2.time, (2f64 / 3.) as f32);
    assert!(Arc::ptr_eq(
        &c.clip().tracks[1].segments,
        &original.clip().tracks[1].segments
    ));
}

#[test]
fn common_endpoint_translation_translates_entire_ordinary_curve() {
    let mut s = bezier_session(false);
    let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    clip.duration = 2.;
    s.edit("Extend", |e| e.replace_motion(clip)).unwrap();
    let mut c = candidate(&s);
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(0, 0, 0.5, 0.2), movement(0, 4, 1.5, 1.2)],
    )
    .unwrap();
    let MotionSegment {
        curve: MotionCurve::Bezier {
            control1, control2, ..
        },
        ..
    } = c.clip().tracks[0].segments[0]
    else {
        panic!()
    };
    assert!((control1.time - 0.7).abs() < 0.000001);
    assert!((control2.time - 1.4).abs() < 0.000001);
    assert!((control1.value - 2.).abs() < 0.000001);
    assert!((control2.value + 1.).abs() < 0.000001);
}

#[test]
fn non_monotonic_bezier_supports_value_edits_and_rejects_splits_and_time_edits() {
    let mut s = bezier_session(false);
    let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    let MotionSegment {
        curve: MotionCurve::Bezier {
            control1, control2, ..
        },
        ..
    } = &mut Arc::make_mut(&mut clip.tracks[0].segments)[0]
    else {
        panic!()
    };
    control1.time = 1.4;
    control2.time = -0.4;
    s.edit("Nonmonotonic", |e| e.replace_motion(clip)).unwrap();
    let mut c = candidate(&s);
    assert_eq!(
        c.insert_key(
            &s.snapshot().document().builder(),
            &id(10),
            &id(500),
            0.4,
            None
        )
        .unwrap_err()
        .code
        .as_str(),
        "NON_MONOTONIC_MOTION_BEZIER"
    );
    assert_eq!(
        c.move_keys(
            &s.snapshot().document().builder(),
            &[movement(0, 4, 0.9, 1.)]
        )
        .unwrap_err()
        .code
        .as_str(),
        "NON_MONOTONIC_MOTION_BEZIER"
    );
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(0, 4, 1., 0.8)],
    )
    .unwrap();
    let MotionSegment {
        curve: MotionCurve::Bezier {
            control1, control2, ..
        },
        ..
    } = c.clip().tracks[0].segments[0]
    else {
        panic!()
    };
    assert_eq!(control1.time, 1.4);
    assert_eq!(control2.time, -0.4);
}

#[test]
fn candidate_snapshots_preview_independently_without_authoring_mutation() {
    let s = session();
    let original = s.read_snapshot();
    let history = {
        let history = s.history_state();
        (history.undo_steps, history.redo_steps)
    };
    let mut c = candidate(&s);
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(0, 1, 0.25, 0.5), movement(1, 1, 0.25, 0.5)],
    )
    .unwrap();
    let frozen = captured_clip(&s, &c);
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(0, 1, 0.25, 0.8)],
    )
    .unwrap();
    assert_eq!(
        frozen.document().motion(&id(3)).unwrap().tracks[0].segments[0]
            .end()
            .value,
        0.5
    );
    assert_eq!(
        original.snapshot.document().motion(&id(3)).unwrap().tracks[0].segments[0]
            .end()
            .value,
        1.
    );
    assert_ne!(original.snapshot.content_id(), frozen.content_id());
    let mut preview = MotionPreview::new(frozen.document());
    preview.schedule_motion(&id(3), 0.).unwrap();
    preview.advance(0.).unwrap();
    assert!((preview.advance(0.25).unwrap().parameters[&id(2)] - 0.5).abs() < 0.00001);
    assert_eq!(
        {
            let history = s.history_state();
            (history.undo_steps, history.redo_steps)
        },
        history
    );
    assert_eq!(s.read_snapshot().source, original.source);
    assert_eq!(
        s.snapshot().document().motion(&id(3)).cloned().unwrap(),
        *original.snapshot.document().motion(&id(3)).unwrap()
    );
}

#[test]
fn id_validation_rejects_missing_duplicate_and_cross_clip_keys() {
    let mut s = session();
    for bad in [String::new(), id(2), id(101), id(110), id(20)] {
        let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
        clip.tracks[0].initial.id = bad;
        assert!(s
            .edit("Invalid identity", |e| e.replace_motion(clip))
            .is_err());
    }
    let mut second = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    second.id = id(4);
    second.name = "Other".into();
    second.events.clear();
    second.tracks.truncate(1);
    second.tracks[0].id = id(12);
    assert_eq!(
        s.edit("Reused keys", |e| e.create_motion(second))
            .unwrap_err()
            .code
            .as_str(),
        "DUPLICATE_ID"
    );
    let mut c = candidate(&s);
    let mut unknown = movement(0, 1, 0.3, 1.);
    unknown.key.key_id = id(999);
    assert_eq!(
        c.move_keys(&s.snapshot().document().builder(), &[unknown])
            .unwrap_err()
            .code
            .as_str(),
        "MISSING_MOTION_KEY"
    );
    let same = movement(0, 1, 0.3, 1.);
    assert_eq!(
        c.move_keys(&s.snapshot().document().builder(), &[same.clone(), same])
            .unwrap_err()
            .code
            .as_str(),
        "DUPLICATE_MOTION_KEY_EDIT"
    );
}

#[test]
fn edited_times_and_values_are_bounded_without_quantizing_imported_tail() {
    let mut s = session();
    let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    Arc::make_mut(&mut clip.tracks[0].segments)[3]
        .end_mut()
        .time = 1.01;
    Arc::make_mut(&mut clip.tracks[0].segments)[3]
        .end_mut()
        .value = 4.;
    let error = s
        .edit("Author tail", |e| e.replace_motion(clip.clone()))
        .unwrap_err();
    assert_eq!(error.code, "INVALID_MOTION_KEY_TIME");
    let mut s = imported_motion(&s, clip.clone());
    // Shifting the tail's index by deleting an earlier key must still
    // recognize the unmodified imported endpoint by ID.
    Arc::make_mut(&mut clip.tracks[0].segments).remove(1);
    s.edit("Preserve tail", |e| e.replace_motion(clip)).unwrap();
    s.undo(s.version()).unwrap();
    let mut c = candidate(&s);
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(0, 1, 0.25137, 0.8)],
    )
    .unwrap();
    assert_eq!(c.clip().tracks[0].segments[0].end().time, 0.25137);
    assert_eq!(c.clip().tracks[0].segments[3].end().time, 1.01);
    assert_eq!(
        c.move_keys(
            &s.snapshot().document().builder(),
            &[movement(0, 4, 1.005, 4.)]
        )
        .unwrap_err()
        .code
        .as_str(),
        "INVALID_MOTION_KEY_TIME"
    );
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(0, 4, 1., 1.)],
    )
    .unwrap();
    for value in [f32::NAN, f32::INFINITY, 2.01] {
        assert!(c
            .move_keys(
                &s.snapshot().document().builder(),
                &[movement(0, 1, 0.25137, value)]
            )
            .is_err());
    }
    let rounded = (0.5f64 + 0.000000001) as f32;
    assert_eq!(
        c.move_keys(
            &s.snapshot().document().builder(),
            &[movement(0, 1, rounded, 0.8)]
        )
        .unwrap_err()
        .code
        .as_str(),
        "MOTION_KEY_COLLISION"
    );
    let before = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    assert!(s
        .edit("FPS", |e| {
            let mut clip = e.read_document()?.motion(&id(3)).unwrap().clone();
            clip.duration = 1.;
            clip.fps = 120.;
            clip.looping = false;
            clip.fade_in = Some(0.);
            clip.fade_out = Some(0.);
            e.replace_motion(clip)
        })
        .is_err());
    assert_eq!(
        s.snapshot().document().motion(&id(3)).cloned().unwrap(),
        before
    );
}

#[test]
fn scale_time_transforms_controls_events_and_keys_preserving_ids() {
    let s = bezier_session(true);
    let original = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    let mut c = candidate(&s);
    c.scale_time(&s.snapshot().document().builder(), 2.5)
        .unwrap();
    assert_eq!(c.clip().duration, 2.5);
    assert_eq!(c.clip().events[0].time, 1.25);
    for (a, b) in original.tracks.iter().zip(&c.clip().tracks) {
        for (a, b) in a.keys().zip(b.keys()) {
            assert_eq!(a.id, b.id);
            assert_eq!(b.time, a.time * 2.5);
        }
    }
    let MotionSegment {
        curve: MotionCurve::Bezier {
            control1, control2, ..
        },
        ..
    } = c.clip().tracks[0].segments[0]
    else {
        panic!()
    };
    assert_eq!(control1.time, (2.5f64 / 3.) as f32);
    assert_eq!(control2.time, (5f64 / 3.) as f32);
    let captured = captured_clip(&s, &c);
    let dir = tempfile::tempdir().unwrap();
    let io = zipzi_project::ProjectIo::new(dir.path(), Default::default());
    let path = dir.path().join("curve.zipzi");
    io.save(
        captured.document(),
        captured.resources(),
        &path,
        None,
        || true,
    )
    .unwrap();
    let reopened = io.load(&path, || true).unwrap().document;
    assert_eq!(reopened.motion(&id(3)), Some(c.clip()));
}

#[test]
fn opaque_and_unknown_targets_are_read_only_in_curve_candidates() {
    let mut s = session();
    let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    clip.tracks[0].target = MotionTrackTarget::Model {
        runtime_id: "Future".into(),
    };
    let error = s
        .edit("Unknown", |e| e.replace_motion(clip.clone()))
        .unwrap_err();
    assert_eq!(error.code, "READ_ONLY_MOTION_TRACK");
    let mut s = imported_motion(&s, clip);
    let mut c = candidate(&s);
    assert_eq!(
        c.move_keys(
            &s.snapshot().document().builder(),
            &[movement(0, 1, 0.3, 1.)]
        )
        .unwrap_err()
        .code
        .as_str(),
        "READ_ONLY_MOTION_TRACK"
    );
    c.move_keys(
        &s.snapshot().document().builder(),
        &[movement(1, 1, 0.3, 1.)],
    )
    .unwrap();
    let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
    clip.extensions
        .insert("Future".into(), serde_json::json!(true));
    s.edit("Opaque", |e| e.replace_motion(clip)).unwrap();
    assert_eq!(
        CurveWorkspace::new(
            &s.snapshot().document().builder(),
            s.snapshot().document().motion(&id(3)).cloned().unwrap()
        )
        .unwrap_err()
        .code
        .as_str(),
        "OPAQUE_EDIT_REQUIRES_IMPORT"
    );
}

#[test]
fn stale_candidate_commit_is_rejected_after_another_authoring_edit() {
    let mut s = session();
    let c = candidate(&s);
    let mut stale = s.begin_draft();
    stale
        .batch(stale.source(), |e| e.replace_motion(c.into_clip()))
        .unwrap();
    s.edit("Intervening", |e| {
        e.edit_motion_curve(
            &id(3),
            MotionCurveEdit::MoveKeys((&[movement(0, 1, 0.3, 1.)]).to_vec()),
        )
    })
    .unwrap();
    assert_eq!(
        s.publish(stale.prepare("Stale").unwrap())
            .unwrap_err()
            .code
            .as_str(),
        "STALE_SOURCE"
    );
}

#[test]
fn single_key_track_is_constant_without_an_implicit_zero_key_and_opacity_is_bounded() {
    let mut s = session();
    s.edit("Single opacity key", |e| {
        let mut clip = e.read_document()?.motion(&id(3)).unwrap().clone();
        clip.tracks.push(MotionTrack {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: id(12),
            target: MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::ModelOpacity,
            },
            initial: key(120, 0.6137, 0.4),
            segments: Arc::new(vec![]),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        });
        e.replace_motion(clip)
    })
    .unwrap();
    let mut c = candidate(&s);
    let track = &c.clip().tracks[2];
    assert_eq!(track.keys().count(), 1);
    let curve = CompiledCurve::from_track(track, 30.);
    for time in [0., 0.3, 0.6137, 1.] {
        assert_eq!(sample_motion_curve(&curve, time, false), 0.4);
    }
    let key_ref = MotionKeyRef {
        track_id: id(12),
        key_id: id(120),
    };
    assert_eq!(
        c.move_keys(
            &s.snapshot().document().builder(),
            &[MotionKeyMove {
                key: key_ref.clone(),
                point: MotionPoint {
                    time: 0.6137,
                    value: 1.01
                }
            }]
        )
        .unwrap_err()
        .code
        .as_str(),
        "MOTION_VALUE_OUT_OF_RANGE"
    );
    c.move_keys(
        &s.snapshot().document().builder(),
        &[MotionKeyMove {
            key: key_ref,
            point: MotionPoint {
                time: 0.6137,
                value: 1.,
            },
        }],
    )
    .unwrap();
    c.delete_keys(
        &s.snapshot().document().builder(),
        &[MotionKeyRef {
            track_id: id(12),
            key_id: id(120),
        }],
    )
    .unwrap();
    assert_eq!(c.clip().tracks.len(), 2);
}

#[test]
fn ill_conditioned_f32_bezier_splits_preserve_samples_or_reject_atomically() {
    for (start, span) in [(0., 0.001), (9., 0.01), (1000., 1.), (100_000., 1.)] {
        let mut s = bezier_session(false);
        let mut clip = s.snapshot().document().motion(&id(3)).cloned().unwrap();
        clip.duration = start + span + 1.;
        clip.tracks[0].initial.time = start;
        let MotionSegment {
            end,
            curve: MotionCurve::Bezier {
                control1, control2, ..
            },
            ..
        } = &mut Arc::make_mut(&mut clip.tracks[0].segments)[0]
        else {
            panic!()
        };
        control1.time = start + span * 0.2;
        control2.time = start + span * 0.9;
        end.time = start + span;
        s.edit("Offset curve", |e| e.replace_motion(clip)).unwrap();
        let mut c = candidate(&s);
        let original = c.clone();
        let before = CompiledCurve::from_track(&original.clip().tracks[0], original.clip().fps);
        let inserted = c.insert_key(
            &s.snapshot().document().builder(),
            &id(10),
            &id(500),
            start + span * 0.4,
            None,
        );
        match inserted {
            Ok(()) => {
                let after = CompiledCurve::from_track(&c.clip().tracks[0], c.clip().fps);
                for i in 0..=200 {
                    let time = (f64::from(start) + f64::from(span) * f64::from(i) / 200.) as f32;
                    let (a, b) = (
                        sample_motion_curve(&before, time, false),
                        sample_motion_curve(&after, time, false),
                    );
                    assert!(
                        (a - b).abs() < 0.0003,
                        "start={start}, span={span}, time={time}: {a} != {b}"
                    );
                }
            }
            Err(error) => {
                assert_eq!(error.code.as_str(), "MOTION_BEZIER_SPLIT_PRECISION");
                assert_eq!(c, original);
            }
        }
    }
}

fn captured_clip(s: &AuthoringSession, workspace: &CurveWorkspace) -> zipzi_sdk::Snapshot {
    let mut draft = s.begin_draft();
    draft
        .batch(draft.source(), |c| {
            c.replace_motion(workspace.clip().clone())
        })
        .unwrap();
    draft.read_snapshot().unwrap().snapshot
}

#[test]
fn function_mix_allows_key_edits_and_diagnoses_lossy_flat_export() {
    use zipzi_core::{function::MixMode::*, state::PropertyHost::*};
    for (mode, value, neutral) in [(Additive, -3., 0.), (Multiply, 5., 1.), (Override, 0.5, 0.)] {
        let mut s = session();
        s.edit("Mix", |e| e.set_function_mix(Motion(&id(3)), Some(mode)))
            .unwrap();
        s.edit("Move", |e| {
            e.edit_motion_curve(
                &id(3),
                MotionCurveEdit::MoveKeys(vec![movement(0, 1, 0.3, value)]),
            )
        })
        .unwrap();
        let doc = s.snapshot().document();
        assert_eq!(doc.function_mix(Motion(&id(3))), Some(mode));
        let descriptor = doc
            .properties(Motion(&id(3)))
            .unwrap()
            .into_iter()
            .find(|d| matches!(d.key, zipzi_core::function::PropertyKey::Parameter { .. }))
            .unwrap();
        assert_eq!(descriptor.neutral, Some(neutral));
        assert_eq!(descriptor.contribution.mix_mode(), Some(mode));
        assert_eq!(
            doc.motion(&id(3)).unwrap().tracks[0].segments[0].end.value,
            value
        );
        let export = zipzi_project::export_motion3(doc, &id(3));
        if mode == Override {
            export.unwrap();
        } else {
            assert_eq!(export.unwrap_err().code, "FUNCTION_EXPORT_UNSUPPORTED");
        }
    }
}

#[test]
fn numeric_group_observes_prior_edits_and_discards_cancelled_candidates() {
    let edits = vec![
        MotionCurveEdit::InsertKey {
            track: id(10),
            id: id(300),
            time: 0.125,
            value: Some(0.3),
        },
        MotionCurveEdit::Interpolation {
            keys: vec![
                MotionKeyRef {
                    track_id: id(10),
                    key_id: id(300),
                },
                reference(1, 0),
            ],
            kind: MotionInterpolation::Stepped,
        },
    ];
    let mut grouped = session();
    let mut sequential = session();
    let version = grouped.version();
    let history = grouped.history_state().undo_steps;
    let mut checks = 0;
    let error = grouped
        .edit("Cancel", |commands| {
            commands.edit_motion_group(&id(3), edits.clone(), || {
                checks += 1;
                if checks == 2 {
                    return Err(zipzi_core::Status::error("CANCELLED", "test"));
                }
                Ok(())
            })
        })
        .unwrap_err();
    assert_eq!(error.code, "CANCELLED");
    assert_eq!(version, grouped.version());
    assert_eq!(history, grouped.history_state().undo_steps);
    assert!(grouped.snapshot().document().motion_key(&id(300)).is_none());
    grouped
        .edit("Group", |commands| {
            commands.edit_motion_curves(&id(3), edits.clone())
        })
        .unwrap();
    sequential
        .edit("Sequential", |commands| {
            for edit in edits {
                commands.edit_motion_curve(&id(3), edit)?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(candidate(&grouped), candidate(&sequential));
    assert_eq!(history + 1, grouped.history_state().undo_steps);
    assert!(grouped.snapshot().document().motion_key(&id(300)).is_some());
    grouped.undo(grouped.version()).unwrap();
    assert!(grouped.snapshot().document().motion_key(&id(300)).is_none());
}

#[test]
fn group_reports_identity_collision_before_later_missing_track() {
    let edits = vec![
        MotionCurveEdit::InsertKey {
            track: id(10),
            id: id(110),
            time: 0.125,
            value: None,
        },
        MotionCurveEdit::InsertKey {
            track: id(999),
            id: id(301),
            time: 0.125,
            value: None,
        },
    ];
    let mut grouped = session();
    let mut sequential = session();
    let version = grouped.version();
    let expected = sequential
        .edit("Sequential", |c| {
            c.edit_motion_curve(&id(3), edits[0].clone())
        })
        .unwrap_err();
    let actual = grouped
        .edit("Group", |c| c.edit_motion_curves(&id(3), edits))
        .unwrap_err();
    assert_eq!(expected.code, actual.code);
    assert_eq!(expected.message, actual.message);
    assert_eq!(version, grouped.version());
}
