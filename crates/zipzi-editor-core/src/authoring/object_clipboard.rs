//! Per-document, non-persistent clipboard and selection checkpoints. The SDK
//! owns model history. Weak write-set handles let discarded steps expire.
use super::*;
use crate::animation::AnimationSelection;
use crate::{CommandTarget, EditingContext, PanelKind};
use anyhow::{Result, ensure};
use std::borrow::Cow;
use std::{
    collections::{BTreeMap, HashSet},
    sync::Weak,
};
use zipzi_core::state::{ContentId, DocumentState, PasteDestination, PasteOutcome, WriteSet};
use zipzi_sdk::PublicationKind;

#[derive(Default)]
pub(in crate::document) struct ObjectClipboardState {
    captured: Option<Capture>,
    last: Option<Placement>,
    history: Vec<PasteSelection>,
    pending_animation: Option<AnimationSelection>,
}

#[derive(Clone, PartialEq, Eq)]
enum CopyScope {
    Drawing(String),
    MotionContent,
    Selected,
    Subtrees,
}

impl ObjectKind {
    pub fn is_reference_metadata(self) -> bool {
        matches!(
            self,
            Self::ModelParameterGroup
                | Self::ModelParameterMember
                | Self::ModelHitArea
                | Self::CdiCombinedSet
                | Self::CdiCombinedMember
        )
    }
    pub fn is_library_object(self) -> bool {
        self.library_panel().is_some()
    }
    pub fn library_panel(self) -> Option<PanelKind> {
        match self {
            Self::MotionGroup | Self::MotionRegistration | Self::Motion | Self::MotionTrack => {
                Some(PanelKind::AnimationMotions)
            }
            Self::Expression | Self::ExpressionEntry => Some(PanelKind::AnimationExpressions),
            Self::PoseGroup | Self::PoseEntry | Self::PoseLink => Some(PanelKind::AnimationPose),
            Self::PhysicsGroup | Self::PhysicsInput | Self::PhysicsOutput => {
                Some(PanelKind::AnimationPhysics)
            }
            _ => None,
        }
    }
}

struct Capture {
    scope: CopyScope,
    id: Uuid,
    selection: Vec<ObjectRef>,
    snapshot: zipzi_sdk::ObjectClipboard,
}

type Placement = (PasteDestination, Arc<BTreeMap<String, String>>);

struct PasteSelection {
    clipboard: Option<Uuid>,
    previous_placement: Option<Placement>,
    next_placement: Option<Placement>,
    writes: Weak<WriteSet>,
    before: ContentId,
    after: ContentId,
    selection: SelectionHistory,
}

enum SelectionHistory {
    Modeling {
        prior: crate::PanelContext,
        next: crate::PanelContext,
    },
    Animation {
        prior: AnimationSelection,
        next: AnimationSelection,
    },
}

#[derive(Debug, Clone)]
pub struct ObjectPastePlan {
    preview: EditPreview<PasteOutcome>,
    selection: Vec<ObjectRef>,
    destination: PasteDestination,
    clipboard: Option<Uuid>,
}

impl ObjectPastePlan {
    pub fn effects(&self) -> &PasteOutcome {
        &self.preview.outcome
    }
    pub fn selection(&self) -> &[ObjectRef] {
        &self.selection
    }
}

