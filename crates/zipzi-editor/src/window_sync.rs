//! Reconcile window-owned state after editor and native window changes.

use crate::*;
use gpui_kit::component::WindowExt;

#[derive(Default)]
pub(super) struct WindowSync {
    pending: bool,
    environment: Option<WindowEnvironment>,
    runtime_changes: Option<async_channel::Receiver<()>>,
}

impl WindowSync {
    pub(super) fn subscribe_runtime(&mut self, runtime: &zipzi_editor_core::RuntimeHost) {
        self.runtime_changes = Some(runtime.subscribe_changes());
    }
}

#[derive(PartialEq, Eq)]
struct WindowEnvironment {
    modal: bool,
    visible: bool,
    focused: Option<FocusHandle>,
}

impl WindowEnvironment {
    fn read(modal: bool, window: &Window, cx: &App) -> Self {
        Self {
            modal,
            visible: window.is_visible(),
            focused: window.focused(cx),
        }
    }
}

impl EditorView {
    pub(super) fn connect_window_sync(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.ui_subscriptions.push(cx.observe_self(|this, cx| {
            this.menus.invalidate();
            this.sync_development_session(cx);
            this.queue_window_sync(cx);
        }));
        let owner = cx.weak_entity();
        self.ui_subscriptions
            .push(window.observe_before_draw(move |window, cx| {
                let Some(owner) = owner.upgrade() else { return };
                let view = owner.read(cx);
                let modal = view.modal || window.has_active_dialog(cx);
                let current = WindowEnvironment::read(modal, window, cx);
                let view = owner.read(cx);
                let changed = view.window_sync.environment.as_ref() != Some(&current)
                    || preview::device_changed(window, view.presentation.gpu_device.as_ref());
                let runtime = view
                    .window_sync
                    .runtime_changes
                    .as_ref()
                    .is_some_and(|changes| changes.try_recv().is_ok());
                let invalidated = window.is_view_invalidated(owner.entity_id());
                let reconcile = changed || runtime || invalidated || view.window_sync.pending;
                if reconcile {
                    owner.update(cx, |view, cx| {
                        // Runtime can lend a session to a worker before its UI task
                        // wakes. Synchronize only after a published change signal.
                        let changed = if runtime {
                            match view.sync_runtime_documents(window, cx) {
                                Ok(true) => {
                                    view.redraw(cx);
                                    true
                                }
                                Ok(false) => false,
                                Err(error) => {
                                    view.set_edit_error(error.to_string(), cx);
                                    false
                                }
                            }
                        } else {
                            false
                        };
                        if invalidated || changed {
                            view.menus.invalidate();
                        }
                        view.sync_window(window, cx);
                    });
                }
                let Some(dock) = owner.read(cx).dock.as_ref().filter(|_| window.is_visible())
                else {
                    return;
                };
                use zipzi_editor_core::PanelKind;
                let properties = ((reconcile
                    || window.is_view_invalidated(dock.properties.entity_id()))
                    && dock.displayed(PanelKind::Properties, cx))
                .then(|| dock.properties.clone());
                let timeline = ((reconcile
                    || window.is_view_invalidated(dock.timeline.entity_id()))
                    && dock.displayed(PanelKind::FunctionEditor, cx))
                .then(|| dock.timeline.clone());
                let parameters = ((reconcile
                    || window.is_view_invalidated(dock.parameters.entity_id())
                    || dock
                        .parameters
                        .read(cx)
                        .visible_controls_changed(window, cx))
                    && dock.displayed(PanelKind::Parameters, cx))
                .then(|| dock.parameters.clone());
                let trees = [
                    (PanelKind::PartsTree, &dock.part_tree),
                    (PanelKind::BoneTree, &dock.bone_tree),
                    (PanelKind::Deformers, &dock.deformer_tree),
                ]
                .map(|(kind, tree)| {
                    ((reconcile || window.is_view_invalidated(tree.entity_id()))
                        && dock.displayed(kind, cx))
                    .then(|| tree.clone())
                });
                for tree in trees.into_iter().flatten() {
                    tree.update(cx, |panel, cx| panel.sync_header(window, cx));
                }
                if let Some(properties) = properties {
                    properties.update(cx, |panel, cx| panel.prepare_draw(window, cx));
                }
                if let Some(timeline) = timeline {
                    timeline.update(cx, |panel, cx| panel.sync(window, cx));
                }
                if let Some(parameters) = parameters {
                    parameters.update(cx, |panel, cx| panel.prepare_draw(window, cx));
                }
            }));
    }

