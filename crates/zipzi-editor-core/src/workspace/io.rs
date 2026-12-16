//! Runtime-owned IO; the view keeps frozen presentation state only.
use super::*;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU8, Ordering},
};
use zipzi_runtime::{Completion, JobId, JobInfo, JobValue, Work};

#[derive(Debug, Clone, thiserror::Error)]
pub enum ProjectIoError {
    #[error(transparent)]
    Runtime(#[from] zipzi_sdk::Status),
    #[error("{0}")]
    Workspace(String),
}

impl ProjectIoError {
    fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::Runtime(status) => status.into(),
            Self::Workspace(message) => anyhow!(message),
        }
    }
}

impl From<anyhow::Error> for ProjectIoError {
    fn from(error: anyhow::Error) -> Self {
        match error.downcast::<zipzi_sdk::Status>() {
            Ok(status) => Self::Runtime(status),
            Err(error) => Self::Workspace(error.to_string()),
        }
    }
}

#[derive(Debug)]
pub enum ProjectIoOutcome {
    Load {
        job: JobId,
        document: DocumentId,
        path: PathBuf,
        importing: bool,
        active_before: Option<DocumentId>,
        result: std::result::Result<Vec<String>, ProjectIoError>,
    },
    Save {
        job: JobId,
        document: DocumentId,
        path: PathBuf,
        active_before: Option<DocumentId>,
        result: std::result::Result<SaveReceipt, ProjectIoError>,
    },
}

#[derive(Clone, Copy)]
enum LocalIoKind {
    Open { importing: bool },
    Reopen,
    Save,
}

pub(super) struct LocalIo {
    owner: Arc<()>,
    key: OperationId,
    job: JobId,
    document: DocumentId,
    kind: LocalIoKind,
    path: PathBuf,
    outcome: OnceLock<Arc<ProjectIoOutcome>>,
}

/// Coarse worker phases, without estimating progress inside a format decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LoadStage {
    Queued,
    Reading,
    PreparingView,
}

/// Read-only progress that can outlive the task while its completion is published.
#[derive(Clone)]
pub struct LoadProgress(Arc<AtomicU8>);

impl LoadProgress {
    pub fn stage(&self) -> LoadStage {
        match self.0.load(Ordering::Relaxed) {
            0 => LoadStage::Queued,
            1 => LoadStage::Reading,
            _ => LoadStage::PreparingView,
        }
    }

    fn set_stage(&self, stage: LoadStage) {
        self.0.store(stage as u8, Ordering::Relaxed);
    }
}

pub struct LoadTask {
    operation: Arc<LocalIo>,
    work: Work,
    progress: LoadProgress,
}
pub struct LoadCompletion {
    operation: Arc<LocalIo>,
    returned: Option<Completion>,
    prepared: Option<Result<crate::document::PreparedDocument>>,
}
impl LoadTask {
    pub fn job_id(&self) -> JobId {
        self.operation.job
    }

    pub fn progress(&self) -> LoadProgress {
        self.progress.clone()
    }

