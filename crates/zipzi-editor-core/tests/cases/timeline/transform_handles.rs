use super::common::id;
use zipzi_core::document::{MotionContainer, MotionEdit};
use zipzi_core::skeleton::{Bone, BoneChannel, BoneDisplay, BoneLocal};
use zipzi_core::{Canvas, Part, Vec2};
use zipzi_editor_core::*;

fn rig() -> anyhow::Result<(Editor, tempfile::TempDir)> {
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
                inherit: Default::default(),
                length,
                setup: BoneLocal {
                    x,
                    scale_x: if n == 3 { sx } else { 1. },
                    scale_y: if n == 3 { sy } else { 1. },
                    ..Default::default()
                },
            };
            edit.create_bone(id(2).into(), bone.clone())?;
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

fn present(editor: &mut Editor, binding: ViewportBinding) -> anyhow::Result<OverlaySnapshot> {
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    Ok(editor.overlay_for_viewport(binding))
}
fn setup(editor: &mut Editor) -> anyhow::Result<ViewportBinding> {
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        height: 360.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(binding, 1., None)?;
    editor.execute(EditorCommand::SelectObject(ObjectRef::new(
        ObjectKind::Bone,
        id(3),
    )))?;
    Ok(binding)
}

#[test]
fn occluded_root_translates_from_inside_ring() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;

    let b = setup(&mut editor)?;
    let overlay = present(&mut editor, b)?;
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
    let after = present(&mut editor, b)?;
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

    Ok(())
}

#[test]
fn custom_icon_scale_edges_write_independent_axes() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;

    let binding = setup(&mut editor)?;
    let mut overlay = present(&mut editor, binding)?;
    let root = overlay.bone_ring.unwrap().origin;
    for (edge, dx, dy, expected) in [(0, 40., 0., 1.5), (1, 0., -14., 2.), (2, 0., -7., 1.5)] {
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
        overlay = present(&mut editor, binding)?;
        let bone = overlay.bones.iter().find(|bone| bone.selected).unwrap();
        assert_eq!(bone.origin, root);
        assert_eq!(bone.tip.x - root.x, 120.);
        assert_eq!(bone.scale_y, if edge == 0 { 1. } else { expected });
        assert_eq!(bone.icon_size, 2.);
        assert_eq!(bone.icon_angle, 0.);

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

    Ok(())
}

#[test]
fn selected_ring_rotates_from_each_quadrant() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;

    let binding = setup(&mut editor)?;
    for (dx, dy) in [(22., 0.), (0., 22.), (-22., 0.), (0., -22.)] {
        let before = present(&mut editor, binding)?;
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
        let after = present(&mut editor, binding)?;
        let bone = after.bones.iter().find(|b| b.selected).unwrap();
        assert_eq!(bone.origin, root);
        let [dx, dy] = after.bone_ring.unwrap().direction;
        let length = (bone.tip.x - root.x).hypot(bone.tip.y - root.y);
        assert!((dx * length - (bone.tip.x - root.x)).abs() < 0.001);
        assert!((dy * length - (bone.tip.y - root.y)).abs() < 0.001);
        assert!((bone.tip.x - root.x - (old_tip.y - root.y)).abs() < 0.001);
        assert!((bone.tip.y - root.y + (old_tip.x - root.x)).abs() < 0.001);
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

        let binding = setup(&mut editor)?;
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Part,
            id(2),
        )))?;
        let overlay = present(&mut editor, binding)?;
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
fn ring_rotates_a_custom_icon_with_collapsed_x() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig_at_scale(0., 1.)?;

    let b = setup(&mut editor)?;
    let ring = present(&mut editor, b)?.bone_ring.unwrap();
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
    let overlay = present(&mut editor, b)?;
    let bone = overlay.bones.iter().find(|b| b.selected).unwrap();
    assert_eq!(bone.origin, bone.tip);
    let [dx, dy] = overlay.bone_ring.unwrap().direction;
    assert!(dx.abs() < 0.001 && (dy + 1.).abs() < 0.001);
    assert!((bone.icon_angle + std::f32::consts::FRAC_PI_2).abs() < 0.001);

    Ok(())
}

