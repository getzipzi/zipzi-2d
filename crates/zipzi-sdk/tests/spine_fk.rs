use super::{id, session};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap, fs, path::Path};
use zipzi_core::{DrawableFrame, FrameEvaluator};
use zipzi_project::ResourceStore;

#[test]
fn sampled_slot_keys_preserve_clamped_bezier_playback_and_can_be_retimed() {
    use zipzi_contract::kernel_commands::{MotionCurveEdit, MotionKeyMove, MotionKeyRef};
    use zipzi_core::{
        document::{MotionClipView, MotionPoint},
        skeleton::{BoundChannel, SlotColorChannel},
    };

    fn track(clip: &MotionClipView, channel: SlotColorChannel) -> &BoundChannel {
        clip.skeletal
            .as_ref()
            .unwrap()
            .channels
            .scalars
            .iter()
            .find(|t| t.channel == channel.into_channel())
            .unwrap()
    }

    let handles: Vec<_> = [-1., 1., 1., 1., 2., 0., 0.]
        .into_iter()
        .flat_map(|v| [0.3, v, 0.7, v])
        .collect();
    let source = json!({
        "skeleton": {"spine": "4.2.43"}, "bones": [{"name":"root"}],
        "slots": [{"name":"face","bone":"root"}],
        "animations": {"tint": {"slots": {"face": {"rgba2": [
            {"light":"ffffffff","dark":"000000","curve":handles},
            {"time":1,"light":"ffffffff","dark":"000000"}
        ]}}}}
    });
    let mut session = session();
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.import_spine(id(2).into(), &source.to_string(), "", &HashMap::new())?;
            Ok(())
        })
        .unwrap();
    session
        .publish(draft.prepare("Import tint").unwrap())
        .unwrap();
    let before = session.snapshot().clone();
    let clip = before.document().skeletal_motion_by_name("tint").unwrap();
    for (channel, time, bounded, key_id) in [
        (SlotColorChannel::Red, 0.235, 0., id(99)),
        (SlotColorChannel::DarkRed, 0.765, 1., id(100)),
    ] {
        let original = track(clip, channel);
        let moved_time = time + 0.02;
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.edit_motion_curve(
                    &clip.id,
                    MotionCurveEdit::WriteSlotColorKey {
                        slot: original.target.clone(),
                        channel,
                        track_id: id(98),
                        key_id: key_id.clone(),
                        time,
                        value: None,
                    },
                )?;
                let document = edit.read_document()?;
                let written = track(document.motion(&clip.id).unwrap(), channel);
                let (_, point) = written.keys().find(|(id, _)| *id == key_id).unwrap();
                assert_eq!(
                    point,
                    MotionPoint {
                        time,
                        value: bounded
                    }
                );
                for i in 0..=200 {
                    let t = i as f32 / 200.;
                    let sample = |curve| {
                        zipzi_animation::skeletal::sample_scalar_curve(curve, t, 0.).clamp(0., 1.)
                    };
                    assert!(
                        (sample(&written.curve) - sample(&original.curve)).abs() < 1e-5,
                        "{channel:?} @ {t}"
                    );
                }
                edit.edit_motion_curve(
                    &clip.id,
                    MotionCurveEdit::MoveKeys(vec![MotionKeyMove {
                        key: MotionKeyRef {
                            track_id: original.id.clone(),
                            key_id: key_id.clone(),
                        },
                        point: MotionPoint {
                            time: moved_time,
                            ..point
                        },
                    }]),
                )
            })
            .unwrap();
        session
            .publish(draft.prepare("Retime sampled key").unwrap())
            .unwrap();
        let moved = track(
            session.snapshot().document().motion(&clip.id).unwrap(),
            channel,
        );
        assert_eq!(
            moved.keys().find(|(id, _)| *id == key_id).unwrap().1.time,
            moved_time
        );
    }
}

#[test]
fn scale_time_preserves_imported_ties_and_rejects_new_collisions() {
    let start = 0.7000001_f32;
    let adjacent = start.next_up();
    let bone = |end| {
        json!({"root": {"translatex": [
            {"time": start, "value": 1},
            {"time": end, "value": 2},
            {"time": 1, "value": 3}
        ]}})
    };
    let order = |end| json!([{"time":start},{"time":end},{"time":1}]);
    let source = json!({
        "skeleton": {"spine": "4.3.26"},
        "bones": [{"name": "root"}],
        "animations": {
            "scalar_collision": {"bones": bone(adjacent)},
            "order_collision": {"drawOrder": order(adjacent)},
            "existing_ties": {"bones": bone(start), "drawOrder": order(start)}
        }
    });
    let mut s = session();
    let mut import = s.begin_draft();
    import
        .batch(import.source(), |edit| {
            edit.import_spine(id(2).into(), &source.to_string(), "", &HashMap::new())?;
            Ok(())
        })
        .unwrap();
    s.publish(import.prepare("Import tracks").unwrap()).unwrap();
    let baseline = s.snapshot().clone();
    let scale = zipzi_sdk::MotionCurveEdit::ScaleTime { duration: 0.75 };
    for name in ["scalar_collision", "order_collision"] {
        let clip = baseline.document().skeletal_motion_by_name(name).unwrap();
        let history = s.history_state();
        let mut draft = s.begin_draft();
        let error = draft
            .batch(draft.source(), |edit| {
                edit.edit_motion_curve(&clip.id, scale.clone())
            })
            .unwrap_err();
        assert_eq!(error.code, "MOTION_KEY_COLLISION");
        assert!(draft.prepare("Collision").is_err());
        assert_eq!(s.snapshot().content_id(), baseline.content_id());
        assert_eq!(s.history_state(), history);
    }
    let clip = baseline
        .document()
        .skeletal_motion_by_name("existing_ties")
        .unwrap();
    let mut draft = s.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.edit_motion_curve(&clip.id, scale)
        })
        .unwrap();
    s.publish(draft.prepare("Scale ties").unwrap()).unwrap();
    let scaled = s.snapshot().document().motion(&clip.id).unwrap();
    assert_eq!(scaled.all_tracks().count(), 2);
    assert!(clip.child_ids().eq(scaled.child_ids()));
    for track in scaled.all_tracks() {
        assert_eq!(
            track.keys().map(|key| key.time).collect::<Vec<_>>(),
            [start * 0.75, start * 0.75, 0.75]
        );
    }
}

#[test]
fn deleting_the_last_bone_key_preserves_named_bindings_and_other_track_ids() {
    use zipzi_sdk::{MotionCurveEdit, MotionKeyRef};

    let animation = json!({"bones":{"root":{"rotate":[{"value":10}]}}});
    let source = json!({"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"}],
        "animations":{"named":animation,"with_draw_order":animation,"last_track":animation}});
    let mut session = session();
    let mut draft = session.begin_draft();
    let (allocated, last_track) = draft
        .batch(draft.source(), |edit| {
            edit.import_spine(id(2).into(), &source.to_string(), "", &HashMap::new())?;
            let document = edit.read_document()?;
            let allocated = document.skeletal_motion_by_name("with_draw_order").unwrap();
            let last_track = document.skeletal_motion_by_name("last_track").unwrap();
            for clip in [
                allocated,
                last_track,
                document.skeletal_motion_by_name("named").unwrap(),
            ] {
                let skeletal = clip.skeletal.as_ref().unwrap();
                let track = &skeletal.channels.scalars[0];
                let key = MotionKeyRef {
                    track_id: track.id.clone(),
                    key_id: track.initial_key_id.clone(),
                };
                if clip.id == allocated.id || clip.id == last_track.id {
                    let mut native = clip.clone();
                    let motion = native.skeletal.as_mut().unwrap();
                    motion.binding_name = clip.id.clone();
                    if clip.id == allocated.id {
                        std::sync::Arc::make_mut(&mut motion.channels).draw_order.id = id(31);
                    }
                    edit.replace_motion(native)?;
                }
                edit.edit_motion_curve(&clip.id, MotionCurveEdit::DeleteKeys(vec![key]))?;
            }
            Ok((allocated.id.clone(), last_track.id.clone()))
        })
        .unwrap();
    session
        .publish(draft.prepare("Delete bone keys").unwrap())
        .unwrap();
    let reopened = crate::support::roundtrip(session.snapshot());
    let document = reopened.document();
    let empty = document.motion(&last_track).unwrap();
    assert!(empty.skeletal.is_none());
    assert!(empty.spine_zero_source_duration());
    assert!(!empty.has_extensions());
    for (name, remaining) in [("named", vec![]), (allocated.as_str(), vec![id(31)])] {
        let clip = document.skeletal_motion_by_name(name).unwrap();
        assert!(clip.spine_zero_source_duration());
        assert!(clip.runtime_meta_extensions().is_empty());
        assert_eq!(
            clip.skeletal
                .as_ref()
                .unwrap()
                .channels
                .timeline_ids()
                .collect::<Vec<_>>(),
            remaining
        );
        assert_eq!(
            zipzi_animation::skeletal::SkeletalClip::bind(document, name)
                .unwrap()
                .sample(0.)
                .unwrap()
                .locals[0]
                .rotation,
            0.
        );
    }
}