    pub fn run(self) -> LoadCompletion {
        let Self {
            operation,
            work,
            progress,
        } = self;
        progress.set_stage(LoadStage::Reading);
        // Real model decoders need an explicit stack, independent of GPUI's pool.
        let returned = work.run_with_stack("zipzi-document-load", 8 * 1024 * 1024);
        let prepared = returned.prepared_snapshot().map(|snapshot| {
            progress.set_stage(LoadStage::PreparingView);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                Document::prepare_runtime_view(snapshot)
            }))
            .unwrap_or_else(|_| Err(anyhow!("Document view preparation panicked")))
        });
        LoadCompletion {
            operation,
            returned: Some(returned),
            prepared,
        }
    }
}
impl LoadCompletion {
    pub fn job_id(&self) -> JobId {
        self.operation.job
    }
    /// Application host calls this before touching any weak view/window handle.
    pub fn publish(&mut self, host: &crate::RuntimeHost) {
        if let Some(returned) = self.returned.take() {
            if let Err(returned) = host.write().complete(returned) {
                self.returned = Some(returned);
                return;
            }
            let published = host
                .read()
                .job(host.client_id(), self.operation.job)
                .ok()
                .and_then(|job| {
                    if job.state != zipzi_runtime::JobState::Succeeded {
                        return None;
                    }
                    match job.source? {
                        zipzi_sdk::QuerySource::Published(version) => Some(version.session),
                        zipzi_sdk::QuerySource::Draft(source) => Some(source.base.session),
                    }
                });
            if let (Some(session), Some(prepared)) = (published, self.prepared.take()) {
                host.prepare_view(session, prepared);
            }
        }
    }
}
pub struct SaveTask {
    operation: Arc<LocalIo>,
    work: Work,
    progress: zipzi_project::archive::ProjectSaveProgress,
}
pub struct SaveCompletion {
    operation: Arc<LocalIo>,
    returned: Option<Completion>,
}
impl SaveTask {
    pub fn job_id(&self) -> JobId {
        self.operation.job
    }

    pub fn progress(&self) -> zipzi_project::archive::ProjectSaveProgress {
        self.progress.clone()
    }
    pub fn run(self) -> SaveCompletion {
        SaveCompletion {
            operation: self.operation,
            returned: Some(self.work.run()),
        }
    }
}
impl SaveCompletion {
    pub fn job_id(&self) -> JobId {
        self.operation.job
    }
    /// Install save metadata before touching any weak view handle.
    pub fn publish(&mut self, host: &crate::RuntimeHost) {
        if let Some(returned) = self.returned.take() {
            if let Err(returned) = host.write().complete(returned) {
                self.returned = Some(returned);
            }
        }
    }
}

impl Editor {
    fn register_io(
        &mut self,
        key: OperationId,
        kind: LocalIoKind,
        document: DocumentId,
        path: PathBuf,
        job: JobId,
    ) -> Arc<LocalIo> {
        let operation = Arc::new(LocalIo {
            owner: self.io_owner.clone(),
            key,
            job,
            document,
            kind,
            path,
            outcome: OnceLock::new(),
        });
        self.pending_io.insert(job, operation.clone());
        operation
    }

