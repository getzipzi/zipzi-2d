use super::*;
use crate::document::{PackageAttachment, PhysicsEdit, PoseEdit};
use crate::{ModelSetup, Parameter};
use serde_json::json;

fn id(n: u32) -> String {
    format!("30000000-0000-4000-8000-{n:012x}")
}

fn clip() -> MotionClipView {
    serde_json::from_value(json!({
        "id": id(100), "name": "Motion", "duration": 1., "fps": 30.,
        "looping": false, "restricted_beziers": false,
        "fade_in": null, "fade_out": null, "track_order": [],
        "tracks": [{"id": id(101), "target": {"kind":"property","key":{"kind":"parameter","parameter":id(2)}},
            "before_first": "evaluate", "initial": {"id": id(102), "time": 0., "value": 0.},
            "segments": [], "fade_in": null, "fade_out": null, "extensions": {}}],
        "events": [{"id": id(103), "time": 0., "value": "cue", "extensions": {}}],
        "extensions": {}, "meta_extensions": {}, "opaque_source_ids": null
    }))
    .unwrap()
}

fn fixture() -> DocumentBuilder {
    let mut d = DocumentState::new(id(1), ModelSetup::default())
        .unwrap()
        .builder();
    assert!(d
        .create_parameter(Parameter {
            id: id(2),
            ..Default::default()
        })
        .is_ok());
    for intent in [
        PhysicsEdit::CreateGroup {
            asset_id: id(10),
            id: id(11),
            name: "Rig".into(),
            before: None,
        },
        PhysicsEdit::CreateInput {
            group_id: id(11),
            id: id(12),
            before: None,
        },
    ] {
        d.edit_physics(intent).unwrap();
    }
    let node = d
        .physics()
        .as_ref()
        .and_then(|a| a.data.settings.iter().find(|g| g.id == id(11)))
        .unwrap()
        .vertices
        .last()
        .unwrap()
        .id
        .clone();
    d.edit_physics(PhysicsEdit::CreateOutput {
        group_id: id(11),
        id: id(13),
        node_id: node,
        before: None,
    })
    .unwrap();
    for intent in [
        PoseEdit::CreateGroup {
            pose_id: id(20),
            id: id(21),
            name: "Pose".into(),
            before: None,
        },
        PoseEdit::CreateEntry {
            group_id: id(21),
            id: id(22),
            before: None,
        },
        PoseEdit::CreateLink {
            entry_id: id(22),
            id: id(23),
            before: None,
        },
    ] {
        d.edit_pose(intent).unwrap();
    }
    Arc::make_mut(&mut d.content.package_attachments).push(PackageAttachment {
        id: id(30),
        path: "sound.wav".into(),
        bytes: None,
    });
    let registration = |n| super::MotionRegistration {
        id: id(n),
        clip_id: id(100),
        fade_in: None,
        fade_out: None,
        sound: None,
        extensions: Default::default(),
    };
    Arc::make_mut(&mut d.content.motion_groups).push(super::MotionGroup {
        id: id(31),
        name: "Group".into(),
        entries: vec![registration(32)],
    });
    Arc::make_mut(&mut d.content.motion_roots).push(registration(33));
    d
}

#[test]
fn bulk_motion_validation_retains_collisions_with_nested_document_identities() {
    let d = fixture();
    let valid = clip();
    assert!(d.validate_motion(&valid).is_ok());
    let model = d.content.model();
    let reserved = model.base_identity_set();
    for identity in reserved {
        assert!(
            d.content.model().contains_id(identity),
            "unexpected identity {identity}"
        );
        for kind in 0..3 {
            let mut candidate = valid.clone();
            match kind {
                0 => candidate.tracks[0].id = identity.into(),
                1 => candidate.tracks[0].initial.id = identity.into(),
                _ => candidate.events[0].id = identity.into(),
            }
            assert_eq!(
                d.validate_motion(&candidate).code,
                "DUPLICATE_ID",
                "{identity} kind {kind}"
            );
        }
    }
    for n in [1, 2, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33] {
        assert!(d
            .content
            .model()
            .base_identity_set()
            .contains(id(n).as_str()));
    }
}

