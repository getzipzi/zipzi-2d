//! Dispatch shared editor commands and coordinate their UI effects.
use super::*;
use crate::project::ImportKind;
use gpui_kit::component::WindowExt;
use zipzi_editor_core::{Command, CommandEffect, CommandId};

impl EditorView {
    pub(crate) fn object_deletion_invocation(
        &self,
        source: zipzi_editor_core::CommandSource,
        window: &Window,
        cx: &App,
    ) -> Command {
        let focused = self.focused_input_target(window, cx);
        let local = focused.or_else(|| {
            (source == zipzi_editor_core::CommandSource::NativeMenu)
                .then(|| self.input_router.menu_target.get())
                .flatten()
        });
        crate::input_routing::command_at(self, cx, CommandId::DeleteObject, local)
            .with_source(source)
    }

    pub(crate) fn viewport_command(
        &self,
        id: CommandId,
        source: zipzi_editor_core::CommandSource,
    ) -> Command {
        if source == zipzi_editor_core::CommandSource::NativeMenu {
            match (id.spec().scope, self.input_router.menu_target.get()) {
                (
                    zipzi_editor_core::CommandScope::Viewport,
                    Some(crate::input_routing::LocalTarget::Viewport(binding)),
                ) => return self.editor.command_for_viewport(id, binding, source),
                (
                    zipzi_editor_core::CommandScope::Timeline,
                    Some(crate::input_routing::LocalTarget::Timeline(binding)),
                ) => return self.editor.command_for_timeline(id, binding, source),
                (
                    zipzi_editor_core::CommandScope::Viewport
                    | zipzi_editor_core::CommandScope::Timeline,
                    Some(_),
                ) => {
                    return Command {
                        id,
                        source,
                        target: zipzi_editor_core::CommandTarget::Unavailable,
                    };
                }
                _ => {}
            }
        }
        if id.spec().scope == zipzi_editor_core::CommandScope::Timeline {
            return self
                .dock
                .as_ref()
                .and_then(|dock| self.editor.timeline_binding(dock.timeline_id))
                .map(|binding| self.editor.command_for_timeline(id, binding, source))
                .unwrap_or(Command {
                    id,
                    source,
                    target: zipzi_editor_core::CommandTarget::Unavailable,
                });
        }
        if id.spec().scope == zipzi_editor_core::CommandScope::Viewport {
            if let Some(viewport) = self.presentation.focused_viewport {
                return self
                    .editor
                    .viewport_binding(viewport)
                    .map(|binding| self.editor.command_for_viewport(id, binding, source))
                    .unwrap_or(zipzi_editor_core::Command {
                        id,
                        source,
                        target: zipzi_editor_core::CommandTarget::Unavailable,
                    });
            }
        }
        self.editor.command(id).with_source(source)
    }

    pub(super) fn run_command(
        &mut self,
        id: CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_viewports();
        let command = if id == CommandId::DeleteObject {
            self.object_deletion_invocation(zipzi_editor_core::CommandSource::Direct, window, cx)
        } else {
            self.viewport_command(id, zipzi_editor_core::CommandSource::Direct)
        };
        self.run_invocation(command, window, cx);
    }

    pub(crate) fn authoring_shortcut_blocked(&self) -> bool {
        self.constraint_draft().is_some()
            || self.audition_active().is_some()
            || self.authoring.path_position.is_some()
            || self.authoring.mesh_generation.is_some()
    }