#[test]
fn changing_imported_bone_interpolation_preserves_other_samples_and_key_ids() {
    use zipzi_contract::kernel_commands::{MotionCurveEdit, MotionInterpolation, MotionKeyRef};

    let source = json!({"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"}],
    "animations":{"move":{"bones":{"root":{"translatex":[
        {"value":0,"curve":[0.2,0,0.8,20]},
        {"time":1,"value":10,"curve":[1.2,10,1.8,10]},
        {"time":2,"value":20}
    ]}}}}});
    let mut session = session();
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.import_spine(id(2).into(), &source.to_string(), "", &HashMap::new())?;
            Ok(())
        })
        .unwrap();
    session
        .publish(draft.prepare("Import curve").unwrap())
        .unwrap();
    let before = session.snapshot().clone();
    let clip = before.document().skeletal_motion_by_name("move").unwrap();
    let original = &clip.skeletal.as_ref().unwrap().channels.scalars[0];
    assert!(original
        .curve
        .segments
        .iter()
        .all(|segment| segment.handles().is_some() && segment.interior().is_empty()));
    let key = MotionKeyRef {
        track_id: original.id.clone(),
        key_id: original.initial_key_id.clone(),
    };
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.edit_motion_curve(
                &clip.id,
                MotionCurveEdit::Interpolation {
                    keys: vec![key],
                    kind: MotionInterpolation::Stepped,
                },
            )
        })
        .unwrap();
    session
        .publish(draft.prepare("Step first segment").unwrap())
        .unwrap();
    let after = session.snapshot();
    let edited = &after
        .document()
        .motion(&clip.id)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .scalars[0];
    assert_eq!(
        edited.keys().collect::<Vec<_>>(),
        original.keys().collect::<Vec<_>>()
    );
    assert!(edited.curve.segments[0].stepped() && !edited.curve.segments[0].has_samples());
    assert_eq!(edited.curve.segments[1], original.curve.segments[1]);
    assert_eq!(
        zipzi_animation::skeletal::sample_scalar_curve(&edited.curve, 0.5, 0.),
        0.
    );
    assert_eq!(
        zipzi_animation::skeletal::sample_scalar_curve(&edited.curve, 1., 0.),
        10.
    );
}

#[test]
fn bone_bezier_authoring_edits_one_control_and_roundtrips() {
    use zipzi_animation::skeletal::sample_scalar_curve;
    use zipzi_core::{document::MotionPoint, skeleton::BoneChannel};
    use zipzi_project::{ProjectImporter, ProjectIo, TransferFormat, TransferSnapshot};
    use zipzi_sdk::{AuthoringSession, MotionBezierHandle, MotionCurveEdit, Snapshot};

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.json");
    fs::write(
        &input,
        include_bytes!("../../../fixtures/animation_cpu/bone_bezier_authoring.json"),
    )
    .unwrap();
    let importer = ProjectImporter::default();
    let imported = importer.import_spine(&input).unwrap();
    let paths = imported.protected_paths;
    let mut session =
        AuthoringSession::new(Snapshot::new(imported.document, imported.resources).unwrap());
    let before = session.snapshot().clone();
    let (clip_id, original) = bone_curve(&before, "move", "root", BoneChannel::X);
    let (_, original_y) = bone_curve(&before, "move", "root", BoneChannel::Y);
    let [first, second] = original.curve.segments[0].handles().unwrap();
    let end = zipzi_sdk::MotionKeyRef {
        track_id: original.id.clone(),
        key_id: original.curve.segments[0].end.id.clone(),
    };
    let point = MotionPoint {
        time: 0.43,
        value: 15.,
    };
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.edit_motion_curve(
                clip_id,
                MotionCurveEdit::BezierHandle {
                    end,
                    handle: MotionBezierHandle::Control2,
                    point,
                },
            )
        })
        .unwrap();
    session
        .publish(draft.prepare("Edit bone handle").unwrap())
        .unwrap();
    let updated = session.snapshot().clone();
    let (_, changed) = bone_curve(&updated, "move", "root", BoneChannel::X);
    assert_eq!(
        changed.keys().collect::<Vec<_>>(),
        original.keys().collect::<Vec<_>>()
    );
    assert_eq!(changed.curve.segments[0].handles(), Some([first, point]));
    assert_eq!(changed.curve.segments[1..], original.curve.segments[1..]);
    assert_eq!(
        bone_curve(&updated, "move", "root", BoneChannel::Y).1,
        original_y
    );
    assert_ne!(second, point);
    assert!(
        sample_scalar_curve(&changed.curve, 0.35, 0.)
            > sample_scalar_curve(&original.curve, 0.35, 0.)
    );

    session.undo(session.version()).unwrap();
    assert_eq!(
        bone_curve(session.snapshot(), "move", "root", BoneChannel::X).1,
        original
    );
    session.redo(session.version()).unwrap();
    assert_eq!(
        bone_curve(session.snapshot(), "move", "root", BoneChannel::X).1,
        changed
    );

    let native = dir.path().join("edited.zipzi");
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    io.save(
        updated.document(),
        updated.resources(),
        &native,
        None,
        || true,
    )
    .unwrap();
    let reopened = io.load(&native, || true).unwrap();
    assert_eq!(
        reopened.document.motion(clip_id),
        updated.document().motion(clip_id)
    );

    let out = dir.path().join("spine");
    TransferSnapshot::new(reopened.document, reopened.resources, paths)
        .unwrap()
        .publish(TransferFormat::Spine, &out)
        .unwrap();
    let reimported = importer.import_spine(&out.join("skeleton.json")).unwrap();
    let reimported = Snapshot::new(reimported.document, reimported.resources).unwrap();
    for component in [BoneChannel::X, BoneChannel::Y] {
        let (_, before) = bone_curve(&updated, "move", "root", component);
        let (_, after) = bone_curve(&reimported, "move", "root", component);
        assert_eq!(before.curve.initial, after.curve.initial);
        assert_eq!(before.curve.segments.len(), after.curve.segments.len());
        for (a, b) in before
            .curve
            .segments
            .iter()
            .zip(after.curve.segments.iter())
        {
            assert_eq!(
                (a.end.point(), a.stepped(), a.handles()),
                (b.end.point(), b.stepped(), b.handles())
            );
        }
    }
}

fn bone_curve<'a>(
    snapshot: &'a zipzi_sdk::Snapshot,
    clip: &str,
    bone: &str,
    channel: zipzi_core::skeleton::BoneChannel,
) -> (&'a str, &'a zipzi_core::skeleton::BoundChannel) {
    use zipzi_core::skeleton::Channel;
    let document = snapshot.document();
    let clip = document.skeletal_motion_by_name(clip).unwrap();
    let track = clip
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .scalars
        .iter()
        .find(|track| {
            track.channel == Channel::Bone(channel)
                && document.bone(&track.target).unwrap().name == bone
        })
        .unwrap();
    (&clip.id, track)
}

#[test]
fn bone_bezier_authoring_checks_rounded_samples_before_converting_a_batch() {
    use zipzi_contract::kernel_wire::MotionIntervalAction;
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_sdk::{motion_intervals, MotionCurveEdit, MotionInterpolation, MotionKeyRef};

    let end = 1f32.next_up().next_up();
    let source = json!({"skeleton":{"spine":"4.3.26"}, "bones":[{"name":"root"}],
    "animations":{"move":{"bones":{"root":{"translatex":[
        {"value":10}, {"time":1,"value":0}, {"time":end,"value":100},
        {"time":end.next_up(),"value":100},
        {"time":2,"value":100000000}, {"time":3,"value":100000008}
    ]}}}}});
    let mut sdk = session();
    let mut draft = sdk.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.import_spine(id(2).into(), &source.to_string(), "", &HashMap::new())?;
            Ok(())
        })
        .unwrap();
    sdk.publish(draft.prepare("Import close key times").unwrap())
        .unwrap();
    let before = sdk.snapshot().clone();
    let (clip, track) = bone_curve(&before, "move", "root", BoneChannel::X);
    let keys: Vec<_> = track
        .keys()
        .take(5)
        .map(|(id, _)| MotionKeyRef {
            track_id: track.id.clone(),
            key_id: id.into(),
        })
        .collect();
    let kind = MotionInterpolation::Bezier;
    let report = motion_intervals(
        before.document(),
        clip,
        &keys,
        MotionIntervalAction::Interpolation { kind },
    )
    .unwrap();
    assert!(report.intervals[0].error.is_none());
    assert!(
        report.intervals[2].error.is_none(),
        "a flat interval keeps its value even when sample times coincide"
    );
    assert_eq!(
        report.intervals[1].error.as_ref().unwrap().code,
        "MOTION_BEZIER_CONVERSION_PRECISION"
    );
    assert_eq!(
        report.intervals[4].error.as_ref().unwrap().code,
        "MOTION_BEZIER_CONVERSION_PRECISION",
        "rounding at a large offset can change values between matching sample vertices"
    );
    assert_eq!(
        report.batch_error.unwrap().code,
        "MOTION_BEZIER_CONVERSION_PRECISION"
    );
    let mut draft = sdk.begin_draft();
    let error = draft
        .batch(draft.source(), |edit| {
            edit.edit_motion_curve(clip, MotionCurveEdit::Interpolation { keys, kind })
        })
        .unwrap_err();
    assert_eq!(error.code, "MOTION_BEZIER_CONVERSION_PRECISION");
    assert_eq!(sdk.snapshot().content_id(), before.content_id());
}

