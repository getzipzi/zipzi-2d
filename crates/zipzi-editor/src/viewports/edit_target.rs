//! Handle feedback and explicit Setup edits against a paused Function pose.
use crate::{EditorView, t};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable, button::Button};
use gpui_kit::*;
use zipzi_editor_core::{EditTarget, ToolId};
use zipzi_editor_render::canvas_overlay::{FUNCTION_HANDLE, SETUP_HANDLE};

pub(super) fn handle_color(target: EditTarget) -> u32 {
    match target {
        EditTarget::Setup | EditTarget::SetupWeights => SETUP_HANDLE,
        EditTarget::Motion | EditTarget::Character | EditTarget::Definition => FUNCTION_HANDLE,
        _ => 0x888888,
    }
}

pub(super) fn handle_label(
    editor: &zipzi_editor_core::Editor,
    gesture: zipzi_editor_core::CanvasGestureKind,
) -> Option<(String, Hsla)> {
    use zipzi_editor_core::CanvasGestureKind as G;
    let field = match gesture {
        G::Rotate => t!("timeline.handle_rotation"),
        G::Move => t!("timeline.handle_translation"),
        G::Scale => t!("timeline.handle_scale"),
        G::BoneShearX => t!("skeletal.shear_x"),
        G::BoneShearY => t!("skeletal.shear_y"),
        G::BoneLength => t!("timeline.handle_length"),
        _ => return None,
    };
    let target = editor.edit_target();
    let label = match target {
        EditTarget::Setup => format!("{} · {field}", t!("workspace.mode_setup")),
        EditTarget::Motion | EditTarget::Character => {
            format!("{} · {field} ◆", t!("workspace.mode_animate"))
        }
        _ => return None,
    };
    Some((label, rgb(handle_color(target)).into()))
}

pub(super) fn pose_action(
    owner: &Entity<EditorView>,
    canvas: &super::ViewportSurface,
    modal: bool,
    cx: &App,
) -> Option<Button> {
    let editor = &owner.read(cx).editor;
    if editor.edit_target() != EditTarget::Motion {
        return None;
    }
    let token = editor.editing_context_token()?;
    let binding = canvas.binding(editor)?;
    let weights = editor.active_tool() == ToolId::BoneWeights;
    let selection = editor.workspace_selection();
    let (id, label) = if weights {
        ("edit-posed-weights", t!("timeline.enter_weights"))
    } else if !selection.is_empty()
        && selection
            .iter()
            .all(|o| o.kind == zipzi_editor_core::ObjectKind::Mesh)
    {
        ("edit-posed-mesh", t!("timeline.enter_mesh_reference"))
    } else {
        return None;
    };
    let weak = owner.downgrade();
    Some(
        Button::new(id)
            .icon(IconName::Pencil)
            .tooltip(label.clone())
            .accessibility_label(label.into_owned())
            .disabled(modal || !editor.motion_head_editable())
            .on_click(move |_, w, cx| {
                let _ = weak.update(cx, |o, cx| {
                    if o.modal
                        || !o.editor.editing_context_token_valid(token)
                        || !o.editor.viewport_binding_valid(binding)
                        || !o.prepare_property_inputs(token.document, w, cx)
                    {
                        return;
                    }
                    let result = if weights {
                        o.editor.enter_setup_weights(token.document)
                    } else {
                        o.editor.enter_setup_mesh_from_pose(binding)
                    };
                    o.complete_edit(result, cx);
                });
            }),
    )
}
