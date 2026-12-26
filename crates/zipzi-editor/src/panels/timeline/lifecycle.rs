//! Interaction lifecycle and reconciliation with the editor's current target.
//! Target changes and stale tokens only reconcile local UI state. Explicit
//! cancellation redraws the owner; dock deactivation defers that work until the
//! owner is released. Keep those notification and cancellation boundaries distinct.
use super::*;

/// The domain operation behind local pointer/number state. This is the common
/// source for capture validity, reconciliation and delayed cancellation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TimelineOperation {
    Navigation(zipzi_editor_core::TimelineBinding),
    Onion(zipzi_editor_core::OnionDrag),
    Curve(
        zipzi_editor_core::TimelineBinding,
        zipzi_editor_core::CurveCandidate,
    ),
    Scrub(zipzi_editor_core::TimelineScrubToken),
    Edit(
        zipzi_editor_core::TimelineBinding,
        TimelineCandidateIdentity,
    ),
    Duration(
        zipzi_editor_core::TimelineBinding,
        zipzi_editor_core::PropertyEditToken,
    ),
    Expression(
        zipzi_editor_core::TimelineBinding,
        zipzi_editor_core::PropertyEditToken,
        String,
    ),
}
impl TimelineOperation {
    pub(super) fn binding(&self) -> zipzi_editor_core::TimelineBinding {
        match self {
            Self::Navigation(binding)
            | Self::Curve(binding, _)
            | Self::Edit(binding, _)
            | Self::Duration(binding, _)
            | Self::Expression(binding, ..) => *binding,
            Self::Scrub(token) => token.binding,
            Self::Onion(token) => token.binding,
        }
    }
    pub(crate) fn valid(&self, editor: &zipzi_editor_core::Editor) -> bool {
        match self {
            Self::Navigation(binding) => editor.timeline_binding_valid(*binding),
            Self::Onion(token) => editor.onion_drag_valid(*token),
            Self::Curve(binding, token) => editor.function_curve_owned(*binding, *token),
            Self::Scrub(token) => editor.timeline_scrub_valid(*token),
            Self::Edit(binding, token) => editor.timeline_edit_owned(*binding, *token),
            Self::Duration(binding, token) => {
                editor.timeline_binding_valid(*binding)
                    && editor.property_edit_owned(token)
                    && editor
                        .animation()
                        .is_some_and(|animation| !animation.playing)
            }
            Self::Expression(binding, token, expression) => {
                editor.timeline_binding_valid(*binding)
                    && editor.property_edit_owned(token)
                    && expressions::can_edit_expression(editor)
                    && editor.expression_target() == Some(expression.as_str())
            }
        }
    }
    pub(super) fn cancel(self, owner: &mut EditorView) {
        match self {
            Self::Curve(binding, token) => owner.editor.cancel_function_curve(binding, token),
            Self::Onion(token) => owner.editor.end_onion_drag(token, false),
            Self::Edit(binding, token) if owner.editor.timeline_edit_owned(binding, token) => {
                owner
                    .editor
                    .cancel_timeline_edit_for(binding.document, token);
            }
            Self::Scrub(token) if owner.editor.cancel_timeline_scrub(token) => {
                owner.presentation.animation_anchor = None;
            }
            Self::Duration(_, token) | Self::Expression(_, token, _) => {
                owner.editor.cancel_property_edit(&token);
            }
            _ => {}
        }
    }
}
pub(crate) struct InteractionCancellation(Option<TimelineOperation>);
impl InteractionCancellation {
    pub(crate) fn apply(self, owner: &mut EditorView) {
        if let Some(operation) = self.0 {
            operation.cancel(owner);
        }
    }