#[test]
fn bone_bezier_authoring_capabilities_and_playback_preserving_split() {
    use zipzi_animation::skeletal::sample_scalar_curve;
    use zipzi_contract::kernel_wire::MotionIntervalAction;
    use zipzi_core::{
        document::MotionPoint,
        skeleton::{BoneChannel, LegacyInterval},
    };
    use zipzi_sdk::{
        motion_intervals, AuthoringSession, MotionBezierHandle, MotionCurveEdit,
        MotionInterpolation as I, MotionKeyRef, Snapshot,
    };

    let mut sdk = session();
    let mut import = sdk.begin_draft();
    import
        .batch(import.source(), |edit| {
            edit.import_spine(
                id(2).into(),
                include_str!("../../../fixtures/animation_cpu/bone_bezier_authoring.json"),
                "",
                &HashMap::new(),
            )?;
            Ok(())
        })
        .unwrap();
    sdk.publish(import.prepare("Import bone curves").unwrap())
        .unwrap();
    let source = sdk.snapshot().clone();
    let (clip, x) = bone_curve(&source, "move", "root", BoneChannel::X);
    let (_, y) = bone_curve(&source, "move", "root", BoneChannel::Y);
    let zero_id = id(199);
    let mut changed = source.document().motion(clip).unwrap().clone();
    for track in
        &mut std::sync::Arc::make_mut(&mut changed.skeletal.as_mut().unwrap().channels).scalars
    {
        let segments = std::sync::Arc::make_mut(&mut track.curve.segments);
        if track.id == x.id {
            let end = segments.last().unwrap().end.point();
            segments.push(
                LegacyInterval {
                    key_id: zero_id.clone(),
                    end,
                    stepped: false,
                    continuous: false,
                    spine_bezier: Some([end, end]),
                    interior: vec![],
                }
                .try_into()
                .unwrap(),
            );
        } else {
            let segment = &mut segments[0];
            segment.curve = zipzi_core::document::MotionCurve::Sampled {
                interior: segment.samples(track.curve.initial).collect(),
                stepped: false,
            };
        }
    }
    let mut builder = source.document().builder();
    builder.replace_motion(changed).unwrap();
    let baseline =
        Snapshot::new(builder.freeze().unwrap().state, source.resources().clone()).unwrap();
    let mut sdk = AuthoringSession::new(baseline.clone());
    let (_, original) = bone_curve(&baseline, "move", "root", BoneChannel::X);
    let keys: Vec<_> = original
        .keys()
        .map(|(key, _)| MotionKeyRef {
            track_id: x.id.clone(),
            key_id: key.into(),
        })
        .collect();
    let legacy = MotionKeyRef {
        track_id: y.id.clone(),
        key_id: y.initial_key_id.clone(),
    };
    let query = |sdk: &AuthoringSession, keys: &[MotionKeyRef], kind| {
        motion_intervals(
            sdk.snapshot().document(),
            clip,
            keys,
            MotionIntervalAction::Interpolation { kind },
        )
        .unwrap()
    };
    let apply = |sdk: &mut AuthoringSession, edit| {
        let (_, prepared) =
            crate::support::prepared(sdk, |commands| commands.edit_motion_curve(clip, edit))?;
        sdk.publish(prepared).map(|_| ())
    };
    let interpolation = |keys: &[MotionKeyRef], kind| MotionCurveEdit::Interpolation {
        keys: keys.to_vec(),
        kind,
    };
    let selection = [keys[1].clone(), legacy.clone(), keys[5].clone()];
    let report = query(&sdk, &selection, I::Bezier);
    assert!(report.intervals[0].error.is_none());
    assert_eq!(
        report.intervals[1].error.as_ref().unwrap().code,
        "UNSUPPORTED_BONE_INTERPOLATION"
    );
    assert_eq!(
        report.intervals[2].error.as_ref().unwrap().code,
        "NO_OUTGOING_INTERVAL"
    );
    assert_eq!(
        apply(&mut sdk, interpolation(&selection, I::Bezier))
            .unwrap_err()
            .code,
        report.batch_error.unwrap().code
    );
    assert_eq!(sdk.history_state().undo_steps, 0);
    assert!(query(&sdk, &[legacy], I::Stepped).batch_error.is_none());
    assert!(query(&sdk, &keys[..1], I::AutoSmooth).batch_error.is_some());
    for kind in [I::Bezier, I::Linear, I::Stepped] {
        let selection = [keys[1].clone(), keys[4].clone()];
        let report = query(&sdk, &selection, kind);
        assert_eq!(
            report.intervals[1].error.as_ref().unwrap().code,
            "ZERO_DURATION_MOTION_INTERVAL"
        );
        assert_eq!(
            apply(&mut sdk, interpolation(&selection, kind))
                .unwrap_err()
                .code,
            report.batch_error.unwrap().code
        );
    }
    assert_eq!(sdk.history_state().undo_steps, 0);
    assert_eq!(
        bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X).1,
        original
    );

    apply(
        &mut sdk,
        interpolation(
            &[keys[1].clone(), keys[2].clone(), keys[5].clone()],
            I::Bezier,
        ),
    )
    .unwrap();
    let converted_snapshot = sdk.snapshot().clone();
    let (_, converted) = bone_curve(&converted_snapshot, "move", "root", BoneChannel::X);
    assert_eq!(converted.curve.segments[0], original.curve.segments[0]);
    assert!(converted.curve.segments[1..3]
        .iter()
        .all(|segment| segment.handles().is_some() && !segment.stepped()));
    for tick in 50..100 {
        let time = tick as f32 / 100.;
        assert!(
            (sample_scalar_curve(&converted.curve, time, 0.)
                - sample_scalar_curve(&original.curve, time, 0.))
            .abs()
                < 1e-6
        );
    }
    assert_eq!(sample_scalar_curve(&original.curve, 1.2, 0.), 2.);
    assert!((sample_scalar_curve(&converted.curve, 1.2, 0.) - 3.).abs() < 1e-6);
    let insert = |time| MotionCurveEdit::WriteBoneKey {
        bone: x.target.clone(),
        channel: BoneChannel::X,
        track_id: x.id.clone(),
        key_id: id(198),
        time,
        value: None,
    };
    assert!(converted.curve.segments[1].continuous());
    let converted = converted.clone();
    apply(&mut sdk, insert(0.75)).unwrap();
    let (_, native) = bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X);
    assert_eq!(native.curve.segments[0], original.curve.segments[0]);
    assert!(native.curve.segments[1..3].iter().all(|s| s.continuous()));
    for tick in 500..1000 {
        let time = tick as f32 / 1000.;
        assert!(
            (sample_scalar_curve(&native.curve, time, 0.)
                - sample_scalar_curve(&converted.curve, time, 0.))
            .abs()
                < 1e-5
        );
    }
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(
        bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X).1,
        &converted
    );
    sdk.undo(sdk.version()).unwrap();

    apply(&mut sdk, interpolation(&keys[..1], I::Bezier)).unwrap();
    let (_, explicit) = bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X);
    assert!(explicit.curve.segments[0].continuous());
    assert_eq!(
        explicit.curve.segments[0].handles(),
        original.curve.segments[0].handles()
    );
    sdk.undo(sdk.version()).unwrap();

    apply(&mut sdk, insert(0.375)).unwrap();
    let (_, split) = bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X);
    assert!(split.curve.segments[..2]
        .iter()
        .all(|segment| segment.handles().is_none() && !segment.interior().is_empty()));
    for tick in 200..500 {
        let time = tick as f32 / 1000.;
        assert!(
            (sample_scalar_curve(&split.curve, time, 0.)
                - sample_scalar_curve(&original.curve, time, 0.))
            .abs()
                < 1e-6
        );
    }
    sdk.undo(sdk.version()).unwrap();
    assert_eq!(
        bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X).1,
        original
    );
    assert_eq!(
        apply(&mut sdk, insert(1.6)).unwrap_err().code,
        "NON_MONOTONIC_SKELETAL_CURVE"
    );
    assert_eq!(
        bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X).1,
        original
    );

    let handle = |index: usize, time, value| MotionCurveEdit::BezierHandle {
        end: keys[index].clone(),
        handle: MotionBezierHandle::Control1,
        point: MotionPoint { time, value },
    };
    assert_eq!(
        apply(&mut sdk, handle(1, 0.1, 8.)).unwrap_err().code,
        "INVALID_MOTION_BEZIER"
    );
    assert_eq!(
        apply(&mut sdk, handle(4, 1.5, 8.)).unwrap_err().code,
        "NON_MONOTONIC_SKELETAL_CURVE"
    );
    assert_eq!(
        apply(&mut sdk, handle(5, 1.8, 8.)).unwrap_err().code,
        "ZERO_DURATION_MOTION_INTERVAL"
    );
    let [folded, second] = original.curve.segments[3].handles().unwrap();
    apply(&mut sdk, handle(4, folded.time, 8.)).unwrap();
    assert_eq!(
        bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X)
            .1
            .curve
            .segments[3]
            .handles(),
        Some([
            MotionPoint {
                value: 8.,
                ..folded
            },
            second
        ])
    );
    sdk.undo(sdk.version()).unwrap();

    let mut lock = sdk.begin_draft();
    let mut state = sdk.snapshot().document().editor_state().clone();
    state
        .objects
        .entry(keys[1].key_id.clone())
        .or_default()
        .locked = true;
    lock.batch(lock.source(), |edit| edit.replace_editor_state(state))
        .unwrap();
    sdk.publish(lock.prepare("Lock endpoint").unwrap()).unwrap();
    let selection = [keys[2].clone(), keys[0].clone()];
    assert_eq!(
        query(&sdk, &selection, I::Linear).batch_error.unwrap().code,
        "OBJECT_LOCKED"
    );
    assert_eq!(
        apply(&mut sdk, interpolation(&selection, I::Linear))
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
    assert_eq!(
        apply(&mut sdk, handle(1, 0.3, 8.)).unwrap_err().code,
        "OBJECT_LOCKED"
    );
    assert_eq!(
        bone_curve(sdk.snapshot(), "move", "root", BoneChannel::X).1,
        original
    );
}

