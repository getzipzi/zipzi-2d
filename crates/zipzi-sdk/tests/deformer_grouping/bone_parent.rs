use super::*;
use fixture::id;
use zipzi_core::{
    skeleton::{Bone, BoneLocal, Inherit},
    SceneTrack, ShapeSamples, SpaceParentId, WarpShape,
};

fn curved(folded: bool) -> AuthoringSession {
    let mut s = setup();
    s.edit("Curved destination", |e| {
        let points = |shift: f32| {
            (0..3)
                .flat_map(|j| {
                    (0..3).map(move |i| {
                        let x = if folded && i == 2 { 0. } else { 30. * i as f32 };
                        Vec2::new(x + if j == 1 { 8. } else { 0. } + shift, 20. * j as f32)
                    })
                })
                .collect()
        };
        crate::support::insert_transform(
            e,
            Transform {
                id: id(500),
                warp: WarpTransform {
                    rows: 2,
                    columns: 2,
                    quad: true,
                    points: points(0.),
                    bezier: None,
                },
                ..Default::default()
            },
        )?;
        let axes = || {
            vec![BindingAxis {
                parameter_id: id(5),
                keys: vec![0., 1.],
                ..Default::default()
            }]
        };
        e.create_scene_binding(SceneBinding {
            id: id(501),
            axes: axes(),
            track: SceneTrack::Properties(ShapeSamples::warp(
                id(500),
                2,
                2,
                [0., 10.].map(|shift| {
                    (
                        WarpShape {
                            positions: points(shift),
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            )),
        })?;
        for (n, x, y) in [(502, 19., 10.), (503, 49., 30.)] {
            let pose = |d| BoneLocal {
                x: x + d,
                y,
                rotation: 735.,
                scale_x: 1.5,
                scale_y: 1.5,
                ..Default::default()
            };
            e.create_bone(
                None,
                Bone {
                    id: id(n),
                    setup: pose(0.),
                    base_angle: 2.,
                    inherit: Inherit::Direction,
                    ..Default::default()
                },
            )?;
            e.create_scene_binding(SceneBinding {
                id: id(n + 10),
                axes: axes(),
                track: SceneTrack::Properties(ShapeSamples::uniform_bone(
                    id(n),
                    &[pose(0.), pose(10.)],
                )),
            })?;
        }
        Ok(())
    })
    .unwrap();
    s
}
fn compare(a: &DrawableFrame, b: &DrawableFrame) {
    for n in [502, 503] {
        let first = a.bones.iter().find(|v| v.id == id(n)).unwrap();
        let next = b.bones.iter().find(|v| v.id == id(n)).unwrap();
        for (p, q) in [
            (first.origin, next.origin),
            (first.x_axis, next.x_axis),
            (first.y_axis, next.y_axis),
        ] {
            assert!(
                (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-4,
                "{n}: {p:?} -> {q:?}"
            );
        }
    }
}
#[test]
fn each_bone_uses_its_own_inverse_pivot_and_signed_warp_tangent() {
    let mut s = curved(false);
    let initial = s.snapshot().clone();
    let before = samples(&mut s);
    let mut edit = preserving_edit(&[502, 503], 500);
    let history = s.history_state();
    let failed = crate::support::prepared(&s, |e| {
        e.edit_scene(
            SceneEdit::Reparent { edit: edit.clone() },
            Default::default(),
            &Default::default(),
        )
    });
    assert!(
        failed.is_err(),
        "a frozen pose cannot prove the varying domain"
    );
    assert_eq!(s.history_state(), history);
    edit.strategy = ReparentStrategy::PreserveEditState;
    edit.context.as_mut().unwrap().parameter_domain.clear();
    s.edit("Two pivots", |e| {
        e.edit_scene(
            SceneEdit::Reparent { edit },
            Default::default(),
            &Default::default(),
        )
    })
    .unwrap();
    let after = samples(&mut s);
    compare(&before[1], &after[1]);
    let doc = s.snapshot().document();
    let a = doc.bone(&id(502)).unwrap();
    let b = doc.bone(&id(503)).unwrap();
    assert_ne!(a.base_angle, b.base_angle);
    assert_eq!([a.setup.rotation, b.setup.rotation], [735.; 2]);
    for (bone, y) in [(a, 0.25), (b, 0.75)] {
        assert_eq!(bone.parent_id, SpaceParentId::warp(id(500)));
        assert!((bone.setup.y - y).abs() < 1e-5);
    }
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().content_id(), initial.content_id());
    s.redo(s.version()).unwrap();
    compare(&after[1], &samples(&mut s)[1]);
}

#[test]
fn typed_bone_command_uses_the_edited_parameter_snapshot_both_ways() {
    let mut s = curved(false);
    let before = samples(&mut s);
    for parent in [SpaceParentId::warp(id(500)), None] {
        s.edit("Reparent", |e| {
            e.reparent_bone(&id(502), parent.clone(), [(id(5), 0.3)].into())
        })
        .unwrap();
        compare(&before[1], &samples(&mut s)[1]);
        assert_eq!(
            s.snapshot().document().bone(&id(502)).unwrap().parent_id,
            parent
        );
    }
}

#[test]
fn ambiguous_warp_destination_preserves_the_entire_history() {
    let mut s = curved(true);
    let base = s.snapshot().clone();
    let history = s.history_state();
    let error = s
        .edit("Fold", |e| {
            e.reparent_bone(
                &id(502),
                SpaceParentId::warp(id(500)),
                [(id(5), 0.3)].into(),
            )
        })
        .unwrap_err();
    assert_eq!(error.code, "SINGULAR_PARENT", "{error:?}");
    assert!(error.message.contains(&id(500)) && error.message.contains(&id(502)));
    assert_eq!(s.snapshot().content_id(), base.content_id());
    assert_eq!(s.history_state(), history);
}

fn add_motion(s: &mut AuthoringSession, channel: Option<zipzi_core::skeleton::BoneChannel>) {
    use zipzi_core::{
        document::{MotionClipView, MotionPoint},
        skeleton::*,
    };
    let mut tracks = SkeletalChannels::default();
    if let Some(c) = channel {
        tracks.scalars.push(BoundChannel {
            before_first: Default::default(),
            id: id(601),
            initial_key_id: id(602),
            target: id(502),
            channel: Channel::Bone(c),
            curve: NumericCurve {
                initial: MotionPoint {
                    time: 0.,
                    value: 1.,
                },
                segments: Default::default(),
            },
        });
    } else {
        tracks.warps.insert(
            id(500),
            SkeletalKeyTrack {
                id: id(601),
                keys: vec![WarpKey {
                    id: id(602),
                    time: 0.,
                    rows: 2,
                    columns: 2,
                    offsets: vec![Vec2::new(1., 2.); 9].into(),
                    bezier: None,
                }]
                .into(),
            },
        );
    }
    s.edit("Add track", |e| {
        e.create_motion(MotionClipView {
            id: id(600),
            name: "Pose".into(),
            duration: 1.,
            fps: 30.,
            looping: false,
            restricted_beziers: false,
            fade_in: None,
            fade_out: None,
            execution_order: vec![],
            track_order: vec![],
            tracks: Default::default(),
            events: Default::default(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: Some(SkeletalMotion {
                binding_name: "Pose".into(),
                channels: tracks.into(),
            }),
        })
    })
    .unwrap();
}

#[test]
fn incompatible_motion_offsets_are_named_and_angular_tracks_remain_intact() {
    use zipzi_core::skeleton::BoneChannel as C;
    for channel in [Some(C::X), Some(C::Y), Some(C::Rotation), None] {
        let mut s = curved(false);
        add_motion(&mut s, channel);
        let base = s.snapshot().clone();
        let history = s.history_state();
        let result = s.edit("Change basis", |e| {
            if channel.is_some() {
                e.reparent_bone(
                    &id(502),
                    SpaceParentId::warp(id(500)),
                    [(id(5), 0.3)].into(),
                )
            } else {
                let mut edit = preserving_edit(&[500], 502);
                edit.strategy = ReparentStrategy::PreserveEditState;
                edit.context.as_mut().unwrap().parameter_domain.clear();
                e.edit_scene(
                    SceneEdit::Reparent { edit },
                    Default::default(),
                    &Default::default(),
                )
                .map(|_| ())
            }
        });
        if channel == Some(C::Rotation) {
            result.unwrap();
            assert_eq!(
                s.snapshot().document().motion(&id(600)),
                base.document().motion(&id(600))
            );
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.code, "REPARENT_MOTION_SPACE", "{error:?}");
            for key in [
                id(600),
                id(601),
                id(if channel.is_some() { 502 } else { 500 }),
            ] {
                assert!(error.message.contains(&key), "{error:?}");
            }
            assert_eq!(s.snapshot().content_id(), base.content_id());
            assert_eq!(s.history_state(), history);
        }
    }
}

use zipzi_contract::kernel_commands::{BonePoseMode, BonePoseSpace, BonePoseTarget};

fn fk_session(folded: bool) -> AuthoringSession {
    let mut s = curved(folded);
    s.edit("Attach to the lattice", |e| {
        e.create_bone(
            None,
            Bone {
                id: id(530),
                parent_id: SpaceParentId::warp(id(500)),
                inherit: Inherit::Direction,
                setup: BoneLocal {
                    x: 0.2,
                    y: 0.15,
                    rotation: 21.,
                    ..Default::default()
                },
                base_angle: 17.,
                ..Default::default()
            },
        )?;
        e.create_bone(
            None,
            Bone {
                id: id(531),
                parent_id: SpaceParentId::bone(id(530)),
                setup: BoneLocal {
                    x: 5.,
                    rotation: -12.,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    })
    .unwrap();
    add_motion(&mut s, None);
    s
}
fn fk_target(n: u32, x: f64, y: f64, r: f64) -> BonePoseTarget {
    BonePoseTarget {
        bone: id(n),
        space: BonePoseSpace::World,
        mode: BonePoseMode::Set,
        x: Some(x),
        y: Some(y),
        rotation: Some(r),
    }
}
fn animated(s: &AuthoringSession) -> zipzi_core::evaluation::EvaluatedRigPose {
    let mut edit = zipzi_animation::MotionEditingPreview::new(s.snapshot().document());
    edit.sample(Some(&id(600)), 0.).unwrap();
    edit.evaluate_drawables_with_pose().unwrap().1
}
#[test]
fn fk_updates_the_tangent_after_moving_and_solves_children_after_the_animated_parent() {
    let mut s = fk_session(false);
    let initial = s.snapshot().clone();
    let targets = vec![
        fk_target(531, 38., 35., 65.),
        fk_target(530, 20., 32., -15.),
    ];
    s.edit("Two targets", |e| {
        e.write_bone_pose(&id(600), 0., targets.clone(), &Default::default())
    })
    .unwrap();
    let pose = animated(&s);
    for t in targets {
        let i = s
            .snapshot()
            .document()
            .rig()
            .unwrap()
            .bones
            .iter()
            .position(|b| b.id == t.bone)
            .unwrap();
        let w = pose.worlds[i];
        assert!(
            (w.origin[0] - t.x.unwrap()).hypot(w.origin[1] - t.y.unwrap()) < 0.001,
            "{t:?}: {w:?}"
        );
        let angle = w.x_axis[1].atan2(w.x_axis[0]).to_degrees();
        assert!((angle - t.rotation.unwrap()).abs() < 0.001, "{t:?}: {w:?}");
        if t.bone == id(530) {
            // The clip has a Warp motion displacement of (+1, +2).
            assert!((pose.locals[i].y - 0.75).abs() < 1e-5);
        }
    }
    s.undo(s.version()).unwrap();
    assert_eq!(initial.content_id(), s.snapshot().content_id());
    s.redo(s.version()).unwrap();
    assert_eq!(pose.worlds, animated(&s).worlds);
}
#[test]
fn failed_warp_inverse_rolls_back_earlier_targets_but_local_uv_remains_editable() {
    let mut s = fk_session(true);
    let initial = s.snapshot().clone();
    let history = s.history_state();
    let err = s
        .edit("Mixed", |e| {
            e.write_bone_pose(
                &id(600),
                0.,
                vec![fk_target(502, 10., 15., 5.), fk_target(530, 20., 32., -15.)],
                &Default::default(),
            )
        })
        .unwrap_err();
    assert_eq!(err.code, "SINGULAR_PARENT", "{err:?}");
    assert_eq!(initial.content_id(), s.snapshot().content_id());
    assert_eq!(history, s.history_state());
    let local = BonePoseTarget {
        space: BonePoseSpace::Parent,
        rotation: None,
        ..fk_target(530, 0.42, 0.7, 0.)
    };
    s.edit("UV", |e| {
        e.write_bone_pose(&id(600), 0., vec![local], &Default::default())
    })
    .unwrap();
    let index = s
        .snapshot()
        .document()
        .rig()
        .unwrap()
        .bones
        .iter()
        .position(|b| b.id == id(530))
        .unwrap();
    let uv = animated(&s).locals[index];
    assert!((uv.x - 0.42).hypot(uv.y - 0.7) < 1e-6, "{uv:?}");
}

#[test]
fn warp_group_rejects_changed_translation_axes_before_publication() {
    use zipzi_core::skeleton::BoneChannel as C;
    for channel in [C::X, C::Y, C::Rotation] {
        let mut s = curved(false);
        add_motion(&mut s, Some(channel));
        let before = s.snapshot().clone();
        let history = s.history_state();
        let result = s.edit("Group", |c| {
            c.group_deformer(
                creation(400, true),
                vec![id(502), id(503)],
                Default::default(),
                &Default::default(),
            )
            .map(|_| ())
        });
        if channel == C::Rotation {
            result.unwrap();
            assert_eq!(
                s.snapshot().document().motion(&id(600)),
                before.document().motion(&id(600))
            );
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.code, "REPARENT_MOTION_SPACE");
            for key in [id(600), id(601), id(502)] {
                assert!(error.message.contains(&key));
            }
            assert_eq!(s.snapshot().content_id(), before.content_id());
            assert_eq!(s.history_state(), history);
        }
    }
}
