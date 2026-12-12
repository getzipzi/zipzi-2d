use super::common::id;
use super::transform_handles::{present, rig, setup};
use zipzi_editor_core::*;

fn bone(n: u32) -> ObjectRef {
    ObjectRef::new(ObjectKind::Bone, id(n))
}

#[test]
fn animation_select_all_box_and_lasso_use_displayed_bones_without_posing() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let b = setup(&mut editor, WorkspaceKind::Animation, &mut eval)?;
    let origin = present(&mut editor, b, &mut eval)?
        .bone_ring
        .unwrap()
        .origin;
    let p = |x, y| ViewportPoint {
        x: origin.x + x,
        y: origin.y + y,
    };
    let modeling = editor.document().unwrap().context().selections.clone();
    let history = editor.document().unwrap().history_lengths();
    editor.dispatch(editor.command(CommandId::Deselect))?;
    assert_eq!(editor.canvas_object_target(), CanvasObjectTarget::Bone);
    for _ in 0..2 {
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert_eq!(editor.workspace_selection(), [bone(3), bone(4)]);
    }
    let token = editor
        .begin_canvas_gesture(b, p(-55., -55.), false, false, false)?
        .capture
        .unwrap();
    assert_eq!(token.kind, ViewportInteractionKind::AnimationSelection);
    editor.update_canvas_gesture(token, CanvasInput::Up { point: p(4., 30.) })?;
    assert_eq!(editor.workspace_selection(), [bone(3)]);
    editor.dispatch(editor.command(CommandId::LassoTool))?;
    assert!(present(&mut editor, b, &mut eval)?.bone_ring.is_none());
    // Starting on a bone in Lasso never grabs its pose handle.
    let token = editor
        .begin_canvas_gesture(b, origin, false, false, false)?
        .capture
        .unwrap();
    assert_eq!(token.kind, ViewportInteractionKind::AnimationSelection);
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: p(50., 60.),
            left_down: true,
        },
    )?;
    assert!(editor.cancel_viewport_interaction(token));
    assert_eq!(editor.workspace_selection(), [bone(3)]);
    for (shift, alt, expected) in [
        (true, false, vec![bone(3), bone(4)]),
        (false, true, vec![bone(3)]),
    ] {
        let t = editor
            .begin_canvas_gesture(b, p(4., -20.), shift, alt, false)?
            .capture
            .unwrap();
        for point in [p(35., -20.), p(35., 20.)] {
            editor.update_canvas_gesture(
                t,
                CanvasInput::Move {
                    point,
                    left_down: true,
                },
            )?;
        }
        assert!(editor.timeline_edit().is_none());
        editor.update_canvas_gesture(t, CanvasInput::Up { point: p(4., 20.) })?;
        assert_eq!(editor.workspace_selection(), expected);
    }
    editor.dispatch(editor.command(CommandId::SelectTool))?;
    // The foreground icon overlaps the current bone's translation handle.
    let icon = p(8., 0.);
    for (shift, alt, expected) in [
        (true, false, vec![bone(3), bone(4)]),
        (true, false, vec![bone(3)]),
        (false, true, vec![bone(3)]),
    ] {
        let t = editor
            .begin_canvas_gesture(b, icon, shift, alt, false)?
            .capture
            .unwrap();
        assert_eq!(t.kind, ViewportInteractionKind::AnimationSelection);
        editor.update_canvas_gesture(t, CanvasInput::Up { point: icon })?;
        assert_eq!(editor.workspace_selection(), expected);
    }
    assert_eq!(editor.document().unwrap().context().selections, modeling);
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    assert!(editor.timeline_projection().unwrap().tracks.is_empty());
    Ok(())
}