impl Document {
    fn capture_objects(&self, objects: &[ObjectRef], scope: CopyScope) -> Result<Capture> {
        self.ensure_authoring_idle()?;
        let mut seen = HashSet::new();
        let selection: Vec<_> = objects
            .iter()
            .filter(|o| seen.insert(*o))
            .cloned()
            .collect();
        let index = self.object_index();
        for object in &selection {
            ensure!(
                index.get(object).is_some(),
                "Missing {:?} {}",
                object.kind,
                object.id
            );
            use ObjectKind::*;
            if !object.kind.is_library_object()
                && !object.kind.is_reference_metadata()
                && !matches!(
                    object.kind,
                    Part | Deformer
                        | Mesh
                        | Bone
                        | RigConstraint
                        | BlendConstraint
                        | BlendKeyTable
                        | Slot
                        | Skin
                        | Parameter
                        | ParameterGroup
                        | Glue
                        | Texture
                        | Attachment
                        | Offscreen
                        | MeshBinding
                        | SceneBinding
                        | GlueBinding
                        | BlendBinding
                        | BindingAxis
                        | BindingSample
                        | GlueVertexPair
                        | Placeholder
                        | ControlShape
                )
                || (object.kind == GlueBinding && !seen.contains(&ObjectRef::new(Glue, &object.id)))
            {
                return Err(zipzi_core::Status::error(
                    "UNSUPPORTED_OBJECT_COPY",
                    index.name(object),
                )
                .into());
            }
        }
        let mut ids: Vec<_> = selection.iter().map(|o| o.id.clone()).collect();
        if scope == CopyScope::MotionContent {
            let state = self.session.document();
            for row in &selection {
                ensure!(
                    row.kind == ObjectKind::MotionRegistration,
                    "Select motion registrations"
                );
                let (_, entry) = state.motion_registration(&row.id).ok_or_else(|| {
                    zipzi_core::Status::error("MISSING_MOTION_REGISTRATION", &row.id)
                })?;
                ids.push(entry.clip_id.clone());
            }
        }
        if matches!(scope, CopyScope::Subtrees) {
            use ObjectKind::{Bone, Deformer, Mesh};
            use zipzi_core::document::HierarchyProjection;
            let state = self.session.document();
            let roots: HashSet<_> = selection.iter().map(|o| o.id.as_str()).collect();
            let projection = if selection.iter().all(|o| o.kind == Bone) {
                HierarchyProjection::Bone
            } else {
                ensure!(
                    selection.iter().all(|o| matches!(o.kind, Deformer | Mesh))
                        && selection.iter().any(|o| o.kind == Deformer),
                    "Select bones or a deformation subtree"
                );
                HierarchyProjection::Deformer
            };
            // Expand the structural graph, independent of visible, filtered or
            // collapsed rows. Bone chains deliberately exclude Slots and meshes.
            let layout = state.hierarchy_layout(projection);
            let descendant = |id: &&String| {
                !roots.contains(id.as_str()) && layout.has_selected_ancestor(id, &roots)
            };
            if projection == HierarchyProjection::Bone {
                ids.extend(state.bone_order().iter().filter(descendant).cloned());
            } else {
                ids.extend(
                    state
                        .transform_order()
                        .iter()
                        .chain(state.mesh_order())
                        .filter(descendant)
                        .cloned(),
                );
            }
        }
        let snapshot = self
            .session
            .sourced_snapshot()
            .snapshot
            .capture_objects(&ids)?;
        Ok(Capture {
            scope,
            id: Uuid::new_v4(),
            selection,
            snapshot,
        })
    }

