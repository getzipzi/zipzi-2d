//! Window workspace. Documents, tasks and previews are addressed by runtime identity.
use crate::{
    CloseDisposition, Document, DocumentSession, EditorCommand, EditorPreview, Layer,
    LayoutTemplate, LoadRequest, TreeNode, ViewState,
};
use anyhow::{Result, anyhow, ensure};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use uuid::Uuid;
use zipzi_sdk::SaveReceipt;
mod entry;
mod io;
mod lifecycle;
mod navigation;
mod presentation;
mod transfer;
use entry::{BusyKind, DeferredClose, Entry};
pub use io::{
    LoadCompletion, LoadProgress, LoadStage, LoadTask, ProjectIoError, ProjectIoOutcome,
    SaveCompletion, SaveTask,
};
pub use lifecycle::{EditingContextToken, EditingLifecycle, ParameterPreviewInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(Uuid);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OperationId(Uuid);

#[derive(Clone)]
pub struct DocumentSummary {
    pub id: DocumentId,
    pub path: Option<PathBuf>,
    pub title: Option<String>,
    pub modified: bool,
}
impl DocumentSummary {
    fn read(id: DocumentId, session: &DocumentSession) -> Self {
        let document = session.document();
        Self {
            id,
            path: document.path().map(Path::to_path_buf),
            title: document
                .path()
                .and_then(Path::file_stem)
                .map(|s| s.to_string_lossy().into_owned())
                .or_else(|| document.import_name().map(str::to_owned)),
            modified: document.modified(),
        }
    }
}
pub struct Editor {
    runtime: crate::RuntimeHost,
    layout: crate::LayoutId,
    pub(crate) viewports: crate::ViewportRegistry,
    pub(crate) timeline_panels: crate::TimelinePanels,
    pub(crate) timeline_scrub_owner: Option<crate::TimelineScrubToken>,
    pub(crate) viewport_interaction: Option<crate::ViewportInteractionToken>,
    pub(crate) animation_selection: Option<crate::viewport::AnimationSelectionGesture>,
    pub shortcut_preset: crate::ShortcutPreset,
    pub(crate) pose_drag: Option<crate::viewport::PoseDrag>,
    pub(crate) bone_chain: Option<crate::viewport::BoneChain>,
    pub(crate) next_viewport_interaction: u64,
    workspace_revision: u64,
    pub(crate) context_generation: u64,
    pub(crate) editing_epoch: u64,
    pub(crate) inspection_generation: u64,
    documents: Vec<Entry>,
    active: Option<DocumentId>,
    io_owner: std::sync::Arc<()>,
    pending_io: HashMap<zipzi_runtime::JobId, std::sync::Arc<io::LocalIo>>,
    project_io_outcomes: Vec<std::sync::Arc<ProjectIoOutcome>>,
    exiting: bool,
}
impl Editor {
    pub fn preview_mesh_generation(
        &mut self,
        document: DocumentId,
        preview: Option<&crate::MeshGenerationPreview>,
    ) -> Result<()> {
        let session = self
            .entry_mut(document)?
            .session_mut()
            .ok_or_else(|| anyhow!("Document unavailable"))?;
        if let Some(preview) = preview {
            session.document.preview_mesh_generation(preview)?;
        } else {
            session.document.clear_mesh_generation_preview();
        }
        session.invalidate_scene();
        Ok(())
    }
    pub fn rehost(&mut self, runtime: crate::RuntimeHost) -> Result<()> {
        ensure!(
            self.pending_io.is_empty() && self.documents.iter().all(|e| e.busy().is_none()),
            "Wait for pending IO before transferring a workspace"
        );
        for entry in &mut self.documents {
            if let Some(session) = entry.session_mut() {
                session.document.finish_edit()?;
                session.document.session.rehost(runtime.clone())?;
            }
        }
        self.runtime = runtime;
        Ok(())
    }
    pub fn runtime_host(&self) -> crate::RuntimeHost {
        self.runtime.clone()
    }
    pub fn runtime_session_id(&self, id: DocumentId) -> Option<zipzi_sdk::SessionKey> {
        self.entry(id)
            .ok()?
            .session()
            .map(|s| s.document.session.id)
    }

    pub(crate) fn active_session(&self) -> Option<&DocumentSession> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|entry| entry.session())
    }
    pub(crate) fn active_session_mut(&mut self) -> Option<&mut DocumentSession> {
        let id = self.active?;
        self.entry_mut(id).ok()?.session_mut()
    }
    pub fn new() -> Result<Self> {
        let mut editor = Self::empty();
        editor.new_document()?;
        Ok(editor)
    }
    pub fn empty() -> Self {
        Self::with_runtime(crate::RuntimeHost::new())
    }
    pub fn with_runtime(runtime: crate::RuntimeHost) -> Self {
        Self {
            runtime,
            layout: crate::LayoutId::default(),
            viewports: Default::default(),
            timeline_panels: Default::default(),
            timeline_scrub_owner: None,
            viewport_interaction: None,
            animation_selection: None,
            shortcut_preset: Default::default(),
            pose_drag: None,
            bone_chain: None,
            next_viewport_interaction: 0,
            workspace_revision: 0,
            context_generation: 0,
            editing_epoch: 0,
            inspection_generation: 0,
            documents: Vec::new(),
            active: None,
            io_owner: Default::default(),
            pending_io: Default::default(),
            project_io_outcomes: Default::default(),
            exiting: false,
        }
    }
    pub fn new_document(&mut self) -> Result<DocumentId> {
        ensure!(!self.exiting, "Workspace is closing");
        if let Some(id) = self.active.filter(|_| !self.is_busy()) {
            self.end_editing(id, EditingLifecycle::ContextChange)?;
        }
        Ok(self.insert(
            Document::new_blank_in(&self.runtime)?,
            crate::EditingContext::Modeling,
        ))
    }
    pub fn from_document(document: Document) -> Self {
        let mut editor = Self::with_runtime(document.session.host.clone());
        editor.insert(document, crate::EditingContext::Animation);
        editor
    }
    fn insert(&mut self, document: Document, context: crate::EditingContext) -> DocumentId {
        self.insert_with_id(DocumentId(Uuid::new_v4()), document, context)
    }
    fn insert_with_id(
        &mut self,
        id: DocumentId,
        document: Document,
        context: crate::EditingContext,
    ) -> DocumentId {
        debug_assert!(document.session.host.same_host(&self.runtime));
        self.pause_animation();
        let mut session = DocumentSession::from_document(document);
        for viewport in self.viewport_ids() {
            session.views.entry(viewport).or_default();
        }
        self.documents.push(Entry::new(id, session, context));
        self.advance_editing_context();
        self.active = Some(id);
        self.inspection_generation += 1;
        self.refresh_viewport_bindings();
        id
    }
    fn entry(&self, id: DocumentId) -> Result<&Entry> {
        self.documents
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Document is no longer open"))
    }
    fn entry_mut(&mut self, id: DocumentId) -> Result<&mut Entry> {
        self.documents
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Document is no longer open"))
    }
    pub fn active_id(&self) -> Option<DocumentId> {
        self.active
    }
    pub fn workspace(&self) -> LayoutTemplate {
        self.layout.template()
    }
    pub fn layout_id(&self) -> crate::LayoutId {
        self.layout
    }
    /// Manual physics can be auditioned while Setup owns all writes.
    pub(crate) fn viewport_context(&self) -> Option<crate::EditingContext> {
        if self.animation().is_some_and(|a| a.physics_preview.manual) {
            return Some(crate::EditingContext::Animation);
        }
        self.editing_context()
    }
    pub fn editing_context(&self) -> Option<crate::EditingContext> {
        Some(self.entry(self.active?).ok()?.context)
    }
    /// Explicit viewport switches keep scene objects and compatible tools. Opening
    /// a different function directly still restores that tab's own selection.
    pub fn switch_viewport_context(
        &mut self,
        doc: DocumentId,
        context: crate::EditingContext,
    ) -> Result<()> {
        use crate::{EditingContext, ToolId};
        ensure!(self.active_id() == Some(doc), "Document changed");
        let previous = self.editing_context();
        let tool = self.active_tool();
        let objects = self.workspace_selection().to_vec();
        match context {
            EditingContext::Modeling => self.enter_setup(doc)?,
            EditingContext::Animation => self.resume_function(doc)?,
        }
        // Parameter functions share the modeling renderer. Use the actual
        // destination for selection and tools, regardless of the requested mode.
        let context = self.editing_context().unwrap();
        if previous == Some(context) {
            return Ok(());
        }
        let index = self.document().unwrap().object_index();
        if !objects.is_empty()
            && objects.iter().all(|o| {
                index.get(o).is_some()
                    && matches!(
                        o.kind,
                        crate::ObjectKind::Mesh
                            | crate::ObjectKind::Bone
                            | crate::ObjectKind::Deformer
                            | crate::ObjectKind::Part
                            | crate::ObjectKind::Offscreen
                            | crate::ObjectKind::Glue
                            | crate::ObjectKind::Slot
                    )
            })
            && objects != self.workspace_selection()
        {
            match context {
                EditingContext::Modeling => {
                    self.execute_for(doc, EditorCommand::SelectObjects(objects))?;
                }
                EditingContext::Animation => self.set_animation_workspace_selection(objects, false),
            }
        }
        if matches!(
            tool,
            ToolId::Select
                | ToolId::Lasso
                | ToolId::BrushSelect
                | ToolId::BoneWeights
                | ToolId::Hand
        ) && self.active_tool() != tool
        {
            let session = self.active_session_mut().unwrap();
            match context {
                EditingContext::Modeling => {
                    session.modeling.tools.set_tool(tool, &mut session.document);
                }
                EditingContext::Animation => session.set_animation_tool(tool),
            }
        }
        Ok(())
    }

    pub fn set_editing_context(&mut self, context: crate::EditingContext) -> Result<()> {
        let id = self.active.ok_or_else(|| anyhow!("No active document"))?;
        match context {
            crate::EditingContext::Modeling => self.enter_setup(id),
            crate::EditingContext::Animation => self.resume_function(id),
        }
    }
    pub(crate) fn change_function_target(
        &mut self,
        id: DocumentId,
        context: crate::EditingContext,
    ) -> Result<()> {
        ensure!(
            self.active == Some(id) && !self.is_busy() && !self.exiting(),
            "Editing target changed"
        );
        self.end_editing(id, EditingLifecycle::ContextChange)?;
        // A layout change keeps auditioning. An explicit target change restores
        // the timeline clock before we remember the previous tab's cursor.
        self.set_physics_manual(id, false)?;
        if let Some(s) = self.active_session_mut()
            && (s.document.parameter_preview().is_some()
                || s.document.linked_preview()
                || !s.document.shape_slice().is_empty())
        {
            s.document.clear_parameter_preview();
            s.document.clear_shape_slice();
            s.invalidate_scene();
        }
        self.active_session_mut()
            .unwrap()
            .document
            .session
            .preview
            .set_setup(false);
        if self.entry(id)?.context != context {
            // Keep the weight brush preset without copying captures, mesh bindings
            // or component picks between unlike geometry.
            if let Some(session) = self.active_session_mut() {
                let (source, dest) = match context {
                    crate::EditingContext::Modeling => {
                        (&session.animation.tools, &mut session.modeling.tools)
                    }
                    crate::EditingContext::Animation => {
                        (&session.modeling.tools, &mut session.animation.tools)
                    }
                };
                dest.brush_tools.presets.bone = source.brush_tools.presets.bone;
                dest.bone_weights.mode = source.bone_weights.mode;
            }
            self.entry_mut(id)?.context = context;
            self.inspection_generation += 1;
        }
        self.invalidate_viewport_bindings();
        Ok(())
    }
    pub fn workspace_revision(&self) -> u64 {
        self.workspace_revision
    }
    /// Finish property edits and roll back unfinished canvas gestures before
    /// changing layouts. The active edit target belongs to the document.
    pub fn set_workspace(&mut self, workspace: LayoutTemplate) -> Result<()> {
        self.set_layout(crate::LayoutId::BuiltIn(workspace))
    }
    pub fn set_layout(&mut self, layout: crate::LayoutId) -> Result<()> {
        if self.layout == layout {
            return Ok(());
        }
        ensure!(!self.exiting(), "Workspace is closing");
        if let Some(id) = self.active.filter(|_| !self.is_busy()) {
            self.end_editing(id, EditingLifecycle::ContextChange)?;
        }
        self.layout = layout;
        self.advance_editing_context();
        self.workspace_revision += 1;
        // Even two copies of the same template must reject late callbacks.
        self.invalidate_viewport_bindings();
        self.invalidate_primary_presentation();
        Ok(())
    }
    pub fn documents(&self) -> Vec<DocumentSummary> {
        self.documents.iter().map(Entry::summary).collect()
    }
    pub fn document_count(&self) -> usize {
        self.documents.len()
    }
    pub fn summary(&self) -> Option<DocumentSummary> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .map(Entry::summary)
    }
    pub fn document(&self) -> Option<&Document> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|e| e.session())
            .map(DocumentSession::document)
    }
    pub fn layers(&self) -> Vec<Layer> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .map_or_else(Vec::new, Entry::layers)
    }
    /// Changes only with document edits, not selection or viewport movement.
    pub fn tree_revision(&self) -> Option<u64> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|entry| entry.session())
            .map(|session| session.document().parameter_model_revision())
    }

    pub fn part_tree(&self) -> Vec<TreeNode> {
        self.structure_tree(crate::HierarchyKind::Part)
    }
    pub fn deformer_tree(&self) -> Vec<TreeNode> {
        self.structure_tree(crate::HierarchyKind::Deformer)
    }
    pub fn bone_tree(&self) -> Vec<TreeNode> {
        self.structure_tree(crate::HierarchyKind::Bone)
    }
    pub fn structure_tree(&self, kind: crate::HierarchyKind) -> Vec<TreeNode> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .map_or_else(Vec::new, |entry| entry.structure_tree(kind))
    }
    pub fn selected_layer_id(&self) -> Option<&str> {
        self.entry(self.active?).ok()?.selected_layer_id()
    }
    pub fn selected_layer(&self) -> Option<Layer> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(Entry::selected_layer)
    }
    pub fn evaluated_frame(&self) -> Option<std::sync::Arc<zipzi_core::DrawableFrame>> {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|e| e.session())
            .and_then(DocumentSession::evaluated_frame)
    }
    pub fn view(&self) -> ViewState {
        self.active_id()
            .zip(self.primary_viewport_id())
            .and_then(|(document, viewport)| self.viewport_state(document, viewport))
            .map_or_else(ViewState::default, |state| state.view)
    }
    pub fn is_busy(&self) -> bool {
        self.active.is_some_and(|id| {
            self.entry(id).is_ok_and(|entry| {
                entry.busy().is_some()
                    || self
                        .runtime
                        .read()
                        .saving_job(self.runtime.client_id(), entry.hosted_session_id())
                        .is_ok_and(|job| job.is_some())
            })
        })
    }
    pub fn can_undo(&self) -> bool {
        self.timeline_edit().is_some()
            || self
                .document()
                .is_some_and(|d| d.history_lengths().0 > 0 || d.has_pending_edit())
    }
    pub fn can_redo(&self) -> bool {
        self.timeline_edit().is_none()
            && self
                .document()
                .is_some_and(|d| d.history_lengths().1 > 0 && !d.has_pending_edit())
    }
    pub fn execute(&mut self, command: EditorCommand) -> Result<()> {
        self.execute_for(
            self.active.ok_or_else(|| anyhow!("No active document"))?,
            command,
        )
    }
    /// Tree flags belong to the editor, independent of the active function's keys.
    pub fn can_edit_tree_state(&self) -> bool {
        !matches!(
            self.edit_target(),
            crate::EditTarget::SetupWeights | crate::EditTarget::Unavailable
        ) && !self.read_only_preview()
    }

    pub fn execute_for(&mut self, id: DocumentId, command: EditorCommand) -> Result<()> {
        self.sync_runtime()?;
        let policy = command.policy();
        use crate::EditTarget as T;
        use crate::editor::CommandEffect as E;
        let target = self.edit_target();
        ensure!(self.active == Some(id), "Document changed");
        if target == T::Character && self.document().is_some_and(|d| d.linked_preview()) {
            ensure!(
                !matches!(
                    command,
                    EditorCommand::AdjustDeformer { .. }
                        | EditorCommand::AdjustWarp { .. }
                        | EditorCommand::WarpShape { .. }
                ),
                "Switch to shape editing first"
            );
        }
        if let EditorCommand::OpenParameterTimeline(axis) = &command {
            return self.open_character_axis(id, axis);
        }
        if let EditorCommand::SetBrushSelectionSettings(settings) = &command
            && self.editing_context() == Some(crate::EditingContext::Animation)
        {
            ensure!(
                self.active_tool() == crate::ToolId::BrushSelect
                    && !self.viewport_interaction_active()
                    && !self.is_busy(),
                "Finish selecting first"
            );
            self.active_session_mut()
                .unwrap()
                .modeling
                .tools
                .brush_tools
                .presets
                .selection = settings.validate()?;
            return Ok(());
        }
        if command.supports_setup_weights() {
            ensure!(
                matches!(target, T::Setup | T::SetupWeights),
                "Enter Setup to edit weights"
            );
        } else if let EditorCommand::DeformerOriginal { target, .. } = &command {
            ensure!(
                self.property_write_allowed(&target.object, &target.scope),
                "Original shape target changed"
            );
        } else if let EditorCommand::SetObjectProperties { object, patch } = &command {
            ensure!(
                self.property_write_allowed(object, &patch.scope),
                "Property target changed"
            );
        } else if matches!(
            command,
            EditorCommand::AdjustDeformer { .. }
                | EditorCommand::AdjustWarp { .. }
                | EditorCommand::WarpShape { .. }
        ) {
            // The control resolver distinguishes a base shape from a stored keyform.
            ensure!(
                matches!(target, T::Setup | T::Character),
                "Choose Setup or a character axis"
            );
        } else if matches!(policy.effect, E::Locks | E::Visibility) {
            ensure!(
                self.can_edit_tree_state(),
                "Exit preview or weight editing to change tree state"
            );
        } else if matches!(
            policy.effect,
            E::Authoring | E::Property { .. } | E::AppearancePreview
        ) {
            ensure!(target == T::Setup, "Enter Setup to change base data");
        }
        if self.read_only_preview() {
            ensure!(
                !matches!(command, EditorCommand::ToggleParameterLink { .. })
                    && !matches!(
                        policy.effect,
                        E::History | E::Authoring | E::Property { .. } | E::AppearancePreview
                    ),
                "Exit read-only preview before editing"
            );
        }
        if self.entry(id)?.context == crate::EditingContext::Animation
            && command.supports_setup_weights()
        {
            self.ensure_animation_target(id)?;
            ensure!(
                self.active_tool() == crate::ToolId::BoneWeights
                    && !self.viewport_interaction_active()
                    && self.timeline_edit().is_none()
                    && !self.document().unwrap().has_pending_edit(),
                "Finish editing before changing setup weights"
            );
            let session = self.active_session_mut().unwrap();
            let generation = session.document.model_generation();
            session.execute_weight_command(command, true)?;
            if generation != session.document.model_generation() {
                session.invalidate_scene();
                session.reconcile_animation();
            }
            return Ok(());
        }
        if let Some(token) = self.viewport_interaction.filter(|t| {
            t.binding.document == id && t.kind == crate::ViewportInteractionKind::AnimationWeights
        }) {
            self.cancel_viewport_interaction(token);
            if matches!(command, EditorCommand::Undo | EditorCommand::Redo) {
                return Ok(());
            }
        }
        if matches!(command, EditorCommand::SetTool(tool) if tool != crate::ToolId::Select) {
            self.clear_bone_transforms();
        }
        if policy.clears_bone_chain
            && self
                .bone_chain
                .as_ref()
                .is_some_and(|chain| chain.document == id)
        {
            self.bone_chain = None;
        }
        ensure!(
            self.entry(id)?.context == crate::EditingContext::Modeling
                || policy.available_in_animation,
            "Modeling commands are unavailable in Animation"
        );
        if policy.requires_active_document {
            ensure!(
                self.active == Some(id) && !self.exiting(),
                "Document has changed"
            );
        }
        let result = if policy.effect == crate::editor::CommandEffect::History
            && self.bone_chain.as_ref().is_some_and(|chain| {
                chain.document == id
                    && self
                        .viewport_binding(chain.viewport)
                        .is_some_and(|binding| self.bone_chain_active_for(binding))
            }) {
            self.execute_bone_chain_history(command)
        } else {
            self.entry_mut(id)?
                .session_mut()
                .ok_or_else(|| anyhow!("Document is saving"))?
                .execute(command)
        };
        // The session may cancel its gesture even when the command later fails.
        // Reconcile after execution so validation failures retain a live gesture.
        if let Some(token) = self.viewport_interaction.filter(|token| {
            token.binding.document == id
                && token.kind == crate::ViewportInteractionKind::Modeling
                && !self.gesture_active_for(token.binding)
        }) {
            self.cancel_viewport_interaction(token);
        }
        result
    }

    pub fn activate(&mut self, id: DocumentId) -> Result<()> {
        self.entry(id)?;
        if self.active == Some(id) {
            return Ok(());
        }
        if let Some(previous) = self.active {
            self.end_editing(previous, EditingLifecycle::ContextChange)?;
        }
        self.advance_editing_context();
        self.active = Some(id);
        self.inspection_generation += 1;
        self.refresh_viewport_bindings();
        // The UI releases the inactive document's GPU image. Reissue a paused
        // target on return and reject results from its previous activation.
        self.invalidate_animation();
        Ok(())
    }
    pub fn adjacent(&self, forward: bool) -> Option<DocumentId> {
        let index = self
            .documents
            .iter()
            .position(|e| Some(e.id) == self.active)?;
        let count = self.documents.len();
        Some(self.documents[(index + if forward { 1 } else { count - 1 }) % count].id)
    }
    pub fn prepare_close(&mut self, id: DocumentId) -> Result<CloseDisposition> {
        self.end_editing(id, EditingLifecycle::Close)?;
        self.close_disposition(id)
    }
    pub fn active_tool(&self) -> crate::ToolId {
        if self.editing_context() == Some(crate::EditingContext::Animation) {
            return self
                .active_session()
                .map_or(crate::ToolId::Select, |s| s.animation.tools.active);
        }
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|e| e.session())
            .map_or(crate::ToolId::Select, DocumentSession::active_tool)
    }
    pub fn manual_active(&self) -> bool {
        self.active_session()
            .is_some_and(|s| s.modeling.tools.manual_active())
    }
    pub fn brush_selection_settings(&self) -> crate::BrushSelectionSettings {
        self.active_session().map_or_else(Default::default, |s| {
            s.modeling.tools.brush_tools.presets.selection
        })
    }
    pub fn brush_mode(&self) -> crate::BrushMode {
        self.active_session().map_or_else(Default::default, |s| {
            s.modeling.tools.brush_tools.selection_mode
        })
    }
    pub(crate) fn weight_tools(&self) -> Option<&crate::ToolController> {
        let session = self.active_session()?;
        Some(
            if self.editing_context() == Some(crate::EditingContext::Animation) {
                &session.animation.tools
            } else {
                &session.modeling.tools
            },
        )
    }
    pub fn bone_brush_settings(&self) -> crate::BrushSelectionSettings {
        self.weight_tools()
            .map_or_else(Default::default, |tools| tools.brush_tools.presets.bone)
    }
    pub fn picking_weight_bones(&self) -> bool {
        self.weight_binding_count().is_some()
    }
    pub fn weight_binding_count(&self) -> Option<usize> {
        self.weight_tools()?
            .bone_weights
            .binding
            .as_ref()
            .map(|pick| pick.chosen.len())
    }
    pub fn bone_weight_controls(&self) -> Option<crate::BoneWeightControls> {
        self.weight_tools()?.bone_weight_controls(self.document()?)
    }
    pub fn glue_brush_settings(&self) -> crate::BrushSelectionSettings {
        self.active_session().map_or_else(Default::default, |s| {
            s.modeling.tools.brush_tools.presets.glue
        })
    }
    pub fn glue_brush_mode(&self) -> crate::GlueBrushMode {
        self.active_session()
            .map_or_else(Default::default, |s| s.modeling.tools.brush_tools.glue_mode)
    }
    pub fn glue_paint_controls(
        &self,
        binding: crate::ViewportBinding,
    ) -> Option<crate::GluePaintControls> {
        let session = self.active_session()?;
        if !self.viewport_binding_valid(binding) {
            return None;
        }
        let frame = self.displayed_modeling_frame(binding);
        session
            .modeling
            .tools
            .glue_paint_controls(&session.document, frame)
    }
    /// Apply a whole-seam preset using the same visibility and lock checks as painting.
    pub fn set_glue_follow(
        &mut self,
        binding: crate::ViewportBinding,
        side: Option<usize>,
    ) -> Result<()> {
        ensure!(
            !self.gesture_active() && !self.is_busy(),
            "Finish the current edit first"
        );
        ensure!(side.is_none_or(|s| s < 2), "Unknown seam side");
        self.validate_modeling_press(binding)?;
        let controls = self
            .glue_paint_controls(binding)
            .ok_or_else(|| anyhow!("Select a seam"))?;
        if let Some(status) = controls.diagnostic {
            anyhow::bail!(status.message);
        }
        let session = self.active_session_mut().unwrap();
        let id = session
            .document
            .context()
            .selection
            .as_ref()
            .unwrap()
            .id
            .clone();
        let model = session.document.model();
        let pairs = model
            .glue(&id)
            .unwrap()
            .pairs
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>();
        drop(model);
        // A's movement coefficient must be zero when the seam follows A.
        let weights = match side {
            Some(0) => [0., 1.],
            Some(1) => [1., 0.],
            _ => [0.5, 0.5],
        };
        let version = session.document.session.version();
        session.document.preview_glue_weights(
            version,
            &id,
            &pairs
                .iter()
                .map(|p| (p.as_str(), weights))
                .collect::<Vec<_>>(),
        )?;
        session.document.finish_edit()?;
        session.invalidate_scene();
        Ok(())
    }

    pub fn brush_inflating_for(&self, binding: crate::ViewportBinding) -> bool {
        self.gesture_active_for(binding)
            && self
                .active_session()
                .is_some_and(|s| s.modeling.tools.brush_inflating())
    }
    pub fn manual_for_viewport(&self, viewport: crate::ViewportId) -> bool {
        self.active_session()
            .is_some_and(|s| s.modeling.tools.manual_viewport() == Some(viewport))
    }
    pub fn manual_editable(&self) -> bool {
        self.active_session()
            .is_some_and(|s| s.modeling.tools.manual_editable())
    }
    pub fn manual_tool(&self) -> Option<crate::ManualTool> {
        self.active_session()
            .and_then(|s| s.modeling.tools.manual_tool())
    }
    pub fn manual_target(&self) -> Option<crate::ManualMeshTarget> {
        self.active_session()
            .and_then(|s| s.modeling.tools.manual_target().cloned())
    }
    pub fn manual_targets(&self) -> Vec<crate::ManualMeshTarget> {
        self.active_session()
            .map_or_else(Vec::new, |s| s.modeling.tools.manual_targets())
    }
    pub fn glue_editing_weights(&self) -> bool {
        self.active_session().is_some_and(|s| {
            s.modeling.tools.active == crate::ToolId::Glue
                && s.document.context().selections.len() == 1
                && s.document
                    .context()
                    .selection
                    .as_ref()
                    .is_some_and(|o| o.kind == crate::ObjectKind::Glue)
        })
    }
    pub fn manual_glue_controls(
        &self,
        binding: crate::ViewportBinding,
    ) -> Option<crate::ManualGlueControls> {
        if !self.viewport_binding_valid(binding) || !self.manual_for_viewport(binding.viewport) {
            return None;
        }
        let session = self.active_session()?;
        let frame = self
            .validate_modeling_press(binding)
            .ok()
            .and_then(|_| self.displayed_modeling_frame(binding));
        session
            .modeling
            .tools
            .manual_glue_controls(&session.document, frame)
    }
    pub fn set_manual_glue_target(
        &mut self,
        binding: crate::ViewportBinding,
        target: Option<String>,
    ) -> Result<()> {
        let controls = self
            .manual_glue_controls(binding)
            .ok_or_else(|| anyhow::anyhow!("Mesh Edit target changed"))?;
        anyhow::ensure!(
            !self.gesture_active() && !self.is_busy(),
            "Finish the current mesh edit first"
        );
        anyhow::ensure!(
            target
                .as_ref()
                .is_none_or(|id| controls.targets.iter().any(|(key, _)| key == id)),
            "Glue connects a different pair of meshes"
        );
        self.active_session_mut()
            .unwrap()
            .modeling
            .tools
            .set_manual_glue_target(target);
        Ok(())
    }
    pub fn manual_target_at(
        &self,
        frame: &crate::CanvasFrame,
        point: crate::ViewportPoint,
    ) -> Option<crate::ManualMeshTarget> {
        if !self.viewport_binding_valid(frame.version.binding) {
            return None;
        }
        self.active_session()?
            .modeling
            .tools
            .manual_target_at(frame, point)
            .cloned()
    }
    pub fn activate_manual_target(
        &mut self,
        frame: &crate::CanvasFrame,
        point: crate::ViewportPoint,
    ) -> bool {
        if !self.viewport_binding_valid(frame.version.binding) || self.gesture_active() {
            return false;
        }
        let Some(session) = self.active_session_mut() else {
            return false;
        };
        if session.scene_revision != frame.version.scene {
            return false;
        }
        session
            .modeling
            .tools
            .activate_manual_target(&mut session.document, frame, point)
    }
    pub fn manual_edge_at(
        &self,
        frame: &crate::CanvasFrame,
        point: crate::ViewportPoint,
    ) -> Option<crate::ManualMeshEdge> {
        if !self.viewport_binding_valid(frame.version.binding) {
            return None;
        }
        let session = self.active_session()?;
        if frame.version.scene != session.scene_revision {
            return None;
        }
        session.modeling.tools.manual_edge_at(frame, point)
    }
    /// Edit the base mesh against the paused pose. Validate every target before
    /// leaving the motion, then use the normal Setup topology/undo path.
    pub fn enter_setup_mesh_from_pose(&mut self, binding: crate::ViewportBinding) -> Result<()> {
        ensure!(
            self.viewport_binding_valid(binding)
                && self.edit_target() == crate::EditTarget::Motion
                && self.motion_head_editable()
                && !self.viewport_interaction_active()
                && self.timeline_edit().is_none(),
            "Pause on an editable motion first"
        );
        let frame = self
            .animation_selection_frame(binding)
            .ok_or_else(|| anyhow!("Wait for the current animation frame"))?;
        let objects = self.workspace_selection();
        ensure!(
            !objects.is_empty()
                && objects.iter().all(
                    |o| o.kind == crate::ObjectKind::Mesh && frame.geometry.mesh_visible(&o.id)
                ),
            "Select visible meshes"
        );
        for object in objects {
            self.document().unwrap().manual_mesh_target_for(object)?;
        }
        self.switch_viewport_context(binding.document, crate::EditingContext::Modeling)?;
        self.enter_manual_mesh_in_viewport(binding.document, Some(binding.viewport))?;
        self.active_session_mut()
            .unwrap()
            .modeling
            .tools
            .pin_mesh_outlines(&frame);
        Ok(())
    }
    pub fn enter_manual_mesh(&mut self, id: DocumentId) -> Result<()> {
        self.enter_manual_mesh_in_viewport(id, self.primary_viewport_id())
    }
    pub fn manual_color_index(&self, object: &crate::ObjectRef) -> Option<usize> {
        self.active_session()?
            .modeling
            .tools
            .manual_color_index(object)
    }
    pub(crate) fn enter_manual_mesh_in_viewport(
        &mut self,
        id: DocumentId,
        viewport: Option<crate::ViewportId>,
    ) -> Result<()> {
        self.sync_runtime()?;
        ensure!(self.active == Some(id), "Manual mesh target changed");
        ensure!(
            self.entry(id)?.context == crate::EditingContext::Modeling
                && self.edit_target() == crate::EditTarget::Setup,
            "Manual mesh editing requires the Modeling workspace"
        );
        let session = self
            .active_session_mut()
            .ok_or_else(|| anyhow!("No document"))?;
        session.document.finish_edit()?;
        let targets = session.document.manual_mesh_targets()?;
        session
            .modeling
            .tools
            .enter_manual(&mut session.document, targets);
        if let Some(viewport) = viewport {
            session.modeling.tools.bind_manual_viewport(viewport);
        }
        session.invalidate_scene();
        self.clear_bone_transforms();
        Ok(())
    }
    pub fn exit_manual_mesh(&mut self) {
        if self.manual_active() {
            if let Some(token) = self.current_viewport_interaction() {
                self.cancel_viewport_interaction(token);
            }
        }
        if let Some(session) = self.active_session_mut() {
            session.exit_manual_mesh();
        }
    }
    pub fn deformer_visibility(&self) -> crate::DeformerVisibility {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|e| e.session())
            .map_or(crate::DeformerVisibility::default(), |s| {
                s.modeling.tools.deformer_visibility
            })
    }
    pub fn deformer_grid(&self) -> bool {
        self.active
            .and_then(|id| self.entry(id).ok())
            .and_then(|e| e.session())
            .is_some_and(|s| s.modeling.tools.warp.show_grid)
    }
    pub fn original_points(&self) -> bool {
        self.active_session()
            .is_some_and(|s| s.modeling.tools.original_points)
    }
    pub fn warp_whole(&self) -> bool {
        self.active_session()
            .is_some_and(|session| session.modeling.tools.warp.whole)
    }
    pub fn cancel_gesture(&mut self) {
        if let Some(token) = self.viewport_interaction.filter(|t| {
            matches!(
                t.kind,
                crate::ViewportInteractionKind::AnimationSelection
                    | crate::ViewportInteractionKind::AnimationWeights
                    | crate::ViewportInteractionKind::Pose
            )
        }) {
            self.cancel_viewport_interaction(token);
            return;
        }
        if self
            .viewport_interaction
            .is_some_and(|token| token.kind == crate::ViewportInteractionKind::Modeling)
        {
            self.viewport_interaction = None;
        }
        if let Some(id) = self.active {
            if let Ok(e) = self.entry_mut(id) {
                if let Some(s) = e.session_mut() {
                    s.cancel_gesture();
                }
            }
        }
    }
    pub fn gesture_active(&self) -> bool {
        self.animation_selection.is_some()
            || self
                .active_session()
                .is_some_and(|s| s.animation.weight_frame.is_some())
            || self
                .active
                .and_then(|id| self.entry(id).ok())
                .and_then(|e| e.session())
                .is_some_and(|s| s.modeling.tools.dragging())
    }
    pub fn overlay(&self) -> crate::OverlaySnapshot {
        self.primary_viewport_binding()
            .map_or_else(Default::default, |binding| {
                self.overlay_for_viewport(binding)
            })
    }
    pub fn evaluation_count(&self) -> u64 {
        self.documents
            .iter()
            .filter_map(|e| e.session())
            .map(|s| s.evaluations)
            .sum()
    }
}
