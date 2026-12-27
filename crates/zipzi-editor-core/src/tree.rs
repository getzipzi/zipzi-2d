//! Read-only projections for organization, deformation and skeletal slot contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyKind {
    Part,
    Deformer,
    Bone,
}

impl HierarchyKind {
    pub fn panel(self) -> crate::PanelKind {
        match self {
            Self::Part => crate::PanelKind::PartsTree,
            Self::Deformer => crate::PanelKind::Deformers,
            Self::Bone => crate::PanelKind::BoneTree,
        }
    }

    pub fn projection(self) -> crate::PaletteProjection {
        match self {
            Self::Part => crate::PaletteProjection::Organization,
            Self::Deformer => crate::PaletteProjection::Deformation,
            Self::Bone => crate::PaletteProjection::Skeleton,
        }
    }
}

pub(crate) struct TreeProjection {
    pub index: std::sync::Arc<crate::ObjectIndex>,
    pub nodes: Vec<TreeNode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeNodeKind {
    Group,
    Offscreen,
    Part,
    Mesh,
    WarpDeformer,
    Skeletal(crate::ObjectKind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub id: String,
    pub name: String,
    pub kind: TreeNodeKind,
    pub diagnostic: Option<String>,
    /// Display label of the nearest geometry Warp that excludes this bone from the solver.
    pub restricting_warp: Option<String>,
    /// The drawable is an imported Region backed by native mesh geometry.
    pub region: bool,
    /// Setup selection from the rig evaluator, independent of editor visibility.
    pub slot_setup_active: bool,
    pub bone_icon: Option<String>,
    pub display_color: Option<[u8; 3]>,
    pub display_opacity: u8,
    pub triangles: Option<usize>,
    pub visible: Option<bool>,
    pub offscreen: bool,
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    pub fn new(id: String, name: String, kind: TreeNodeKind) -> Self {
        Self {
            id,
            name,
            kind,
            diagnostic: None,
            restricting_warp: None,
            region: false,
            slot_setup_active: false,
            bone_icon: None,
            display_color: None,
            display_opacity: 255,
            triangles: None,
            visible: None,
            offscreen: false,
            children: Vec::new(),
        }
    }
}

impl TreeNode {
    pub fn bone_icon_in<'a>(&self, model: &'a zipzi_core::state::DocumentState) -> Option<&'a str> {
        let record = model.bone_record(&self.id)?;
        Some(
            record
                .display
                .as_ref()
                .map(|d| d.icon.as_str())
                .filter(|icon| !icon.is_empty())
                .unwrap_or(if record.bone.length == 0. {
                    "cross"
                } else {
                    "bone"
                }),
        )
    }

    /// Read presentation from the current document while retaining the tree layout.
    pub fn display_color_and_opacity(
        &self,
        model: &zipzi_core::state::DocumentState,
    ) -> (Option<[u8; 3]>, u8) {
        if self.kind == TreeNodeKind::Skeletal(crate::ObjectKind::Bone) {
            let color =
                crate::property::display_color::read(model, crate::ObjectKind::Bone, &self.id);
            let opacity = model
                .bone_record(&self.id)
                .and_then(|record| record.display.as_ref())
                .and_then(|display| display.color)
                .map_or(255, |color| color as u8);
            (color, opacity)
        } else {
            (model.editor_state().get(&self.id).display_color, 255)
        }
    }

    pub fn reference(&self) -> Option<crate::ObjectRef> {
        use crate::ObjectKind as K;
        let kind = match self.kind {
            TreeNodeKind::Group => return None,
            TreeNodeKind::Part => K::Part,
            TreeNodeKind::Offscreen => K::Offscreen,
            TreeNodeKind::Mesh => K::Mesh,
            TreeNodeKind::Skeletal(kind) => kind,
            _ => K::Deformer,
        };
        Some(crate::ObjectRef::new(kind, &self.id))
    }
}

/// Keep source order among siblings. Broken references become roots so an
/// incomplete model still leaves every object visible in the palettes.
pub(crate) fn nest_nodes(nodes: Vec<TreeNode>, parents: Vec<Option<usize>>) -> Vec<TreeNode> {
    let mut children = vec![Vec::new(); nodes.len()];
    let mut roots = Vec::new();
    for (index, parent) in parents.into_iter().enumerate() {
        if let Some(parent) = parent.filter(|&parent| parent < nodes.len() && parent != index) {
            children[parent].push(index);
        } else {
            roots.push(index);
        }
    }

    fn take_tree(
        index: usize,
        nodes: &mut [Option<TreeNode>],
        children: &[Vec<usize>],
    ) -> Option<TreeNode> {
        let mut node = nodes[index].take()?;
        node.children = children[index]
            .iter()
            .filter_map(|&child| take_tree(child, nodes, children))
            .collect();
        Some(node)
    }

    let mut nodes: Vec<_> = nodes.into_iter().map(Some).collect();
    let mut result: Vec<_> = roots
        .into_iter()
        .filter_map(|index| take_tree(index, &mut nodes, &children))
        .collect();
    // SDK validation rejects cycles, but do not silently drop their objects if
    // an incomplete candidate document is ever displayed here.
    for index in 0..nodes.len() {
        if let Some(node) = take_tree(index, &mut nodes, &children) {
            result.push(node);
        }
    }
    result
}
