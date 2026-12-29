use super::common::id;
use zipzi_core::document::{MotionContainer, MotionEdit};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::skeleton::{Bone, BoneChannel, BoneDisplay, BoneLocal};
use zipzi_core::{Canvas, Part, Vec2};
use zipzi_editor_core::*;

pub(super) fn rig() -> anyhow::Result<(Editor, tempfile::TempDir)> {
    rig_at_scale(1., 1.)
}

fn rig_at_scale(sx: f32, sy: f32) -> anyhow::Result<(Editor, tempfile::TempDir)> {
    let temp = tempfile::tempdir()?;
    let mut sdk =
        crate::support::fixture_session(&id(1), Canvas::new(200., 200., Vec2::default(), 1.))?;
    crate::support::publish_fixture(&mut sdk, "Overlapping controls", |edit| {
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: id(2),
                ..Default::default()
            },
        )?;
        for (n, x, length, icon) in [(3, 0., 80., "arrowRight"), (4, 8., 0., "ik")] {
            let bone = Bone {
                id: id(n),
                name: format!("Bone {n}"),
                parent_id: None,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                length,
                setup: BoneLocal {
                    x,
                    scale_x: if n == 3 { sx } else { 1. },
                    scale_y: if n == 3 { sy } else { 1. },
                    ..Default::default()
                },
                ..Default::default()
            };
            edit.create_bone(Some(id(2).into()), bone.clone())?;
            edit.set_bone_properties(
                bone,
                Some(BoneDisplay {
                    icon: icon.into(),
                    icon_size: 2.,
                    ..Default::default()
                }),
            )?;
        }
        edit.edit_motion(MotionEdit::Create {
            id: id(5),
            name: "Motion".into(),
            registration_id: id(6),
            destination: MotionContainer::Root,
        })
    })?;
    let path = temp.path().join("rig.zipzi");
    crate::support::save_fixture(&mut sdk, &path)?;
    Ok((
        crate::support::editor_from_document(Document::open(&path)?),
        temp,
    ))
}

pub(super) fn present(
    editor: &mut Editor,
    b: ViewportBinding,
    eval: &mut AnimationEvaluator,
) -> anyhow::Result<OverlaySnapshot> {
    if b.kind == ViewportKind::Modeling {
        let frame = editor.preview_for(b)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        return Ok(editor.overlay_for_viewport(b));
    }
    editor.invalidate_animation_requests();
    let request = editor.animation_request().unwrap();
    let content = eval.evaluate(&request, |_, _| true)?;
    let content = editor.project_animation_viewport(b, &content);
    let (v, t) = editor
        .animation_viewport_request(b, content.identity)
        .unwrap();
    assert!(editor.present_animation_canvas(
        v,
        content.snapshot,
        Some((content.geometry.unwrap(), t))
    ));
    Ok(editor.animation_object_overlay(v))
}

pub(super) fn setup(
    editor: &mut Editor,
    workspace: LayoutTemplate,
    eval: &mut AnimationEvaluator,
) -> anyhow::Result<ViewportBinding> {
    editor.set_workspace(workspace)?;
    if workspace == LayoutTemplate::Modeling {
        editor.enter_setup(editor.active_id().unwrap())?;
    } else {
        editor.resume_function(editor.active_id().unwrap())?;
    }
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        height: 360.,
        scale_factor: 1.,
    });
    let mut b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    if workspace == LayoutTemplate::Animation {
        editor.select_motion(
            b.document,
            MotionSelection {
                clip_id: id(5),
                entry: None,
            },
        )?;
        editor.pause_animation();
        editor.set_animation_preview_mode(b.document, AnimationPreviewMode::Editing)?;
        b = editor.primary_viewport_binding().unwrap();
        let overlay = present(editor, b, eval)?;
        let bone = overlay.bones.iter().find(|b| !b.foreground).unwrap();
        let point = if bone.tip == bone.origin {
            ViewportPoint {
                x: bone.origin.x - 10.,
                y: bone.origin.y - 8.,
            }
        } else {
            ViewportPoint {
                x: bone.origin.x + 48.,
                y: bone.origin.y,
            }
        };
        if let Some(token) = editor
            .begin_canvas_gesture(b, point, false, false, false)?
            .capture
        {
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
        }
    } else {
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Bone,
            id(3),
        )))?;
    }
    Ok(b)
}

