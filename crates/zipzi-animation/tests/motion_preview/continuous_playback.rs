use super::common::*;

fn manual_previews() -> (MotionPreview, MotionPreview, Vec<String>) {
    let mut builder = document().builder();
    let mut inputs = vec![PARAM.to_owned()];
    for i in 0..4 {
        let id = format!("00000000-0000-4000-8000-000000000f0{i}");
        builder
            .create_parameter(Parameter {
                id: id.clone(),
                runtime_id: if i == 0 {
                    "ParamY".into()
                } else {
                    format!("Input{i}")
                },
                name: format!("Input{i}"),
                minimum: -1.,
                maximum: 1.,
                ..Default::default()
            })
            .unwrap();
        if i > 0 {
            inputs.push(id);
        }
    }
    let mut physics: serde_json::Value = serde_json::from_str(THIRTY_PHYSICS3).unwrap();
    physics["Meta"]["TotalInputCount"] = 4.into();
    physics["PhysicsSettings"][0]["Input"] = ["ParamX", "Input1", "Input2", "Input3"]
        .map(|id| {
            serde_json::json!({"Source": {"Target": "Parameter", "Id": id},
            "Weight": 25, "Type": "X", "Reflect": false})
        })
        .into();
    let doc = builder.freeze().unwrap().state;
    let doc = import_physics3(
        &doc,
        "00000000-0000-4000-8000-000000000f10",
        &physics.to_string(),
    )
    .unwrap()
    .candidate;
    (MotionPreview::new(&doc), MotionPreview::new(&doc), inputs)
}

#[test]
fn live_manual_inputs_reuse_history_and_match_replay_with_four_parameters() {
    let (mut live, mut cold, inputs) = manual_previews();
    cold.set_seek_cache_budget(0);
    live.advance_to_with_progress(20., |_, _| true).unwrap();
    for frame in 0..16 {
        let time = 20. + frame as f32 / 120.;
        // Several values can change at the same display clock, including
        // successive changes to one value before the next frame.
        for (i, input) in inputs.iter().enumerate() {
            let value = ((frame + i) % 7) as f32 / 7.;
            live.schedule_parameter_input(input, time, value).unwrap();
            cold.schedule_parameter_input(input, time, value).unwrap();
        }
        let target = 20. + (frame + 1) as f32 / 120.;
        let mut work = 0;
        let actual = live
            .advance_to_with_progress(target, |_, total| {
                work = total;
                true
            })
            .unwrap()
            .clone();
        assert_eq!(actual, *cold.seek(target).unwrap(), "frame {frame}");
        assert_eq!(
            live.physics_snapshot(),
            cold.physics_snapshot(),
            "frame {frame}"
        );
        assert!(
            work <= 61,
            "frame {frame} replayed {work} steps of old history"
        );
    }
}

#[test]
fn future_manual_inputs_survive_fractional_restore_cached_seek_and_cancellation() {
    for start in [4., 4.007] {
        let (mut live, mut cold, inputs) = manual_previews();
        cold.set_seek_cache_budget(0);
        live.advance_to_with_progress(start, |_, _| true).unwrap();
        for input in &inputs {
            live.schedule_parameter_input(input, 4.01, 0.7).unwrap();
            cold.schedule_parameter_input(input, 4.01, 0.7).unwrap();
        }
        let mut work = 0;
        let actual = live
            .advance_to_with_progress(4.02, |_, total| {
                work = total;
                true
            })
            .unwrap()
            .clone();
        assert_eq!(actual, *cold.seek(4.02).unwrap(), "start {start}");
        assert!(work <= 2, "future inputs replayed {work} old steps");
        assert!(live
            .advance_to_with_progress(4.1, |done, _| done < 2)
            .is_err());
        for time in [4.1, 4.02, 3., 4.1] {
            assert_eq!(
                live.advance_to_with_progress(time, |_, _| true).unwrap(),
                cold.seek(time).unwrap()
            );
            assert_eq!(live.physics_snapshot(), cold.physics_snapshot());
        }
    }
}

#[test]
fn canonical_continuous_playback_matches_cold_and_cached_seek_with_physics_pose_expressions() {
    let mut continuous = combined_cache_preview();
    let mut cached = combined_cache_preview();
    let mut cold = combined_cache_preview();
    cold.set_seek_cache_budget(0);
    cached.seek(8.0).unwrap();
    // Seek(0) initializes Pose/Physics; the first positive target still follows
    // the canonical cold replay, which starts with 1/60 rather than advance(0).
    continuous
        .advance_to_with_progress(0., |_, _| true)
        .unwrap();
    for step in [1, 2, 13, 59, 60, 61, 90, 143, 144, 300, 417, 480] {
        let target = step as f32 / 60.;
        let snapshot = continuous
            .advance_to_with_progress(target, |_, _| true)
            .unwrap();
        assert_eq!(snapshot, cold.seek(target).unwrap(), "cold step {step}");
        assert_eq!(snapshot, cached.seek(target).unwrap(), "cached step {step}");
    }
    for target in [8.003, 8.02, 0.0, 1.01, 2., 2.01, 4.] {
        assert_eq!(
            continuous
                .advance_to_with_progress(target, |_, _| true)
                .unwrap(),
            cold.seek(target).unwrap(),
            "fraction/backward {target}"
        );
    }
    continuous.advance(0.031).unwrap();
    assert_eq!(
        continuous
            .advance_to_with_progress(5., |_, _| true)
            .unwrap(),
        cold.seek(5.).unwrap()
    );
}

