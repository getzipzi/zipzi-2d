use super::common::*;
use crate::support::{self, present_canvas as shown};
use zipzi_editor_core::*;

fn p(x: f32, y: f32) -> ViewportPoint {
    ViewportPoint { x, y }
}

#[test]
fn mesh_selection_directly_scopes_select_all_and_blank_clears_one_level() -> anyhow::Result<()> {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (mut editor, _dir) = setup()?;
        editor.execute(EditorCommand::SetTool(tool))?;
        let one = editor.workspace_selection().to_vec();
        let history = editor.document().unwrap().history_lengths();
        let evaluations = editor.evaluation_count();
        let binding = editor.primary_viewport_binding().unwrap();
        let delete =
            editor.command_for_viewport(CommandId::DeleteObject, binding, CommandSource::Shortcut);
        assert_eq!(one.len(), 1);
        assert!(editor.canvas_components().is_empty());
        assert!(editor.command_available(delete));
        for _ in 0..2 {
            editor.dispatch(editor.command(CommandId::SelectAll))?;
            assert_eq!(editor.canvas_components().len(), 4);
            assert_eq!(editor.workspace_selection(), one);
            assert!(!editor.command_available(delete));
        }
        let version = shown(&mut editor)?.version;
        assert!(
            !editor
                .pick_candidates(p(256., 256.), Some(version))
                .is_empty()
        );
        click(&mut editor, p(-100., -100.), false)?;
        assert!(editor.canvas_components().is_empty());
        assert_eq!(editor.workspace_selection(), one);
        assert!(editor.command_available(delete));
        click(&mut editor, p(-100., -100.), false)?;
        assert!(editor.workspace_selection().is_empty());
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        let objects = editor.workspace_selection().to_vec();
        assert_eq!(objects.len(), 2);
        assert!(editor.canvas_components().is_empty());
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert_eq!(editor.canvas_components().len(), 8);
        assert_eq!(editor.workspace_selection(), objects);
        editor.dispatch(editor.command(CommandId::Deselect))?;
        assert_eq!(editor.workspace_selection(), objects);
        assert!(editor.canvas_components().is_empty());
        editor.dispatch(editor.command(CommandId::Deselect))?;
        assert!(editor.workspace_selection().is_empty());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        assert_eq!(editor.evaluation_count(), evaluations);
    }
    Ok(())
}

#[test]
fn double_click_on_a_selected_vertex_still_opens_topology_editing() -> anyhow::Result<()> {
    let (document, _dir) = support::sample_document()?;
    let mut editor = support::editor_from_document(document);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let binding = shown(&mut editor)?.version.binding;
    let vertex = editor.overlay().vertices[0].position;
    click(&mut editor, vertex, false)?;
    assert!(!editor.canvas_components().is_empty());
    assert!(editor.try_enter_mesh_edit_at(binding, vertex)?);
    assert!(editor.manual_active());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

fn with_bones() -> anyhow::Result<(Editor, tempfile::TempDir, Vec<ObjectRef>)> {
    let (mut doc, dir) = support::sample_document()?;
    let mut bones = vec![];
    for name in ["Upper", "Lower"] {
        let plan = doc.plan_scene_object_creation(SceneObjectType::Bone, name.into(), &bones)?;
        bones.push(
            doc.execute_scene_object_creation(&plan)?
                .suggested_selection[0]
                .clone(),
        );
    }
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 1024.,
        height: 768.,
        scale_factor: 1.,
    });
    editor.execute(EditorCommand::SelectObjects(vec![]))?;
    shown(&mut editor)?;
    Ok((editor, dir, bones))
}

#[test]
fn bone_selection_uses_the_shaft_midpoint_and_never_falls_back_to_meshes() -> anyhow::Result<()> {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (mut editor, _dir, bones) = with_bones()?;
        editor.execute(EditorCommand::SetTool(tool))?;
        editor.execute(EditorCommand::SelectObject(bones[0].clone()))?;
        assert_eq!(editor.canvas_object_target(), CanvasObjectTarget::Bone);
        let binding = editor.primary_viewport_binding().unwrap();
        editor.set_regular_deformers_visible(binding, ControlKind::Rotation, false);
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert_eq!(editor.document().unwrap().context().selections, bones[..1]);
        editor.set_regular_deformers_visible(binding, ControlKind::Rotation, true);
        let overlay = editor.overlay();
        assert_eq!(overlay.bones.len(), 2);
        let b = &overlay.bones[0];
        let mid = p((b.origin.x + b.tip.x) / 2., (b.origin.y + b.tip.y) / 2.);
        let evaluations = editor.evaluation_count();
        let history = editor.document().unwrap().history_lengths();
        select_area(
            &mut editor,
            p(mid.x - 20., mid.y - 20.),
            p(mid.x + 20., mid.y + 20.),
            false,
            false,
        )?;
        assert_eq!(editor.document().unwrap().context().selections.len(), 1);
        assert!(editor.overlay().vertices.is_empty());
        for _ in 0..2 {
            editor.dispatch(editor.command(CommandId::SelectAll))?;
            let selected = &editor.document().unwrap().context().selections;
            assert_eq!(selected.len(), 2);
            assert!(bones.iter().all(|bone| selected.contains(bone)));
        }
        click(&mut editor, p(-100., -100.), false)?;
        assert_eq!(editor.canvas_object_target(), CanvasObjectTarget::Bone);
        select_area(&mut editor, p(-100., -100.), p(1500., 1300.), false, false)?;
        assert_eq!(editor.document().unwrap().context().selections.len(), 2);
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        assert_eq!(editor.evaluation_count(), evaluations);
        editor.execute(EditorCommand::SetObjectsLocked {
            objects: bones,
            locked: true,
        })?;
        shown(&mut editor)?;
        editor.dispatch(editor.command(CommandId::SelectAll))?;
        assert!(editor.document().unwrap().context().selections.is_empty());
    }
    Ok(())
}

