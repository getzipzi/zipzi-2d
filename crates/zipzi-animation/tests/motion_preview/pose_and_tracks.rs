use super::common::*;
use std::sync::Arc;
use zipzi_animation::MotionPreview;
use zipzi_core::{Mesh, Parameter, Part, Vec2};
use zipzi_project::{import_motion3, import_pose3};

#[test]
fn pose_virtual_controls_follow_official_motion_and_pose_frames() {
    let mut builder = document().builder();
    builder
        .create_parameter(Parameter {
            id: "00000000-0000-4000-8000-000000000d05".into(),
            runtime_id: "ParamY".into(),
            name: "Y".into(),
            ..Default::default()
        })
        .unwrap();
    let part0 = "00000000-0000-4000-8000-000000000d06";
    let part1 = "00000000-0000-4000-8000-000000000d07";
    for (id, runtime) in [(part0, "Part0"), (part1, "Part1")] {
        builder
            .create_part(Part {
                id: id.into(),
                runtime_id: runtime.into(),
                name: runtime.into(),
                ..Default::default()
            })
            .unwrap();
    }
    let asset = "00000000-0000-4000-8000-000000000d09";
    builder
        .create_asset(zipzi_core::state::AssetRecord {
            id: asset.into(),
            name: String::new(),
            content: zipzi_core::state::AssetContent::Image {
                resource: Default::default(),
                width: 8,
                height: 8,
            },
        })
        .unwrap();
    for (index, part_id) in [part0, part1].iter().enumerate() {
        builder
            .create_mesh(Mesh {
                id: format!("00000000-0000-4000-8000-000000000d1{index}"),
                runtime_id: format!("Mesh{index}"),
                texture_asset_id: asset.into(),
                part_id: (*part_id).into(),
                vertex_ids: vec![1, 2, 3],
                base_positions: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(1.0, 0.0),
                    Vec2::new(0.0, 1.0),
                ],
                uvs: vec![Vec2::new(0.0, 0.0); 3],
                triangles: vec![[1, 2, 3]],
                ..Default::default()
            })
            .unwrap();
    }
    let doc = builder.freeze().unwrap().state;
    let imported = import_motion3(&doc, MOTION, "Swap", MINIMAL_MOTION3).unwrap();
    assert!(imported.diagnostics.is_empty());
    let imported = import_pose3(
        &imported.candidate,
        "00000000-0000-4000-8000-000000000d08",
        MINIMAL_POSE3,
    )
    .unwrap();
    assert!(imported.diagnostics.is_empty());
    let mut preview = MotionPreview::new(&imported.candidate);
    assert_eq!(preview.snapshot().part_opacities[part0], 1.0);
    assert_eq!(preview.snapshot().part_opacities[part1], 0.0);
    preview.schedule_motion(MOTION, 0.0).unwrap();
    for (time, part0_expected, part1_expected, model_expected, param_expected) in [
        (0.25, 0.7, 0.5, 0.3, 0.0),
        (0.5, 0.0, 1.0, 0.4, 0.25),
        (0.75, 0.0, 1.0, 0.5, 0.5),
    ] {
        let state = preview.advance(0.25).unwrap();
        assert!((state.time - time).abs() < 0.00001);
        assert!((state.part_opacities[part0] - part0_expected).abs() < 0.00001);
        assert!((state.part_opacities[part1] - part1_expected).abs() < 0.00001);
        assert!((state.model_opacity - model_expected).abs() < 0.00001);
        assert!((state.parameters[PARAM] - param_expected).abs() < 0.00001);
        let frame = preview.evaluate_drawables().unwrap();
        assert!((frame.drawables[0].opacity - part0_expected).abs() < 0.00001);
        assert!((frame.drawables[1].opacity - part1_expected).abs() < 0.00001);
    }
}

