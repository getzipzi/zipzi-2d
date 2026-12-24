use super::common::*;
use zipzi_animation::{MotionOperationKind, MotionPreview};
use zipzi_core::Parameter;
use zipzi_project::{import_expression3, import_motion3, import_physics3};

#[test]
fn canonical_sampling_reports_playback_local_time_distinct_from_raw_curve() {
    let mut source: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    source["Meta"]["Loop"] = false.into();
    let imported = import_motion3(&document(), MOTION, "Linear", &source.to_string()).unwrap();
    let mut playback = MotionPreview::new(&imported.candidate);
    let mut raw = zipzi_animation::MotionEditingPreview::new(&imported.candidate);
    playback.schedule_motion(MOTION, 0.0).unwrap();
    for time in [0.0_f32, 0.001, 0.25, 0.5, 0.75, 1.0] {
        let state = playback.seek(time).unwrap();
        // Cold canonical replay starts at 1/60, and an activation starts at its
        // first update. seek(0) evaluates zero but does not seed a replay cache.
        let expected_local_time = (time - 1.0 / 60.0).max(0.0);
        assert_eq!(state.time, time);
        assert!((state.motion_positions[0].local_time - expected_local_time).abs() < 1e-6);
        assert!((state.parameters[PARAM] - expected_local_time).abs() < 1e-6);
        assert!((raw.sample(Some(MOTION), time).unwrap().parameters[PARAM] - time).abs() < 1e-6);
    }
}

#[test]
fn canonical_cycles_keep_the_activation_tick_and_fire_the_first_local_key_on_time() {
    // 120 ticks of motion plus the two-tick loop tail, as in the Hair recording.
    let mut source: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    source["Meta"]["Duration"] = 2.into();
    source["Meta"]["Fps"] = 30.into();
    source["Curves"][0]["Segments"] = serde_json::json!([0, 0, 0, 2, 1]);
    source["Meta"]["UserDataCount"] = 1.into();
    source["Meta"]["TotalUserDataSize"] = 4.into();
    source["UserData"] = serde_json::json!([{"Time":1_f32/60., "Value":"tick"}]);
    let doc = import_motion3(&document(), MOTION, "Clock", &source.to_string())
        .unwrap()
        .candidate;
    let mut player = MotionPreview::new(&doc);
    player.schedule_motion(MOTION, 0.).unwrap();
    for tick in 1..=246 {
        let frame = player
            .advance_to_with_progress(tick as f32 / 60., |_, _| true)
            .unwrap();
        let position = &frame.motion_positions[0];
        // An exact end still belongs to the preceding cycle.
        let cycle = (tick - 2).max(0) / 122;
        let origin = 1 + 122 * cycle;
        let local = tick - origin;
        assert_eq!(position.loop_index, cycle as u64, "tick {tick}");
        assert_eq!(position.local_time, local as f32 / 60., "tick {tick}");
        assert_eq!(position.cycle_origin, origin as f32 / 60., "tick {tick}");
        if local <= 120 {
            assert_eq!(frame.parameters[PARAM], local as f32 / 120., "tick {tick}");
        }
        assert_eq!(
            frame.fired_events.len(),
            usize::from(local == 1),
            "tick {tick}"
        );
    }
    let first_key = 124_f32 / 60.;
    assert!(player
        .seek(first_key.next_down())
        .unwrap()
        .fired_events
        .is_empty());
    assert_eq!(player.seek(first_key).unwrap().fired_events.len(), 1);
    assert!(player
        .seek(first_key.next_up())
        .unwrap()
        .fired_events
        .is_empty());

    // A single update that spans two full cycles must include the same key.
    player.reset();
    player.advance(0.).unwrap();
    let frame = player.advance(245. / 60.).unwrap();
    assert_eq!(frame.motion_positions[0].loop_index, 2);
    assert_eq!(frame.motion_positions[0].local_time, 1. / 60.);
    assert_eq!(frame.fired_events.len(), 3);
}

