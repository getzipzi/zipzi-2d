use super::*;
use crate::viewports::toolbar::{SECONDARY, attached_button, secondary_icon_button};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};

const BONE_ICON: &[u8] = include_bytes!("../../../assets/icons/weight-bone.svg");

impl BrushSelectionBar {
    fn weight_command(&self, command: EditorCommand, cx: &mut Context<Self>) {
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |owner, cx| {
                if owner.editor.active_tool() == ToolId::BoneWeights
                    && !owner.editor.gesture_active()
                    && owner.editor.viewport_binding(self.viewport) == self.binding
                {
                    let result = owner.editor.execute(command);
                    owner.complete_edit(result, cx);
                }
            });
        }
    }
    pub(super) fn weight_toolbar(
        &self,
        disabled: bool,
        popover: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        use zipzi_editor_core::BoneWeightMode::*;
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let editor = &owner.read(cx).editor;
        let binding_count = editor.weight_binding_count();
        let picking = binding_count.is_some();
        let can_bind = editor.can_bind_selected_mesh();
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(compact::rem(4.))
            .text_size(compact::rem(11.));
        if can_bind {
            let label = t!(if picking {
                "editor.weight_bind_done"
            } else {
                "editor.weight_bind"
            })
            .into_owned();
            let bind = compact::toggle(Button::new("weight-bind"), picking)
                .icon(if picking {
                    IconName::Check
                } else {
                    IconName::Link
                })
                .accessibility_label(label.clone())
                .tooltip(label)
                .disabled(disabled || binding_count == Some(0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.weight_command(EditorCommand::ToggleWeightBinding, cx)
                }));
            row = row.child(secondary_icon_button(bind, cx));
            if let Some(count) = binding_count {
                let hint = if count == 0 {
                    t!("editor.weight_pick_bones").into_owned()
                } else {
                    t!("editor.weight_picked_bones", count = count).into_owned()
                };
                return row.child(hint).into_any_element();
            }
        }
        if let Some(controls) = editor.bone_weight_controls() {
            for (id, key, icon, auto) in [
                (
                    "weight-update",
                    "editor.weight_update",
                    IconName::RefreshCw,
                    false,
                ),
                (
                    "weight-auto",
                    "editor.weight_auto",
                    IconName::WandSparkles,
                    true,
                ),
            ] {
                let label = t!(key).into_owned();
                let button = compact::button(Button::new(id))
                    .icon(icon)
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.weight_command(
                            if auto {
                                EditorCommand::AutoBoneWeights
                            } else {
                                EditorCommand::UpdateWeightBindings
                            },
                            cx,
                        )
                    }));
                row = row.child(secondary_icon_button(button, cx));
            }
            let active = controls.active.clone();
            let active_color = controls.colors[&active];
            let owner = self.owner.clone();
            let binding = self.binding;
            let label = controls
                .bones
                .iter()
                .find(|b| b.0 == active)
                .map(|b| b.1.clone())
                .unwrap_or_default();
            let bone = compact::button(Button::new("weight-bone"))
                .icon(
                    Icon::default()
                        .data(BONE_ICON)
                        .text_color(rgb(active_color)),
                )
                .label(label.clone())
                .dropdown_caret(true)
                .map(|button| attached_button(button, SECONDARY, cx))
                .xsmall()
                .h(compact::rem(SECONDARY.button_size))
                .accessibility_label(label.clone())
                .tooltip(label)
                .disabled(disabled)
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, name) in &controls.bones {
                        let id = id.clone();
                        let owner = owner.clone();
                        menu = menu.item(
                            PopupMenuItem::new(name.clone())
                                .icon(
                                    Icon::default()
                                        .data(BONE_ICON)
                                        .text_color(rgb(controls.colors[&id])),
                                )
                                .checked(id == active)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |owner, cx| {
                                        if owner.editor.active_tool() == ToolId::BoneWeights
                                            && !owner.editor.gesture_active()
                                            && binding.is_some_and(|b| {
                                                owner.editor.viewport_binding(b.viewport) == Some(b)
                                            })
                                        {
                                            let result = owner
                                                .editor
                                                .execute(EditorCommand::SetWeightBone(id.clone()));
                                            owner.complete_edit(result, cx);
                                        }
                                    });
                                }),
                        );
                    }
                    menu
                });
            row = row.child(bone);
            let reverse_hint = crate::i18n::shortcut_hint("editor.weight_hold_reverse");
            let mut modes = ToolbarGroup::new("weight-modes")
                .label(t!("editor.tool_bone_weights"))
                .gap(compact::rem(1.));
            for (mode, id, key, icon) in [
                (
                    Direct,
                    "weight-direct",
                    "editor.weight_direct",
                    include_bytes!("../../../assets/icons/weight-direct.svg").as_slice(),
                ),
                (
                    Add,
                    "weight-add",
                    "editor.weight_add",
                    include_bytes!("../../../assets/icons/weight-add.svg").as_slice(),
                ),
                (
                    Remove,
                    "weight-remove",
                    "editor.weight_remove",
                    include_bytes!("../../../assets/icons/weight-remove.svg").as_slice(),
                ),
                (
                    Replace,
                    "weight-replace",
                    "editor.weight_replace",
                    include_bytes!("../../../assets/icons/weight-replace.svg").as_slice(),
                ),
            ] {
                let label = t!(key).into_owned();
                let hint = if matches!(mode, Add | Remove) {
                    format!("{label}\n{reverse_hint}")
                } else {
                    label.clone()
                };
                let button = compact::toggle(Button::new(id), controls.mode == mode)
                    .icon(Icon::default().data(icon))
                    .accessibility_label(label)
                    .tooltip(hint)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.weight_command(EditorCommand::SetBoneWeightMode(mode), cx)
                    }));
                modes = modes.content(secondary_icon_button(button, cx));
            }
            row = row.child(modes);
            if controls.mode != Direct {
                row = row
                    .child(self.compact_field(
                        1,
                        "bone-weight-strength",
                        "editor.glue_brush_strength",
                        65.,
                    ))
                    .child(self.compact_field(
                        0,
                        "bone-weight-size",
                        "editor.brush_size_short",
                        72.,
                    ))
                    .child(popover);
            }
            if controls.selected > 0 {
                let weight = controls
                    .uniform
                    .map(|v| format!("{:.1}%", 100. * v))
                    .unwrap_or_else(|| t!("editor.weight_mixed").into_owned());
                row = row.child(weight);
            }
        } else if !can_bind {
            row = row.child(t!("editor.weight_select_mesh").into_owned());
        }
        row.into_any_element()
    }
}