#[test]
fn bulk_motion_validation_excludes_only_the_current_clips_nested_keys() {
    let mut d = fixture();
    let original = clip();
    d.create_motion(original.clone()).unwrap();
    assert!(d.validate_motion(&original).is_ok());
    let mut other = original.clone();
    other.id = id(200);
    other.name = "Other".into();
    assert_eq!(d.validate_motion(&other).code, "DUPLICATE_ID");
    other.tracks[0].id = id(201);
    other.tracks[0].initial.id = id(202);
    other.events[0].id = id(203);
    assert!(d.validate_motion(&other).is_ok());
    other.tracks[0].initial.time = f32::NAN;
    assert_eq!(d.validate_motion(&other).code, "INVALID_MOTION_POINT");
}

#[test]
fn parameter_edits_use_motion_key_identities_from_their_own_snapshot() {
    let mut initial = fixture();
    initial.create_motion(clip()).unwrap();
    let base = initial.freeze().unwrap().state;
    assert!(base.contains_id(&id(102)));

    let parameter = Parameter {
        id: id(102),
        ..Default::default()
    };
    let mut collision = base.builder();
    collision.create_parameter(parameter.clone()).unwrap();
    assert_eq!(collision.freeze().unwrap_err().code, "DUPLICATE_ID");

    let mut replacement = clip();
    replacement.tracks[0].initial.id = id(104);
    let mut edit = base.builder();
    edit.replace_motion(replacement).unwrap();
    let changed = edit.freeze().unwrap().state;
    assert!(changed.contains_id(&id(104)));
    assert!(!changed.contains_id(&id(102)));
    assert!(base.contains_id(&id(102)));
    assert!(!base.contains_id(&id(104)));
    let mut edit = changed.builder();
    edit.create_parameter(parameter).unwrap();
    edit.freeze().unwrap();
}

#[test]
fn scoped_motion_replacement_reuses_layout_and_checks_identity_changes() {
    let mut d = fixture();
    let original = clip();
    d.create_motion(original.clone()).unwrap();
    let mut other = original.clone();
    other.id = id(200);
    other.name = "Other".into();
    other.tracks[0].id = id(201);
    other.tracks[0].initial.id = id(202);
    other.events[0].id = id(203);
    d.create_motion(other).unwrap();
    let mut editor = EditorState::default();
    editor.objects.entry(id(103)).or_default().hidden_in_editor = true;
    d.set_editor_state(editor).unwrap();
    let base = d.freeze().unwrap().state;

    let mut next = original.clone();
    next.tracks[0].initial.value = 0.5;
    Arc::make_mut(&mut next.tracks[0].segments).push(MotionSegment::new(
        MotionKey {
            id: id(104),
            time: 0.5,
            value: 1.,
        },
        MotionCurve::Linear {},
    ));
    let mut update = base.builder();
    update.replace_motion(next.clone()).unwrap();
    assert!(update.validate_motion_payload().unwrap());
    let frozen = update.freeze().unwrap();
    assert_eq!(frozen.state.motion(&original.id), Some(&next));
    assert_eq!(
        frozen.state.evaluation_layout_id(),
        base.evaluation_layout_id()
    );
    assert!(frozen.writes.animation_inputs_changed());

    // The new snapshot shares the evaluation cache, but the insertion has
    // changed ownership of the ID checked while writing the first candidate.
    let mut other = frozen.state.motion(&id(200)).unwrap().clone();
    other.tracks[0].initial.id = id(104);
    let mut newer = frozen.state.builder();
    newer.replace_motion(other).unwrap();
    assert!(!newer.validate_motion_payload().unwrap());
    assert_eq!(newer.freeze().unwrap_err().code, "DUPLICATE_ID");

    for used in [id(202), id(12)] {
        let mut duplicate = next.clone();
        Arc::make_mut(&mut duplicate.tracks[0].segments)[0].end.id = used;
        let mut invalid = base.builder();
        invalid.replace_motion(duplicate).unwrap();
        assert!(!invalid.validate_motion_payload().unwrap());
        assert_eq!(invalid.freeze().unwrap_err().code, "DUPLICATE_ID");
    }

    let mut removes_referenced_event = next.clone();
    removes_referenced_event.events.clear();
    let mut invalid = base.builder();
    invalid.replace_motion(removes_referenced_event).unwrap();
    assert!(!invalid.validate_motion_payload().unwrap());
    assert_eq!(invalid.freeze().unwrap_err().code, "INVALID_EDITOR_STATE");

    let mut mixed = base.builder();
    mixed.replace_motion(next).unwrap();
    mixed.remove_parameter(&id(2)).unwrap();
    assert!(!mixed.validate_motion_payload().unwrap());
    assert!(mixed.freeze().is_err());
}