#[test]
fn ring_drag_commits_on_release_at_the_exact_input() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut evaluator = AnimationEvaluator::default();
    let b = setup(&mut editor, LayoutTemplate::Animation, &mut evaluator)?;
    let frame = 1. / editor.timeline_projection().unwrap().fps;
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let session = editor.document().unwrap().runtime_session_id();
    crate::support::publish_host(&host, client, session, "Moving joint", |cmd| {
        for (key, time, value) in [(8, 0., 0.), (9, frame, 100.)] {
            cmd.edit_motion_curve(
                &id(5),
                zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                    bone: id(3),
                    channel: BoneChannel::X,
                    track_id: id(7),
                    key_id: id(key),
                    time,
                    value: Some(value),
                },
            )?;
        }
        Ok(())
    })?;
    editor.sync_runtime()?;
    editor.seek_timeline(b.document, 0.7 * frame)?;
    let ring = present(&mut editor, b, &mut evaluator)?.bone_ring.unwrap();
    let press = ViewportPoint {
        x: ring.origin.x + ring.radius,
        y: ring.origin.y,
    };
    let release = ViewportPoint {
        x: ring.origin.x,
        y: ring.origin.y - ring.radius,
    };
    let token = editor
        .begin_canvas_gesture(b, press, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(token, CanvasInput::Up { point: release })?;
    let authored = present(&mut editor, b, &mut evaluator)?.bone_ring.unwrap();
    assert!((authored.origin.x - ring.origin.x).abs() < 0.001);
    assert_eq!(editor.animation().unwrap().edit_time, 0.7 * frame);
    let model = editor.document().unwrap().skeletal_document();
    let clip = zipzi_animation::skeletal::SkeletalClip::bind_motion(&model, &id(5))?;
    let pose = clip.sample(0.7 * frame)?;
    assert!((pose.locals[0].rotation - 90.).abs() < 0.001);
    Ok(())
}

#[test]
fn occluded_root_translates_from_inside_ring_in_both_workspaces() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let b = setup(&mut editor, workspace, &mut eval)?;
        let overlay = present(&mut editor, b, &mut eval)?;
        let ring = overlay.bone_ring.unwrap();
        let (root, radius) = (ring.origin, ring.radius);
        assert_eq!(radius, 22.);
        let foreground = overlay.bones.iter().find(|bone| bone.foreground).unwrap();
        let press = foreground.origin;
        assert_eq!(press.x - root.x, 8.);
        let token = editor
            .begin_canvas_gesture(b, press, false, false, false)?
            .capture
            .unwrap();
        let point = ViewportPoint {
            x: press.x + 13.,
            y: press.y - 7.,
        };
        editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point,
                left_down: true,
            },
        )?;
        editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
        let after = present(&mut editor, b, &mut eval)?;
        assert_eq!(
            after.bone_ring.unwrap().origin,
            ViewportPoint {
                x: root.x + 13.,
                y: root.y - 7.
            }
        );
        assert_eq!(
            after.bones.iter().find(|b| b.foreground).unwrap().origin,
            press
        );
        if workspace == LayoutTemplate::Animation {
            for (channel, expected) in [(BoneChannel::X, 13.), (BoneChannel::Y, 7.)] {
                let projection = editor.timeline_projection().unwrap();
                let channel = projection
                    .channel(&TimelineChannelId::Property(StateProperty::Bone {
                        bone: id(3),
                        channel,
                    }))
                    .unwrap();
                assert_eq!(
                    projection.tracks[&channel.tracks[0]].keys[0].value,
                    expected
                );
            }
        }
    }
    Ok(())
}

#[test]
fn custom_icon_scale_edges_write_independent_axes_in_both_workspaces() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, workspace, &mut eval)?;
        let mut overlay = present(&mut editor, binding, &mut eval)?;
        let root = overlay.bone_ring.unwrap().origin;
        for (edge, dx, dy, channel, expected) in [
            (0, 40., 0., BoneChannel::ScaleX, 1.5),
            (1, 0., -14., BoneChannel::ScaleY, 2.),
            (2, 0., -7., BoneChannel::ScaleY, 1.5),
        ] {
            let (a, b) = overlay.bone_scale_edges.unwrap()[edge];
            let press = ViewportPoint {
                x: (a.x + b.x) * 0.5,
                y: (a.y + b.y) * 0.5,
            };
            let point = ViewportPoint {
                x: press.x + dx,
                y: press.y + dy,
            };
            let token = editor
                .begin_canvas_gesture(binding, press, false, false, false)?
                .capture
                .unwrap();
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point,
                    left_down: true,
                },
            )?;
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            overlay = present(&mut editor, binding, &mut eval)?;
            let bone = overlay.bones.iter().find(|bone| bone.selected).unwrap();
            assert_eq!(bone.origin, root);
            assert_eq!(bone.tip.x - root.x, 120.);
            assert_eq!(bone.scale_y, if edge == 0 { 1. } else { expected });
            assert_eq!(bone.icon_size, 2.);
            assert_eq!(bone.icon_angle, 0.);
            if workspace == LayoutTemplate::Animation {
                let projection = editor.timeline_projection().unwrap();
                let row = projection
                    .channel(&TimelineChannelId::Property(StateProperty::Bone {
                        bone: id(3),
                        channel,
                    }))
                    .unwrap();
                let keys = &projection.tracks[&row.tracks[0]].keys;
                assert_eq!(keys.len(), 1);
                assert_eq!(keys[0].value, expected);
            }
            assert_eq!(
                editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .bone(&id(3))
                    .unwrap()
                    .length,
                80.
            );
        }
        if workspace == LayoutTemplate::Animation {
            let projection = editor.timeline_projection().unwrap();
            let track = &projection
                .channel(&TimelineChannelId::Property(StateProperty::Bone {
                    bone: id(3),
                    channel: BoneChannel::ScaleY,
                }))
                .unwrap()
                .tracks[0];
            let host = editor.runtime_host();
            let client = host.write().register_client()?;
            let session = editor.document().unwrap().runtime_session_id();
            crate::support::publish_host(&host, client, session, "Lock scale Y", |cmd| {
                let mut state = cmd.read_document()?.editor_state().clone();
                state.objects.entry(track.clone()).or_default().locked = true;
                cmd.replace_editor_state(state)
            })?;
            editor.sync_runtime()?;
            overlay = present(&mut editor, binding, &mut eval)?;
            let restrictions = &overlay.feedback.bone_handle_restrictions;
            assert!(
                restrictions.scale_x.is_none()
                    && restrictions.translate.is_none()
                    && restrictions.rotate.is_none()
            );
            assert!(
                restrictions
                    .scale_y
                    .as_deref()
                    .unwrap()
                    .contains("read-only")
            );
            for (i, (a, b)) in overlay.bone_scale_edges.unwrap().into_iter().enumerate() {
                let point = ViewportPoint {
                    x: (a.x + b.x) * 0.5,
                    y: (a.y + b.y) * 0.5,
                };
                editor.hover_animation_object(binding, Some(point));
                assert_eq!(
                    editor.canvas_hover_hint(),
                    if i == 0 {
                        None
                    } else {
                        restrictions.scale_y.clone()
                    }
                );
            }
        }
    }
    Ok(())
}