#[test]
fn animation_selection_drops_stale_release_and_lost_capture() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let b = setup(&mut editor, WorkspaceKind::Animation, &mut eval)?;
    let point = ViewportPoint { x: 5., y: 5. };
    let begin = |e: &mut Editor| -> anyhow::Result<_> {
        Ok(e.begin_canvas_gesture(b, point, false, false, false)?
            .capture
            .unwrap())
    };
    let first = begin(&mut editor)?;
    editor.update_canvas_gesture(
        first,
        CanvasInput::Move {
            point,
            left_down: false,
        },
    )?;
    assert!(editor.current_viewport_interaction().is_none());
    assert_eq!(editor.workspace_selection(), [bone(3)]);
    let second = begin(&mut editor)?;
    editor.select_workspace_objects(b.document, vec![bone(4)])?;
    editor.update_canvas_gesture(second, CanvasInput::Up { point })?;
    assert_eq!(editor.workspace_selection(), [bone(4)]);
    let third = begin(&mut editor)?;
    editor.seek_timeline(b.document, 0.1)?;
    present(&mut editor, b, &mut eval)?;
    editor.update_canvas_gesture(third, CanvasInput::Up { point })?;
    assert_eq!(editor.workspace_selection(), [bone(4)]);
    assert!(editor.current_viewport_interaction().is_none());
    Ok(())
}

#[test]
fn animation_pose_preserves_peers_and_writes_only_the_pressed_bone() -> anyhow::Result<()> {
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let b = setup(&mut editor, WorkspaceKind::Animation, &mut eval)?;
    let root = present(&mut editor, b, &mut eval)?
        .bone_ring
        .unwrap()
        .origin;
    editor.select_workspace_objects(b.document, vec![bone(3), bone(4)])?;
    let press = ViewportPoint {
        x: root.x + 48.,
        y: root.y,
    };
    let release = ViewportPoint {
        x: root.x + 35.,
        y: root.y - 32.,
    };
    for cancel in [true, false] {
        let t = editor
            .begin_canvas_gesture(b, press, false, false, false)?
            .capture
            .unwrap();
        assert_eq!(t.kind, ViewportInteractionKind::Pose);
        assert_eq!(editor.workspace_selection(), [bone(4), bone(3)]);
        if cancel {
            editor.update_canvas_gesture(
                t,
                CanvasInput::Move {
                    point: release,
                    left_down: true,
                },
            )?;
            assert!(editor.timeline_edit().is_some());
            editor.update_canvas_gesture(t, CanvasInput::Cancel)?;
            assert_eq!(editor.workspace_selection(), [bone(3), bone(4)]);
            assert!(editor.timeline_edit().is_none());
            assert!(editor.timeline_projection().unwrap().tracks.is_empty());
            assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
            present(&mut editor, b, &mut eval)?;
        } else {
            editor.update_canvas_gesture(t, CanvasInput::Up { point: release })?;
        }
    }
    assert_eq!(editor.workspace_selection(), [bone(4), bone(3)]);
    let projection = editor.timeline_projection().unwrap();
    assert!(!projection.tracks.is_empty());
    for track in projection.tracks.values() {
        assert_eq!(track.channel.object(), Some(bone(3)));
    }
    Ok(())
}

#[test]
fn animation_playback_and_scrubbing_select_on_press_without_starting_a_drag() -> anyhow::Result<()>
{
    let (mut editor, _assets) = rig()?;
    let mut eval = AnimationEvaluator::default();
    let b = setup(&mut editor, WorkspaceKind::Animation, &mut eval)?;
    let panel = TimelineId::new();
    editor.set_timeline_visible(panel, true);
    let timeline = editor.timeline_binding(panel).unwrap();
    for playing in [true, false] {
        editor.select_workspace_objects(b.document, vec![])?;
        if playing {
            editor.toggle_animation()?;
            assert!(editor.animation().unwrap().playing);
        } else {
            editor.begin_timeline_scrub(timeline, 0.1)?;
        }
        let frame = present(&mut editor, b, &mut eval)?;
        let point = frame
            .bones
            .iter()
            .find(|bone| bone.foreground)
            .unwrap()
            .origin;
        let update = editor.begin_canvas_gesture(b, point, false, false, false)?;
        assert!(update.capture.is_none());
        assert_eq!(editor.workspace_selection(), [bone(4)]);
        assert_eq!(editor.animation().unwrap().playing, playing);
        assert!(editor.timeline_edit().is_none());
        editor.pause_animation();
    }
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

fn two_mesh_motion() -> anyhow::Result<(
    Editor,
    tempfile::TempDir,
    ViewportBinding,
    AnimationEvaluator,
    String,
)> {
    let (doc, assets) = crate::support::sample_document_with_two_layers()?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_workspace(WorkspaceKind::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 800.,
        height: 640.,
        scale_factor: 1.,
    });
    let b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    let clip = editor.create_timeline_motion(b.document)?;
    editor.pause_animation();
    editor.set_animation_preview_mode(b.document, AnimationPreviewMode::Editing)?;
    editor.seek_timeline(b.document, 0.5)?;
    let mut eval = AnimationEvaluator::default();
    present(&mut editor, b, &mut eval)?;
    editor.select_workspace_objects(b.document, Vec::new())?;
    editor.dispatch(editor.command(CommandId::SelectAll))?;
    assert_eq!(editor.workspace_selection().len(), 2);
    assert!(editor.canvas_components().is_empty());
    Ok((editor, assets, b, eval, clip))
}

