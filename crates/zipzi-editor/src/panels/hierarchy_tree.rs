mod filter;
mod guides;
mod influences;
mod locking;
mod management;
mod rows;
pub(super) use rows::object_row_icon;
mod selection;
mod state_sweep;
mod visibility;

use super::sorting::{self, SortItem, SortState};
use super::toolbar::{PanelToolbar, PanelToolbarPopover, PanelToolbarSearch};
use crate::{EditorView, t};
pub(crate) use filter::RevealKind;
use filter::{TreeFilter, VisibleRow, highlight_ranges, node_key, visible_rows};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    dock::{BasePanel, Panel, PanelEvent},
    input::{InputEvent, InputState},
    scroll::ScrollableElement,
};
use gpui_kit::{prelude::*, *};
use state_sweep::{StateColumn, StateSweep};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use zipzi_editor_core::{DocumentId, HierarchyKind, TreeNode, TreeNodeKind};

fn bone_icon(name: Option<&str>, color: Hsla, rem: Pixels) -> AnyElement {
    use zipzi_editor_render::bone_icons::{self, ARTWORK_SIZE, MASK_SIZE};
    const TREE_ICON_ARTWORK: Rems = Rems(0.875);
    const TREE_OUTLINE_OPACITY: f32 = 0.40;
    let glyph = name
        .and_then(bone_icons::get)
        .or_else(|| bone_icons::get("bone"))
        .expect("default bone icon");
    let scale = TREE_ICON_ARTWORK.to_pixels(rem).as_f32() / ARTWORK_SIZE;
    let Some(mesh) = glyph.mesh(scale) else {
        return Icon::default()
            .data(glyph.svg())
            .small()
            .text_color(color)
            .into_any_element();
    };
    let masks = mesh.svg_masks();
    // GPUI supersamples SVG masks at device DPI. Identical bounds keep the
    // softer outline on the same center as the fill.
    let layer = |bytes: &[u8], ink| {
        svg()
            .data(bytes)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .text_color(ink)
    };
    div()
        .relative()
        .size(px(scale * MASK_SIZE))
        .flex_shrink_0()
        .child(layer(
            &masks.outline,
            gpui::black().opacity(color.a * TREE_OUTLINE_OPACITY),
        ))
        .child(layer(&masks.fill, color))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::{DevicePixels, SvgSize, TestAppContext, size};
    use zipzi_editor_render::bone_icons::{ARTWORK_SIZE, MASK_SIZE, get};

    #[gpui_kit::test]
    fn bone_tree_icons_rasterize_aligned_antialiased_masks(cx: &mut TestAppContext) {
        cx.read(|cx| {
            let renderer = cx.svg_renderer();
            let scale = 14. / ARTWORK_SIZE;
            for name in ["bone", "star", "circle", "ik"] {
                let mesh = get(name).unwrap().mesh(scale).unwrap();
                let masks = mesh.svg_masks();
                for device_scale in [1., 2.] {
                    let side = (scale * MASK_SIZE * device_scale * 2.) as i32;
                    let side = DevicePixels(side);
                    let rasterize = |mask: &[u8]| {
                        let parsed = renderer.parse_svg(mask).unwrap();
                        renderer
                            .render_parsed(&parsed, SvgSize::ExactSize(size(side, side)))
                            .unwrap()
                    };
                    let fill = rasterize(&masks.fill);
                    let outline = rasterize(&masks.outline);
                    assert_eq!(fill.size(0), outline.size(0));
                    assert_eq!(fill.size(0), size(side, side));
                    for image in [fill, outline] {
                        let pixels = image.as_bytes(0).unwrap();
                        assert_eq!(pixels[3], 0, "{name} must retain transparent padding");
                        assert!(
                            pixels
                                .chunks_exact(4)
                                .any(|pixel| (1..255).contains(&pixel[3])),
                            "{name} needs fractional edge coverage at {device_scale}x"
                        );
                    }
                }
            }
        });
    }
}

#[derive(Clone, Default)]
struct TreeViewState {
    collapsed: HashSet<String>,
    filter: TreeFilter,
    show_influences: Option<bool>,
    known_groups: HashSet<String>,
}

impl TreeViewState {
    fn collapsed_mut<'a>(
        &'a mut self,
        filtered: &'a mut HashSet<String>,
    ) -> &'a mut HashSet<String> {
        if self.filter.is_active() {
            filtered
        } else {
            &mut self.collapsed
        }
    }
}