    pub fn prepare_load(&mut self, request: LoadRequest) -> Result<Option<LoadTask>> {
        self.prepare_load_with_settings(request, Default::default())
    }
    pub fn prepare_load_with_settings(
        &mut self,
        request: LoadRequest,
        settings: crate::ImportSettings,
    ) -> Result<Option<LoadTask>> {
        ensure!(!self.exiting, "Workspace is closing");
        if let Some(id) = self.active.filter(|_| !self.is_busy()) {
            self.end_editing(id, EditingLifecycle::ContextChange)?;
        }
        let host = self.runtime.clone();
        if let LoadRequest::Open(path) = &request {
            let existing = host.read().project_session(host.client_id(), path)?;
            if let Some(session) = existing {
                if let Some(id) = self
                    .documents
                    .iter()
                    .find(|entry| entry.hosted_session_id() == session)
                    .map(|entry| entry.id)
                {
                    self.activate(id)?;
                } else {
                    self.insert(Document::attach_runtime(host.clone(), session)?);
                }
                return Ok(None);
            }
        }
        let session = host.write().create_session(
            host.client_id(),
            &Uuid::new_v4().to_string(),
            Default::default(),
        )?;
        let version = host
            .read()
            .session_read(host.client_id(), session)?
            .version();
        let (path, importing) = match &request {
            LoadRequest::Open(path) => (path.clone(), false),
            LoadRequest::Model3(path)
            | LoadRequest::Spine(path)
            | LoadRequest::Psd(path)
            | LoadRequest::Cubism(path) => (path.clone(), true),
        };
        let admitted = match request {
            LoadRequest::Open(path) => {
                let io = host.read().project_io().clone();
                host.write()
                    .start_open(host.client_id(), version, &io, &path, Default::default())
            }
            LoadRequest::Model3(path) => host.write().start_import(
                host.client_id(),
                version,
                &path,
                zipzi_contract::kernel_wire::ImportFormat::Model3,
                Default::default(),
            ),
            LoadRequest::Spine(path) => host.write().start_import_with_atlas_alpha(
                host.client_id(),
                version,
                &path,
                settings.spine_format(),
                settings.spine_unmarked_atlas_alpha,
                Default::default(),
            ),
            LoadRequest::Psd(path) => host.write().start_import(
                host.client_id(),
                version,
                &path,
                zipzi_contract::kernel_wire::ImportFormat::Psd,
                Default::default(),
            ),
            LoadRequest::Cubism(path) => host.write().start_import(
                host.client_id(),
                version,
                &path,
                zipzi_contract::kernel_wire::ImportFormat::Cubism,
                Default::default(),
            ),
        };
        let (job, work) = match admitted {
            Ok(value) => value,
            Err(error) => {
                host.write()
                    .close_session(host.client_id(), session, true)?;
                return Err(error.into());
            }
        };
        let id = DocumentId(Uuid::new_v4());
        let operation = self.register_io(
            OperationId(Uuid::new_v4()),
            LocalIoKind::Open { importing },
            id,
            path,
            job,
        );
        Ok(Some(LoadTask {
            operation,
            work,
            progress: LoadProgress(Arc::new(AtomicU8::new(LoadStage::Queued as u8))),
        }))
    }
    /// Reload through the same SDK transaction; failed decoding preserves the old Session.
    pub fn prepare_reopen(&mut self, id: DocumentId, path: &Path) -> Result<LoadTask> {
        ensure!(!self.exiting, "Workspace is closing");
        self.end_editing(id, EditingLifecycle::ContextChange)?;
        let operation = OperationId(Uuid::new_v4());
        let session = self.entry(id)?.hosted_session_id();
        self.entry_mut(id)?
            .begin_busy(BusyKind::LocalReopen(operation), None)?;
        let host = self.runtime.clone();
        let prepared = (|| -> Result<_> {
            let version = host
                .read()
                .session_read(host.client_id(), session)?
                .version();
            let io = host.read().project_io().clone();
            Ok(host
                .write()
                .start_open(host.client_id(), version, &io, path, Default::default())?)
        })();
        let (job, work) = match prepared {
            Ok(value) => value,
            Err(error) => {
                self.entry_mut(id)?.restore_session();
                return Err(error);
            }
        };
        let operation = self.register_io(operation, LocalIoKind::Reopen, id, path.to_owned(), job);
        self.advance_editing_context();
        self.refresh_viewport_bindings();
        Ok(LoadTask {
            operation,
            work,
            progress: LoadProgress(Arc::new(AtomicU8::new(LoadStage::Queued as u8))),
        })
    }
    pub fn finish_load(&mut self, mut completion: LoadCompletion) -> Result<Vec<String>> {
        self.check_io_owner(&completion.operation)?;
        completion.publish(&self.runtime);
        match self.finish_io(&completion.operation)?.as_ref() {
            ProjectIoOutcome::Load { result, .. } => {
                result.clone().map_err(ProjectIoError::into_anyhow)
            }
            ProjectIoOutcome::Save { .. } => unreachable!("load operation has a load outcome"),
        }
    }
    fn finish_load_job(
        &mut self,
        operation: &LocalIo,
        source: Option<zipzi_sdk::QuerySource>,
        result: std::result::Result<JobValue, zipzi_sdk::Status>,
    ) -> Result<Vec<String>> {
        let id = operation.document;
        let reopening = matches!(operation.kind, LocalIoKind::Reopen);
        let mut close = None;
        if reopening && let Ok(entry) = self.entry_mut(id) {
            ensure!(
                entry
                    .busy()
                    .is_some_and(|s| s.kind == BusyKind::LocalReopen(operation.key)),
                "Reopen completion does not own this document"
            );
            close = entry.restore_session();
            self.refresh_viewport_bindings();
        }
        let loaded = match result {
            Ok(value) => value,
            Err(error) => {
                if !reopening {
                    let Some(zipzi_sdk::QuerySource::Published(version)) = source else {
                        unreachable!("load source")
                    };
                    // A failed provisional load has no view. Remove only its
                    // untouched blank; a foreign edit must remain resident.
                    let unchanged = self
                        .runtime
                        .read()
                        .session_read(self.runtime.client_id(), version.session)
                        .is_ok_and(|sdk| sdk.version() == version);
                    if unchanged {
                        let _ = self.runtime.write().close_session(
                            self.runtime.client_id(),
                            version.session,
                            true,
                        );
                    }
                }
                return Err(error.into());
            }
        };
        let (session, mut notices, diagnostics, name) = match loaded {
            JobValue::Opened(receipt) => (
                receipt.publication.version.session,
                vec![],
                receipt.diagnostics,
                None,
            ),
            JobValue::Imported(receipt) => (
                receipt.publication.version.session,
                receipt.warnings,
                receipt.diagnostics,
                receipt.name,
            ),
            _ => return Err(anyhow!("Unexpected load result")),
        };
        notices.extend(
            diagnostics
                .into_iter()
                .map(|d| format!("{}: {}", d.code, d.message)),
        );
        if reopening && self.entry(id).is_err() {
            return Ok(notices);
        }
        let mut document = Document::attach_runtime(self.runtime.clone(), session)?;
        document.set_import_name(name);
        if let Some(previous) = self.active.filter(|_| !self.is_busy()) {
            self.end_editing(previous, EditingLifecycle::ContextChange)?;
        }
        if reopening {
            let mut session = DocumentSession::from_document(document);
            for viewport in self.viewport_ids() {
                session.views.entry(viewport).or_default();
            }
            *self.entry_mut(id)? = Entry::new(id, session);
            self.advance_editing_context();
            self.inspection_generation += 1;
            self.refresh_viewport_bindings();
            if close.is_some() {
                self.close_document(id, false)?;
            }
        } else {
            self.insert_with_id(id, document);
        }
        Ok(notices)
    }
    /// Capture the approved destination through the project layer's bounded
    /// whole-archive fingerprint rules. Run on a worker.
    pub fn save_replacement_baseline(
        path: &Path,
    ) -> Result<Option<zipzi_project::archive::ProjectFingerprint>> {
        if !path.try_exists()? {
            return Ok(None);
        }
        Ok(Some(
            zipzi_project::archive::ProjectArchiveStore::new(std::env::temp_dir())
                .fingerprint(path, || true)?,
        ))
    }

