use super::*;
use crate::authoring::constraints::management::{
    MAX_TREE_LINK_COLUMNS, TREE_LINK_WIDTH, tree_link_columns,
};
use crate::mesh_thumbnails::MeshThumbnails;
use crate::ui::compact;
use gpui_kit::component::Theme;
use std::{ops::Range, sync::Arc};
use zipzi_editor_core::ObjectRef;

const TOOL_GUTTER: Pixels = px(16.);
const ROW_BORDER: Pixels = px(1.);

pub(super) fn link_capacity(width: Pixels, rem: Pixels) -> usize {
    // Leave space for the name, the two state buttons, the border and the vertical scrollbar.
    let fixed = TOOL_GUTTER
        + ROW_BORDER * 2.
        + compact::rem(24. + 2. * compact::HEADER_CONTROL).to_pixels(rem);
    ((width - fixed) / compact::rem(TREE_LINK_WIDTH).to_pixels(rem))
        .floor()
        .clamp(1., MAX_TREE_LINK_COLUMNS as f32) as usize
}

pub(super) struct TreeRows {
    pub(super) rows: Rc<Vec<VisibleRow>>,
    pub(super) model: Option<Rc<zipzi_core::state::DocumentState>>,
    pub(super) document: Option<DocumentId>,
    pub(super) selections: Vec<ObjectRef>,
    pub(super) disabled: bool,
    pub(super) state_disabled: bool,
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
        let prefix = this.prefix();
        let target = self.document;
        let disabled = self.disabled;
        let query = self.query.as_str();
        let filtered = self.filtered;
        let rows = &self.rows;
        let selections = &self.selections;
        let hierarchy = this.kind;
        let reference = node.reference();
        let alias = row.influence_bone.as_deref();
        let group = influences::group_bone(node).is_some();
        let linked = alias.is_some() || group;
        let reveal_badge = this.view.filter.reveal_kind.badge().filter(|_| {
            !linked && filtered && reference.is_some() && this.view.filter.revealed == reference
        });
        let state_object = reference.as_ref().filter(|_| node.visible.is_some());
        let locked = reference
            .as_ref()
            .zip(states)
            .is_some_and(|(object, states)| states.is_locked(object));
        let sort_item = reference
            .as_ref()
            .filter(|_| !linked)
            .map(|object| SortItem::Tree {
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
        // Only the primary row represents the selection. A clicked link keeps its focus outline.
        let is_selected =
            alias.is_none() && reference.as_ref().is_some_and(|r| selections.contains(r));
        let key = row.key();
        let is_collapsed = this.collapsed().contains(&key);
        let id = if alias.is_some() {
            key.clone()
        } else {
            node.id.clone()
        };
        let cursor = this.focus.is_focused(window) && this.selection.cursor.as_ref() == Some(&key);
        let display_color = crate::theme::tree_object_color(node, self.model.as_deref(), cx);
        let icon_color =
            display_color.unwrap_or_else(|| crate::theme::object_icon(node.kind, theme));
        let thumbnail_color = thumbnail.is_some().then_some(display_color).flatten();
        let icon = row_icon(
            node,
            self.model.as_deref(),
            thumbnail,
            icon_color,
            window.rem_size(),
        );
        let (label, highlights) = row_label(node, query);

        div()
            .id(SharedString::from(format!("{}-item-{key}", prefix)))
            .aria_label(label.clone())
            .relative()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .h(crate::ui::compact::rem(crate::ui::compact::ROW))
            .pr(TOOL_GUTTER)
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
            .when_some(alias, |element, bone| {
                let id = node.id.clone();
                let bone = bone.to_owned();
                let bone_name = row
                    .parent
                    .and_then(|p| rows[p].parent)
                    .map(|p| rows[p].node.name.as_str())
                    .unwrap_or(&bone);
                let hint = t!(
                    "editor.tree_influence_hint",
                    bone = bone_name,
                    target = &label
                )
                .into_owned();
                element
                    .on_hover(cx.listener(move |this, entered: &bool, window, cx| {
                        if !entered
                            || (!disabled
                                && !window.has_active_dialog(cx)
                                && this.document_id == target
                                && !cx.has_active_drag())
                        {
                            this.hover_influence(&bone, &id, *entered, cx);
                        }
                    }))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
                    })
            })
            .when_some(sort_item.clone(), |element, target_item| {
                sorting::drop_target(
                    element,
                    &this.sorting,
                    target_item,
                    Some(expand.clone()),
                    cx,
                )
            })
            .border(ROW_BORDER)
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
            .child(
                div()
                    .relative()
                    // Let guides reach the row edges and keep the controls inside the border.
                    .self_stretch()
                    .my(-ROW_BORDER)
                    .py(ROW_BORDER)
                    .flex()
                    .items_center()
                    .flex_auto()
                    .min_w_0()
                    .overflow_x_hidden()
                    .child(guides::lines(rows.clone(), index, self.model.clone()))
                    .child(div().w(guides::indent(row.depth)).flex_shrink_0())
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
                            .flex_auto()
                            .min_w_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{}-icon-{id}", prefix)))
                                    .test_support()
                                    .relative()
                                    .mr_1p5()
                                    .size(crate::ui::compact::rem(20.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(icon_color)
                                    .child(icon)
                                    .when_some(thumbnail_color, |icon, color| {
                                        icon.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "{}-color-{id}",
                                                    prefix
                                                )))
                                                .test_support()
                                                .absolute()
                                                .bottom_0()
                                                .right_0()
                                                .size(crate::ui::compact::rem(7.))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(theme.background)
                                                .bg(color),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("{}-label-{id}", prefix)))
                                    .test_support()
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .flex_auto()
                                    .min_w_0()
                                    .text_xs()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_color(if row.context_only || (linked && !is_selected) {
                                        theme.muted_foreground
                                    } else {
                                        theme.foreground
                                    })
                                    .child(highlighted_label(label.clone(), highlights))
                                    .when_some(node.diagnostic.clone(), |this, d| {
                                        this.child(format!(" ⚠ {d}"))
                                    }),
                            ),
                    )
                    .when(alias.is_some(), |element| {
                        element.child(
                            Icon::new(IconName::Link)
                                .xsmall()
                                .text_color(theme.muted_foreground),
                        )
                    })
                    .when(node.slot_setup_active, |element| {
                        element.child(
                            div()
                                .id(SharedString::from(format!("slot-active-{id}")))
                                .test_support()
                                .flex_shrink_0()
                                .child(Icon::new(IconName::Link).xsmall())
                                .tooltip(|window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        t!("skeletal.slot_active_content").into_owned(),
                                    )
                                    .build(window, cx)
                                }),
                        )
                    })
                    .when_some(reveal_badge, |element, (id, label)| {
                        element.child(
                            div()
                                .id(id)
                                .test_support()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t!(label)),
                        )
                    }),
            )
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
                            &owner,
                            reference,
                            disabled,
                            this.link_columns,
                            cx,
                        )
                    }))
                },
            )
            .when_some(state_object.zip(target), |mut element, (object, target)| {
                let disabled = disabled || self.state_disabled;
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
                _ if linked => element.into_any_element(),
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

fn row_label(node: &TreeNode, query: &str) -> (String, Vec<Range<usize>>) {
    let label = if node.name.is_empty() {
        if node.kind == TreeNodeKind::Mesh {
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
        && !highlight_ranges(&node.id, query).is_empty()
    {
        let display = format!("{label} · {}", node.id);
        highlights = highlight_ranges(&display, query);
        display
    } else {
        label
    };
    let label = if let Some(name) = node.restricting_warp.as_deref() {
        format!(
            "{} · {}",
            label,
            t!("skeletal.restricted_bone_tree", name = name)
        )
    } else {
        label
    };
    (label, highlights)
}

fn highlighted_label(label: String, highlights: Vec<Range<usize>>) -> StyledText {
    StyledText::new(label).with_highlights(highlights.into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    }))
}

/// UniformList needs one representative row for its horizontal extent.
/// Measure text and varying columns without constructing offscreen row controls.
pub(super) fn widest_row(
    rows: &[VisibleRow],
    kind: HierarchyKind,
    filter: &TreeFilter,
    link_columns: usize,
    index: &zipzi_editor_core::ObjectIndex,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    let rem = window.rem_size();
    let font_size = rem * 0.75;
    let style = window.text_style();
    let query = filter.query();
    let text_system = window.text_system().clone();
    let plain_width = |text: &str| {
        text.lines()
            .map(|line| {
                text_system
                    .layout_line(line, font_size, &[style.to_run(line.len())], None)
                    .width
            })
            .max()
            .unwrap_or_default()
    };
    rows.iter()
        .enumerate()
        .max_by_key(|(_, row)| {
            let node = &row.node;
            let (label, highlights) = row_label(node, &query);
            let mut width = guides::indent(row.depth).to_pixels(rem)
                + if highlights.is_empty() {
                    plain_width(&label)
                } else {
                    div()
                        .text_xs()
                        .whitespace_nowrap()
                        .child(highlighted_label(label, highlights))
                        .into_any_element()
                        .layout_as_root(
                            size(AvailableSpace::MaxContent, AvailableSpace::MinContent),
                            window,
                            cx,
                        )
                        .width
                };
            if let Some(diagnostic) = &node.diagnostic {
                width += plain_width(&format!(" ⚠ {diagnostic}"));
            }
            if node.visible.is_some() {
                width += compact::rem(2. * compact::HEADER_CONTROL).to_pixels(rem);
            }
            if node.slot_setup_active || row.influence_bone.is_some() {
                width += compact::rem(14.).to_pixels(rem);
            }
            if let Some(object) = node.reference() {
                if kind == HierarchyKind::Bone
                    && matches!(
                        object.kind,
                        zipzi_editor_core::ObjectKind::Bone | zipzi_editor_core::ObjectKind::Slot
                    )
                {
                    width += compact::rem(
                        TREE_LINK_WIDTH * tree_link_columns(index, &object, link_columns) as f32,
                    )
                    .to_pixels(rem);
                }
                if filter.is_active()
                    && filter.revealed.as_ref() == Some(&object)
                    && let Some((_, label)) = filter.reveal_kind.badge()
                {
                    width += plain_width(&t!(label));
                }
            }
            width
        })
        .map(|(index, _)| index)
}

pub(in crate::panels) fn object_row_icon(node: &TreeNode, cx: &App) -> AnyElement {
    let color = crate::theme::tree_object_color(node, None, cx)
        .unwrap_or_else(|| crate::theme::object_icon(node.kind, cx.theme()));
    row_icon(node, None, None, color, cx.theme().font_size)
}

fn row_icon(
    node: &TreeNode,
    model: Option<&zipzi_core::state::DocumentState>,
    thumbnail: Option<Arc<RenderImage>>,
    icon_color: Hsla,
    rem: Pixels,
) -> AnyElement {
    if let Some(image) = thumbnail {
        img(image).size_full().into_any_element()
    } else if node.kind == TreeNodeKind::Skeletal(zipzi_editor_core::ObjectKind::Bone) {
        let icon = model
            .and_then(|model| node.bone_icon_in(model))
            .or(node.bone_icon.as_deref());
        bone_icon(icon, icon_color, rem)
    } else {
        match node.kind {
            TreeNodeKind::Part if node.offscreen => Icon::new(IconName::Layers),
            TreeNodeKind::Group if influences::group_bone(node).is_some() => {
                Icon::default().data(include_bytes!("../../../assets/icons/bone-weights.svg"))
            }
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
        }
        .small()
        .text_color(icon_color)
        .into_any_element()
    }
}