#[test]
fn pose_uses_real_parameter_when_part_runtime_id_matches() {
    let mut builder = document().builder();
    let part0 = "00000000-0000-4000-8000-000000000d06";
    let part1 = "00000000-0000-4000-8000-000000000d07";
    let control = "00000000-0000-4000-8000-000000000d05";
    builder
        .create_parameter(Parameter {
            id: control.into(),
            runtime_id: "Part0".into(),
            name: "Control".into(),
            minimum: 0.0,
            maximum: 1.0,
            default_value: 0.0,
            ..Default::default()
        })
        .unwrap();
    for (id, runtime) in [(part0, "Part0"), (part1, "Part1")] {
        builder
            .create_part(Part {
                id: id.into(),
                runtime_id: runtime.into(),
                name: runtime.into(),
                ..Default::default()
            })
            .unwrap();
    }
    let doc = builder.freeze().unwrap().state;
    let imported = import_motion3(&doc, MOTION, "Swap", MINIMAL_MOTION3).unwrap();
    let imported = import_pose3(
        &imported.candidate,
        "00000000-0000-4000-8000-000000000d08",
        MINIMAL_POSE3,
    )
    .unwrap();
    let mut preview = MotionPreview::new(&imported.candidate);
    assert_eq!(preview.snapshot().parameters[control], 1.0);
    assert!(!preview.snapshot().part_opacity_channels.contains_key(part0));
    preview.schedule_motion(MOTION, 0.0).unwrap();
    let state = preview.advance(0.25).unwrap();
    assert_eq!(state.parameters[control], 0.0);
    assert_eq!(state.part_opacity_channels[part1], 1.0);
    assert!((state.part_opacities[part0] - 0.7).abs() < 0.00001);
    assert!((state.part_opacities[part1] - 0.5).abs() < 0.00001);
}

#[test]
fn non_looping_motion_uses_natural_end_for_clip_and_track_fades() {
    for track_fade in [None, Some(0.5)] {
        let mut source: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
        source["Meta"]["Loop"] = false.into();
        source["Meta"]["FadeInTime"] = 0.0.into();
        source["Meta"]["FadeOutTime"] = 1.0.into();
        if let Some(fade) = track_fade {
            source["Curves"][0]["FadeOutTime"] = fade.into();
        }
        let imported = import_motion3(&document(), MOTION, "Fade", &source.to_string()).unwrap();
        let mut preview = MotionPreview::new(&imported.candidate);
        preview.schedule_motion(MOTION, 0.0).unwrap();
        preview.advance(0.0).unwrap();
        let weight = if track_fade.is_some() { 1.0 } else { 0.5 };
        assert!((preview.advance(0.5).unwrap().parameters[PARAM] - 0.5 * weight).abs() < 0.00001);
    }
}

#[test]
fn part_opacity_tracks_clamp_real_parameters() {
    let mut builder = document().builder();
    let part = "00000000-0000-4000-8000-000000000d06";
    builder
        .create_part(Part {
            id: part.into(),
            runtime_id: "ParamX".into(),
            name: "Part".into(),
            ..Default::default()
        })
        .unwrap();
    let mut source: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    source["Curves"][0]["Target"] = "PartOpacity".into();
    source["Curves"][0]["Segments"] = serde_json::json!([0, 2, 0, 1, 2]);
    let doc = builder.freeze().unwrap().state;
    let imported = import_motion3(&doc, MOTION, "Clamp", &source.to_string()).unwrap();
    let mut preview = MotionPreview::new(&imported.candidate);
    preview.schedule_motion(MOTION, 0.0).unwrap();
    assert_eq!(preview.advance(0.0).unwrap().parameters[PARAM], 1.0);
}