    /// A format change is independent of dirty state. Only replacing an
    /// existing pre-Function project needs the one-time compatibility prompt.
    pub fn pending_project_upgrade(&self, id: DocumentId) -> Option<(u64, u64)> {
        let session = self.runtime_session_id(id)?;
        let host = self.runtime.read();
        let sdk = host.session_read(self.runtime.client_id(), session).ok()?;
        let from = sdk.project()?.document_version();
        let to = sdk.save_document_version();
        (from < to).then_some((from, to))
    }

    pub fn prepare_save(
        &mut self,
        id: DocumentId,
        path: &Path,
        close_after: bool,
    ) -> Result<SaveTask> {
        self.prepare_save_inner(id, path, close_after, None, false)
    }

    /// Save after the user explicitly selected an existing destination to replace.
    pub fn prepare_save_replacing(
        &mut self,
        id: DocumentId,
        path: &Path,
        close_after: bool,
        target_fingerprint: &zipzi_project::archive::ProjectFingerprint,
    ) -> Result<SaveTask> {
        self.prepare_save_inner(id, path, close_after, Some(target_fingerprint), false)
    }

    pub fn prepare_upgrade_copy(&mut self, id: DocumentId, path: &Path) -> Result<SaveTask> {
        self.prepare_save_inner(id, path, false, None, true)
    }

