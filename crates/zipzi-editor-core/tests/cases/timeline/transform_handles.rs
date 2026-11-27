use super::common::id;
use zipzi_core::document::{MotionContainer, MotionEdit};
use zipzi_core::skeleton::{Bone, BoneChannel, BoneDisplay, BoneLocal};
use zipzi_core::{Canvas, Part, Vec2};
use zipzi_editor_core::*;

fn rig() -> anyhow::Result<(Editor, tempfile::TempDir)> {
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

fn present(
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
    let (v, t) = editor
        .animation_viewport_request(b, content.identity)
        .unwrap();
    assert!(editor.present_animation_canvas(
        v,
        content.snapshot,
        Some((content.geometry.unwrap(), t))
    ));
    Ok(editor.animation_pose_overlay(v))
}

fn setup(
    editor: &mut Editor,
    workspace: WorkspaceKind,
    eval: &mut AnimationEvaluator,
) -> anyhow::Result<ViewportBinding> {
    editor.set_workspace(workspace)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        height: 360.,
        scale_factor: 1.,
    });
    let b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    if workspace == WorkspaceKind::Animation {
        editor.select_motion(
            b.document,
            MotionSelection {
                clip_id: id(5),
                entry: None,
            },
        )?;
        editor.set_animation_pose_enabled(b.document, true)?;
        let o = present(editor, b, eval)?.bones[0].origin;
        let point = ViewportPoint {
            x: o.x + 48.,
            y: o.y,
        };
        let token = editor
            .begin_canvas_gesture(b, point, false, false, false)?
            .capture
            .unwrap();
        editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
    } else {
        editor.execute(EditorCommand::SelectObject(ObjectRef::new(
            ObjectKind::Bone,
            id(3),
        )))?;
    }
    Ok(b)
}

#[test]
fn occluded_root_translates_from_inside_ring_in_both_workspaces() -> anyhow::Result<()> {
    for workspace in [WorkspaceKind::Modeling, WorkspaceKind::Animation] {
        let (mut editor, _assets) = rig()?;
        let mut eval = AnimationEvaluator::default();
        let b = setup(&mut editor, workspace, &mut eval)?;
        let overlay = present(&mut editor, b, &mut eval)?;
        let (root, radius) = overlay.bone_ring.unwrap();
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
            after.bone_ring.unwrap().0,
            ViewportPoint {
                x: root.x + 13.,
                y: root.y - 7.
            }
        );
        assert_eq!(
            after.bones.iter().find(|b| b.foreground).unwrap().origin,
            press
        );
        if workspace == WorkspaceKind::Animation {
            for (channel, expected) in [(BoneChannel::X, 13.), (BoneChannel::Y, 7.)] {
                let projection = editor.timeline_projection().unwrap();
                let channel = projection
                    .channel(&TimelineChannelId::Bone {
                        bone_id: id(3),
                        channel,
                    })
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
