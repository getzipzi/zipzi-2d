use super::*;
use crate::panels::group_header;
use crate::panels::toolbar::{PanelToolbar, new_object_button};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants};
use gpui_kit::component::{Disableable, Sizable};
use zipzi_core::skeleton::Skin;
use zipzi_core::state::DocumentState;
use zipzi_editor_core::CommandId;

#[derive(Default)]
pub(super) struct SkeletalListPanel {
    pub(super) expanded_skins: std::collections::HashSet<String>,
    pub(super) document: Option<DocumentId>,
}

impl DocumentPanel {
    pub(super) fn constraints_toolbar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_kit::component::menu::DropdownMenu;
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let view = owner.read(cx);
        let disabled = view.modal
            || view.editor.is_busy()
            || dialog
            || view.editor.editing_context() != Some(zipzi_editor_core::EditingContext::Modeling);
        let owner = self.owner.clone();
        PanelToolbar::new("constraints-toolbar")
            .control(
                new_object_button("constraints-create", disabled)
                    .tooltip(t!("skeletal.add_constraint"))
                    .dropdown_menu(move |menu, w, cx| {
                        let menu = compact::menu(menu);
                        let Some(view) = owner.upgrade() else {
                            return menu;
                        };
                        let view = view.read(cx);
                        let Some(context) =
                            crate::authoring::AuthoringContext::capture(&view.editor)
                        else {
                            return menu;
                        };
                        let selection =
                            view.editor.document().unwrap().context().selections.clone();
                        crate::authoring::constraints::constraint_menu(
                            menu,
                            owner.clone(),
                            context,
                            selection,
                            w,
                            cx,
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn skins_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let view = owner.read(cx);
        let command = view.editor.command(CommandId::CreateSkin);
        let disabled = view.modal || dialog || !view.editor.command_state(command).enabled;
        let owner = self.owner.clone();
        PanelToolbar::new("skins-toolbar")
            .action(move |_| {
                new_object_button("skins-create", disabled)
                    .accessibility_label(t!("authoring.new_skin"))
                    .tooltip(t!("authoring.new_skin"))
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| view.run_invocation(command, window, cx));
                    })
            })
            .into_any_element()
    }