#[test]
fn motion_curve_validation_checks_frame_counts_and_preset_provenance() {
    use crate::document::{
        MotionCurve, MotionEasingPreset, MotionFrameStep, MotionKey, MotionSegment,
    };
    let d = fixture();
    let mut clip = clip();
    let start = clip.tracks[0].initial.point();
    let end = MotionKey {
        id: id(110),
        time: 1.,
        value: 1.,
    };
    let [control1, control2] = MotionEasingPreset::EaseIn
        .mapped_controls(start, end.point())
        .unwrap();
    clip.tracks[0].segments = Arc::new(vec![MotionSegment::new(
        end,
        MotionCurve::Bezier {
            control1,
            control2,
            preset: Some(MotionEasingPreset::EaseIn),
        },
    )]);
    assert!(d.validate_motion(&clip).is_ok());
    let mut bad = clip.clone();
    Arc::make_mut(&mut bad.tracks[0].segments)[0].frame_step =
        MotionFrameStep::EveryFrames { frames: 0 };
    assert_eq!(d.validate_motion(&bad).code, "INVALID_MOTION_FRAME_STEP");
    let mut bad = clip.clone();
    let MotionCurve::Bezier { control1, .. } =
        &mut Arc::make_mut(&mut bad.tracks[0].segments)[0].curve
    else {
        panic!()
    };
    control1.value += 0.01;
    assert_eq!(d.validate_motion(&bad).code, "INVALID_MOTION_EASING_PRESET");
    clip.restricted_beziers = true;
    assert_eq!(d.validate_motion(&clip).code, "RESTRICTED_BEZIER_PRESET");
    Arc::make_mut(&mut clip.tracks[0].segments)[0].curve = MotionCurve::AutoSmooth {};
    assert!(d.validate_motion(&clip).is_ok());
}

