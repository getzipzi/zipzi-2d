//! Native dialogs and executor adaptation. Lifecycle decisions stay in zipzi-editor-core.
use super::*;
use crate::status::TaskOutcome;
use gpui_kit::component::WindowExt;
use std::path::{Path, PathBuf};
use zipzi_editor_core::{DocumentId, ProjectIoError, ProjectIoOutcome};

pub(super) struct ModalGuard {
    id: uuid::Uuid,
    // Dropping the last sender releases the modal even when the operation's
    // async task is canceled before it reaches the window callback.
    _open: async_channel::Sender<()>,
}

impl ModalGuard {
    pub(super) fn finish(self, view: &mut EditorView) {
        view.release_native_modal(self.id);
    }
}

/// SDK paths stay explicit; only the Editor normalizes a missing extension.
fn native_save_path(mut path: PathBuf) -> Result<PathBuf, ()> {
    match path.extension() {
        None => {
            path.set_extension("zipzi");
            Ok(path)
        }
        Some(extension) if extension.eq_ignore_ascii_case("zipzi") => Ok(path),
        _ => Err(()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportKind {
    Spine,
    Model3,
    Psd,
    Cubism,
}

impl ImportKind {
    fn request(self, path: PathBuf) -> LoadRequest {
        match self {
            Self::Model3 => LoadRequest::Model3(path),
            Self::Spine => LoadRequest::Spine(path),
            Self::Psd => LoadRequest::Psd(path),
            Self::Cubism => LoadRequest::Cubism(path),
        }
    }
}

pub(super) enum DroppedFile {
    Ready(LoadRequest),
    // The background probe takes the path while this queue position stays reserved.
    Json(Option<PathBuf>),
}

fn dropped_file_request(path: &Path) -> Option<DroppedFile> {
    let extension = path.extension()?;
    let kind = if extension.eq_ignore_ascii_case("zipzi") {
        return Some(DroppedFile::Ready(LoadRequest::Open(path.to_owned())));
    } else if extension.eq_ignore_ascii_case("json") {
        return Some(DroppedFile::Json(Some(path.to_owned())));
    } else if extension.eq_ignore_ascii_case("skel") {
        ImportKind::Spine
    } else if extension.eq_ignore_ascii_case("psd") {
        ImportKind::Psd
    } else if extension.eq_ignore_ascii_case("cmo3") || extension.eq_ignore_ascii_case("can3") {
        ImportKind::Cubism
    } else if extension.eq_ignore_ascii_case("moc3") {
        ImportKind::Model3
    } else {
        return None;
    };
    Some(DroppedFile::Ready(kind.request(path.to_owned())))
}

pub(super) struct ProjectIoController {
    pub(crate) project_queue:
        std::sync::Arc<std::sync::Mutex<zipzi_runtime::protocol::ProjectOpenQueue>>,
    pub(crate) dropped_files: std::collections::VecDeque<project::DroppedFile>,
    pub(crate) project_wake: async_channel::Sender<()>,
    pub(crate) _project_requests: Task<()>,
    pub(crate) project_queue_dialog: Option<Subscription>,
    pub(crate) native_modals: std::collections::HashSet<uuid::Uuid>,
    pub(crate) exit_on_window_close: bool,
    pub(crate) project_io_activity: std::collections::HashMap<zipzi_runtime::JobId, uuid::Uuid>,
}

impl ProjectIoController {
    pub(super) fn new(
        project_queue: std::sync::Arc<std::sync::Mutex<zipzi_runtime::protocol::ProjectOpenQueue>>,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Self {
        let (project_wake, project_requests) = async_channel::bounded(1);
        project_queue
            .lock()
            .unwrap()
            .notify_on_enqueue(project_wake.clone());
        Self {
            project_queue,
            project_wake,
            _project_requests: cx.spawn_in(window, async move |this, cx| {
                while project_requests.recv().await.is_ok() {
                    if this
                        .update_in(cx, |this, window, cx| this.drain_project_queue(window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            }),
            project_queue_dialog: None,
            dropped_files: Default::default(),
            native_modals: Default::default(),
            exit_on_window_close: false,
            project_io_activity: Default::default(),
        }
    }
}

impl EditorView {
    pub(super) fn begin_native_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ModalGuard {
        let id = uuid::Uuid::new_v4();
        let (open, closed) = async_channel::bounded(1);
        self.project_io.native_modals.insert(id);
        self.modal = true;
        cx.spawn_in(window, async move |this, cx| {
            let _ = closed.recv().await;
            let _ = this.update_in(cx, |view, _, cx| {
                if view.release_native_modal(id) {
                    view.redraw(cx);
                }
            });
        })
        .detach();
        ModalGuard { id, _open: open }
    }

    fn release_native_modal(&mut self, id: uuid::Uuid) -> bool {
        if !self.project_io.native_modals.remove(&id) || !self.project_io.native_modals.is_empty() {
            return false;
        }
        self.modal = false;
        self.wake_project_queue();
        true
    }

    pub(super) fn wake_project_queue(&self) {
        if self.has_queued_files() {
            let _ = self.project_io.project_wake.try_send(());
        }
    }

    fn release_closed_preview_resources(&self) {
        if let Some(requests) = &self.presentation.requests {
            requests.retain_documents(self.editor.documents().into_iter().map(|d| d.id).collect());
        }
    }

    pub(super) fn sync_runtime_documents(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<bool> {
        let count = self.editor.document_count();
        let active = self.editor.active_id();
        let changed = self.editor.sync_runtime();
        if self.editor.document_count() < count {
            self.release_closed_preview_resources();
            if self.editor.active_id() != active {
                self.refresh_document(window, cx);
            }
        }
        changed
    }
    pub(super) fn activate_document(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal {
            return;
        }
        if let Some(previous) = self.editor.active_id() {
            if !self.prepare_property_inputs(previous, window, cx) {
                return;
            }
        }
        window.focus(&self.focus, cx);
        match self.editor.activate(id) {
            Ok(()) => self.refresh_document(window, cx),
            Err(error) => {
                self.set_edit_error(error.to_string(), cx);
            }
        }
    }
    pub(super) fn refresh_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.presentation.focused_viewport = None;
        self.input_router.menu_target.set(None);
        self.sync_workspace_layout(window, cx);
        if let Some(dock) = &self.dock {
            for canvas in dock.viewport_surfaces() {
                let token = canvas.update(cx, |canvas, _| canvas.cancel_pointer());
                if let Some(token) = token {
                    self.editor.cancel_viewport_interaction(token);
                }
            }
        }
        self.presentation.animation_anchor = None;
        let active = self.editor.active_id();
        self.presentation.animation_content = None;
        crate::mesh_thumbnails::MeshThumbnails::activate_document(
            &self.mesh_thumbnails,
            active,
            window,
            cx,
        );
        self.presentation.viewport_frames.retain(|_, state| {
            state
                .modeling
                .as_ref()
                .is_some_and(|frame| Some(frame.canvas.version.binding.document) == active)
                || state
                    .animation
                    .as_ref()
                    .is_some_and(|frame| Some(frame.state.identity.document) == active)
        });
        if let Some(frozen) = active.and_then(|id| self.presentation.frozen_frames.get(&id)) {
            for (&id, state) in frozen {
                self.presentation
                    .viewport_frames
                    .entry(id)
                    .or_insert_with(|| state.clone());
            }
        }
        for state in self.presentation.viewport_frames.values_mut() {
            state.error = None;
        }
        self.redraw(cx);
    }
    pub(super) fn save(&mut self, save_as: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal || self.editor.is_busy() {
            return;
        }
        if let Some(id) = self.editor.active_id() {
            self.save_document(id, save_as, false, window, cx);
        }
    }

    pub(super) fn save_upgrade_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal || self.editor.is_busy() {
            return;
        }
        if let Some(id) = self.editor.active_id() {
            self.choose_save_path(id, true, false, true, window, cx);
        }
    }
    fn save_document(
        &mut self,
        id: DocumentId,
        save_as: bool,
        close_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_save_path(id, save_as, close_after, false, window, cx);
    }
    fn choose_save_path(
        &mut self,
        id: DocumentId,
        save_as: bool,
        close_after: bool,
        upgrade_copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.prepare_property_inputs(id, window, cx) {
            return;
        }
        let Some(summary) = self.editor.documents().into_iter().find(|d| d.id == id) else {
            return;
        };
        if !save_as {
            if let Some(path) = summary.path {
                self.save_to(id, path, close_after, window, cx);
                return;
            }
        }
        window.focus(&self.focus, cx);
        let directory = summary
            .path
            .as_deref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| zipzi_editor_core::platform_paths::user_home().ok())
            .unwrap_or_else(|| std::env::current_dir().expect("file dialog initial directory"));
        let suffix = if upgrade_copy {
            format!("-v{}", zipzi_project::codec::CURRENT_DOCUMENT_VERSION)
        } else {
            self.editor
                .pending_project_upgrade(id)
                .map(|(_, v)| format!("-v{v}"))
                .unwrap_or_default()
        };
        let suggested = format!(
            "{}{}.zipzi",
            summary
                .title
                .unwrap_or_else(|| t!("project.untitled").into_owned()),
            suffix
        );
        let picker = cx.prompt_for_new_path_with_extension(&directory, Some(&suggested), "zipzi");
        self.editor.pause_animation();
        self.presentation.animation_anchor = None;
        let modal = self.begin_native_modal(window, cx);
        self.redraw(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            // The native save panel has already confirmed Replace.
                            // Capture its target baseline without blocking the UI;
                            // the worker checks it again before publishing.
                            let normalized = native_save_path(path.clone())
                                .map_err(|_| anyhow::anyhow!(t!("project.extension_error")))?;
                            let changed = normalized != path;
                            let hash = Editor::save_replacement_baseline(&normalized)?;
                            Ok::<_, anyhow::Error>(Some((normalized, hash, changed)))
                        })
                        .await
                }
                Ok(Ok(None)) => Ok(None),
                other => Err(anyhow::anyhow!("{other:?}")),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                modal.finish(this);
                if this.window_exit_interrupted() {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Some((path, hash, changed))) => {
                        let same_project = this
                            .editor
                            .documents()
                            .iter()
                            .find(|d| d.id == id)
                            .and_then(|d| d.path.as_ref())
                            .is_some_and(|current| {
                                std::fs::canonicalize(&path).as_ref().ok() == Some(current)
                            });
                        if upgrade_copy {
                            if same_project || hash.is_some() {
                                this.set_edit_error(t!("project.new_copy_path").into_owned(), cx);
                            } else {
                                this.save_to_with_baseline(id, path, false, None, true, window, cx);
                            }
                        } else if same_project {
                            this.save_to(id, path, close_after, window, cx);
                        } else if changed && hash.is_some() {
                            this.confirm_normalized_save(
                                id,
                                path,
                                close_after,
                                hash.unwrap(),
                                window,
                                cx,
                            );
                        } else {
                            this.save_to_with_baseline(
                                id,
                                path,
                                close_after,
                                hash.as_ref(),
                                false,
                                window,
                                cx,
                            );
                        }
                    }
                    Ok(None) => {
                        this.editor.cancel_exit();
                        cx.notify();
                    }
                    Err(error) => {
                        this.editor.cancel_exit();
                        this.set_edit_error(error.to_string(), cx);
                    }
                }
            });
        })
        .detach();
    }
    fn confirm_normalized_save(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        close_after: bool,
        baseline: zipzi_contract::authoring::ProjectFingerprint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let confirmation = window.prompt(
            PromptLevel::Warning,
            &t!("project.replace", path = path.display()),
            None,
            &[
                PromptButton::Cancel(t!("project.cancel").into()),
                PromptButton::Ok(t!("project.replace_action").into()),
            ],
            cx,
        );
        let modal = self.begin_native_modal(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let choice = confirmation.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                modal.finish(this);
                if choice == Some(1) {
                    this.save_to_with_baseline(
                        id,
                        path,
                        close_after,
                        Some(&baseline),
                        false,
                        window,
                        cx,
                    );
                } else {
                    this.editor.cancel_exit();
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn save_to(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        close_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((from, to)) = self.editor.pending_project_upgrade(id) else {
            self.save_to_with_baseline(id, path, close_after, None, false, window, cx);
            return;
        };
        let confirmation = window.prompt(
            PromptLevel::Warning,
            &t!("project.upgrade", from = from, to = to),
            Some(&t!("project.upgrade_help")),
            &[
                PromptButton::Cancel(t!("project.cancel").into()),
                PromptButton::Ok(t!("project.save_copy").into()),
                PromptButton::Other(t!("project.upgrade_replace").into()),
            ],
            cx,
        );
        let modal = self.begin_native_modal(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let choice = confirmation.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                modal.finish(this);
                match choice {
                    Some(1) => this.save_document(id, true, close_after, window, cx),
                    Some(2) => {
                        this.save_to_with_baseline(id, path, close_after, None, false, window, cx)
                    }
                    _ => {
                        this.editor.cancel_exit();
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn save_to_with_baseline(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        close_after: bool,
        target_fingerprint: Option<&zipzi_contract::authoring::ProjectFingerprint>,
        upgrade_copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prepared = if upgrade_copy {
            self.editor.prepare_upgrade_copy(id, &path)
        } else {
            match target_fingerprint {
                Some(hash) => self
                    .editor
                    .prepare_save_replacing(id, &path, close_after, hash),
                None => self.editor.prepare_save(id, &path, close_after),
            }
        };
        let task = match prepared {
            Ok(task) => task,
            Err(error) => {
                self.editor.cancel_exit();
                self.set_operation_error(Some(id), error.to_string(), cx);
                return;
            }
        };
        if self.editor.active_id() == Some(id) {
            self.presentation
                .frozen_frames
                .insert(id, self.presentation.viewport_frames.clone());
        }
        cx.notify();
        let job = task.job_id();
        let activity = self.begin_save_status(path, task.progress(), cx);
        self.project_io.project_io_activity.insert(job, activity);
        let runtime = self.editor.runtime_host();
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut completion = cx
                .background_executor()
                .spawn(async move { task.run() })
                .await;
            completion.publish(&runtime);
            if let Some(host) = &host {
                host.completed();
            }
            let _ = this.update_in(cx, |this, window, cx| this.reconcile_project_io(window, cx));
        })
        .detach();
    }

    pub(super) fn reconcile_project_io(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pending_before = self.editor.pending_io_count();
        let notices = self.editor.sync_runtime_jobs();
        if !notices.is_empty() {
            self.set_edit_error(notices.join("; "), cx);
        }
        let outcomes = self.editor.take_project_io_outcomes();
        let changed = !outcomes.is_empty() || self.editor.pending_io_count() != pending_before;
        for outcome in outcomes {
            let job = match outcome.as_ref() {
                ProjectIoOutcome::Save { job, .. } | ProjectIoOutcome::Load { job, .. } => *job,
            };
            if let Some(activity) = self.project_io.project_io_activity.remove(&job) {
                let error = match outcome.as_ref() {
                    ProjectIoOutcome::Save { result, .. } => result.as_ref().err(),
                    ProjectIoOutcome::Load { result, .. } => result.as_ref().err(),
                };
                let status = match error {
                    None => TaskOutcome::Completed,
                    Some(ProjectIoError::Runtime(error)) if error.code == "CANCELLED" => {
                        TaskOutcome::Cancelled
                    }
                    Some(_) => TaskOutcome::Failed,
                };
                self.finish_task_status(activity, status, cx);
            }
            match outcome.as_ref() {
                ProjectIoOutcome::Save {
                    document,
                    path,
                    active_before,
                    result,
                    ..
                } => {
                    self.presentation.frozen_frames.remove(document);
                    let open = self.editor.documents().iter().any(|d| d.id == *document);
                    match result {
                        Ok(receipt) => {
                            let mut warnings = receipt.warnings.clone();
                            if !receipt.durable {
                                warnings.push(t!("project.durability_warning").into_owned());
                            }
                            let saved = t!("project.saved", path = receipt.path.display());
                            let message = if warnings.is_empty() {
                                saved.into_owned()
                            } else {
                                let summary = t!("status.warning_summary", count = warnings.len());
                                self.record_operation_warnings(
                                    Some(*document),
                                    &t!("status.save_warnings"),
                                    Some(path.clone()),
                                    warnings,
                                    cx,
                                );
                                format!("{saved} · {summary}")
                            };
                            self.set_status_message(message, cx);
                            self.record_recent_file(path.clone(), cx);
                        }
                        Err(error) => {
                            self.set_operation_error(Some(*document), error.to_string(), cx);
                            if open
                                && matches!(error, ProjectIoError::Runtime(status) if status.code == "PROJECT_CONFLICT")
                            {
                                self.resolve_save_conflict(*document, path.clone(), window, cx);
                            }
                        }
                    }
                    if !open {
                        self.release_closed_preview_resources();
                    }
                    // A background save must not blur another document's input.
                    if *active_before == Some(*document)
                        || *active_before != self.editor.active_id()
                    {
                        self.refresh_document(window, cx);
                    }
                    self.continue_exit(window, cx);
                }
                ProjectIoOutcome::Load {
                    document,
                    path,
                    importing,
                    active_before,
                    result,
                    ..
                } => match result {
                    Ok(warnings) => {
                        let count =
                            self.record_load_warnings(path, *importing, warnings.clone(), cx);
                        let message = if count > 0 {
                            t!("project.load_warning_count", count = count)
                        } else if *importing {
                            t!("project.import_complete")
                        } else {
                            t!("project.opened")
                        };
                        self.set_status_message(message.into_owned(), cx);
                        if let Some(loaded) = self
                            .editor
                            .documents()
                            .into_iter()
                            .find(|loaded| loaded.id == *document)
                        {
                            if let Some(path) = loaded.path {
                                self.record_recent_file(path, cx);
                            }
                        } else {
                            self.release_closed_preview_resources();
                        }
                        if self.editor.active_id() == Some(*document) {
                            window.focus(&self.focus, cx);
                            self.refresh_document(window, cx);
                        } else if *active_before == Some(*document) {
                            self.refresh_document(window, cx);
                        }
                    }
                    Err(error) => self.set_load_error(path, error.to_string(), cx),
                },
            }
        }
        if changed {
            cx.notify();
            self.drain_project_queue(window, cx);
        }
        changed
    }

    fn resolve_save_conflict(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let confirmation = window.prompt(
            PromptLevel::Warning,
            &t!("project.conflict"),
            Some(&t!("project.conflict_help")),
            &[
                PromptButton::Cancel(t!("project.cancel").into()),
                PromptButton::Ok(t!("editor.save_as").into()),
                PromptButton::Ok(t!("project.reopen").into()),
            ],
            cx,
        );
        let modal = self.begin_native_modal(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let choice = confirmation.await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                modal.finish(this);
                match choice {
                    Some(1) => this.save_document(id, true, false, window, cx),
                    Some(2) => this.confirm_reopen(id, path, window, cx),
                    _ => cx.notify(),
                }
            });
        })
        .detach();
    }
    fn confirm_reopen(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.close_disposition(id).ok() == Some(CloseDisposition::NeedsConfirmation) {
            let confirmation = window.prompt(
                PromptLevel::Warning,
                &t!("project.discard_open"),
                Some(&t!("project.discard_help")),
                &[
                    PromptButton::Cancel(t!("project.cancel").into()),
                    PromptButton::Ok(t!("project.discard_and_open").into()),
                ],
                cx,
            );
            let modal = self.begin_native_modal(window, cx);
            cx.spawn_in(window, async move |this, cx| {
                let choice = confirmation.await.ok();
                let _ = this.update_in(cx, |this, window, cx| {
                    modal.finish(this);
                    if choice == Some(1) {
                        this.reopen_project(id, path, window, cx);
                    } else {
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.reopen_project(id, path, window, cx);
        }
    }
    fn reopen_project(
        &mut self,
        id: DocumentId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.editor.prepare_reopen(id, &path) {
            Ok(task) => {
                self.authoring
                    .property_forms
                    .entries
                    .retain(|target, _| target.document != id);
                self.run_load(task, path, false, window, cx);
            }
            Err(error) => self.set_operation_error(Some(id), error.to_string(), cx),
        }
    }
    pub(super) fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_load(None, window, cx);
    }
    pub(super) fn import(&mut self, kind: ImportKind, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_load(Some(kind), window, cx);
    }
    pub(super) fn open_recent(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.enqueue_projects(vec![path.to_path_buf()], window, cx);
    }

    pub(super) fn drop_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_queue_blocked(window, cx) {
            return;
        }
        const MAX_PENDING_DROPPED_FILES: usize = 128;
        let remaining = MAX_PENDING_DROPPED_FILES - self.project_io.dropped_files.len();
        let requests = paths
            .paths()
            .iter()
            .filter_map(|path| dropped_file_request(path))
            .take(remaining + 1)
            .collect::<Vec<_>>();
        if requests.len() > remaining {
            self.set_edit_error(
                t!("project.drop_queue_full", limit = MAX_PENDING_DROPPED_FILES).into_owned(),
                cx,
            );
        } else if !requests.is_empty() {
            self.project_io.dropped_files.extend(requests);
            self.drain_project_queue(window, cx);
        }
    }

    fn project_queue_blocked(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.modal
            || self.editor.exiting()
            || (window.has_active_dialog(cx)
                && !self.welcome.as_ref().is_some_and(|welcome| {
                    welcome
                        .read(cx)
                        .focus_handle(cx)
                        .contains_focused(window, cx)
                }))
    }
    pub(super) fn has_queued_files(&self) -> bool {
        !self.project_io.dropped_files.is_empty()
            || !self.project_io.project_queue.lock().unwrap().is_empty()
    }

    pub(super) fn enqueue_projects(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.project_io.project_queue.lock().unwrap().enqueue(paths);
        if let Err(error) = result {
            self.set_edit_error(error, cx);
        }
        self.drain_project_queue(window, cx);
    }
    pub(super) fn drain_project_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_queued_files() {
            self.project_io.project_queue_dialog.take();
            return;
        }
        if self.project_queue_blocked(window, cx) {
            if self.project_io.project_queue_dialog.is_none()
                && window.has_active_dialog(cx)
                && let Some(root) = window.root::<gpui_kit::component::Root>().flatten()
            {
                self.project_io.project_queue_dialog =
                    Some(cx.observe_in(&root, window, |view, _, window, cx| {
                        if !view.project_queue_blocked(window, cx) {
                            view.wake_project_queue();
                        }
                    }));
            }
            return;
        }
        self.project_io.project_queue_dialog.take();
        // Keep the item at the head while the worker identifies it. Later drops
        // retain their order even when the first skeleton is a large export.
        if self.project_io.project_queue.lock().unwrap().is_empty()
            && let Some(DroppedFile::Json(path)) = self.project_io.dropped_files.front_mut()
        {
            if let Some(path) = path.take() {
                let probe = cx
                    .background_executor()
                    .spawn(async move { LoadRequest::identify_json_import(path) });
                cx.spawn_in(window, async move |this, cx| {
                    let request = probe.await;
                    let _ = this.update_in(cx, |view, window, cx| {
                        view.project_io.dropped_files.pop_front();
                        if let Some(request) = request {
                            view.project_io
                                .dropped_files
                                .push_front(DroppedFile::Ready(request));
                        }
                        view.drain_project_queue(window, cx);
                    });
                })
                .detach();
            }
            return;
        }
        self.dismiss_welcome(window, cx);
        if self.editor.pending_io_count() != 0 {
            return;
        }
        if let Some(id) = self.editor.active_id().filter(|_| !self.editor.is_busy()) {
            if !self.prepare_property_inputs(id, window, cx) {
                return;
            }
        }
        let project = self.project_io.project_queue.lock().unwrap().pop();
        let request = project.map(LoadRequest::Open).or_else(|| {
            match self.project_io.dropped_files.pop_front()? {
                DroppedFile::Ready(request) => Some(request),
                _ => unreachable!("front was checked before loading"),
            }
        });
        if let Some(request) = request {
            if let LoadRequest::Open(path) = &request
                && !path.exists()
            {
                self.remove_recent_file(path, cx);
                self.set_load_error(
                    path,
                    t!("project.file_not_found", path = path.display()).into_owned(),
                    cx,
                );
                self.wake_project_queue();
                return;
            }
            self.execute_load(request, window, cx);
            if self.editor.pending_io_count() == 0 {
                self.wake_project_queue();
            }
        }
    }
    pub(super) fn record_recent_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let mut settings = cx.global::<settings::Settings>().clone();
        let error = settings.push_recent_file(path).err().map(|e| e.to_string());
        cx.set_global(settings);
        self.menus.state = Default::default();
        if let Some(e) = error {
            self.set_edit_error(e, cx);
        } else {
            cx.notify();
        }
    }
    pub(super) fn clear_recent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal || window.has_active_dialog(cx) {
            return;
        }
        let mut settings = cx.global::<settings::Settings>().clone();
        let error = settings.clear_recent_files().err().map(|e| e.to_string());
        cx.set_global(settings);
        self.menus.state = Default::default();
        if let Some(e) = error {
            self.set_edit_error(e, cx);
        } else {
            cx.notify();
        }
    }
    pub(super) fn remove_recent_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let mut settings = cx.global::<settings::Settings>().clone();
        let error = settings
            .remove_recent_file(path)
            .err()
            .map(|e| e.to_string());
        cx.set_global(settings);
        self.menus.state = Default::default();
        if let Some(e) = error {
            self.set_edit_error(e, cx);
        } else {
            cx.notify();
        }
    }
    fn pick_load(&mut self, kind: Option<ImportKind>, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal || self.editor.exiting() {
            return;
        }
        if let Some(id) = self.editor.active_id().filter(|_| !self.editor.is_busy()) {
            if !self.prepare_property_inputs(id, window, cx) {
                return;
            }
        }
        window.focus(&self.focus, cx);
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: kind.is_none(),
            prompt: Some(if kind.is_some() {
                t!("project.import").into()
            } else {
                t!("project.open").into()
            }),
        };
        let picker = if kind.is_none() {
            cx.prompt_for_paths_with_extension(options, "zipzi")
        } else {
            cx.prompt_for_paths(options)
        };
        self.editor.pause_animation();
        self.presentation.animation_anchor = None;
        let modal = self.begin_native_modal(window, cx);
        self.redraw(cx);
        cx.spawn_in(window, async move |this, cx| match picker.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update_in(cx, |this, window, cx| {
                    modal.finish(this);
                    if let Some(kind) = kind {
                        if let Some(source) = paths.into_iter().next() {
                            this.execute_load(kind.request(source), window, cx);
                        } else {
                            cx.notify();
                        }
                    } else {
                        this.enqueue_projects(paths, window, cx);
                    }
                });
            }
            other => {
                let _ = this.update(cx, |this, cx| {
                    modal.finish(this);
                    if !matches!(other, Ok(Ok(None))) {
                        this.set_edit_error(format!("{other:?}"), cx);
                    } else {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
    fn execute_load(&mut self, request: LoadRequest, window: &mut Window, cx: &mut Context<Self>) {
        let (source, importing) = match &request {
            LoadRequest::Open(path) => (path.clone(), false),
            LoadRequest::Spine(path)
            | LoadRequest::Model3(path)
            | LoadRequest::Psd(path)
            | LoadRequest::Cubism(path) => (path.clone(), true),
        };
        let task = match self
            .editor
            .prepare_load_with_settings(request, cx.global::<crate::settings::Settings>().import)
        {
            Ok(None) => {
                if let Some(path) = self
                    .editor
                    .document()
                    .and_then(|d| d.path())
                    .map(PathBuf::from)
                {
                    self.record_recent_file(path, cx);
                }
                self.refresh_document(window, cx);
                return;
            }
            Ok(Some(task)) => {
                self.redraw(cx);
                task
            }
            Err(error) => {
                self.set_load_error(&source, error.to_string(), cx);
                return;
            }
        };
        self.run_load(task, source, importing, window, cx);
    }
    fn run_load(
        &mut self,
        task: zipzi_editor_core::LoadTask,
        source: PathBuf,
        importing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let job = task.job_id();
        let activity = self.begin_load_status(source, importing, task.progress(), cx);
        self.project_io.project_io_activity.insert(job, activity);
        let runtime = self.editor.runtime_host();
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut completion = cx
                .background_executor()
                .spawn(async move { task.run() })
                .await;
            completion.publish(&runtime);
            if let Some(host) = &host {
                host.completed();
            }
            let _ = this.update_in(cx, |this, window, cx| this.reconcile_project_io(window, cx));
        })
        .detach();
    }
    pub(super) fn request_window_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dismiss_welcome(window, cx);
        if self.modal || window.has_active_dialog(cx) {
            return false;
        }
        if cx.windows().len() == 1
            && !self
                .host
                .as_ref()
                .is_some_and(host::DesktopHost::keep_running_without_windows)
            && self.editor.pending_io_count() == 0
        {
            // Keep the window alive while the ordinary Quit path resolves all
            // resident documents, including tabs that were detached earlier.
            if let Some(host) = &self.host {
                host.release_disconnected_clients();
            }
            self.begin_exit(true, window, cx);
            return false;
        }
        if let Some(id) = self.editor.active_id() {
            if !self.prepare_property_inputs(id, window, cx) {
                return false;
            }
        }
        if let Err(error) = self.editor.suspend_window() {
            self.set_edit_error(error.to_string(), cx);
            return false;
        }
        true
    }
    pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.request_window_close(window, cx) {
            window.remove_window();
        }
    }
    pub(super) fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal {
            return;
        }
        if let Some(id) = self.editor.active_id() {
            self.close_document(id, window, cx);
        }
    }
    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_exit(false, window, cx);
    }
    fn begin_exit(&mut self, on_window_close: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal {
            return;
        }
        if let Some(id) = self.editor.active_id() {
            if !self.prepare_property_inputs(id, window, cx) {
                return;
            }
        }
        self.project_io.exit_on_window_close = on_window_close;
        match self.editor.request_exit() {
            Ok(()) => self.continue_exit(window, cx),
            Err(error) => {
                self.project_io.exit_on_window_close = false;
                self.set_edit_error(error.to_string(), cx);
            }
        }
    }
    fn window_exit_interrupted(&mut self) -> bool {
        if !self.editor.exiting() {
            self.project_io.exit_on_window_close = false;
        }
        if !self.project_io.exit_on_window_close {
            return false;
        }
        if let Some(host) = &self.host {
            if host.keep_running_without_windows() {
                self.editor.cancel_exit();
                self.project_io.exit_on_window_close = false;
                return true;
            }
            host.release_disconnected_clients();
        }
        false
    }
    fn continue_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.exiting() || self.modal || self.window_exit_interrupted() {
            return;
        }
        if let Some(id) = self.editor.next_close() {
            self.close_document(id, window, cx);
        } else {
            cx.quit();
        }
    }
    pub(super) fn close_document(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.prepare_property_inputs(id, window, cx) {
            return;
        }
        let disposition = self.editor.prepare_close(id);
        match disposition {
            Ok(CloseDisposition::Busy) => {
                if let Err(error) = self.editor.close_document(id, false) {
                    self.set_edit_error(error.to_string(), cx);
                    self.editor.cancel_exit();
                }
            }
            Ok(CloseDisposition::Ready) => {
                let was_active = self.editor.active_id() == Some(id);
                match self.editor.close_document(id, false) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(error) => {
                        self.set_edit_error(error.to_string(), cx);
                        self.editor.cancel_exit();
                        return;
                    }
                }
                self.release_closed_preview_resources();
                if was_active {
                    self.refresh_document(window, cx);
                } else {
                    cx.notify();
                }
                self.continue_exit(window, cx);
            }
            Ok(CloseDisposition::NeedsConfirmation) => {
                let title = self
                    .editor
                    .documents()
                    .into_iter()
                    .find(|d| d.id == id)
                    .and_then(|d| d.title)
                    .unwrap_or_else(|| t!("project.untitled").into_owned());
                window.focus(&self.focus, cx);
                let confirmation = window.prompt(
                    PromptLevel::Warning,
                    &t!("project.save_close", title = title),
                    None,
                    &[
                        PromptButton::Cancel(t!("project.cancel").into()),
                        PromptButton::Other(t!("project.discard_and_close").into()),
                        PromptButton::Other(t!("menu.save").into()),
                    ],
                    cx,
                );
                self.editor.pause_animation();
                self.presentation.animation_anchor = None;
                let modal = self.begin_native_modal(window, cx);
                cx.notify();
                cx.spawn_in(window, async move |this, cx| {
                    let choice = confirmation.await.ok();
                    let _ = this.update_in(cx, |this, window, cx| {
                        modal.finish(this);
                        if this.window_exit_interrupted() {
                            cx.notify();
                            return;
                        }
                        match choice {
                            Some(1) => {
                                this.authoring
                                    .property_forms
                                    .entries
                                    .retain(|target, _| target.document != id);
                                let was_active = this.editor.active_id() == Some(id);
                                match this.editor.close_document(id, true) {
                                    Ok(true) => this.release_closed_preview_resources(),
                                    Ok(false) => return,
                                    Err(error) => {
                                        this.set_edit_error(error.to_string(), cx);
                                        this.editor.cancel_exit();
                                        return;
                                    }
                                }
                                if was_active {
                                    this.refresh_document(window, cx);
                                }
                                this.continue_exit(window, cx);
                            }
                            Some(2) => this.save_document(id, false, true, window, cx),
                            _ => this.editor.cancel_exit(),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(error) => {
                self.set_edit_error(error.to_string(), cx);
                self.editor.cancel_exit();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::native_save_path;
    #[test]
    fn save_names_normalize_once_and_reject_other_extensions() {
        assert_eq!(native_save_path("角色".into()), Ok("角色.zipzi".into()));
        assert_eq!(
            native_save_path("角色.ZIPZI".into()),
            Ok("角色.ZIPZI".into())
        );
        assert_eq!(
            native_save_path("one.zipzi.zipzi".into()),
            Ok("one.zipzi.zipzi".into())
        );
        assert!(native_save_path("one.png".into()).is_err());
    }
}