    fn prepare_save_inner(
        &mut self,
        id: DocumentId,
        path: &Path,
        close_after: bool,
        target_fingerprint: Option<&zipzi_project::archive::ProjectFingerprint>,
        upgrade_copy: bool,
    ) -> Result<SaveTask> {
        self.end_editing(id, EditingLifecycle::Save)?;
        let operation = OperationId(Uuid::new_v4());
        let close_reason = if self.exiting {
            DeferredClose::Exit
        } else {
            DeferredClose::Document
        };
        let session = self.entry(id)?.hosted_session_id();
        self.entry_mut(id)?.begin_busy(
            BusyKind::LocalSave(operation),
            close_after.then_some(close_reason),
        )?;
        let host = self.runtime.clone();
        let progress = zipzi_project::archive::ProjectSaveProgress::default();
        let prepared = (|| -> Result<(JobId, Work)> {
            let version = host
                .read()
                .session_read(host.client_id(), session)?
                .version();
            let mut io = host.read().project_io().clone();
            if upgrade_copy {
                io = io.for_upgrade_copy();
            }
            io.set_save_progress(Some(progress.clone()));
            Ok(host.write().start_save_as(
                host.client_id(),
                version,
                &io,
                path,
                target_fingerprint,
                Default::default(),
            )?)
        })();
        let (job, work) = match prepared {
            Ok(value) => value,
            Err(error) => {
                self.entry_mut(id)?.restore_session();
                return Err(error);
            }
        };
        let operation = self.register_io(operation, LocalIoKind::Save, id, path.to_owned(), job);
        if self.active == Some(id) {
            self.advance_editing_context();
        }
        self.refresh_viewport_bindings();
        Ok(SaveTask {
            operation,
            work,
            progress,
        })
    }
    pub fn finish_save(&mut self, completion: &mut SaveCompletion) -> Result<SaveReceipt> {
        self.check_io_owner(&completion.operation)?;
        completion.publish(&self.runtime);
        match self.finish_io(&completion.operation)?.as_ref() {
            ProjectIoOutcome::Save { result, .. } => {
                result.clone().map_err(ProjectIoError::into_anyhow)
            }
            ProjectIoOutcome::Load { .. } => unreachable!("save operation has a save outcome"),
        }
    }

    fn check_io_owner(&self, operation: &Arc<LocalIo>) -> Result<()> {
        ensure!(
            Arc::ptr_eq(&operation.owner, &self.io_owner)
                && (operation.outcome.get().is_some()
                    || self
                        .pending_io
                        .get(&operation.job)
                        .is_some_and(|pending| Arc::ptr_eq(pending, operation))),
            "This workspace does not own the project completion"
        );
        Ok(())
    }

    fn finish_io(&mut self, operation: &Arc<LocalIo>) -> Result<Arc<ProjectIoOutcome>> {
        if operation.outcome.get().is_none() {
            let job = self
                .runtime
                .read()
                .job(self.runtime.client_id(), operation.job)?
                .clone();
            self.settle_io(operation, job)?;
        }
        let outcome = operation.outcome.get().expect("settled project operation");
        // Synchronous callers receive the same typed result directly.
        self.project_io_outcomes
            .retain(|queued| !Arc::ptr_eq(queued, outcome));
        Ok(outcome.clone())
    }