#[test]
fn selected_ring_rotates_from_each_quadrant_in_both_workspaces() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, workspace, &mut eval)?;
        for (dx, dy) in [(22., 0.), (0., 22.), (-22., 0.), (0., -22.)] {
            let before = present(&mut editor, binding, &mut eval)?;
            let root = before.bone_ring.unwrap().origin;
            let old_tip = before.bones.iter().find(|b| b.selected).unwrap().tip;
            let press = ViewportPoint {
                x: root.x + dx,
                y: root.y + dy,
            };
            let point = ViewportPoint {
                x: root.x + dy,
                y: root.y - dx,
            };
            let token = editor
                .begin_canvas_gesture(binding, press, false, false, false)?
                .capture
                .unwrap();
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            let after = present(&mut editor, binding, &mut eval)?;
            let bone = after.bones.iter().find(|b| b.selected).unwrap();
            assert_eq!(bone.origin, root);
            let [dx, dy] = after.bone_ring.unwrap().direction;
            let length = (bone.tip.x - root.x).hypot(bone.tip.y - root.y);
            assert!((dx * length - (bone.tip.x - root.x)).abs() < 0.001);
            assert!((dy * length - (bone.tip.y - root.y)).abs() < 0.001);
            assert!((bone.tip.x - root.x - (old_tip.y - root.y)).abs() < 0.001);
            assert!((bone.tip.y - root.y + (old_tip.x - root.x)).abs() < 0.001);
        }
    }
    Ok(())
}

#[test]
fn custom_icon_picking_tracks_y_and_ignores_x_reflections_and_collapse() -> anyhow::Result<()> {
    for (sx, sy, hit) in [
        (1., 1., false),
        (3., 1., false),
        (-2., -2., true),
        (0., 2., true),
        (1., 0., false),
    ] {
        let (mut editor, _assets) = rig_at_scale(sx, sy)?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, LayoutTemplate::Modeling, &mut eval)?;
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Part,
            id(2),
        )))?;
        let overlay = present(&mut editor, binding, &mut eval)?;
        let bone = overlay.bones.iter().find(|b| !b.foreground).unwrap();
        assert!(bone.icon_angle.abs() < 0.001);
        let root = bone.origin;
        editor.hover_canvas(
            binding,
            Some(ViewportPoint {
                x: root.x - 10.,
                y: root.y + 22.,
            }),
        )?;
        let overlay = editor.overlay_for_viewport(binding);
        assert_eq!(
            overlay
                .bones
                .iter()
                .find(|b| !b.foreground)
                .unwrap()
                .hovered,
            hit,
            "Scale ({sx}, {sy})"
        );
    }
    Ok(())
}

#[test]
fn ring_rotates_a_custom_icon_with_collapsed_x_in_both_workspaces() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig_at_scale(0., 1.)?;
        let mut eval = AnimationEvaluator::default();
        let b = setup(&mut editor, workspace, &mut eval)?;
        let ring = present(&mut editor, b, &mut eval)?.bone_ring.unwrap();
        let (root, radius) = (ring.origin, ring.radius);
        let press = ViewportPoint {
            x: root.x + radius,
            y: root.y,
        };
        let end = ViewportPoint {
            x: root.x,
            y: root.y - radius,
        };
        let token = editor
            .begin_canvas_gesture(b, press, false, false, false)?
            .capture
            .unwrap();
        editor.update_canvas_gesture(token, CanvasInput::Up { point: end })?;
        let overlay = present(&mut editor, b, &mut eval)?;
        let bone = overlay.bones.iter().find(|b| b.selected).unwrap();
        assert_eq!(bone.origin, bone.tip);
        let [dx, dy] = overlay.bone_ring.unwrap().direction;
        assert!(dx.abs() < 0.001 && (dy + 1.).abs() < 0.001);
        assert!((bone.icon_angle + std::f32::consts::FRAC_PI_2).abs() < 0.001);
    }
    Ok(())
}

