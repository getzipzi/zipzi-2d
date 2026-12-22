use std::sync::Arc;
use zipzi_core::state::SceneOutcome;
use zipzi_project::TransferReservation;
use zipzi_sdk::{DraftSource, OpenReceipt, Publication, QuerySource, SaveReceipt, Status};

pub use zipzi_contract::kernel::{BlobId, ClientId, JobId, RuntimeInstanceId};

pub type Result<T> = std::result::Result<T, Status>;
pub(crate) fn error(code: &str, message: &str) -> Status {
    Status::error(code, message)
}

/// Frozen export content associated with the client and host that admitted its capture.
pub struct ExportCapture {
    pub(crate) client: ClientId,
    pub(crate) instance: RuntimeInstanceId,
    pub(crate) source: QuerySource,
    pub(crate) snapshot: Box<zipzi_project::TransferSnapshot>,
    pub(crate) budget: zipzi_project::ImageMemoryBudget,
}

impl ExportCapture {
    pub fn set_spine_version_label(&mut self, label: Option<String>) {
        self.snapshot.set_spine_version_label(label);
    }
    pub fn set_spine_baking(&mut self, bake: bool) {
        self.snapshot.set_spine_baking(bake);
    }
    pub fn source(&self) -> QuerySource {
        self.source
    }

    pub fn prepare_spine(&mut self, keep_running: impl Fn() -> bool) -> Result<()> {
        self.snapshot.prepare_spine(&self.budget, keep_running)
    }

    pub fn snapshot(&self) -> &zipzi_project::TransferSnapshot {
        &self.snapshot
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftLifecycle {
    Ready,
    Working,
    Ended,
}

pub type DraftOperationResult<T> = std::result::Result<T, DraftOperationError>;

#[derive(Debug)]
pub struct DraftOperationError {
    pub status: Status,
    /// Lifecycle after the operation, when visible to the calling client.
    pub draft_state: Option<DraftLifecycle>,
}

impl From<Status> for DraftOperationError {
    fn from(status: Status) -> Self {
        Self {
            status,
            draft_state: None,
        }
    }
}

impl From<DraftOperationError> for Status {
    fn from(error: DraftOperationError) -> Self {
        error.status
    }
}

impl std::fmt::Display for DraftOperationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.status.fmt(f)
    }
}

impl std::error::Error for DraftOperationError {}

/// Default byte limit for a single synchronous query response (fits within MAX_FRAME).
pub const DEFAULT_QUERY_RESULT_BYTES: usize = 8 << 20;

/// Task slots and actual temporary/result storage, not document-size multipliers.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuntimeLimits {
    pub clients: usize,
    pub sessions: usize,
    pub drafts: usize,
    pub jobs: usize,
    pub running_jobs: usize,
    pub events_per_session: usize,
    pub task_bytes: usize,
    pub result_bytes: usize,
    /// Maximum decoded base-level texture bytes per observation; independent of PNG result bytes.
    pub observation_texture_rgba_bytes: u64,
}
impl Default for RuntimeLimits {
    fn default() -> Self {
        Self {
            clients: 64,
            sessions: 64,
            drafts: 256,
            jobs: 256,
            running_jobs: 4,
            events_per_session: 256,
            // Includes resident resources and native JSON decode workspace at the
            // same time. Large imported models (e.g. DeepSeek) need more than
            // 1 GiB of admitted workspace just to reopen their saved document.
            task_bytes: 2 * 1024 * 1024 * 1024,
            result_bytes: 64 * 1024 * 1024,
            observation_texture_rgba_bytes:
                zipzi_contract::observation::DEFAULT_OBSERVATION_TEXTURE_RGBA_BYTES,
        }
    }
}

/// Reservation is acquired before entering a worker and follows its actual
/// lifetime. Read output must fit within the requested result bound.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaskBudget {
    pub workspace_bytes: usize,
    pub result_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}
impl JobState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

/// Clones share both bytes and their accounting responsibility, even after the
/// job or Runtime is released. Published content has its own ResourceView.
#[derive(Clone)]
pub struct ReadResult {
    pub source: QuerySource,
    bytes: Arc<Vec<u8>>,
    _lease: Arc<TransferReservation>,
}
impl ReadResult {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub(crate) fn blob_parts(&self) -> (Arc<Vec<u8>>, Arc<TransferReservation>) {
        (self.bytes.clone(), self._lease.clone())
    }
    pub(crate) fn new(
        source: QuerySource,
        bytes: Vec<u8>,
        lease: Arc<TransferReservation>,
    ) -> Self {
        Self {
            source,
            bytes: Arc::new(bytes),
            _lease: lease,
        }
    }
}
impl std::fmt::Debug for ReadResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadResult")
            .field("source", &self.source)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}