    fn settle_io(&mut self, operation: &Arc<LocalIo>, job: JobInfo) -> Result<()> {
        self.check_io_owner(operation)?;
        ensure!(
            job.id == operation.job,
            "Project completion job does not match"
        );
        if operation.outcome.get().is_some() {
            return Ok(());
        }
        let result = job
            .result
            .ok_or_else(|| anyhow!("Project operation is still running"))?;
        self.runtime
            .write()
            .release_job(self.runtime.client_id(), job.id)?;
        self.pending_io.remove(&job.id);
        let document = operation.document;
        let path = operation.path.clone();
        let outcome = match operation.kind {
            LocalIoKind::Save => ProjectIoOutcome::Save {
                job: job.id,
                document,
                path,
                active_before: self.active_id(),
                result: self.finish_save_job(operation, result).map_err(Into::into),
            },
            LocalIoKind::Open { importing } => ProjectIoOutcome::Load {
                job: job.id,
                document,
                path,
                importing,
                active_before: self.active_id(),
                result: self
                    .finish_load_job(operation, job.source, result)
                    .map_err(Into::into),
            },
            LocalIoKind::Reopen => ProjectIoOutcome::Load {
                job: job.id,
                document,
                path,
                importing: false,
                active_before: self.active_id(),
                result: self
                    .finish_load_job(operation, job.source, result)
                    .map_err(Into::into),
            },
        };
        let outcome = Arc::new(outcome);
        operation
            .outcome
            .set(outcome.clone())
            .expect("one settlement per operation");
        self.project_io_outcomes.push(outcome);
        Ok(())
    }

    fn finish_save_job(
        &mut self,
        operation: &LocalIo,
        result: std::result::Result<JobValue, zipzi_sdk::Status>,
    ) -> Result<SaveReceipt> {
        let id = operation.document;
        let mut close = None;
        if let Ok(entry) = self.entry_mut(id) {
            ensure!(
                entry
                    .busy()
                    .is_some_and(|s| s.kind == BusyKind::LocalSave(operation.key)),
                "Save completion does not own this document"
            );
            close = entry.restore_session();
            let session = entry.session_mut().expect("restored project session");
            session.document.session.refresh_metadata()?;
            if matches!(result, Ok(JobValue::Saved(_))) {
                session.document.saved_by_runtime();
            }
        }
        if self.active == Some(id) {
            self.advance_editing_context();
        }
        self.refresh_viewport_bindings();
        match result {
            Ok(JobValue::Saved(receipt)) => {
                if close.is_some() {
                    self.close_document(id, false)?;
                }
                Ok(receipt)
            }
            Err(error) => {
                self.cancel_exit();
                Err(error.into())
            }
            _ => Err(anyhow!("Unexpected save result")),
        }
    }

    pub fn pending_io_count(&self) -> usize {
        self.pending_io.len()
    }

    /// Deliver native file operation results to the window, including operations settled while parked.
    pub fn take_project_io_outcomes(&mut self) -> Vec<Arc<ProjectIoOutcome>> {
        std::mem::take(&mut self.project_io_outcomes)
    }