#[test]
fn animation_areas_use_selected_meshes_and_blank_clears_one_level() -> anyhow::Result<()> {
    for tool in [CommandId::SelectTool, CommandId::LassoTool] {
        let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
        editor.dispatch(editor.command(tool))?;
        let objects = editor.workspace_selection().to_vec();
        let history = editor.document().unwrap().history_lengths();
        let overlay = present(&mut editor, b, &mut eval)?;
        assert_eq!(overlay.vertices.len(), 8);
        assert!(overlay.vertices.iter().all(|v| !v.selected));
        for (i, shift, alt, count) in [
            (0, false, false, 2),
            (1, true, false, 4),
            (0, false, true, 2),
        ] {
            // Both meshes have a point at this corner with the same vertex id.
            let origin = overlay.vertices[i].position;
            let p = |x, y| ViewportPoint {
                x: origin.x + x,
                y: origin.y + y,
            };
            let token = editor
                .begin_canvas_gesture(b, p(-17., -17.), shift, alt, false)?
                .capture
                .unwrap();
            let point = if tool == CommandId::LassoTool {
                for point in [p(17., -17.), p(17., 17.)] {
                    editor.update_canvas_gesture(
                        token,
                        CanvasInput::Move {
                            point,
                            left_down: true,
                        },
                    )?;
                }
                p(-17., 17.)
            } else {
                p(17., 17.)
            };
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            assert_eq!(editor.canvas_components().len(), count);
            assert_eq!(editor.workspace_selection(), objects);
            assert_eq!(
                present(&mut editor, b, &mut eval)?
                    .vertices
                    .iter()
                    .filter(|p| p.selected)
                    .count(),
                count
            );
        }
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert_eq!(editor.canvas_components().len(), 8);
        for remaining in [2, 0] {
            let point = ViewportPoint { x: 5., y: 5. };
            let token = editor
                .begin_canvas_gesture(b, point, false, false, false)?
                .capture
                .unwrap();
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            assert!(editor.canvas_components().is_empty());
            assert_eq!(editor.workspace_selection().len(), remaining);
        }
        assert!(editor.timeline_edit().is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
    }
    Ok(())
}

#[test]
fn animation_multi_mesh_drag_previews_and_commits_as_one_edit() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, clip) = two_mesh_motion()?;
    let modeling = editor.document().unwrap().context().selections.clone();
    let history = editor.document().unwrap().history_lengths();
    let objects = editor.workspace_selection().to_vec();
    editor.dispatch(editor.command(CommandId::SelectAll))?;
    let initial = present(&mut editor, b, &mut eval)?;
    assert_eq!(editor.canvas_components().len(), 8);
    let start = initial.vertices[0].position;
    let t = editor
        .begin_canvas_gesture(b, start, false, false, false)?
        .capture
        .unwrap();
    assert_eq!(t.kind, ViewportInteractionKind::Pose);
    assert!(editor.timeline_edit().is_none());
    let mut end = start;
    for dx in [12., 21.] {
        end = ViewportPoint {
            x: start.x + dx,
            y: start.y - 8.,
        };
        editor.update_canvas_gesture(
            t,
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
        )?;
        let preview = present(&mut editor, b, &mut eval)?;
        assert_eq!(preview.vertices.len(), 8);
        for (old, new) in initial.vertices.iter().zip(&preview.vertices) {
            assert!(new.selected);
            assert!((new.position.x - old.position.x - dx).abs() < 0.01);
            assert!((new.position.y - old.position.y + 8.).abs() < 0.01);
        }
        assert_eq!(editor.document().unwrap().history_lengths(), history);
    }
    editor.update_canvas_gesture(t, CanvasInput::Up { point: end })?;
    assert!(editor.timeline_edit().is_none());
    assert_eq!(
        editor.document().unwrap().history_lengths().0,
        history.0 + 1
    );
    let model = editor.document().unwrap().skeletal_document();
    let channels = &model
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    for object in &objects {
        let keys = &channels.deforms[&object.id].keys;
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].vertex_offsets.as_ref().unwrap().len(), 4);
    }
    editor.execute(EditorCommand::Undo)?;
    let after = present(&mut editor, b, &mut eval)?;
    assert_eq!(after.vertices.len(), 8);
    for (old, new) in initial.vertices.iter().zip(&after.vertices) {
        assert_eq!(old.position, new.position);
    }
    assert_eq!(editor.document().unwrap().context().selections, modeling);
    Ok(())
}