#[test]
fn samples_setup_offsets_key_boundaries_events_and_rollback() {
    let source = json!({"skeleton":{"spine":"4.3.26"}, "bones":[{"name":"root","rotation":20,"x":3,"scaleX":-2,"iconSize":2,"iconRotation":30}],
    "events":{"beat":{"int":2,"float":1.5}}, "animations":{"walk":{
        "bones":{"root":{
            "translatex":[{"time":0.5,"value":2},{"time":1.5,"value":6}],
            "scalex":[{"value":2,"curve":"stepped"},{"time":1,"value":3}],
            "rotate":[{"value":10}]}},
        "events":[{"name":"beat","string":"start"},{"time":1,"name":"beat","int":7}]
    }}});
    let mut s = session();
    let mut draft = s.begin_draft();
    let clips = draft
        .batch(draft.source(), |c| {
            c.import_spine(id(2).into(), &source.to_string(), "", &HashMap::new())
        })
        .unwrap();
    s.publish(draft.prepare("import FK").unwrap()).unwrap();
    let clip = &clips["walk"];
    for (time, x, sx) in [
        (0., 3., -4.),
        (1.5, 9., -6.),
        (1., 7., -6.),
        (0.5, 5., -4.),
        (3., 9., -6.),
    ] {
        let local = clip.sample(time).unwrap().locals[0];
        assert_eq!((local.x, local.scale_x, local.rotation), (x, sx, 30.));
    }
    let start = &clip.events_between(None, 0.).unwrap()[0];
    assert_eq!(
        (start.int, start.float, start.string.as_str()),
        (2, 1.5, "start")
    );
    assert_eq!(clip.events_between(Some(0.), 1.).unwrap()[0].int, 7);
    assert!(clip.events_between(Some(1.), 1.).unwrap().is_empty());
    assert!(clip.sample(f32::NAN).is_err());
    assert_eq!(clip.duration(), 1.5);
    let snapshot = s.snapshot();
    let motion = snapshot
        .document()
        .skeletal_motion_by_name("walk")
        .unwrap()
        .clone();
    let mut edit = s.begin_draft();
    edit.batch(edit.source(), |commands| {
        commands.edit_motion_curve(
            &motion.id,
            zipzi_sdk::MotionCurveEdit::ScaleTime { duration: 3. },
        )
    })
    .unwrap();
    s.publish(edit.prepare("Scale motion").unwrap()).unwrap();
    let new_state = s.snapshot();
    let scaled =
        zipzi_animation::skeletal::SkeletalClip::bind_motion(new_state.document(), &motion.id)
            .unwrap();
    assert_eq!(scaled.duration(), 3.);
    assert_eq!(
        scaled.sample(2.).unwrap().locals,
        clip.sample(1.).unwrap().locals
    );
    assert_eq!(scaled.events_between(Some(1.), 2.).unwrap()[0].int, 7);
    assert_eq!(
        new_state.document().motion(&motion.id).unwrap().events[1].id,
        motion.events[1].id
    );
    let s = session();
    let mut failed = s.begin_draft();
    let mut bad = source;
    bad["animations"]["walk"]["unrecognized"] = json!([]);
    let err = failed
        .batch(failed.source(), |c| {
            c.import_spine(id(2).into(), &bad.to_string(), "", &HashMap::new())
        })
        .unwrap_err();
    assert_eq!(err.code, "UNSUPPORTED_SPINE_FEATURE");
    assert!(s.snapshot().document().rig().is_none());
}

#[derive(Deserialize)]
struct ReferenceFrame {
    time: f32,
    bones: HashMap<String, [f64; 6]>,
    slots: Vec<(String, Option<String>, Vec<f64>, i32, String)>,
}

#[test]
fn file_and_draft_atlas_import_agree_on_pixels_uvs_and_alpha_defaults(
) -> Result<(), Box<dyn std::error::Error>> {
    use zipzi_core::{state::DocumentState, Mesh};
    use zipzi_project::ProjectImporter;

    fn attachment<'a>(doc: &'a DocumentState, name: &str) -> &'a Mesh {
        let member = doc
            .rig()
            .unwrap()
            .members()
            .find(|member| member.name() == name)
            .unwrap();
        doc.mesh(member.mesh_id().unwrap()).unwrap()
    }

    let dir = tempfile::tempdir()?;
    let importer = ProjectImporter::default();
    let original = [128, 32, 0, 128];
    let straightened = [255, 64, 0, 128];
    let raw = importer
        .resources
        .prepare_rgba(2, 2, original.repeat(4).into())?;
    let png = raw.read_asset()?.bytes;
    let original_id = id(4);
    let mut pages = HashMap::new();
    for page in ["pma.png", "straight.png", "unmarked.png", "alias.png"] {
        fs::write(dir.path().join(page), &png)?;
        pages.insert(page.into(), original_id.clone());
    }
    let atlas = concat!(
        "pma.png\nsize:2,2\npma:true\nred\nbounds:0,0,2,2\n\n",
        "straight.png\nsize:2,2\npma:false\nblue\nbounds:0,0,2,2\n\n",
        "unmarked.png\nsize:2,2\nplain\nbounds:0,0,2,2\n\n",
        "alias.png\nsize:2,2\npma:true\nalias\nbounds:0,0,2,2",
    );
    let bad_atlas = atlas.replace("alias\nbounds:0,0,2,2", "alias\nbounds:1,0,2,2");
    let atlas_path = dir.path().join("actor.atlas");
    let skeleton_path = dir.path().join("actor.json");
    for (version, unmarked_pma) in [("4.2.0", true), ("4.3.0", false)] {
        let source = json!({
            "skeleton":{"spine":version}, "bones":[{"name":"root"}],
            "slots":[{"name":"body","bone":"root","attachment":"red"}],
            "skins":[{"name":"default","attachments":{"body":{
                "red":{"width":2,"height":2}, "blue":{"width":2,"height":2},
                "plain":{"width":2,"height":2}, "alias":{"width":2,"height":2}
            }}}]
        })
        .to_string();
        fs::write(&skeleton_path, &source)?;
        fs::write(&atlas_path, &bad_atlas)?;
        let file_error = importer.import_spine(&skeleton_path).unwrap_err();
        assert_eq!(file_error.code, "INVALID_SPINE");
        assert!(file_error.message.contains("region exceeds atlas page"));

        let mut sdk = session();
        let mut seed = sdk.begin_draft();
        seed.batch(seed.source(), |edit| {
            edit.replace_image(&original_id, raw.clone())
        })?;
        sdk.publish(seed.prepare("Source image")?)?;
        let baseline = sdk.snapshot().clone();
        let history = sdk.history_state();
        let mut rejected = sdk.begin_draft();
        let error = rejected
            .batch(rejected.source(), |edit| {
                edit.import_spine(id(2).into(), &source, &bad_atlas, &pages)
            })
            .unwrap_err();
        assert_eq!(error, file_error);
        assert!(rejected.prepare("Rejected import").is_err());
        assert_eq!(sdk.snapshot().content_id(), baseline.content_id());
        assert_eq!(sdk.history_state(), history);

        fs::write(&atlas_path, atlas)?;
        let file = importer.import_spine(&skeleton_path)?;
        let mut draft = sdk.begin_draft();
        draft.batch(draft.source(), |edit| {
            edit.import_spine(id(2).into(), &source, atlas, &pages)
        })?;
        sdk.publish(draft.prepare("Import atlas")?)?;
        assert_eq!(sdk.history_state().undo_steps, history.undo_steps + 1);
        let snapshot = sdk.snapshot();
        let doc = snapshot.document();
        assert_eq!(doc.asset_order().len(), 2);
        assert_eq!(snapshot.resources().len(), 2);
        assert_eq!(file.document.asset_order().len(), 4);
        let original_asset = doc.asset(&original_id).unwrap();
        assert_eq!(
            doc.mesh(&id(3)).unwrap().texture_asset_id.as_str(),
            original_id.as_str()
        );
        assert_eq!(
            original_asset,
            baseline.document().asset(&original_id).unwrap()
        );
        assert_eq!(
            &*snapshot.resources().read_texture(original_asset)?.rgba,
            &original.repeat(4)
        );

        let converted_id = attachment(doc, "red").texture_asset_id.as_str();
        assert_ne!(converted_id, original_id.as_str());
        for (name, pma) in [
            ("red", true),
            ("blue", false),
            ("plain", unmarked_pma),
            ("alias", true),
        ] {
            let in_file = attachment(&file.document, name);
            let in_draft = attachment(doc, name);
            assert_eq!(in_file.uvs, in_draft.uvs, "{version} {name}");
            let asset_id = in_draft.texture_asset_id.as_str();
            assert_eq!(
                asset_id,
                if pma {
                    converted_id
                } else {
                    original_id.as_str()
                }
            );
            let file_asset = file
                .document
                .asset(in_file.texture_asset_id.as_str())
                .unwrap();
            let pixels = snapshot
                .resources()
                .read_texture(doc.asset(asset_id).unwrap())?
                .rgba;
            let expected = if pma { straightened } else { original };
            assert_eq!(
                pixels,
                file.resources.read_texture(file_asset)?.rgba,
                "{version} {name}"
            );
            assert!(
                pixels.chunks_exact(4).all(|pixel| pixel == expected),
                "{version} {name}"
            );
        }
        sdk.undo(sdk.version())?;
        assert_eq!(sdk.snapshot().content_id(), baseline.content_id());
        assert_eq!(sdk.snapshot().resources().len(), 1);
    }
    Ok(())
}