#[test]
fn captured_ring_cursor_tracks_pointer_and_keeps_its_tangent_at_pivot() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, workspace, &mut eval)?;
        let ring = present(&mut editor, binding, &mut eval)?.bone_ring.unwrap();
        let (root, radius) = (ring.origin, ring.radius);
        let press = ViewportPoint {
            x: root.x + radius,
            y: root.y,
        };
        let token = editor
            .begin_canvas_gesture(binding, press, false, false, false)?
            .capture
            .unwrap();
        let top = ViewportPoint {
            x: root.x,
            y: root.y - radius,
        };
        let left = ViewportPoint {
            x: root.x - radius,
            y: root.y,
        };
        for (point, expected) in [
            (top, 0_f32),
            (root, 0.),
            (left, -std::f32::consts::FRAC_PI_2),
        ] {
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point,
                    left_down: true,
                },
            )?;
            let overlay = present(&mut editor, binding, &mut eval)?;
            assert_eq!(
                overlay.feedback.bone_handle_hint,
                Some(CanvasGestureKind::Rotate)
            );
            assert!((overlay.feedback.active_handle_radians - expected).cos() > 0.9999);
        }
        editor.update_canvas_gesture(token, CanvasInput::Cancel)?;
    }
    Ok(())
}

#[test]
fn zero_length_bone_hides_length_handle_and_removes_its_hit_target() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let binding = setup(&mut editor, LayoutTemplate::Modeling, &mut eval)?;
    let key = property::bone::LENGTH.key;
    let set_length = |editor: &mut Editor, from, to| {
        editor.commit_properties(
            editor.editing_context_token().unwrap(),
            ObjectRef::new(ObjectKind::Bone, id(3)),
            PropertyPatch {
                scope: PropertyScope::Object,
                expected: [(key, PropertyValue::Float(from))].into(),
                changes: [(key, PropertyValue::Float(to))].into(),
            },
        )
    };
    set_length(&mut editor, 80., 1.)?;
    let short = present(&mut editor, binding, &mut eval)?;
    let (point, editable) = short.bone_length_handle.unwrap();
    assert!(editable);
    let hint = |editor: &mut Editor, point| -> anyhow::Result<_> {
        editor.hover_canvas(binding, Some(point))?;
        Ok(editor
            .overlay_for_viewport(binding)
            .feedback
            .bone_handle_hint)
    };
    assert_eq!(
        hint(&mut editor, point)?,
        Some(CanvasGestureKind::BoneLength)
    );

    set_length(&mut editor, 1., 0.)?;
    let zero = present(&mut editor, binding, &mut eval)?;
    assert!(zero.bone_length_handle.is_none());
    assert_ne!(
        hint(&mut editor, point)?,
        Some(CanvasGestureKind::BoneLength)
    );
    let ring = zero.bone_ring.unwrap();
    let left = ViewportPoint {
        x: ring.origin.x - ring.radius,
        y: ring.origin.y,
    };
    assert_eq!(hint(&mut editor, left)?, Some(CanvasGestureKind::Rotate));

    editor.execute(EditorCommand::Undo)?;
    let restored = present(&mut editor, binding, &mut eval)?;
    assert_eq!(restored.bone_length_handle, Some((point, true)));
    assert_eq!(
        hint(&mut editor, point)?,
        Some(CanvasGestureKind::BoneLength)
    );
    Ok(())
}

#[test]
fn modeling_cursor_follows_tilted_shaft_length_and_scale_handles() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let binding = setup(&mut editor, LayoutTemplate::Modeling, &mut eval)?;
    let ring = present(&mut editor, binding, &mut eval)?.bone_ring.unwrap();
    let (root, radius) = (ring.origin, ring.radius);
    let angle = 32_f32.to_radians();
    let along = |length: f32| ViewportPoint {
        x: root.x + angle.cos() * length,
        y: root.y + angle.sin() * length,
    };
    let press = ViewportPoint {
        x: root.x + radius,
        y: root.y,
    };
    let token = editor
        .begin_canvas_gesture(binding, press, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Up {
            point: along(radius),
        },
    )?;
    let overlay = present(&mut editor, binding, &mut eval)?;
    let edges = overlay.bone_scale_edges.unwrap();
    let midpoint = |(a, b): (ViewportPoint, ViewportPoint)| ViewportPoint {
        x: (a.x + b.x) / 2.,
        y: (a.y + b.y) / 2.,
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    for (point, gesture, radians) in [
        (along(48.), CanvasGestureKind::Rotate, angle + quarter),
        (along(80.), CanvasGestureKind::BoneLength, angle),
        (midpoint(edges[0]), CanvasGestureKind::Scale, angle),
        (
            midpoint(edges[1]),
            CanvasGestureKind::Scale,
            angle - quarter,
        ),
    ] {
        editor.hover_canvas(binding, Some(point))?;
        let hovered = editor.overlay_for_viewport(binding);
        assert_eq!(hovered.feedback.bone_handle_hint, Some(gesture));
        assert!((hovered.feedback.active_handle_radians - radians).cos() > 0.9999);
    }
    Ok(())
}