#[derive(PartialEq, Eq)]
enum TreeRevision {
    Frozen,
    Live {
        layout: zipzi_core::state::ContentId,
        topology: zipzi_core::state::ContentId,
        influences: bool,
    },
}

pub struct HierarchyTreePanel {
    kind: HierarchyKind,
    owner: WeakEntity<EditorView>,
    focus: FocusHandle,
    _observe: Subscription,
    _thumbnails_observe: Subscription,
    view: TreeViewState,
    document_views: HashMap<DocumentId, TreeViewState>,
    filtered_collapsed: HashSet<String>,
    filter_open: bool,
    search: Entity<InputState>,
    search_placeholder: String,
    _search_subscription: Subscription,
    document_id: Option<DocumentId>,
    revision: Option<TreeRevision>,
    influences: influences::Influences,
    last_selection: Option<zipzi_editor_core::ObjectRef>,
    locate_target: Option<zipzi_editor_core::ObjectRef>,
    selection: selection::TreeSelection,
    selection_context: Option<zipzi_editor_core::EditingContextToken>,
    state_sweep: Option<StateSweep>,
    _activation: Subscription,
    nodes: Vec<TreeNode>,
    rows: Rc<Vec<VisibleRow>>,
    rows_dirty: bool,
    widest_row: Option<usize>,
    link_columns: usize,
    scroll: UniformListScrollHandle,
    sorting: Entity<SortState>,
    _sorting_observe: Subscription,
}