    fn prepare_object_paste(
        &self,
        temporary: Option<Capture>,
        destination: PasteDestination,
        suffix: &str,
    ) -> Result<ObjectPastePlan> {
        self.ensure_authoring_idle()?;
        let source = temporary
            .as_ref()
            .or(self.object_clipboard.captured.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Object clipboard is empty"))?;
        let destination = if let CopyScope::Drawing(owner) = &source.scope {
            let PasteDestination::Part(target) = destination else {
                return Err(zipzi_core::Status::error("DRAWING_TARGET_NOT_EMPTY", owner).into());
            };
            PasteDestination::DrawingGroup {
                source: owner.clone(),
                target,
            }
        } else {
            destination
        };
        let empty = BTreeMap::new();
        let previous = self
            .object_clipboard
            .last
            .as_ref()
            .filter(|(target, _)| temporary.is_none() && target == &destination)
            .map_or(&empty, |(_, ids)| ids.as_ref());
        let preview = EditPreview::prepare(
            &self.session,
            if temporary.is_some() {
                "Duplicate objects"
            } else {
                "Paste objects"
            },
            None,
            |c| c.paste_objects(&source.snapshot, &destination, previous, suffix),
        )?;
        let selection = std::iter::once(&preview.outcome.copied_ids)
            .chain(&preview.outcome.additional_batches)
            .flat_map(|batch| source.selection.iter().map(move |o| (batch, o)))
            .map(|(batch, o)| {
                let id = batch
                    .get(&o.id)
                    .ok_or_else(|| anyhow::anyhow!("Missing copy of {}", o.id))?;
                Ok(ObjectRef::new(o.kind, id))
            })
            .collect::<Result<_>>()?;
        Ok(ObjectPastePlan {
            preview,
            selection,
            destination,
            clipboard: temporary.is_none().then_some(source.id),
        })
    }

    pub(crate) fn take_pasted_animation_selection(&mut self) -> Option<AnimationSelection> {
        self.object_clipboard.pending_animation.take()
    }

    fn commit_object_paste(
        &mut self,
        plan: &ObjectPastePlan,
        animation: Option<AnimationSelection>,
    ) -> Result<OperationResult> {
        if let Some(id) = plan.clipboard {
            ensure!(
                self.object_clipboard.captured.as_ref().map(|c| c.id) == Some(id),
                "Clipboard changed"
            );
        }
        // Resolve every typed reference on the candidate before publication.
        // Once the batch lands there must be no fallible selection step.
        let index = self.view_of(plan.preview.snapshot().clone()).object_index();
        ensure!(
            plan.selection.iter().all(|r| index.get(r).is_some()),
            "A copied object is missing from the paste preview"
        );
        let prior_modeling = animation.is_none().then(|| self.context.clone());
        let textures = self
            .textures
            .prepare_refresh(&plan.preview.snapshot().snapshot)?;
        let receipt = self.publish_preview(&plan.preview)?;
        if let Some(textures) = textures {
            self.textures = textures;
        }
        let selection = if let Some(prior) = animation {
            let next = AnimationSelection {
                inspected: plan.selection.last().cloned(),
                selected_objects: plan.selection.clone(),
                vertices: Vec::new(),
                inspected_field: None,
            };
            self.object_clipboard.pending_animation = Some(next.clone());
            SelectionHistory::Animation { prior, next }
        } else {
            let prior = prior_modeling.unwrap();
            self.apply_object_selection(plan.selection.clone(), &index);
            if let Some(object) = self
                .context
                .selection
                .as_ref()
                .filter(|o| o.kind == ObjectKind::Parameter)
            {
                self.context.parameter_focus = Some(object.clone());
            }
            SelectionHistory::Modeling {
                prior,
                next: self.context.clone(),
            }
        };
        let mut result = self.authoring_result(receipt);
        result.suggested_selection.clone_from(&plan.selection);
        let previous_placement = self.object_clipboard.last.take();
        self.object_clipboard.last = plan.clipboard.map(|_| {
            (
                plan.destination.clone(),
                Arc::new(
                    plan.effects()
                        .additional_batches
                        .last()
                        .unwrap_or(&plan.effects().copied_ids)
                        .clone(),
                ),
            )
        });
        self.object_clipboard
            .history
            .retain(|step| step.writes.strong_count() > 0);
        self.object_clipboard.history.push(PasteSelection {
            clipboard: self.object_clipboard.captured.as_ref().map(|c| c.id),
            previous_placement,
            next_placement: self.object_clipboard.last.clone(),
            writes: Arc::downgrade(&result.receipt.writes),
            before: plan.preview.baseline().document().content_id(),
            after: plan.preview.snapshot().snapshot.document().content_id(),
            selection,
        });
        Ok(result)
    }

    pub(super) fn restore_paste_selection(
        &mut self,
        receipt: &zipzi_sdk::Publication,
        before: Option<&DocumentState>,
    ) {
        if !matches!(receipt.kind, PublicationKind::Undo | PublicationKind::Redo) {
            return;
        }
        let Some(before) = before else { return };
        let after = self.session.document().content_id();
        let redo = receipt.kind == PublicationKind::Redo;
        let pair = if redo {
            (before.content_id(), after)
        } else {
            (after, before.content_id())
        };
        if let Some(step) = self
            .object_clipboard
            .history
            .iter()
            .rev()
            .find(|step| (step.before, step.after) == pair)
        {
            // Never restore an older clipboard on Undo. Only rewind anchors
            // when the user still has the same copied snapshot.
            if step.clipboard == self.object_clipboard.captured.as_ref().map(|c| c.id) {
                self.object_clipboard.last = if redo {
                    step.next_placement.clone()
                } else {
                    step.previous_placement.clone()
                };
            }
            match &step.selection {
                SelectionHistory::Modeling { prior, next } => {
                    self.context = if redo { next } else { prior }.clone();
                }
                SelectionHistory::Animation { prior, next } => {
                    self.object_clipboard.pending_animation =
                        Some(if redo { next } else { prior }.clone());
                }
            }
        }
    }
}

impl crate::Editor {
    pub fn object_clipboard_selection(&self, target: CommandTarget) -> Cow<'_, [ObjectRef]> {
        if self.editing_context() == Some(EditingContext::Animation) {
            return self.library_selection(target);
        }
        if let CommandTarget::AnimationLibrary { panel, .. } = target {
            let Some(row) = self
                .document()
                .and_then(|d| d.context().inspected.as_ref())
                .filter(|row| row.kind.library_panel() == Some(panel))
            else {
                return Cow::Borrowed(&[]);
            };
            let selected = self.workspace_selection();
            return Cow::Borrowed(
                if selected.contains(row)
                    && selected
                        .iter()
                        .all(|o| o.kind.library_panel() == Some(panel))
                {
                    selected
                } else {
                    std::slice::from_ref(row)
                },
            );
        }
        Cow::Borrowed(self.modeling_clipboard_selection(target))
    }

