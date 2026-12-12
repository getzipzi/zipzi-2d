//! Weight references belong to the panel only. They never enter the document hierarchy.
use super::*;
use crate::ui::compact;
use zipzi_editor_core::{
    CanvasFrame, EditingContext, ObjectIndex, ObjectKind, OverlaySnapshot, RelationKind,
};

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
        let mut seen = HashSet::new();
        let meshes: Vec<_> = index
            .incoming(&node.reference().unwrap())
            .filter(|edge| {
                edge.kind == RelationKind::Skinning && edge.source.kind == ObjectKind::Mesh
            })
            .filter(|edge| seen.insert(&edge.source.id))
            .map(|edge| {
                TreeNode::new(
                    edge.source.id.clone(),
                    index.name(&edge.source).into(),
                    TreeNodeKind::Mesh,
                )
            })
            .collect();
        if meshes.is_empty() {
            continue;
        }
        let mut group = TreeNode::new(
            format!("influences:{}", node.id),
            t!("editor.tree_influences", count = meshes.len()).into_owned(),
            TreeNodeKind::Group,
        );
        if state.known_groups.insert(node.id.clone()) {
            state.collapsed.insert(node_key(&group));
        }
        group.children = meshes;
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
        let target = editor
            .weight_edit_target()
            .filter(|_| editor.editing_context() == Some(EditingContext::Modeling));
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
        mesh: &str,
        entered: bool,
        cx: &mut Context<Self>,
    ) {
        let target = (bone.to_owned(), mesh.to_owned());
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
        let Some((bone, mesh_id)) = &self.influences.hovered else {
            return;
        };
        if !self.show_influences()
            || owner.editor.active_id() != self.document_id
            || !owner.editor.has_presented_frame(Some(frame.version))
            || !frame.geometry.mesh_visible(mesh_id)
        {
            return;
        }
        let Some(doc) = owner.editor.document() else {
            return;
        };
        let model = doc.skeletal_document();
        let Some(skin) = model.mesh(mesh_id).and_then(|m| m.skinning.as_ref()) else {
            return;
        };
        let Some(mesh) = frame.geometry.mesh(mesh_id) else {
            return;
        };
        let mut values: HashMap<_, _> = mesh
            .vertices
            .iter()
            .map(|&(id, p)| (id, (frame.transform.to_viewport(p), 0)))
            .collect();
        for vertex in &skin.vertices {
            let Some((_, rgba)) = values.get_mut(&vertex.vertex_id) else {
                continue;
            };
            let w = zipzi_core::skeleton::weights::bone_weight(vertex, bone).clamp(0., 1.);
            // Cool to warm, with a dimmer base so unweighted areas retain the artwork.
            let color =
                zipzi_sdk::skin_weights::mixed_weight_rgba(&[(0x3573e5, 1. - w), (0xff922b, w)]);
            *rgba = (color & 0xffffff00) | (88. + 136. * w) as u32;
        }
        overlay.weight_triangles = mesh
            .triangles
            .iter()
            .filter_map(|tri| {
                let [a, b, c] = tri.map(|id| values.get(&id));
                Some([*a?, *b?, *c?])
            })
            .collect();
        overlay.weight_pies.clear();
    }
}
