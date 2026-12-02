use super::*;
use crate::mesh_thumbnails::MeshThumbnails;
use gpui_kit::component::Theme;
use std::{ops::Range, sync::Arc};
use zipzi_editor_core::ObjectRef;

pub(super) struct TreeRows {
    pub(super) rows: Rc<Vec<VisibleRow>>,
    pub(super) document: Option<DocumentId>,
    pub(super) selections: Vec<ObjectRef>,
    pub(super) disabled: bool,
    pub(super) filtered: bool,
    pub(super) query: String,
}

impl TreeRows {
    pub(super) fn render_range(
        &self,
        this: &HierarchyTreePanel,
        range: Range<usize>,
        thumbnails: &Entity<MeshThumbnails>,
        owner: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<HierarchyTreePanel>,
    ) -> Vec<AnyElement> {
        let rows = &self.rows;
        let mesh_ids: Vec<_> = rows[range.clone()]
            .iter()
            .filter(|row| row.node.kind == TreeNodeKind::Mesh)
            .map(|row| row.node.id.as_str())
            .collect();
        let mut images = thumbnails
            .update(cx, |cache, cx| cache.request(owner, &mesh_ids, window, cx))
            .into_iter();
        let theme = cx.theme().clone();
        let states = owner
            .read(cx)
            .editor
            .document()
            .map(|document| document.object_state_index());
        range
            .map(|index| {
                let row = &rows[index];
                let node = &row.node;
                let is_mesh = node.kind == TreeNodeKind::Mesh;
                let thumbnail = if is_mesh {
                    images.next().flatten()
                } else {
                    None
                };
                self.render_row(
                    this,
                    index,
                    thumbnail,
                    states.as_deref(),
                    &theme,
                    window,
                    cx,
                )
            })
            .collect()
    }
    fn render_row(
        &self,
        this: &HierarchyTreePanel,
        index: usize,
        thumbnail: Option<Arc<RenderImage>>,
        states: Option<&zipzi_editor_core::ObjectStateIndex>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<HierarchyTreePanel>,
    ) -> AnyElement {
        let row = &self.rows[index];
        let has_children = row.has_children;
        let node = &row.node;
        let is_mesh = node.kind == TreeNodeKind::Mesh;
        let prefix = this.prefix();
        let target = self.document;
        let disabled = self.disabled;
        let query = self.query.as_str();
        let filtered = self.filtered;
        let rows = &self.rows;
        let selections = &self.selections;
        let hierarchy = this.kind;
        let reference = node.reference();
        let reveal_badge =
            this.view.filter.reveal_kind.badge().filter(|_| {
                filtered && reference.is_some() && this.view.filter.revealed == reference
            });
        let state_object = reference.as_ref().filter(|_| node.visible.is_some());
        let locked = reference
            .as_ref()
            .zip(states)
            .is_some_and(|(object, states)| states.is_locked(object));
        let sort_item = reference.as_ref().map(|object| SortItem::Tree {
            projection: hierarchy.projection(),
            object: object.clone(),
        });
        let panel = cx.weak_entity();
        let expand_key = node_key(node);
        let expand: sorting::ExpandTarget = Rc::new(move |_, _, cx| {
            _ = panel.update(cx, |this, cx| {
                let collapsed = this.view.collapsed_mut(&mut this.filtered_collapsed);
                if collapsed.remove(&expand_key) {
                    this.rows_dirty = true;
                    cx.notify();
                }
            });
        });
        let is_selected = reference.as_ref().is_some_and(|r| selections.contains(r));
        let key = node_key(node);
        let is_collapsed = this.collapsed().contains(&key);
        let id = node.id.clone();
        let cursor = this.focus.is_focused(window) && this.selection.cursor.as_ref() == Some(&key);
        let icon_color = crate::theme::object_icon(node.kind, theme);
        let icon = row_icon(node, thumbnail, icon_color, window);
        let label = if node.name.is_empty() {
            if is_mesh {
                t!("editor.untitled_layer").into_owned()
            } else {
                node.id.clone()
            }
        } else {
            node.name.clone()
        };
        let mut highlights = highlight_ranges(&label, query);
        let label = if !query.is_empty()
            && highlights.is_empty()
            && !highlight_ranges(&id, query).is_empty()
        {
            let display = format!("{label} · {id}");
            highlights = highlight_ranges(&display, query);
            display
        } else {
            label
        };

        div()
            .id(SharedString::from(format!("{}-item-{key}", prefix)))
            .group("layer-row")
            .relative()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .h(crate::ui::compact::rem(crate::ui::compact::ROW))
            .pl(guides::indent(row.depth))
            .pr_2()
            .rounded_none()
            .bg(if is_selected {
                theme.primary.opacity(0.15)
            } else {
                gpui::transparent_black()
            })
            .hover(|style| {
                style.bg(if is_selected {
                    theme.primary.opacity(0.22)
                } else {
                    theme.muted.opacity(0.5)
                })
            })
            .cursor_pointer()
            .test_support()
            .when_some(sort_item.clone(), |element, target_item| {
                sorting::drop_target(
                    element,
                    &this.sorting,
                    target_item,
                    Some(expand.clone()),
                    cx,
                )
            })
            .border_1()
            .border_color(if cursor {
                theme.primary
            } else {
                gpui::transparent_black()
            })
            .on_click(cx.listener({
                let key = key.clone();
                move |this, event: &ClickEvent, window, cx| {
                    if let Some(target) = target {
                        this.select_row(target, &key, event.modifiers(), window, cx);
                    }
                }
            }))
            .child(guides::lines(rows.clone(), index))
            .child(
                div()
                    .id(SharedString::from(format!("tree-expand-{key}")))
                    .test_support()
                    .w(crate::ui::compact::rem(guides::DISCLOSURE))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if has_children {
                            this.toggle_expanded(&key, cx);
                        }
                    }))
                    .text_color(theme.muted_foreground)
                    .when(has_children, |element| {
                        element.child(
                            Icon::new(if is_collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .small(),
                        )
                    }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{}-drag-{id}", prefix)))
                    .test_support()
                    .h_full()
                    .flex()
                    .items_center()
                    .when_some(sort_item, |element, source| {
                        sorting::drag_source(
                            element,
                            &this.sorting,
                            target.unwrap(),
                            source,
                            label.clone(),
                            !disabled && !locked,
                        )
                    })
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id(SharedString::from(format!("{}-icon-{id}", prefix)))
                            .test_support()
                            .mr_1p5()
                            .size(crate::ui::compact::rem(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(icon_color)
                            .child(icon),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{}-label-{id}", prefix)))
                            .test_support()
                            .h_full()
                            .flex()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_ellipsis()
                            .overflow_hidden()
                            .text_color(if row.context_only {
                                theme.muted_foreground
                            } else {
                                theme.foreground
                            })
                            .child(StyledText::new(label.clone()).with_highlights(
                                highlights.into_iter().map(|range| {
                                    (
                                        range,
                                        HighlightStyle {
                                            font_weight: Some(FontWeight::SEMIBOLD),
                                            ..Default::default()
                                        },
                                    )
                                }),
                            ))
                            .when_some(node.diagnostic.clone(), |this, d| {
                                this.child(format!(" ⚠ {d}"))
                            }),
                    ),
            )
            .when(node.slot_setup_active, |element| {
                element.child(
                    div()
                        .id(SharedString::from(format!("slot-active-{id}")))
                        .test_support()
                        .child(Icon::new(IconName::Link).small())
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(
                                t!("skeletal.slot_active_content").into_owned(),
                            )
                            .build(window, cx)
                        }),
                )
            })
            .when_some(
                reference.as_ref().filter(|r| {
                    hierarchy == HierarchyKind::Bone
                        && matches!(
                            r.kind,
                            zipzi_editor_core::ObjectKind::Bone
                                | zipzi_editor_core::ObjectKind::Slot
                        )
                }),
                |element, reference| {
                    element.children(this.owner.upgrade().and_then(|owner| {
                        crate::authoring::constraints::management::tree_links(
                            &owner, reference, disabled, cx,
                        )
                    }))
                },
            )
            .when_some(reveal_badge, |element, (id, label)| {
                element.child(
                    div()
                        .id(id)
                        .test_support()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t!(label)),
                )
            })
            .when_some(state_object.zip(target), |mut element, (object, target)| {
                for column in [StateColumn::Visibility, StateColumn::Lock] {
                    let suffix = match column {
                        StateColumn::Visibility => "vis",
                        StateColumn::Lock => "lock",
                    };
                    let button_id = SharedString::from(format!("{prefix}-{suffix}-{id}"));
                    let preview = this.preview_state(column, index);
                    let button = match column {
                        StateColumn::Visibility => visibility::button(
                            this.owner.clone(),
                            target,
                            object.clone(),
                            button_id,
                            disabled,
                            preview,
                            cx,
                        ),
                        StateColumn::Lock => locking::button(
                            this.owner.clone(),
                            target,
                            object.clone(),
                            button_id,
                            disabled,
                            preview,
                            cx,
                        )
                        .into_any_element(),
                    };
                    element = element
                        .child(this.state_control(target, column, index, disabled, button, cx));
                }
                element
            })
            .map(|element| match (state_object, target) {
                (Some(object), Some(target)) => locking::menu(
                    element,
                    this.owner.clone(),
                    target,
                    object.clone(),
                    cx.weak_entity(),
                )
                .into_any_element(),
                _ => management::root_menu(element, cx.weak_entity(), target).into_any_element(),
            })
    }
}

