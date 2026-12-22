//! The catalog and the editable lists share one dock, selection and search.
mod details;
use super::*;
use crate::ui::compact;
use AssetKind::*;
use gpui_kit::{assets::IconName, base::StyledExt as _, component::Icon};
use std::collections::{HashMap, HashSet};
use zipzi_core::state::ContentId;
use zipzi_editor_core::{
    AssetHost, AssetIndex, AssetKey, AssetRow, CommandId, DefinitionEdit, DocumentId,
    ObjectKind as K, ObjectRef,
};

type Revision = (DocumentId, ContentId);
const SECTIONS: [(Option<AssetKind>, &str); 6] = [
    (None, "assets-all"),
    (Some(Motions), "assets-motions"),
    (Some(Expressions), "assets-expressions"),
    (Some(Functions), "assets-functions"),
    (Some(Physics), "assets-physics"),
    (Some(Pose), "assets-pose"),
];
fn section_label(kind: Option<AssetKind>) -> String {
    match kind {
        None => t!("editor.asset_all"),
        Some(Motions) => t!("timeline.motions"),
        Some(Expressions) => t!("editor.expressions"),
        Some(Functions) => t!("timeline.definitions"),
        Some(Physics) => t!("editor.physics"),
        Some(Pose) => t!("editor.pose"),
    }
    .into_owned()
}
fn icon(kind: Option<AssetKind>) -> IconName {
    match kind {
        None => IconName::Grid2x2,
        Some(Motions) => IconName::Film,
        Some(Expressions) => IconName::Shapes,
        Some(Functions) => IconName::GitBranch,
        Some(Physics) => IconName::SlidersHorizontal,
        Some(Pose) => IconName::Layers,
    }
}
#[derive(Default)]
pub(super) struct Browse {
    pub(super) section: Option<AssetKind>,
    collapsed: HashSet<AssetKind>,
    focused: HashMap<DocumentId, AssetKey>,
    detail: Option<AssetKey>,
    page: usize,
    referenced: Option<bool>,
    scroll: UniformListScrollHandle,
    revision: Option<Revision>,
    previous: Option<FocusHandle>,
    other_layout: Option<(Option<AssetKind>, String)>,
}
impl Browse {
    pub(super) fn reset_page(&mut self) {
        self.page = 0;
        self.detail = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}
impl AnimationPanel {
    pub(crate) fn switch_layout(
        &mut self,
        layout: zipzi_editor_core::LayoutTemplate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = &mut self.content.browse;
        let (section, filter) = view
            .other_layout
            .replace((view.section, self.search.read(cx).value().to_string()))
            .unwrap_or_else(|| {
                (
                    (layout == zipzi_editor_core::LayoutTemplate::Animation).then_some(Motions),
                    String::new(),
                )
            });
        self.choose_section(section, w, cx);
        self.search.update(cx, |s, cx| s.set_value(filter, w, cx));
    }
    pub(crate) fn choose_section(
        &mut self,
        section: Option<AssetKind>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = &mut self.content.browse;
        view.section = section;
        view.referenced = None;
        view.reset_page();
        if let Some(kind) = section {
            view.collapsed.remove(&kind);
        }
        if !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", w, cx));
        }
        cx.notify();
    }
    pub(crate) fn search_active(&self, w: &Window, cx: &App) -> bool {
        self.search.focus_handle(cx).is_focused(w)
            || (self.focus.is_focused(w) && !self.search.read(cx).value().is_empty())
    }
    pub(crate) fn cancel_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let previous = self.content.browse.previous.take();
        self.search.update(cx, |s, cx| s.set_value("", w, cx));
        w.focus(previous.as_ref().unwrap_or(&self.focus), cx);
        cx.notify();
    }
    pub(crate) fn focus_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.content.browse.previous = w.focused(cx);
        self.choose_section(None, w, cx);
        w.focus(&self.search.focus_handle(cx), cx);
    }
    pub(crate) fn management_section(&self, cx: &App) -> Option<AssetKind> {
        if self.search.read(cx).value().trim().is_empty()
            && self.content.browse.referenced.is_none()
        {
            self.content
                .browse
                .section
                .filter(|k| matches!(k, Motions | Expressions | Physics))
        } else {
            None
        }
    }

    fn open(
        &mut self,
        revision: Revision,
        host: AssetHost,
        follow: Option<&str>,
        play: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, content) = revision;
        if w.has_active_dialog(cx) {
            return;
        }
        _ = self.owner.update(cx, |o, cx| {
            let token = o.editor.editing_context_token();
            if o.modal
                || o.editor.is_busy()
                || o.editor.active_id() != Some(id)
                || !o.prepare_property_inputs(id, w, cx)
                || o.editor.editing_context_token() != token
                || o.editor
                    .document()
                    .is_none_or(|d| d.asset_index().content != content)
            {
                return;
            }
            w.focus(&self.focus, cx);
            let panel = match &host {
                AssetHost::Asset(AssetKey::Physics(_)) => PanelKind::Properties,
                AssetHost::Asset(AssetKey::Pose(_)) => o
                    .editor
                    .panel_for_command(CommandId::Pose)
                    .unwrap_or(PanelKind::Pose),
                AssetHost::Constraint(_) => PanelKind::Constraints,
                AssetHost::Object(object) => match object.kind {
                    K::Parameter => PanelKind::Parameters,
                    K::Attachment | K::Texture
                        if o.editor.workspace() == zipzi_editor_core::LayoutTemplate::Modeling =>
                    {
                        PanelKind::Resources
                    }
                    _ => PanelKind::Properties,
                },
                _ => PanelKind::FunctionEditor,
            };
            let result = if let Some(call) = follow {
                o.editor
                    .follow_asset_at(id, &host, (!call.is_empty()).then_some(call))
            } else if let AssetHost::Asset(key) = &host {
                self.content.browse.focused.insert(id, key.clone());
                if let AssetKey::Motion(m) = key {
                    if o.editor
                        .document()
                        .and_then(|d| d.asset_index().find(key).map(|r| !r.playable))
                        == Some(true)
                    {
                        let result = o.show_object_properties(
                            id,
                            ObjectRef::new(K::Motion, &m.clip_id),
                            w,
                            cx,
                        );
                        return o.complete_edit(result, cx);
                    }
                    if play
                        || o.editor
                            .animation()
                            .is_none_or(|a| a.motion.as_ref() != Some(m))
                    {
                        o.presentation.animation_anchor = None;
                    }
                }
                if play {
                    o.editor.open_asset(id, key)
                } else {
                    o.editor.inspect_asset(id, key)
                }
            } else {
                return;
            };
            let start = play && result.is_ok();
            if result.is_ok() {
                o.show_panel(panel, w, cx);
                if let AssetHost::Object(object) = &host {
                    o.reveal_visible_object(id, object, w, cx);
                }
                if let AssetHost::Constraint(key) = &host {
                    o.reveal_visible_object(id, &ObjectRef::new(K::RigConstraint, key), w, cx);
                }
                if panel == PanelKind::AnimationPose
                    && let AssetHost::Asset(AssetKey::Pose(group)) = &host
                    && let Some(dock) = &o.dock
                {
                    dock.animation_inspectors[&PanelKind::AnimationPose].update(cx, |p, cx| {
                        p.locate_object(id, &ObjectRef::new(K::PoseGroup, group), w, cx)
                    });
                }
            }
            o.complete_edit(result, cx);
            if start {
                o.run_command(CommandId::PlayPause, w, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn links_button(
        &self,
        id: DocumentId,
        content: ContentId,
        key: AssetKey,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        compact::header_button(Button::new(("asset-relations", index)))
            .ghost()
            .icon(IconName::Link)
            .tooltip(t!("editor.asset_uses"))
            .accessibility_label(t!("editor.asset_uses").into_owned())
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if this.content.browse.revision != Some((id, content)) {
                    return;
                }
                this.choose_section(None, w, cx);
                this.content.browse.collapsed.remove(&key.kind());
                this.content.browse.detail = Some(key.clone());
            }))
            .into_any_element()
    }
    pub(super) fn preview_button(
        &self,
        id: DocumentId,
        expression: String,
        active: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let revision = self.content.browse.revision;
        let label = if active {
            t!("editor.asset_stop")
        } else {
            t!("editor.asset_preview")
        };
        compact::header_button(Button::new(SharedString::from(format!(
            "asset-preview-{expression}"
        ))))
        .ghost()
        .disabled(disabled)
        .icon(if active {
            IconName::Eye
        } else {
            IconName::EyeOff
        })
        .accessibility_label(label.clone().into_owned())
        .tooltip(label)
        .on_click(cx.listener(move |this, _, w, cx| {
            cx.stop_propagation();
            _ = this.owner.update(cx, |o, cx| {
                if o.modal
                    || o.editor.active_id() != Some(id)
                    || !o.prepare_property_inputs(id, w, cx)
                    || o.editor
                        .document()
                        .is_none_or(|d| Some((id, d.asset_index().content)) != revision)
                {
                    return;
                }
                let result = if active {
                    o.editor.remove_preview_expression(id, &expression)
                } else {
                    o.editor.select_expression(id, expression.clone())
                };
                o.complete_edit(result, cx);
            });
        }))
        .into_any_element()
    }

    pub(super) fn browser(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let management = self.management_section(cx);
        let dialog = w.has_active_dialog(cx);
        let state = owner.read(cx);
        let Some((id, doc)) = state.editor.active_id().zip(state.editor.document()) else {
            return div().p_2().child(t!("editor.welcome")).into_any_element();
        };
        let index = doc.asset_index();
        let revision = (id, index.content);
        let view = &mut self.content.browse;
        if view.revision != Some(revision) {
            view.revision = Some(revision);
            view.reset_page();
            view.focused
                .retain(|k, _| state.editor.documents().iter().any(|d| d.id == *k));
        }
        let section = view.section;
        let mut controls = div().flex().items_center().flex_shrink_0().flex_wrap();
        for (kind, key) in SECTIONS {
            let label = section_label(kind);
            controls = controls.child(
                compact::header_button(Button::new(key))
                    .ghost()
                    .icon(icon(kind))
                    .when(kind == section, |b| b.bg(cx.theme().primary.opacity(0.18)))
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .on_click(cx.listener(move |this, _, w, cx| this.choose_section(kind, w, cx))),
            );
        }
        if section.is_none() {
            use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
            let owner = self.owner.clone();
            let panel = cx.weak_entity();
            let token = state.editor.editing_context_token();
            let disabled =
                state.modal || state.editor.is_busy() || dialog || state.editor.read_only_preview();
            controls = controls.child(
                crate::panels::toolbar::new_object_button("assets-create", disabled)
                    .ghost()
                    .dropdown_menu(move |menu, _, cx| {
                        let mut menu = compact::menu(menu);
                        let Some(view) = owner.upgrade() else {
                            return menu;
                        };
                        let editor = &view.read(cx).editor;
                        for command in [
                            CommandId::CreateMotion,
                            CommandId::CreateMotionGroup,
                            CommandId::CreateExpression,
                            CommandId::CreatePhysicsGroup,
                            CommandId::CreatePoseGroup,
                        ] {
                            let owner = owner.clone();
                            menu = menu.item(
                                PopupMenuItem::new(t!(command.spec().label).into_owned())
                                    .disabled(!editor.command_available(editor.command(command)))
                                    .on_click(move |_, w, cx| {
                                        _ = owner.update(cx, |o, cx| {
                                            if o.editor.editing_context_token() == token
                                                && o.editor.active_id() == Some(id)
                                                && o.editor.document().is_some_and(|d| {
                                                    d.asset_index().content == revision.1
                                                })
                                            {
                                                o.run_command(command, w, cx);
                                            }
                                        });
                                    }),
                            );
                        }
                        let panel = panel.clone();
                        menu.item(
                            PopupMenuItem::new(t!("editor.asset_create_function").into_owned())
                                .on_click(move |_, w, cx| {
                                    _ = panel.update(cx, |p, cx| {
                                        p.edit_definition(
                                            revision,
                                            DefinitionEdit::Create,
                                            String::new(),
                                            w,
                                            cx,
                                        )
                                    });
                                }),
                        )
                    }),
            );
        }
        if section == Some(Motions) {
            let filter = view.referenced;
            controls = controls.child(
                compact::header_button(Button::new("asset-reference-filter"))
                    .ghost()
                    .icon(match filter {
                        None => IconName::ListTodo,
                        Some(true) => IconName::Link,
                        Some(false) => IconName::Film,
                    })
                    .tooltip(match filter {
                        None => t!("timeline.motion_entries"),
                        Some(false) => t!("timeline.motion_references"),
                        Some(true) => t!("editor.asset_all"),
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.content.browse.referenced = match filter {
                            None => Some(false),
                            Some(false) => Some(true),
                            Some(true) => None,
                        };
                        this.content.browse.reset_page();
                        cx.notify();
                    })),
            );
        }
        if section == Some(Functions) {
            controls = controls.child(
                compact::header_button(Button::new("asset-function-create"))
                    .ghost()
                    .icon(IconName::Plus)
                    .tooltip(t!("editor.asset_create_function"))
                    .disabled(state.editor.read_only_preview())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.edit_definition(revision, DefinitionEdit::Create, String::new(), w, cx)
                    })),
            );
        }
        if section == Some(Pose) {
            controls = controls.child(
                compact::header_button(Button::new("asset-pose-manage"))
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .tooltip(t!("editor.pose"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        _ = this.owner.update(cx, |o, cx| {
                            o.show_panel(
                                o.editor
                                    .panel_for_command(CommandId::Pose)
                                    .unwrap_or(PanelKind::Pose),
                                w,
                                cx,
                            )
                        });
                    })),
            );
        }
        let mut body = div()
            .id("workspace-assets")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(compact::rem(compact::BODY))
            .child(controls);
        if let Some(kind) = management {
            let toolbar = self.render_header_toolbar(w, cx);
            let list = if kind == Physics {
                self.render_physics_list(w, cx)
            } else {
                self.render_resources(w, cx)
            };
            return body
                .child(toolbar)
                .child(div().min_h_0().flex_1().child(list))
                .into_any_element();
        }
        let needle = self.search.read(cx).value().trim().to_lowercase();
        if matches!(section, Some(Motions | Expressions | Physics)) {
            body = body.child(
                compact::button(Button::new("asset-filter-reset"))
                    .ghost()
                    .label(t!("editor.asset_filter"))
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.choose_section(section, w, cx)),
                    ),
            );
        }
        let related = if needle.is_empty() {
            HashSet::new()
        } else {
            index.used_by(&needle)
        };
        let active = state.editor.active_asset();
        let disabled = state.modal || state.editor.is_busy() || dialog;
        let preview = state
            .displayed_animation()
            .map(|f| f.active_expressions.clone())
            .unwrap_or_default();
        let mut rows = vec![];
        let mut last = None;
        let mut selected = None;
        let mut detail = None;
        let mut shown = false;
        for (i, row) in index.rows.iter().enumerate() {
            let kind = row.key.kind();
            if section.is_some_and(|s| s != kind) {
                continue;
            }
            if let Some(referenced) = view.referenced
                && row
                    .definition
                    .as_ref()
                    .and_then(|d| index.direct_count(d))
                    .map(|n| n > 0)
                    != Some(referenced)
            {
                continue;
            }
            if !needle.is_empty()
                && !matches_search(row, &needle, &related)
                && !index.relations(&row.key).iter().any(|(o, name, _)| {
                    name.to_lowercase().contains(&needle) || o.id.to_lowercase().contains(&needle)
                })
            {
                continue;
            }
            if last != Some(kind) {
                if section.is_none() {
                    rows.push((true, i));
                }
                last = Some(kind);
            }
            if section.is_none() && view.collapsed.contains(&kind) && needle.is_empty() {
                continue;
            }
            if view.focused.get(&id) == Some(&row.key) {
                selected = Some(row.key.clone());
            }
            if view.detail.as_ref() == Some(&row.key) {
                detail = Some(i);
            }
            shown |= active.as_ref() == Some(&row.key);
            rows.push((false, i));
        }
        if detail.is_none() {
            view.detail = None;
        }
        // Keep result positions fixed while the first click of a double click opens a tab.
        let current = if !shown {
            active.clone().filter(|key| index.find(key).is_some())
        } else {
            None
        };
        let reveal = current.map(|key| {
            compact::button(Button::new("assets-current"))
                .ghost()
                .label(t!("editor.asset_current"))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.choose_section(None, w, cx);
                    this.content.browse.collapsed.clear();
                    this.content.browse.focused.insert(id, key.clone());
                    if let Some(host) = this.owner.upgrade()
                        && let Some(doc) = host.read(cx).editor.document()
                    {
                        let index = doc.asset_index();
                        let mut count = 0;
                        let mut last = None;
                        for row in &index.rows {
                            if last != Some(row.key.kind()) {
                                count += 1;
                                last = Some(row.key.kind());
                            }
                            if row.key == key {
                                this.content
                                    .browse
                                    .scroll
                                    .scroll_to_item(count, ScrollStrategy::Center);
                                break;
                            }
                            count += 1;
                        }
                    }
                }))
        });
        if rows.is_empty() {
            let empty = index.rows.is_empty() && needle.is_empty();
            return body
                .children(reveal)
                .child(div().p_2().child(if empty {
                    t!("editor.asset_none")
                } else {
                    t!("editor.asset_empty")
                }))
                .when(empty, |b| {
                    b.child(
                        compact::button(Button::new("assets-parameters"))
                            .ghost()
                            .label(t!("editor.parameters"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                _ = this
                                    .owner
                                    .update(cx, |o, cx| o.show_panel(PanelKind::Parameters, w, cx));
                            })),
                    )
                })
                .into_any_element();
        }
        let scroll = view.scroll.clone();
        let keys: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(pos, (header, i))| (!header).then_some((pos, *i)))
            .collect();
        let keyboard = index.clone();
        let entries = index.clone();
        body = body.on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
            if !this.focus.is_focused(w) {
                return;
            }
            let key = event.keystroke.key.as_str();
            if matches!(key, "down" | "up") && !keys.is_empty() {
                let current = keys
                    .iter()
                    .position(|(_, i)| Some(&keyboard.rows[*i].key) == selected.as_ref());
                let next = if key == "down" {
                    current.map_or(0, |n| (n + 1).min(keys.len() - 1))
                } else {
                    current.map_or(keys.len() - 1, |n| n.saturating_sub(1))
                };
                let (pos, i) = keys[next];
                let view = &mut this.content.browse;
                view.focused.insert(id, keyboard.rows[i].key.clone());
                view.scroll.scroll_to_item(pos, ScrollStrategy::Top);
                cx.stop_propagation();
                cx.notify();
            }
            if key == "enter"
                && let Some(key) = &selected
            {
                this.open(revision, AssetHost::Asset(key.clone()), None, false, w, cx);
                cx.stop_propagation();
            }
        }));
        let list = uniform_list(
            "asset-catalog",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|ix| {
                        let (header, i) = rows[ix];
                        let item = &entries.rows[i];
                        let kind = item.key.kind();
                        let row = div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .w_full()
                            .h(compact::rem(25.));
                        if header {
                            let closed =
                                this.content.browse.collapsed.contains(&kind) && needle.is_empty();
                            return row
                                .id(("asset-header", i))
                                .font_semibold()
                                .cursor_pointer()
                                .child(
                                    Icon::new(if closed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .small(),
                                )
                                .child(section_label(Some(kind)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.content.browse.collapsed.remove(&kind) {
                                        this.content.browse.collapsed.insert(kind);
                                    }
                                    cx.notify();
                                }))
                                .into_any_element();
                        }
                        let key = item.key.clone();
                        let name = label(item);
                        let hint = if item.warnings.is_empty() {
                            name.clone()
                        } else {
                            format!("{} · {}", name, item.warnings.join(", "))
                        };
                        let play = item.playable;
                        let mut row = row
                            .id(("workbench-asset", i))
                            .test_support()
                            .when(this.content.browse.focused.get(&id) == Some(&key), |row| {
                                row.border_l_2().border_color(cx.theme().primary)
                            })
                            .role(Role::Button)
                            .aria_label(name.clone())
                            .when(active.as_ref() == Some(&key), |r| {
                                r.bg(cx.theme().primary.opacity(0.16))
                            })
                            .hover(|r| r.bg(cx.theme().primary.opacity(0.1)))
                            .cursor_pointer()
                            .when(!item.warnings.is_empty(), |r| {
                                r.child(
                                    Icon::new(IconName::TriangleAlert)
                                        .xsmall()
                                        .text_color(cx.theme().yellow),
                                )
                            })
                            .child(Icon::new(icon(Some(kind))).small())
                            .child(div().min_w_0().flex_1().truncate().child(name))
                            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                                if event.click_count() <= 1 || play && event.click_count() == 2 {
                                    this.open(
                                        revision,
                                        AssetHost::Asset(key.clone()),
                                        None,
                                        event.click_count() == 2,
                                        w,
                                        cx,
                                    )
                                }
                            }));
                        if let AssetKey::Expression(expr) = &item.key {
                            row = row.child(this.preview_button(
                                id,
                                expr.clone(),
                                preview.contains(expr),
                                disabled,
                                cx,
                            ));
                        }
                        if item.definition.is_some() || kind == Physics {
                            let key = item.key.clone();
                            let count = item
                                .definition
                                .as_deref()
                                .and_then(|d| entries.direct_count(d));
                            row = row.child(
                                compact::header_button(Button::new(("asset-uses", i)))
                                    .ghost()
                                    .icon(IconName::Link)
                                    .when_some(count, |b, n| b.label(n.to_string()))
                                    .tooltip(t!("editor.asset_uses"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let view = &mut this.content.browse;
                                        view.page = 0;
                                        view.detail = (view.detail.as_ref() != Some(&key))
                                            .then(|| key.clone());
                                        cx.notify();
                                    })),
                            );
                        }
                        row.into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();
        body = body.child(div().min_h_0().flex_1().child(list));
        body = body.children(reveal);
        if let Some(i) = detail {
            body = body.child(self.asset_details(revision, &index, &index.rows[i], cx));
        }
        body.into_any_element()
    }
}
fn label(row: &AssetRow) -> String {
    if let AssetKey::Motion(_) = &row.key {
        match &row.group {
            Some(group) => format!("{} · {group} #{}", row.name, row.ordinal),
            None => format!("{} · #{}", row.name, row.ordinal),
        }
    } else if row.name.is_empty() {
        t!("workspace.pose_group", index = row.ordinal).into_owned()
    } else {
        row.name.clone()
    }
}
fn matches_search(row: &AssetRow, needle: &str, related: &HashSet<String>) -> bool {
    let matches = |s: &str| s.to_lowercase().contains(needle);
    matches(&row.name)
        || matches(&section_label(Some(row.key.kind())))
        || row.group.as_deref().is_some_and(matches)
        || row
            .definition
            .as_ref()
            .is_some_and(|d| matches(d) || related.contains(d))
        || match &row.key {
            AssetKey::Motion(m) => matches(&m.clip_id) || m.entry.as_deref().is_some_and(matches),
            AssetKey::Expression(s)
            | AssetKey::Definition(s)
            | AssetKey::Physics(s)
            | AssetKey::Pose(s) => matches(s),
        }
}
