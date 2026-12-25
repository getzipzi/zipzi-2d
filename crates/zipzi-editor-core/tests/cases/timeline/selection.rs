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
    let b = setup(&mut editor, LayoutTemplate::Animation, &mut eval)?;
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
    let b = setup(&mut editor, LayoutTemplate::Animation, &mut eval)?;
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
    let b = setup(&mut editor, LayoutTemplate::Animation, &mut eval)?;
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
    let b = setup(&mut editor, LayoutTemplate::Animation, &mut eval)?;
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
    let mut editor = crate::support::function_editor_from_document(doc);
    editor.set_workspace(LayoutTemplate::Animation)?;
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
    let b = editor.primary_viewport_binding().unwrap();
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
fn timeline_vertex_choice_updates_only_the_inspected_mesh_of_a_canvas_selection()
-> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    let mesh = editor.workspace_selection()[0].clone();
    let model = editor.document().unwrap().skeletal_document();
    let vertex = model.mesh(&mesh.id).unwrap().vertex_ids[0];
    editor.execute_timeline(
        b.document,
        TimelineCommand::WriteMeshDeform {
            mesh: mesh.id.clone(),
            vertex,
            influence: None,
            selected_key: None,
            x: Some(5.),
            y: None,
        },
    )?;
    present(&mut editor, b, &mut eval)?;
    editor.dispatch(editor.command(CommandId::SelectAll))?;
    editor.dispatch(editor.command(CommandId::TimelineSelectAll))?;
    let keys = editor.timeline_view().unwrap().keys.clone();
    assert_eq!(keys.len(), 1);
    let key = keys.first().unwrap();
    let peers = editor
        .canvas_components()
        .iter()
        .filter(|p| p.object != mesh)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(peers.len(), 4);
    assert_ne!(
        editor.mesh_deform_target(&mesh.id, Some(key)).unwrap().0,
        vertex
    );
    editor.select_mesh_deform_vertex(b.document, &mesh.id, vertex)?;
    assert_eq!(
        editor.mesh_deform_target(&mesh.id, Some(key)),
        Some((vertex, None))
    );
    assert_eq!(editor.timeline_view().unwrap().keys, keys);
    assert_eq!(editor.workspace_selection().len(), 2);
    let (active, others) = editor.canvas_components().split_last().unwrap();
    assert_eq!(active.object, mesh);
    assert_eq!(active.id, vertex);
    assert_eq!(others, peers);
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
fn result_drag_released_at_origin_restores_preview_without_a_key() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    editor.set_animation_preview_mode(b.document, AnimationPreviewMode::Result)?;
    let history = editor.document().unwrap().history_lengths();
    let b = editor.primary_viewport_binding().unwrap();
    let origin = present(&mut editor, b, &mut eval)?.vertices[0].position;
    assert!(
        editor
            .begin_canvas_gesture(b, origin, false, false, false)?
            .capture
            .is_none()
    );
    assert!(editor.timeline_edit().is_none());
    editor.set_animation_preview_mode(b.document, AnimationPreviewMode::Editing)?;
    let b = editor.primary_viewport_binding().unwrap();
    let origin = present(&mut editor, b, &mut eval)?.vertices[0].position;
    let token = editor
        .begin_canvas_gesture(b, origin, false, false, false)?
        .capture
        .unwrap();
    for dx in [14., 0.] {
        let point = ViewportPoint {
            x: origin.x + dx,
            ..origin
        };
        let update = editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point,
                left_down: true,
            },
        )?;
        assert_eq!(update.capture, Some(token));
        assert_eq!(editor.timeline_edit().is_some(), dx != 0.);
        assert_eq!(
            editor.animation().unwrap().preview_mode,
            AnimationPreviewMode::Editing
        );
    }
    let release = editor.update_canvas_gesture(token, CanvasInput::Up { point: origin })?;
    assert!(release.capture.is_none());
    assert!(!release.model_changed);
    assert_eq!(
        editor.animation().unwrap().preview_mode,
        AnimationPreviewMode::Editing
    );
    assert!(editor.timeline_projection().unwrap().tracks.is_empty());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    Ok(())
}