#[test]
#[ignore = "requires models/local/spine-evaluation/fk"]
fn fengfan_attack_left_matches_converted_reference() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/local/spine-evaluation/fk");
    let atlas = fs::read_to_string(dir.join("fengfan_S.atlas")).unwrap();
    let json = fs::read_to_string(dir.join("fengfan_S.4.3.json")).unwrap();
    let frames: Vec<ReferenceFrame> = serde_json::from_reader(GzDecoder::new(
        fs::File::open(dir.join("converted-poses.json.gz")).unwrap(),
    ))
    .unwrap();
    let mut s = session();
    let mut draft = s.begin_draft();
    let image = ResourceStore::default()
        .import_image(&dir.join("fengfan_S.png"))
        .unwrap();
    let pages = HashMap::from([("fengfan_S.png".into(), id(4))]);
    let clips = draft
        .batch(draft.source(), |c| {
            c.replace_image(&id(4), image)?;
            c.import_spine(id(2).into(), &json, &atlas, &pages)
        })
        .unwrap();
    s.publish(draft.prepare("import fengfan").unwrap()).unwrap();
    assert_eq!(clips.len(), 4);
    let clip = &clips["attack_left"];
    let doc = clip.document();
    let rig = doc.rig().unwrap();
    let prepared = doc.prepared_rig().unwrap().unwrap();
    let mut evaluator = FrameEvaluator::default();
    let mut frame = DrawableFrame::default();
    let (mut matrix_error, mut vertex_error) = (0.0_f64, 0.0_f64);
    assert_eq!(frames.len(), 4);
    for reference in frames.iter().rev() {
        clip.evaluate(
            reference.time,
            None,
            &Default::default(),
            &mut evaluator,
            &mut frame,
        )
        .unwrap();
        let sample = clip.sample(reference.time).unwrap();
        let worlds = prepared.bone_tree().evaluate(&sample.locals).unwrap();
        assert_eq!(worlds.len(), reference.bones.len());
        for (b, w) in rig.bones.iter().zip(worlds) {
            let [a, c] = w.x_axis;
            let [b1, d] = w.y_axis;
            for (actual, expected) in [a, b1, c, d, w.origin[0], w.origin[1]]
                .into_iter()
                .zip(reference.bones[&b.name])
            {
                matrix_error = matrix_error.max((actual - expected).abs());
            }
        }
        let active = prepared.slot_members(None, &sample.slots).unwrap();
        assert_eq!(active.len(), reference.slots.len());
        let mut last_order = None;
        for ((slot, index), (name, attachment, xy, _, kind)) in
            rig.slots.iter().zip(&active).zip(&reference.slots)
        {
            assert_eq!(&slot.name, name);
            let a = &slot.members[index.unwrap()];
            assert_eq!(Some(a.name()), attachment.as_deref());
            assert_eq!(kind, "region");
            let d = frame
                .drawables
                .iter()
                .find(|d| d.id == a.mesh_id().unwrap())
                .unwrap();
            assert!(d.visible && !d.indices.is_empty());
            assert!(last_order.is_none_or(|prior| prior < d.render_order));
            last_order = Some(d.render_order);
            // Trace region order is BL, TL, TR, BR. Native mesh order is BL, BR, TR, TL.
            assert_eq!((d.positions.len(), xy.len()), (4, 8));
            for (i, j) in [0, 3, 2, 1].into_iter().enumerate() {
                vertex_error = vertex_error.max(
                    (f64::from(d.positions[j].x) - xy[2 * i])
                        .hypot(f64::from(d.positions[j].y) - xy[2 * i + 1]),
                );
            }
            if a.name() == "qz01" {
                // The atlas is top-left based. The rotated region at (371, 87)
                // has an 83 by 352 footprint, so BL maps to (454, 439).
                assert_eq!(d.uvs[0], zipzi_core::Vec2::new(454. / 512., 439. / 512.));
            }
        }
        for (slot, a) in rig.slot_members() {
            let selected = active[rig.slots.iter().position(|s| s.id == slot.id).unwrap()];
            if selected.is_none_or(|i| slot.members[i].target_id() != a.target_id()) {
                let d = frame
                    .drawables
                    .iter()
                    .find(|d| d.id == a.mesh_id().unwrap())
                    .unwrap();
                assert!(!d.visible && d.indices.is_empty());
            }
        }
    }
    assert!(
        matrix_error < 2e-5 && vertex_error < 0.001,
        "matrix {matrix_error}, vertices {vertex_error}"
    );
    eprintln!(
        "fengfan attack_left: max matrix component {matrix_error:.8}, max corner distance {vertex_error:.8}"
    );
    for (time, want) in [
        (0.09999, "qz01"),
        (0.1, "qz02"),
        (0.23333, "qz03"),
        (0.33333, "qz01"),
    ] {
        let pose = clip.sample(time).unwrap();
        let slots = prepared.slot_members(None, &pose.slots).unwrap();
        assert_eq!(rig.slots[1].members[slots[1].unwrap()].name(), want);
    }
    assert_eq!(
        clip.events_between(None, clip.duration())
            .unwrap()
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        ["action", "finish"]
    );
}