#[test]
fn loop_events_survive_multiple_cycles_and_failed_advance_is_atomic() {
    let mut source: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    source["UserData"] = serde_json::json!([{"Time":0.5,"Value":"tick"}]);
    source["Meta"]["UserDataCount"] = 1.into();
    source["Meta"]["TotalUserDataSize"] = 4.into();
    let imported = import_motion3(&document(), MOTION, "Events", &source.to_string()).unwrap();
    let mut preview = MotionPreview::new(&imported.candidate);
    preview.schedule_motion(MOTION, 0.0).unwrap();
    preview.advance(0.0).unwrap();
    assert_eq!(preview.advance(0.75).unwrap().fired_events.len(), 1);
    assert_eq!(preview.advance(3.0).unwrap().fired_events.len(), 2);
    assert!(preview.advance(0.0).unwrap().fired_events.is_empty());
    let before = preview.snapshot().clone();
    assert_eq!(
        preview.advance(f32::MAX).unwrap_err(),
        zipzi_animation::AnimationError::EventLimit
    );
    assert_eq!(preview.snapshot(), &before);
}

#[test]
fn overlapping_activations_of_one_function_keep_separate_clocks_and_event_cursors() {
    let mut source: serde_json::Value = serde_json::from_str(TYPED_MOTION3).unwrap();
    source["Meta"]["FadeOutTime"] = 1.into();
    let doc = import_motion3(&document(), MOTION, "Idle", &source.to_string())
        .unwrap()
        .candidate;
    let before = doc.function_data().unwrap();
    let mut preview = MotionPreview::new(&doc);
    preview.schedule_motion(MOTION, 0.0).unwrap();
    preview.schedule_motion(MOTION, 0.125).unwrap();
    preview.advance(0.0).unwrap();
    preview.advance(0.125).unwrap();

    // The same authored event at local time 0.75 must fire once per activation.
    let first = preview.advance(0.625).unwrap();
    assert_eq!(first.motion_positions.len(), 2);
    assert_eq!(first.motion_positions[0].local_time, 0.75);
    assert_eq!(first.motion_positions[1].local_time, 0.625);
    assert_eq!(first.fired_events.len(), 1);
    let event = first.fired_events[0].clone();
    assert!(preview.advance(0.0).unwrap().fired_events.is_empty());
    assert_eq!(preview.advance(0.125).unwrap().fired_events, [event]);
    assert!(preview.advance(0.0).unwrap().fired_events.is_empty());

    preview.reset();
    assert!(preview.snapshot().active_motions.is_empty());
    assert_eq!(doc.function_data().unwrap(), before);
}

#[test]
fn editing_one_track_preserves_shared_snapshots_and_other_track_storage() {
    let imported = import_motion3(&document(), MOTION, "Shared", LOOP_MOTION3).unwrap();
    let original = imported.candidate;
    let mut clip = original.motion(MOTION).unwrap().clone();
    let mut second = clip.tracks[0].clone();
    second.id = "00000000-0000-4000-8000-000000000d99".into();
    second.initial.id = uuid::Uuid::new_v4().to_string();
    for segment in Arc::make_mut(&mut second.segments) {
        segment.end_mut().id = uuid::Uuid::new_v4().to_string();
    }
    clip.tracks.push(second);
    let mut builder = original.builder();
    builder.replace_motion(clip).unwrap();
    let original = builder.freeze().unwrap().state;
    let mut candidate = original.builder();
    assert!(std::ptr::eq(
        original.motion(MOTION).unwrap(),
        candidate.motion(MOTION).unwrap()
    ));
    let mut clip = candidate.motion(MOTION).unwrap().clone();
    let before = original.motion(MOTION).unwrap();
    let segment = &mut Arc::make_mut(&mut clip.tracks[0].segments)[0];
    let key_id = segment.end().id.clone();
    *segment = zipzi_core::document::MotionSegment::new(
        zipzi_core::document::MotionKey {
            id: key_id,
            time: 1.0,
            value: 0.25,
        },
        zipzi_core::document::MotionCurve::Linear {},
    );
    assert!(!Arc::ptr_eq(
        &clip.tracks[0].segments,
        &before.tracks[0].segments
    ));
    assert!(Arc::ptr_eq(
        &clip.tracks[1].segments,
        &before.tracks[1].segments
    ));
    candidate.replace_motion(clip).unwrap();
    let candidate = candidate.freeze().unwrap();
    assert_eq!(candidate.writes.records().len(), 1);
    let candidate = candidate.state;
    assert_eq!(
        original.motion(MOTION).unwrap().tracks[0].segments[0]
            .end()
            .value,
        1.0
    );
    assert_eq!(
        candidate.motion(MOTION).unwrap().tracks[0].segments[0]
            .end()
            .value,
        0.25
    );
}