fn row_icon(
    node: &TreeNode,
    thumbnail: Option<Arc<RenderImage>>,
    icon_color: Hsla,
    window: &Window,
) -> AnyElement {
    if let Some(image) = thumbnail {
        img(image).size_full().into_any_element()
    } else if node.kind == TreeNodeKind::Skeletal(zipzi_editor_core::ObjectKind::Bone) {
        bone_icon(
            node.bone_icon.as_deref(),
            node.bone_color
                .map_or(icon_color, |color| rgba(color).into()),
            window,
        )
    } else {
        match node.kind {
            TreeNodeKind::Part if node.offscreen => Icon::new(IconName::Layers),
            TreeNodeKind::Group | TreeNodeKind::Part => Icon::new(IconName::Folder),
            TreeNodeKind::Skeletal(kind) => {
                use zipzi_editor_core::ObjectKind as K;
                Icon::new(match kind {
                    K::Slot => IconName::CircleDot,
                    K::Placeholder => IconName::SquareDashed,
                    K::ControlShape => IconName::Image,
                    _ => IconName::Layers,
                })
            }
            TreeNodeKind::Offscreen => Icon::new(IconName::Layers),
            TreeNodeKind::Mesh if node.region => Icon::new(IconName::Image),
            TreeNodeKind::Mesh => Icon::new(IconName::Grid2x2),
            TreeNodeKind::WarpDeformer => {
                Icon::default().data(include_bytes!("../../../assets/icons/warp-visible.svg"))
            }
            TreeNodeKind::RotationDeformer => {
                Icon::default().data(include_bytes!("../../../assets/icons/rotation-visible.svg"))
            }
        }
        .small()
        .into_any_element()
    }
}