#[test]
fn shear_grips_edit_one_angle_in_select_and_shear_modes() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, workspace, &mut eval)?;
        let history = editor.document().unwrap().history_lengths().0;
        for focused in [false, true] {
            if focused {
                let cmd = editor.command_for_viewport(
                    CommandId::BoneShear,
                    binding,
                    CommandSource::Shortcut,
                );
                editor.dispatch(cmd)?;
            }
            for (channel, gesture) in [
                (BoneChannel::ShearX, CanvasGestureKind::BoneShearX),
                (BoneChannel::ShearY, CanvasGestureKind::BoneShearY),
            ] {
                let overlay = present(&mut editor, binding, &mut eval)?;
                assert_eq!(overlay.bone_ring.is_none(), focused);
                assert_eq!(overlay.bone_scale_edges.is_none(), focused);
                if focused {
                    assert!(overlay.bone_length_handle.is_none());
                }
                let grips = overlay.bone_shear_handles.unwrap();
                let x = channel == BoneChannel::ShearX;
                let press = if x { grips.x } else { grips.y };
                let root = grips.origin;
                assert!(grips.x.x < root.x && grips.y.y < root.y);
                let point = |degrees: f32| {
                    let (s, c) = degrees.to_radians().sin_cos();
                    let (u, v) = (press.x - root.x, press.y - root.y);
                    ViewportPoint {
                        x: root.x + c * u + s * v,
                        y: root.y - s * u + c * v,
                    }
                };
                let token = editor
                    .begin_canvas_gesture(binding, press, false, false, false)?
                    .capture
                    .unwrap();
                for degrees in [12., -45.] {
                    let to = point(degrees);
                    editor.update_canvas_gesture(
                        token,
                        CanvasInput::Move {
                            point: to,
                            left_down: true,
                        },
                    )?;
                    let preview = present(&mut editor, binding, &mut eval)?;
                    assert_eq!(preview.feedback.active_gesture, Some(gesture));
                    let moved = preview.bone_shear_handles.unwrap();
                    let grip = if x { moved.x } else { moved.y };
                    assert!(
                        (grip.x - to.x).hypot(grip.y - to.y) < 0.001,
                        "{moved:?} {to:?}"
                    );
                    assert_eq!(
                        if x { moved.y } else { moved.x },
                        if x { grips.y } else { grips.x }
                    );
                    assert_eq!(editor.document().unwrap().history_lengths().0, history);
                }
                editor.update_canvas_gesture_with_modifiers(
                    token,
                    CanvasInput::Up { point: point(29.) },
                    true,
                    false,
                )?;
                let model = editor.document().unwrap().skeletal_document();
                let pose = if workspace == LayoutTemplate::Animation {
                    let clip =
                        zipzi_animation::skeletal::SkeletalClip::bind_motion(&model, &id(5))?;
                    let projection = editor.timeline_projection().unwrap();
                    let row = projection
                        .channel(&TimelineChannelId::Property(StateProperty::Bone {
                            bone: id(3),
                            channel,
                        }))
                        .unwrap();
                    assert_eq!(projection.tracks[&row.tracks[0]].keys.len(), 1);
                    clip.sample(0.)?.locals[0]
                } else {
                    model.bone(&id(3)).unwrap().setup
                };
                assert_eq!(pose.rotation, 0.);
                assert_eq!((pose.scale_x, pose.scale_y), (1., 1.));
                assert_eq!(
                    (pose.shear_x, pose.shear_y),
                    if x { (30., 0.) } else { (0., 30.) }
                );
                assert_eq!(editor.document().unwrap().history_lengths().0, history + 1);
                editor.execute(EditorCommand::Undo)?;
                assert_eq!(
                    present(&mut editor, binding, &mut eval)?.bone_shear_handles,
                    Some(grips)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn shear_arc_ends_are_pickable_without_taking_over_the_rotation_ring() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let binding = setup(&mut editor, LayoutTemplate::Modeling, &mut eval)?;
    let overlay = present(&mut editor, binding, &mut eval)?;
    let grips = overlay.bone_shear_handles.unwrap();
    let ring = overlay.bone_ring.unwrap();
    for (grip, gesture) in [
        (grips.x, CanvasGestureKind::BoneShearX),
        (grips.y, CanvasGestureKind::BoneShearY),
    ] {
        let (dx, dy) = (grip.x - grips.origin.x, grip.y - grips.origin.y);
        let radius = dx.hypot(dy);
        let (x, y) = (dx / radius, dy / radius);
        for (r, tangent, expected) in [
            (ring.radius + 3., 0., CanvasGestureKind::Rotate),
            (radius - 1., -6., gesture),
            (radius - 1., 6., gesture),
        ] {
            editor.hover_canvas(
                binding,
                Some(ViewportPoint {
                    x: grips.origin.x + r * x - tangent * y,
                    y: grips.origin.y + r * y + tangent * x,
                }),
            )?;
            assert_eq!(
                editor
                    .overlay_for_viewport(binding)
                    .feedback
                    .bone_handle_hint,
                Some(expected)
            );
        }
    }
    Ok(())
}

#[test]
fn shear_grips_stay_distinct_when_the_local_axes_coincide() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let binding = setup(&mut editor, LayoutTemplate::Modeling, &mut eval)?;
    let initial = present(&mut editor, binding, &mut eval)?;
    let grips = initial.bone_shear_handles.unwrap();
    let token = editor
        .begin_canvas_gesture(binding, grips.y, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(token, CanvasInput::Up { point: grips.x })?;
    let parallel = present(&mut editor, binding, &mut eval)?;
    let grips = parallel.bone_shear_handles.unwrap();
    assert_eq!(grips.x.y, grips.y.y);
    assert!(grips.y.x < grips.x.x);
    for (point, gesture) in [
        (grips.x, CanvasGestureKind::BoneShearX),
        (grips.y, CanvasGestureKind::BoneShearY),
        (
            parallel.bone_length_handle.unwrap().0,
            CanvasGestureKind::BoneLength,
        ),
    ] {
        editor.hover_canvas(binding, Some(point))?;
        assert_eq!(
            editor
                .overlay_for_viewport(binding)
                .feedback
                .bone_handle_hint,
            Some(gesture)
        );
    }
    Ok(())
}

#[test]
fn collapsed_axis_disables_only_its_shear_grip_and_preserves_keyboard_editing() -> anyhow::Result<()>
{
    let (mut editor, _assets) = rig_at_scale(0., 1.)?;
    let mut eval = AnimationEvaluator::default();
    let binding = setup(&mut editor, LayoutTemplate::Modeling, &mut eval)?;
    let overlay = present(&mut editor, binding, &mut eval)?;
    let restrictions = &overlay.feedback.bone_handle_restrictions;
    assert!(restrictions.shear_x.is_some() && restrictions.shear_y.is_none());
    editor.hover_canvas(binding, Some(overlay.bone_shear_handles.unwrap().x))?;
    assert_eq!(editor.canvas_hover_hint(), restrictions.shear_x.clone());
    let cmd = editor.command_for_viewport(CommandId::BoneShear, binding, CommandSource::Shortcut);
    editor.dispatch(cmd)?;
    present(&mut editor, binding, &mut eval)?;
    let nudge = editor.begin_bone_nudge(binding, NudgeDirection::Right, 1.)?;
    nudge.finish(&mut editor)?;
    let model = editor.document().unwrap().skeletal_document();
    assert_eq!(model.bone(&id(3)).unwrap().setup.shear_x, 1.);
    Ok(())
}

#[test]
fn locked_transform_handles_explain_restrictions_on_hover_in_both_workspaces() -> anyhow::Result<()>
{
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, workspace, &mut eval)?;
        let host = editor.runtime_host();
        let client = host.write().register_client()?;
        let session = editor.document().unwrap().runtime_session_id();
        crate::support::publish_host(&host, client, session, "Lock selected bone", |cmd| {
            let mut state = cmd.read_document()?.editor_state().clone();
            state.objects.entry(id(3)).or_default().locked = true;
            cmd.replace_editor_state(state)
        })?;
        editor.sync_runtime()?;
        let overlay = present(&mut editor, binding, &mut eval)?;
        let ring = overlay.bone_ring.unwrap();
        let midpoint = |(a, b): (ViewportPoint, ViewportPoint)| ViewportPoint {
            x: (a.x + b.x) / 2.,
            y: (a.y + b.y) / 2.,
        };
        let restrictions = &overlay.feedback.bone_handle_restrictions;
        for reason in [
            &restrictions.translate,
            &restrictions.rotate,
            &restrictions.scale_x,
            &restrictions.scale_y,
            &restrictions.shear_x,
            &restrictions.shear_y,
        ] {
            assert!(reason.as_deref().unwrap().contains("locked"));
        }
        let mut points = vec![
            ring.origin,
            ViewportPoint {
                x: ring.origin.x - ring.radius,
                y: ring.origin.y,
            },
        ];
        points.extend(overlay.bone_scale_edges.unwrap().map(midpoint));
        let shear = overlay.bone_shear_handles.unwrap();
        points.extend([shear.x, shear.y]);
        if let Some((tip, editable)) = overlay.bone_length_handle {
            assert!(!editable);
            points.push(tip);
        }
        for point in points {
            if workspace == LayoutTemplate::Modeling {
                editor.hover_canvas(binding, Some(point))?;
                let hovered = editor.overlay_for_viewport(binding);
                assert_eq!(
                    hovered.feedback.bone_handle_hint,
                    Some(CanvasGestureKind::Unavailable)
                );
            } else {
                editor.hover_animation_object(binding, Some(point));
            }
            assert!(
                editor
                    .canvas_hover_hint()
                    .as_deref()
                    .is_some_and(|msg| msg.contains("locked"))
            );
        }
        if workspace == LayoutTemplate::Modeling {
            editor.hover_canvas(binding, None)?;
        } else {
            editor.hover_animation_object(binding, None);
        }
        assert_eq!(editor.canvas_hover_hint(), None);
    }
    Ok(())
}

