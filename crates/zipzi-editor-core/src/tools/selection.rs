//! Selection scope is derived per gesture. There is no sticky point-edit mode.
use super::{ToolController, ToolId};
use crate::{CanvasScene, ComponentRef, Document, Editor, ObjectKind, ObjectRef, ObjectStateIndex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanvasObjectTarget {
    #[default]
    Mesh,
    Bone,
    Deformer,
}

impl CanvasObjectTarget {
    pub(crate) fn primary(object: Option<&ObjectRef>) -> Option<Self> {
        match object?.kind {
            ObjectKind::Mesh => Some(Self::Mesh),
            ObjectKind::Bone => Some(Self::Bone),
            ObjectKind::Deformer => Some(Self::Deformer),
            _ => None,
        }
    }
}

/// Immutable for the duration of one marquee, lasso or select-all operation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionScope {
    Objects(CanvasObjectTarget),
    Points,
}

pub(crate) fn mesh_selection(objects: &[ObjectRef]) -> bool {
    !objects.is_empty() && objects.iter().all(|o| o.kind == ObjectKind::Mesh)
}

impl SelectionScope {
    /// Hidden, isolated-out and locked meshes have no selectable vertices.
    pub(crate) fn for_scene(
        self,
        scene: &CanvasScene,
        objects: &[ObjectRef],
        locks: &ObjectStateIndex,
    ) -> Self {
        if self == Self::Points
            && mesh_selection(objects)
            && !objects
                .iter()
                .any(|o| scene.mesh_points_available(o, locks))
        {
            Self::Objects(CanvasObjectTarget::Mesh)
        } else {
            self
        }
    }

    pub(crate) fn resolve(objects: &[ObjectRef], target: CanvasObjectTarget) -> Self {
        if mesh_selection(objects) {
            Self::Points
        } else {
            Self::Objects(target)
        }
    }
}

fn warp_selection(document: &Document) -> bool {
    let selection = &document.context().selections;
    if selection
        .first()
        .is_none_or(|o| o.kind != ObjectKind::Deformer)
    {
        return false;
    }
    let model = document.model();
    selection.iter().all(|o| {
        o.kind == ObjectKind::Deformer && model.transform(&o.id).is_some_and(|t| t.warp().is_some())
    })
}

impl ToolController {
    pub(crate) fn has_selected_points(&self) -> bool {
        matches!(self.active, ToolId::Select | ToolId::Lasso)
            && !self.manual_active()
            && !self.components.is_empty()
    }

    pub(crate) fn show_points(&self, document: &Document) -> bool {
        !matches!(self.active, ToolId::Select | ToolId::Lasso)
            || mesh_selection(&document.context().selections)
            || warp_selection(document)
    }

    fn object_target(&self, document: &Document) -> CanvasObjectTarget {
        CanvasObjectTarget::primary(document.context().selection.as_ref())
            .unwrap_or(self.selection_target)
    }

    pub(super) fn region_scope(&mut self, document: &Document) -> SelectionScope {
        self.remember_target(document);
        // A Warp can be manipulated as a whole until a control is selected.
        if self.has_selected_points() && warp_selection(document) {
            return SelectionScope::Points;
        }
        SelectionScope::resolve(&document.context().selections, self.selection_target)
    }

    pub(crate) fn remember_target(&mut self, document: &Document) {
        self.selection_target = self.object_target(document);
    }
}

impl Editor {
    /// Explicitly selected components, independent of inspector defaults or hover.
    pub fn canvas_components(&self) -> &[ComponentRef] {
        if self.editing_context() == Some(crate::EditingContext::Animation) {
            if self.active_tool() == ToolId::BoneWeights {
                return self
                    .active_session()
                    .map_or(&[], |s| &s.animation.tools.components);
            }
            return self.animation().map_or(&[], |a| &a.selection.vertices);
        }
        let Some(session) = self.active_session() else {
            return &[];
        };
        let tools = &session.modeling.tools;
        if tools.manual_active() || !tools.show_points(session.document()) {
            return &[];
        }
        &tools.components
    }

    pub fn canvas_object_target(&self) -> CanvasObjectTarget {
        self.active_session().map_or(Default::default(), |s| {
            if self.editing_context() == Some(crate::EditingContext::Animation) {
                CanvasObjectTarget::primary(self.workspace_selection().last())
                    .unwrap_or(s.animation.selection_target)
            } else {
                s.modeling.tools.object_target(&s.document)
            }
        })
    }
}
