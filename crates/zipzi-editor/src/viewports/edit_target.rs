//! Always visible, independently of the docked Function Editor.
use crate::{EditorView, panels::timeline::frame_label, t, ui::compact};
use gpui_kit::component::{
    ActiveTheme, Disableable, Selectable, button::Button, menu::DropdownMenu,
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::{AnimationPreviewMode, EditTarget, PanelKind, ToolId};

#[derive(Clone)]
enum Action {
    Setup,
    Weights,
    Resume,
    Preview(bool),
}

fn target_label(editor: &zipzi_editor_core::Editor, target: EditTarget) -> String {
    let name = editor.current_function_name();
    let coord = match target {
        EditTarget::Definition => {
            editor
                .definition_view()
                .and_then(|v| v.axis_view())
                .map(|(v, at)| match v.axis.domain {
                    zipzi_core::function::Domain::Seconds { fps, .. } => format!(
                        " · {} {}",
                        frame_label(at, fps),
                        t!("timeline.frames_label")
                    ),
                    _ => format!(" · {} = {}", v.axis.name, at),
                })
        }
        EditTarget::Character => editor.character_input_cursor().map(|v| format!(" = {v}")),
        EditTarget::Motion | EditTarget::Result | EditTarget::SetupWeights => editor
            .timeline_projection()
            .zip(editor.animation())
            .map(|(p, a)| {
                format!(
                    " · {} {}",
                    frame_label(a.edit_time, p.fps),
                    t!("timeline.frames_label")
                )
            }),
        _ => None,
    }
    .unwrap_or_default();
    match target {
        EditTarget::Unavailable => t!("timeline.call_stale").into_owned(),
        _ => format!(
            "{}{}",
            name.unwrap_or_else(|| t!("timeline.choose_function").into_owned()),
            coord
        ),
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
        G::BoneLength => t!("timeline.handle_length"),
        _ => return None,
    };
    let target = editor.edit_target();
    match target {
        EditTarget::Setup => Some((format!("Setup · {field}"), rgb(0xc78320).into())),
        EditTarget::Motion | EditTarget::Character => Some((
            format!("{} · {field} ◆", target_label(editor, target)),
            rgb(0x3673bc).into(),
        )),
        _ => None,
    }
}

pub(super) fn controls(owner: &Entity<EditorView>, modal: bool, cx: &App) -> AnyElement {
    let editor = &owner.read(cx).editor;
    let Some(token) = editor.editing_context_token() else {
        return div().into_any_element();
    };
    let target = editor.edit_target();
    let setup = matches!(target, EditTarget::Setup | EditTarget::SetupWeights);
    let preview = target == EditTarget::Result;
    let label = target_label(editor, target);
    let weak = owner.downgrade();
    let invoke = move |action: Action, w: &mut Window, cx: &mut App| {
        let _ = weak.update(cx, |o, cx| {
            let doc = token.document;
            if !o.editor.editing_context_token_valid(token)
                || o.modal
                || !o.prepare_property_inputs(doc, w, cx)
            {
                return;
            }
            let open = matches!(action, Action::Resume);
            let result = match action {
                Action::Setup => o.editor.enter_setup(doc),
                Action::Weights => o.editor.enter_setup_weights(doc),
                Action::Resume => o.editor.resume_function(doc),
                Action::Preview(on) => o.editor.set_animation_preview_mode(
                    doc,
                    if on {
                        AnimationPreviewMode::Result
                    } else {
                        AnimationPreviewMode::Editing
                    },
                ),
            };
            if result.is_ok() && open {
                o.show_panel(PanelKind::AnimationTimeline, w, cx);
            }
            o.complete_edit(result, cx);
        });
    };
    let base = invoke.clone();
    let resume = invoke.clone();
    let menu_owner = owner.downgrade();
    let weights = invoke.clone();
    let amber = rgb(0xc78320);
    let blue = rgb(0x3673bc);
    div()
        .id("edit-target")
        .test_support()
        .flex()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .h(compact::rem(30.))
        .px_1()
        .gap_1()
        .bg(cx.theme().background)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            compact::header_button(Button::new("edit-setup"))
                .label(if target == EditTarget::SetupWeights {
                    t!("timeline.setup_weights")
                } else {
                    t!("timeline.setup")
                })
                .disabled(modal)
                .selected(setup)
                .when(setup, |b| b.bg(amber).text_color(white()))
                .on_click(move |_, w, cx| base(Action::Setup, w, cx)),
        )
        .child(
            compact::header_button(Button::new("edit-function"))
                .label(format!("ƒ  {label}"))
                .min_w_0()
                .overflow_hidden()
                .disabled(modal)
                .selected(!setup)
                .when(!setup, |b| b.bg(blue).text_color(white()))
                .on_click(move |_, w, cx| resume(Action::Resume, w, cx)),
        )
        .child(
            compact::header_button(Button::new("edit-choose-function"))
                .icon(gpui_kit::assets::IconName::ChevronDown)
                .accessibility_label(t!("timeline.open_existing").into_owned())
                .tooltip(t!("timeline.open_existing"))
                .disabled(modal)
                .dropdown_menu(move |m, _, cx| {
                    crate::panels::timeline::function_menu(m, &menu_owner, token, None, cx)
                }),
        )
        .when(
            target == EditTarget::Motion && editor.active_tool() == ToolId::BoneWeights,
            |bar| {
                bar.child(
                    compact::header_button(Button::new("edit-posed-weights"))
                        .label(t!("timeline.enter_weights"))
                        .disabled(modal || !editor.motion_head_editable())
                        .on_click(move |_, w, cx| weights(Action::Weights, w, cx)),
                )
            },
        )
        .child(div().flex_1())
        .when(
            matches!(target, EditTarget::Motion | EditTarget::Result),
            |bar| {
                bar.child(
                    compact::header_button(Button::new("edit-result"))
                        .label(if preview {
                            t!("timeline.exit_result")
                        } else {
                            t!("timeline.preview_result")
                        })
                        .disabled(modal)
                        .selected(preview)
                        .on_click(move |_, w, cx| invoke(Action::Preview(!preview), w, cx)),
                )
            },
        )
        .into_any_element()
}