#[test]
fn attachment_clear_atlas_trim_and_model_visibility_apply_at_sample_time() {
    let source = json!({"skeleton":{"spine":"4.3.9"},"bones":[{"name":"root"},{"name":"tip","parent":"root"},{"name":"driver","parent":"root"}],
        "slots":[{"name":"z","bone":"root","attachment":"tile"},{"name":"empty","bone":"root"},{"name":"a","bone":"tip","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"a":{"tile":{"width":8,"height":8}},"z":{"tile":{"width":8,"height":8}}}}],
        "animations":{"blink":{"bones":{"driver":{"rotate":[{"value":0},{"time":1,"value":30}]}},"slots":{"z":{"attachment":[{"time":0.5},{"time":0.75,"name":"unbound"},{"time":1,"name":"tile"}]}}}}});
    let atlas = "page.png\nsize: 8,8\ntile\nbounds: 0,0,2,4\noffsets: 2,1,8,8\nrotate: 90";
    let mut s = session();
    let mut draft = s.begin_draft();
    let pixels = vec![255; 8 * 8 * 4];
    let image = ResourceStore::default()
        .prepare_rgba(8, 8, pixels.into())
        .unwrap();
    let clips = draft
        .batch(draft.source(), |c| {
            c.replace_image(&id(4), image)?;
            c.import_spine(
                id(2).into(),
                &source.to_string(),
                atlas,
                &HashMap::from([("page.png".into(), id(4))]),
            )
        })
        .unwrap();
    s.publish(draft.prepare("import").unwrap()).unwrap();
    let clip = &clips["blink"];
    let doc = s.snapshot();
    let rig = doc.document().rig().unwrap();
    let mesh = |slot| rig.slots[slot as usize].members[0].mesh_id().unwrap();
    let mut frame = DrawableFrame::default();
    let mut eval = FrameEvaluator::default();
    for (time, shown) in [(1., true), (0.75, false), (0.5, false), (0.499, true)] {
        clip.evaluate_on(
            doc.document(),
            time,
            None,
            &Default::default(),
            &mut eval,
            &mut frame,
        )
        .unwrap();
        let first = frame.drawables.iter().find(|d| &d.id == mesh(0)).unwrap();
        let last = frame.drawables.iter().find(|d| &d.id == mesh(2)).unwrap();
        assert_eq!(first.visible, shown);
        assert_eq!(first.indices.is_empty(), !shown);
        assert!(last.visible && first.render_order < last.render_order);
        assert_eq!(last.positions[0], zipzi_core::Vec2::new(-2., -3.));
        assert_eq!(last.uvs[0], zipzi_core::Vec2::new(0.5, 0.25));
    }
    let mut edit = doc.document().builder();
    let mut tip = rig.bones[1].clone();
    tip.setup.x += 5.;
    edit.replace_bone(tip, None).unwrap();
    let mut value = doc.document().mesh(mesh(0)).unwrap().clone();
    value.enabled = false;
    edit.replace_mesh(value).unwrap();
    let hidden = edit.freeze().unwrap().state;
    clip.evaluate_on(
        &hidden,
        0.,
        None,
        &Default::default(),
        &mut eval,
        &mut frame,
    )
    .unwrap();
    assert!(
        !frame
            .drawables
            .iter()
            .find(|d| &d.id == mesh(0))
            .unwrap()
            .visible
    );
    let positions = |frame: &DrawableFrame| {
        frame
            .drawables
            .iter()
            .find(|d| &d.id == mesh(2))
            .unwrap()
            .positions
            .clone()
    };
    let updated = positions(&frame);
    zipzi_animation::skeletal::SkeletalClip::bind(&hidden, "blink")
        .unwrap()
        .evaluate(0., None, &Default::default(), &mut eval, &mut frame)
        .unwrap();
    assert_eq!(positions(&frame), updated);
    clip.evaluate(0., None, &Default::default(), &mut eval, &mut frame)
        .unwrap();
    assert_eq!(positions(&frame)[0].x + 5., updated[0].x);

    let rejects = |state, expected| {
        assert_eq!(
            clip.evaluate_on(
                state,
                0.,
                None,
                &Default::default(),
                &mut FrameEvaluator::default(),
                &mut DrawableFrame::default()
            )
            .unwrap_err()
            .code,
            expected
        );
    };
    let other = zipzi_core::state::DocumentState::new(id(777), Default::default()).unwrap();
    rejects(&other, "STALE_CLIP_BINDING");
    let motion_id = doc
        .document()
        .skeletal_motion_by_name("blink")
        .unwrap()
        .id
        .clone();
    let mut motion = hidden.motion(&motion_id).unwrap().clone();
    let channels = std::sync::Arc::make_mut(&mut motion.skeletal.as_mut().unwrap().channels);
    channels.scalars[0].channel =
        zipzi_core::skeleton::Channel::Bone(zipzi_core::skeleton::BoneChannel::X);
    let mut draft = hidden.builder();
    draft.replace_motion(motion).unwrap();
    let changed_channel = draft.freeze().unwrap().state;
    rejects(&changed_channel, "STALE_CLIP_BINDING");

    // Keep the key and track IDs but move the target from Bone to Part opacity.
    let mut motion = hidden.motion(&motion_id).unwrap().clone();
    let track = std::sync::Arc::make_mut(&mut motion.skeletal.as_mut().unwrap().channels)
        .scalars
        .remove(0);
    use zipzi_core::document::{MotionKey, MotionTrack, MotionTrackTarget};
    motion.tracks.push(MotionTrack {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        id: track.id,
        target: MotionTrackTarget::Property {
            key: zipzi_core::function::PropertyKey::PartOpacity { part: id(2) },
        },
        initial: MotionKey {
            id: track.initial_key_id,
            time: 0.,
            value: 1.,
        },
        segments: Default::default(),
        fade_in: None,
        fade_out: None,
        extensions: Default::default(),
    });
    let mut draft = hidden.builder();
    draft.replace_motion(motion).unwrap();
    let rebound = draft.freeze().unwrap().state;
    rejects(&rebound, "STALE_CLIP_BINDING");
    let part_clip = zipzi_animation::skeletal::SkeletalClip::bind(&rebound, "blink").unwrap();
    assert_eq!(
        part_clip
            .evaluate_on(
                &hidden,
                0.,
                None,
                &Default::default(),
                &mut eval,
                &mut frame,
            )
            .unwrap_err()
            .code,
        "STALE_CLIP_BINDING"
    );
    let mut draft = hidden.builder();
    let mut replacement = rig.bones[2].clone();
    let old = std::mem::replace(&mut replacement.id, id(778));
    draft
        .create_bone(Some(id(2).into()), replacement.clone())
        .unwrap();
    let mut motion = hidden.motion(&motion_id).unwrap().clone();
    std::sync::Arc::make_mut(&mut motion.skeletal.as_mut().unwrap().channels).scalars[0].target =
        replacement.id;
    draft.replace_motion(motion).unwrap();
    let retargeted = draft.freeze().unwrap().state;
    rejects(&retargeted, "STALE_CLIP_BINDING");
    let mut draft = retargeted.builder();
    draft
        .edit_deletion(
            &zipzi_core::document::DeletionRequest {
                roots: vec![retargeted
                    .deletion_target(zipzi_contract::authoring::ObjectKind::Bone, &old)
                    .unwrap()],
                ..Default::default()
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap();
    let retargeted = draft.freeze().unwrap().state;
    rejects(&retargeted, "STALE_CLIP_BINDING");
    zipzi_animation::skeletal::SkeletalClip::bind(&retargeted, "blink")
        .unwrap()
        .evaluate(0.5, None, &Default::default(), &mut eval, &mut frame)
        .unwrap();

    use zipzi_core::document::{MotionContainer, MotionEdit};
    let mut draft = retargeted.builder();
    draft
        .edit_motion(MotionEdit::DuplicateClip {
            source: motion_id.clone(),
            id: id(779),
            name: "Copy".into(),
            registration_id: id(780),
            destination: MotionContainer::Root,
        })
        .unwrap();
    draft
        .edit_motion(MotionEdit::DeleteClip { clip: motion_id })
        .unwrap();
    let removed = draft.freeze().unwrap().state;
    rejects(&removed, "MISSING_CLIP");
}

fn compare_spine_sample(case: &str, tolerance: f64) {
    compare_spine_input(case, tolerance, false);
}
fn compare_spine_input(case: &str, tolerance: f64, native: bool) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/local/spine-evaluation");
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("manifest.json")).unwrap()).unwrap();
    let sample = manifest["samples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == case)
        .unwrap();
    let dir = base.join(case);
    let source = dir.join(
        sample[if native { "native" } else { "converted" }]
            .as_str()
            .unwrap(),
    );
    let imported = zipzi_project::ProjectImporter::default()
        .import_spine(&source)
        .unwrap();
    let name = sample["clip"].as_str().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let io = zipzi_project::ProjectIo::new(tmp.path(), ResourceStore::default());
    let file = tmp.path().join("roundtrip.zipzi");
    io.save(&imported.document, &imported.resources, &file, None, || {
        true
    })
    .unwrap();
    let reopened = io.load(&file, || true).unwrap();
    assert_eq!(imported.document.rig(), reopened.document.rig());
    let doc = &reopened.document;
    let clip = zipzi_animation::skeletal::SkeletalClip::bind(doc, name).unwrap();
    let rig = doc.rig().unwrap();
    let prepared = doc.prepared_rig().unwrap().unwrap();
    let mut evaluator = FrameEvaluator::default();
    let mut frame = DrawableFrame::default();
    let mut worst_ratio = String::new();
    let mut max_bone_ratio = 0.0_f64;
    let mut max_bone = 0.0_f64;
    let mut worst = String::new();
    let mut worst_vertex = String::new();
    let mut max_vertex = 0.0_f64;
    for scenario in sample["scenarios"].as_array().unwrap() {
        let frames: Vec<ReferenceFrame> = serde_json::from_reader(GzDecoder::new(
            fs::File::open(
                dir.join(
                    scenario[if native {
                        "native_trace"
                    } else {
                        "converted_trace"
                    }]
                    .as_str()
                    .unwrap(),
                ),
            )
            .unwrap(),
        ))
        .unwrap();
        let mut player = clip.player();
        let playback: Box<dyn Iterator<Item = &ReferenceFrame>> = if case == "physics" {
            Box::new(frames.iter())
        } else {
            Box::new(frames.iter().rev())
        };
        for r in playback {
            let mut pose = player.advance_to(r.time, None).unwrap();
            for layer in scenario["skin_layers"].as_array().unwrap() {
                pose.channels.skins.push(
                    rig.skins
                        .iter()
                        .find(|s| s.name == layer.as_str().unwrap())
                        .unwrap()
                        .id
                        .clone(),
                );
            }
            for (name, key) in scenario["setup_attachment_override"].as_object().unwrap() {
                let slot = rig.slots.iter().find(|s| &s.name == name).unwrap();
                if !pose.slots.iter().any(|s| s.slot_id == slot.id) {
                    pose.slots.push(zipzi_core::skeleton::SlotSelection {
                        slot_id: &slot.id,
                        placeholder_id: Some(
                            &slot
                                .placeholders
                                .iter()
                                .find(|p| p.name == key.as_str().unwrap())
                                .unwrap()
                                .id,
                        ),
                    });
                }
            }
            let status =
                evaluator.evaluate_rig(doc, &Default::default(), pose.pose(None), &mut frame);
            assert!(status.is_ok(), "{status:?}");
            let activation = prepared.active_bones(pose.pose(None)).unwrap();
            for (b, active) in rig.bones.iter().zip(activation) {
                assert_eq!(
                    active,
                    r.bones.contains_key(&b.name),
                    "{case}: active {}",
                    b.name
                );
            }
            let matrices = prepared.pose_worlds(pose.pose(None)).unwrap();
            for (b, m) in rig.bones.iter().zip(matrices) {
                let Some(expected) = r.bones.get(&b.name) else {
                    continue;
                };
                let v = [
                    m.x_axis[0],
                    m.y_axis[0],
                    m.x_axis[1],
                    m.y_axis[1],
                    m.origin[0],
                    m.origin[1],
                ];
                for (a, e) in v.into_iter().zip(expected) {
                    let relative = match (case, native) {
                        ("stress", true) => 0.0000021,
                        ("stress", false) => 0.000002,
                        _ => 0.,
                    };
                    let ratio = (a - e).abs() / (tolerance + relative * e.abs());
                    if ratio > max_bone_ratio {
                        worst_ratio = format!("{} at {}: {} vs {}", b.name, r.time, a, e);
                        max_bone_ratio = ratio;
                    }
                    if (a - e).abs() > max_bone {
                        max_bone = (a - e).abs();
                        worst = format!("{} at {}: {} vs {}", b.name, r.time, a, e);
                    }
                }
            }
            let active = prepared.pose_members(pose.pose(None)).unwrap();
            let mut order = None;
            assert_eq!(rig.slots.len(), r.slots.len());
            for (name, attachment, xy, sequence, kind) in &r.slots {
                let i = rig.slots.iter().position(|s| &s.name == name).unwrap();
                let a = active[i].map(|j| &rig.slots[i].members[j]);
                assert_eq!(
                    a.map(|a| a.name()),
                    attachment.as_deref(),
                    "{case} {name} t={}",
                    r.time
                );
                let Some(a) = a else {
                    continue;
                };
                if kind == "other" {
                    assert!(a.control().is_some());
                    continue;
                }
                let d = frame
                    .drawables
                    .iter()
                    .find(|d| d.id == a.mesh_id().unwrap())
                    .unwrap();
                if let Some(seq) = doc
                    .mesh_sequence(a.target_id())
                    .filter(|s| s.frames.len() > 1)
                {
                    let target = a.deform_source();
                    let index = pose
                        .channels
                        .sequences
                        .get(target)
                        .copied()
                        .unwrap_or(seq.setup);
                    assert_eq!(
                        index,
                        usize::try_from(*sequence).unwrap_or(seq.setup),
                        "{case} {name} sequence"
                    );
                    assert_eq!(&*d.uvs, seq.frames[index].uvs.as_slice());
                    assert_eq!(d.texture_asset_id, seq.frames[index].asset);
                }
                assert!(
                    order.is_none_or(|rank| d.render_order > rank),
                    "{case} order {name}"
                );
                order = Some(d.render_order);
                assert_eq!(d.positions.len() * 2, xy.len());
                for (i, p) in d.positions.iter().enumerate() {
                    let j = if kind == "region" {
                        if native {
                            [1, 0, 3, 2][i]
                        } else {
                            [0, 3, 2, 1][i]
                        }
                    } else {
                        i
                    };
                    let delta = (f64::from(p.x) - xy[2 * j]).hypot(f64::from(p.y) - xy[2 * j + 1]);
                    if delta > max_vertex {
                        worst_vertex = format!("{name} at {}, vertex {i} ({kind})", r.time);
                        max_vertex = delta;
                    }
                }
            }
        }
    }
    eprintln!(
        "{case}: max matrix delta {max_bone:.8} ({worst}), max vertex distance {max_vertex:.8} ({worst_vertex})"
    );
    assert!(
        max_bone_ratio <= 1. && max_vertex <= tolerance,
        "{case}: {max_bone}, {max_vertex}, normalized {max_bone_ratio} ({worst_ratio})"
    );
}

#[test]
#[ignore = "local screened Spine weights sample"]
fn weighted_deform_and_draw_order_reference() {
    compare_spine_sample("weights", 0.001);
}

#[test]
#[ignore = "local normalized Spine IK and deform fixtures"]
fn ik_and_order_reference() {
    for case in ["two-bone-ik", "draw-order"] {
        compare_spine_sample(case, 0.001);
    }
}

#[test]
#[ignore = "local normalized Spine fixture"]
fn path_reference() {
    compare_spine_sample("path", 0.001);
}

#[test]
#[ignore = "local normalized Spine fixture"]
fn deform_40_reference() {
    compare_spine_sample("deform-40", 0.001);
}

#[test]
#[ignore = "local normalized Spine fixture"]
fn sequence_reference() {
    compare_spine_sample("sequence", 0.001);
}

#[test]
#[ignore = "local normalized Spine fixture"]
fn skin_reference() {
    compare_spine_sample("skin", 0.001);
}

#[test]
#[ignore = "local normalized Spine fixture"]
fn character_reference() {
    compare_spine_sample("character", 0.001);
}

#[test]
#[ignore = "local normalized Spine fixture"]
fn stress_reference() {
    compare_spine_sample("stress", 0.001);
}

#[test]
#[ignore = "local normalized physics fixture"]
fn physics_reference() {
    compare_spine_sample("physics", 0.001);
}

#[test]
fn padding_remaps_all_owned_sequence_regions_on_one_page() {
    let mut session = session();
    let store = ResourceStore::default();
    let asset = id(5);
    let image = store.prepare_rgba(2, 2, vec![255; 16].into()).unwrap();
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |c| {
            c.edit_resource(zipzi_core::document::ResourceEdit::Create {
                id: asset.clone(),
                name: "Page".into(),
                before: None,
            })?;
            c.replace_image(&asset, image)?;
            c.import_spine(
                id(2).into(),
                include_str!("../../../fixtures/spine_compat/dating/timed-tracks.json"),
                "tile.png\nsize: 2,2\ntile0\nbounds: 0,0,1,2\ntile1\nbounds: 1,0,1,2",
                &HashMap::from([("tile.png".into(), asset.clone())]),
            )?;
            Ok(())
        })
        .unwrap();
    session.publish(draft.prepare("Sequence").unwrap()).unwrap();
    let before = session.snapshot().clone();
    let member = before
        .document()
        .rig()
        .unwrap()
        .members()
        .find(|m| before.document().mesh_sequence(m.target_id()).is_some())
        .unwrap();
    let mesh = member.target_id();
    let frames = &before.document().mesh_sequence(mesh).unwrap().frames;
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|frame| frame.asset == asset));
    assert_ne!(frames[0].uvs, frames[1].uvs);
    let mut draft = session.begin_draft();
    draft
        .batch(draft.source(), |c| {
            c.pad_mesh_texture(
                mesh,
                [2, 0, 0, 0],
                &store,
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap();
    session.publish(draft.prepare("Pad").unwrap()).unwrap();
    let updated = session.snapshot().document().mesh_sequence(mesh).unwrap();
    for (old, new) in frames.iter().zip(&updated.frames) {
        let expected: Vec<_> = old
            .uvs
            .iter()
            .map(|uv| zipzi_core::Vec2::new((uv.x + 1.) / 2., uv.y))
            .collect();
        assert_eq!(new.uvs, expected);
    }
    session.undo(session.version()).unwrap();
    assert_eq!(session.snapshot().content_id(), before.content_id());
}

#[test]
fn native_motion_queue_blends_before_solving_and_rewinds() {
    let mut session = session();
    let mut draft = session.begin_draft();
    let img = ResourceStore::default()
        .prepare_rgba(1, 1, vec![255; 4].into())
        .unwrap();
    let source = json!({"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"}],"slots":[{"name":"body","bone":"root","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"body":{"tile":{"width":2,"height":2}}}}],
        "animations":{"left":{"bones":{"root":{"translatex":[{"value":-10},{"time":2,"value":-10}]}}},
        "right":{"bones":{"root":{"translatex":[{"value":10},{"time":2,"value":10}]}}}}});
    draft
        .batch(draft.source(), |c| {
            c.replace_image(&id(4), img)?;
            c.import_spine(
                id(2).into(),
                &source.to_string(),
                "p.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
                &HashMap::from([("p.png".into(), id(4))]),
            )?;
            Ok(())
        })
        .unwrap();
    session.publish(draft.prepare("rig").unwrap()).unwrap();
    let snap = session.snapshot();
    let state = snap.document();
    let rig = state.rig().unwrap();
    let mut doc = state.builder();
    let clip_id = |name: &str| state.skeletal_motion_by_name(name).unwrap().id.as_str();
    for name in ["left", "right"] {
        let mut motion = state.motion(clip_id(name)).unwrap().clone();
        motion.fade_in = Some(if name == "right" { 1. } else { 0. });
        motion.fade_out = Some(if name == "left" { 1. } else { 0. });
        doc.replace_motion(motion).unwrap();
    }
    let state = doc.freeze().unwrap().state;
    let mut preview = zipzi_animation::MotionPreview::new(&state);
    preview.schedule_motion(clip_id("left"), 0.).unwrap();
    preview.schedule_motion(clip_id("right"), 0.5).unwrap();
    let mut samples = vec![];
    for t in [0.25, 1.0, 1.6, 1.0] {
        preview.seek(t).unwrap();
        let frame = preview.evaluate_drawables().unwrap();
        samples.push(
            frame
                .drawables
                .iter()
                .find(|d| d.id == rig.slots[0].members[0].mesh_id().unwrap())
                .unwrap()
                .positions[0]
                .x,
        );
    }
    assert!((samples[0] + 11.).abs() < 0.001);
    // Half of the outgoing displacement remains; the incoming pose is applied over it at half weight.
    assert!((samples[1] - 1.5).abs() < 0.01, "{samples:?}");
    assert!((samples[2] - 9.).abs() < 0.001);
    assert_eq!(samples[1], samples[3]);
}

#[test]
fn ordered_constraints_weighted_path_and_physics_replay_without_local_assets() {
    use zipzi_core::{
        BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneKeyform, SceneTrack,
    };
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../fixtures/spine_compat/export/ordered-constraints.json"
    ))
    .unwrap();
    let mut s = session();
    let mut draft = s.begin_draft();
    let image = ResourceStore::default()
        .prepare_rgba(1, 1, vec![255; 4].into())
        .unwrap();
    let clips = draft
        .batch(draft.source(), |c| {
            c.replace_image(&id(4), image)?;
            c.import_spine(
                id(2).into(),
                &json.to_string(),
                "p.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
                &HashMap::from([("p.png".into(), id(4))]),
            )
        })
        .unwrap();
    s.publish(draft.prepare("constraint fixture").unwrap())
        .unwrap();
    let doc = s.snapshot().clone();
    let prepared = doc.document().prepared_rig().unwrap().unwrap();
    let clip = &clips["move"];
    let solve = |p: &zipzi_animation::skeletal::SkeletalSample<'_>| {
        prepared.pose_worlds(p.pose(None)).unwrap()
    };
    let mut player = clip.player();
    let sample = player.advance_to(0.5, None).unwrap();
    let w = solve(&sample);
    for n in [2, 3] {
        assert!((w[n].origin[0] - 6.).abs() < 1e-6);
        assert!((w[n].origin[1] - 5.).abs() < 1e-6);
    }
    assert!((w[5].x_axis[1] / w[5].x_axis[0] - 5. / 6.).abs() < 1e-6);
    assert!(w[4].origin[1] < w[3].origin[1]);
    let reset = solve(&player.advance_to(0.75, None).unwrap());
    assert_eq!(reset[4].origin, reset[3].origin);
    player.advance_to(1., None).unwrap();
    assert_eq!(w, solve(&player.advance_to(0.5, None).unwrap()));
    let rig = doc.document().rig().unwrap();
    let mesh = rig
        .members()
        .find(|m| m.name() == "tile")
        .unwrap()
        .mesh_id()
        .unwrap();
    let mut preview = zipzi_animation::MotionPreview::new(doc.document());
    preview
        .schedule_motion(
            &doc.document().skeletal_motion_by_name("move").unwrap().id,
            0.,
        )
        .unwrap();
    let mut result = vec![];
    for time in [0.5, 0.9, 0.5] {
        preview.seek(time).unwrap();
        result.push(
            preview
                .evaluate_drawables()
                .unwrap()
                .drawables
                .iter()
                .find(|d| d.id == *mesh)
                .unwrap()
                .positions[0]
                .y,
        );
    }
    assert_eq!(result[0], result[2]);
    assert!(result[1] > result[0]);
    assert!(result[0] < 4.);

    let parameter = id(5);
    let binding = id(6);
    let axis = BindingAxis::new(&parameter, vec![0., 1.]);
    let driver = &rig.bones[1];
    let forms = [0., 10.].map(|y| zipzi_core::skeleton::BoneLocal { y, ..driver.setup });
    let property = zipzi_core::function::PropertyKey::Bone {
        bone: driver.id.clone(),
        channel: zipzi_core::skeleton::BoneChannel::Y,
    };
    let mut draft = s.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.create_parameter(Parameter {
                id: parameter.clone(),
                name: "Path offset".into(),
                maximum: 1.,
                ..Default::default()
            })?;
            edit.create_scene_binding(SceneBinding {
                id: binding.clone(),
                axes: vec![axis.clone()],
                track: SceneTrack::Properties(zipzi_core::ShapeSamples::bone(
                    driver.id.clone(),
                    true,
                    &[zipzi_core::skeleton::BoneChannel::Y],
                    &forms,
                )),
            })
        })
        .unwrap();
    assert!(s
        .publish(
            draft
                .prepare("Bind imported path bone to parameter")
                .unwrap()
        )
        .unwrap()
        .writes
        .animation_inputs_changed());
    let bound = s.snapshot().clone();
    let locals = zipzi_core::evaluation::sample_bone_base(bound.document(), |_| Some(1.)).unwrap();
    let worlds = bound
        .document()
        .prepared_rig()
        .unwrap()
        .unwrap()
        .pose_worlds(zipzi_core::skeleton::RigPoseInput {
            locals: Some(&locals),
            ..Default::default()
        })
        .unwrap();
    for n in [2, 3] {
        assert_eq!(worlds[n].origin, [6., 10.]);
    }
    assert!((worlds[5].x_axis[1] / worlds[5].x_axis[0] - 10. / 6.).abs() < 1e-6);

    let new_preview = |document: &zipzi_core::state::DocumentState, at| {
        let mut preview = zipzi_animation::MotionPreview::new(document);
        preview
            .schedule_motion(&document.skeletal_motion_by_name("move").unwrap().id, 0.1)
            .unwrap();
        preview
            .schedule_parameter_input(&parameter, at, 1.)
            .unwrap();
        preview
            .schedule_parameter_input(&parameter, 0.9, 0.5)
            .unwrap();
        preview
    };
    let vertex = |preview: &zipzi_animation::MotionPreview| {
        preview
            .evaluate_drawables()
            .unwrap()
            .drawables
            .into_iter()
            .find(|d| &d.id == mesh)
            .unwrap()
            .positions[0]
    };
    let mut continuous = new_preview(bound.document(), 0.2);
    let mut replay = new_preview(bound.document(), 0.2);
    continuous.seek(0.1).unwrap();
    for time in [0.5, 0.85, 0.95, 1.2] {
        continuous
            .advance_to_with_progress(time, |_, _| true)
            .unwrap();
        replay.seek(time).unwrap();
        assert_eq!(vertex(&continuous), vertex(&replay));
    }
    assert!(replay.seek_cache_stats().checkpoints > 0);
    replay.seek(0.5).unwrap();
    let before_edit = vertex(&replay);
    let mut late = new_preview(bound.document(), 0.45);
    late.seek(0.5).unwrap();
    assert!(before_edit.y > vertex(&late).y);

    let mut draft = s.begin_draft();
    draft
        .batch(draft.source(), |edit| {
            edit.set_scene_keyform(
                &binding,
                SceneKeyform::Property {
                    samples: vec![axis.samples[1].id.clone()],
                    key: property,
                    value: zipzi_core::ShapeValue::Coordinate { value: 20. },
                },
            )
        })
        .unwrap();
    assert!(s
        .publish(draft.prepare("Change bound path pose").unwrap())
        .unwrap()
        .writes
        .animation_inputs_changed());
    let updated = s.snapshot();
    let mut preview = new_preview(updated.document(), 0.2);
    preview.seek(0.5).unwrap();
    assert!(vertex(&preview).y > before_edit.y);
    assert_eq!(vertex(&replay), before_edit);
}