fn registered_document(track_fades: bool) -> DocumentState {
    use zipzi_core::document::{MotionGroup, MotionRegistration};
    let mut curve =
        serde_json::json!({"Target":"Parameter", "Id":"ParamX", "Segments":[0,1,0,4,1]});
    if track_fades {
        curve["FadeInTime"] = 0.into();
        curve["FadeOutTime"] = 0.into();
    }
    let source = serde_json::json!({"Version":3,"Meta":{"Duration":4,"Fps":30,"Loop":true,
        "AreBeziersRestricted":true,"CurveCount":1,"TotalSegmentCount":1,"TotalPointCount":2,
        "FadeInTime":2,"FadeOutTime":2,"UserDataCount":0,"TotalUserDataSize":0},"Curves":[curve]});
    let doc = import_motion3(&document(), MOTION, "Registered", &source.to_string())
        .unwrap()
        .candidate;
    let mut builder = doc.builder();
    builder
        .set_motion_groups(vec![MotionGroup {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Idle".into(),
            entries: [
                (None, None),
                (Some(0.0), Some(0.0)),
                (Some(1.0), Some(0.25)),
            ]
            .into_iter()
            .map(|(fade_in, fade_out)| MotionRegistration {
                id: uuid::Uuid::new_v4().to_string(),
                clip_id: MOTION.into(),
                fade_in,
                fade_out,
                sound: None,
                extensions: Default::default(),
            })
            .collect(),
        }])
        .unwrap();
    builder.freeze().unwrap().state
}

#[test]
fn registration_fades_are_per_activation_and_track_fades_take_precedence() {
    for (entry, expected) in [(0, 0.14644662), (1, 1.0), (2, 0.5)] {
        let doc = registered_document(false);
        let mut preview = MotionPreview::new(&doc);
        preview.schedule_motion_entry("Idle", entry, 0.0).unwrap();
        preview.advance(0.0).unwrap();
        assert!((preview.advance(0.5).unwrap().parameters[PARAM] - expected).abs() < 1e-6);
        assert_eq!(doc.motion(MOTION).unwrap().fade_in, Some(2.0));
    }
    let mut preview = MotionPreview::new(&registered_document(true));
    preview.schedule_motion_entry("Idle", 2, 0.0).unwrap();
    assert_eq!(preview.advance(0.0).unwrap().parameters[PARAM], 1.0);

    // The same clip's outgoing registration must keep its own short fade-out.
    let mut preview = MotionPreview::new(&registered_document(false));
    preview.schedule_motion_entry("Idle", 2, 0.0).unwrap();
    preview.schedule_motion_entry("Idle", 0, 1.0).unwrap();
    preview.advance(0.0).unwrap();
    preview.advance(1.0).unwrap();
    assert_eq!(preview.snapshot().active_motions.len(), 2);
    assert_eq!(preview.advance(0.3).unwrap().active_motions.len(), 1);
    let mut preview = MotionPreview::new(&registered_document(false));
    preview.schedule_motion_entry("Idle", 0, 0.0).unwrap();
    preview.schedule_motion_entry("Idle", 1, 1.0).unwrap();
    preview.advance(0.0).unwrap();
    preview.advance(1.0).unwrap();
    assert_eq!(preview.advance(0.3).unwrap().active_motions.len(), 2);
}