#[test]
fn physics_offsets_follow_authored_handles_in_both_workspaces() -> anyhow::Result<()> {
    use zipzi_contract::authoring::RigEdit;
    use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind, PhysicsConfig, RigConstraint};

    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
        let (mut editor, _assets) = rig()?;
        let host = editor.runtime_host();
        let client = host.write().register_client()?;
        let session = editor.document().unwrap().runtime_session_id();
        crate::support::publish_host(&host, client, session, "Spring", |cmd| {
            cmd.edit_rig(RigEdit::CreateConstraint {
                constraint: RigConstraint {
                    id: id(7),
                    name: "Spring".into(),
                    target: id(3),
                    bones: vec![id(3)],
                    kind: ConstraintKind::Physics(PhysicsConfig {
                        translation: [1., 1.],
                        rotate: 1.,
                        scale: 1.,
                        shear: 0.,
                        scale_y: Default::default(),
                        fps: 60.,
                        limit: 5000.,
                        reference_scale: 100.,
                    }),
                    setup: [(ConstraintChannel::Gravity, 10.)].into(),
                    globals: vec![],
                    skin_required: false,
                    legacy_spine_42: false,
                },
            })?;
            cmd.edit_motion_curve(
                &id(5),
                zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                    bone: id(3),
                    channel: BoneChannel::Rotation,
                    track_id: id(8),
                    key_id: id(9),
                    time: 0.5,
                    value: Some(0.),
                },
            )
        })?;
        editor.sync_runtime()?;
        let mut eval = AnimationEvaluator::default();
        let binding = setup(&mut editor, workspace, &mut eval)?;
        if workspace == LayoutTemplate::Animation {
            editor.seek_timeline(binding.document, 0.5)?;
        }
        for channel in [
            BoneChannel::Rotation,
            BoneChannel::X,
            BoneChannel::ScaleX,
            BoneChannel::ScaleY,
        ] {
            let overlay = present(&mut editor, binding, &mut eval)?;
            let bone = overlay.bones.iter().find(|bone| bone.selected).unwrap();
            assert!(bone.constrained);
            let ring = overlay.bone_ring.unwrap();
            let root = ring.origin;
            let [x, y] = ring.direction;
            let point = |p: ViewportPoint, dx, dy| ViewportPoint {
                x: p.x + dx,
                y: p.y + dy,
            };
            let (press, release, expected) = match channel {
                BoneChannel::Rotation => {
                    if workspace == LayoutTemplate::Animation {
                        assert!(y.abs() > 0.01, "gravity must visibly deflect the bone");
                    }
                    (
                        point(root, x * ring.radius, y * ring.radius),
                        point(root, y * ring.radius, -x * ring.radius),
                        90.,
                    )
                }
                BoneChannel::X => (root, point(root, 13., -7.), 13.),
                _ => {
                    let scale_x = channel == BoneChannel::ScaleX;
                    let (a, b) = overlay.bone_scale_edges.unwrap()[usize::from(!scale_x)];
                    let mid = point(a, (b.x - a.x) * 0.5, (b.y - a.y) * 0.5);
                    let length = (bone.tip.x - root.x).hypot(bone.tip.y - root.y).max(24.);
                    let end = if scale_x {
                        point(mid, x * length * 0.5, y * length * 0.5)
                    } else {
                        point(mid, y * 7., -x * 7.)
                    };
                    (mid, end, 1.5)
                }
            };
            let token = editor
                .begin_canvas_gesture(binding, press, false, false, false)?
                .capture
                .unwrap();
            editor.update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point: release,
                    left_down: true,
                },
            )?;
            let candidate = present(&mut editor, binding, &mut eval)?;
            let shown = candidate.bones.iter().find(|b| b.selected).unwrap();
            match channel {
                BoneChannel::Rotation => assert!((shown.icon_angle - bone.icon_angle).abs() > 0.1),
                BoneChannel::X => assert_ne!(shown.origin, root),
                BoneChannel::ScaleX => assert_ne!(shown.tip, bone.tip),
                BoneChannel::ScaleY => assert!((shown.scale_y - expected).abs() < 0.001),
                _ => unreachable!(),
            }
            editor.update_canvas_gesture(token, CanvasInput::Up { point: release })?;
            let state = editor.document().unwrap().skeletal_document();
            let local = if workspace == LayoutTemplate::Animation {
                assert_eq!(state.bone(&id(3)).unwrap().setup, BoneLocal::default());
                zipzi_animation::skeletal::SkeletalClip::bind_motion(&state, &id(5))?
                    .sample(0.5)?
                    .locals[0]
            } else {
                state.bone(&id(3)).unwrap().setup
            };
            let value = match channel {
                BoneChannel::X => {
                    assert!((local.y - 7.).abs() < 0.001);
                    local.x as f32
                }
                BoneChannel::Rotation => local.rotation,
                BoneChannel::ScaleX => local.scale_x,
                BoneChannel::ScaleY => local.scale_y,
                _ => unreachable!(),
            };
            assert!(
                (value - expected).abs() < 0.001,
                "{workspace:?} {channel:?}: {value}"
            );
        }
        editor.execute(EditorCommand::Undo)?;
        let overlay = present(&mut editor, binding, &mut eval)?;
        assert_eq!(
            overlay.bones.iter().find(|b| b.selected).unwrap().scale_y,
            1.
        );
    }
    Ok(())
}