    fn library_selection(&self, target: CommandTarget) -> Cow<'_, [ObjectRef]> {
        let Some(playback) = self.animation() else {
            return Cow::Borrowed(&[]);
        };
        let Some(row) = playback
            .selection
            .inspected
            .as_ref()
            .filter(|o| o.kind.is_library_object())
        else {
            return Cow::Borrowed(&[]);
        };
        match target {
            CommandTarget::AnimationLibrary { panel, .. }
                if row.kind.library_panel() == Some(panel) =>
            {
                // Clicking a motion row opens Clip properties. Shortcuts in
                // the list still refer to this exact registration and fades.
                if row.kind == ObjectKind::Motion {
                    if let Some(entry) = playback
                        .motion
                        .as_ref()
                        .filter(|m| m.clip_id == row.id)
                        .and_then(|m| m.entry.as_ref())
                    {
                        return Cow::Owned(vec![ObjectRef::new(
                            ObjectKind::MotionRegistration,
                            entry,
                        )]);
                    }
                }
            }
            CommandTarget::Document(_) => {}
            _ => return Cow::Borrowed(&[]),
        }
        let selected = self.workspace_selection();
        if selected.contains(row) && selected.iter().all(|o| o.kind.is_library_object()) {
            Cow::Borrowed(selected)
        } else {
            Cow::Borrowed(std::slice::from_ref(row))
        }
    }

    fn modeling_clipboard_selection(&self, target: CommandTarget) -> &[ObjectRef] {
        use crate::PaletteProjection;
        use ObjectKind::*;
        let Some(doc) = self.document() else {
            return &[];
        };
        let selected = self.workspace_selection();
        let inspected = doc.context().inspected.as_ref();
        match target {
            CommandTarget::Hierarchy {
                projection: PaletteProjection::Parameters,
                ..
            } => {
                if let Some(row) =
                    inspected.filter(|r| matches!(r.kind, Parameter | ParameterGroup))
                {
                    if !selected.contains(row) {
                        return std::slice::from_ref(row);
                    }
                }
                if !selected
                    .iter()
                    .any(|r| matches!(r.kind, Parameter | ParameterGroup))
                {
                    return &[];
                }
            }
            CommandTarget::Hierarchy { .. } | CommandTarget::Viewport(_) => {
                if !selected
                    .iter()
                    .any(|r| r.kind.is_edit_target() || r.kind.is_skeletal())
                {
                    return &[];
                }
            }
            CommandTarget::Document(_) => {
                if inspected.is_some_and(|o| matches!(o.kind, Document | Unresolved))
                    && selected.len() <= 1
                {
                    return &[];
                }
                if let Some(row) = inspected.filter(|r| !selected.contains(r)) {
                    return std::slice::from_ref(row);
                }
            }
            _ => return &[],
        }
        selected
    }

    pub fn object_clipboard_ready(&self) -> bool {
        if self.is_busy() || self.exiting() || self.gesture_active() || self.manual_active() {
            return false;
        }
        let Some(session) = self
            .active_session()
            .filter(|s| !s.document.has_pending_edit())
        else {
            return false;
        };
        match self.editing_context() {
            Some(EditingContext::Animation) => {
                session.animation.timeline.edit.is_none()
                    && !session.animation.playback.physics_preview.manual
            }
            Some(EditingContext::Modeling) => {
                !matches!(
                    self.active_tool(),
                    crate::ToolId::Glue | crate::ToolId::BoneWeights
                ) && self.canvas_components().is_empty()
            }
            None => false,
        }
    }

    pub(crate) fn library_clipboard_available(&self, panel: PanelKind) -> bool {
        use crate::EditTarget;
        match panel {
            PanelKind::AnimationMotions | PanelKind::AnimationExpressions => {
                matches!(
                    self.edit_target(),
                    EditTarget::ChooseFunction | EditTarget::Motion
                )
            }
            PanelKind::AnimationPose | PanelKind::AnimationPhysics => {
                self.edit_target() == EditTarget::Setup
            }
            _ => false,
        }
    }

    fn clipboard_context_matches(&self, objects: &[ObjectRef]) -> bool {
        !objects.is_empty()
            && objects.iter().all(|o| match o.kind.library_panel() {
                Some(panel) => self.library_clipboard_available(panel),
                None => self.edit_target() == crate::EditTarget::Setup,
            })
    }

    pub fn object_clipboard_can_paste(&self, target: CommandTarget) -> bool {
        let Some(source) = self
            .document()
            .and_then(|doc| doc.object_clipboard.captured.as_ref())
        else {
            return false;
        };
        if !self.clipboard_context_matches(&source.selection) {
            return false;
        }
        match target {
            CommandTarget::AnimationLibrary { panel, .. } => source
                .selection
                .iter()
                .all(|o| o.kind.library_panel() == Some(panel)),
            CommandTarget::Document(_) => true,
            CommandTarget::Viewport(_) | CommandTarget::Hierarchy { .. } => {
                self.editing_context() == Some(EditingContext::Modeling)
            }
            _ => false,
        }
    }

    pub fn object_clipboard_kind(&self) -> Option<ObjectKind> {
        let source = self.document()?.object_clipboard.captured.as_ref()?;
        if matches!(source.scope, CopyScope::Drawing(_)) {
            return Some(ObjectKind::DrawOrderGroup);
        }
        if source.scope == CopyScope::MotionContent {
            return Some(ObjectKind::Motion);
        }
        let kind = source.selection.first()?.kind;
        source
            .selection
            .iter()
            .all(|o| o.kind == kind)
            .then_some(kind)
    }

    pub fn object_clipboard_deformable(&self) -> bool {
        self.document()
            .and_then(|doc| doc.object_clipboard.captured.as_ref())
            .is_some_and(|c| {
                c.scope == CopyScope::Selected
                    && c.selection
                        .iter()
                        .all(|o| matches!(o.kind, ObjectKind::Mesh | ObjectKind::Deformer))
            })
    }

    pub fn copy_drawing_contents(
        &mut self,
        document: crate::DocumentId,
        owner: &str,
    ) -> Result<usize> {
        self.ensure_authoring_session(document, "Copy drawing group contents")?;
        let state = self.document().unwrap().skeletal_document();
        let group = state
            .resolved_drawing_groups()
            .into_iter()
            .find(|g| g.owner == owner && !owner.is_empty() && !g.items.is_empty())
            .ok_or_else(|| zipzi_core::Status::error("EMPTY_DRAWING_GROUP", owner))?;
        if state.editor_state().get(owner).locked {
            return Err(zipzi_core::Status::error("OBJECT_LOCKED", owner).into());
        }
        let rows = group
            .items
            .iter()
            .map(|id| {
                ObjectRef::new(
                    if state.part(id).is_some() {
                        ObjectKind::Part
                    } else {
                        ObjectKind::Mesh
                    },
                    id,
                )
            })
            .collect::<Vec<_>>();
        self.copy_objects_with_scope(document, &rows, CopyScope::Drawing(owner.to_owned()))
    }

    pub fn plan_independent_blend_table(
        &self,
        document: crate::DocumentId,
        table: &str,
        bindings: Vec<String>,
        suffix: &str,
    ) -> Result<ObjectPastePlan> {
        self.ensure_authoring_session(document, "Copy independent blend table")?;
        ensure!(
            self.object_clipboard_ready()
                && self.editing_context() == Some(EditingContext::Modeling),
            "Finish the current edit first"
        );
        let doc = self.document().unwrap();
        let source = doc.capture_objects(
            &[ObjectRef::new(ObjectKind::BlendKeyTable, table)],
            CopyScope::Selected,
        )?;
        doc.prepare_object_paste(
            Some(source),
            PasteDestination::BlendBindings(bindings),
            suffix,
        )
    }

    pub fn object_clipboard_count(&self) -> usize {
        self.document()
            .and_then(|d| d.object_clipboard.captured.as_ref())
            .map_or(0, |c| c.selection.len())
    }

    pub fn copy_objects(
        &mut self,
        document: crate::DocumentId,
        objects: &[ObjectRef],
    ) -> Result<usize> {
        self.copy_objects_with_scope(document, objects, CopyScope::Selected)
    }

    pub fn copy_motion_content(
        &mut self,
        document: crate::DocumentId,
        registrations: &[ObjectRef],
    ) -> Result<usize> {
        self.copy_objects_with_scope(document, registrations, CopyScope::MotionContent)
    }

    fn copy_objects_with_scope(
        &mut self,
        document: crate::DocumentId,
        objects: &[ObjectRef],
        scope: CopyScope,
    ) -> Result<usize> {
        self.ensure_authoring_session(document, "Copy objects")?;
        ensure!(
            self.clipboard_context_matches(objects),
            "Select objects in the active workspace"
        );
        ensure!(
            self.object_clipboard_ready(),
            "Finish the current operation or clear selected points before copying objects"
        );
        let doc = &mut self.active_session_mut().unwrap().document;
        let capture = doc.capture_objects(objects, scope)?;
        let count = capture.selection.len();
        doc.object_clipboard.captured = Some(capture);
        doc.object_clipboard.last = None;
        Ok(count)
    }

    pub fn plan_object_paste(
        &self,
        document: crate::DocumentId,
        destination: PasteDestination,
        suffix: &str,
    ) -> Result<ObjectPastePlan> {
        self.ensure_authoring_session(document, "Paste objects")?;
        ensure!(
            self.object_clipboard_ready(),
            "Finish the current operation or clear selected points before pasting objects"
        );
        ensure!(
            self.object_clipboard_can_paste(CommandTarget::Document(document)),
            "Clipboard is empty in the current workspace"
        );
        self.document()
            .unwrap()
            .prepare_object_paste(None, destination, suffix)
    }

    pub fn plan_object_duplicate(
        &self,
        document: crate::DocumentId,
        objects: &[ObjectRef],
        suffix: &str,
    ) -> Result<ObjectPastePlan> {
        self.plan_duplicate(document, objects, CopyScope::Selected, suffix)
    }

    /// Duplicate all selected chains or deformation subtrees as a single edit.
    /// The clipboard and the set of explicitly selected roots stay independent.
    pub fn plan_object_subtree_duplicate(
        &self,
        document: crate::DocumentId,
        objects: &[ObjectRef],
        suffix: &str,
    ) -> Result<ObjectPastePlan> {
        self.plan_duplicate(document, objects, CopyScope::Subtrees, suffix)
    }

    fn plan_duplicate(
        &self,
        document: crate::DocumentId,
        objects: &[ObjectRef],
        scope: CopyScope,
        suffix: &str,
    ) -> Result<ObjectPastePlan> {
        self.ensure_authoring_session(document, "Duplicate objects")?;
        ensure!(
            self.clipboard_context_matches(objects),
            "Select objects in the active workspace"
        );
        ensure!(
            self.object_clipboard_ready(),
            "Finish the current operation or clear selected points before duplicating objects"
        );
        let doc = self.document().unwrap();
        doc.prepare_object_paste(
            Some(doc.capture_objects(objects, scope)?),
            PasteDestination::Original,
            suffix,
        )
    }

    pub fn execute_object_paste(
        &mut self,
        document: crate::DocumentId,
        plan: &ObjectPastePlan,
    ) -> Result<OperationResult> {
        self.ensure_authoring_session(document, "Paste objects")?;
        ensure!(
            self.object_clipboard_ready(),
            "Object editing context changed"
        );
        ensure!(
            self.clipboard_context_matches(&plan.selection),
            "Object editing context changed"
        );
        let prior = (self.editing_context() == Some(EditingContext::Animation))
            .then(|| self.animation().unwrap().selection.clone());
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.commit_object_paste(plan, prior))
    }
}
