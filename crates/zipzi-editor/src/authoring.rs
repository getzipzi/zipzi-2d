//! Host adaptation shared by toolbar, menu and shortcut object operations.
//! Typed core planners own validation, defaults and publication; this layer owns
//! input boundaries and inspection. Inspection never activates resource playback.
use crate::*;
use gpui_kit::component::WindowExt;
use zipzi_editor_core::{DocumentId, EditingContextToken, ObjectKind, ObjectRef, OperationResult};
pub(crate) mod animation;
mod availability;
pub(crate) mod binding;
pub(crate) mod business;
pub(crate) mod constraints;
mod presentation;
pub(crate) mod texture;
pub(crate) use availability::{authoring_error, error_code};
pub(crate) mod object_deletion;
pub(crate) mod scene_creation;
pub(crate) use presentation::AuthoringPresentation;

/// A deferred menu must not target a restored incarnation of a deleted object.
/// Until a domain supplies a narrower address, reject changed document versions.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct AuthoringContext {
    editing: EditingContextToken,
    revision: u64,
}
impl AuthoringContext {
    pub fn capture(editor: &Editor) -> Option<Self> {
        Some(Self {
            editing: editor.editing_context_token()?,
            revision: editor.document()?.model_generation(),
        })
    }
}

/// A presentation-only resource destination dialog keeps the ongoing run alive.
/// The view retires its guard on close/drop; document/workspace changes expire it.
#[derive(Clone)]
pub(crate) struct PlaybackDialogGuard {
    context: AuthoringContext,
    active: std::rc::Rc<std::cell::Cell<bool>>,
}
impl PlaybackDialogGuard {
    pub(crate) fn new(context: AuthoringContext) -> Self {
        Self {
            context,
            active: std::rc::Rc::new(std::cell::Cell::new(true)),
        }
    }
    pub(crate) fn valid(&self, editor: &Editor) -> bool {
        self.active.get() && editor.editing_context_token() == Some(self.context.editing)
    }
    pub(crate) fn close(&self) {
        self.active.set(false);
    }
}

/// Unsupported actions are absent. Unavailable actions retain the core reason.
pub(crate) struct ActionAvailability {
    pub enabled: bool,
    pub reason: Option<SharedString>,
}
impl ActionAvailability {
    pub fn from_core(state: &zipzi_contract::authoring::CapabilityState) -> Option<Self> {
        use zipzi_contract::authoring::CapabilityState;
        match state {
            CapabilityState::Unsupported { .. } => None,
            CapabilityState::Available => Some(Self {
                enabled: true,
                reason: None,
            }),
            CapabilityState::Unavailable { code } => Some(Self {
                enabled: false,
                reason: Some(
                    availability::reason_message(code)
                        .map(Into::into)
                        .unwrap_or_else(|| (*code).into()),
                ),
            }),
        }
    }
}

#[derive(Default)]
pub(super) struct AuthoringSession {
    pub(crate) constraint_draft: Option<authoring::constraints::ConstraintDraft>,
    pub(crate) path_position: Option<authoring::constraints::path::PositionDrag>,
    pub(crate) constraint_audition: Option<authoring::constraints::audition::Audition>,
    pub(crate) constraint_order: Option<authoring::constraints::management::OrderPreview>,
    pub(crate) dialog_property_preview: Option<zipzi_editor_core::PropertyEditToken>,
    pub(crate) mesh_generation: Option<Entity<ui::mesh_generation::MeshGenerationPanel>>,
    pub(crate) property_forms: properties::form::PropertyForms,
    pub(crate) playback_dialog: Option<authoring::PlaybackDialogGuard>,
    pub(crate) texture_loads: std::collections::HashMap<String, authoring::texture::TextureLoad>,
}

impl EditorView {
    /// Keep menu labels compact; explain unavailable actions through normal feedback.
    pub(crate) fn authoring_menu_feedback(
        &mut self,
        context: AuthoringContext,
        reason: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal || window.has_active_dialog(cx) {
            return true;
        }
        if AuthoringContext::capture(&self.editor) != Some(context) {
            self.set_status_message(t!("authoring.move_stale").into_owned(), cx);
            return true;
        }
        if let Some(reason) = reason {
            self.set_status_message(reason, cx);
            return true;
        }
        false
    }

    pub(crate) fn execute_authoring(
        &mut self,
        context: AuthoringContext,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce(&mut Editor, DocumentId) -> anyhow::Result<OperationResult>,
    ) -> anyhow::Result<OperationResult> {
        anyhow::ensure!(
            !self.modal
                && !window.has_active_dialog(cx)
                && AuthoringContext::capture(&self.editor) == Some(context),
            "Object operation context changed"
        );
        anyhow::ensure!(
            self.prepare_property_inputs(context.editing.document, window, cx),
            "Finish the current input before editing objects"
        );
        operation(&mut self.editor, context.editing.document)
    }

    pub(crate) fn inspect_authoring_object(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
        focus_field: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.editor.active_id() == Some(document),
            "Document changed"
        );
        self.editor
            .inspect_authoring_object(document, object.clone())?;
        if object.kind.is_binding() {
            self.reveal_keyforms(window, cx);
        }
        if let Some(dock) = &self.dock {
            dock.show(zipzi_editor_core::PanelKind::Properties, None, window, cx);
            if focus_field {
                let panel = dock.properties.downgrade();
                let context = AuthoringContext::capture(&self.editor);
                // The owner borrow has ended before controls synchronize their form.
                window.defer(cx, move |window, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.focus_authoring_object(context, document, &object, window, cx);
                    });
                });
            }
        }
        Ok(())
    }

    pub(crate) fn present_created_object(
        &mut self,
        document: DocumentId,
        result: &OperationResult,
        kind: ObjectKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<ObjectRef>> {
        self.present_authoring_result(
            document,
            result,
            AuthoringPresentation::Created {
                kind,
                projection: None,
            },
            window,
            cx,
        )
    }
}

pub(crate) fn creation_commands() -> impl Iterator<Item = zipzi_editor_core::CommandId> {
    scene_creation::all_commands().chain([
        zipzi_editor_core::CommandId::CreatePhysicsGroup,
        zipzi_editor_core::CommandId::CreatePoseGroup,
        zipzi_editor_core::CommandId::CreatePoseEntry,
        zipzi_editor_core::CommandId::CreatePoseLink,
        zipzi_editor_core::CommandId::CreateMotion,
        zipzi_editor_core::CommandId::CreateMotionGroup,
        zipzi_editor_core::CommandId::CreateExpression,
        zipzi_editor_core::CommandId::CreateExpressionEntry,
        zipzi_editor_core::CommandId::CreateParameter,
        zipzi_editor_core::CommandId::CreateParameterGroup,
    ])
}
pub(crate) fn availability_reason(code: &str) -> String {
    availability::reason_message(code).unwrap_or_else(|| code.to_owned())
}
