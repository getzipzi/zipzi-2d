use super::common::*;
use crate::support::{pointer_input, present_canvas as shown};
use zipzi_editor_core::*;

fn mesh_points(editor: &mut Editor) -> anyhow::Result<Vec<ModelPoint>> {
    Ok(shown(editor)?
        .geometry
        .meshes
        .iter()
        .flat_map(|m| m.vertices.iter().map(|(_, p)| *p))
        .collect())
}
fn same(a: &[ModelPoint], b: &[ModelPoint]) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        assert!((a.x - b.x).hypot(a.y - b.y) < 0.001, "{a:?} != {b:?}");
    }
}
fn move_handle(editor: &mut Editor, object: &ObjectRef) -> anyhow::Result<ViewportPoint> {
    let frame = shown(editor)?;
    let c = frame
        .geometry
        .controls
        .iter()
        .find(|c| c.object == *object)
        .unwrap();
    let g = frame.geometry.deformer_gizmo(c, frame.transform).unwrap();
    Ok(g.handles
        .iter()
        .find(|(h, _)| *h == DeformerHandle::Move)
        .unwrap()
        .1)
}

#[test]
fn command_drag_freezes_policy_preserves_children_and_returns_exactly_to_the_press_snapshot()
-> anyhow::Result<()> {
    let (mut editor, _dir, object) = deformer_editor(false)?;
    let initial = control_points(&mut editor, &object)?;
    let children = mesh_points(&mut editor)?;
    for finish in [0, 1, 2] {
        let start = move_handle(&mut editor, &object)?;
        pointer_input(
            &mut editor,
            CanvasInput::Down {
                point: start,
                shift: false,
                alt: false,
                primary: true,
            },
        )?;
        let end = ViewportPoint {
            x: start.x + 14.,
            y: start.y + 9.,
        };
        pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
        )?;
        assert!(editor.overlay().feedback.deformer_keep_children);
        same(&children, &mesh_points(&mut editor)?);
        assert_ne!(initial, control_points(&mut editor, &object)?);
        pointer_input(
            &mut editor,
            match finish {
                0 => CanvasInput::Cancel,
                1 => CanvasInput::Up { point: start },
                _ => CanvasInput::Up { point: end },
            },
        )?;
        if finish < 2 {
            assert_eq!(control_points(&mut editor, &object)?, initial);
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        }
    }
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    same(&children, &mesh_points(&mut editor)?);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(control_points(&mut editor, &object)?, initial);
    editor.execute(EditorCommand::Redo)?;
    same(&children, &mesh_points(&mut editor)?);
    assert!(!editor.overlay().feedback.deformer_keep_children);
    let start = move_handle(&mut editor, &object)?;
    drag(
        &mut editor,
        start,
        ViewportPoint {
            x: start.x + 12.,
            y: start.y,
        },
        false,
    )?;
    assert_ne!(
        children,
        mesh_points(&mut editor)?,
        "the next ordinary drag must move the children"
    );
    Ok(())
}

#[test]
fn command_rotation_and_scaling_preserve_children_without_a_persistent_mode() -> anyhow::Result<()>
{
    for rotate in [true, false] {
        let (mut editor, _dir, object) = deformer_editor(false)?;
        let initial = control_points(&mut editor, &object)?;
        let children = mesh_points(&mut editor)?;
        let frame = shown(&mut editor)?;
        let control = frame
            .geometry
            .controls
            .iter()
            .find(|c| c.object == object)
            .unwrap();
        let gizmo = frame
            .geometry
            .deformer_gizmo(control, frame.transform)
            .unwrap();
        let handle = if rotate {
            DeformerHandle::Rotate
        } else {
            DeformerHandle::Scale(4)
        };
        let start = gizmo.handles.iter().find(|(h, _)| *h == handle).unwrap().1;
        let (x, y) = (start.x - gizmo.center.x, start.y - gizmo.center.y);
        let end = if rotate {
            let (s, c) = 23f32.to_radians().sin_cos();
            ViewportPoint {
                x: gizmo.center.x + x * c - y * s,
                y: gizmo.center.y + x * s + y * c,
            }
        } else {
            ViewportPoint {
                x: gizmo.center.x + x * 0.8,
                y: gizmo.center.y + y * 0.8,
            }
        };
        pointer_input(
            &mut editor,
            CanvasInput::Down {
                point: start,
                shift: false,
                alt: false,
                primary: true,
            },
        )?;
        pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
        )?;
        assert!(editor.overlay().feedback.deformer_keep_children);
        same(&children, &mesh_points(&mut editor)?);
        pointer_input(&mut editor, CanvasInput::Up { point: end })?;
        assert_ne!(initial, control_points(&mut editor, &object)?);
        assert!(!editor.overlay().feedback.deformer_keep_children);
        same(&children, &mesh_points(&mut editor)?);
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(initial, control_points(&mut editor, &object)?);
        editor.execute(EditorCommand::Redo)?;
        same(&children, &mesh_points(&mut editor)?);
    }
    Ok(())
}