#[test]
fn dense_multi_mesh_drag_reuses_the_preview_and_preserves_all_offsets() -> anyhow::Result<()> {
    let (mut doc, _assets) = crate::support::rectangle_document(false)?;
    let first = ObjectRef::new(ObjectKind::Mesh, &doc.skeletal_document().mesh_order()[0]);
    let source = doc.mesh_generation_source(&first)?;
    let grid = source.generate(MeshGenerationOptions::Grid(MeshGridOptions {
        columns: 32,
        rows: 32,
    }))?;
    doc.apply_mesh_generation(&grid)?;
    let mut editor = crate::support::editor_from_document(doc);
    let d = editor.active_id().unwrap();
    let plan = editor.plan_object_duplicate(d, std::slice::from_ref(&first), "Copy")?;
    let second = editor.execute_object_paste(d, &plan)?.suggested_selection[0].clone();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 720.,
        height: 650.,
        scale_factor: 1.,
    });
    let b = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(b, 1., None)?;
    editor.create_timeline_motion(d)?;
    editor.pause_animation();
    editor.set_animation_preview_mode(d, AnimationPreviewMode::Editing)?;
    let b = editor.primary_viewport_binding().unwrap();
    editor.seek_timeline(d, 0.5)?;
    editor.select_workspace_objects(d, vec![first, second])?;
    let mut eval = AnimationEvaluator::default();
    let overlay = present(&mut editor, b, &mut eval)?;
    editor.dispatch(editor.command(CommandId::SelectAll))?;
    assert_eq!(editor.canvas_components().len(), 2178);
    let origin = overlay.vertices[0].position;
    let history = editor.document().unwrap().history_lengths();
    let token = editor
        .begin_canvas_gesture(b, origin, false, false, false)?
        .capture
        .unwrap();
    let mut previous = None;
    for dx in [8., 12., 16.] {
        let point = ViewportPoint {
            x: origin.x + dx,
            y: origin.y - 2.,
        };
        let start = std::time::Instant::now();
        let update = editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point,
                left_down: true,
            },
        )?;
        eprintln!("2178 vertices, dx {dx}: {:?}", start.elapsed());
        assert_eq!(update.capture, Some(token));
        let edit = editor.timeline_edit().unwrap();
        if let Some(id) = previous {
            assert_eq!(edit.identity.edit, id);
        }
        previous = Some(edit.identity.edit);
        let channels = &edit.candidate.skeletal.as_ref().unwrap().channels.deforms;
        assert_eq!(channels.len(), 2);
        for track in channels.values() {
            assert_eq!(track.keys.len(), 1);
            let offsets = track.keys[0].vertex_offsets.as_ref().unwrap();
            assert_eq!(offsets.len(), 1089);
            assert!(
                offsets
                    .iter()
                    .all(|v| (v.offset.x - dx).abs() < 0.001 && (v.offset.y - 2.).abs() < 0.001)
            );
        }
    }
    editor.update_canvas_gesture(token, CanvasInput::Cancel)?;
    assert!(editor.timeline_edit().is_none());
    assert!(editor.timeline_projection().unwrap().tracks.is_empty());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    Ok(())
}