#[test]
fn both_canvases_pick_another_object_even_with_vertices_selected() -> anyhow::Result<()> {
    for workspace in [WorkspaceKind::Modeling, WorkspaceKind::Animation] {
        let (mut doc, _assets) = crate::support::sample_document()?;
        let mesh = doc.context().selection.clone().unwrap();
        let plan = doc.plan_scene_object_creation(SceneObjectType::Bone, "Arm".into(), &[])?;
        let bone = doc
            .execute_scene_object_creation(&plan)?
            .suggested_selection[0]
            .clone();
        let mut editor = crate::support::editor_from_document(doc);
        editor.set_workspace(workspace)?;
        editor.set_canvas_metrics(ViewportMetrics {
            width: 800.,
            height: 640.,
            scale_factor: 1.,
        });
        let b = editor.primary_viewport_binding().unwrap();
        let mut eval = AnimationEvaluator::default();
        let history = editor.document().unwrap().history_lengths();
        for shift in [false, true] {
            editor.select_workspace_objects(b.document, vec![mesh.clone()])?;
            let overlay = present(&mut editor, b, &mut eval)?;
            let arm = &overlay.bones[0];
            let point = ViewportPoint {
                x: (arm.origin.x + arm.tip.x) / 2.,
                y: (arm.origin.y + arm.tip.y) / 2.,
            };
            editor.dispatch(editor.command(CommandId::SelectAll))?;
            assert_eq!(editor.canvas_components().len(), 4);
            if let Some(token) = editor
                .begin_canvas_gesture(b, point, shift, false, false)?
                .capture
            {
                editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            }
            assert!(editor.canvas_components().is_empty());
            assert_eq!(editor.workspace_selection().last(), Some(&bone));
            assert_eq!(editor.workspace_selection().contains(&mesh), shift);
        }
        assert_eq!(editor.document().unwrap().history_lengths(), history);
    }
    Ok(())
}

#[test]
fn animation_vertex_click_modifiers_and_escape_never_write_a_key() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    let mesh = editor.workspace_selection()[0].clone();
    editor.select_workspace_objects(b.document, vec![mesh.clone()])?;
    let history = editor.document().unwrap().history_lengths();
    for tool in [CommandId::SelectTool, CommandId::LassoTool] {
        editor.dispatch(editor.command(tool))?;
        let overlay = present(&mut editor, b, &mut eval)?;
        for (index, shift, alt, count) in [
            (0, false, false, 1),
            (1, true, false, 2),
            (0, true, false, 1),
            (1, false, true, 0),
        ] {
            let point = overlay.vertices[index].position;
            if let Some(owner) = editor
                .begin_canvas_gesture(b, point, shift, alt, false)?
                .capture
            {
                editor.update_canvas_gesture(owner, CanvasInput::Up { point })?;
            }
            assert_eq!(editor.canvas_components().len(), count);
            assert!(editor.timeline_edit().is_none());
        }
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert_eq!(editor.canvas_components().len(), 4);
        editor.dispatch(editor.command(CommandId::Deselect))?;
        assert!(editor.canvas_components().is_empty());
        assert_eq!(editor.workspace_selection(), std::slice::from_ref(&mesh));
    }
    assert!(editor.timeline_projection().unwrap().tracks.is_empty());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    Ok(())
}