#[test]
fn nonlinear_keep_children_pointer_edit_is_refused_without_falling_back_to_an_ordinary_drag()
-> anyhow::Result<()> {
    let (mut editor, _dir, object) = deformer_editor(false)?;
    let initial = control_points(&mut editor, &object)?;
    let frame = shown(&mut editor)?;
    let start = frame.transform.to_viewport(initial[0]);
    pointer_input(
        &mut editor,
        CanvasInput::Down {
            point: start,
            shift: false,
            alt: false,
            primary: true,
        },
    )?;
    let result = pointer_input(
        &mut editor,
        CanvasInput::Up {
            point: ViewportPoint {
                x: start.x + 13.,
                y: start.y,
            },
        },
    );
    assert!(result.is_err());
    assert!(!editor.gesture_active());
    assert!(!editor.document().unwrap().has_pending_edit());
    assert_eq!(initial, control_points(&mut editor, &object)?);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn primary_bone_ring_preserves_warp_and_mesh_and_respects_locked_descendants() -> anyhow::Result<()>
{
    let (mut doc, _dir, warp, bone, _) = rich_document()?;
    let warp = ObjectRef::new(ObjectKind::Deformer, warp);
    doc.set_object_property(&warp, "parent_id", serde_json::json!(bone))?;
    let bone = ObjectRef::new(ObjectKind::Bone, bone);
    let mut editor = crate::support::editor_from_document(doc);
    editor.reset_view();
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 2.,
    });
    editor.execute(EditorCommand::SelectObject(bone.clone()))?;
    editor.execute(EditorCommand::SetTool(ToolId::Select))?;
    let mesh = mesh_points(&mut editor)?;
    let original = control_points(&mut editor, &warp)?;
    let ring = |e: &mut Editor| -> anyhow::Result<_> {
        shown(e)?;
        let p = e.overlay().bones[0].origin;
        Ok((
            ViewportPoint {
                x: p.x + 23.,
                y: p.y,
            },
            ViewportPoint {
                x: p.x,
                y: p.y - 23.,
            },
        ))
    };
    let press = |point| CanvasInput::Down {
        point,
        primary: true,
        alt: false,
        shift: false,
    };
    let history = editor.document().unwrap().history_lengths();
    let (start, end) = ring(&mut editor)?;
    pointer_input(&mut editor, press(start))?;
    pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: end,
            left_down: true,
        },
    )?;
    assert!(editor.canvas_keeps_bone_children());
    same(&mesh, &mesh_points(&mut editor)?);
    same(&original, &control_points(&mut editor, &warp)?);
    pointer_input(&mut editor, CanvasInput::Up { point: end })?;
    assert_eq!(
        editor.document().unwrap().history_lengths().0,
        history.0 + 1
    );
    let angle = editor
        .document()
        .unwrap()
        .skeletal_document()
        .bone(&bone.id)
        .unwrap()
        .setup
        .rotation;
    assert!((angle.abs() - 90.).abs() < 0.001, "{angle}");
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::Redo)?;
    same(&mesh, &mesh_points(&mut editor)?);
    same(&original, &control_points(&mut editor, &warp)?);
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![warp],
        locked: true,
    })?;
    let history = editor.document().unwrap().history_lengths();
    let (start, _) = ring(&mut editor)?;
    let error = pointer_input(&mut editor, press(start)).unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<AuthoringPlanningError>()
            .unwrap()
            .code(),
        "OBJECT_LOCKED"
    );
    assert!(!editor.document().unwrap().has_pending_edit());
    assert!(editor.current_viewport_interaction().is_none());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    same(&mesh, &mesh_points(&mut editor)?);
    Ok(())
}
