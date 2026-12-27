//! Imported pivots and native segments use one selection and one gesture path.
use super::common::*;
use crate::support::{pointer_input, present_canvas as shown};
use zipzi_editor_core::*;

fn near(p: ViewportPoint, q: ViewportPoint) {
    assert!(
        (p.x - q.x).hypot(p.y - q.y) < 0.01,
        "expected {q:?}, got {p:?}"
    );
}
fn radial(p: ViewportPoint, angle: f32) -> ViewportPoint {
    let (s, c) = angle.to_radians().sin_cos();
    ViewportPoint {
        x: p.x + 23. * c,
        y: p.y - 23. * s,
    }
}
#[test]
fn zero_length_joint_drag_inverts_the_displayed_warp_and_only_writes_the_selected_sample()
-> anyhow::Result<()> {
    for reversed in [false, true] {
        let (mut editor, _dir, bone, parameter) = bound_deformer_editor(true, reversed)?;
        let frame = shown(&mut editor)?;
        let b = editor.overlay().bones[0].clone();
        assert!(b.selected);
        assert_eq!(b.origin, b.tip);
        let initial = editor.document().unwrap().skeletal_document();
        let pose = initial.bone(&bone.id).unwrap().setup;
        assert_eq!(pose.x, 0.5123456789);
        assert_eq!(pose.y, 0.4123456789);
        assert!(
            editor
                .pick_candidates(b.origin, Some(frame.version))
                .iter()
                .any(|v| v.object == bone)
        );
        for cancel in [true, false] {
            let gesture = editor
                .begin_canvas_gesture(frame.version.binding, b.origin, false, false, false)?
                .capture
                .expect("joint");
            for delta in [4., 12.] {
                let point = ViewportPoint {
                    x: b.origin.x + delta,
                    y: b.origin.y - 8.,
                };
                editor.update_canvas_gesture(
                    gesture,
                    CanvasInput::Move {
                        point,
                        left_down: true,
                    },
                )?;
                shown(&mut editor)?;
                near(editor.overlay().bones[0].origin, point);
                assert!(editor.document().unwrap().has_pending_edit());
            }
            let point = ViewportPoint {
                x: b.origin.x + 12.,
                y: b.origin.y - 8.,
            };
            editor.update_canvas_gesture(
                gesture,
                if cancel {
                    CanvasInput::Cancel
                } else {
                    CanvasInput::Up { point }
                },
            )?;
            shown(&mut editor)?;
            assert_eq!(
                editor.document().unwrap().history_lengths(),
                (usize::from(!cancel), 0)
            );
            near(
                editor.overlay().bones[0].origin,
                if cancel { b.origin } else { point },
            );
        }
        let updated = editor.document().unwrap().skeletal_document();
        assert_eq!(initial.bone(&bone.id), updated.bone(&bone.id));
        let binding = updated.bindings_for_scene(&bone.id).next().unwrap();
        let samples = binding.track.properties().unwrap();
        assert_eq!(samples.bone_local(1, pose)?, pose);
        let moved = samples.bone_local(0, pose)?;
        assert_ne!([pose.x, pose.y], [moved.x, moved.y]);
        assert_eq!(moved.rotation, pose.rotation);
        editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: parameter.clone(),
            value: 1.,
        })?;
        shown(&mut editor)?;
        near(editor.overlay().bones[0].origin, b.origin);
        editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: parameter,
            value: 0.,
        })?;
        editor.execute(EditorCommand::Undo)?;
        shown(&mut editor)?;
        near(editor.overlay().bones[0].origin, b.origin);
        editor.execute(EditorCommand::Redo)?;
        shown(&mut editor)?;
        near(
            editor.overlay().bones[0].origin,
            ViewportPoint {
                x: b.origin.x + 12.,
                y: b.origin.y - 8.,
            },
        );
    }
    Ok(())
}
#[test]
fn direction_bone_ring_uses_the_current_pivot_and_cancels_without_writing_length()
-> anyhow::Result<()> {
    for bound in [false, true] {
        let (mut editor, _dir, bone) = if bound {
            let (e, d, b, _) = bound_deformer_editor(true, false)?;
            (e, d, b)
        } else {
            deformer_editor(true)?
        };
        let b = editor.overlay().bones[0].clone();
        let start = radial(b.origin, 50.);
        let end = radial(b.origin, 83.);
        let angle = |e: &Editor| {
            e.document().unwrap().property_values(&bone).unwrap()[&property::bone::ROTATION.key]
                .number()
                .unwrap()
        };
        pointer_input(
            &mut editor,
            CanvasInput::Down {
                primary: false,
                point: start,
                shift: false,
                alt: false,
            },
        )?;
        pointer_input(
            &mut editor,
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
        )?;
        shown(&mut editor)?;
        let preview = editor.canvas_pose_properties(&bone).unwrap()?[&property::bone::ROTATION.key]
            .number()
            .unwrap();
        assert!(
            (preview - 33.).abs() < 0.001,
            "bound={bound} preview={preview}"
        );
        editor.cancel_gesture();
        shown(&mut editor)?;
        assert_eq!(angle(&editor), 0.);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
        let gesture = editor
            .begin_canvas_gesture(
                editor.primary_viewport_binding().unwrap(),
                start,
                false,
                false,
                false,
            )?
            .capture
            .unwrap();
        editor.update_canvas_gesture_with_modifiers(
            gesture,
            CanvasInput::Up { point: end },
            true,
            false,
        )?;
        shown(&mut editor)?;
        near(editor.overlay().bones[0].origin, b.origin);
        assert!((angle(&editor) - 30.).abs() < 0.001);
        assert_eq!(
            editor
                .document()
                .unwrap()
                .skeletal_document()
                .bone(&bone.id)
                .unwrap()
                .length,
            if bound { 0. } else { 64. }
        );
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(angle(&editor), 0.);
    }
    Ok(())
}
#[test]
fn zero_length_is_persistent_and_locked_joints_are_excluded_from_picks() -> anyhow::Result<()> {
    let (mut doc, dir, _, id, _) = rich_document()?;
    let object = ObjectRef::new(ObjectKind::Bone, id);
    let before = doc.skeletal_document();
    doc.set_object_property(&object, property::bone::LENGTH.path, serde_json::json!(0.))?;
    let saved = doc.save(&dir.path().join("zero"))?;
    let mut reopened = Document::open(&saved.path)?;
    let model = reopened.skeletal_document();
    let bone = model.bone(&object.id).unwrap();
    assert_eq!(bone.length, 0.);
    assert_eq!(bone.setup, before.bone(&object.id).unwrap().setup);
    reopened.set_objects_locked(std::slice::from_ref(&object), true)?;
    let mut editor = crate::support::editor_from_document(reopened);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let frame = shown(&mut editor)?;
    let point = frame.transform.to_viewport(ModelPoint { x: 128., y: 128. });
    assert!(
        !editor
            .pick_candidates(point, Some(frame.version))
            .iter()
            .any(|v| v.object == object)
    );
    editor.execute(EditorCommand::Undo)?;
    let frame = shown(&mut editor)?;
    assert!(
        editor
            .pick_candidates(point, Some(frame.version))
            .iter()
            .any(|v| v.object == object)
    );
    Ok(())
}