#[test]
fn turn_uses_the_control_input_even_when_only_rotation_reads_an_extra_node() {
    use zipzi_core::{evaluation::EvaluatedRigPose, function::*};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/properties/turn-v53.zipzi");
    let loaded = zipzi_project::ProjectIo::new(std::env::temp_dir(), Default::default())
        .load(&path, || true)
        .unwrap();
    let doc = &loaded.document;
    let key = |name| doc.parameter_by_runtime_id(name).unwrap().id.clone();
    let head = "59000000-0000-4000-8000-000000000002";
    let index = doc
        .rig()
        .unwrap()
        .bones
        .iter()
        .position(|b| b.id == head)
        .unwrap();
    let y = key("ParamY");
    for indirect in [false, true] {
        let mut b = doc.builder();
        b.edit_functions(|g, _| {
            let unit = Unit::Degrees;
            g.functions.insert(
                "const20".into(),
                FunctionDef::ScalarOp(ScalarOp::Constant { unit, value: 20. }),
            );
            let Some(FunctionDef::Composite(turn)) = g.functions.get_mut("HeadTurn") else {
                unreachable!()
            };
            turn.inputs.push(Input {
                id: "end".into(),
                name: "End".into(),
                domain: Domain::Value { unit },
            });
            let angle = turn.calls.iter_mut().find(|c| c.id == "angle").unwrap();
            angle
                .arguments
                .insert("b".into(), Argument::Input("end".into()));
            let Some(FunctionDef::Composite(root)) = g.functions.get_mut(CHARACTER_INSTANCE) else {
                unreachable!()
            };
            root.calls.push(Call {
                id: "twenty".into(),
                function_id: "const20".into(),
                ..Default::default()
            });
            let call = root.calls.iter_mut().find(|c| c.id == "head").unwrap();
            call.arguments
                .insert("x".into(), Argument::Input(y.clone()));
            call.arguments.insert(
                "end".into(),
                if indirect {
                    Argument::Output {
                        call_id: "twenty".into(),
                        output_id: "value".into(),
                    }
                } else {
                    Argument::Constant { unit, value: 20. }
                },
            );
            Ok(())
        })
        .unwrap();
        let state = b.freeze().unwrap().state;
        let mut preview = MotionPreview::new(&state);
        preview.set_base_parameter(&y, 0.5).unwrap();
        preview.set_base_parameter(&key("EyeOpen"), 0.).unwrap();
        let mut pose = EvaluatedRigPose::default();
        let snapshot = preview.seek(0.5).unwrap().clone();
        assert_ne!(
            snapshot.parameters[&y], 0.5,
            "physics must change the shared input"
        );
        assert_eq!(snapshot.parameters[&key("Amount")], 0.5);
        preview.evaluate_drawables_with_pose(&mut pose).unwrap();
        assert_eq!(pose.locals[index].rotation, 15.);
        let operation = preview.operation().clone();
        let cache = preview.seek_cache_stats();
        let (_, trace) = preview
            .observe_with_trace(0.5, head, |_, n| n == 1, Some(&mut pose), None)
            .unwrap();
        assert_eq!(preview.operation(), &operation);
        assert_eq!(preview.seek_cache_stats(), cache);
        assert_eq!(preview.snapshot(), &snapshot);
        assert_eq!(pose.locals[index].rotation, 15.);
        assert!(trace
            .contributions
            .iter()
            .any(|row| trace.sources[row.source].record == "turn-link" && row.value == Some(10.)));
    }
}