    pub(super) fn queue_window_sync(&mut self, cx: &mut Context<Self>) {
        if self.window_sync.pending {
            return;
        }
        self.window_sync.pending = true;
        let owner = cx.weak_entity();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    view.window_sync.pending = false;
                    view.sync_window(window, cx);
                });
            });
        });
    }

    fn sync_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_welcome(window, cx);
        self.sync_viewports();
        if !self.authoring.property_forms.entries.is_empty() {
            let open: std::collections::HashSet<_> = self
                .editor
                .documents()
                .into_iter()
                .map(|doc| doc.id)
                .collect();
            self.authoring
                .property_forms
                .entries
                .retain(|target, _| open.contains(&target.document));
        }
        self.sync_workspace_layout(window, cx);
        crate::mesh_thumbnails::MeshThumbnails::activate_document(
            &self.mesh_thumbnails,
            self.editor.active_id(),
            window,
            cx,
        );
        self.sync_property_visibility(window, cx);
        self.sync_timeline_visibility(window, cx);
        if self.sync_viewport_visibility(window, cx) {
            self.redraw(cx);
        }
        if let Some(viewport) = self.focused_viewport_id(window, cx) {
            self.presentation.focused_viewport = Some(viewport);
        }
        if preview::device_changed(window, self.presentation.gpu_device.as_ref()) {
            self.connect_preview(window, cx);
        }
        let modal = self.modal || window.has_active_dialog(cx);
        if modal && self.suspend_input(zipzi_editor_core::EditingLifecycle::BlockingUi, window, cx)
        {
            self.redraw(cx);
        }
        self.schedule_animation_frame(window, cx);
        let environment = WindowEnvironment::read(modal, window, cx);
        if self.window_sync.environment.as_ref() != Some(&environment) {
            self.menus.after_commit = None;
            self.menus.invalidate();
            self.application_menu
                .update(cx, |menu, cx| menu.set_modal(modal, cx));
            self.window_sync.environment = Some(environment);
        }
        if self.menus.needs_refresh() {
            // Native menu installation is synchronous on macOS. Only the
            // same foreground edit may defer it through the first draw.
            if self.menus.after_commit.is_some_and(|commit| {
                window.is_visible()
                    && !modal
                    && self.editor.viewport_binding_valid(commit.binding)
                    && self.editor.accepts_animation(commit.content)
            }) {
                self.refresh_native_menus_after_draw(window, cx);
            } else {
                self.menus.after_commit = None;
                self.refresh_menus(modal, window, cx);
            }
        }
        self.publish_invalidation(window.is_visible(), modal, cx);
    }

    pub(super) fn sync_development_session(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.dev_session
            && let Err(error) = session.sync(&self.editor)
        {
            let message = error.to_string();
            if self.feedback.error.as_deref() != Some(message.as_str()) {
                self.set_edit_error(message, cx);
            }
        }
    }

    fn sync_property_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dock) = &self.dock {
            let visible =
                window.is_visible() && dock.displayed(zipzi_editor_core::PanelKind::Properties, cx);
            let pending = if !visible && dock.properties.read(cx).is_visible() {
                let composing = dock
                    .properties
                    .update(cx, |panel, cx| panel.composing_input(window, cx));
                dock.properties
                    .read(cx)
                    .focused_input_snapshot(window, cx)
                    .map(|snapshot| (snapshot, composing))
            } else {
                None
            };
            let cleanup = if dock.properties.read(cx).is_visible() != visible {
                dock.properties
                    .update(cx, |panel, cx| panel.set_visible(visible, cx))
            } else {
                None
            };
            if let Some((target, id, token)) = cleanup {
                token.cancel(&mut self.editor);
                if let Some(form) = self.authoring.property_forms.entries.get_mut(&target) {
                    form.reload_field(id);
                }
            } else if let Some(((target, id, raw), composing)) = pending {
                if let Some(form) = self.authoring.property_forms.entries.get_mut(&target) {
                    if composing {
                        form.reload_field(id);
                    } else if let Some(spec) = target
                        .definition(&self.editor)
                        .fields
                        .iter()
                        .map(|field| &field.binding)
                        .find(|s| s.key == id)
                    {
                        if form.fields[&id].raw != raw {
                            form.edit(spec, raw);
                        }
                    }
                }
                if !composing {
                    let _ = self
                        .authoring
                        .property_forms
                        .commit(&mut self.editor, &target, id);
                }
            }
        }
    }
}