    /// Settle completed operations and collect notices from other resident Runtime jobs.
    pub fn sync_runtime_jobs(&mut self) -> Vec<String> {
        let mut notices = vec![];
        let jobs = self.runtime.read().client_jobs(self.runtime.client_id());
        if let Ok(jobs) = jobs {
            for job in jobs.into_iter().filter(|job| job.state.is_terminal()) {
                if let Some(operation) = self.pending_io.get(&job.id).cloned() {
                    if let Err(error) = self.settle_io(&operation, job) {
                        notices.push(error.to_string());
                    }
                } else {
                    if let Some(Err(error)) = job.result {
                        notices.push(error.to_string());
                    }
                    let _ = self
                        .runtime
                        .write()
                        .release_job(self.runtime.client_id(), job.id);
                }
            }
        }
        notices
    }
    /// Detach a document view while keeping its formal session/history discoverable.
    pub fn detach_document(&mut self, id: DocumentId) -> Result<()> {
        self.end_editing(id, EditingLifecycle::Close)?;
        let session = self.entry(id)?.hosted_session_id();
        self.runtime
            .write()
            .detach(self.runtime.client_id(), session)?;
        let index = self.documents.iter().position(|e| e.id == id).unwrap();
        self.documents.remove(index);
        if self.active == Some(id) {
            self.active = self
                .documents
                .get(index.min(self.documents.len().saturating_sub(1)))
                .map(|e| e.id);
            self.inspection_generation += 1;
            self.advance_editing_context();
            self.refresh_viewport_bindings();
            self.invalidate_animation();
        }
        Ok(())
    }
    pub fn suspend_window(&mut self) -> Result<()> {
        let ids: Vec<_> = self.documents.iter().map(|e| e.id).collect();
        for id in ids {
            self.end_editing(id, EditingLifecycle::Close)?;
            if let Some(session) = self.entry_mut(id)?.session_mut() {
                session.animation.playback.pause();
            }
        }
        self.viewport_interaction = None;
        self.timeline_scrub_owner = None;
        self.viewports = Default::default();
        self.timeline_panels = Default::default();
        for entry in &mut self.documents {
            if let Some(session) = entry.session_mut() {
                session.views.clear();
            }
        }
        Ok(())
    }
    /// Reopen a window from current resident state; never replay an unbounded log.
    pub fn attach_resident_sessions(&mut self) -> Result<Vec<String>> {
        let notices = self.sync_runtime_jobs();
        self.sync_runtime()?;
        let sessions = self.runtime.read().session_keys(self.runtime.client_id())?;
        let loading: std::collections::HashSet<_> = self
            .pending_io
            .values()
            .filter(|op| !matches!(op.kind, LocalIoKind::Save))
            .filter_map(|op| {
                self.runtime
                    .read()
                    .job(self.runtime.client_id(), op.job)
                    .ok()
                    .and_then(|job| job.source)
                    .map(|source| match source {
                        zipzi_sdk::QuerySource::Published(version) => version.session,
                        zipzi_sdk::QuerySource::Draft(source) => source.base.session,
                    })
            })
            .collect();
        for session in sessions {
            if !loading.contains(&session)
                && !self
                    .documents
                    .iter()
                    .any(|entry| entry.hosted_session_id() == session)
            {
                let document = Document::attach_runtime(self.runtime.clone(), session)?;
                self.insert(document);
            }
        }
        Ok(notices)
    }
    pub fn sync_runtime(&mut self) -> Result<bool> {
        let mut changed = false;
        let mut deferred_closes = Vec::new();
        for entry in &mut self.documents {
            let saving = self
                .runtime
                .read()
                .saving_job(self.runtime.client_id(), entry.hosted_session_id())?;
            if let Some(job) = saving {
                if entry.session().is_some() {
                    entry.begin_busy(BusyKind::ExternalSave(job), None)?;
                    changed = true;
                } else if let Some(state) = entry.busy_mut()
                    && matches!(state.kind, BusyKind::ExternalSave(_))
                {
                    state.kind = BusyKind::ExternalSave(job);
                }
                continue;
            }
            if entry
                .busy()
                .is_some_and(|s| matches!(s.kind, BusyKind::ExternalSave(_)))
            {
                if entry.restore_session().is_some() {
                    deferred_closes.push(entry.id);
                }
                changed = true;
            }
            if let Some(session) = entry.session_mut() {
                if session.document.sync_runtime_events()? {
                    session.invalidate_scene();
                    session.reconcile_animation();
                    changed = true;
                }
            }
        }
        if changed {
            // Runtime publications and save barriers keep the same document/context.
            // The inspector revalidates its pinned object against the refreshed index.
            self.refresh_viewport_bindings();
        }
        let mut result = Ok(changed);
        for id in deferred_closes {
            if let Err(error) = self.close_document(id, false) {
                result = result.and(Err(error));
            }
        }
        result
    }
    pub fn close_disposition(&self, id: DocumentId) -> Result<CloseDisposition> {
        let entry = self.entry(id)?;
        Ok(if entry.busy().is_some() {
            CloseDisposition::Busy
        } else if entry.summary().modified {
            CloseDisposition::NeedsConfirmation
        } else {
            CloseDisposition::Ready
        })
    }
    pub fn close_document(&mut self, id: DocumentId, discard: bool) -> Result<bool> {
        if let Some(s) = self.entry_mut(id)?.session_mut() {
            s.animation.playback.pause();
            s.cancel_gesture();
        }
        let disposition = self.close_disposition(id)?;
        if disposition == CloseDisposition::Busy {
            let reason = if self.exiting {
                DeferredClose::Exit
            } else {
                DeferredClose::Document
            };
            // Exit must not overwrite an independently requested document close.
            self.entry_mut(id)?
                .busy_mut()
                .unwrap()
                .close_after_save
                .get_or_insert(reason);
            return Ok(false);
        }
        ensure!(
            discard || disposition == CloseDisposition::Ready,
            "Document needs a save decision"
        );
        let entry = self.entry(id)?;
        let pristine = entry
            .session()
            .is_some_and(|s| s.document.is_pristine_blank());
        let session = entry.hosted_session_id();
        self.runtime.write().close_session(
            self.runtime.client_id(),
            session,
            discard || pristine,
        )?;
        let index = self.documents.iter().position(|e| e.id == id).unwrap();
        self.documents.remove(index);
        if self.active == Some(id) {
            self.inspection_generation += 1;
            self.advance_editing_context();
            self.active = self
                .documents
                .get(index.min(self.documents.len().saturating_sub(1)))
                .map(|e| e.id);
            self.refresh_viewport_bindings();
            self.invalidate_animation();
        }
        Ok(true)
    }
    pub fn request_exit(&mut self) -> Result<()> {
        self.attach_resident_sessions()?;
        ensure!(
            self.pending_io
                .values()
                .all(|op| matches!(op.kind, LocalIoKind::Save)),
            "Wait for project loading to finish"
        );
        // Visible local saves already have a completion path that resumes exit.
        // Detached and foreign jobs (including provisional loads) do not.
        ensure!(
            self.runtime.read().outstanding_job_ids().iter().all(|job| {
                self.pending_io.get(job).is_some_and(|op| {
                    matches!(op.kind, LocalIoKind::Save)
                        && self.entry(op.document).is_ok_and(|entry| {
                            entry
                                .busy()
                                .is_some_and(|state| state.kind == BusyKind::LocalSave(op.key))
                        })
                })
            }),
            "Wait for background Runtime operations to finish"
        );
        ensure!(
            self.runtime
                .read()
                .session_keys(self.runtime.client_id())?
                .iter()
                .all(|session| self
                    .documents
                    .iter()
                    .any(|entry| entry.hosted_session_id() == *session)),
            "Resolve detached Runtime sessions before quitting"
        );
        if let Some(document) = self.active {
            self.end_editing(document, EditingLifecycle::Close)?;
        }
        self.exiting = true;
        self.refresh_viewport_bindings();
        for entry in &mut self.documents {
            if let Some(session) = entry.session_mut() {
                session.animation.playback.pause();
            }
        }
        Ok(())
    }
    pub fn cancel_exit(&mut self) {
        self.exiting = false;
        self.refresh_viewport_bindings();
        for entry in &mut self.documents {
            if let Some(saving) = entry.busy_mut() {
                if saving.close_after_save == Some(DeferredClose::Exit) {
                    saving.close_after_save = None;
                }
            }
        }
    }
    pub fn exiting(&self) -> bool {
        self.exiting
    }
    pub fn next_close(&self) -> Option<DocumentId> {
        self.documents.first().map(|e| e.id)
    }
}