    pub(super) fn run_invocation(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = command.id;
        if (id == CommandId::DeleteObject
            || id.is_object_clipboard()
            || matches!(
                id,
                CommandId::TimelineCopy
                    | CommandId::TimelinePaste
                    | CommandId::TimelineSelectAll
                    | CommandId::SelectAll
            ))
            && self.has_focused_input(window, cx)
        {
            return;
        }
        if matches!(
            id,
            CommandId::ToggleSetupPreview
                | CommandId::SetBoneParent
                | CommandId::StartIk
                | CommandId::ViewportKeySelection
                | CommandId::TimelineKeySelection
                | CommandId::BoneKeyTransform
        ) && (self.authoring_shortcut_blocked()
            || self.has_focused_input(window, cx)
            || cx.has_active_drag())
        {
            return;
        }
        if self.authoring.mesh_generation.is_some() && id == CommandId::CancelGesture {
            self.cancel_mesh_generation(cx);
            return;
        }
        if self.authoring.mesh_generation.is_some() && id == CommandId::GenerateMesh {
            self.cancel_mesh_generation(cx);
            return;
        }
        if self.modal || window.has_active_dialog(cx) {
            return;
        }
        if let zipzi_editor_core::CommandTarget::Viewport(binding) = command.target {
            if !self.viewport_displayed(binding.viewport, window, cx) {
                return;
            }
        }
        // Redo availability depends on pending candidates. Cancel them before
        // querying the document command, after native text routing has run.
        if matches!(id, CommandId::Undo | CommandId::Redo)
            && command.document().is_some()
            && command.document() == self.editor.active_id()
            && !self.editor.is_busy()
            && !self.editor.exiting()
        {
            if !self.settle_property_inputs(
                command.document().unwrap(),
                crate::editing::InputBoundary::Discard,
                window,
                cx,
            ) {
                return;
            }
        }
        if !self.editor.command_available(command) {
            if id.is_object_clipboard()
                && !self.editor.object_clipboard_ready()
                && self.editor.editing_context()
                    == Some(zipzi_editor_core::EditingContext::Modeling)
            {
                self.set_status_message(t!("object_clipboard.finish_tool").into_owned(), cx);
            }
            return;
        }
        if id == CommandId::ClearExpression && self.editor.is_setup_target() {
            self.presentation.animation_anchor = None;
        }
        if let Some(document) = self.editor.active_id() {
            let boundary = match id {
                CommandId::New
                | CommandId::Previous
                | CommandId::Next
                | CommandId::Deselect
                | CommandId::SelectAll
                | CommandId::GenerateMesh
                | CommandId::ManualMesh => Some(crate::editing::InputBoundary::CommitText),
                _ => None,
            };
            if let Some(boundary) = boundary {
                if !self.settle_property_inputs(document, boundary, window, cx) {
                    return;
                }
            }
        }
        let previous = self.editor.active_id();
        match self.editor.dispatch(command) {
            Ok(CommandEffect::Done) => {
                if matches!(
                    id,
                    CommandId::ToggleSetupPreview
                        | CommandId::PlayPause
                        | CommandId::RewindAnimation
                        | CommandId::ResetAnimation
                        | CommandId::ClearExpression
                        | CommandId::TimelinePreviousFrame
                        | CommandId::TimelineNextFrame
                        | CommandId::TimelinePreviousKey
                        | CommandId::TimelineNextKey
                        | CommandId::TimelineStart
                        | CommandId::TimelineEnd
                ) {
                    self.presentation.animation_anchor = None;
                }
                if matches!(
                    id,
                    CommandId::SelectTool
                        | CommandId::BoneTranslate
                        | CommandId::BoneRotate
                        | CommandId::BoneScale
                        | CommandId::BoneShear
                        | CommandId::LassoTool
                        | CommandId::BrushSelectTool
                        | CommandId::DrawBoneChain
                        | CommandId::BoneWeightsTool
                        | CommandId::GlueTool
                        | CommandId::HandTool
                        | CommandId::ManualMesh
                        | CommandId::ManualSelect
                        | CommandId::ManualLasso
                        | CommandId::ManualCreate
                        | CommandId::ManualDelete
                        | CommandId::CancelGesture
                ) {
                    if let zipzi_editor_core::CommandTarget::Viewport(binding) = command.target {
                        if let Some(surface) = self.viewport_surface(binding.viewport, cx) {
                            let token = surface.update(cx, |surface, _| surface.cancel_pointer());
                            if let Some(token) = token {
                                self.editor.cancel_viewport_interaction(token);
                            }
                            if command.source != zipzi_editor_core::CommandSource::Shortcut
                                || id.bone_transform().is_some()
                            {
                                window.focus(&surface.read(cx).focus_handle(cx), cx);
                            }
                        }
                    }
                }
                if self.editor.active_id() != previous {
                    window.focus(&self.focus, cx);
                    self.refresh_document(window, cx);
                } else {
                    self.redraw(cx);
                }
            }
            Ok(CommandEffect::Host(command)) => match command.id {
                CommandId::ModelingWorkspace => {
                    self.switch_workspace(zipzi_editor_core::LayoutTemplate::Modeling, window, cx)
                }
                CommandId::AnimationWorkspace => {
                    self.switch_workspace(zipzi_editor_core::LayoutTemplate::Animation, window, cx)
                }
                CommandId::Settings => self.open_settings(window, cx),
                CommandId::Open => self.open(window, cx),
                CommandId::ImportModel3 => self.import(ImportKind::Model3, window, cx),
                CommandId::ImportSpine => self.import(ImportKind::Spine, window, cx),
                CommandId::ImportPsd => self.import(ImportKind::Psd, window, cx),
                CommandId::ExportRuntime
                | CommandId::ExportSpine
                | CommandId::ExportPsd => self.open_export(command, window, cx),
                CommandId::ExportAnimation => self.open_animation_export(window, cx),
                CommandId::Save => self.save(false, window, cx),
                CommandId::SaveAs => self.save(true, window, cx),
                CommandId::SaveUpgradeCopy => self.save_upgrade_copy(window, cx),
                CommandId::Close => self.close_active(window, cx),
                CommandId::Quit => self.close(window, cx),
                CommandId::GenerateMesh => {
                    let owner = cx.weak_entity();
                    window.defer(cx, move |window, cx| {
                        if owner
                            .upgrade()
                            .is_none_or(|owner| !owner.read(cx).editor.command_available(command))
                        {
                            return;
                        }
                        if let Err(error) = crate::ui::mesh_generation::MeshGenerationPanel::open(
                            owner.clone(),
                            command.document().unwrap(),
                            window,
                            cx,
                        ) {
                            if let Some(owner) = owner.upgrade() {
                                owner.update(cx, |owner, cx| {
                                    owner.set_edit_error(error.to_string(), cx);
                                });
                            }
                        }
                    });
                    cx.notify();
                }
                CommandId::ManualMesh => {
                    if let Err(error) = self.editor.enter_manual_mesh(command.document().unwrap()) {
                        self.set_edit_error(
                            crate::ui::manual_mesh::diagnostic(&error.to_string()),
                            cx,
                        );
                    }
                    self.redraw(cx);
                }
                CommandId::PaletteMoveUp
                | CommandId::PaletteMoveDown
                | CommandId::PaletteMoveTo => {
                    self.handle_palette_command(command, window, cx);
                }
                id @ (CommandId::CreatePhysicsGroup
                | CommandId::CreatePoseGroup
                | CommandId::CreatePoseEntry
                | CommandId::CreatePoseLink) => {
                    if let Some(context) = crate::authoring::AuthoringContext::capture(&self.editor)
                    {
                        let kind = id.business_creation_kind().unwrap();
                        let at = self.editor.active_inspection().and_then(|i| i.object());
                        self.run_business_action(
                            context,
                            zipzi_editor_core::BusinessAction::Create(kind, at),
                            window,
                            cx,
                        );
                    }
                }
                CommandId::CreateMotion
                | CommandId::CreateMotionGroup
                | CommandId::CreateExpression
                | CommandId::CreateExpressionEntry => {
                    self.handle_animation_creation(command, window, cx)
                }
                CommandId::CreateParameter
                | CommandId::EditParameter
                | CommandId::DeleteParameter
                | CommandId::CreateParameterGroup
                | CommandId::EditParameterGroup
                | CommandId::DeleteParameterGroup => {
                    self.handle_parameter_command(command, window, cx);
                }
                CommandId::CopyObjects | CommandId::PasteObjects | CommandId::DuplicateObjects => {
                    let objects = self
                        .editor
                        .object_clipboard_selection(command.target)
                        .to_vec();
                    self.run_object_clipboard(
                        command.document().unwrap(),
                        id,
                        &objects,
                        Default::default(),
                        window,
                        cx,
                    );
                }
                CommandId::TimelineKeySelection => {
                    if let Some(dock) = &self.dock {
                        let panel = dock.timeline.clone();
                        window.defer(cx, move |window, cx| {
                            panel.update(cx, |panel, cx| panel.key_selection(command, window, cx));
                        });
                    }
                }
                CommandId::SetBoneParent => self.choose_bone_parent(command, window, cx),
                CommandId::StartIk => {
                    if let Some(context) = crate::authoring::AuthoringContext::capture(&self.editor)
                    {
                        let selection = self.editor.workspace_selection().to_vec();
                        self.start_constraint(
                            context,
                            crate::authoring::constraints::Solver::Ik,
                            &selection,
                            window,
                            cx,
                        );
                    }
                }
                CommandId::DeleteObject => self.handle_object_deletion_command(command, window, cx),
                CommandId::CreatePart
                | CommandId::CreateMesh
                | CommandId::CreateDeformationMesh
                | CommandId::CreateBoneTreeMesh
                | CommandId::CreateWarp
                | CommandId::CreateDeformationWarp
                | CommandId::CreateBone
                | CommandId::CreateSlot
                | CommandId::CreateSkin
                | CommandId::CreatePlaceholder
                | CommandId::CreateOffscreen => {
                    self.handle_scene_creation_command(command, window, cx)
                }
                id @ (CommandId::PartsTree
                | CommandId::DrawOrder
                | CommandId::Deformers
                | CommandId::BoneTree
                | CommandId::Skins
                | CommandId::Constraints
                | CommandId::Properties
                | CommandId::Relations
                | CommandId::Parameters
                | CommandId::Keyforms
                | CommandId::BlendShapes
                | CommandId::Glue
                | CommandId::Pose
                | CommandId::Resources
                | CommandId::Assets
                | CommandId::FunctionEditor) => {
                    if let (Some(kind), Some(dock)) =
                        (self.editor.panel_for_command(id), &mut self.dock)
                    {
                        dock.toggle(kind, window, cx);
                    }
                    cx.notify();
                }
                CommandId::SearchAssets => {
                    self.show_panel(zipzi_editor_core::PanelKind::Assets, window, cx);
                    if let Some(dock) = &self.dock {
                        dock.assets.update(cx, |p, cx| p.focus_search(window, cx));
                    }
                }
                CommandId::ApplyLive2dLayout => {
                    self.apply_layout_preset(crate::docking::LayoutPreset::Live2d, window, cx)
                }
                CommandId::ApplySpineLayout => {
                    self.apply_layout_preset(crate::docking::LayoutPreset::Spine, window, cx)
                }
                CommandId::ResetShortcuts => match keybindings::reset(cx) {
                    Ok(()) => self.shortcuts_changed(cx),
                    Err(e) => self.set_edit_error(e.to_string(), cx),
                },
                CommandId::ShowShortcuts => keybindings::show(cx.entity().downgrade(), window, cx),
                id @ (CommandId::ToggleSetupPreview
                | CommandId::PlayPause
                | CommandId::RewindAnimation
                | CommandId::ClearExpression
                | CommandId::ResetAnimation
                | CommandId::TimelineDelete
                | CommandId::TimelineSelectAll
                | CommandId::TimelineCopy
                | CommandId::TimelinePaste
                | CommandId::TimelinePreviousFrame
                | CommandId::TimelineNextFrame
                | CommandId::TimelinePreviousKey
                | CommandId::TimelineNextKey
                | CommandId::TimelineStart
                | CommandId::TimelineEnd
                | CommandId::New
                | CommandId::Previous
                | CommandId::Next
                | CommandId::Undo
                | CommandId::Redo
                | CommandId::Deselect
                | CommandId::SelectAll
                | CommandId::CommitProperty
                | CommandId::CancelProperty
                | CommandId::ZoomIn
                | CommandId::IncreaseDrawOrder
                | CommandId::DecreaseDrawOrder
                | CommandId::IncreaseDrawOrderLarge
                | CommandId::DecreaseDrawOrderLarge
                | CommandId::ZoomOut
                | CommandId::ResetView
                | CommandId::BoneKeyTransform
                | CommandId::ViewportKeySelection
                | CommandId::FitView
                | CommandId::ToggleViewportIsolation
                | CommandId::SelectTool
                | CommandId::BoneTranslate
                | CommandId::BoneRotate
                | CommandId::BoneScale
                | CommandId::BoneShear
                | CommandId::LassoTool
                | CommandId::BrushSelectTool
                | CommandId::DrawBoneChain
                | CommandId::ManualLasso
                | CommandId::ManualPadSource
                | CommandId::ManualSelect
                | CommandId::ManualCreate
                | CommandId::ManualDelete
                | CommandId::ManualReconnect
                | CommandId::ManualRemoveSelection
                | CommandId::ManualSourceView
                | CommandId::BoneWeightsTool
                | CommandId::GlueTool
                | CommandId::GlueStitch
                | CommandId::GlueEditStitches
                | CommandId::GlueFinish
                | CommandId::GlueWeights
                | CommandId::GlueInsertPoint
                | CommandId::GlueBind
                | CommandId::GlueUnbind
                | CommandId::HandTool
                | CommandId::ToggleDeformers
                | CommandId::ToggleBones
                | CommandId::ToggleAncestorDeformers
                | CommandId::CancelGesture) => {
                    self.set_edit_error(format!("Command {id:?} belongs to Editor Core"), cx);
                }
            },
            Err(e) => {
                self.set_edit_error(e.to_string(), cx);
            }
        }
    }
}
