//! Explicit post-operation intent. All entry points share the same guarded
//! deferred location; inspection and resource activation remain separate.
use super::*;
use crate::panels::RevealKind;
use zipzi_editor_core::{PaletteProjection, PanelKind};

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
fn panel(object: &ObjectRef, animation: bool, projection: Option<PaletteProjection>) -> PanelKind {
    use ObjectKind as K;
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
    if animation
        && !kind
            .spec()
            .available(zipzi_editor_core::WorkspaceKind::Animation)
    {
        PanelKind::Properties
    } else {
        kind
    }
}
impl EditorView {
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
        use zipzi_editor_core::WorkspaceKind;
        let projection =
            (object.kind == ObjectKind::Deformer).then_some(PaletteProjection::Deformation);
        let mut workspace = self.editor.workspace();
        let mut kind = panel(&object, workspace == WorkspaceKind::Animation, projection);
        if kind == PanelKind::Properties {
            workspace = if workspace == WorkspaceKind::Animation {
                WorkspaceKind::Modeling
            } else {
                WorkspaceKind::Animation
            };
            kind = panel(&object, workspace == WorkspaceKind::Animation, projection);
            self.switch_workspace(workspace, window, cx);
            if self.editor.workspace() != workspace {
                return;
            }
        }
        let Some(expected) = AuthoringContext::capture(&self.editor) else {
            return;
        };
        let Some(dock) = &self.dock else { return };
        dock.show(kind, None, window, cx);
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            if let Some(owner) = owner.upgrade()
                && AuthoringContext::capture(&owner.read(cx).editor) == Some(expected)
            {
                locate(
                    &owner,
                    expected.editing.document,
                    object,
                    projection,
                    RevealKind::Located,
                    window,
                    cx,
                );
            }
        });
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
        if !(result.receipt.kind != zipzi_sdk::PublicationKind::Unchanged) {
            return Ok(None);
        }
        let (object, projection, created, inspect) = match intent {
            AuthoringPresentation::Created { kind, projection } => {
                let Some(object) = result
                    .suggested_selection
                    .iter()
                    .find(|r| r.kind == kind)
                    .cloned()
                else {
                    return Ok(None);
                };
                (object, projection, true, true)
            }
            AuthoringPresentation::Moved { object, projection } => {
                (object, Some(projection), false, false)
            }
            AuthoringPresentation::AfterDelete { candidates } => {
                let index = self.editor.document().unwrap().object_index();
                let Some(object) = candidates.into_iter().find(|r| index.get(r).is_some()) else {
                    return Ok(None);
                };
                (object, None, false, true)
            }
        };
        if inspect {
            if let Some(dock) = &self.dock {
                dock.show(
                    panel(
                        &object,
                        self.editor.editing_context()
                            == Some(zipzi_editor_core::EditingContext::Animation),
                        projection,
                    ),
                    None,
                    window,
                    cx,
                );
            }
            self.inspect_authoring_object(document, object.clone(), false, window, cx)?;
        }
        self.defer_authoring_location(
            document,
            object.clone(),
            projection,
            created,
            inspect,
            window,
            cx,
        );
        Ok(Some(object))
    }
    pub(crate) fn reveal_animation_channel_owner(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = panel(&object, true, None);
        if let Some(dock) = &self.dock
            && kind != PanelKind::Properties
            && !dock.displayed(kind, cx)
        {
            dock.show(kind, None, window, cx);
        }
        self.defer_authoring_location(document, object, None, false, false, window, cx);
    }

    pub(crate) fn defer_authoring_location(
        &self,
        document: DocumentId,
        object: ObjectRef,
        projection: Option<PaletteProjection>,
        created: bool,
        require_inspection: bool,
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
                || (require_inspection
                    && state
                        .editor
                        .active_inspection()
                        .and_then(|i| i.object())
                        .as_ref()
                        != Some(&object))
            {
                return;
            }
            let reveal = if created {
                RevealKind::Created
            } else if require_inspection {
                RevealKind::Located
            } else {
                RevealKind::Moved
            };
            locate(&owner, document, object, projection, reveal, window, cx);
        });
    }
}
fn locate(
    owner: &Entity<EditorView>,
    document: DocumentId,
    object: ObjectRef,
    projection: Option<PaletteProjection>,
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
    let kind = panel(
        &object,
        state.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Animation),
        projection,
    );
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