#[test]
fn both_canvases_pick_another_object_even_with_vertices_selected() -> anyhow::Result<()> {
    for workspace in [LayoutTemplate::Modeling, LayoutTemplate::Animation] {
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

#[test]
fn viewport_switch_retains_shared_tools_selection_isolation_and_pose() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    let objects = editor.workspace_selection().to_vec();
    let history = editor.document().unwrap().history_lengths();
    let camera = editor.viewport_view(b);
    let time = editor.animation().unwrap().edit_time;
    editor.dispatch(editor.command(CommandId::BoneWeightsTool))?;
    editor.enter_setup_weights(b.document)?;
    let mut preset = editor.bone_brush_settings();
    preset.diameter = 73.;
    editor.execute(EditorCommand::SetBoneBrushSettings(preset))?;
    editor.dispatch(editor.command(CommandId::LassoTool))?;
    editor.switch_viewport_context(b.document, EditingContext::Modeling)?;
    let setup = editor.primary_viewport_binding().unwrap();
    assert_eq!(editor.workspace_selection(), objects);
    assert_eq!(editor.active_tool(), ToolId::Lasso);
    assert_eq!(editor.bone_brush_settings().diameter, 73.);
    preset.diameter = 34.;
    editor.execute(EditorCommand::SetBoneBrushSettings(preset))?;
    editor.select_workspace_objects(b.document, vec![objects[0].clone()])?;
    editor.toggle_viewport_isolation(setup)?;
    editor.set_viewport_isolation_display(setup, IsolationDisplay::Hide)?;
    editor.switch_viewport_context(b.document, EditingContext::Animation)?;
    assert_eq!(editor.bone_brush_settings().diameter, 34.);
    let function = editor.primary_viewport_binding().unwrap();
    assert_eq!(editor.workspace_selection(), &objects[..1]);
    assert_eq!(editor.viewport_view(function), camera);
    assert_eq!(editor.active_tool(), ToolId::Lasso);
    assert_eq!(editor.animation().unwrap().edit_time, time);
    assert!(editor.viewport_isolated(function));
    assert!(!editor.viewport_isolated(setup));
    editor.invalidate_animation_requests();
    let content = eval.evaluate(&editor.animation_request().unwrap(), |_, _| true)?;
    let filtered = editor.project_animation_viewport(function, &content);
    assert!(std::sync::Arc::ptr_eq(
        &filtered.scene.runtime_frame,
        &content.scene.runtime_frame
    ));
    assert!(
        content
            .scene
            .viewport_frame
            .drawables
            .iter()
            .all(|d| d.visible)
    );
    assert_eq!(
        filtered
            .scene
            .viewport_frame
            .drawables
            .iter()
            .filter(|d| d.visible)
            .count(),
        1
    );
    assert!(
        filtered
            .geometry
            .as_ref()
            .unwrap()
            .mesh_vertices(&objects[1].id)
            .is_none()
    );
    let (id, transform) = editor
        .animation_viewport_request(function, content.identity)
        .unwrap();
    assert!(editor.present_animation_canvas(
        id,
        filtered.snapshot,
        Some((filtered.geometry.unwrap(), transform))
    ));
    assert_eq!(editor.animation_object_overlay(id).vertices.len(), 4);
    editor.dispatch(editor.command(CommandId::ToggleViewportIsolation))?;
    assert!(!editor.viewport_isolated(function));
    assert!(!editor.can_display_animation_viewport(id));
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    Ok(())
}

#[test]
fn function_brush_selects_presented_vertices_without_writing_motion() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    let history = editor.document().unwrap().history_lengths();
    editor.dispatch(editor.command(CommandId::BrushSelectTool))?;
    editor.execute(EditorCommand::SetBrushSelectionSettings(
        BrushSelectionSettings {
            diameter: 18.,
            ..Default::default()
        },
    ))?;
    let overlay = present(&mut editor, b, &mut eval)?;
    let start = ViewportPoint { x: 50., y: 100. };
    let token = editor.begin_brush_size_gesture(b, start)?.capture.unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Up {
            point: ViewportPoint { x: 52., ..start },
        },
    )?;
    assert_eq!(editor.brush_selection_settings().diameter, 22.);
    for (i, shift, alt, count) in [
        (0, false, false, 2),
        (1, true, false, 4),
        (0, false, true, 2),
    ] {
        let point = overlay.vertices[i].position;
        let token = editor
            .begin_canvas_gesture(b, point, shift, alt, false)?
            .capture
            .unwrap();
        editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
        assert_eq!(editor.canvas_components().len(), count);
    }
    let point = overlay.vertices[2].position;
    let token = editor
        .begin_canvas_gesture(b, point, false, false, false)?
        .capture
        .unwrap();
    assert!(editor.cancel_viewport_interaction(token));
    assert_eq!(editor.canvas_components().len(), 2);
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    assert!(editor.timeline_edit().is_none());
    Ok(())
}

