//! Stable business commands. Platform input, dialogs and focus do not enter core.
use crate::scene::{MAX_ZOOM, MIN_ZOOM};
use crate::{DocumentId, Editor, EditorCommand};
use anyhow::{Result, ensure};
mod catalog;
pub use catalog::{COMMANDS, CommandId, CommandScope, CommandSpec, CommandTargetKind};
mod stitches;
mod timeline;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandSource {
    #[default]
    Direct,
    Shortcut,
    Toolbar,
    ContextMenu,
    NativeMenu,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineCommandTarget {
    pub panel: Option<crate::TimelineBinding>,
    pub document: DocumentId,
    pub context_generation: u64,
    pub timeline_generation: u64,
    pub model_generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandTarget {
    Unavailable,
    Window,
    Document(DocumentId),
    AnimationLibrary {
        document: DocumentId,
        section: crate::AssetKind,
    },
    Hierarchy {
        document: DocumentId,
        projection: crate::PaletteProjection,
    },
    Viewport(crate::ViewportBinding),
    Timeline(TimelineCommandTarget),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: CommandId,
    pub target: CommandTarget,
    pub source: CommandSource,
}
impl Command {
    pub fn deletion_projection(self) -> crate::PaletteProjection {
        match self.target {
            CommandTarget::Hierarchy { projection, .. } => projection,
            CommandTarget::Viewport(_) => crate::PaletteProjection::Deformation,
            _ => crate::PaletteProjection::Organization,
        }
    }
    pub fn document(self) -> Option<DocumentId> {
        match self.target {
            CommandTarget::Document(document)
            | CommandTarget::AnimationLibrary { document, .. }
            | CommandTarget::Hierarchy { document, .. } => Some(document),
            CommandTarget::Viewport(binding) => Some(binding.document),
            CommandTarget::Timeline(target) => Some(target.document),
            _ => None,
        }
    }
    pub fn with_source(mut self, source: CommandSource) -> Self {
        self.source = source;
        self
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandDisabledReason {
    InvalidDocument,
    InvalidTarget,
    Closing,
    Busy,
    RequiresTwoMeshes,
    UnavailableInContext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandState {
    pub enabled: bool,
    pub checked: bool,
    pub disabled_reason: Option<CommandDisabledReason>,
}

#[derive(Clone, Copy, Debug)]
pub enum CommandEffect {
    Done,
    Host(Command),
}
impl Editor {
    pub fn command(&self, id: CommandId) -> Command {
        let target = match id.spec().target {
            CommandTargetKind::Window => CommandTarget::Window,
            CommandTargetKind::Document | CommandTargetKind::Objects => self
                .active_id()
                .map(CommandTarget::Document)
                .unwrap_or(CommandTarget::Unavailable),
            CommandTargetKind::Viewport => self
                .primary_viewport_binding()
                .map(CommandTarget::Viewport)
                .unwrap_or(CommandTarget::Unavailable),
            CommandTargetKind::Timeline => self
                .timeline_command_target(id)
                .map(CommandTarget::Timeline)
                .unwrap_or(CommandTarget::Unavailable),
        };
        Command {
            id,
            target,
            source: CommandSource::Direct,
        }
    }
    pub fn command_for_viewport(
        &self,
        id: CommandId,
        binding: crate::ViewportBinding,
        source: CommandSource,
    ) -> Command {
        Command {
            id,
            target: CommandTarget::Viewport(binding),
            source,
        }
    }
    fn timeline_command_target(&self, id: CommandId) -> Option<TimelineCommandTarget> {
        let session = self.active_session()?;
        ((self.editing_context() == Some(crate::EditingContext::Animation)
            && session.animation.timeline.current().is_some())
            || self.call_key_selection().is_some()
            || (id == CommandId::TimelineKeySelection
                && matches!(
                    self.edit_target(),
                    crate::EditTarget::Character | crate::EditTarget::Definition
                )))
        .then(|| TimelineCommandTarget {
            panel: None,
            document: self.active_id().unwrap(),
            context_generation: self.context_generation,
            timeline_generation: session.animation.timeline.binding_generation,
            model_generation: session.document().model_generation(),
        })
    }
    fn timeline_command_target_valid(&self, id: CommandId, target: TimelineCommandTarget) -> bool {
        target
            .panel
            .is_none_or(|binding| self.timeline_binding_valid(binding))
            && self.timeline_command_target(id)
                == Some(TimelineCommandTarget {
                    panel: None,
                    ..target
                })
            && !self.is_busy()
            && !self.exiting()
    }
    pub fn command_for_timeline(
        &self,
        id: CommandId,
        binding: crate::TimelineBinding,
        source: CommandSource,
    ) -> Command {
        Command {
            id,
            source,
            target: self
                .timeline_command_target(id)
                .filter(|_| self.timeline_binding_valid(binding))
                .map(|target| {
                    CommandTarget::Timeline(TimelineCommandTarget {
                        panel: Some(binding),
                        ..target
                    })
                })
                .unwrap_or(CommandTarget::Unavailable),
        }
    }
    fn command_target_valid(&self, command: Command) -> bool {
        match (command.id.spec().target, command.target) {
            (CommandTargetKind::Objects, CommandTarget::AnimationLibrary { document, section }) => {
                command.id.is_object_clipboard()
                    && self.active_id() == Some(document)
                    && self.library_clipboard_available(section)
            }
            (CommandTargetKind::Objects, CommandTarget::Hierarchy { document, .. }) => {
                self.active_id() == Some(document)
            }
            (
                CommandTargetKind::Objects | CommandTargetKind::Viewport,
                CommandTarget::Viewport(binding),
            ) => self.viewport_binding_valid(binding),
            (CommandTargetKind::Timeline, CommandTarget::Timeline(target)) => {
                self.timeline_command_target_valid(command.id, target)
            }
            (CommandTargetKind::Window, CommandTarget::Window) => true,
            (
                CommandTargetKind::Document | CommandTargetKind::Objects,
                CommandTarget::Document(document),
            ) => self.active_id() == Some(document),
            _ => false,
        }
    }
    fn can_start_bone_authoring(&self, command: Command) -> bool {
        let selection = self.workspace_selection();
        if !(1..=2).contains(&selection.len())
            || !selection.iter().all(|o| o.kind == crate::ObjectKind::Bone)
        {
            return false;
        }
        match command.target {
            CommandTarget::Viewport(binding)
                if selection
                    .iter()
                    .all(|bone| self.viewport_contains(binding, bone)) => {}
            CommandTarget::Hierarchy {
                projection: crate::PaletteProjection::Skeleton,
                ..
            } => {}
            _ => return false,
        }
        let Some(doc) = self.document() else {
            return false;
        };
        if !command
            .document()
            .is_some_and(|id| self.ensure_setup_resource(id).is_ok())
            || self.gesture_active()
            || self.viewport_interaction_active()
            || self.manual_active()
            || self.picking_weight_bones()
            || self.bone_chain.is_some()
            || self.cursor_physics_active()
            || doc.has_pending_edit()
            || doc.linked_preview()
            || !selection.iter().all(|bone| {
                doc.object_state(bone).visible() && doc.skeletal_document().bone(&bone.id).is_some()
            })
            || doc.ensure_editable(selection).is_err()
        {
            return false;
        }
        match command.id {
            CommandId::SetBoneParent => selection.len() == 1,
            CommandId::StartIk => doc
                .validate_ik_chain(
                    &mut selection
                        .iter()
                        .map(|bone| bone.id.clone())
                        .collect::<Vec<_>>(),
                )
                .is_ok(),
            _ => false,
        }
    }

    /// Shared UI state. Dispatch always queries it again before executing.
    pub fn command_state(&self, command: Command) -> CommandState {
        self.command_state_with_availability(command, || {
            self.authoring_command_capability(command.id)
                .is_ok_and(|state| state == zipzi_contract::authoring::CapabilityState::Available)
        })
    }
    /// Reuse a capability queried during this UI refresh. Target and lifecycle
    /// gates still run; dispatch always queries fresh state through command_state.
    pub fn command_state_with_authoring_capability(
        &self,
        command: Command,
        capability: &Result<zipzi_contract::authoring::CapabilityState>,
    ) -> CommandState {
        self.command_state_with_availability(command, || {
            capability
                .as_ref()
                .is_ok_and(|state| *state == zipzi_contract::authoring::CapabilityState::Available)
        })
    }
    fn command_state_with_availability(
        &self,
        command: Command,
        authoring_available: impl FnOnce() -> bool,
    ) -> CommandState {
        use CommandId::*;
        let animation_navigation = matches!(command.target,
            CommandTarget::Viewport(binding) if binding.kind == crate::ViewportKind::Animation);
        let drawing_bones = matches!(command.target,
            CommandTarget::Viewport(binding) if self.bone_chain_active_for(binding));
        let transform = match command.target {
            CommandTarget::Viewport(binding) => self.bone_transform(binding),
            _ => None,
        };
        let checked = match command.id {
            BoneTranslate | BoneRotate | BoneScale | BoneShear => {
                command.id.bone_transform() == transform
            }
            ModelingWorkspace => {
                self.layout_id() == crate::LayoutId::BuiltIn(crate::LayoutTemplate::Modeling)
            }
            AnimationWorkspace => {
                self.layout_id() == crate::LayoutId::BuiltIn(crate::LayoutTemplate::Animation)
            }
            PlayPause => self
                .animation()
                .is_some_and(|animation| animation.playing && !animation.physics_preview.manual),
            SelectTool => {
                !drawing_bones
                    && transform.is_none()
                    && !self.manual_active()
                    && self.active_tool() == crate::ToolId::Select
            }
            DrawBoneChain => drawing_bones,
            LassoTool => !self.manual_active() && self.active_tool() == crate::ToolId::Lasso,
            BrushSelectTool => {
                !self.manual_active() && self.active_tool() == crate::ToolId::BrushSelect
            }
            BoneWeightsTool => {
                !self.manual_active() && self.active_tool() == crate::ToolId::BoneWeights
            }
            GlueTool => {
                !animation_navigation
                    && !self.manual_active()
                    && self.active_tool() == crate::ToolId::Glue
            }
            GlueWeights => self.glue_editing_weights(),
            GlueInsertPoint => matches!(command.target, CommandTarget::Viewport(binding)
                if self.manual_glue_controls(binding).is_some_and(|controls| controls.add_glue_point)),
            HandTool => self.active_tool() == crate::ToolId::Hand,
            ManualMesh => self.manual_active(),
            ManualSelect => self.manual_tool() == Some(crate::ManualTool::Select),
            ManualLasso => self.manual_tool() == Some(crate::ManualTool::Lasso),
            ManualCreate => self.manual_tool() == Some(crate::ManualTool::Create),
            ManualDelete => self.manual_tool() == Some(crate::ManualTool::Delete),
            ManualSourceView => self
                .active_session()
                .is_some_and(|s| s.modeling.tools.manual_source_view()),
            ToggleViewportIsolation => matches!(command.target,
                CommandTarget::Viewport(binding) if self.viewport_isolated(binding)),
            ToggleDeformers => self.deformer_visibility().all,
            ToggleBones => matches!(command.target,
                CommandTarget::Viewport(binding)
                    if self.regular_deformers_visible(binding, crate::ControlLayer::Bones)),
            ToggleAncestorDeformers => self.deformer_visibility().ancestors,
            _ => false,
        };
        let disabled_reason = self.command_enabled(command, authoring_available).err();
        CommandState {
            enabled: disabled_reason.is_none(),
            checked,
            disabled_reason,
        }
    }
    pub fn command_available(&self, command: Command) -> bool {
        self.command_enabled(command, || {
            self.authoring_command_capability(command.id)
                .is_ok_and(|state| state == zipzi_contract::authoring::CapabilityState::Available)
        })
        .is_ok()
    }

    fn command_enabled(
        &self,
        command: Command,
        authoring_available: impl FnOnce() -> bool,
    ) -> std::result::Result<(), CommandDisabledReason> {
        use CommandId::*;

        let valid_target = self.command_target_valid(command);
        let disabled = || {
            if command.id.spec().target != CommandTargetKind::Window
                && (command.document().is_none() || command.document() != self.active_id())
            {
                CommandDisabledReason::InvalidDocument
            } else if self.exiting() {
                CommandDisabledReason::Closing
            } else if self.is_busy() {
                CommandDisabledReason::Busy
            } else if !valid_target {
                CommandDisabledReason::InvalidTarget
            } else if command.id == GlueStitch && !self.glue_stitch_selection_valid() {
                CommandDisabledReason::RequiresTwoMeshes
            } else {
                CommandDisabledReason::UnavailableInContext
            }
        };
        if !valid_target {
            return Err(disabled());
        }
        use crate::EditTarget;
        if (matches!(command.id, Undo | Redo) && self.read_only_preview())
            || (command.id.scene_creation_type().is_some()
                && self.edit_target() != EditTarget::Setup)
        {
            return Err(disabled());
        }
        let target = command.document().is_some();
        let modeling = match command.target {
            CommandTarget::Viewport(binding) => {
                binding.kind == crate::ViewportKind::Modeling
                    && self.editing_context() == Some(crate::EditingContext::Modeling)
            }
            _ => self.editing_context() == Some(crate::EditingContext::Modeling),
        };
        let animation_canvas = matches!(command.target, CommandTarget::Viewport(binding)
            if binding.kind == crate::ViewportKind::Animation)
            && self.editing_context() == Some(crate::EditingContext::Animation)
            && !self.cursor_physics_active();
        let view = || match command.target {
            CommandTarget::Viewport(binding) => self.viewport_view(binding).unwrap_or_default(),
            _ => self.view(),
        };
        let metrics = || match command.target {
            CommandTarget::Viewport(binding) => {
                self.viewport_metrics(binding.viewport).unwrap_or_default()
            }
            _ => self.canvas_metrics(),
        };
        let enabled = match command.id {
            PartsTree | DrawOrder | Deformers | BoneTree | Skins | Constraints | Properties
            | Relations | Parameters | Keyforms | BlendShapes | Glue | Pose | Resources
            | Assets | FunctionEditor => {
                !self.exiting() && self.panel_for_command(command.id).is_some()
            }
            SearchAssets => self.active_id().is_some() && !self.exiting(),
            TimelineKeySelection => {
                matches!(command.target, CommandTarget::Timeline(t) if t.panel.is_some())
                    && !self.gesture_active()
                    && !self.viewport_interaction_active()
                    && self.timeline_edit().is_none()
                    && !self.manual_active()
                    && self
                        .document()
                        .is_some_and(|d| !d.has_pending_edit() && !d.linked_preview())
                    && match self.edit_target() {
                        EditTarget::Character | EditTarget::Definition => true,
                        EditTarget::Motion => self.can_key_motion_selection(),
                        _ => false,
                    }
            }
            TimelineDelete
            | TimelineSelectAll
            | TimelineCopy
            | TimelinePaste
            | TimelinePreviousFrame
            | TimelineNextFrame
            | TimelinePreviousKey
            | TimelineNextKey
            | TimelineStart
            | TimelineEnd => target && self.timeline_command_enabled(command.id),
            CreatePart
            | CreateMesh
            | CreateDeformationMesh
            | CreateBoneTreeMesh
            | CreateWarp
            | CreateDeformationWarp
            | CreateBone
            | CreateSlot
            | CreateSkin
            | CreatePlaceholder
            | CreateOffscreen
            | CreatePhysicsGroup
            | CreatePoseGroup
            | CreatePoseEntry
            | CreatePoseLink => {
                self.edit_target() == crate::EditTarget::Setup
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && authoring_available()
            }
            ModelingWorkspace | AnimationWorkspace => !self.exiting(),
            ToggleSetupPreview => {
                target && self.is_setup_target() && !self.is_busy() && !self.exiting()
                    && self.current_viewport_interaction().is_none()
            }
            PlayPause => {
                !modeling
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && self.animation_playable()
            }
            RewindAnimation | ResetAnimation => {
                !modeling && target && !self.is_busy() && !self.exiting()
            }
            ClearExpression => {
                (!modeling || self.animation().is_some_and(|a| a.setup_trial_active()))
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && self.animation().is_some_and(|a| {
                        a.preview_expression().is_some() || !a.expression_schedule().is_empty()
                    })
            }

            Settings | New | Open | ImportModel3 | ImportSpine | ImportPsd => !self.exiting(),
            Quit => true,
            Previous | Next => self.document_count() > 1,
            ApplyLive2dLayout | ApplySpineLayout => !self.exiting(),
            ResetShortcuts | ShowShortcuts => true,
            Close => target,
            Save | SaveAs | SaveUpgradeCopy => target && !self.is_busy(),
            ExportRuntime | ExportSpine | ExportPsd => target && !self.is_busy() && !self.exiting(),
            ExportAnimation => {
                target
                    && !self.is_busy()
                    && !self.exiting()
                    && self
                        .document()
                        .is_some_and(|doc| !doc.model().motion_order().is_empty())
            }
            GenerateMesh => {
                modeling
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && !self.gesture_active()
                    && if self.manual_active() {
                        self.manual_editable()
                            && matches!(command.target,CommandTarget::Viewport(b) if self.manual_for_viewport(b.viewport))
                    } else {
                        self.document()
                            .is_some_and(|d| d.mesh_generation_target().is_ok())
                    }
            }
            ManualMesh => {
                modeling
                    && self.edit_target() == EditTarget::Setup
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && (self.manual_active()
                        || self.document().is_some_and(|d| {
                            !d.context().selections.is_empty()
                                && d.context()
                                    .selections
                                    .iter()
                                    .all(|object| object.kind == crate::ObjectKind::Mesh)
                        }))
            }
            ManualSelect
            | ManualLasso
            | ManualCreate
            | ManualDelete
            | ManualReconnect
            | ManualRemoveSelection
            | ManualPadSource
            | ManualSourceView => {
                modeling
                    && target
                    && !self.is_busy()
                    && self.manual_editable()
                    && matches!(command.target,CommandTarget::Viewport(b) if self.manual_for_viewport(b.viewport))
                    && (command.id != ManualPadSource || !self.gesture_active())
                    && (command.id != ManualSourceView || self.manual_targets().len() == 1)
            }
            GlueFinish => {
                modeling
                    && target
                    && !self.is_busy()
                    && !self.gesture_active()
                    && self.glue_editing_weights()
            }
            GlueWeights => {
                modeling
                    && target
                    && !self.is_busy()
                    && !self.gesture_active()
                    && (matches!(command.target, CommandTarget::Viewport(b) if self.manual_glue_controls(b).is_some_and(|c| c.target.is_some() && c.pair_count > 0))
                        || self.document().is_some_and(|d| {
                            d.context().selections.len() == 1
                                && d.context()
                                    .selection
                                    .as_ref()
                                    .is_some_and(|o| o.kind == crate::ObjectKind::Glue)
                        }))
            }
            GlueStitch | GlueEditStitches => {
                modeling
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && !self.gesture_active()
                    && self.can_edit_stitches(command.id)
            }
            GlueInsertPoint | GlueBind | GlueUnbind => {
                modeling
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && !self.gesture_active()
                    && self.manual_editable()
                    && matches!(command.target, CommandTarget::Viewport(binding)
                    if self.manual_glue_controls(binding).is_some_and(|controls| match command.id {
                        GlueBind => controls.bind_count > 0,
                        GlueUnbind => controls.unbind_count > 0 && self.validate_modeling_press(binding).is_ok(),
                        _ => true,
                    }))
            }
            SetBoneParent | StartIk => modeling && self.can_start_bone_authoring(command),
            CopyObjects | PasteObjects | DuplicateObjects => {
                !(matches!(command.target, CommandTarget::Viewport(_))
                    && !self.canvas_components().is_empty())
                    && (modeling
                        || matches!(
                            command.target,
                            CommandTarget::AnimationLibrary { .. } | CommandTarget::Document(_)
                        ))
                    && target
                    && self.object_clipboard_ready()
                    && if command.id == PasteObjects {
                        self.object_clipboard_can_paste(command.target)
                    } else {
                        !self.object_clipboard_selection(command.target).is_empty()
                    }
            }
            DeleteObject => {
                !(matches!(command.target, CommandTarget::Viewport(_))
                    && !self.canvas_components().is_empty())
                    && (modeling || matches!(command.target, CommandTarget::Document(_)))
                    && target
                    && !self.is_busy()
                    && !self.exiting()
                    && !self.gesture_active()
                    && if self.manual_active() {
                        self.manual_editable()
                            && matches!(command.target, CommandTarget::Viewport(b) if self.manual_for_viewport(b.viewport))
                    } else {
                        self.document().is_some()
                    }
            }
            PaletteMoveUp | PaletteMoveDown | PaletteMoveTo => {
                target && !self.is_busy() && !self.exiting()
            }
            CreateMotion | CreateMotionGroup | CreateExpression | CreateExpressionEntry => {
                !modeling && target && !self.is_busy() && !self.exiting() && authoring_available()
            }
            CreateParameter | CreateParameterGroup => {
                modeling && target && !self.is_busy() && !self.exiting() && authoring_available()
            }
            EditParameter | DeleteParameter | EditParameterGroup | DeleteParameterGroup => {
                modeling && target && !self.is_busy() && !self.exiting() && authoring_available()
            }
            Undo => target && (self.can_undo() || (self.manual_active() && self.gesture_active())),
            Redo => target && (self.can_redo() || (self.manual_active() && self.gesture_active())),
            Deselect => {
                target
                    && !self.is_busy()
                    && !self.gesture_active()
                    && !self.workspace_selection().is_empty()
                    && (modeling
                        || (!self.cursor_physics_active() && !self.viewport_interaction_active()))
            }
            SelectAll => {
                !self.is_busy()
                    && !self.exiting()
                    && !self.gesture_active()
                    && matches!(command.target, CommandTarget::Viewport(binding)
                        if (modeling && self.validate_modeling_press(binding).is_ok())
                        || (animation_canvas && !self.viewport_interaction_active()
                            && self.animation_selection_frame(binding).is_some()))
            }
            CommitProperty | CancelProperty => {
                target
                    && !self.is_busy()
                    && !self.gesture_active()
                    && self.document().is_some_and(|d| d.has_pending_edit())
            }
            id @ (IncreaseDrawOrder
            | DecreaseDrawOrder
            | IncreaseDrawOrderLarge
            | DecreaseDrawOrderLarge) => {
                let step = id.draw_order_step().expect("draw order command");
                modeling
                    && target
                    && self
                        .selected_drawing_priority()
                        .and_then(|p| p.next(step))
                        .is_some()
            }
            ZoomIn => target && !self.is_busy() && !self.gesture_active() && view().zoom < MAX_ZOOM,
            ZoomOut => {
                target && !self.is_busy() && !self.gesture_active() && view().zoom > MIN_ZOOM
            }
            ResetView => target && !self.is_busy() && !self.gesture_active(),
            FitView => target && !self.is_busy() && !self.gesture_active() && metrics().visible(),
            ToggleViewportIsolation => {
                !self.is_busy()
                    && matches!(command.target,
                CommandTarget::Viewport(binding) if self.can_toggle_viewport_isolation(binding))
            }
            CancelGesture => target && !self.is_busy(),
            BoneTranslate | BoneRotate | BoneScale | BoneShear => {
                matches!(command.target, CommandTarget::Viewport(binding) if self.can_transform_bone(binding))
            }
            ViewportKeySelection => matches!(command.target, CommandTarget::Viewport(binding)
                if self.can_key_viewport_selection(binding)),
            BoneKeyTransform => matches!(command.target, CommandTarget::Viewport(binding)
                if self.can_transform_bone(binding) && self.can_key_motion_selection()
                    && self.bone_transform(binding).is_some() && self.primary_pose_bone(binding).is_some()),
            SelectTool | LassoTool | BrushSelectTool | BoneWeightsTool | HandTool => {
                (modeling || animation_canvas) && target && !self.is_busy()
            }
            GlueTool => {
                modeling && self.edit_target() == EditTarget::Setup && target && !self.is_busy()
            }
            DrawBoneChain => matches!(command.target, CommandTarget::Viewport(binding)
                if self.can_draw_bone_chain(binding)),
            ToggleDeformers | ToggleBones | ToggleAncestorDeformers => {
                modeling && target && !self.is_busy()
            }
        };
        enabled.then_some(()).ok_or_else(disabled)
    }
    pub fn dispatch(&mut self, command: Command) -> Result<CommandEffect> {
        ensure!(
            self.command_available(command),
            "Command is unavailable: {:?}",
            self.command_state(command).disabled_reason
        );
        use CommandId::*;
        let viewport = match command.target {
            CommandTarget::Viewport(binding) => Some(binding),
            _ => None,
        };
        match command.id {
            id @ (TimelineDelete
            | TimelineSelectAll
            | TimelineCopy
            | TimelinePaste
            | TimelinePreviousFrame
            | TimelineNextFrame
            | TimelinePreviousKey
            | TimelineNextKey
            | TimelineStart
            | TimelineEnd) => {
                self.dispatch_timeline_command(command.document().unwrap(), id)?;
            }
            ToggleSetupPreview => {
                let id = command.document().unwrap();
                if self.edit_target() == crate::EditTarget::SetupPreview {
                    self.enter_setup(id)?;
                } else {
                    self.enter_setup_preview(id)?;
                }
            }
            PlayPause => self.toggle_animation()?,
            RewindAnimation => self.rewind_animation()?,
            ClearExpression => self.clear_expression()?,
            ResetAnimation => self.reset_animation()?,
            New => {
                self.new_document()?;
            }
            Previous | Next => {
                self.activate(self.adjacent(command.id == Next).unwrap())?;
            }
            Undo | Redo if self.manual_active() && self.gesture_active() => {
                self.cancel_gesture();
            }
            Undo => self.execute_for(command.document().unwrap(), EditorCommand::Undo)?,
            Redo => self.execute_for(command.document().unwrap(), EditorCommand::Redo)?,
            Deselect => {
                if self.canvas_components().is_empty() {
                    self.select_workspace_objects(command.document().unwrap(), Vec::new())?;
                } else if self.editing_context() == Some(crate::EditingContext::Animation) {
                    self.set_animation_vertices(Vec::new());
                } else {
                    self.active_session_mut()
                        .unwrap()
                        .modeling
                        .tools
                        .clear_selection();
                }
            }
            SelectAll if viewport.unwrap().kind == crate::ViewportKind::Animation => {
                self.select_all_animation(viewport.unwrap())?;
            }
            SelectAll => {
                if self.manual_active() {
                    let session = self.active_session_mut().unwrap();
                    session.modeling.tools.manual_select_all(&session.document);
                    return Ok(CommandEffect::Done);
                }
                let frame = self
                    .displayed_modeling_frame(viewport.unwrap())
                    .unwrap()
                    .clone();
                let session = self.active_session_mut().unwrap();
                session
                    .modeling
                    .tools
                    .select_all(&mut session.document, &frame)?;
            }
            CommitProperty => {
                self.execute_for(command.document().unwrap(), EditorCommand::FinishEdit)?
            }
            CancelProperty => {
                self.execute_for(command.document().unwrap(), EditorCommand::CancelEdit)?
            }
            id @ (IncreaseDrawOrder
            | DecreaseDrawOrder
            | IncreaseDrawOrderLarge
            | DecreaseDrawOrderLarge) => {
                let step = id.draw_order_step().expect("draw order command");
                if let Some(nudge) = self.begin_draw_order_nudge(step)? {
                    self.finish_property_edit(&nudge.token)?;
                }
            }
            ZoomIn => self.zoom_viewport(viewport.unwrap(), 0.25, None)?,
            ZoomOut => self.zoom_viewport(viewport.unwrap(), -0.25, None)?,
            ResetView => self.reset_viewport(viewport.unwrap())?,
            FitView => self.fit_viewport(viewport.unwrap())?,
            ToggleViewportIsolation => self.toggle_viewport_isolation(viewport.unwrap())?,
            ViewportKeySelection => self.key_viewport_selection(viewport.unwrap())?,
            BoneKeyTransform => self.key_bone_transform(viewport.unwrap())?,
            BoneTranslate | BoneRotate | BoneScale | BoneShear => {
                let binding = viewport.unwrap();
                if self.active_tool() != crate::ToolId::Select {
                    self.dispatch(Command {
                        id: SelectTool,
                        ..command
                    })?;
                }
                self.set_bone_transform(binding, command.id.bone_transform());
            }
            SelectTool | LassoTool | BrushSelectTool | BoneWeightsTool | GlueTool | HandTool => {
                self.set_bone_transform(viewport.unwrap(), None);
                let tool = match command.id {
                    SelectTool => crate::ToolId::Select,
                    LassoTool => crate::ToolId::Lasso,
                    BrushSelectTool => crate::ToolId::BrushSelect,
                    BoneWeightsTool => crate::ToolId::BoneWeights,
                    GlueTool => crate::ToolId::Glue,
                    _ => crate::ToolId::Hand,
                };
                if viewport.unwrap().kind == crate::ViewportKind::Animation {
                    if let Some(token) = self.viewport_interaction {
                        self.cancel_viewport_interaction(token);
                    }
                    if tool != crate::ToolId::Select {
                        self.clear_bone_transforms();
                    }
                    self.active_session_mut().unwrap().set_animation_tool(tool);
                } else {
                    self.execute_for(command.document().unwrap(), EditorCommand::SetTool(tool))?;
                }
            }
            DrawBoneChain => {
                let binding = viewport.unwrap();
                self.set_bone_transform(binding, None);
                self.set_bone_chain_tool(binding, !self.bone_chain_active_for(binding))?;
            }
            ManualMesh if self.manual_active() => self.exit_manual_mesh(),
            ManualMesh => return Ok(CommandEffect::Host(command)),
            GlueFinish => {
                self.execute(EditorCommand::SetTool(crate::ToolId::Select))?;
            }
            GlueWeights if self.manual_for_viewport(viewport.unwrap().viewport) => {
                let id = self
                    .manual_glue_controls(viewport.unwrap())
                    .and_then(|c| c.target)
                    .unwrap();
                self.exit_manual_mesh();
                self.execute(EditorCommand::SelectObject(crate::ObjectRef::new(
                    crate::ObjectKind::Glue,
                    id,
                )))?;
                self.execute(EditorCommand::SetTool(crate::ToolId::Glue))?;
            }
            GlueWeights => {
                self.execute(EditorCommand::SetTool(crate::ToolId::Glue))?;
            }
            GlueStitch | GlueEditStitches => {
                self.open_stitch_editor(command.id, viewport.unwrap())?;
            }
            GlueInsertPoint => {
                self.active_session_mut()
                    .unwrap()
                    .modeling
                    .tools
                    .toggle_manual_glue_insert();
            }
            GlueBind | GlueUnbind => {
                let binding = viewport.unwrap();
                self.validate_modeling_press(binding)?;
                let frame = self.displayed_modeling_frame(binding).unwrap().clone();
                let session = self.active_session_mut().unwrap();
                if session.modeling.tools.edit_manual_glue(
                    &mut session.document,
                    &frame,
                    command.id == GlueBind,
                )? {
                    session.invalidate_scene();
                }
            }
            ManualSelect | ManualLasso | ManualCreate | ManualDelete => {
                let tool = match command.id {
                    ManualLasso => crate::ManualTool::Lasso,
                    ManualCreate => crate::ManualTool::Create,
                    ManualDelete => crate::ManualTool::Delete,
                    _ => crate::ManualTool::Select,
                };
                let session = self.active_session_mut().unwrap();
                session
                    .modeling
                    .tools
                    .set_manual_tool(tool, &mut session.document);
                session.invalidate_scene();
            }
            CopyObjects | PasteObjects | DuplicateObjects => {
                return Ok(CommandEffect::Host(command));
            }
            DeleteObject if !self.manual_active() => return Ok(CommandEffect::Host(command)),
            ManualRemoveSelection | DeleteObject => {
                let session = self.active_session_mut().unwrap();
                if session
                    .modeling
                    .tools
                    .manual_delete_selection(&mut session.document)?
                {
                    session.invalidate_scene();
                }
            }
            ManualReconnect => {
                let session = self.active_session_mut().unwrap();
                let target = session.modeling.tools.manual_target().unwrap().clone();
                let changed = session.document.apply_manual_mesh_once(
                    &target,
                    zipzi_contract::authoring::ManualMeshOperation::Reconnect,
                )?;
                session
                    .modeling
                    .tools
                    .refresh_manual_source(&session.document)?;
                if changed {
                    session.invalidate_scene();
                }
            }
            ManualPadSource => {
                let session = self.active_session_mut().unwrap();
                let target = session.modeling.tools.manual_target().unwrap().clone();
                if session.document.pad_manual_mesh_source(&target, 4)? {
                    session
                        .modeling
                        .tools
                        .refresh_manual_source(&session.document)?;
                    session.invalidate_scene();
                }
            }
            ManualSourceView => {
                let session = self.active_session_mut().unwrap();
                session
                    .modeling
                    .tools
                    .settle_manual(&mut session.document)?;
                session.modeling.tools.toggle_manual_source_view();
                session.invalidate_scene();
            }
            ToggleDeformers => {
                self.execute_for(command.document().unwrap(), EditorCommand::ToggleDeformers)?
            }
            ToggleBones => {
                let binding = viewport.unwrap();
                let visible = self.regular_deformers_visible(binding, crate::ControlLayer::Bones);
                self.set_regular_deformers_visible(binding, crate::ControlLayer::Bones, !visible);
            }
            ToggleAncestorDeformers => self.execute_for(
                command.document().unwrap(),
                EditorCommand::ToggleAncestorDeformers,
            )?,
            CancelGesture => {
                let exit_manual = self.manual_active() && !self.gesture_active();
                let binding = viewport.unwrap();
                if !self.viewport_interaction_active() && !self.gesture_active() {
                    self.set_bone_transform(binding, None);
                }
                if !self.viewport_interaction.is_some_and(|token| {
                    token.binding == binding
                        && token.kind == crate::ViewportInteractionKind::CreateBone
                }) {
                    self.cancel_bone_chain_for(binding);
                }
                if let Some(token) = self
                    .viewport_interaction
                    .filter(|token| token.binding == binding)
                {
                    self.cancel_viewport_interaction(token);
                }
                self.cancel_gesture_for(binding);
                if self.picking_weight_bones() {
                    self.execute(EditorCommand::CancelBoneBinding)?;
                }
                if exit_manual {
                    self.exit_manual_mesh();
                }
            }
            ModelingWorkspace
            | AnimationWorkspace
            | FunctionEditor
            | Open
            | ImportModel3
            | Settings
            | ImportSpine
            | ImportPsd
            | ExportRuntime
            | ExportAnimation
            | ExportSpine
            | ExportPsd
            | Save
            | SaveAs
            | SaveUpgradeCopy
            | Close
            | Quit
            | PaletteMoveUp
            | PaletteMoveDown
            | PaletteMoveTo
            | SetBoneParent
            | TimelineKeySelection
            | StartIk
            | CreatePart
            | CreatePhysicsGroup
            | CreatePoseGroup
            | CreatePoseEntry
            | CreatePoseLink
            | CreateMotion
            | CreateMotionGroup
            | CreateExpression
            | CreateExpressionEntry
            | CreateMesh
            | CreateWarp
            | CreateBone
            | CreateSlot
            | CreateSkin
            | CreatePlaceholder
            | CreateOffscreen
            | CreateBoneTreeMesh
            | CreateDeformationMesh
            | CreateDeformationWarp
            | CreateParameter
            | EditParameter
            | DeleteParameter
            | CreateParameterGroup
            | EditParameterGroup
            | DeleteParameterGroup
            | GenerateMesh
            | PartsTree
            | BoneTree
            | Deformers
            | Parameters
            | Properties
            | DrawOrder
            | Relations
            | Keyforms
            | BlendShapes
            | Skins
            | Constraints
            | Glue
            | Assets
            | SearchAssets
            | Pose
            | Resources
            | ApplyLive2dLayout
            | ApplySpineLayout
            | ResetShortcuts
            | ShowShortcuts => return Ok(CommandEffect::Host(command)),
        }
        Ok(CommandEffect::Done)
    }
}
