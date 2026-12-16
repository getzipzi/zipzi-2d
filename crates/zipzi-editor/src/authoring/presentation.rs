//! Selection belongs to the core editor. Following a selection only moves visible
//! rows. Explicit navigation and editing commands can also change the dock.
use super::*;
use crate::panels::RevealKind;
use zipzi_editor_core::{PaletteProjection, PanelKind, WorkspaceKind};

#[derive(Clone)]
pub(crate) enum AuthoringPresentation {
    Created {
        kind: ObjectKind,
        projection: Option<PaletteProjection>,
    },
    Moved {
        object: ObjectRef,
        projection: PaletteProjection,
    },
    AfterDelete {
        candidates: Vec<ObjectRef>,
    },
}
fn primary_panel(
    object: &ObjectRef,
    workspace: WorkspaceKind,
    projection: Option<PaletteProjection>,
) -> PanelKind {
    use ObjectKind as K;
    let animation = workspace == WorkspaceKind::Animation;
    let kind = match object.kind {
        K::Skin => PanelKind::Skins,
        K::RigConstraint => PanelKind::Constraints,
        K::Slot | K::ControlShape | K::Placeholder => PanelKind::BoneTree,
        K::Bone if projection.is_none() => PanelKind::BoneTree,
        K::Mesh | K::Bone if projection == Some(PaletteProjection::Skeleton) => PanelKind::BoneTree,
        K::Parameter | K::ParameterGroup => PanelKind::Parameters,
        K::Bone | K::Part | K::Mesh | K::Deformer | K::Offscreen => {
            if projection == Some(PaletteProjection::Deformation) {
                PanelKind::Deformers
            } else {
                PanelKind::PartsTree
            }
        }
        K::MeshBinding | K::SceneBinding | K::GlueBinding | K::BindingAxis | K::BindingSample => {
            PanelKind::Keyforms
        }
        K::BlendBinding | K::BlendConstraint | K::BlendKeyTable => PanelKind::BlendShapes,
        K::Glue | K::GlueVertexPair => PanelKind::Glue,
        K::DrawOrderGroup => PanelKind::DrawOrder,
        K::Texture | K::Attachment => PanelKind::Resources,
        K::Motion
        | K::MotionGroup
        | K::MotionRegistration
        | K::MotionTrack
        | K::MotionKey
        | K::MotionEvent => {
            if animation {
                PanelKind::AnimationMotions
            } else {
                PanelKind::Relations
            }
        }
        K::Expression | K::ExpressionEntry => {
            if animation {
                PanelKind::AnimationExpressions
            } else {
                PanelKind::Relations
            }
        }
        K::Physics | K::PhysicsGroup | K::PhysicsInput | K::PhysicsOutput | K::PhysicsNode => {
            if animation {
                PanelKind::AnimationPhysics
            } else {
                PanelKind::Properties
            }
        }
        K::Pose | K::PoseGroup | K::PoseEntry | K::PoseLink => {
            if animation {
                PanelKind::AnimationPose
            } else {
                PanelKind::Pose
            }
        }
        K::Document => PanelKind::Properties,
        K::ModelParameterGroup
        | K::ModelParameterMember
        | K::ModelHitArea
        | K::CdiCombinedSet
        | K::CdiCombinedMember
        | K::Unresolved => PanelKind::Relations,
    };
    if kind.spec().available(workspace) {
        kind
    } else {
        PanelKind::Properties
    }
}

// A deferred request never opens a panel. Only creation can leave a pending
// location in a tab covered by Properties, for when the user returns to it.
#[derive(Clone, Copy)]
enum Location {
    Follow,
    Inspected,
    Created,
    Moved,
}

impl EditorView {
    fn object_panel(&self, object: &ObjectRef, projection: Option<PaletteProjection>) -> PanelKind {
        primary_panel(object, self.editor.workspace(), projection)
    }

    /// A row click already establishes the user's position in the source list.
    /// Only other visible panels should scroll in response.
    pub(crate) fn inspect_panel_object(
        &mut self,
        document: DocumentId,
        object: &ObjectRef,
        source: PanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.editor
            .inspect_authoring_object(document, object.clone())?;
        if self.object_panel(object, None) != source {
            self.reveal_visible_object(document, object, window, cx);
        }
        Ok(())
    }

    /// Only explicit navigation and editing actions may activate another tab.
    pub(crate) fn show_panel(&self, kind: PanelKind, window: &mut Window, cx: &mut App) {
        if let Some(dock) = &self.dock
            && kind.spec().available_in_layout(
                self.editor.workspace(),
                self.editor.function_editor_enabled(),
            )
            && !dock.displayed(kind, cx)
        {
            dock.show(kind, None, window, cx);
        }
    }