#[test]
fn posing_another_selected_bone_keeps_the_group_and_cancel_restores_primary() -> anyhow::Result<()>
{
    let (mut editor, _dir, bones) = with_bones()?;
    editor.execute(EditorCommand::SelectObjects(bones.clone()))?;
    let frame = shown(&mut editor)?;
    let overlay = editor.overlay();
    let b = &overlay.bones[0];
    let mid = p((b.origin.x + b.tip.x) / 2., (b.origin.y + b.tip.y) / 2.);
    let history = editor.document().unwrap().history_lengths();
    let token = editor
        .begin_canvas_gesture(frame.version.binding, mid, false, false, false)?
        .capture
        .unwrap();
    assert_eq!(token.kind, ViewportInteractionKind::Pose);
    assert_eq!(editor.document().unwrap().context().selections.len(), 2);
    assert_eq!(
        editor.document().unwrap().context().selection.as_ref(),
        Some(&bones[0])
    );
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: p(mid.x, mid.y + 20.),
            left_down: true,
        },
    )?;
    editor.update_canvas_gesture(token, CanvasInput::Cancel)?;
    assert_eq!(editor.document().unwrap().context().selections, bones);
    shown(&mut editor)?;
    click(&mut editor, mid, false)?;
    assert_eq!(editor.document().unwrap().context().selections.len(), 2);
    assert_eq!(
        editor.document().unwrap().context().selection.as_ref(),
        Some(&bones[0])
    );
    editor.dispatch(editor.command(CommandId::Deselect))?;
    assert_eq!(editor.canvas_object_target(), CanvasObjectTarget::Bone);
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    Ok(())
}

#[test]
fn deformer_objects_and_warp_points_never_expand_into_each_other() -> anyhow::Result<()> {
    let (mut editor, _dir, warp) = deformer_editor(false)?;
    assert_eq!(editor.canvas_object_target(), CanvasObjectTarget::Deformer);
    let overlay = editor.overlay();
    assert!(!overlay.warp_frame_lines.is_empty());
    assert!(overlay.vertices.iter().all(|v| !v.selected));
    let anchor = overlay.vertices[0].position;
    click(&mut editor, anchor, false)?;
    assert!(!editor.canvas_components().is_empty());
    assert!(editor.overlay().warp_frame_lines.is_empty());
    editor.dispatch(editor.command(CommandId::SelectAll))?;
    let overlay = editor.overlay();
    assert!(!overlay.vertices.is_empty());
    assert!(overlay.vertices.iter().all(|v| v.selected));
    assert_eq!(
        editor.document().unwrap().context().selections,
        std::slice::from_ref(&warp)
    );
    editor.dispatch(editor.command(CommandId::Deselect))?;
    for tool in [ToolId::Lasso, ToolId::Select] {
        editor.execute(EditorCommand::SetTool(tool))?;
        click(&mut editor, p(-100., -100.), false)?;
        assert_eq!(editor.canvas_object_target(), CanvasObjectTarget::Deformer);
        let binding = editor.primary_viewport_binding().unwrap();
        editor.set_regular_deformers_visible(binding, ControlKind::Warp, false);
        select_area(&mut editor, p(-500., -500.), p(1200., 1200.), false, false)?;
        let objects = &editor.document().unwrap().context().selections;
        assert_eq!(objects.len(), 1);
        assert_ne!(objects[0], warp);
        editor.set_regular_deformers_visible(binding, ControlKind::Warp, true);
        select_area(&mut editor, p(-500., -500.), p(1200., 1200.), false, false)?;
        for _ in 0..2 {
            let objects = &editor.document().unwrap().context().selections;
            assert_eq!(objects.len(), 2);
            assert!(objects.iter().all(|o| o.kind == ObjectKind::Deformer));
            assert!(editor.canvas_components().is_empty());
            assert!(
                editor
                    .overlay()
                    .vertices
                    .iter()
                    .all(|v| v.kind == OverlayVertexKind::RotationCenter)
            );
            editor.dispatch(editor.command(CommandId::SelectAll))?;
        }
    }
    Ok(())
}