#[test]
fn realtime_observation_and_explicit_seek_use_their_respective_clocks() {
    let mut preview = combined_cache_preview();
    let mut cold = combined_cache_preview();
    let shown = preview.advance(0.5).unwrap().clone();
    let operation = preview.operation().clone();
    let stats = preview.seek_cache_stats();
    assert!(matches!(
        preview.observe_with_trace(0.5, PARAM, |n, total| n < total, None, None),
        Err(zipzi_animation::AnimationError::SeekCancelled)
    ));
    let (_, trace) = preview
        .observe_with_trace(0.5, PARAM, |_, total| total == 1, None, None)
        .unwrap();
    assert_eq!(trace.operation, operation);
    assert_eq!(preview.operation(), &operation);
    assert_eq!(preview.seek_cache_stats(), stats);
    assert_eq!(preview.snapshot(), &shown);

    let expected = cold.seek(0.5).unwrap();
    assert_ne!(expected.motion_positions, shown.motion_positions);
    preview.seek_with_trace(0.5, PARAM, |_, _| true).unwrap();
    assert_eq!(preview.snapshot(), expected);
}

#[test]
fn cancelling_the_first_tail_does_not_publish_an_unplayed_zero() {
    let mut preview = combined_cache_preview();
    let mut cold = combined_cache_preview();
    let shown = preview.seek(0.005).unwrap().clone();
    assert!(matches!(
        preview.advance_to_with_progress(0.01, |done, total| done < total),
        Err(zipzi_animation::AnimationError::SeekCancelled)
    ));
    assert_eq!(preview.snapshot(), &shown);
    for time in [0., 0.005, 1. / 60.] {
        assert_eq!(
            preview.advance_to_with_progress(time, |_, _| true).unwrap(),
            cold.seek(time).unwrap()
        );
    }
}

#[test]
fn canonical_playback_cancellation_resumes_without_skipping_simulation_steps() {
    let mut preview = combined_cache_preview();
    let mut cold = combined_cache_preview();
    preview.advance_to_with_progress(1., |_, _| true).unwrap();
    assert!(matches!(
        preview.advance_to_with_progress(4., |done, _| done < 37),
        Err(zipzi_animation::AnimationError::SeekCancelled)
    ));
    assert_eq!(preview.snapshot().time, 97. / 60.);
    assert_eq!(
        preview.advance_to_with_progress(4., |_, _| true).unwrap(),
        cold.seek(4.).unwrap()
    );
    let before = preview.snapshot().clone();
    for time in [f32::NAN, -1., 1_000_001. / 60.] {
        assert!(preview.advance_to_with_progress(time, |_, _| true).is_err());
        assert_eq!(preview.snapshot(), &before);
    }
    preview.schedule_parameter_input(PARAM, 4.5, 0.3).unwrap();
    cold.schedule_parameter_input(PARAM, 4.5, 0.3).unwrap();
    assert_eq!(
        preview.advance_to_with_progress(5., |_, _| true).unwrap(),
        cold.seek(5.).unwrap()
    );
}

#[test]
fn display_samples_reuse_full_steps_and_match_cold_seek() {
    for hz in [75, 120, 144] {
        let mut live = combined_cache_preview();
        let mut cold = combined_cache_preview();
        live.set_seek_cache_budget(0);
        cold.set_seek_cache_budget(0);
        for frame in 1..=hz * 3 {
            let time = frame as f32 / hz as f32;
            let mut steps = 0;
            let actual = live
                .advance_to_with_progress(time, |_, total| {
                    steps = total;
                    true
                })
                .unwrap();
            assert_eq!(actual, cold.seek(time).unwrap(), "{hz} Hz frame {frame}");
            assert!(steps <= 2, "{hz} Hz frame {frame} replayed {steps} steps");
        }
        // A fractional seek can also resume without replaying old history.
        let shown = live.seek(1.007).unwrap().clone();
        let operation = live.operation().clone();
        let stats = live.seek_cache_stats();
        assert_eq!(
            live.advance_to_with_progress(1.007, |done, total| (done, total) == (0, 0))
                .unwrap(),
            &shown
        );
        assert_eq!(live.operation(), &operation);
        assert_eq!(live.seek_cache_stats(), stats);
        assert_eq!(
            live.advance_to_with_progress(1.014, |_, total| {
                assert_eq!(total, 1);
                true
            })
            .unwrap(),
            cold.seek(1.014).unwrap()
        );
    }
}

#[test]
fn fractional_sampling_cancellation_and_schedule_changes_preserve_canonical_history() {
    let mut live = combined_cache_preview();
    let mut cold = combined_cache_preview();
    live.advance_to_with_progress(1.007, |_, _| true).unwrap();
    let before = live.snapshot().clone();
    assert!(live.advance_to_with_progress(1.01, |_, _| false).is_err());
    assert_eq!(live.snapshot(), &before);
    assert!(live
        .advance_to_with_progress(1.025, |done, total| done < total)
        .is_err());
    assert_eq!(live.snapshot(), cold.seek(61. / 60.).unwrap());
    assert_eq!(
        live.advance_to_with_progress(1.033, |_, _| true).unwrap(),
        cold.seek(1.033).unwrap()
    );
    let expression = "00000000-0000-4000-8000-000000000e06";
    live.schedule_expression(expression, 1.033).unwrap();
    cold.schedule_expression(expression, 1.033).unwrap();
    for time in [1.04, 1.05, 0.007, 0.014, 0., 0.008, 0.02] {
        assert_eq!(
            live.advance_to_with_progress(time, |_, _| true).unwrap(),
            cold.seek(time).unwrap()
        );
    }
}