#[test]
fn scoped_skeletal_scalar_replacement_reuses_layout_and_validates_identities_and_curves() {
    use crate::skeleton::{
        Bone, BoneChannel, BoneLocal, BoundChannel, Channel, Inherit, LegacyInterval, NumericCurve,
        SkeletalChannels, SkeletalMotion,
    };
    let mut d = fixture();
    d.create_part(crate::Part {
        id: id(40),
        runtime_id: "PartRig".into(),
        name: "Rig".into(),
        ..Default::default()
    })
    .unwrap();
    d.create_bone(
        Some(id(40).into()),
        Bone {
            id: id(41),
            name: "Root".into(),
            parent_id: None,
            length: 40.,
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            setup: BoneLocal::default(),
            ..Default::default()
        },
    )
    .unwrap();
    let scalar_track = |track_id: u32, key0: u32, channel: BoneChannel, value: f32| BoundChannel {
        before_first: zipzi_contract::function::BeforeFirst::Inactive,
        id: id(track_id),
        initial_key_id: id(key0),
        target: id(41),
        channel: Channel::Bone(channel),
        curve: NumericCurve {
            initial: MotionPoint { time: 0., value },
            segments: Arc::new(vec![]),
        },
    };
    let mut original = clip();
    original.skeletal = Some(SkeletalMotion {
        binding_name: "walk".into(),
        channels: Arc::new(SkeletalChannels {
            scalars: vec![scalar_track(500, 501, BoneChannel::Rotation, 10.)],
            ..Default::default()
        }),
    });
    d.create_motion(original.clone()).unwrap();
    let mut other = clip();
    other.id = id(200);
    other.name = "Other".into();
    other.tracks[0].id = id(201);
    other.tracks[0].initial.id = id(202);
    other.events[0].id = id(203);
    other.skeletal = Some(SkeletalMotion {
        binding_name: "idle".into(),
        channels: Arc::new(SkeletalChannels {
            scalars: vec![scalar_track(600, 601, BoneChannel::Rotation, 0.)],
            ..Default::default()
        }),
    });
    d.create_motion(other).unwrap();
    let base = d.freeze().unwrap().state;

    // The first bone channel added to an ordinary motion follows the same
    // validation path and must preserve the unique skeletal binding name.
    let mut without_bones = original.clone();
    without_bones.skeletal = None;
    let mut strip = base.builder();
    strip.replace_motion(without_bones).unwrap();
    let ordinary = strip.freeze().unwrap().state;
    let mut first = ordinary.builder();
    first.replace_motion(original.clone()).unwrap();
    assert!(first.validate_motion_payload().unwrap());
    assert_eq!(
        first.freeze().unwrap().state.evaluation_layout_id(),
        ordinary.evaluation_layout_id()
    );
    let mut duplicate_name = original.clone();
    duplicate_name.skeletal.as_mut().unwrap().binding_name = "idle".into();
    let mut invalid = ordinary.builder();
    invalid.replace_motion(duplicate_name).unwrap();
    assert!(invalid.freeze().is_err());

    // Value-only skeletal scalar edit + newly appended X/Y tracks (4 added IDs)
    // must take the scoped path and share EvaluationLayout.
    let mut next = original.clone();
    {
        let channels = Arc::make_mut(&mut next.skeletal.as_mut().unwrap().channels);
        channels.scalars[0].curve.initial.value = 25.;
        channels
            .scalars
            .push(scalar_track(510, 511, BoneChannel::X, 5.));
        channels
            .scalars
            .push(scalar_track(512, 513, BoneChannel::Y, -3.));
    }
    let mut update = base.builder();
    assert!(update.validate_motion(&next).is_ok());
    update.replace_authored_motion(next.clone()).unwrap();
    assert!(update.validate_motion_payload().unwrap());
    let frozen = update.freeze().unwrap();
    assert_eq!(
        frozen.state.evaluation_layout_id(),
        base.evaluation_layout_id()
    );
    assert!(frozen.writes.animation_inputs_changed());

    // Duplicate ID against another motion's skeletal key must match full validation.
    let mut dup_other = next.clone();
    Arc::make_mut(&mut dup_other.skeletal.as_mut().unwrap().channels).scalars[1].initial_key_id =
        id(601);
    assert_eq!(
        base.builder().validate_motion(&dup_other).code,
        base.content.model().validate_motion(&dup_other).code
    );
    assert!(!base.builder().validate_motion(&dup_other).is_ok());
    let mut invalid = base.builder();
    invalid.replace_motion(dup_other).unwrap();
    assert!(!invalid.validate_motion_payload().unwrap());
    assert_eq!(invalid.freeze().unwrap_err().code, "DUPLICATE_ID");

    // Duplicate ID against an unchanged track in the same clip must be rejected.
    let mut dup_same = next.clone();
    Arc::make_mut(&mut dup_same.skeletal.as_mut().unwrap().channels).scalars[1].initial_key_id =
        id(501);
    assert_eq!(
        base.builder().validate_motion(&dup_same).code,
        base.content.model().validate_motion(&dup_same).code
    );
    assert!(!base.builder().validate_motion(&dup_same).is_ok());

    // Non-finite scalar curve value must fail scoped validation with INVALID_SKELETAL_CLIP.
    let mut bad_curve = original.clone();
    Arc::make_mut(&mut bad_curve.skeletal.as_mut().unwrap().channels).scalars[0]
        .curve
        .initial
        .value = f32::NAN;
    assert_eq!(
        base.builder().validate_motion(&bad_curve).code,
        "INVALID_SKELETAL_CLIP"
    );

    // Out-of-order segment time must fail scoped validation.
    let mut bad_time = original.clone();
    {
        let channels = Arc::make_mut(&mut bad_time.skeletal.as_mut().unwrap().channels);
        channels.scalars[0].curve.initial.time = 0.5;
        Arc::make_mut(&mut channels.scalars[0].curve.segments).push(
            LegacyInterval {
                key_id: id(520),
                end: MotionPoint {
                    time: 0.25,
                    value: 1.,
                },
                stepped: false,
                continuous: false,
                spine_bezier: None,
                interior: vec![],
            }
            .try_into()
            .unwrap(),
        );
    }
    assert_eq!(
        base.builder().validate_motion(&bad_time).code,
        "INVALID_SKELETAL_CLIP"
    );

    // Unknown bone target on appended track must fail scoped validation.
    let mut bad_target = original.clone();
    {
        let channels = Arc::make_mut(&mut bad_target.skeletal.as_mut().unwrap().channels);
        let mut t = scalar_track(530, 531, BoneChannel::X, 1.);
        t.target = id(999);
        channels.scalars.push(t);
    }
    assert_eq!(
        base.builder().validate_motion(&bad_target).code,
        "INVALID_SKELETAL_CLIP"
    );
}