#[cfg(test)]
mod original_exports {
    use super::*;
    macro_rules! original {
        ($test:ident, $case:literal) => {
            #[test]
            #[ignore = "requires local screened Spine source and reference trace"]
            fn $test() {
                let tolerance = match $case {
                    "physics" => 0.025,
                    "sequence" => 0.005,
                    "character" => 0.003,
                    _ => 0.001,
                };
                compare_spine_input($case, tolerance, true);
            }
        };
    }
    original!(fk, "fk");
    original!(weights, "weights");
    original!(two_bone_ik, "two-bone-ik");
    original!(path, "path");
    original!(deform_40, "deform-40");
    original!(draw_order, "draw-order");
    original!(sequence, "sequence");
    original!(skin, "skin");
    original!(physics, "physics");
    original!(character, "character");
    original!(stress, "stress");
}

#[test]
fn imports_converter_binary_matrix_and_legacy_json_through_sdk() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat");
    let binaries = [
        "3.5",
        "3.6",
        "3.7",
        "3.8",
        "4.0",
        "4.1",
        "4.2",
        "4.3",
        "editor-4.3",
    ]
    .map(|v| format!("reach-{v}.skel"));
    for name in binaries.iter().map(String::as_str).chain([
        "source-3.7.json",
        "reach-3.8.json",
        "reach-4.2.json",
    ]) {
        let path = fixtures.join(name);
        let mut s = session();
        let mut draft = s.begin_draft();
        let image = ResourceStore::default()
            .prepare_rgba(16, 16, vec![255; 16 * 16 * 4].into())
            .unwrap();
        let data = fs::read(&path).unwrap();
        let atlas = "page.png\nsize: 16,16\ntile\nbounds: 0,0,16,16";
        let clips = draft
            .batch(draft.source(), |c| {
                c.replace_image(&id(4), image)?;
                c.import_spine(
                    id(2).into(),
                    &data,
                    atlas,
                    &HashMap::from([("page.png".into(), id(4))]),
                )
            })
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        s.publish(draft.prepare("import").unwrap()).unwrap();
        let clip = &clips["reach"];
        let pose = clip.sample(0.5).unwrap();
        assert!((pose.locals[0].x - 6.).abs() < 0.0001, "{}", path.display());
        assert!((pose.locals[0].y - 2.).abs() < 0.0001);
        let events = clip.events_between(None, 1.).unwrap();
        assert_eq!((events[0].int, events[0].string.as_str()), (-3, "override"));
        assert!(clip.sample(1.).unwrap().slots[0].placeholder_id.is_none());
    }
}