    pub(crate) fn show_object_properties(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.editor.inspect_authoring_object(document, object)?;
        self.show_panel(PanelKind::Properties, window, cx);
        Ok(())
    }

    /// Text entry is an explicit edit command. Ordinary inspection preserves focus.
    pub(crate) fn edit_object_properties(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.show_object_properties(document, object.clone(), window, cx)?;
        if let Some(dock) = &self.dock {
            let panel = dock.properties.downgrade();
            let context = AuthoringContext::capture(&self.editor);
            window.defer(cx, move |window, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.focus_authoring_object(context, document, &object, window, cx);
                });
            });
        }
        Ok(())
    }

    /// An explicit link (for example, a skin mapping or constraint icon) targets
    /// one collection. Do not also open the inspector over that collection.
    pub(crate) fn show_object(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        projection: Option<PaletteProjection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.editor
            .inspect_authoring_object(document, object.clone())?;
        let kind = self.object_panel(&object, projection);
        self.show_panel(kind, window, cx);
        self.defer_location(document, object, kind, Location::Inspected, window, cx);
        Ok(())
    }

    pub(crate) fn locate_property_reference(
        &mut self,
        expected: AuthoringContext,
        object: ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if AuthoringContext::capture(&self.editor) != Some(expected) {
            return;
        }
        let projection =
            (object.kind == ObjectKind::Deformer).then_some(PaletteProjection::Deformation);
        let mut workspace = self.editor.workspace();
        let mut kind = primary_panel(&object, workspace, projection);
        if kind == PanelKind::Properties {
            workspace = if workspace == WorkspaceKind::Animation {
                WorkspaceKind::Modeling
            } else {
                WorkspaceKind::Animation
            };
            kind = primary_panel(&object, workspace, projection);
            if kind == PanelKind::Properties {
                return;
            }
            if !self.editor.function_editor_enabled() {
                self.switch_workspace(workspace, window, cx);
                if self.editor.workspace() != workspace {
                    return;
                }
            }
        }
        self.show_panel(kind, window, cx);
        self.defer_location(
            expected.editing.document,
            object,
            kind,
            Location::Follow,
            window,
            cx,
        );
    }

    pub(crate) fn present_authoring_result(
        &mut self,
        document: DocumentId,
        result: &OperationResult,
        intent: AuthoringPresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<ObjectRef>> {
        anyhow::ensure!(
            self.editor.active_id() == Some(document),
            "Document changed"
        );
        if result.receipt.kind == zipzi_sdk::PublicationKind::Unchanged {
            return Ok(None);
        }
        let object = match intent {
            AuthoringPresentation::Created { kind, projection } => {
                let Some(object) = result
                    .suggested_selection
                    .iter()
                    .find(|r| r.kind == kind)
                    .cloned()
                else {
                    return Ok(None);
                };
                self.show_created_object(document, object.clone(), projection, window, cx)?;
                object
            }
            AuthoringPresentation::Moved { object, projection } => {
                self.reveal_moved_object(document, object.clone(), Some(projection), window, cx);
                object
            }
            AuthoringPresentation::AfterDelete { candidates } => {
                let index = self.editor.document().unwrap().object_index();
                let Some(object) = candidates.into_iter().find(|r| index.get(r).is_some()) else {
                    return Ok(None);
                };
                self.editor
                    .inspect_authoring_object(document, object.clone())?;
                let kind = self.object_panel(&object, None);
                self.defer_location(
                    document,
                    object.clone(),
                    kind,
                    Location::Inspected,
                    window,
                    cx,
                );
                object
            }
        };
        Ok(Some(object))
    }

    pub(crate) fn show_created_object(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        projection: Option<PaletteProjection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.editor
            .inspect_authoring_object(document, object.clone())?;
        let kind = self.object_panel(&object, projection);
        self.show_panel(kind, window, cx);
        self.show_panel(PanelKind::Properties, window, cx);
        self.defer_location(document, object, kind, Location::Created, window, cx);
        Ok(())
    }

    pub(crate) fn reveal_moved_object(
        &self,
        document: DocumentId,
        object: ObjectRef,
        projection: Option<PaletteProjection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.object_panel(&object, projection);
        self.defer_location(document, object, kind, Location::Moved, window, cx);
    }

    pub(crate) fn reveal_canvas_selection(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(document), Some(object)) = (
            self.editor.active_id(),
            self.editor.workspace_selection().last(),
        ) {
            self.reveal_visible_object(document, object, window, cx);
        }
    }

    /// A repeated click may leave workspace_selection unchanged. Locate the
    /// primary row in each visible projection, even with different filters.
    pub(crate) fn reveal_visible_object(
        &self,
        document: DocumentId,
        object: &ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ObjectKind as K;
        let Some(dock) = &self.dock else { return };
        let (parts, bones, deformers) = match object.kind {
            K::Mesh | K::Bone => (true, true, true),
            K::Part => (true, false, false),
            K::Deformer => (true, false, true),
            K::Slot | K::Placeholder | K::ControlShape => (false, true, false),
            _ => {
                let kind = self.object_panel(object, None);
                if kind != PanelKind::Properties && dock.displayed(kind, cx) {
                    self.defer_location(
                        document,
                        object.clone(),
                        kind,
                        Location::Follow,
                        window,
                        cx,
                    );
                }
                return;
            }
        };
        for (supported, kind, tree) in [
            (parts, PanelKind::PartsTree, &dock.part_tree),
            (bones, PanelKind::BoneTree, &dock.bone_tree),
            (deformers, PanelKind::Deformers, &dock.deformer_tree),
        ] {
            if supported && dock.displayed(kind, cx) {
                tree.update(cx, |tree, cx| {
                    tree.request_location(document, object.clone(), RevealKind::Located, cx)
                });
            }
        }
    }

    fn defer_location(
        &self,
        document: DocumentId,
        object: ObjectRef,
        kind: PanelKind,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let expected = AuthoringContext::capture(&self.editor);
        window.defer(cx, move |window, cx| {
            let Some(owner) = owner.upgrade() else { return };
            let state = owner.read(cx);
            if AuthoringContext::capture(&state.editor) != expected
                || state.editor.active_id() != Some(document)
                || (!matches!(location, Location::Created)
                    && !state
                        .dock
                        .as_ref()
                        .is_some_and(|dock| dock.displayed(kind, cx)))
                || (matches!(location, Location::Inspected | Location::Created)
                    && state
                        .editor
                        .active_inspection()
                        .and_then(|i| i.object())
                        .as_ref()
                        != Some(&object))
            {
                return;
            }
            let reveal = match location {
                Location::Created => RevealKind::Created,
                Location::Moved => RevealKind::Moved,
                Location::Follow | Location::Inspected => RevealKind::Located,
            };
            locate(&owner, document, object, kind, reveal, window, cx);
        });
    }
}
fn locate(
    owner: &Entity<EditorView>,
    document: DocumentId,
    object: ObjectRef,
    kind: PanelKind,
    reveal: RevealKind,
    window: &mut Window,
    cx: &mut App,
) {
    let state = owner.read(cx);
    if state.editor.active_id() != Some(document)
        || state
            .editor
            .document()
            .is_none_or(|doc| doc.object_index().get(&object).is_none())
    {
        return;
    }
    let Some(dock) = &state.dock else { return };
    let bone = dock.bone_tree.clone();
    let parts = dock.part_tree.clone();
    let deformer = dock.deformer_tree.clone();
    let parameters = dock.parameters.clone();
    let motions = dock.animation_motions.clone();
    let expressions = dock.animation_expressions.clone();
    let document_panel = dock.document_panels.get(&kind).cloned();
    let animation_panel = dock.animation_inspectors.get(&kind).cloned();
    match kind {
        PanelKind::BoneTree => bone.update(cx, |p, cx| {
            p.locate_object(document, object, reveal, window, cx)
        }),
        PanelKind::PartsTree => parts.update(cx, |p, cx| {
            p.locate_object(document, object, reveal, window, cx)
        }),
        PanelKind::Deformers => deformer.update(cx, |p, cx| {
            p.locate_object(document, object, reveal, window, cx)
        }),
        PanelKind::Parameters => parameters.update(cx, |p, cx| {
            p.locate_moved_object(document, &object, window, cx)
        }),
        PanelKind::AnimationMotions => {
            motions.update(cx, |p, cx| p.locate_object(document, &object, cx))
        }
        PanelKind::AnimationExpressions => {
            expressions.update(cx, |p, cx| p.locate_object(document, &object, cx))
        }
        _ => {
            if let Some(p) = document_panel {
                p.update(cx, |p, cx| p.locate_object(document, object, cx));
            } else if let Some(p) = animation_panel {
                p.update(cx, |p, cx| p.locate_object(document, &object, cx));
            }
        }
    }
}
