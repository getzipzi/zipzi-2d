//! One virtualized asset tree for all type and search filters.
mod tree;
use crate::authoring::{animation as authoring, business};
use crate::panels::{
    group_header,
    sorting::{self, SortItem},
};
use gpui_kit::component::menu::ContextMenuExt;
use tree::{Node, TreeRow};
mod definitions;
use super::*;
use crate::ui::compact;
use AssetKind::*;
use gpui_kit::{assets::IconName, base::StyledExt as _, component::Icon};
use std::collections::{HashMap, HashSet};
use zipzi_core::state::ContentId;
use zipzi_editor_core::{
    AssetHost, AssetKey, AssetRow, CommandId, DefinitionEdit, DocumentId, ObjectKind as K,
    ObjectRef,
};

type Revision = (DocumentId, ContentId);
const KINDS: [AssetKind; 5] = [Motions, Expressions, Functions, Physics, Pose];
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
fn asset_icon(kind: AssetKind) -> Icon {
    match kind {
        Motions => Icon::new(IconName::Film),
        Expressions => Icon::new(IconName::Shapes),
        Functions => Icon::new(IconName::GitBranch),
        Physics => crate::authoring::constraints::Solver::Physics.icon(),
        Pose => Icon::new(IconName::Layers),
    }
}
#[derive(Default)]
pub(super) struct Browse {
    collapsed: HashSet<AssetKind>,
    before_search: Option<(HashSet<AssetKind>, HashSet<String>)>,
    groups: HashSet<String>,
    saved_groups: HashMap<DocumentId, HashSet<String>>,
    focused: HashMap<DocumentId, Node>,
    anchor: Option<ObjectRef>,
    visible: Vec<(usize, Node)>,
    reveal: Option<Node>,
    excluded: HashSet<AssetKind>,
    filter_open: bool,
    scroll: UniformListScrollHandle,
    revision: Option<Revision>,
    previous: Option<FocusHandle>,
    other_layout: Option<(HashSet<AssetKind>, String)>,
}
impl Browse {
    pub(super) fn reset_page(&mut self) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}