#[test]
#[ignore = "requires the optional Spine 4.3 examples checkout"]
fn editor_43_binary_matches_paired_json_exports() {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/spine-runtimes/examples");
    for (example, clip_name) in [
        ("goblins", "walk"),
        ("stretchyman", "sneak"),
        ("vine", "grow"),
    ] {
        let file = base
            .join(example)
            .join("export")
            .join(format!("{example}-pro"));
        let snapshots = ["json", "skel"].map(|ext| {
            let source = file.with_extension(ext);
            let project = zipzi_project::ProjectImporter::default()
                .import_spine(&source)
                .unwrap_or_else(|e| panic!("{}: {e:?}", source.display()));
            let doc = &project.document;
            let clip = zipzi_animation::skeletal::SkeletalClip::bind(doc, clip_name).unwrap();
            let mut snapshots = vec![];
            for t in [0., 0.375, 0.8] {
                let mut frame = DrawableFrame::default();
                clip.evaluate_on(
                    doc,
                    t,
                    None,
                    &Default::default(),
                    &mut FrameEvaluator::default(),
                    &mut frame,
                )
                .unwrap();
                snapshots.push(
                    frame
                        .drawables
                        .into_iter()
                        .map(|d| (d.visible, d.render_order, d.positions.to_vec()))
                        .collect::<Vec<_>>(),
                );
            }
            snapshots
        });
        for (json, skel) in snapshots[0].iter().zip(&snapshots[1]) {
            assert_eq!(json.len(), skel.len());
            for ((vis, order, points), (v, o, p)) in json.iter().zip(skel) {
                assert_eq!((vis, order), (v, o));
                assert_eq!(points.len(), p.len());
                for (a, b) in points.iter().zip(p) {
                    assert!(
                        (a.x - b.x).hypot(a.y - b.y) < 0.1,
                        "{example}: {a:?} vs {b:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn explicit_activation_and_restricted_time_reach_pose_edits_and_playback() {
    use std::sync::Arc;
    use zipzi_contract::kernel_commands::{BonePoseMode, BonePoseSpace, BonePoseTarget};
    use zipzi_core::{document::MotionCurve, function::BeforeFirst, skeleton::BoneChannel};
    let source = json!({"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"}],
    "animations":{
        "turn":{"bones":{"root":{"rotate":[{"time":1,"value":30},{"time":2,"value":60}]}}},
        "ease":{"bones":{"root":{"rotate":[{"value":0,"curve":[0.1,0,0.2,100]},{"time":1,"value":100}]}}}
    }});
    let mut s = session();
    let mut draft = s.begin_draft();
    let (turn, ease, bone) = draft
        .batch(draft.source(), |edit| {
            edit.import_spine(id(2).into(), source.to_string(), "", &HashMap::new())?;
            let doc = edit.read_document()?;
            let mut turn = doc.skeletal_motion_by_name("turn").unwrap().clone();
            let mut ease = doc.skeletal_motion_by_name("ease").unwrap().clone();
            let track =
                &mut Arc::make_mut(&mut turn.skeletal.as_mut().unwrap().channels).scalars[0];
            track.before_first = BeforeFirst::Evaluate;
            let bone = track.target.clone();
            let t = &mut Arc::make_mut(&mut ease.skeletal.as_mut().unwrap().channels).scalars[0];
            let seg = &mut Arc::make_mut(&mut t.curve.segments)[0];
            let [control1, control2] = seg.handles().unwrap();
            seg.curve = MotionCurve::Bezier {
                control1,
                control2,
                preset: None,
            };
            ease.restricted_beziers = true;
            let ids = (turn.id.clone(), ease.id.clone(), bone);
            edit.replace_motion(turn)?;
            edit.replace_motion(ease)?;
            Ok(ids)
        })
        .unwrap();
    s.publish(draft.prepare("Timed rotations").unwrap())
        .unwrap();
    let sample = |s: &zipzi_sdk::AuthoringSession, name: &str, time| {
        let doc = s.snapshot().document();
        let clip = doc.skeletal_motion_by_name(name).unwrap();
        let program = doc.function_snapshot().unwrap();
        let v = program
            .sample(
                &doc.motion_source(&clip.id).unwrap().function_id,
                &[("time".into(), time)].into(),
            )
            .unwrap();
        let pose = zipzi_animation::skeletal::SkeletalClip::bind(doc, name)
            .unwrap()
            .sample(time)
            .unwrap()
            .locals[0]
            .rotation;
        assert!((pose - v.values().next().unwrap().scalar().unwrap()).abs() < 1e-4);
        pose
    };
    assert_eq!(sample(&s, "turn", 0.), 30.);
    assert_eq!(sample(&s, "ease", 0.25), 15.625);
    let mut d = s.begin_draft();
    d.batch(d.source(), |edit| {
        edit.write_bone_pose(
            &turn,
            0.,
            vec![BonePoseTarget {
                bone: bone.clone(),
                space: BonePoseSpace::Parent,
                mode: BonePoseMode::Offset,
                x: None,
                y: None,
                rotation: Some(5.),
            }],
            &Default::default(),
        )?;
        edit.edit_motion_curve(
            &ease,
            zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                bone,
                channel: BoneChannel::Rotation,
                track_id: id(771),
                key_id: id(772),
                time: 0.25,
                value: None,
            },
        )
    })
    .unwrap();
    s.publish(d.prepare("Offset and split").unwrap()).unwrap();
    assert_eq!(sample(&s, "turn", 0.), 35.);
    for t in [0.125, 0.25, 0.375, 0.75] {
        assert!((sample(&s, "ease", t) - 100. * t * t * (3. - 2. * t)).abs() < 1e-4);
    }
    s.undo(s.version()).unwrap();
    assert_eq!(sample(&s, "turn", 0.), 30.);
    s.redo(s.version()).unwrap();
    assert_eq!(sample(&s, "turn", 0.), 35.);
}