    pub(super) fn skeletal_rows(
        &mut self,
        model: &DocumentState,
        selection: &[ObjectRef],
        index: &ObjectIndex,
        document: DocumentId,
        inspected: Option<&ObjectRef>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        if self.kind == PanelKind::Constraints {
            let context = self.owner.upgrade().and_then(|owner| {
                let editor = &owner.read(cx).editor;
                crate::authoring::AuthoringContext::capture(editor).filter(|_| {
                    editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling)
                })
            });
            use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
            use zipzi_core::skeleton::ConstraintKind;
            for (order, id) in model.skeletal_constraint_order().iter().enumerate() {
                let Some(constraint) = model.skeletal_constraint(id) else {
                    continue;
                };
                let object = ObjectRef::new(ObjectKind::RigConstraint, id);
                self.track_object_row(document, &object);
                let selected = inspected == Some(&object);
                let kind_label = crate::properties::constraint_kind_label(&constraint.kind);
                rows.push(
                    group_header::item_style(
                        div().id(SharedString::from(format!("Constraints-{id}"))),
                        selected,
                        false,
                        disabled,
                        cx,
                    )
                    .test_support()
                    .aria_label(constraint.name.clone())
                    .aria_selected(selected)
                    .flex_shrink_0()
                    .child(
                        div()
                            .id(SharedString::from(format!("constraint-type-{id}")))
                            .test_support()
                            .aria_label(kind_label.clone())
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                crate::authoring::constraints::Solver::from(&constraint.kind)
                                    .icon(),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(constraint.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .child(kind_label),
                    )
                    .when(
                        context.is_some()
                            && !matches!(constraint.kind, ConstraintKind::Function { .. }),
                        |row| {
                            let host = self.owner.clone();
                            let key = id.clone();
                            row.child(
                                Button::new(SharedString::from(format!("constraint-sources-{id}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::GitBranch)
                                    .disabled(disabled)
                                    .tooltip(t!("timeline.property_source"))
                                    .dropdown_menu(move |menu, w, cx| {
                                        crate::panels::timeline::source_picker::constraint_sources(
                                            compact::menu(menu),
                                            host.clone(),
                                            &key,
                                            w,
                                            cx,
                                        )
                                    }),
                            )
                        },
                    )
                    .when(
                        matches!(
                            constraint.kind,
                            ConstraintKind::Slider { .. } | ConstraintKind::Function { .. }
                        ),
                        |row| {
                            let owner = self.owner.clone();
                            let key = id.clone();
                            row.child(
                                Button::new(SharedString::from(format!("constraint-assets-{id}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Link)
                                    .tooltip(t!("editor.asset_outgoing"))
                                    .dropdown_menu(move |menu, _, cx| {
                                        let mut menu = compact::menu(menu);
                                        let Some(view) = owner.upgrade() else {
                                            return menu;
                                        };
                                        let Some(doc) = view.read(cx).editor.document() else {
                                            return menu;
                                        };
                                        let refs = doc.references();
                                        let content = refs.assets.content;
                                        let source = zipzi_editor_core::ReferenceNode::Object(
                                            ObjectRef::new(ObjectKind::RigConstraint, &key),
                                        );
                                        for row in refs.outgoing(&source) {
                                            if let Some(asset) = refs.asset(&row.node) {
                                                let owner = owner.clone();
                                                let name = refs.name(&row.node);
                                                let host = zipzi_editor_core::AssetHost::Asset(
                                                    asset.clone(),
                                                );
                                                menu = menu.item(
                                                    PopupMenuItem::new(name.to_owned()).on_click(
                                                        move |_, w, cx| {
                                                            _ = owner.update(cx, |o, cx| {
                                                                if o.modal
                                                                    || o.editor.active_id()
                                                                        != Some(document)
                                                                    || !o.prepare_property_inputs(
                                                                        document, w, cx,
                                                                    )
                                                                    || o.editor
                                                                        .document()
                                                                        .is_none_or(|d| {
                                                                            d.asset_index().content
                                                                                != content
                                                                        })
                                                                {
                                                                    return;
                                                                }
                                                                let result = o
                                                                    .editor
                                                                    .follow_asset(document, &host);
                                                                if result.is_ok() {
                                                                    o.show_panel(
                                                                        PanelKind::FunctionEditor,
                                                                        w,
                                                                        cx,
                                                                    );
                                                                }
                                                                o.complete_edit(result, cx);
                                                            });
                                                        },
                                                    ),
                                                );
                                            }
                                        }
                                        menu
                                    }),
                            )
                        },
                    )
                    .when_some(context.filter(|_| !disabled), |row, context| {
                        let owner = self.owner.clone();
                        let key = id.clone();
                        let row = crate::authoring::constraints::management::order_row(
                            row,
                            self.owner.clone(),
                            context,
                            id,
                            &constraint.name,
                            order,
                        );
                        row.child(
                            Button::new(SharedString::from(format!("delete-constraint-{id}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Trash)
                                .tooltip(t!("skeletal.delete_constraint"))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    _ = owner.update(cx, |view, cx| {
                                        view.delete_constraint(context, &key, window, cx)
                                    });
                                }),
                        )
                    })
                    .when(!disabled, |row| {
                        row.on_click(cx.listener(move |this, _, window, cx| {
                            this.run(
                                document,
                                EditorCommand::Navigate(object.clone()),
                                window,
                                cx,
                            )
                        }))
                    })
                    .context_menu(clipboard_menu(
                        self.owner.clone(),
                        document,
                        ObjectRef::new(ObjectKind::RigConstraint, id),
                    ))
                    .into_any_element(),
                );
            }
        } else {
            if self.content.skeletal().document != Some(document) {
                self.content.skeletal_mut().expanded_skins.clear();
                self.content.skeletal_mut().document = Some(document);
            }
            for id in model.skin_order() {
                let Some(skin) = model.skin(id) else { continue };
                let object = ObjectRef::new(ObjectKind::Skin, id);
                self.track_object_row(document, &object);
                let selected = inspected == Some(&object) || selection.contains(&object);
                let expanded = self.content.skeletal().expanded_skins.contains(id);
                rows.push(self.skin_folder(
                    skin,
                    document,
                    selected,
                    model.skin_settings().default_skin_id.as_ref() == Some(id),
                    disabled,
                    cx,
                ));
                if !expanded {
                    continue;
                }
                for entry in &skin.entries {
                    let kind = if model.mesh(&entry.target_id).is_some() {
                        ObjectKind::Mesh
                    } else {
                        ObjectKind::ControlShape
                    };
                    let target = ObjectRef::new(kind, &entry.target_id);
                    let slot = ObjectRef::new(ObjectKind::Slot, &entry.slot_id);
                    let key = ObjectRef::new(ObjectKind::Placeholder, &entry.placeholder_id);
                    let mapping = format!("{} / {}", index.name(&slot), index.name(&key));
                    let name = index.name(&target).to_owned();
                    let hint = format!("{mapping} → {name} · {}", t!("skeletal.locate_content"));
                    self.row_sequence += 1;
                    rows.push(
                        Button::new(SharedString::from(format!("skin-mapping-{id}-{}", key.id)))
                            .ghost()
                            .xsmall()
                            .rounded(ButtonRounded::None)
                            .h(compact::rem(compact::ROW))
                            .w_full()
                            .min_w_0()
                            .justify_start()
                            .gap(compact::rem(compact::GAP))
                            .pl(group_header::left_padding(1))
                            .pr(compact::rem(compact::PADDING))
                            .disabled(disabled)
                            .accessibility_label(hint.clone())
                            .tooltip(hint)
                            .child(div().flex_1().min_w_0().truncate().child(mapping))
                            .child(
                                div()
                                    .min_w_0()
                                    .max_w(relative(0.5))
                                    .truncate()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(name),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run(
                                    document,
                                    EditorCommand::Navigate(target.clone()),
                                    window,
                                    cx,
                                )
                            }))
                            .into_any_element(),
                    );
                }
            }
        }
        if rows.is_empty() {
            rows.push(div().p_3().child(t!("editor.no_items")).into_any_element());
        }
        rows
    }
    fn skin_folder(
        &self,
        skin: &Skin,
        document: DocumentId,
        selected: bool,
        is_default: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = &skin.id;
        let has_entries = !skin.entries.is_empty();
        let expanded = has_entries && self.content.skeletal().expanded_skins.contains(id);
        let object = ObjectRef::new(ObjectKind::Skin, id);
        let menu = clipboard_menu(self.owner.clone(), document, object.clone());
        let fold_id = id.clone();
        group_header::row_style(
            div().id(SharedString::from(format!("skin-folder-{id}"))),
            0,
            cx,
        )
        .role(gpui::Role::Group)
        .aria_label(skin.name.clone())
        .aria_expanded(expanded)
        .aria_selected(selected)
        .when(selected, |row| row.bg(cx.theme().primary.opacity(0.15)))
        .child(
            Button::new(SharedString::from(format!("skin-fold-{id}")))
                .rounded(ButtonRounded::None)
                .icon(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .ghost()
                .xsmall()
                .h_full()
                .disabled(disabled || !has_entries)
                .accessibility_label(skin.name.clone())
                .on_click(cx.listener(move |panel, _, _, cx| {
                    if !panel.content.skeletal_mut().expanded_skins.remove(&fold_id) {
                        panel
                            .content
                            .skeletal_mut()
                            .expanded_skins
                            .insert(fold_id.clone());
                    }
                    cx.notify();
                })),
        )
        .child(
            Button::new(SharedString::from(format!("Skins-{id}")))
                .rounded(ButtonRounded::None)
                .ghost()
                .xsmall()
                .h_full()
                .flex_1()
                .min_w_0()
                .justify_start()
                .icon(IconName::Folder)
                .accessibility_label(skin.name.clone())
                .disabled(disabled)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(skin.name.clone()),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if has_entries
                        && this
                            .content
                            .skeletal_mut()
                            .expanded_skins
                            .insert(object.id.clone())
                    {
                        cx.notify();
                    }
                    this.select_panel_row(document, &object, event.modifiers(), window, cx)
                })),
        )
        .when(is_default, |row| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("skeletal.default_skin")),
            )
        })
        .context_menu(menu)
        .into_any_element()
    }
}
