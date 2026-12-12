//! Authoring identities and presented Pose values share one navigable list.
use super::*;
use crate::{
    authoring::{AuthoringContext, business},
    panels::toolbar::PanelToolbar,
    ui::compact,
};
use gpui_kit::{
    assets::IconName,
    component::{
        button::ButtonRounded,
        menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    },
};
use zipzi_editor_core::{BusinessAction as A, ObjectKind as K, ObjectRef as R};
#[derive(Clone)]
struct Row {
    object: R,
    parent: Option<R>,
    title: String,
    depth: usize,
    children: bool,
    value: Option<(String, String)>,
}
impl AnimationPanel {
    pub(crate) fn business_movement_object(&self) -> Option<R> {
        self.content.pose().focus.clone()
    }
    pub(super) fn pose_toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut toolbar = PanelToolbar::new("pose-toolbar");
        let Some(owner) = self.owner.upgrade() else {
            return toolbar.into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let view = owner.read(cx);
        let disabled =
            view.modal || view.editor.is_busy() || dialog || view.editor.active_id().is_none();
        let document = view.editor.active_id();
        let owner = self.owner.clone();
        toolbar = toolbar.control(
            super::super::toolbar::new_object_button("pose-create", disabled).dropdown_menu(
                move |menu, window, cx| {
                    let mut menu = compact::menu(menu);
                    let Some(owner) = owner.upgrade() else {
                        return menu;
                    };
                    if window.has_active_dialog(cx)
                        || !owner.update(cx, |view, cx| {
                            !view.modal
                                && !view.editor.is_busy()
                                && document.is_some_and(|document| {
                                    view.editor.active_id() == Some(document)
                                        && view.prepare_property_inputs(document, window, cx)
                                })
                        })
                    {
                        return menu;
                    }
                    let view = owner.read(cx);
                    let Some(context) = AuthoringContext::capture(&view.editor) else {
                        return menu;
                    };
                    let selected = view.editor.active_inspection().and_then(|i| i.object());
                    for kind in [K::PoseGroup, K::PoseEntry, K::PoseLink] {
                        let action = A::Create(kind, selected.clone());
                        let Some(availability) = business::availability(&view.editor, &action)
                        else {
                            continue;
                        };
                        let reason = availability.reason;
                        let owner = owner.downgrade();
                        menu =
                            menu.item(PopupMenuItem::new(business::create_label(kind)).on_click(
                                move |_, window, cx| {
                                    let _ = owner.update(cx, |view, cx| {
                                        if !view.authoring_menu_feedback(
                                            context,
                                            reason.as_deref(),
                                            window,
                                            cx,
                                        ) {
                                            view.run_business_action(
                                                context,
                                                action.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                },
                            ));
                    }
                    menu
                },
            ),
        );
        toolbar.into_any_element()
    }
    pub(super) fn render_pose_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = window.has_active_dialog(cx);
        let view = owner.read(cx);
        let Some(document) = view.editor.active_id() else {
            return Empty.into_any_element();
        };
        let Some(doc) = view.editor.document() else {
            return Empty.into_any_element();
        };
        let Some(pose) = doc.pose_definition() else {
            return div()
                .id("AnimationPose")
                .test_support()
                .size_full()
                .child(
                    div()
                        .id("animation-pose-empty")
                        .test_support()
                        .p_2()
                        .child(t!("workspace.no_pose")),
                )
                .into_any_element();
        };
        let selected = view.editor.active_inspection().and_then(|i| i.object());
        let context = AuthoringContext::capture(&view.editor);
        let disabled = view.modal || dialog || view.editor.is_busy();
        let mut rows = vec![Row {
            object: R::new(K::Pose, &pose.id),
            parent: None,
            title: t!("properties.type_Pose").into_owned(),
            depth: 0,
            children: false,
            value: None,
        }];
        let snapshot = view.displayed_animation();
        let value = |reference: &zipzi_core::document::PosePartRef| match reference {
            zipzi_core::document::PosePartRef::Resolved { part_id } => snapshot
                .and_then(|s| s.part_opacities.get(part_id))
                .map_or_else(|| "—".into(), |v| format!("{v:.4}")),
            _ => "—".into(),
        };
        let reveal = self
            .location
            .as_ref()
            .is_some_and(|(id, _)| *id == document);
        if let Some((_, object)) = self.location.take().filter(|(id, _)| *id == document) {
            for group in &pose.groups {
                if group.id == object.id
                    || group.entries.iter().any(|e| {
                        e.id == object.id || e.links.iter().flatten().any(|l| l.id == object.id)
                    })
                {
                    self.content.pose_mut().collapsed.remove(&group.id);
                    for entry in &group.entries {
                        if entry.id == object.id
                            || entry.links.iter().flatten().any(|l| l.id == object.id)
                        {
                            self.content.pose_mut().collapsed.remove(&entry.id);
                        }
                    }
                }
            }
            self.content.pose_mut().focus = Some(object);
        }
        for (i, group) in pose.groups.iter().enumerate() {
            let group_ref = R::new(K::PoseGroup, &group.id);
            rows.push(Row {
                object: group_ref.clone(),
                parent: Some(rows[0].object.clone()),
                title: if group.name.is_empty() {
                    t!("workspace.pose_group", index = i + 1).into_owned()
                } else {
                    group.name.clone()
                },
                depth: 0,
                children: true,
                value: None,
            });
            if self.content.pose().collapsed.contains(&group.id) {
                continue;
            }
            for entry in &group.entries {
                let object = R::new(K::PoseEntry, &entry.id);
                rows.push(Row {
                    object: object.clone(),
                    parent: Some(group_ref.clone()),
                    title: crate::properties::part_name(doc, &entry.part),
                    depth: 1,
                    children: entry.links.as_ref().is_some_and(|ls| !ls.is_empty()),
                    value: Some((entry.id.clone(), value(&entry.part))),
                });
                if self.content.pose().collapsed.contains(&entry.id) {
                    continue;
                }
                for link in entry.links.iter().flatten() {
                    rows.push(Row {
                        object: R::new(K::PoseLink, &link.id),
                        parent: Some(object.clone()),
                        title: t!(
                            "workspace.pose_link",
                            part = crate::properties::part_name(doc, &link.target)
                        )
                        .into_owned(),
                        depth: 2,
                        children: false,
                        value: Some((link.id.clone(), value(&link.target))),
                    });
                }
            }
        }
        let focused = self
            .content
            .pose()
            .focus
            .as_ref()
            .or(selected.as_ref())
            .and_then(|o| rows.iter().position(|r| &r.object == o));
        if let Some(i) = focused.filter(|_| reveal) {
            self.content
                .pose()
                .scroll
                .scroll_to_item(i, ScrollStrategy::Top);
        }
        let selected_rows: std::collections::HashSet<_> =
            view.editor.workspace_selection().iter().cloned().collect();
        let visible: std::sync::Arc<[_]> = rows
            .iter()
            .filter(|r| r.object.kind.is_library_object())
            .map(|r| r.object.clone())
            .collect();
        let click_rows = visible.clone();
        let choices = rows.clone();
        let owner = self.owner.clone();
        let focus = self.focus.clone();
        let collapsed = self.content.pose().collapsed.clone();
        div()
            .id("AnimationPose")
            .test_support()
            .size_full()
            .track_focus(&self.focus)
            .key_context("ZipziDocument ZipziPalette")
            .flex()
            .flex_col()
            .text_size(compact::rem(compact::BODY))
            .child(
                div()
                    .id("animation-pose-fade")
                    .test_support()
                    .aria_label(pose.fade_in.map_or_else(
                        || t!("workspace.resource_default").into_owned(),
                        |f| format!("{f:.3} s"),
                    ))
                    .px_2()
                    .child(format!(
                        "{} · {}",
                        t!("workspace.pose_fade"),
                        pose.fade_in.map_or_else(
                            || t!("workspace.resource_default").into_owned(),
                            |f| format!("{f:.3} s")
                        )
                    )),
            )
            .child(
                uniform_list(
                    "pose-rows",
                    rows.len(),
                    cx.processor(move |panel, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let row = &rows[i];
                                let object = row.object.clone();
                                let row_owner = owner.clone();
                                let row_focus = focus.clone();
                                let fold = object.id.clone();
                                let highlighted = selected.as_ref() == Some(&object)
                                    || selected_rows.contains(&object);
                                let visible = click_rows.clone();
                                div()
                                    .id(SharedString::from(format!("pose-row-{}", object.id)))
                                    .test_support()
                                    .role(Role::TreeItem)
                                    .aria_label(row.title.clone())
                                    .aria_selected(highlighted)
                                    .rounded_none()
                                    .h(compact::rem(compact::ROW))
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .pl(compact::rem(row.depth as f32 * 12. + 4.))
                                    .when(highlighted, |r| r.bg(cx.theme().secondary))
                                    .when(!row.children, |r| {
                                        r.child(div().w(compact::rem(22.)).flex_shrink_0())
                                    })
                                    .when(row.children, |r| {
                                        r.child(
                                            Button::new(SharedString::from(format!(
                                                "pose-fold-{}",
                                                object.id
                                            )))
                                            .rounded(ButtonRounded::None)
                                            .ghost()
                                            .icon(if collapsed.contains(&object.id) {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .disabled(disabled)
                                            .on_click(cx.listener(move |panel, _, _, cx| {
                                                if !panel.content.pose_mut().collapsed.remove(&fold)
                                                {
                                                    panel
                                                        .content
                                                        .pose_mut()
                                                        .collapsed
                                                        .insert(fold.clone());
                                                }
                                                cx.notify();
                                            })),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_ellipsis()
                                            .overflow_hidden()
                                            .child(row.title.clone()),
                                    )
                                    .when_some(row.value.clone(), |r, (id, value)| {
                                        r.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "animation-pose-part-{id}"
                                                )))
                                                .test_support()
                                                .aria_label(value.clone())
                                                .pr_2()
                                                .child(value),
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(
                                            move |panel, event: &MouseDownEvent, window, cx| {
                                                if !disabled {
                                                    panel.content.pose_mut().focus =
                                                        Some(object.clone());
                                                    if let Some(context) = context {
                                                        let _ = row_owner.update(cx, |v, cx| {
                                                            if AuthoringContext::capture(&v.editor)
                                                                == Some(context)
                                                                && v.prepare_property_inputs(
                                                                    document, window, cx,
                                                                )
                                                            {
                                                                window.focus(&row_focus, cx);
                                                                let result = resources::select_rows(
                                                                    &mut v.editor,
                                                                    document,
                                                                    &object,
                                                                    event.modifiers,
                                                                    &visible,
                                                                    None,
                                                                );
                                                                v.complete_edit(result, cx);
                                                            }
                                                        });
                                                    }
                                                }
                                            },
                                        ),
                                    )
                                    .context_menu(business::menu(
                                        panel.owner.clone(),
                                        row.object.clone(),
                                    ))
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.content.pose().scroll)
                .flex_1()
                .min_h_0()
                .map(|list| compact::scroll_frame(list, &self.content.pose().scroll)),
            )
            .on_key_down(cx.listener(move |panel, event: &KeyDownEvent, window, cx| {
                if disabled || !panel.focus.is_focused(window) || choices.is_empty() {
                    return;
                }
                let at = panel
                    .content
                    .pose()
                    .focus
                    .as_ref()
                    .and_then(|o| choices.iter().position(|r| &r.object == o))
                    .or(focused)
                    .unwrap_or(0);
                let next = match event.keystroke.key.as_str() {
                    "down" => (at + 1).min(choices.len() - 1),
                    "up" => at.saturating_sub(1),
                    "enter" => at,
                    "left" => {
                        let r = &choices[at];
                        if r.children && !panel.content.pose().collapsed.contains(&r.object.id) {
                            panel
                                .content
                                .pose_mut()
                                .collapsed
                                .insert(r.object.id.clone());
                            at
                        } else {
                            r.parent
                                .as_ref()
                                .and_then(|p| choices.iter().position(|r| &r.object == p))
                                .unwrap_or(at)
                        }
                    }
                    "right" => {
                        panel
                            .content
                            .pose_mut()
                            .collapsed
                            .remove(&choices[at].object.id);
                        at
                    }
                    _ => return,
                };
                panel
                    .content
                    .pose()
                    .scroll
                    .scroll_to_item(next, ScrollStrategy::Nearest);
                let object = choices[next].object.clone();
                panel.content.pose_mut().focus = Some(object.clone());
                let owner = panel.owner.clone();
                if let Some(context) = context {
                    let _ = owner.update(cx, |v, cx| {
                        if AuthoringContext::capture(&v.editor) == Some(context)
                            && v.prepare_property_inputs(document, window, cx)
                        {
                            let result = resources::select_rows(
                                &mut v.editor,
                                document,
                                &object,
                                event.keystroke.modifiers,
                                &visible,
                                None,
                            );
                            v.complete_edit(result, cx);
                        }
                    });
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .into_any_element()
    }
}