impl HierarchyTreePanel {
    pub fn new(
        kind: HierarchyKind,
        owner: WeakEntity<EditorView>,
        thumbnails: Entity<crate::mesh_thumbnails::MeshThumbnails>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            let sorting = SortState::new(owner.clone(), focus.clone(), window, cx);
            let sorting_observe = cx.observe(&sorting, |_, _, cx| cx.notify());
            let panel = match kind {
                HierarchyKind::Part => zipzi_editor_core::PanelKind::PartsTree,
                HierarchyKind::Deformer => zipzi_editor_core::PanelKind::Deformers,
                HierarchyKind::Bone => zipzi_editor_core::PanelKind::BoneTree,
            };
            let observe = crate::invalidation::EditorInvalidation::observe(&owner, panel, cx);
            let thumbnails_observe = cx.observe(&thumbnails, |_, _, cx| cx.notify());
            let search_placeholder = t!("editor.tree_search").into_owned();
            let search =
                cx.new(|cx| InputState::new(window, cx).placeholder(search_placeholder.clone()));
            let search_subscription =
                cx.subscribe(&search, |this: &mut Self, search, event, cx| {
                    if let InputEvent::Change = event {
                        if this.owner.upgrade().is_none_or(|owner| {
                            owner.read(cx).editor.active_id() != this.document_id
                        }) {
                            return;
                        }
                        let query = search.read(cx).value().to_string();
                        if this.view.filter.query != query {
                            this.view.filter.query = query;
                            this.filter_changed(cx);
                        }
                    }
                });
            Self {
                kind,
                owner,
                focus,
                sorting,
                _sorting_observe: sorting_observe,
                _observe: observe,
                _thumbnails_observe: thumbnails_observe,
                view: TreeViewState::default(),
                document_views: HashMap::new(),
                filtered_collapsed: HashSet::new(),
                filter_open: false,
                search,
                search_placeholder,
                _search_subscription: search_subscription,
                document_id: None,
                revision: None,
                influences: Default::default(),
                last_selection: None,
                locate_target: None,
                selection: selection::TreeSelection::default(),
                selection_context: None,
                state_sweep: None,
                _activation: cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                    if !window.is_window_active() {
                        this.cancel_state_sweep(cx);
                        this.set_influence_hover(None, cx);
                    }
                }),
                nodes: Vec::new(),
                rows: Rc::new(Vec::new()),
                rows_dirty: true,
                widest_row: None,
                link_columns: crate::authoring::constraints::management::MAX_TREE_LINK_COLUMNS,
                scroll: UniformListScrollHandle::new(),
            }
        })
    }

    pub(crate) fn locate_object(
        &mut self,
        document: DocumentId,
        object: zipzi_editor_core::ObjectRef,
        reveal: RevealKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_header(window, cx);
        self.request_location(document, object, reveal, cx);
    }

    /// A panel already on screen can be located while its editor is handling input.
    /// Don't read the owner here or transfer keyboard focus away from that input.
    pub(crate) fn request_location(
        &mut self,
        document: DocumentId,
        object: zipzi_editor_core::ObjectRef,
        reveal: RevealKind,
        cx: &mut Context<Self>,
    ) {
        if self.document_id != Some(document) {
            return;
        }
        if self.view.filter.is_active() || matches!(reveal, RevealKind::Created) {
            self.view.filter.revealed = Some(object.clone());
            self.view.filter.reveal_kind = reveal;
            self.rows_dirty = true;
        }
        if !matches!(reveal, RevealKind::Moved) {
            self.last_selection = None;
            self.selection = selection::TreeSelection::default();
        }
        self.locate_target = Some(object);
        cx.notify();
    }

    fn prefix(&self) -> &'static str {
        match self.kind {
            HierarchyKind::Part => "parts",
            HierarchyKind::Deformer => "deformer",
            HierarchyKind::Bone => "bone",
        }
    }

    #[cfg(test)]
    pub(crate) fn sorting_scroll_handle(&self) -> UniformListScrollHandle {
        self.scroll.clone()
    }

    fn object_types(&self) -> &'static [TreeNodeKind] {
        use TreeNodeKind::*;
        use zipzi_editor_core::ObjectKind as K;
        match self.kind {
            HierarchyKind::Part => &[
                Part,
                Mesh,
                WarpDeformer,
                RotationDeformer,
                Skeletal(K::Bone),
            ],
            HierarchyKind::Deformer => &[Mesh, WarpDeformer, RotationDeformer, Skeletal(K::Bone)],
            HierarchyKind::Bone => &[
                Skeletal(K::Bone),
                Skeletal(K::Slot),
                Mesh,
                WarpDeformer,
                Skeletal(K::Placeholder),
                Skeletal(K::ControlShape),
            ],
        }
    }

    fn collapsed(&self) -> &HashSet<String> {
        if self.view.filter.is_active() {
            &self.filtered_collapsed
        } else {
            &self.view.collapsed
        }
    }

    fn filter_changed(&mut self, cx: &mut Context<Self>) {
        self.filtered_collapsed.clear();
        self.view.filter.revealed = None;
        self.rows_dirty = true;
        self.scroll = UniformListScrollHandle::new();
        cx.notify();
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view.filter = TreeFilter::default();
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.filter_changed(cx);
    }

    fn toggle_expanded(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.influences.auto_open.as_deref() == Some(key) {
            self.influences.auto_open = None;
        }
        let collapsed = self.view.collapsed_mut(&mut self.filtered_collapsed);
        if !collapsed.insert(key.to_owned()) {
            collapsed.remove(key);
        }
        self.rows_dirty = true;
        cx.notify();
    }

    fn set_all_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.influences.auto_open = None;
        fn collect(nodes: &[TreeNode], keys: &mut HashSet<String>) {
            for node in nodes {
                if !node.children.is_empty() {
                    if node.kind != TreeNodeKind::Group || node.id != "unowned" {
                        keys.insert(node_key(node));
                    }
                    collect(&node.children, keys);
                }
            }
        }
        let collapsed = self.view.collapsed_mut(&mut self.filtered_collapsed);
        collapsed.clear();
        if !expanded {
            collect(&self.nodes, collapsed);
        }
        self.rows_dirty = true;
        cx.notify();
    }

    fn has_collapsed_rows(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.has_children && self.collapsed().contains(&node_key(&row.node)))
    }

    fn expansion_button(&self, cx: &Context<Self>) -> Button {
        let expanded = self.has_collapsed_rows();
        let document = self.document_id;
        let disabled = self.owner.upgrade().is_none_or(|owner| {
            let state = owner.read(cx);
            state.modal
                || state.editor.is_busy()
                || document.is_none()
                || state.editor.active_id() != document
        });
        let label = if expanded {
            t!("editor.tree_unfold_all")
        } else {
            t!("editor.tree_fold_all")
        };
        crate::ui::compact::header_button(Button::new(SharedString::from(format!(
            "{}-tree-toggle-expansion",
            self.prefix()
        ))))
        .icon(if expanded {
            IconName::ChevronRight
        } else {
            IconName::ChevronDown
        })
        .accessibility_label(label.clone())
        .tooltip(label)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, window, cx| {
            if window.has_active_dialog(cx) || this.document_id != document {
                return;
            }
            let available = this.owner.upgrade().is_some_and(|owner| {
                let state = owner.read(cx);
                !state.modal
                    && !state.editor.is_busy()
                    && document.is_some()
                    && state.editor.active_id() == document
            });
            if available {
                let expanded = this.has_collapsed_rows();
                this.set_all_expanded(expanded, cx);
            }
        }))
    }

    pub(crate) fn sync_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).editor.active_id());
        let context = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).editor.editing_context_token());
        if self.selection_context != context {
            self.selection_context = context;
            self.selection = selection::TreeSelection::default();
            self.cancel_state_sweep(cx);
        }
        let document_changed = self.document_id != target;
        if document_changed {
            self.set_influence_hover(None, cx);
            self.restore_auto_group();
            self.influences = Default::default();
            if let Some(previous) = self.document_id {
                self.document_views.insert(previous, self.view.clone());
            }
            self.view = target
                .and_then(|id| self.document_views.get(&id).cloned())
                .unwrap_or_default();
            self.view.filter.revealed = None;
            self.document_id = target;
            self.revision = None;
            self.last_selection = None;
            self.locate_target = None;
            self.rows_dirty = true;
            self.nodes.clear();
            self.rows = Rc::new(Vec::new());
            self.filtered_collapsed.clear();
            self.filter_open = false;
            self.search.update(cx, |search, cx| {
                search.set_value(self.view.filter.query.clone(), window, cx);
            });
            self.scroll = UniformListScrollHandle::new();
        }
        if self.kind == HierarchyKind::Bone {
            self.sync_weight_target(cx);
        }
        let placeholder = t!("editor.tree_search");
        if self.search_placeholder != placeholder {
            self.search_placeholder = placeholder.to_string();
            self.rows_dirty = true;
            self.revision = None;
            self.search.update(cx, |search, cx| {
                search.set_placeholder(placeholder, window, cx)
            });
        }
    }

    fn focus_target(&self, cx: &App) -> Option<(DocumentId, zipzi_editor_core::ObjectRef)> {
        use zipzi_editor_core::ObjectKind as K;
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        let supported = |o: &zipzi_editor_core::ObjectRef| match o.kind {
            K::Mesh | K::Bone => true,
            K::Part => self.kind == HierarchyKind::Part,
            K::Deformer => self.kind != HierarchyKind::Bone,
            K::Slot | K::Placeholder | K::ControlShape => self.kind == HierarchyKind::Bone,
            _ => false,
        };
        let target = editor
            .workspace_selection()
            .iter()
            .rev()
            .find(|o| supported(o))
            .cloned()
            .or_else(|| {
                editor
                    .timeline_highlighted_objects()
                    .into_iter()
                    .find(supported)
            })?;
        Some((editor.active_id()?, target))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let prefix = self.prefix();
        let object_types = self.object_types();
        let active = self.view.filter.is_active();
        let type_active = !self.view.filter.excluded.is_empty();
        let included = object_types.len() - self.view.filter.excluded.len();
        let filter_label = if type_active {
            t!("editor.tree_visible_types", count = included).into_owned()
        } else {
            t!("editor.tree_filter_types").into_owned()
        };
        let target = self.document_id;
        let panel = cx.weak_entity();
        let mut toolbar = PanelToolbar::new(SharedString::from(format!("{prefix}-panel-toolbar")))
            .control(management::button(self, cx))
            .control(self.expansion_button(cx));
        if self.kind == HierarchyKind::Bone {
            toolbar = toolbar.control(self.influence_button(cx));
        }
        toolbar
            .control(
                PanelToolbarPopover::new(
                    SharedString::from(format!("{prefix}-tree-filter-popover")),
                    Button::new(SharedString::from(format!("{prefix}-tree-filter")))
                        .icon(IconName::ListFilter)
                        .selected(type_active)
                        .when(type_active, |button| button.label(included.to_string()))
                        .accessibility_label(filter_label.clone())
                        .tooltip(filter_label),
                )
                .open(self.filter_open)
                .on_open_change(cx.listener(|this, open, _, cx| {
                    this.filter_open = *open;
                    cx.notify();
                }))
                .content(move |_, _, cx| {
                    let Some(panel) = panel.upgrade() else {
                        return div();
                    };
                    let filter = panel.read(cx).view.filter.clone();
                    let popover = cx.weak_entity();
                    let type_actions = [
                        ("tree-all-types", t!("editor.tree_all_types"), &[][..]),
                        ("tree-no-types", t!("editor.tree_no_types"), object_types),
                    ]
                    .into_iter()
                    .map(|(id, label, excluded)| {
                        let panel = panel.downgrade();
                        let popover = popover.clone();
                        Button::new(id)
                            .label(label)
                            .ghost()
                            .xsmall()
                            .disabled(filter.excluded.len() == excluded.len())
                            .on_click(move |_, _, cx| {
                                _ = panel.update(cx, |this, cx| {
                                    if this.document_id != target {
                                        return;
                                    }
                                    this.view.filter.excluded = excluded.to_vec();
                                    this.filter_changed(cx);
                                });
                                _ = popover.update(cx, |_, cx| cx.notify());
                            })
                    });
                    div()
                        .flex()
                        .flex_col()
                        .gap(crate::ui::compact::rem(crate::ui::compact::GAP))
                        .w(crate::ui::compact::rem(200.))
                        .text_xs()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(t!("editor.tree_filter_types"))
                                .child(div().flex().gap_1().children(type_actions)),
                        )
                        .children(object_types.iter().map(|&kind| {
                            let panel = panel.downgrade();
                            let popover = popover.clone();
                            let label = match kind {
                                TreeNodeKind::Part => t!("editor.tree_type_part"),
                                TreeNodeKind::Mesh => t!("editor.tree_type_mesh"),
                                TreeNodeKind::WarpDeformer => t!("editor.tree_type_warp"),
                                TreeNodeKind::RotationDeformer => {
                                    t!("editor.tree_type_rotation")
                                }
                                TreeNodeKind::Offscreen => t!("editor.tree_type_offscreen"),
                                TreeNodeKind::Skeletal(kind) => {
                                    let key = format!("properties.type_{kind:?}");
                                    t!(&key).into_owned().into()
                                }
                                TreeNodeKind::Group => unreachable!(),
                            };
                            Checkbox::new(SharedString::from(format!("tree-kind-{kind:?}")))
                                .label(label.into_owned())
                                .xsmall()
                                .h(crate::ui::compact::rem(20.))
                                .w_full()
                                .checked(filter.includes(kind))
                                .on_change(move |checked, _, cx| {
                                    _ = panel.update(cx, |this, cx| {
                                        if this.document_id != target {
                                            return;
                                        }
                                        this.view.filter.set_included(kind, *checked);
                                        this.filter_changed(cx);
                                    });
                                    _ = popover.update(cx, |_, cx| cx.notify());
                                })
                        }))
                }),
            )
            .trailing_control(
                super::toolbar::focus_button(
                    SharedString::from(format!("{prefix}-tree-current")),
                    t!("editor.show_selected_object"),
                    self.focus_target(cx).is_none(),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some((document, object)) = this.focus_target(cx)
                        && this.document_id == Some(document)
                    {
                        if this.view.filter.is_active() {
                            this.clear_filter(window, cx);
                        }
                        this.request_location(document, object, RevealKind::Located, cx);
                    }
                })),
            )
            .search(
                PanelToolbarSearch::new(&self.search)
                    .id(SharedString::from(format!("{prefix}-tree-search")))
                    .label(t!("editor.tree_search"))
                    .reset_action(
                        SharedString::from(format!("{prefix}-tree-clear")),
                        t!("editor.tree_clear"),
                        active,
                        cx.listener(|this, _, window, cx| this.clear_filter(window, cx)),
                    ),
            )
    }
}