#[test]
fn pivot_shear_uses_geometry_while_the_ring_follows_the_display_offset() -> anyhow::Result<()> {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let tmp = tempfile::tempdir()?;
    let old = tmp.path().join("pivot.zipzi");
    std::fs::copy(
        fixtures.join("function/legacy/rotated-warp-v53.zipzi"),
        &old,
    )?;
    let import = || Document::import_model3(&fixtures.join("external_v50/model.model3.json"));
    let mut tilted = import()?.0;
    let pivot = ObjectRef::new(
        ObjectKind::Bone,
        tilted.skeletal_document().bone_order()[0].clone(),
    );
    tilted.set_object_property(&pivot, property::bone::SHEAR_X.path, 24.41_f32.into())?;
    tilted.set_object_property(&pivot, property::bone::SHEAR_Y.path, (-2.16_f32).into())?;
    for (doc, offset) in [
        (import()?.0, 90_f64),
        (tilted, 90.),
        (Document::open(&old)?, 0.),
    ] {
        let model = doc.skeletal_document();
        let id = model.bone_order()[0].clone();
        let mut frame = zipzi_core::DrawableFrame::default();
        zipzi_core::evaluation::evaluate_frame(&model, &Default::default(), &mut frame)
            .into_result()?;
        let bone = frame.bones.iter().find(|b| b.id == id).unwrap();
        // Apply only the display offset, then invert Y for the viewport.
        let (sin, cos) = offset.to_radians().sin_cos();
        let displayed = |[x, y]: [f64; 2]| {
            let len = x.hypot(y);
            [
                ((x * cos - y * sin) / len) as f32,
                (-(x * sin + y * cos) / len) as f32,
            ]
        };
        let expected = displayed(bone.x_axis);
        let mut editor = crate::support::editor_from_document(doc);
        editor.set_workspace(LayoutTemplate::Modeling)?;
        editor.enter_setup(editor.active_id().unwrap())?;
        editor.set_canvas_metrics(ViewportMetrics {
            width: 600.,
            height: 480.,
            scale_factor: 1.,
        });
        let binding = editor.primary_viewport_binding().unwrap();
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Bone,
            id,
        )))?;
        let mut eval = AnimationEvaluator::default();
        let overlay = present(&mut editor, binding, &mut eval)?;
        let ring = overlay.bone_ring.unwrap();
        let (a, b) = overlay.bone_scale_edges.unwrap()[0];
        let dx = (a.x + b.x) * 0.5 - ring.origin.x;
        let dy = (a.y + b.y) * 0.5 - ring.origin.y;
        let angle = overlay.bones[0].icon_angle;
        let grips = overlay.bone_shear_handles.unwrap();
        let radius = (grips.x.x - ring.origin.x).hypot(grips.x.y - ring.origin.y);
        for direction in [
            ring.direction,
            [angle.cos(), angle.sin()],
            [dx / dx.hypot(dy), dy / dx.hypot(dy)],
        ] {
            assert!(
                (direction[0] - expected[0]).hypot(direction[1] - expected[1]) < 0.001,
                "{direction:?} vs {expected:?}"
            );
        }
        // Both edges must stay parallel to the corresponding mesh directions.
        for (grip, [x, y]) in [(grips.x, bone.x_axis), (grips.y, bone.y_axis)] {
            let dx = grip.x - ring.origin.x;
            let dy = grip.y - ring.origin.y;
            assert!((dx.hypot(dy) - radius).abs() < 0.001);
            assert!((f64::from(dx) * y + f64::from(dy) * x).abs() < 0.001 * x.hypot(y));
        }
        // An upward scale frame leaves the lower end of Y free for shear.
        let [x, y] = bone.y_axis;
        let length = x.hypot(y);
        let sign = if offset == 90. { -1. } else { 1. };
        let x = (sign * x / length) as f32;
        let y = (-sign * y / length) as f32;
        let point = |degrees: f32| {
            let (s, c) = degrees.to_radians().sin_cos();
            ViewportPoint {
                x: ring.origin.x + radius * (c * x + s * y),
                y: ring.origin.y + radius * (c * y - s * x),
            }
        };
        let target = point(0.);
        assert!(
            (grips.y.x - target.x).hypot(grips.y.y - target.y) < 0.001,
            "{offset}°: {grips:?} vs {target:?}"
        );
        let token = editor
            .begin_canvas_gesture(binding, target, false, false, false)?
            .capture
            .unwrap();
        let to = point(15.);
        editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point: to,
                left_down: true,
            },
        )?;
        let preview = present(&mut editor, binding, &mut eval)?;
        assert_eq!(
            preview.feedback.active_gesture,
            Some(CanvasGestureKind::BoneShearY)
        );
        let moved = preview.bone_shear_handles.unwrap();
        assert!(
            (moved.y.x - to.x).hypot(moved.y.y - to.y) < 0.001,
            "{offset}°: {moved:?} vs {to:?}"
        );
        editor.update_canvas_gesture(token, CanvasInput::Cancel)?;
        assert_eq!(
            present(&mut editor, binding, &mut eval)?.bone_shear_handles,
            Some(grips)
        );
    }
    Ok(())
}
