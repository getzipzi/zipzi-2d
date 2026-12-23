//! Owner notifications are broad; only inspector dependencies invalidate this view.
use super::*;

#[derive(PartialEq, Eq)]
pub(super) struct ObservedState {
    target: Option<InspectorTarget>,
    motion_call: Option<String>,
    context: Option<zipzi_editor_core::EditingContextToken>,
    revision: Option<u64>,
    details: Option<properties::DetailKey>,
    locale: String,
    blocked: bool,
    preview_owned: bool,
    playing: bool,
    key_head: Option<(u32, bool, bool)>,
    sample_time: Option<(u32, u64)>,
    canvas_candidate: Option<zipzi_editor_core::TimelineCandidateIdentity>,
}

impl PropertiesPanel {
    fn observed_state(&self, state: &EditorView) -> ObservedState {
        let target = self.resolved_target(&state.editor);
        ObservedState {
            motion_call: state.editor.inspected_motion_call().map(str::to_owned),
            context: state.editor.editing_context_token(),
            revision: state.editor.document().map(|doc| doc.properties_revision()),
            details: properties::Details::key(&state.editor, target.as_ref()),
            locale: rust_i18n::locale().to_string(),
            blocked: state.modal || state.editor.is_busy() || state.editor.exiting(),
            playing: state.editor.animation().is_some_and(|a| a.playing),
            key_head: state
                .editor
                .animation()
                .zip(state.editor.timeline_view())
                .filter(|_| {
                    target.as_ref().is_some_and(|target| {
                        target.motion_object()
                            || matches!(
                                target.timeline(),
                                Some(properties::timeline::TimelineTarget::MeshDeform {
                                    key: None,
                                    ..
                                })
                            )
                    })
                })
                .map(|(animation, view)| {
                    (
                        animation.edit_time.to_bits(),
                        view.snap,
                        state.editor.motion_head_editable(),
                    )
                }),
            sample_time: target
                .as_ref()
                .and_then(|target| target.sample_time(&state.editor)),
            canvas_candidate: state.editor.timeline_edit().map(|edit| edit.identity),
            target,
            preview_owned: self
                .preview
                .as_ref()
                .is_none_or(|(_, token)| token.owned(&state.editor)),
        }
    }

    pub(super) fn observe_owner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let state = owner.read(cx);
        let observed = self.observed_state(state);
        let form_changed = self.target.as_ref().is_some_and(|target| {
            state
                .authoring
                .property_forms
                .entries
                .get(target)
                .is_some_and(|form| form != &self.form)
        });
        if self.observed.as_ref() == Some(&observed) && !form_changed {
            return;
        }
        self.sync_form(window, cx);
        self.observed = Some(self.observed_state(owner.read(cx)));
        cx.notify();
    }

    pub(super) fn remember_observed(&mut self, cx: &App) {
        if let Some(owner) = self.owner.upgrade() {
            self.observed = Some(self.observed_state(owner.read(cx)));
        }
    }
}