#[test]
fn motion_mix_belongs_to_the_source_and_never_compounds_over_frames() {
    use zipzi_core::function::MixMode::*;
    use zipzi_core::state::PropertyHost;
    let original = import_motion3(&document(), MOTION, "Mix", LOOP_MOTION3)
        .unwrap()
        .candidate;
    for (clip_mode, local, expected) in [
        (Additive, None, 0.75),
        (Multiply, None, 0.125),
        (Additive, Some(Override), 0.75),
        (Override, Some(Multiply), 0.5),
    ] {
        let mut clip = original.motion(MOTION).unwrap().clone();
        clip.fade_in = Some(0.);
        let mut builder = original.builder();
        builder.replace_motion(clip).unwrap();
        builder
            .set_function_mix(PropertyHost::Motion(MOTION), Some(clip_mode))
            .unwrap();
        builder
            .set_function_mix(PropertyHost::Parameter(PARAM), local)
            .unwrap();
        let doc = builder.freeze().unwrap().state;
        let mut preview = MotionPreview::new(&doc);
        preview.set_base_parameter(PARAM, 0.25).unwrap();
        preview.schedule_motion(MOTION, 0.).unwrap();
        preview.advance(0.).unwrap();
        preview.advance(0.25).unwrap();
        let value = preview.advance(0.25).unwrap().parameters[PARAM];
        assert!(
            (value - expected).abs() < 1e-5,
            "{clip_mode:?} {local:?}: {value}"
        );
    }
}

#[test]
fn overlapping_motions_mix_the_same_parameter_in_activation_order() {
    use zipzi_core::{function::MixMode::*, state::PropertyHost};
    const SECOND: &str = "00000000-0000-4000-8000-000000000d04";
    let mut first: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    first["Meta"]["FadeOutTime"] = 1.into();
    let first = import_motion3(&document(), MOTION, "First", &first.to_string())
        .unwrap()
        .candidate;
    let mut second: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    second["Curves"][0]["Segments"][1] = 0.5.into();
    let doc = import_motion3(&first, SECOND, "Second", &second.to_string())
        .unwrap()
        .candidate;
    for (mode, expected) in [(Override, 0.5), (Additive, 0.75), (Multiply, 0.125)] {
        let mut builder = doc.builder();
        builder
            .set_function_mix(PropertyHost::Motion(SECOND), Some(mode))
            .unwrap();
        let state = builder.freeze().unwrap().state;
        let mut preview = MotionPreview::new(&state);
        preview.schedule_motion(MOTION, 0.).unwrap();
        preview.schedule_motion(SECOND, 0.25).unwrap();
        preview.advance(0.).unwrap();
        let frame = preview.advance(0.25).unwrap();
        assert_eq!(frame.motion_positions.len(), 2);
        assert!(
            (frame.parameters[PARAM] - expected).abs() < 1e-6,
            "{mode:?}"
        );
    }
}

#[test]
fn neutral_relative_motion_preserves_overlapping_override_fade() {
    use zipzi_core::{function::MixMode, state::PropertyHost};
    const SECOND: &str = "00000000-0000-4000-8000-000000000d04";
    let mut incoming: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
    incoming["Meta"]["FadeInTime"] = 1.into();
    incoming["Curves"][0]["Segments"][1] = 1.into();
    let original = import_motion3(&document(), SECOND, "Incoming", &incoming.to_string())
        .unwrap()
        .candidate;
    let play = |state: &DocumentState| {
        let mut preview = MotionPreview::new(state);
        if state.motion(MOTION).is_some() {
            preview.schedule_motion(MOTION, 0.).unwrap();
        }
        preview.schedule_motion(SECOND, 0.25).unwrap();
        [0., 0.25, 0.25, 0.25, 0.25].map(|dt| preview.advance(dt).unwrap().parameters[PARAM])
    };
    let baseline = play(&original);
    for (mode, neutral) in [(MixMode::Additive, 0.), (MixMode::Multiply, 1.)] {
        let mut outgoing: serde_json::Value = serde_json::from_str(LOOP_MOTION3).unwrap();
        outgoing["Meta"]["FadeOutTime"] = 1.into();
        outgoing["Curves"][0]["Segments"][1] = neutral.into();
        outgoing["Curves"][0]["Segments"][4] = neutral.into();
        let mut builder = import_motion3(&original, MOTION, "Outgoing", &outgoing.to_string())
            .unwrap()
            .candidate
            .builder();
        builder
            .set_function_mix(PropertyHost::Motion(MOTION), Some(mode))
            .unwrap();
        assert_eq!(play(&builder.freeze().unwrap().state), baseline, "{mode:?}");
    }
}
