use super::*;
use crate::ui::compact;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};
use zipzi_editor_core::{AnimationPreviewEffects, CommandId, DocumentId, Editor, ObjectKind};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct PreviewControls {
    document: DocumentId,
    active: bool,
    manual: bool,
    effects: AnimationPreviewEffects,
    disabled: bool,
}

pub(super) fn state(editor: &Editor, disabled: bool) -> Option<PreviewControls> {
    let animation = editor.animation()?;
    let active = editor.cursor_physics_active();
    Some(PreviewControls {
        document: editor.active_id()?,
        active,
        manual: !active && animation.physics_preview.manual,
        effects: animation.preview_effects(),
        disabled,
    })
}

pub(super) fn controls(owner: WeakEntity<EditorView>, state: PreviewControls) -> impl IntoElement {
    let PreviewControls {
        document,
        active,
        manual,
        effects,
        disabled,
    } = state;
    let toggle_owner = owner.clone();
    let manual_owner = owner.clone();
    let effects_owner = owner.clone();
    let effects_menu = compact::header_button(Button::new("animation-preview-effects"))
        .icon(if effects.is_enabled() {
            IconName::Eye
        } else {
            IconName::EyeOff
        })
        .tooltip(t!("workspace.preview_effects"))
        .accessibility_label(t!("workspace.preview_effects"))
        .disabled(disabled)
        .dropdown_menu(move |mut menu, _, _| {
            menu = compact::menu(menu);
            for (id, label, checked, enabled, toggle) in [
                (
                    "animation-preview-expressions",
                    t!("workspace.preview_expressions"),
                    effects.expressions,
                    !manual,
                    (|effects: &mut AnimationPreviewEffects| {
                        effects.expressions = !effects.expressions
                    }) as fn(&mut AnimationPreviewEffects),
                ),
                (
                    "animation-preview-motion-fades",
                    t!("workspace.preview_motion_fades"),
                    effects.motion_fades,
                    !active && !manual,
                    |effects| effects.motion_fades = !effects.motion_fades,
                ),
                (
                    "animation-preview-physics",
                    t!("workspace.preview_physics"),
                    effects.physics,
                    true,
                    |effects| effects.physics = !effects.physics,
                ),
            ] {
                let effects_owner = effects_owner.clone();
                let label = label.into_owned();
                menu = menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div().id(id).test_support().child(label.clone())
                    })
                    .checked(checked)
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        let _ = effects_owner.update(cx, |view, cx| {
                            if !preview_controls_available(view, document, window, cx) {
                                return;
                            }
                            let mut effects = view.editor.animation().unwrap().preview_effects();
                            toggle(&mut effects);
                            let result =
                                view.editor.set_animation_preview_effects(document, effects);
                            view.presentation.animation_anchor = None;
                            view.complete_edit(result, cx);
                        });
                    }),
                );
            }
            let reset_owner = effects_owner.clone();
            menu.separator().item(
                PopupMenuItem::element(|_, _| {
                    div()
                        .id("animation-reset")
                        .test_support()
                        .child(t!("workspace.reset_preview"))
                })
                .on_click(move |_, window, cx| {
                    let _ = reset_owner.update(cx, |view, cx| {
                        if view.editor.active_id() == Some(document) {
                            view.run_command(CommandId::ResetAnimation, window, cx);
                        }
                    });
                }),
            )
        });
    let audition = compact::group(
        "animation-preview-controls",
        t!("physics.cursor_preview"),
        Axis::Horizontal,
        vec![
            compact::header_button(compact::toggle(
                Button::new("physics-cursor-preview"),
                active,
            ))
            .icon(IconName::MousePointer)
            .tooltip(t!("physics.cursor_preview"))
            .accessibility_label(t!("physics.cursor_preview"))
            .disabled(disabled)
            .on_click(move |_, window, cx| {
                let _ = toggle_owner.update(cx, |view, cx| {
                    if !preview_controls_available(view, document, window, cx) {
                        return;
                    }
                    let enabled = !view.editor.cursor_physics_active();
                    let result = view.editor.set_physics_cursor(document, enabled);
                    view.presentation.animation_anchor = None;
                    view.complete_edit(result, cx);
                });
            }),
            compact::header_button(compact::toggle(Button::new("physics-manual"), manual))
                .icon(IconName::SlidersHorizontal)
                .tooltip(t!("physics.manual"))
                .accessibility_label(t!("physics.manual"))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    let _ = manual_owner.update(cx, |view, cx| {
                        if !preview_controls_available(view, document, window, cx) {
                            return;
                        }
                        let manual = view.editor.animation().unwrap().physics_preview.manual
                            && !view.editor.cursor_physics_active();
                        let result = view.editor.set_physics_manual(document, !manual);
                        view.presentation.animation_anchor = None;
                        view.complete_edit(result, cx);
                    });
                }),
            compact::header_button(Button::new("physics-parameter-mapping"))
                .icon(IconName::Settings2)
                .tooltip(t!("physics.parameter_mapping"))
                .accessibility_label(t!("physics.parameter_mapping"))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if !preview_controls_available(view, document, window, cx) {
                            return;
                        }
                        let Some(object) = view.editor.document().and_then(|doc| {
                            doc.object_index().objects.iter().find_map(|info| {
                                (info.reference.kind == ObjectKind::Document)
                                    .then(|| info.reference.clone())
                            })
                        }) else {
                            return;
                        };
                        let result = view.show_object_properties(document, object, window, cx);
                        if result.is_ok()
                            && let Some(context) = view.editor.inspection_context_token()
                            && let Some(dock) = &view.dock
                        {
                            dock.properties.update(cx, |panel, cx| {
                                panel.reveal_parameter_mapping(context, cx)
                            });
                        }
                        view.complete_edit(result, cx);
                    });
                }),
        ],
    );
    compact::header_control(
        div()
            .flex()
            .items_center()
            .gap(compact::rem(compact::GAP))
            .child(audition)
            .child(effects_menu),
    )
}

fn preview_controls_available(
    view: &mut EditorView,
    document: DocumentId,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> bool {
    !view.modal
        && !window.has_active_dialog(cx)
        && !view.editor.is_busy()
        && view.editor.active_id() == Some(document)
        && view.editor.supports_physics_preview()
        && view.prepare_property_inputs(document, window, cx)
}
