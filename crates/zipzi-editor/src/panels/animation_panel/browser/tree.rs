use super::*;
use crate::authoring::{ActionAvailability, AuthoringContext, animation::AnimationAction};
use gpui_kit::component::button::ButtonRounded;
use zipzi_editor_core::{
    AuthoringAction, PropertyPatch, PropertyScope, PropertyValue, property::physics::ENABLED,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Node {
    Group(String),
    Asset(AssetKey),
}
impl Node {
    pub(super) fn kind(&self) -> AssetKind {
        match self {
            Self::Group(_) => Motions,
            Self::Asset(k) => k.kind(),
        }
    }
    pub(super) fn object(&self) -> Option<ObjectRef> {
        Some(match self {
            Self::Group(g) => ObjectRef::new(K::MotionGroup, g),
            Self::Asset(k) => match k {
                AssetKey::Motion(m) => ObjectRef::new(K::MotionRegistration, m.entry.as_ref()?),
                AssetKey::Expression(e) => ObjectRef::new(K::Expression, e),
                AssetKey::Physics(g) => ObjectRef::new(K::PhysicsGroup, g),
                AssetKey::Pose(g) => ObjectRef::new(K::PoseGroup, g),
                AssetKey::Definition(_) => return None,
            },
        })
    }
}
pub(super) enum TreeRow {
    Type(AssetKind, bool),
    Group(usize, String, String, bool),
    Asset(usize, usize, bool),
}

pub(super) struct Projection {
    pub rows: Vec<TreeRow>,
    pub names: HashMap<String, usize>,
    pub root_drop: bool,
}
impl Browse {
    pub(super) fn restore_folds(&mut self) {
        if let Some((types, groups)) = self.before_search.take() {
            self.collapsed = types;
            self.groups = groups;
        }
    }
    // Navigation and range selection use exactly the order rendered by the virtual list.
    pub(super) fn project(
        &mut self,
        id: DocumentId,
        doc: &zipzi_editor_core::Document,
        active: Option<&AssetKey>,
        location: Option<(DocumentId, ObjectRef)>,
        needle: &str,
    ) -> Projection {
        let index = doc.asset_index();
        if needle.is_empty() {
            self.restore_folds();
        } else if self.before_search.is_none() {
            self.before_search = Some((
                std::mem::take(&mut self.collapsed),
                std::mem::take(&mut self.groups),
            ));
        }
        let mut names = HashMap::new();
        let mut by_kind = HashMap::<AssetKind, Vec<TreeRow>>::new();
        let mut grouped = HashMap::<String, Vec<TreeRow>>::new();
        let mut groups = HashMap::new();
        let model = doc.skeletal_document();
        let motion_groups = model.motion_groups();
        for g in motion_groups {
            for reg in &g.entries {
                groups.insert(&reg.id, &g.id);
            }
        }
        let mut reveal = self.reveal.take();
        if let Some((_, mut o)) = location.filter(|(d, _)| *d == id) {
            let idx = doc.object_index();
            let mut seen = HashSet::new();
            while !matches!(
                o.kind,
                K::Motion
                    | K::MotionRegistration
                    | K::MotionGroup
                    | K::Expression
                    | K::PhysicsGroup
                    | K::PoseGroup
            ) && seen.insert(o.clone())
            {
                let Some(p) = idx
                    .incoming(&o)
                    .find(|r| r.kind == zipzi_editor_core::RelationKind::Contains)
                    .map(|r| r.source.clone())
                else {
                    break;
                };
                o = p;
            }
            reveal = if o.kind == K::MotionGroup {
                Some(Node::Group(o.id))
            } else {
                active
                    .into_iter()
                    .chain(index.rows.iter().map(|r| &r.key))
                    .find(|k| {
                        Node::Asset((*k).clone()).object().as_ref() == Some(&o)
                            || matches!(k,AssetKey::Motion(m) if o.kind==K::Motion&&o.id==m.clip_id)
                    })
                    .cloned()
                    .map(Node::Asset)
            };
        }
        if let Some(n) = &reveal {
            self.excluded.remove(&n.kind());
            self.collapsed.remove(&n.kind());
            if let Some(o) = n.object()
                && let Some(g) = groups.get(&o.id)
            {
                self.groups.remove(*g);
            }
            self.focused.insert(id, n.clone());
        }
        let mut starts = HashMap::new();
        for (i, r) in index.display_rows() {
            let kind = r.key.kind();
            if kind == Motions {
                *names.entry(r.name.clone()).or_insert(0) += 1;
            }
            if self.excluded.contains(&kind) {
                continue;
            }
            let local = if kind == Motions {
                i
            } else {
                i - *starts.entry(kind).or_insert(i)
            };
            if !needle.is_empty() && !matches_search(r, &needle) {
                continue;
            }
            if let AssetKey::Motion(m) = &r.key
                && let Some(g) = m.entry.as_ref().and_then(|e| groups.get(e))
            {
                grouped
                    .entry((*g).clone())
                    .or_default()
                    .push(TreeRow::Asset(i, local, true));
            } else {
                by_kind
                    .entry(kind)
                    .or_default()
                    .push(TreeRow::Asset(i, local, false));
            }
        }
        let mut rows = vec![];
        for kind in KINDS {
            if self.excluded.contains(&kind) {
                continue;
            }
            let mut children = vec![];
            if kind == Motions {
                for (j, g) in motion_groups.iter().enumerate() {
                    let members = grouped.remove(&g.id).unwrap_or_default();
                    if !needle.is_empty()
                        && members.is_empty()
                        && !g.name.to_lowercase().contains(&needle)
                    {
                        continue;
                    }
                    let expanded = !self.groups.contains(&g.id);
                    children.push(TreeRow::Group(j, g.id.clone(), g.name.clone(), expanded));
                    if expanded {
                        children.extend(members);
                    }
                }
            }
            children.extend(by_kind.remove(&kind).unwrap_or_default());
            if children.is_empty()
                && !(kind == Physics && doc.physics_definition().is_some() && needle.is_empty())
            {
                continue;
            }
            let closed = self.collapsed.contains(&kind);
            rows.push(TreeRow::Type(kind, closed));
            if !closed {
                rows.extend(children);
            }
        }
        self.visible = rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                Some((
                    i,
                    match r {
                        TreeRow::Asset(j, ..) => Node::Asset(index.rows[*j].key.clone()),
                        TreeRow::Group(_, id, ..) => Node::Group(id.clone()),
                        _ => return None,
                    },
                ))
            })
            .collect();
        if let Some(target) = reveal
            && let Some((pos, _)) = self.visible.iter().find(|(_, n)| *n == target)
        {
            self.scroll
                .scroll_to_item_strict(*pos, ScrollStrategy::Center);
        }
        let root_drop = !motion_groups.is_empty()
            && rows
                .iter()
                .any(|r| matches!(r, TreeRow::Type(Motions, false)));

        Projection {
            rows,
            names,
            root_drop,
        }
    }
}
impl AnimationPanel {
    pub(super) fn choose(
        &mut self,
        revision: Revision,
        node: Node,
        m: Modifiers,
        play: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if w.has_active_dialog(cx) || self.content.browse.revision != Some(revision) {
            return;
        }
        let view = &mut self.content.browse;
        let id = revision.0;
        let anchor = view.anchor.clone();
        if !m.shift {
            view.anchor = node.object();
        }
        if let Some(obj) = node.object()
            && (matches!(node, Node::Group(_)) || m.shift || crate::settings::primary_modifier(m))
        {
            let visible: Vec<_> = view
                .visible
                .iter()
                .filter(|(_, n)| n.kind() == node.kind())
                .filter_map(|(_, n)| n.object())
                .collect();
            _ = self.owner.update(cx, |o, cx| {
                if o.modal
                    || o.editor.is_busy()
                    || o.editor.active_id() != Some(id)
                    || !o.prepare_property_inputs(id, w, cx)
                    || o.editor
                        .document()
                        .is_none_or(|d| d.asset_index().content != revision.1)
                {
                    return;
                }
                w.focus(&self.focus, cx);
                view.focused.insert(id, node);
                let result =
                    resources::select_rows(&mut o.editor, id, &obj, m, &visible, anchor.as_ref());
                o.complete_edit(result, cx);
            });
            cx.notify();
        } else if let Node::Asset(k) = node {
            self.open(revision, AssetHost::Asset(k), None, play, w, cx);
        }
    }
    pub(super) fn navigate(
        &mut self,
        revision: Revision,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(w) {
            return;
        }
        let v = &mut self.content.browse;
        let id = revision.0;
        if v.visible.is_empty() {
            return;
        }
        let current = v
            .visible
            .iter()
            .position(|(_, n)| Some(n) == v.focused.get(&id));
        let key = e.keystroke.key.as_str();
        match key {
            "up" | "down" => {
                let last = v.visible.len() - 1;
                let i = if key == "down" {
                    current.map_or(0, |i| (i + 1).min(last))
                } else {
                    current.map_or(last, |i| i.saturating_sub(1))
                };
                let (pos, n) = &v.visible[i];
                v.focused.insert(id, n.clone());
                v.scroll.scroll_to_item(*pos, ScrollStrategy::Top);
            }
            "enter" => {
                if let Some(i) = current {
                    let node = v.visible[i].1.clone();
                    self.choose(revision, node, e.keystroke.modifiers, false, w, cx);
                }
            }
            "left" | "right" => {
                if let Some(i) = current
                    && let Node::Group(g) = &v.visible[i].1
                {
                    if key == "left" {
                        v.groups.insert(g.clone());
                    } else {
                        v.groups.remove(g);
                    }
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn heading(
        &self,
        kind: AssetKind,
        closed: bool,
        id: DocumentId,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entity) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let state = entity.read(cx);
        let context = AuthoringContext::capture(&state.editor);
        let action = match kind {
            Motions => {
                let selection = authoring::selection(&state.editor, true);
                let owner = self.owner.clone();
                let at = selection.clone();
                let availability =
                    AnimationAction::AddMotionReference(at.clone()).availability(&state.editor);
                let unavailable = disabled || availability.as_ref().is_none_or(|a| !a.enabled);
                let hint = availability
                    .and_then(|a| a.reason)
                    .unwrap_or_else(|| t!("authoring.add_motion_reference").into());

                crate::ui::compact::header_button(Button::new("animation-add-motion-reference"))
                    .icon(IconName::Link)
                    .ghost()
                    .accessibility_label(t!("authoring.add_motion_reference"))
                    .tooltip(hint.clone())
                    .disabled(unavailable)
                    .on_click(move |_, window, cx| {
                        if let Some(context) = context {
                            let _ = owner.update(cx, |v, cx| {
                                v.run_animation_action(
                                    context,
                                    AnimationAction::AddMotionReference(at.clone()),
                                    window,
                                    cx,
                                )
                            });
                        }
                    })
                    .into_any_element()
            }
            Expressions => {
                let owner = self.owner.clone();
                let unavailable = disabled
                    || !state
                        .editor
                        .command_available(state.editor.command(CommandId::ClearExpression));

                compact::header_button(Button::new("animation-clear-expression"))
                    .icon(IconName::Eraser)
                    .ghost()
                    .accessibility_label(t!("workspace.clear_expression"))
                    .tooltip(t!("workspace.clear_hint"))
                    .disabled(unavailable)
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            if owner.editor.active_id() == Some(id) {
                                owner.run_command(CommandId::ClearExpression, window, cx);
                            }
                        });
                    })
                    .into_any_element()
            }
            Physics => {
                let Some(asset) = state.editor.document().and_then(|d| d.physics_definition())
                else {
                    return Empty.into_any_element();
                };
                let document = id;
                let object = ObjectRef::new(K::Physics, &asset.id);
                let owner = self.owner.clone();
                let off = disabled;

                compact::header_button(Button::new("physics-inspect-root"))
                    .icon(IconName::Settings)
                    .ghost()
                    .tooltip(t!("authoring.physics_settings"))
                    .accessibility_label(t!("authoring.physics_settings"))
                    .disabled(off)
                    .on_click(move |_, window, cx| {
                        if let Some(context) = context {
                            let _ = owner.update(cx, |v, cx| {
                                if AuthoringContext::capture(&v.editor) == Some(context)
                                    && v.prepare_property_inputs(document, window, cx)
                                {
                                    let result = v.show_object_properties(
                                        document,
                                        object.clone(),
                                        window,
                                        cx,
                                    );
                                    v.complete_edit(result, cx);
                                }
                            });
                        }
                    })
                    .into_any_element()
            }
            Pose => compact::header_button(Button::new("asset-pose-manage"))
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
                }))
                .into_any_element(),
            _ => Empty.into_any_element(),
        };
        div()
            .flex()
            .items_center()
            .pl_1()
            .pr(px(16.))
            .w_full()
            .h(compact::rem(compact::ROW))
            .bg(cx.theme().muted.opacity(0.4))
            .child(
                div()
                    .id(("asset-header", kind as usize))
                    .test_support()
                    .flex()
                    .items_center()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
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
                        let c = &mut this.content.browse.collapsed;
                        if !c.remove(&kind) {
                            c.insert(kind);
                        }
                        cx.notify();
                    })),
            )
            .child(action)
            .into_any_element()
    }
    pub(super) fn group_row(
        &self,
        revision: Revision,
        group_index: usize,
        g: &str,
        name: &str,
        expanded: bool,
        selected: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = self;
        let id = revision.0;
        let object = ObjectRef::new(K::MotionGroup, g);
        let key = g.to_owned();
        let group_name = if name.trim().is_empty() {
            t!("workspace.unnamed_group").into_owned()
        } else {
            name.to_owned()
        };
        let item = SortItem::Resource(object.clone());
        let weak = cx.weak_entity();
        let expand: sorting::ExpandTarget = std::rc::Rc::new(move |item, _, cx| {
            if let SortItem::Resource(object) = item {
                let _ = weak.update(cx, |p, cx| {
                    if p.content.browse.groups.remove(&object.id) {
                        cx.notify();
                    }
                });
            }
        });
        let mut header = div()
            .id(("animation-motion-group-header", group_index))
            .test_support()
            .role(gpui::Role::Group)
            .aria_label(group_name.clone())
            .aria_expanded(expanded)
            .aria_selected(selected)
            .map(|row| mark_row(row, selected, false, cx))
            .map(|e| {
                group_header::row_style(e, 0, cx)
                    .when(selected, |e| e.bg(cx.theme().primary.opacity(0.16)))
            })
            .map(|e| sorting::drop_target(e, &panel.sorting, item.clone(), Some(expand), cx))
            .map(|e| {
                sorting::drag_source(e, &panel.sorting, id, item, group_name.clone(), !disabled)
            })
            .child(
                Button::new(("animation-motion-group", group_index))
                    .rounded(ButtonRounded::None)
                    .icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .ghost()
                    .xsmall()
                    .h_full()
                    .disabled(disabled)
                    .accessibility_label(group_name.clone())
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        if !panel.content.browse.groups.remove(&key) {
                            panel.content.browse.groups.insert(key.clone());
                        }
                        cx.notify();
                    })),
            );
        let label = group_name.clone();
        let object_for_click = object.clone();
        header = header.child(
            Button::new(("animation-motion-group-name", group_index))
                .rounded(ButtonRounded::None)
                .icon(IconName::Folder)
                .ghost()
                .xsmall()
                .h_full()
                .flex_1()
                .min_w_0()
                .justify_start()
                .disabled(disabled)
                .accessibility_label(label.clone())
                .child(
                    div()
                        .id(("animation-motion-group-label", group_index))
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .on_click(
                    cx.listener(move |panel, event: &gpui::ClickEvent, window, cx| {
                        panel.choose(
                            revision,
                            Node::Group(object_for_click.id.clone()),
                            event.modifiers(),
                            false,
                            window,
                            cx,
                        );
                    }),
                ),
        );
        authoring::row_menu(header, panel.owner.clone(), id, object).into_any_element()
    }
    pub(super) fn physics_toggle(
        &self,
        document: DocumentId,
        object: &ObjectRef,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entity) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let Some(doc) = entity.read(cx).editor.document() else {
            return Empty.into_any_element();
        };
        let Some(enabled) = doc.physics_definition().and_then(|p| {
            p.data
                .settings
                .iter()
                .find(|r| r.id == object.id)
                .map(|r| r.enabled)
        }) else {
            return Empty.into_any_element();
        };
        let toggle = ActionAvailability::for_object(doc, object, AuthoringAction::Patch);
        let toggle_disabled = disabled || toggle.as_ref().is_none_or(|state| !state.enabled);
        let toggle_label = if enabled {
            t!("physics.disable_group")
        } else {
            t!("physics.enable_group")
        };
        let toggle_hint = toggle
            .and_then(|state| state.reason)
            .unwrap_or_else(|| toggle_label.clone().into());
        let toggle_object = object.clone();
        let toggle_owner = self.owner.clone();
        let toggle = compact::header_button(Button::new("physics-group-enabled"))
            .ghost()
            .w(compact::rem(compact::HEADER_CONTROL))
            .icon(
                Icon::new(if enabled {
                    IconName::Eye
                } else {
                    IconName::EyeOff
                })
                .text_color(cx.theme().foreground),
            )
            .toggled(!enabled)
            .tooltip(toggle_hint)
            .accessibility_label(toggle_label)
            .disabled(toggle_disabled)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let _ = toggle_owner.update(cx, |owner, cx| {
                    if owner.modal
                        || owner.editor.is_busy()
                        || window.has_active_dialog(cx)
                        || owner.editor.active_id() != Some(document)
                        || !owner.prepare_property_inputs(document, window, cx)
                    {
                        return;
                    }
                    let Some(context) = owner.editor.editing_context_token() else {
                        return;
                    };
                    let patch = PropertyPatch {
                        scope: PropertyScope::Object,
                        expected: [(ENABLED.key, PropertyValue::Bool(enabled))].into(),
                        changes: [(ENABLED.key, PropertyValue::Bool(!enabled))].into(),
                    };
                    let result =
                        owner
                            .editor
                            .commit_properties(context, toggle_object.clone(), patch);
                    owner.complete_edit(result, cx);
                });
            });

        div()
            .id("physics-group-toggle")
            .h_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(toggle)
            .into_any_element()
    }
}