#[test]
fn bypassing_motion_fades_preserves_expression_blending_across_seeks() {
    let mut source: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    source["Curves"][0]["FadeInTime"] = 1.into();
    let state = import_motion3(&document(), MOTION, "Faded", &source.to_string())
        .unwrap()
        .candidate;
    let expression = "00000000-0000-4000-8000-000000000d04";
    let state = import_expression3(&state, expression, "Add", r#"{"Type":"Live2D Expression","FadeInTime":0,"Parameters":[{"Id":"ParamX","Value":0.2,"Blend":"Add"}]}"#).unwrap().candidate;
    let mut preview = MotionPreview::new(&state);
    preview.schedule_motion(MOTION, 0.).unwrap();
    preview.schedule_expression(expression, 0.).unwrap();
    let faded = preview.seek(0.15).unwrap().parameters[PARAM];
    preview.set_motion_fades_enabled(false);
    for time in [0.15, 0.5, 0.15] {
        let frame = preview.seek(time).unwrap();
        let raw = frame.motion_positions[0].local_time;
        assert!((frame.parameters[PARAM] - (raw + 0.2)).abs() < 1e-5);
        if time == 0.15 {
            let unfaded = frame.parameters[PARAM];
            assert!(unfaded > faded + 0.05, "faded {faded}, unfaded {unfaded}");
        }
    }
    preview.set_motion_fades_enabled(true);
    assert_eq!(preview.seek(0.15).unwrap().parameters[PARAM], faded);
}

#[test]
fn operation_identity_distinguishes_zero_time_actions_and_failed_seek() {
    let mut preview = MotionPreview::new(&document());
    let preview_id = preview.operation().preview_id.clone();
    assert_eq!(preview.operation().sequence, 0);
    assert!(matches!(
        preview.operation().kind,
        MotionOperationKind::Created
    ));
    preview.reset();
    assert_eq!(preview.operation().sequence, 1);
    assert!(matches!(
        preview.operation().kind,
        MotionOperationKind::Reset
    ));
    preview.advance(0.0).unwrap();
    assert_eq!(preview.operation().sequence, 2);
    assert!(matches!(
        preview.operation().kind,
        MotionOperationKind::Advance { dt: 0.0 }
    ));
    preview.seek(0.0).unwrap();
    assert_eq!(preview.operation().sequence, 3);
    assert!(matches!(
        preview.operation().kind,
        MotionOperationKind::Seek {
            requested_time: 0.0
        }
    ));
    let before_failure = preview.operation().clone();
    assert!(preview.seek(f32::NAN).is_err());
    assert_eq!(preview.operation(), &before_failure);
    preview.stabilize_physics();
    assert_eq!(preview.operation().sequence, 4);
    assert_eq!(preview.operation().preview_id, preview_id);
    assert!(matches!(
        preview.operation().kind,
        MotionOperationKind::StabilizePhysics
    ));
}

#[test]
fn physics_inputs_replay_with_seek_without_editing_document() {
    let mut builder = document().builder();
    let y = "00000000-0000-4000-8000-000000000d0a";
    builder
        .create_parameter(Parameter {
            id: y.into(),
            runtime_id: "ParamY".into(),
            name: "Y".into(),
            minimum: -1.0,
            maximum: 1.0,
            default_value: 0.0,
            ..Default::default()
        })
        .unwrap();
    let doc = builder.freeze().unwrap().state;
    let physics = import_physics3(
        &doc,
        "00000000-0000-4000-8000-000000000d0b",
        THIRTY_PHYSICS3,
    )
    .unwrap()
    .candidate;
    let content = physics.content_id();
    let mut preview = MotionPreview::new(&physics);
    let mut time = 0.0f32;
    for (dt, input) in [
        (1.0 / 60.0, 0.0),
        (1.0 / 60.0, 1.0),
        (1.0 / 60.0, 1.0),
        (1.0 / 60.0, -1.0),
        (1.0 / 30.0, -1.0),
        (0.1, 0.0),
    ] {
        time += dt;
        preview
            .schedule_parameter_input(PARAM, time, input)
            .unwrap();
    }
    let first = preview.seek(time).unwrap().parameters[y];
    let second = preview.seek(time).unwrap().parameters[y];
    assert_eq!(first, second);
    assert_eq!(physics.content_id(), content);
}

#[test]
fn disabling_a_stabilized_group_restores_the_pre_physics_parameter() {
    use zipzi_core::document::{PhysicsPatch, PhysicsProperty, PhysicsRigPatch};
    let output = "00000000-0000-4000-8000-000000000d0a";
    let mut builder = document().builder();
    builder
        .create_parameter(Parameter {
            id: output.into(),
            runtime_id: "ParamY".into(),
            minimum: -1.,
            maximum: 1.,
            ..Default::default()
        })
        .unwrap();
    let state = import_physics3(&builder.freeze().unwrap().state, MOTION, THIRTY_PHYSICS3)
        .unwrap()
        .candidate;
    let asset = state.physics().as_ref().unwrap();
    let mut builder = state.builder();
    builder
        .patch_physics(&PhysicsPatch {
            asset_id: asset.id.clone(),
            asset_changes: vec![],
            rig: Some(PhysicsRigPatch {
                group_id: asset.data.settings[0].id.clone(),
                changes: vec![PhysicsProperty::Enabled(false)],
            }),
        })
        .unwrap();
    let disabled = builder.freeze().unwrap().state;
    let mut preview = MotionPreview::interactive(&state, 7);
    preview.set_base_parameter(output, 0.75).unwrap();
    preview.set_physics_stabilized_start(true);
    assert_eq!(preview.seek(0.).unwrap().parameters[output], 0.);
    assert_eq!(preview.seek(1.).unwrap().parameters[output], 0.);
    assert!(preview.retarget_interactive_physics(&disabled, 1.).unwrap());
    assert_eq!(preview.snapshot().parameters[output], 0.75);
    assert_eq!(
        preview
            .advance_to_with_progress(2., |_, _| true)
            .unwrap()
            .parameters[output],
        0.75
    );
}

#[test]
fn expression_then_physics_replays_in_one_preview() {
    let mut builder = document().builder();
    let y = "00000000-0000-4000-8000-000000000d0c";
    builder
        .create_parameter(Parameter {
            id: y.into(),
            runtime_id: "ParamY".into(),
            name: "Y".into(),
            minimum: -1.0,
            maximum: 1.0,
            default_value: 0.0,
            ..Default::default()
        })
        .unwrap();
    let expression_id = "00000000-0000-4000-8000-000000000d0d";
    let source = r#"{"Type":"Live2D Expression","FadeInTime":0,"Parameters":[{"Id":"ParamX","Value":0.75,"Blend":"Add"}]}"#;
    let doc = builder.freeze().unwrap().state;
    let doc = import_expression3(&doc, expression_id, "Add", source)
        .unwrap()
        .candidate;
    let doc = import_physics3(
        &doc,
        "00000000-0000-4000-8000-000000000d0e",
        MISSING_PHYSICS3,
    )
    .unwrap()
    .candidate;
    let mut preview = MotionPreview::new(&doc);
    preview.schedule_expression(expression_id, 0.0).unwrap();
    assert_eq!(preview.advance(1.0 / 60.0).unwrap().parameters[PARAM], 0.75);
    preview.advance(1.0 / 60.0).unwrap();
    let third = preview.advance(1.0 / 60.0).unwrap().clone();
    assert_eq!(third.active_expressions, vec![expression_id.to_string()]);
    assert!(third.parameters[y].abs() > 0.01);
    let first_seek = preview.seek(0.05).unwrap().parameters[y];
    assert_eq!(preview.seek(0.05).unwrap().parameters[y], first_seek);
}

#[test]
fn loop_v2_matches_official_framework_frames() {
    let imported = import_motion3(&document(), MOTION, "Loop", LOOP_MOTION3).unwrap();
    let mut preview = MotionPreview::new(&imported.candidate);
    preview.schedule_motion(MOTION, 0.0).unwrap();
    for (dt, expected) in [
        (0.25, 0.0),
        (0.25, 0.25),
        (0.5, 0.75),
        (0.25, 1.0),
        (0.25, 0.5),
        (0.25, 1.0),
        (0.5, 0.5),
    ] {
        let state = preview.advance(dt).unwrap();
        assert!(
            (state.parameters[PARAM] - expected).abs() < 0.00002,
            "time={} actual={} expected={expected}",
            state.time,
            state.parameters[PARAM]
        );
    }
    let first_seek = preview.seek(2.25).unwrap().parameters[PARAM];
    assert_eq!(preview.seek(2.25).unwrap().parameters[PARAM], first_seek);
    preview.clear_seek_cache();
    let before_cancel = preview.snapshot().clone();
    let mut updates = Vec::new();
    assert_eq!(
        preview
            .seek_with_progress(1.0, |done, total| {
                updates.push((done, total));
                done < 3
            })
            .unwrap_err(),
        zipzi_animation::AnimationError::SeekCancelled
    );
    assert_eq!(preview.snapshot(), &before_cancel);
    assert_eq!(updates[0], (0, 60));
    assert_eq!(
        preview.seek_with_progress(1.0, |_, _| true).unwrap().time,
        1.0
    );
    assert!(imported.candidate.motion(MOTION).is_some());
}

#[test]
fn event_cursor_and_virtual_target_diagnostics_are_explicit() {
    let imported = import_motion3(&document(), MOTION, "Typed", TYPED_MOTION3).unwrap();
    let mut preview = MotionPreview::new(&imported.candidate);
    preview.schedule_motion(MOTION, 0.0).unwrap();
    preview.advance(0.0).unwrap();
    assert!(preview.advance(0.5).unwrap().fired_events.is_empty());
    assert_eq!(preview.advance(0.25).unwrap().fired_events[0].value, "你好");
    assert!(preview.advance(0.25).unwrap().fired_events.is_empty());
    let imported = import_motion3(
        &document(),
        "00000000-0000-4000-8000-000000000d04",
        "Missing",
        MINIMAL_MOTION3,
    )
    .unwrap();
    let mut preview = MotionPreview::new(&imported.candidate);
    preview
        .schedule_motion("00000000-0000-4000-8000-000000000d04", 0.0)
        .unwrap();
    assert!(!preview.advance(0.5).unwrap().diagnostics.is_empty());
}

#[test]
fn canonical_output_bound_covers_repeated_short_loops_and_large_diagnostics() {
    use zipzi_core::binary_wire::WireWrite;
    use zipzi_core::document::{
        MotionClipView, MotionEvent, MotionKey, MotionTrack, MotionTrackTarget,
    };
    let mut builder = document().builder();
    builder
        .create_motion(MotionClipView {
            id: MOTION.into(),
            name: "Short loop".into(),
            duration: 0.001,
            fps: 1000.,
            looping: true,
            restricted_beziers: false,
            fade_in: Some(1.),
            fade_out: Some(1.),
            execution_order: Vec::new(),
            track_order: vec![],
            tracks: vec![MotionTrack {
                before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                id: "00000000-0000-4000-8000-000000000d04".into(),
                target: MotionTrackTarget::Unresolved {
                    category: "Parameter".into(),
                    runtime_id: "r".repeat(8192),
                },
                initial: MotionKey {
                    id: "00000000-0000-4000-8000-000000000d05".into(),
                    time: 0.,
                    value: 0.,
                },
                segments: Default::default(),
                fade_in: None,
                fade_out: None,
                extensions: Default::default(),
            }]
            .into(),
            events: vec![MotionEvent {
                id: "00000000-0000-4000-8000-000000000d06".into(),
                time: 0.0005,
                value: "x".repeat(1024),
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
        .unwrap();
    let doc = builder.freeze().unwrap().state;
    let mut preview = MotionPreview::new(&doc);
    for _ in 0..4 {
        preview.schedule_motion(MOTION, 0.).unwrap();
    }
    let bound = preview.canonical_motion_output_bytes();
    for incremental in [false, true] {
        preview.reset();
        for time in [1. / 60., 2. / 60., 0.1, 0.105, 0.2] {
            let frame = if incremental {
                preview.advance_to_with_progress(time, |_, _| true).unwrap()
            } else {
                preview.seek(time).unwrap()
            };
            assert_eq!(frame.diagnostics.len(), 1);
            assert!(
                frame
                    .fired_events
                    .expansion_bytes()
                    .saturating_add(frame.diagnostics.expansion_bytes())
                    .saturating_add(frame.motion_positions.expansion_bytes())
                    <= bound
            );
        }
    }
}

const LINK_OUTPUT: &str = "00000000-0000-4000-8000-000000000d0c";
const LINK_EXPRESSION: &str = "00000000-0000-4000-8000-000000000d0d";

fn physics_with_character_link() -> (DocumentState, DocumentState) {
    use zipzi_core::{document::ExpressionBlend, function::*};
    const JOY: &str = "00000000-0000-4000-8000-000000000d0f";
    let mut b = document().builder();
    for (id, name, minimum) in [(JOY, "Joy", 0.), (LINK_OUTPUT, "ParamY", -1.)] {
        b.create_parameter(Parameter {
            id: id.into(),
            runtime_id: name.into(),
            name: name.into(),
            minimum,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
        .unwrap();
    }
    let doc = b.freeze().unwrap().state;
    let doc=import_expression3(&doc,LINK_EXPRESSION,"Base",r#"{"Type":"Live2D Expression","FadeInTime":0,"Parameters":[{"Id":"ParamX","Value":0.5,"Blend":"Overwrite"}]}"#).unwrap().candidate;
    let doc = import_physics3(
        &doc,
        "00000000-0000-4000-8000-000000000d0e",
        MISSING_PHYSICS3,
    )
    .unwrap()
    .candidate;
    let mut b = doc.builder();
    b.edit_function_batch(vec![
        FunctionEdit::ScalarKey {
            owner: CHARACTER_INSTANCE.into(),
            call: "add".into(),
            axis: JOY.into(),
            unit: Unit::Control,
            coordinate: 0.,
            value: 0.25,
        },
        FunctionEdit::ApplyControl {
            id: "result".into(),
            call: "add".into(),
            output: "value".into(),
            parameter: PARAM.into(),
            blend: ExpressionBlend::Add,
            weight: FunctionValue::Constant {
                unit: Unit::Weight,
                value: 1.,
            },
        },
    ])
    .unwrap();
    let linked = b.freeze().unwrap().state;
    (doc, linked)
}

#[test]
fn character_controls_read_expressions_before_physics_and_replay_once() {
    let (doc, linked) = physics_with_character_link();
    let mut actual = MotionPreview::new(&linked);
    actual.schedule_expression(LINK_EXPRESSION, 0.).unwrap();
    let mut reference = MotionPreview::new(&doc);
    reference.set_base_parameter(PARAM, 0.75).unwrap();
    let mut moved = false;
    for time in [0.05, 0.25, 1., 0.05, 0.25] {
        let state = actual.seek(time).unwrap();
        let expected = reference.seek(time).unwrap();
        assert_eq!(state.parameters[PARAM], 0.75);
        assert_eq!(
            state.parameters[LINK_OUTPUT],
            expected.parameters[LINK_OUTPUT]
        );
        moved |= state.parameters[LINK_OUTPUT].abs() > 0.01;
    }
    assert!(moved);
}

#[test]
fn stabilization_uses_linked_inputs_once_before_and_after_advancing() {
    let (doc, linked) = physics_with_character_link();
    let mut actual = MotionPreview::new(&linked);
    let mut reference = MotionPreview::new(&doc);
    reference.set_base_parameter(PARAM, 0.25).unwrap();
    for _ in 0..2 {
        actual.stabilize_physics();
        reference.stabilize_physics();
        assert_eq!(
            actual.snapshot().parameters,
            reference.snapshot().parameters
        );
        assert_eq!(
            actual.advance(0.05).unwrap().parameters,
            reference.advance(0.05).unwrap().parameters
        );
    }
    actual.set_physics_stabilized_start(true);
    reference.set_physics_stabilized_start(true);
    for t in [0., 0.05, 0.1, 0., 0.05] {
        assert_eq!(
            actual.seek(t).unwrap().parameters,
            reference.seek(t).unwrap().parameters
        );
        assert_eq!(
            actual.evaluate_drawables().unwrap().parameters[0].value,
            0.25
        );
    }
}