    fn defer(self, owner: WeakEntity<EditorView>, cx: &mut App) {
        cx.defer(move |cx| {
            let _ = owner.update(cx, |owner, cx| {
                self.apply(owner);
                owner.redraw(cx);
            });
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) binding: zipzi_editor_core::TimelineBinding,
    pub(super) document: DocumentId,
    pub(super) workspace: u64,
    pub(super) model: u64,
    pub(super) clip: String,
    pub(super) function: Option<zipzi_editor_core::EditingContextToken>,
    pub(super) mode: AnimationPreviewMode,
}

impl TimelineInteraction {
    pub(super) fn pointer_mut(interaction: &mut Option<Self>) -> Option<&mut input::Gesture> {
        match interaction {
            Some(TimelineInteraction::Pointer(gesture)) => Some(gesture),
            _ => None,
        }
    }

    pub(super) fn expression_mut(
        interaction: &mut Option<Self>,
    ) -> Option<&mut expressions::ValueEdit> {
        match interaction {
            Some(TimelineInteraction::Expression(edit)) => Some(edit),
            _ => None,
        }
    }

    pub(super) fn captures_pointer(&self) -> bool {
        match self {
            Self::Pointer(_)
            | Self::Onion(_)
            | Self::Divider(_)
            | Self::Expression(_)
            | Self::Sample(_) => true,
            Self::Number(edit) => edit.sliding,
        }
    }

    pub(super) fn cancel_on_focus_loss(&self) -> bool {
        matches!(
            self,
            Self::Pointer(_)
                | Self::Onion(_)
                | Self::Divider(_)
                | Self::Expression(_)
                | Self::Sample(_)
        ) || matches!(self, Self::Number(edit) if edit.sliding)
    }
}

impl FunctionEditor {
    pub(super) fn gesture(&self) -> Option<&input::Gesture> {
        match &self.interaction {
            Some(TimelineInteraction::Pointer(gesture)) => Some(gesture),
            _ => None,
        }
    }

    pub(super) fn set_gesture(&mut self, gesture: input::Gesture) {
        self.interaction = Some(TimelineInteraction::Pointer(gesture));
    }

    pub(super) fn take_gesture(&mut self) -> Option<input::Gesture> {
        match self
            .interaction
            .take_if(|state| matches!(state, TimelineInteraction::Pointer(_)))
        {
            Some(TimelineInteraction::Pointer(gesture)) => Some(gesture),
            _ => None,
        }
    }

    pub(super) fn number_edit(&self) -> Option<&values::NumberEdit> {
        match &self.interaction {
            Some(TimelineInteraction::Number(edit)) => Some(edit),
            _ => None,
        }
    }

    pub(super) fn number_edit_mut(&mut self) -> Option<&mut values::NumberEdit> {
        match &mut self.interaction {
            Some(TimelineInteraction::Number(edit)) => Some(edit),
            _ => None,
        }
    }

    pub(super) fn take_number_edit(&mut self) -> Option<values::NumberEdit> {
        match self
            .interaction
            .take_if(|state| matches!(state, TimelineInteraction::Number(_)))
        {
            Some(TimelineInteraction::Number(edit)) => Some(edit),
            _ => None,
        }
    }

    pub(super) fn expression_edit(&self) -> Option<&expressions::ValueEdit> {
        match &self.interaction {
            Some(TimelineInteraction::Expression(edit)) => Some(edit),
            _ => None,
        }
    }

    pub(super) fn take_expression_edit(&mut self) -> Option<expressions::ValueEdit> {
        match self
            .interaction
            .take_if(|state| matches!(state, TimelineInteraction::Expression(_)))
        {
            Some(TimelineInteraction::Expression(edit)) => Some(edit),
            _ => None,
        }
    }
}

impl FunctionEditor {
    pub(super) fn target(&self, cx: &App) -> Option<Target> {
        let owner = self.owner.upgrade()?;
        let view = owner.read(cx);
        let animation = view.editor.animation()?;
        let binding = view.editor.timeline_binding(self.id)?;
        ((view.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Animation)
            || matches!(
                view.editor.edit_target(),
                zipzi_editor_core::EditTarget::Character
                    | zipzi_editor_core::EditTarget::Definition
            ))
            && !view.modal
            && !view.editor.is_busy()
            && !view.editor.exiting())
        .then(|| Target {
            binding,
            document: view.editor.active_id().unwrap(),
            workspace: view.editor.workspace_revision(),
            model: animation.model_generation,
            function: view.editor.editing_context_token(),
            clip: animation
                .motion
                .as_ref()
                .map(|motion| motion.clip_id.clone())
                .unwrap_or_default(),
            mode: animation.preview_mode,
        })
    }
    pub(super) fn allowed(&self, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx) && self.target(cx).is_some()
    }
    pub(super) fn editable(&self, window: &mut Window, cx: &mut App) -> bool {
        !window.has_active_dialog(cx) && self.can_edit(cx)
    }
    pub(super) fn can_edit(&self, cx: &App) -> bool {
        self.target(cx).is_some()
            && self.owner.upgrade().is_some_and(|owner| {
                let view = owner.read(cx);
                view.editor.motion_head_editable()
                    && view
                        .editor
                        .timeline_projection()
                        .is_some_and(|p| p.editable)
            })
    }
    pub(crate) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = compact::scale(cx);
        if self.ui_scale != scale {
            self.cancel(window, cx);
            self.ui_scale = scale;
        }
        let placeholder = t!("timeline.search");
        if self.search_placeholder != placeholder.as_ref() {
            self.search_placeholder = placeholder.into_owned();
            self.search.update(cx, |input, cx| {
                input.set_placeholder(self.search_placeholder.clone(), window, cx)
            });
        }