impl AnimationPanel {
    pub(crate) fn switch_layout(
        &mut self,
        _layout: zipzi_editor_core::LayoutTemplate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = &mut self.content.browse;
        let (section, filter) = view
            .other_layout
            .replace((
                view.excluded.clone(),
                self.search.read(cx).value().to_string(),
            ))
            .unwrap_or_default();
        self.set_filter(section, cx);
        self.search.update(cx, |s, cx| s.set_value(filter, w, cx));
    }
    pub(crate) fn choose_section(
        &mut self,
        section: Option<AssetKind>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_filter(
            KINDS
                .into_iter()
                .filter(|k| section.is_some_and(|s| s != *k))
                .collect(),
            cx,
        );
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
    pub(crate) fn management_section(&self, _cx: &App) -> Option<AssetKind> {
        self.movement_object().and_then(|o| o.kind.asset_kind())
    }
    pub(crate) fn movement_object(&self) -> Option<ObjectRef> {
        let view = &self.content.browse;
        let focus = view.focused.get(&view.revision?.0)?;
        view.visible
            .iter()
            .any(|(_, n)| n == focus)
            .then(|| focus.object())
            .flatten()
    }
    pub(crate) fn open(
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
                self.content
                    .browse
                    .focused
                    .insert(id, Node::Asset(key.clone()));
                if o.editor
                    .workspace_selection()
                    .iter()
                    .any(|o| o.kind.is_library_object())
                {
                    if let Err(err) = o.editor.select_workspace_objects(id, vec![]) {
                        return o.complete_edit(Err(err), cx);
                    }
                }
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

    fn set_filter(&mut self, excluded: HashSet<AssetKind>, cx: &mut Context<Self>) {
        let view = &mut self.content.browse;
        view.excluded = excluded;
        view.reset_page();
        cx.notify();
    }
    pub(super) fn type_filter(
        &self,
        cx: &mut Context<Self>,
    ) -> crate::panels::toolbar::PanelToolbarPopover {
        use gpui_kit::component::{Selectable, checkbox::Checkbox};
        let view = &self.content.browse;
        let panel = cx.weak_entity();
        let count = KINDS.len() - view.excluded.len();
        let active = count != KINDS.len();
        let label = if active {
            t!("editor.tree_visible_types", count = count).into_owned()
        } else {
            t!("editor.tree_filter_types").into_owned()
        };
        crate::panels::toolbar::PanelToolbarPopover::new(
            "assets-filter-popover",
            Button::new("assets-filter")
                .icon(IconName::ListFilter)
                .selected(active)
                .when(active, |b| b.label(count.to_string()))
                .accessibility_label(label.clone())
                .tooltip(label),
        )
        .open(view.filter_open)
        .on_open_change(cx.listener(|this, open, _, cx| {
            this.content.browse.filter_open = *open;
            cx.notify()
        }))
        .content(move |_, _, cx| {
            let Some(panel) = panel.upgrade() else {
                return div();
            };
            let excluded = panel.read(cx).content.browse.excluded.clone();
            let pop = cx.weak_entity();
            let actions = [
                ("assets-all", t!("editor.tree_all_types"), false),
                ("assets-none", t!("editor.tree_no_types"), true),
            ]
            .into_iter()
            .map(|(id, label, none)| {
                let panel = panel.downgrade();
                let pop = pop.clone();
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(label)
                    .disabled(if none {
                        excluded.len() == KINDS.len()
                    } else {
                        excluded.is_empty()
                    })
                    .on_click(move |_, _, cx| {
                        _ = panel.update(cx, |p, cx| {
                            p.set_filter(
                                if none {
                                    KINDS.into_iter().collect()
                                } else {
                                    HashSet::new()
                                },
                                cx,
                            )
                        });
                        _ = pop.update(cx, |_, cx| cx.notify());
                    })
            });
            div()
                .flex()
                .flex_col()
                .gap(compact::rem(compact::GAP))
                .w(compact::rem(200.))
                .text_xs()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(t!("editor.tree_filter_types"))
                        .child(div().flex().gap_1().children(actions)),
                )
                .children(KINDS.into_iter().map(|kind| {
                    let panel = panel.downgrade();
                    let pop = pop.clone();
                    Checkbox::new(SharedString::from(format!("assets-kind-{kind:?}")))
                        .label(section_label(Some(kind)))
                        .xsmall()
                        .h(compact::rem(20.))
                        .w_full()
                        .checked(!excluded.contains(&kind))
                        .on_change(move |checked, _, cx| {
                            _ = panel.update(cx, |p, cx| {
                                let mut next = p.content.browse.excluded.clone();
                                if *checked {
                                    next.remove(&kind);
                                } else {
                                    next.insert(kind);
                                }
                                p.set_filter(next, cx);
                            });
                            _ = pop.update(cx, |_, cx| cx.notify());
                        })
                }))
        })
    }
    pub(super) fn filtered(&self) -> bool {
        !self.content.browse.excluded.is_empty()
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
                if o.editor.is_setup_target() {
                    o.presentation.animation_anchor = None;
                }
                o.complete_edit(result, cx);
            });
        }))
        .into_any_element()
    }

    pub(super) fn current_button(&self, cx: &mut Context<Self>) -> Button {
        let current = self
            .owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.active_asset());
        crate::panels::toolbar::focus_button(
            "assets-current",
            t!("editor.asset_current"),
            current.is_none(),
        )
        .on_click(cx.listener(move |this, _, w, cx| {
            if let Some(key) = &current {
                this.choose_section(None, w, cx);
                this.content.browse.reveal = Some(Node::Asset(key.clone()));
            }
        }))
    }

    pub(super) fn create_button(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(entity) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = w.has_active_dialog(cx);
        let state = entity.read(cx);
        let Some((id, doc)) = state.editor.active_id().zip(state.editor.document()) else {
            return Empty.into_any_element();
        };
        let revision = (id, doc.asset_index().content);
        use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
        let owner = self.owner.clone();
        let panel = cx.weak_entity();
        let token = state.editor.editing_context_token();
        let disabled =
            state.modal || state.editor.is_busy() || dialog || state.editor.read_only_preview();

        crate::panels::toolbar::new_object_button("assets-create", disabled)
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
                                        && o.editor
                                            .document()
                                            .is_some_and(|d| d.asset_index().content == revision.1)
                                    {
                                        o.run_command(command, w, cx);
                                    }
                                });
                            }),
                    );
                }
                let panel = panel.clone();
                menu.item(
                    PopupMenuItem::new(t!("editor.asset_create_function").into_owned()).on_click(
                        move |_, w, cx| {
                            _ = panel.update(cx, |p, cx| {
                                p.edit_definition(
                                    revision,
                                    DefinitionEdit::Create,
                                    String::new(),
                                    w,
                                    cx,
                                )
                            });
                        },
                    ),
                )
            })
            .into_any_element()
    }
    pub(super) fn browser(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let dialog = w.has_active_dialog(cx);
        let state = owner.read(cx);
        let Some((id, doc)) = state.editor.active_id().zip(state.editor.document()) else {
            return div().p_2().child(t!("editor.welcome")).into_any_element();
        };
        let index = doc.asset_index();
        let revision = (id, index.content);
        let view = &mut self.content.browse;

        if view.revision.map(|r| r.0) != Some(id) {
            view.restore_folds();
            if let Some((previous, _)) = view.revision {
                view.saved_groups
                    .insert(previous, std::mem::take(&mut view.groups));
                view.saved_groups
                    .retain(|k, _| state.editor.documents().iter().any(|d| d.id == *k));
                view.groups = view.saved_groups.remove(&id).unwrap_or_default();
            }
            view.anchor = None;
            view.focused
                .retain(|k, _| state.editor.documents().iter().any(|d| d.id == *k));
            view.reset_page();
        }
        view.revision = Some(revision);
        let needle = self.search.read(cx).value().trim().to_lowercase();
        let active = state.editor.active_asset();
        let selected = state.editor.workspace_selection().to_vec();
        let inspected = state
            .editor
            .active_inspection()
            .and_then(|i| i.object())
            .map(|o| match o.kind {
                K::PhysicsInput | K::PhysicsOutput | K::PhysicsNode | K::PoseEntry => {
                    doc.business_owner(&o).unwrap_or(o)
                }
                _ => o,
            });
        let disabled = state.modal || state.editor.is_busy() || dialog;
        let preview = if state.editor.is_setup_target() {
            state
                .editor
                .animation()
                .filter(|a| a.physics_preview.manual)
                .and_then(|a| a.preview_expression())
                .map(str::to_owned)
                .into_iter()
                .collect()
        } else {
            state
                .displayed_animation()
                .map(|f| f.active_expressions.clone())
                .unwrap_or_default()
        };
        let catalog = doc.animation_catalog();
        let tree::Projection {
            rows,
            names,
            root_drop,
        } = view.project(id, doc, active.as_ref(), self.location.take(), &needle);
        let mut body = div()
            .id("workspace-assets")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(compact::rem(compact::BODY))
            .key_context("ZipziDocument ZipziPalette")
            .map(|e| sorting::panel_actions(e, &self.sorting));
        if rows.is_empty() {
            let empty = index.rows.is_empty() && needle.is_empty();
            return body
                .child(
                    div()
                        .id("assets-empty")
                        .test_support()
                        .p_2()
                        .child(if empty {
                            t!("editor.asset_none")
                        } else {
                            t!("editor.asset_empty")
                        }),
                )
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

        let entries = index.clone();
        body = body.on_key_down(
            cx.listener(move |this, e: &KeyDownEvent, w, cx| this.navigate(revision, e, w, cx)),
        );
        let count = rows.len();
        let list = uniform_list(
            "assets-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, w, cx| {
                range
                    .map(|ix| {
                        let (i, local, indent) = match &rows[ix] {
                            TreeRow::Type(k, closed) => {
                                return this.heading(*k, *closed, id, disabled, cx);
                            }
                            TreeRow::Group(j, g, name, expanded) => {
                                return this.group_row(
                                    revision,
                                    *j,
                                    g,
                                    name,
                                    *expanded,
                                    selected
                                        .iter()
                                        .any(|o| o.kind == K::MotionGroup && o.id == *g)
                                        || inspected.as_ref().is_some_and(|o| {
                                            o.kind == K::MotionGroup && o.id == *g
                                        }),
                                    disabled,
                                    cx,
                                );
                            }
                            TreeRow::Asset(i, l, d) => (*i, *l, *d),
                        };
                        let item = &entries.rows[i];
                        let kind = item.key.kind();
                        let node = Node::Asset(item.key.clone());
                        let object = node.object();
                        let highlighted = object.as_ref().is_some_and(|o| {
                            selected.contains(o)
                                || selected.is_empty() && inspected.as_ref() == Some(o)
                        }) || (selected.is_empty()
                            && active.as_ref() == Some(&item.key));
                        let focused = this.focus.is_focused(w)
                            && this.content.browse.focused.get(&id) == Some(&node);
                        let row_id = match kind {
                            Motions => ("animation-motion", local),
                            Expressions => ("animation-expression", local),
                            Physics => ("physics-group-row", local),
                            _ => ("asset-row", i),
                        };
                        let row = group_header::item_style(
                            div().id(row_id),
                            highlighted,
                            false,
                            disabled,
                            cx,
                        )
                        .test_support()
                        .map(|row| mark_row(row, highlighted, focused, cx))
                        .when(indent, |r| r.pl_4())
                        .pr(px(16.));

                        let name = label(item, names.get(&item.name).copied().unwrap_or(0) > 1);
                        let mut hint = if item.warnings.is_empty() {
                            name.clone()
                        } else {
                            format!("{} · {}", name, item.warnings.join(", "))
                        };
                        match kind {
                            Motions => {
                                if let Some(m) = catalog.motions.get(local) {
                                    hint.push_str(&format!(" · {}", motion_info(m).join(" · ")));
                                }
                            }
                            Expressions => {
                                if let Some(e) = catalog.expressions.get(local) {
                                    hint.push_str(&format!(" · {}", expression_info(e)));
                                }
                            }
                            _ => {}
                        }
                        let play = item.playable;

                        let mut row = row
                            .aria_selected(highlighted)
                            .role(Role::Button)
                            .aria_label(name.clone())
                            .cursor_pointer()
                            .when(!item.warnings.is_empty(), |r| {
                                r.child(
                                    div()
                                        .id((
                                            if kind == Expressions {
                                                "animation-expression-warning"
                                            } else {
                                                "asset-warning"
                                            },
                                            if kind == Expressions { local } else { i },
                                        ))
                                        .test_support()
                                        .child(
                                            Icon::new(IconName::TriangleAlert)
                                                .xsmall()
                                                .text_color(cx.theme().yellow),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id(("asset-icon", i))
                                    .test_support()
                                    .flex()
                                    .flex_shrink_0()
                                    .child(asset_icon(kind).small()),
                            )
                            .child(
                                div()
                                    .id(("workbench-asset", i))
                                    .test_support()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(name.clone()),
                            )
                            .when_some(
                                item.definition
                                    .as_deref()
                                    .and_then(|id| entries.direct_count(id))
                                    .filter(|n| *n > 0),
                                |r, n| {
                                    r.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(n.to_string()),
                                    )
                                },
                            )
                            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                                if !disabled
                                    && (e.click_count() <= 1 || play && e.click_count() == 2)
                                {
                                    this.choose(
                                        revision,
                                        node.clone(),
                                        e.modifiers(),
                                        e.click_count() == 2,
                                        w,
                                        cx,
                                    );
                                }
                            }));
                        if let AssetKey::Definition(def) = &item.key {
                            use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
                            let panel = cx.weak_entity();
                            let def = def.clone();
                            let name = item.name.clone();
                            let index = entries.clone();
                            return row
                                .context_menu(move |menu, _, _| {
                                    let mut menu = compact::menu(menu);
                                    for action in [
                                        DefinitionEdit::Rename(def.clone()),
                                        DefinitionEdit::Duplicate(def.clone()),
                                        DefinitionEdit::Delete(def.clone()),
                                    ] {
                                        let locked = matches!(action, DefinitionEdit::Delete(_))
                                            && index.direct_count(&def) != Some(0);
                                        let panel = panel.clone();
                                        let name = name.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(definitions::edit_label(&action))
                                                .disabled(disabled || locked)
                                                .on_click(move |_, w, cx| {
                                                    _ = panel.update(cx, |p, cx| {
                                                        p.edit_definition(
                                                            revision,
                                                            action.clone(),
                                                            name.clone(),
                                                            w,
                                                            cx,
                                                        )
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                })
                                .into_any_element();
                        }

                        if let AssetKey::Expression(expr) = &item.key {
                            let on = preview.contains(expr);
                            row = row.child(
                                div()
                                    .id((
                                        if on {
                                            "animation-expression-active"
                                        } else {
                                            "animation-expression-preview"
                                        },
                                        local,
                                    ))
                                    .test_support()
                                    .child(this.preview_button(id, expr.clone(), on, disabled, cx)),
                            );
                        }
                        let Some(object) = object else {
                            return row.into_any_element();
                        };
                        let sort = match kind {
                            Physics => {
                                row = row.child(this.physics_toggle(id, &object, disabled, cx));
                                SortItem::PhysicsGroup(object.clone())
                            }
                            Pose => {
                                return row
                                    .context_menu(business::menu(this.owner.clone(), object))
                                    .into_any_element();
                            }
                            _ => SortItem::Resource(object.clone()),
                        };
                        let row = sorting::drop_target(row, &this.sorting, sort.clone(), None, cx);
                        let row =
                            sorting::drag_source(row, &this.sorting, id, sort, name, !disabled);
                        if kind == Physics {
                            row.context_menu(business::menu(this.owner.clone(), object))
                                .into_any_element()
                        } else {
                            authoring::row_menu(row, this.owner.clone(), id, object)
                                .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();
        let list = sorting::scroll_area(list, &self.sorting, &scroll, count).test_support();
        body.child(
            div()
                .min_h_0()
                .flex_1()
                .child(compact::scroll_frame(list, &scroll)),
        )
        .when(root_drop, |b| {
            b.child(sorting::root_drop_target(
                "animation-motion-root-drop",
                &self.sorting,
                SortItem::ResourceRoot { motion: true },
                cx,
            ))
        })
        .into_any_element()
    }
}
// Paint selection and keyboard focus outside the flex flow. Neither the
// marker nor the focus ring can change the space available to the label.
fn mark_row<E: Styled + ParentElement + FluentBuilder>(
    row: E,
    selected: bool,
    focused: bool,
    cx: &App,
) -> E {
    row.relative()
        .when(selected, |row| {
            row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.))
                    .bg(cx.theme().primary),
            )
        })
        .when(focused, |row| {
            row.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(cx.theme().primary.opacity(0.6)),
            )
        })
}

fn label(row: &AssetRow, duplicate: bool) -> String {
    if duplicate && matches!(row.key, AssetKey::Motion(_)) {
        match row.group.as_ref().filter(|g| !g.is_empty()) {
            Some(group) => format!("{} · {group} #{}", row.name, row.ordinal),
            None => format!("{} · #{}", row.name, row.ordinal),
        }
    } else if row.name.is_empty() {
        t!("workspace.pose_group", index = row.ordinal).into_owned()
    } else {
        row.name.clone()
    }
}
fn matches_search(row: &AssetRow, needle: &str) -> bool {
    let matches = |s: &str| s.to_lowercase().contains(needle);
    matches(&row.name)
        || matches(&section_label(Some(row.key.kind())))
        || row.group.as_deref().is_some_and(matches)
        || row.definition.as_ref().is_some_and(|d| matches(d))
        || match &row.key {
            AssetKey::Motion(m) => matches(&m.clip_id) || m.entry.as_deref().is_some_and(matches),
            AssetKey::Expression(s)
            | AssetKey::Definition(s)
            | AssetKey::Physics(s)
            | AssetKey::Pose(s) => matches(s),
        }
}