impl EventEmitter<PanelEvent> for HierarchyTreePanel {}
impl Focusable for HierarchyTreePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for HierarchyTreePanel {
    fn panel_name(&self) -> &'static str {
        self.kind.panel().name()
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}
impl Panel for HierarchyTreePanel {
    fn inner_padding(&self, _: &App) -> bool {
        // The toolbar owns spacing below both single and grouped dock titles.
        false
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t!(self.kind.panel().label())
    }
}

impl crate::docking::header::PanelHeader for HierarchyTreePanel {
    fn header_filtered(&self, _: &App) -> bool {
        self.view.filter.is_active()
    }

    fn render_header(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.toolbar(cx).into_any_element()
    }
}

impl Render for HierarchyTreePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hierarchy = self.kind;
        let prefix = self.prefix();
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let (target, view, selected, selections, disabled, thumbnails) = {
            let state = owner.read(cx);
            (
                state.editor.active_id(),
                state.editor.document().map(|document| document.view()),
                state.editor.workspace_selection().last().cloned(),
                if self.kind == HierarchyKind::Bone
                    && let Some(draft) = state.constraint_draft()
                {
                    draft.highlighted_objects()
                } else {
                    state
                        .editor
                        .workspace_selection()
                        .iter()
                        .cloned()
                        .chain(state.editor.timeline_highlighted_objects())
                        .collect()
                },
                state.modal || state.editor.is_busy(),
                state.mesh_thumbnails.clone(),
            )
        };
        let revision = target.map(|_| match &view {
            Some(view) => TreeRevision::Live {
                layout: view.model().evaluation_layout_id(),
                topology: view.model().canvas_topology_id(),
                // Skinning layout changes when a weight crosses zero.
                influences: self.show_influences(),
            },
            None => TreeRevision::Frozen,
        });
        if self.revision != revision {
            self.revision = revision;
            self.nodes = if let Some(view) = &view {
                let index = view.object_index();
                self.selection.reconcile(&index);
                let mut nodes = view.structure_tree(self.kind);
                if self.show_influences() {
                    influences::append_groups(&mut nodes, &index, &mut self.view);
                }
                nodes
            } else {
                owner.read(cx).editor.structure_tree(self.kind)
            };
            self.rows_dirty = true;
        }
        let locate = self.locate_target.take();
        let selection_changed = self.last_selection != selected;
        let weight_bone = self.influences.reveal.take();
        // Only the input that clicked a link may keep its place in the references.
        // An old cursor must never intercept a later canvas or timeline selection.
        let follow_reference = self
            .selection
            .clicked_reference
            .take()
            .is_some_and(|r| Some(&r) == selected.as_ref() && locate.is_none());
        if let Some(bone) = &weight_bone {
            self.reveal_weight_group(bone);
        }
        if selection_changed || locate.is_some() {
            if locate.is_none() && self.view.filter.revealed.as_ref() != selected.as_ref() {
                self.rows_dirty |= self.view.filter.revealed.take().is_some();
            }
            fn reveal(
                nodes: &[TreeNode],
                target: &zipzi_editor_core::ObjectRef,
                collapsed: &mut HashSet<String>,
            ) -> bool {
                for node in nodes {
                    if influences::group_bone(node).is_some() {
                        continue;
                    }
                    if node.id == target.id && node.reference().as_ref() == Some(target) {
                        return true;
                    }
                    if reveal(&node.children, target, collapsed) {
                        collapsed.remove(&node_key(node));
                        return true;
                    }
                }
                false
            }
            if !follow_reference && let Some(r) = locate.as_ref().or(selected.as_ref()) {
                let collapsed = self.view.collapsed_mut(&mut self.filtered_collapsed);
                let before = collapsed.len();
                reveal(&self.nodes, r, collapsed);
                self.rows_dirty |= before != collapsed.len();
            }
            self.last_selection = selected.clone();
        }
        if self.rows_dirty {
            self.rows = Rc::new(visible_rows(
                &self.nodes,
                self.collapsed(),
                &self.view.filter,
            ));
            self.widest_row = None;
            if self
                .selection
                .cursor
                .as_ref()
                .is_some_and(|key| !self.rows.iter().any(|row| row.key() == *key))
            {
                self.selection.cursor = None;
            }
            self.rows_dirty = false;
            self.set_influence_hover(None, cx);
        }
        if self.widest_row.is_none()
            && !self.rows.is_empty()
            && let Some(index) = owner
                .read(cx)
                .editor
                .document()
                .map(|doc| doc.object_index())
        {
            self.widest_row = rows::widest_row(
                &self.rows,
                self.kind,
                &self.view.filter,
                self.link_columns,
                &index,
                window,
                cx,
            );
        }
        if !follow_reference
            && (selection_changed || locate.is_some())
            && let Some(target) = locate.as_ref().or(selected.as_ref())
            && let Some(i) = self.rows.iter().position(|row| row.is_primary(target))
        {
            if self.selection.cursor.is_none() || self.kind == HierarchyKind::Bone {
                self.selection.cursor = Some(self.rows[i].key());
            }
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
        } else if !follow_reference
            && locate.is_none()
            && let Some(bone) = weight_bone
            && let Some(i) = self
                .rows
                .iter()
                .position(|r| influences::group_bone(&r.node) == Some(&bone))
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
        }
        let rows = self.rows.clone();
        let panel = cx.entity();
        let filtered = self.view.filter.is_active();
        let row_list = rows::TreeRows {
            rows: rows.clone(),
            model: view.map(|view| Rc::new(view.model().clone())),
            document: target,
            selections,
            disabled,
            state_disabled: !owner.read(cx).editor.can_edit_tree_state(),
            filtered,
            query: self.view.filter.query(),
        };
        let theme = cx.theme().clone();

        div()
            .id(SharedString::from(format!("{prefix}-tree-panel")))
            .map(|element| {
                sorting::panel_actions(element, &self.sorting).key_context("ZipziPalette")
            })
            .test_support()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::tree_key_down))
            .when(self.show_influences(), |panel| {
                // A virtualized row can disappear while the pointer is stationary.
                panel
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        this.set_influence_hover(None, cx);
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !hovered {
                            this.set_influence_hover(None, cx);
                        }
                    }))
            })
            .child(if rows.is_empty() {
                div()
                    .id(SharedString::from(format!("{}-tree-empty", prefix)))
                    .test_support()
                    .p_4()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if filtered {
                        t!("editor.tree_no_matches")
                    } else if hierarchy == HierarchyKind::Bone {
                        t!("editor.no_bones")
                    } else if hierarchy == HierarchyKind::Deformer {
                        t!("editor.no_deformers")
                    } else {
                        t!("editor.no_meshes")
                    })
                    .map(|element| management::root_menu(element, cx.weak_entity(), target))
                    .into_any_element()
            } else {
                sorting::scroll_area(
                    uniform_list(
                        SharedString::from(format!("{prefix}-tree-scroll-area")),
                        rows.len(),
                        move |range, window, cx| {
                            panel.update(cx, |this, cx| {
                                row_list.render_range(this, range, &thumbnails, &owner, window, cx)
                            })
                        },
                    ),
                    &self.sorting,
                    &self.scroll,
                    self.rows.len(),
                )
                .flex_1()
                .min_h_0()
                .min_w_0()
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .with_width_from_item(self.widest_row)
                .track_scroll(&self.scroll)
                .map(|list| {
                    crate::ui::compact::scroll_frame(list, &self.scroll)
                        .when(hierarchy == HierarchyKind::Bone, |frame| {
                            let columns = self.link_columns;
                            let panel = cx.weak_entity();
                            frame.on_children_prepainted(move |bounds, window, cx| {
                                if let Some(list) = bounds.first() {
                                    let capacity =
                                        rows::link_capacity(list.size.width, window.rem_size());
                                    if capacity != columns {
                                        let panel = panel.clone();
                                        window.defer(cx, move |_, cx| {
                                            _ = panel.update(cx, |panel, cx| {
                                                if capacity != panel.link_columns {
                                                    panel.link_columns = capacity;
                                                    panel.widest_row = None;
                                                    cx.notify();
                                                }
                                            });
                                        });
                                    }
                                }
                            })
                        })
                        .id(SharedString::from(format!("{prefix}-tree-scroll-frame")))
                        .test_support()
                        .child(
                            deferred(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(12.))
                                    .horizontal_scrollbar(&self.scroll),
                            )
                            .with_priority(1),
                        )
                })
                .into_any_element()
            })
            .when(target.is_some(), |element| {
                element.child(management::root_menu(
                    sorting::drop_target(
                        div()
                            .id(SharedString::from(format!("{prefix}-tree-root-drop")))
                            .test_support()
                            .h(crate::ui::compact::rem(crate::ui::compact::ROW))
                            .flex_shrink_0()
                            .px_3()
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(match hierarchy {
                                HierarchyKind::Bone => t!("editor.tree_drop_bone_root"),
                                HierarchyKind::Deformer => t!("editor.tree_drop_model_space"),
                                HierarchyKind::Part => t!("editor.tree_drop_root"),
                            }),
                        &self.sorting,
                        SortItem::TreeRoot {
                            projection: hierarchy.projection(),
                        },
                        None,
                        cx,
                    ),
                    cx.weak_entity(),
                    target,
                ))
            })
            .child(
                canvas(|_, _, _| (), {
                    let panel = cx.weak_entity();
                    move |_, _, window, _| {
                        let panel = panel.clone();
                        // Run after the row buttons clear their pressed state and before they click.
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && panel
                                    .update(cx, |panel, cx| panel.release_state_sweep(window, cx))
                                    .unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                        });
                    }
                })
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }
}