#[test]
fn paused_pose_outline_tracks_camera_and_exits_without_motion_edits() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    assert!(editor.enter_setup_mesh_from_pose(b).is_err());
    assert_eq!(editor.edit_target(), EditTarget::Motion);
    assert!(!editor.manual_active());

    let (doc, _assets) = crate::support::rectangle_document(false)?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.skeletal_document().mesh_order()[0]);
    let mut editor = crate::support::function_editor_from_document(doc);
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 800.,
        height: 640.,
        scale_factor: 1.,
    });
    let d = editor.active_id().unwrap();
    let clip = editor.create_timeline_motion(d)?;
    editor.pause_animation();
    editor.set_animation_preview_mode(d, AnimationPreviewMode::Editing)?;
    editor.seek_timeline(d, 0.5)?;
    editor.select_workspace_objects(d, vec![mesh])?;
    let b = editor.primary_viewport_binding().unwrap();
    present(&mut editor, b, &mut eval)?;
    let history = editor.document().unwrap().history_lengths();
    let motion = editor.document().unwrap().motion_definition(&clip).unwrap();
    let time = editor.animation().unwrap().edit_time;
    editor.enter_setup_mesh_from_pose(b)?;
    assert!(editor.manual_active());
    let setup = editor.primary_viewport_binding().unwrap();
    assert_eq!(editor.edit_target(), EditTarget::Setup);
    let pinned = present(&mut editor, setup, &mut eval)?
        .reference_lines
        .clone();
    assert!(!pinned.is_empty());
    editor.pan_viewport(setup, ViewportPoint { x: 10., y: 5. })?;
    let moved = present(&mut editor, setup, &mut eval)?;
    assert!((moved.reference_lines[0].0.x - pinned[0].0.x - 10.).abs() < 0.01);
    editor.switch_viewport_context(b.document, EditingContext::Animation)?;
    assert!(!editor.manual_active());
    assert_eq!(editor.animation().unwrap().edit_time, time);
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    assert_eq!(
        editor.document().unwrap().motion_definition(&clip).unwrap(),
        motion
    );
    Ok(())
}

#[test]
fn motion_mesh_keys_match_cold_geometry_across_publication_and_undo() -> anyhow::Result<()> {
    let (mut editor, _assets, b, mut eval, _) = two_mesh_motion()?;
    let mesh = editor.workspace_selection()[0].id.clone();
    let vertex = editor
        .document()
        .unwrap()
        .skeletal_document()
        .mesh(&mesh)
        .unwrap()
        .vertex_ids[0];
    let doc = editor.document().unwrap();
    let scene = doc.object_index();
    let choices = doc.hierarchy_choices_revision();
    let reference = ObjectRef::new(ObjectKind::Mesh, &mesh);
    let mut previous = None;
    for (time, offset) in [(0.5, Some(5.)), (0.7, Some(25.)), (0.7, None)] {
        if let Some(offset) = offset {
            editor.seek_timeline(b.document, time)?;
            editor.execute_timeline(
                b.document,
                TimelineCommand::WriteSelection(vec![TimelineCommand::WriteMeshDeform {
                    mesh: mesh.clone(),
                    vertex,
                    influence: None,
                    selected_key: None,
                    x: Some(offset),
                    y: None,
                }]),
            )?;
        } else {
            editor.execute(EditorCommand::Undo)?;
        }
        let doc = editor.document().unwrap();
        let index = doc.object_index();
        assert_eq!(choices, doc.hierarchy_choices_revision());
        assert!(std::ptr::eq(
            scene.get(&reference).unwrap(),
            index.get(&reference).unwrap()
        ));
        let cold_index = zipzi_editor_core::ObjectIndex::build(&doc.skeletal_document());
        let describe = |idx: &zipzi_editor_core::ObjectIndex| {
            idx.objects
                .iter()
                .map(|row| {
                    let r = &row.reference;
                    format!(
                        "{:?} {:?} {:?} {:?}",
                        row,
                        idx.get(r),
                        idx.incoming(r).collect::<Vec<_>>(),
                        idx.outgoing(r).collect::<Vec<_>>()
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(describe(&index), describe(&cold_index));
        let request = editor.animation_request().unwrap();
        let cached = eval.evaluate(&request, |_, _| true)?.geometry.unwrap();
        let cold = AnimationEvaluator::default()
            .evaluate(&request, |_, _| true)?
            .geometry
            .unwrap();
        let vertices = cached.mesh_vertices(&mesh).unwrap();
        assert_eq!(vertices, cold.mesh_vertices(&mesh).unwrap());
        let position = vertices.iter().find(|(id, _)| *id == vertex).unwrap().1;
        assert_ne!(previous, Some(position));
        previous = Some(position);
        let projection = editor.timeline_projection().unwrap();
        let full = TimelineProjection::new(editor.document().unwrap(), &projection.clip_id)?;
        let view = editor.timeline_view().unwrap();
        assert_eq!(projection.visible_rows(view), full.visible_rows(view));
    }
    Ok(())
}
