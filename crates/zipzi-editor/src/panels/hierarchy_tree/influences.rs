//! Weight references belong to the panel only. They never enter the document hierarchy.
use super::*;
use crate::ui::compact;
use zipzi_editor_core::{CanvasFrame, ObjectIndex, ObjectKind, OverlaySnapshot};

#[derive(Default)]
pub(super) struct Influences {
    // Keep the explicit pick separate from the tool's computed default bone.
    target: Option<(String, Option<String>)>,
    pub reveal: Option<String>,
    pub auto_open: Option<String>,
    hovered: Option<(String, String)>,
}

pub(super) fn group_bone(node: &TreeNode) -> Option<&str> {
    if node.kind != TreeNodeKind::Group {
        return None;
    }
    node.id.strip_prefix("influences:")
}

pub(super) fn append_groups(
    nodes: &mut [TreeNode],
    index: &ObjectIndex,
    state: &mut TreeViewState,
) {
    for node in nodes {
        if node.kind != TreeNodeKind::Skeletal(ObjectKind::Bone) {
            continue;
        }
        append_groups(&mut node.children, index, state);
        let targets: Vec<_> = index
            .skinning_targets(&node.reference().unwrap())
            .map(|target| {
                let kind = if target.kind == ObjectKind::Deformer {
                    TreeNodeKind::WarpDeformer
                } else {
                    TreeNodeKind::Mesh
                };
                TreeNode::new(target.id.clone(), index.name(target).into(), kind)
            })
            .collect();
        if targets.is_empty() {
            continue;
        }
        let mut group = TreeNode::new(
            format!("influences:{}", node.id),
            t!("editor.tree_influences", count = targets.len()).into_owned(),
            TreeNodeKind::Group,
        );
        if state.known_groups.insert(node.id.clone()) {
            state.collapsed.insert(node_key(&group));
        }
        group.children = targets;
        // Keep the link next to its bone even when the expanded subtree spans many screens.
        node.children.insert(0, group);
    }
}

impl HierarchyTreePanel {
    pub(crate) fn has_influence_hover(&self) -> bool {
        self.influences.hovered.is_some()
    }

    pub(super) fn show_influences(&self) -> bool {
        self.kind == HierarchyKind::Bone
            && self
                .view
                .show_influences
                .unwrap_or(self.influences.target.is_some())
    }

    pub(super) fn influence_button(&self, cx: &Context<Self>) -> Button {
        let document = self.document_id;
        let label = t!("editor.tree_show_influences");
        let disabled = self.owner.upgrade().is_none_or(|owner| {
            let state = owner.read(cx);
            document.is_none() || state.modal || state.editor.is_busy()
        });
        compact::header_button(compact::toggle(
            Button::new("bone-tree-influences"),
            self.show_influences(),
        ))
        .icon(Icon::default().data(include_bytes!("../../../assets/icons/bone-weights.svg")))
        .accessibility_label(label.clone())
        .tooltip(label)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, window, cx| {
            if window.has_active_dialog(cx) || this.document_id != document {
                return;
            }
            let Some(owner) = this.owner.upgrade() else {
                return;
            };
            let state = owner.read(cx);
            if state.modal || state.editor.is_busy() || state.editor.active_id() != document {
                return;
            }
            this.view.show_influences = Some(!this.show_influences());
            this.restore_auto_group();
            this.influences.reveal = None;
            if this.show_influences() && this.influences.target.is_some() {
                this.influences.reveal = state.editor.bone_weight_controls().map(|c| c.active);
            }
            this.set_influence_hover(None, cx);
            cx.notify();
        }))
    }

    pub(super) fn sync_weight_target(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let editor = &owner.read(cx).editor;
        let target = editor.weight_edit_target();
        if self
            .influences
            .target
            .as_ref()
            .map(|(mesh, pick)| (mesh.as_str(), pick.as_deref()))
            == target
        {
            return;
        }
        self.restore_auto_group();
        self.influences.target = target.map(|(mesh, pick)| (mesh.into(), pick.map(str::to_owned)));
        self.influences.reveal = if self.show_influences() && target.is_some() {
            editor
                .bone_weight_controls()
                .map(|controls| controls.active)
        } else {
            None
        };
        cx.notify();
    }

    pub(super) fn restore_auto_group(&mut self) {
        if let Some(key) = self.influences.auto_open.take() {
            self.view.collapsed.insert(key);
            self.rows_dirty = true;
        }
    }

    pub(super) fn reveal_weight_group(&mut self, bone: &str) {
        fn open(nodes: &[TreeNode], bone: &str, collapsed: &mut HashSet<String>) -> Option<String> {
            for node in nodes {
                if group_bone(node) == Some(bone) {
                    return Some(node_key(node));
                }
                if let Some(key) = open(&node.children, bone, collapsed) {
                    collapsed.remove(&node_key(node));
                    return Some(key);
                }
            }
            None
        }
        let collapsed = self.view.collapsed_mut(&mut self.filtered_collapsed);
        if let Some(key) = open(&self.nodes, bone, collapsed) {
            if collapsed.remove(&key) && !self.view.filter.is_active() {
                self.influences.auto_open = Some(key);
            }
            self.rows_dirty = true;
        }
    }

    pub(super) fn set_influence_hover(
        &mut self,
        next: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.influences.hovered != next {
            self.influences.hovered = next;
            if let Some(owner) = self.owner.upgrade()
                && let Some(dock) = &owner.read(cx).dock
            {
                let surfaces: Vec<_> = dock.viewport_surfaces().map(Entity::entity_id).collect();
                for surface in surfaces {
                    App::notify(cx, surface);
                }
            }
        }
    }

    pub(super) fn hover_influence(
        &mut self,
        bone: &str,
        id: &str,
        entered: bool,
        cx: &mut Context<Self>,
    ) {
        let target = (bone.to_owned(), id.to_owned());
        if entered || self.influences.hovered.as_ref() == Some(&target) {
            self.set_influence_hover(entered.then_some(target), cx);
        }
    }

    /// Use the displayed pose and stable vertex IDs. Never change the brush or selection on hover.
    pub(crate) fn preview_influence(
        &self,
        owner: &EditorView,
        frame: &CanvasFrame,
        overlay: &mut OverlaySnapshot,
    ) {
        let Some((bone, target)) = &self.influences.hovered else {
            return;
        };
        if !self.show_influences()
            || owner.editor.picking_weight_bones()
            || owner.editor.active_id() != self.document_id
            || !owner.editor.has_presented_frame(Some(frame.version))
        {
            return;
        }
        let Some(doc) = owner.editor.document() else {
            return;
        };
        frame.preview_bone_influence(doc, bone, target, overlay);
    }
}
