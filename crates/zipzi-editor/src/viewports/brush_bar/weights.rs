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
            .gap_x(compact::rem(8.))
            .gap_y(compact::rem(4.))
            .text_size(compact::rem(11.));
        let actions = if picking {
            None
        } else {
            crate::panels::bone_binding::toolbar(&owner, disabled, cx)
        };
        if !can_bind && !picking && actions.is_none() {
            let hint = t!("editor.weight_select_mesh").into_owned();
            return row
                .id("weight-select-mesh")
                .test_support()
                .aria_label(hint.clone())
                .child(hint)
                .into_any_element();
        }
        if let Some((bone, other)) = editor.overlapping_binding_bone() {
            row = row.child(
                div()
                    .id("binding-overlap")
                    .test_support()
                    .child(t!("editor.weight_overlap", bone = bone, other = other).into_owned()),
            );
        }
        let follow = editor.picking_bone_follow();
        if picking
            && let [object] = editor.workspace_selection()
            && let Some(doc) = editor.document()
        {
            let model = doc.skeletal_document();
            let (name, parent) = if let Some(mesh) = model.mesh(&object.id) {
                (&mesh.name, &mesh.parent_id)
            } else if let Some(warp) = model.transform(&object.id) {
                (&warp.name, &warp.parent_id)
            } else {
                return row.into_any_element();
            };
            if editor.adding_binding_bones() {
                row = row.child(t!("editor.weight_zero").into_owned());
            }
            let action = t!(if editor.adding_binding_bones() {
                "editor.weight_append"
            } else if follow {
                "editor.bone_follow"
            } else {
                "editor.bone_skin"
            });
            row = row.child(
                t!(
                    "editor.bone_bind_target",
                    name = name.clone(),
                    action = action
                )
                .into_owned(),
            );
            if follow
                && let Some(zipzi_core::SpaceParentId::Transform(id)) = parent
                && let Some(p) = model.transform(id)
            {
                row = row.child(t!("editor.bone_replace", name = p.name.clone()).into_owned());
            } else if !follow && matches!(parent, Some(zipzi_core::SpaceParentId::Bone(_))) {
                row = row.child(t!("editor.bone_replace_follow").into_owned());
            } else if !follow
                && let Some(zipzi_core::SpaceParentId::Transform(id)) = parent
                && let Some(p) = model.transform(id)
            {
                row = row.child(t!("editor.bone_keep", name = p.name.clone()).into_owned());
            }
            let names = editor
                .picked_binding_bones()
                .iter()
                .filter_map(|id| model.bone(id))
                .take(3)
                .map(|b| b.name.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            if !names.is_empty() {
                row = row.child(div().max_w(compact::rem(170.)).truncate().child(names));
            }
        }
        let grid = editor.weight_grid();
        if let Some((cols, rows, meshes)) = &grid {
            let points = (cols + 1) * (rows + 1);
            let label = t!(
                "editor.weight_grid",
                cols = cols,
                rows = rows,
                points = points,
                count = meshes.len()
            )
            .into_owned();
            let detail = if meshes.is_empty() {
                label.clone()
            } else {
                meshes.join(" · ")
            };
            row = row.child(
                div()
                    .id("weight-grid")
                    .test_support()
                    .aria_label(label.clone())
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(window, cx)
                    })
                    .child(label),
            );
        }
        if let Some(actions) = actions {
            return row.child(actions).into_any_element();
        }
        let skinned = editor.weight_edit_target().is_some_and(|(id, _)| {
            editor
                .document()
                .is_some_and(|doc| doc.skeletal_document().geometry_skinning(id).is_some())
        });
        let label = t!(if follow {
            "editor.bone_review"
        } else if picking {
            "editor.weight_bind_done"
        } else if skinned {
            "editor.weight_append"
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
            .disabled(
                disabled
                    || binding_count == Some(0)
                    || (follow && editor.bone_follow_move().is_none()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if picking {
                    if let Some(owner) = this.owner.upgrade() {
                        owner.update(cx, |view, cx| {
                            if view.editor.viewport_binding(this.viewport) == this.binding
                                && !view.editor.gesture_active()
                            {
                                view.confirm_binding(window, cx);
                            }
                        });
                    }
                } else {
                    this.weight_command(EditorCommand::ToggleWeightBinding, cx)
                }
            }));
        let bind = secondary_icon_button(bind, cx);
        if let Some(count) = binding_count {
            let hint = if follow {
                t!(if count == 0 {
                    "editor.bone_pick_one"
                } else {
                    "editor.bone_review"
                })
                .into_owned()
            } else if count == 0 {
                t!("editor.weight_pick_bones").into_owned()
            } else {
                t!("editor.weight_picked_bones", count = count).into_owned()
            };
            if editor.can_preview_skin_binding() {
                let angle = editor.binding_trial_angle();
                let trial_button = |id: &'static str, label: String, value: Option<i8>| {
                    compact::button(Button::new(id))
                        .xsmall()
                        .label(label)
                        .disabled(disabled || angle == value)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.weight_command(EditorCommand::PreviewSkinBinding(value), cx)
                        }))
                };
                if let Some(degrees) = angle {
                    let bone = editor
                        .picked_binding_bones()
                        .last()
                        .and_then(|id| {
                            editor
                                .document()?
                                .skeletal_document()
                                .bone(id)
                                .map(|b| b.name.clone())
                        })
                        .unwrap_or_default();
                    row = row
                        .child(
                            t!("editor.binding_swing", name = bone, angle = degrees).into_owned(),
                        )
                        .child(trial_button("binding-left", "−15°".into(), Some(-15)))
                        .child(trial_button("binding-rest", "0°".into(), Some(0)))
                        .child(trial_button("binding-right", "+15°".into(), Some(15)))
                        .child(trial_button(
                            "binding-back",
                            t!("editor.binding_back").into_owned(),
                            None,
                        ));
                } else if !skinned {
                    row = row.child(trial_button(
                        "binding-preview",
                        t!("editor.binding_preview").into_owned(),
                        Some(0),
                    ));
                }
            }
            let cancel = compact::button(Button::new("binding-cancel"))
                .xsmall()
                .label(t!("editor.bone_cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.weight_command(EditorCommand::CancelBoneBinding, cx)
                }));
            return row.child(hint).child(bind).child(cancel).into_any_element();
        }
        let Some(controls) = editor.bone_weight_controls() else {
            return row
                .child(t!("editor.bone_skin").into_owned())
                .child(bind)
                .into_any_element();
        };

        let selected_ids = std::sync::Arc::new(controls.selected_ids().clone());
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
        let mut target = div()
            .flex()
            .items_center()
            .gap(compact::rem(4.))
            .child(bone);
        if controls.selected > 0 {
            let weight = controls
                .uniform
                .map(|v| format!("{:.1}%", 100. * v))
                .unwrap_or_else(|| t!("editor.weight_mixed").into_owned());
            target = target.child(weight);
        }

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
        row = row.child(target).child(modes);
        if controls.mode != Direct {
            let brush = ToolbarGroup::new("weight-brush-parameters")
                .label(t!("editor.brush_selection_settings"))
                .gap(compact::rem(4.))
                .content(self.compact_field(0, "bone-weight-size", "editor.brush_size_short", 72.))
                .content(self.compact_field(
                    1,
                    "bone-weight-strength",
                    "editor.glue_brush_strength",
                    65.,
                ))
                .content(popover);
            row = row.child(brush);
        }

        let action = |id: &'static str, key: &str, icon, command: fn() -> EditorCommand| {
            let label = t!(key).into_owned();
            let button = compact::button(Button::new(id))
                .icon(icon)
                .accessibility_label(label.clone())
                .tooltip(label)
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| this.weight_command(command(), cx)));
            secondary_icon_button(button, cx)
        };
        let Some(document) = editor.document() else {
            return row.into_any_element();
        };
        let [object] = editor.workspace_selection() else {
            return row.into_any_element();
        };
        let index = document.object_index();
        let name = index.name(object);
        let scope = if controls.selected == 0 {
            t!("editor.weight_all_points").into_owned()
        } else {
            t!("editor.weight_some_points", count = controls.selected).into_owned()
        };
        let review = |id: &'static str, key: &str, icon, message: String, remove: bool| {
            let bar = cx.weak_entity();
            let target = object.clone();
            let context = crate::authoring::AuthoringContext::capture(editor);
            let selected = selected_ids.clone();
            let label = t!(key).into_owned();
            compact::button(Button::new(id))
                .icon(icon)
                .accessibility_label(label.clone())
                .tooltip(label)
                .disabled(
                    disabled
                        || (remove && editor.edit_target() != zipzi_editor_core::EditTarget::Setup),
                )
                .map(|b| secondary_icon_button(b, cx))
                .dropdown_menu(move |menu, _, _| {
                    let bar = bar.clone();
                    let target = target.clone();
                    let selected = selected.clone();
                    menu.item(
                        PopupMenuItem::new(message.clone()).on_click(move |_, window, cx| {
                            let _ = bar.update(cx, |this, cx| {
                                let Some(owner) = this.owner.upgrade() else {
                                    return;
                                };
                                let e = &owner.read(cx).editor;
                                if context.is_none()
                                    || crate::authoring::AuthoringContext::capture(e) != context
                                    || e.workspace_selection() != std::slice::from_ref(&target)
                                    || e.picking_weight_bones()
                                    || (!remove
                                        && e.bone_weight_controls()
                                            .is_none_or(|c| c.selected_ids() != selected.as_ref()))
                                {
                                    return;
                                }
                                // Restore the invoking canvas after the popup closes so Undo
                                // targets the same viewport even if the toolbar changes.
                                if let Some(canvas) =
                                    owner.read(cx).viewport_surface(this.viewport, cx)
                                {
                                    let focus = canvas.read(cx).focus.clone();
                                    window.defer(cx, move |window, cx| window.focus(&focus, cx));
                                }
                                this.weight_command(
                                    if remove {
                                        EditorCommand::UnbindSkinning
                                    } else {
                                        EditorCommand::AutoBoneWeights
                                    },
                                    cx,
                                )
                            });
                        }),
                    )
                })
        };
        let clean_label = format!("{} · {}", t!("editor.weight_clean"), scope);
        let this = cx.weak_entity();
        let clean = compact::button(Button::new("weight-clean"))
            .icon(IconName::ListFilter)
            .accessibility_label(clean_label.clone())
            .tooltip(clean_label)
            .disabled(disabled)
            .map(|b| secondary_icon_button(b, cx))
            .dropdown_menu(move |mut menu, _, _| {
                for (label, max_influences, threshold) in [
                    (t!("editor.weight_normalize").into_owned(), None, 0.),
                    (t!("editor.weight_cutoff").into_owned(), None, 0.01),
                    (t!("editor.weight_top", count = 2).into_owned(), Some(2), 0.),
                    (t!("editor.weight_top", count = 3).into_owned(), Some(3), 0.),
                    (t!("editor.weight_top", count = 4).into_owned(), Some(4), 0.),
                ] {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let _ = this.update(cx, |bar, cx| {
                            bar.weight_command(
                                EditorCommand::PruneBoneWeights {
                                    max_influences,
                                    threshold,
                                },
                                cx,
                            )
                        });
                    }));
                }
                menu
            });
        let island_label = t!("editor.weight_bind_islands").into_owned();
        let island = compact::button(Button::new("weight-bind-islands"))
            .icon(IconName::Layers)
            .accessibility_label(island_label.clone())
            .tooltip(island_label)
            .disabled(disabled || controls.selected == 0)
            .on_click(cx.listener(|this, _, _, cx| {
                this.weight_command(EditorCommand::StartWeightIslandBinding, cx)
            }));
        let actions = ToolbarGroup::new("weight-binding-actions")
            .label(t!("editor.weight_bind"))
            .gap(compact::rem(1.))
            .content(bind)
            .content(if grid.is_some() {
                div().into_any_element()
            } else {
                secondary_icon_button(island, cx).into_any_element()
            })
            .content(clean)
            .content(review(
                "weight-auto",
                "editor.weight_recompute",
                IconName::WandSparkles,
                t!("editor.weight_auto_confirm", name = name, scope = scope).into_owned(),
                false,
            ))
            .content(review(
                "weight-unbind",
                "editor.weight_unbind",
                IconName::X,
                t!("editor.weight_delete_confirm", name = name).into_owned(),
                true,
            ))
            .content(action(
                "weight-update",
                "editor.weight_update",
                IconName::RefreshCw,
                || EditorCommand::UpdateWeightBindings,
            ));
        row.child(actions).into_any_element()
    }
}