#[test]
fn captured_ring_cursor_tracks_pointer_and_keeps_its_tangent_at_pivot() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;

    let binding = setup(&mut editor)?;
    let ring = present(&mut editor, binding)?.bone_ring.unwrap();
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
        let overlay = present(&mut editor, binding)?;
        assert_eq!(overlay.bone_handle_hint, Some(CanvasGestureKind::Rotate));
        assert!((overlay.active_handle_radians - expected).cos() > 0.9999);
    }
    editor.update_canvas_gesture(token, CanvasInput::Cancel)?;

    Ok(())
}

#[test]
fn modeling_cursor_follows_tilted_shaft_length_and_scale_handles() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;

    let binding = setup(&mut editor)?;
    let ring = present(&mut editor, binding)?.bone_ring.unwrap();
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
    let overlay = present(&mut editor, binding)?;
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
        assert_eq!(hovered.bone_handle_hint, Some(gesture));
        assert!((hovered.active_handle_radians - radians).cos() > 0.9999);
    }
    Ok(())
}

#[test]
fn locked_transform_handles_explain_restrictions_on_hover() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;

    let binding = setup(&mut editor)?;
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let session = editor.document().unwrap().runtime_session_id();
    crate::support::publish_host(&host, client, session, "Lock selected bone", |cmd| {
        let mut state = cmd.read_document()?.editor_state().clone();
        state.objects.entry(id(3)).or_default().locked = true;
        cmd.replace_editor_state(state)
    })?;
    editor.sync_runtime()?;
    let overlay = present(&mut editor, binding)?;
    let ring = overlay.bone_ring.unwrap();
    let midpoint = |(a, b): (ViewportPoint, ViewportPoint)| ViewportPoint {
        x: (a.x + b.x) / 2.,
        y: (a.y + b.y) / 2.,
    };
    let restrictions = &overlay.bone_handle_restrictions;
    for reason in [
        &restrictions.translate,
        &restrictions.rotate,
        &restrictions.scale_x,
        &restrictions.scale_y,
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
    if let Some((tip, editable)) = overlay.bone_length_handle {
        assert!(!editable);
        points.push(tip);
    }
    for point in points {
        editor.hover_canvas(binding, Some(point))?;
        let hovered = editor.overlay_for_viewport(binding);
        assert_eq!(
            hovered.bone_handle_hint,
            Some(CanvasGestureKind::Unavailable)
        );

        assert!(
            editor
                .canvas_hover_hint()
                .as_deref()
                .is_some_and(|msg| msg.contains("locked"))
        );
    }

    editor.hover_canvas(binding, None)?;

    assert_eq!(editor.canvas_hover_hint(), None);

    Ok(())
}

#[test]
fn physics_offsets_follow_authored_handles() -> anyhow::Result<()> {
    use zipzi_contract::authoring::RigEdit;
    use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind, PhysicsConfig, RigConstraint};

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

    let binding = setup(&mut editor)?;

    for channel in [
        BoneChannel::Rotation,
        BoneChannel::X,
        BoneChannel::ScaleX,
        BoneChannel::ScaleY,
    ] {
        let overlay = present(&mut editor, binding)?;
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
            BoneChannel::Rotation => (
                point(root, x * ring.radius, y * ring.radius),
                point(root, y * ring.radius, -x * ring.radius),
                90.,
            ),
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
        let candidate = present(&mut editor, binding)?;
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
        let local = { state.bone(&id(3)).unwrap().setup };
        let value = match channel {
            BoneChannel::X => {
                assert!((local.y - 7.).abs() < 0.001);
                local.x
            }
            BoneChannel::Rotation => local.rotation,
            BoneChannel::ScaleX => local.scale_x,
            BoneChannel::ScaleY => local.scale_y,
            _ => unreachable!(),
        };
        assert!((value - expected).abs() < 0.001, "{channel:?}: {value}");
    }
    editor.execute(EditorCommand::Undo)?;
    let overlay = present(&mut editor, binding)?;
    assert_eq!(
        overlay.bones.iter().find(|b| b.selected).unwrap().scale_y,
        1.
    );

    Ok(())
}