        self.reconcile_target(window, cx);
        self.discard_stale_interactions(window, cx);
        if window.has_active_dialog(cx) {
            self.cancel_item_divider(cx);
        }
        if window.has_active_dialog(cx) && self.interaction.is_some() {
            self.cancel(window, cx);
        }
        self.sync_search(window, cx);
        self.sync_playback_speed(window, cx);
    }

    fn reconcile_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.target(cx);
        if target != self.context {
            if self.seek_token().is_some() {
                self.deactivate(window, cx);
            } else {
                let cancellation = self.cancel_local(window, cx);
                if matches!(
                    cancellation.0,
                    Some(
                        TimelineOperation::Duration(..)
                            | TimelineOperation::Expression(..)
                            | TimelineOperation::Curve(..)
                            | TimelineOperation::Onion(_)
                    )
                ) {
                    cancellation.defer(self.owner.clone(), cx);
                }
            }
            // A commit changes the model revision, but surviving field entities
            // must retain focus (including a field just focused by a blur).
            // The full target comparison above still invalidates scene geometry.
            let same_clip = self
                .context
                .as_ref()
                .zip(target.as_ref())
                .is_some_and(|(old, new)| {
                    old.document == new.document
                        && old.binding == new.binding
                        && old.workspace == new.workspace
                        && old.clip == new.clip
                        && old.mode == new.mode
                });
            if same_clip {
                let projection = self
                    .owner
                    .upgrade()
                    .and_then(|owner| owner.read(cx).editor.timeline_projection());
                self.fields.retain(|field, _| {
                    projection
                        .as_ref()
                        .is_some_and(|projection| field.exists(projection))
                });
            } else {
                self.curve_popover = None;
                self.loop_range.reset();
                self.fields.clear();
                self.samples.clear();
                self.range_key = None;
                self.error = None;
            }
            self.scene.borrow_mut().scene = None;
            if target.as_ref().is_none_or(|target| target.clip.is_empty()) {
                self.tracks.update(cx, |tracks, cx| tracks.clear(cx));
            }
            self.context = target;
        }
    }

    pub(super) fn discard_stale_interactions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let valid = self.operation().is_none_or(|operation| {
            self.owner
                .upgrade()
                .is_some_and(|owner| operation.valid(&owner.read(cx).editor))
        });
        if !valid {
            let editing_number = self.number_edit().is_some() || self.expression_edit().is_some();
            let cancellation = self.cancel_local(window, cx);
            if matches!(
                cancellation.0,
                Some(
                    TimelineOperation::Duration(..)
                        | TimelineOperation::Expression(..)
                        | TimelineOperation::Curve(..)
                        | TimelineOperation::Onion(_)
                )
            ) {
                cancellation.defer(self.owner.clone(), cx);
            }
            if editing_number {
                window.focus(&self.focus, cx);
            }
        }
    }
    pub(super) fn operation(&self) -> Option<TimelineOperation> {
        if let Some(TimelineInteraction::Onion(drag)) = &self.interaction {
            return Some(TimelineOperation::Onion(drag.token));
        }
        if let Some(token) = self.seek_token() {
            return Some(TimelineOperation::Scrub(token));
        }
        let binding = self.context.as_ref()?.binding;
        if let Some(TimelineInteraction::Sample(drag)) = &self.interaction {
            return Some(TimelineOperation::Curve(
                drag.binding,
                zipzi_editor_core::CurveCandidate::Playback(drag.token),
            ));
        }
        if let Some(input::Gesture::Curve(drag)) = self.gesture()
            && let Some(token) = drag.token
        {
            return Some(TimelineOperation::Curve(drag.binding, token));
        }
        if let Some(input::Gesture::Duration(drag)) = self.gesture() {
            return Some(TimelineOperation::Duration(binding, drag.token.clone()));
        }
        if let Some(edit) = self.expression_edit() {
            return Some(TimelineOperation::Expression(
                binding,
                edit.token.clone(),
                edit.expression.clone(),
            ));
        }
        if let Some(token) = self
            .gesture()
            .and_then(input::Gesture::token)
            .or_else(|| self.number_edit().map(|edit| edit.token))
        {
            return Some(TimelineOperation::Edit(binding, token));
        }
        self.gesture()
            .map(|_| TimelineOperation::Navigation(binding))
    }

    fn sync_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(owner) = self.owner.upgrade() {
            let search = owner
                .read(cx)
                .editor
                .function_view_state()
                .map(|view| view.search.clone())
                .unwrap_or_default();
            if !self.search.read(cx).focus_handle(cx).is_focused(window)
                && self.search.read(cx).value().as_ref() != search
            {
                self.search
                    .update(cx, |input, cx| input.set_value(search, window, cx));
            }
        }
    }

    pub(crate) fn cancel_local(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> InteractionCancellation {
        let cancellation = InteractionCancellation(self.operation());
        match self.interaction.take() {
            Some(TimelineInteraction::Sample(drag)) => {
                if let Some(control) = self.samples.get(&drag.call) {
                    control
                        .number
                        .update(cx, |number, cx| number.reset_drag(cx));
                }
            }
            Some(TimelineInteraction::Expression(edit)) => {
                if let Some(control) = self
                    .expression_table_state
                    .inputs
                    .get(&edit.token.object.id)
                {
                    control
                        .number
                        .update(cx, |number, cx| number.reset_drag(cx));
                }
            }
            Some(TimelineInteraction::Number(edit)) => {
                if let Some(drag) = edit.drag {
                    cx.stop_drag(&drag, window);
                }
                if let Some(control) = self.fields.get(&edit.field) {
                    control
                        .number
                        .update(cx, |number, cx| number.reset_drag(cx));
                }
            }
            _ => {}
        }
        self.loop_range.reset();
        self.edge_scroll = None;
        self.error = None;
        cx.notify();
        cancellation
    }

    pub(crate) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cancellation = self.cancel_local(window, cx);
        let _ = self.owner.update(cx, |owner, cx| {
            cancellation.apply(owner);
            owner.redraw(cx);
        });
        cx.notify();
    }

    pub(crate) fn deactivate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.axis_drag = None;
        self.curve_popover = None;
        self.loop_range.reset();
        let cancellation = self.cancel_local(window, cx);
        if !matches!(
            cancellation.0,
            Some(
                TimelineOperation::Scrub(_)
                    | TimelineOperation::Edit(..)
                    | TimelineOperation::Curve(..)
                    | TimelineOperation::Onion(_)
                    | TimelineOperation::Duration(..)
                    | TimelineOperation::Expression(..)
            )
        ) {
            return;
        }
        // Dock callbacks may run inside an EditorView update. Resolve the owner
        // after it is released, and never cancel a newer gesture or another tab.
        cancellation.defer(self.owner.clone(), cx);
    }
}