#[test]
fn scoped_curve_checks_match_full_validation_for_shared_and_detached_segments() {
    use crate::document::{
        MotionCurve, MotionEasingPreset, MotionFrameStep, MotionKey, MotionSegment,
    };
    let mut d = fixture();
    let mut source = clip();
    let mut second = source.tracks[0].clone();
    second.id = id(120);
    second.initial.id = id(121);
    let end = MotionKey {
        id: id(122),
        time: 1.,
        value: 1.,
    };
    let [control1, control2] = MotionEasingPreset::EaseIn
        .mapped_controls(second.initial.point(), end.point())
        .unwrap();
    second.segments = Arc::new(vec![MotionSegment::new(
        end,
        MotionCurve::Bezier {
            control1,
            control2,
            preset: Some(MotionEasingPreset::EaseIn),
        },
    )]);
    source.tracks.push(second);
    d.create_motion(source).unwrap();
    let base = d.freeze().unwrap().state;
    let edit = base.builder();
    let original = base.motion(&id(100)).unwrap();
    let check = |change: fn(&mut MotionClipView), valid: bool| {
        let mut candidate = original.clone();
        candidate.tracks[0].initial.value = 0.7;
        change(&mut candidate);
        let full = edit.content.model().validate_motion(&candidate);
        assert_eq!(full.is_ok(), valid);
        assert_eq!(edit.validate_motion(&candidate).code, full.code);
    };
    check(|_| {}, true);
    check(|c| c.duration = 0.3, false);
    check(|c| c.restricted_beziers = true, false);
    check(|c| c.tracks[1].initial.value = 0.5, false);
    check(|c| c.tracks[1].fade_in = Some(-1.), false);
    check(|c| c.tracks[0].initial.id = id(122), false);
    check(|c| c.events[0].id = id(122), false);
    check(
        |c| Arc::make_mut(&mut c.tracks[1].segments)[0].end.id = id(102),
        false,
    );
    check(
        |c| {
            Arc::make_mut(&mut c.tracks[1].segments)[0].frame_step =
                MotionFrameStep::EveryFrames { frames: 0 }
        },
        false,
    );
    check(
        |c| Arc::make_mut(&mut c.tracks[1].segments)[0].curve = MotionCurve::Linear {},
        true,
    );
}

#[test]
fn direct_track_changes_share_unselected_uses_and_invalidate_positions() {
    let mut builder = fixture();
    let mut original = clip();
    original.track_order = vec![id(101)];
    builder.create_motion(original).unwrap();
    let base = builder.freeze().unwrap().state;
    let source = base.motion_source(&id(100)).unwrap();
    let retained = &source.tracks.uses[0];
    let mut extra = retained.data().unwrap();
    extra.id = id(104);
    let TrackContent::Numeric { initial, .. } = &mut extra.content else {
        unreachable!()
    };
    initial.id = id(105);
    let mut builder = base.builder();
    let mut draft = builder.motion_track_draft(&id(100)).unwrap();
    draft.create(extra).unwrap();
    builder.install_motion_tracks(draft, |_, _| Ok(())).unwrap();
    let added = builder.freeze().unwrap().state;
    assert_eq!(added.motion_key(&id(105)).unwrap().1.id(), id(104));
    assert!(base.motion_key(&id(105)).is_none());
    let changed = added.motion_source(&id(100)).unwrap();
    assert_eq!(changed.track_order, [id(101), id(104)]);
    assert!(Arc::ptr_eq(retained, &changed.tracks.uses[0]));
    let mut builder = added.builder();
    let mut draft = builder.motion_track_draft(&id(100)).unwrap();
    draft.delete(id(101)).unwrap();
    builder.install_motion_tracks(draft, |_, _| Ok(())).unwrap();
    let removed = builder.freeze().unwrap().state;
    assert!(removed.motion_key(&id(102)).is_none());
    assert_eq!(removed.motion_key(&id(105)).unwrap().1.id(), id(104));
    assert_eq!(
        removed.motion_source(&id(100)).unwrap().track_order,
        [id(104)]
    );
}