#[derive(Debug, Clone)]
pub enum JobValue {
    DraftUpdated(DraftSource),
    Reparented(ReparentResult),
    Published(Publication),
    Opened(OpenReceipt),
    Imported(ImportReceipt),
    Saved(SaveReceipt),
    Read(ReadResult),
    Exported(ExportReceipt),
    RenderPlan(RenderResult<zipzi_contract::render_export::RenderPlan>),
    RenderFinished(RenderResult<zipzi_contract::render_export::RenderReceipt>),
    MeshGenerated(MeshGenerationResult),
}

#[derive(Debug, Clone)]
pub struct RenderResult<T> {
    value: Arc<T>,
    _lease: Arc<TransferReservation>,
}

impl<T> RenderResult<T> {
    pub(crate) fn new(value: T, lease: Arc<TransferReservation>) -> Self {
        Self {
            value: Arc::new(value),
            _lease: lease,
        }
    }
}

impl<T> std::ops::Deref for RenderResult<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

#[derive(Debug, Clone)]
pub struct MeshGenerationResult {
    bytes: Arc<Vec<u8>>,
    _lease: Arc<TransferReservation>,
}

impl MeshGenerationResult {
    pub(crate) fn new(bytes: Vec<u8>, lease: Arc<TransferReservation>) -> Self {
        Self {
            bytes: Arc::new(bytes),
            _lease: lease,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn blob_parts(&self) -> (Arc<Vec<u8>>, Arc<TransferReservation>) {
        (self.bytes.clone(), self._lease.clone())
    }
}
/// The accepted reparent candidate and its report share one job and result lease.
#[derive(Debug, Clone)]
pub struct ReparentResult {
    pub source: DraftSource,
    outcome: Arc<SceneOutcome>,
    _lease: Arc<TransferReservation>,
}
impl ReparentResult {
    pub(crate) fn new(
        source: DraftSource,
        outcome: SceneOutcome,
        lease: Arc<TransferReservation>,
    ) -> Self {
        Self {
            source,
            outcome: Arc::new(outcome),
            _lease: lease,
        }
    }
}
impl std::ops::Deref for ReparentResult {
    type Target = SceneOutcome;
    fn deref(&self) -> &Self::Target {
        &self.outcome
    }
}
#[derive(Debug, Clone)]
pub struct ImportReceipt {
    pub publication: Publication,
    pub warnings: Vec<String>,
    pub diagnostics: Vec<zipzi_project::ResourceDiagnostic>,
    pub name: Option<String>,
}
#[derive(Debug, Clone)]
pub struct JobInfo {
    pub id: JobId,
    pub client: ClientId,
    pub source: Option<QuerySource>,
    pub state: JobState,
    pub result: Option<Result<JobValue>>,
    pub(crate) render_progress:
        Option<Arc<std::sync::Mutex<zipzi_contract::render_export::RenderProgress>>>,
}

impl JobInfo {
    pub fn render_progress(&self) -> Option<zipzi_contract::render_export::RenderProgress> {
        self.render_progress.as_ref().map(|progress| {
            *progress
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        })
    }
}

/// Captured on the owner thread together, with no publication between state and cursor.
#[derive(Debug)]
pub struct SessionSubscription {
    pub snapshot: zipzi_sdk::SourcedSnapshot,
    pub history: zipzi_sdk::HistoryState,
    pub cursor: zipzi_sdk::Version,
}

/// Publication origin belongs to the host event log, not persistent content.
#[derive(Debug, Clone)]
pub struct PublicationEvent {
    pub client: ClientId,
    pub publication: Publication,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionOverview {
    pub session: crate::SessionKey,
    pub version: crate::Version,
    pub document_id: String,
    pub path: Option<std::path::PathBuf>,
    pub dirty: bool,
    pub saving: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ExportReceipt {
    pub source: QuerySource,
    pub path: std::path::PathBuf,
    pub published: bool,
    pub durable: bool,
    pub warnings: Vec<String>,
    pub notices: Vec<String>,
}
