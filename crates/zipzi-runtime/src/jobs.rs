//! Worker messages contain values and resource responsibility, never a Session.
use crate::*;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use zipzi_core::{
    document::{ReparentEdit, SceneEdit},
    state::{ConversionControl, ConversionLimits},
};
use zipzi_project::{ProjectIo, TransferReservation};
use zipzi_sdk::{Commands, CompletedSave, Draft, PreparedChange, PreparedProject, PreparedSave};

#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn conversion_control(&self) -> zipzi_sdk::ConversionControl {
        zipzi_sdk::ConversionControl::from_cancel_flag(self.0.clone())
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(error("CANCELLED", "Task cancelled"))
        } else {
            Ok(())
        }
    }
    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
}
pub trait Executor {
    /// A rejected dispatch returns the exact unentered work for retry.
    fn submit(&mut self, work: Work) -> std::result::Result<(), Box<Work>>;
}
type CommandsBatch = Box<dyn FnOnce(&mut Commands<'_>, &Cancellation) -> Result<()> + Send>;
pub(crate) enum Batch {
    Commands(CommandsBatch),
    Reparent {
        edit: ReparentEdit,
        limits: ConversionLimits,
        control: ConversionControl,
        max_result_bytes: usize,
    },
}
pub(crate) type Read = Box<dyn FnOnce(SourcedSnapshot, &Cancellation) -> Result<Vec<u8>> + Send>;
/// Cooperative reads retain their frozen input and reservations between quanta.
/// Each invocation must do bounded work and check cancellation within long loops.
pub enum ReadProgress {
    Yield,
    Complete(Vec<u8>),
}
pub(crate) type ReadSteps =
    Box<dyn FnMut(&SourcedSnapshot, &Cancellation) -> Result<ReadProgress> + Send>;
pub(crate) enum Task {
    Batch {
        draft: Draft,
        run: Batch,
    },
    Publish {
        draft: Draft,
        description: String,
    },
    Read {
        snapshot: SourcedSnapshot,
        run: Read,
        max_bytes: usize,
    },
    ReadSteps {
        snapshot: SourcedSnapshot,
        run: ReadSteps,
        max_bytes: usize,
    },
    Open {
        io: ProjectIo,
        path: PathBuf,
    },
    Import {
        importer: zipzi_project::ProjectImporter,
        path: PathBuf,
        format: zipzi_contract::kernel_wire::ImportFormat,
        unmarked_atlas_alpha: zipzi_project::spine::UnmarkedAtlasAlpha,
    },
    Save(PreparedSave),
    Export {
        snapshot: Box<zipzi_project::TransferSnapshot>,
        path: PathBuf,
        format: zipzi_project::TransferFormat,
        allow_loss: bool,
    },
    Render {
        snapshot: SourcedSnapshot,
        job: Box<crate::runtime::render_export::RenderJob>,
    },
    MeshGenerate {
        input: crate::protocol::mesh_generation::Input,
        max_bytes: usize,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskKind {
    Batch,
    Publish,
    Read,
    Open,
    Import,
    Save,
    Export,
    MeshGenerate,
}
impl TaskKind {
    pub(crate) fn blocks_save(self) -> bool {
        // Snapshot readers and exports retain their inputs. The destination
        // reservation independently protects external output from Save As.
        match self {
            Self::Read | Self::Export => false,
            Self::Batch
            | Self::Publish
            | Self::Open
            | Self::Import
            | Self::Save
            | Self::MeshGenerate => true,
        }
    }
}

impl Task {
    pub(crate) fn kind(&self) -> TaskKind {
        match self {
            Self::Batch { .. } => TaskKind::Batch,
            Self::Publish { .. } => TaskKind::Publish,
            Self::Read { .. } | Self::ReadSteps { .. } => TaskKind::Read,
            Self::Open { .. } => TaskKind::Open,
            Self::Import { .. } => TaskKind::Import,
            Self::Save(_) => TaskKind::Save,
            Self::Export { .. } => TaskKind::Export,
            Self::Render { job, .. } => job.kind(),
            Self::MeshGenerate { .. } => TaskKind::MeshGenerate,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    pub job: JobId,
    pub client: ClientId,
    pub source: Option<QuerySource>,
}
impl Identity {
    pub fn base(self) -> Version {
        match self.source.expect("session-backed job") {
            QuerySource::Published(v) => v,
            QuerySource::Draft(d) => d.base,
        }
    }
}
pub struct Work {
    pub(crate) identity: Identity,
    pub(crate) task: Task,
    pub(crate) cancel: Cancellation,
    pub(crate) workspace: Arc<TransferReservation>,
    pub(crate) result_lease: Arc<TransferReservation>,
}
impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work")
            .field("identity", &self.identity)
            .field("kind", &self.task.kind())
            .finish_non_exhaustive()
    }
}
#[derive(Debug)]
pub(crate) enum Output {
    Yield(Box<Work>),
    Draft {
        draft: Draft,
        reparent: Option<ReparentResult>,
    },
    Publish(PreparedChange),
    Read(ReadResult),
    Open(PreparedProject),
    Import(crate::runtime::imports::PreparedImport),
    Save(CompletedSave),
    Export(ExportReceipt),
    RenderPlan(RenderResult<zipzi_contract::render_export::RenderPlan>),
    #[cfg_attr(not(feature = "gpu-observation"), allow(dead_code))]
    RenderFinished(RenderResult<zipzi_contract::render_export::RenderReceipt>),
    MeshGenerated(MeshGenerationResult),
}
/// Accepted work must deliver a completion even after client detachment. In
/// particular, an externally published save always needs metadata installation.
#[must_use = "Deliver completion to its Runtime, including cancelled/disconnected jobs"]
#[derive(Debug)]
pub struct Completion {
    pub(crate) identity: Identity,
    pub(crate) outcome: Result<Output>,
}
impl Completion {
    pub fn job_id(&self) -> JobId {
        self.identity.job
    }
    /// Frozen content available for worker-side view preparation. Its originating
    /// request is still subject to owner publication checks; this is not a Session.
    pub fn prepared_snapshot(&self) -> Option<&zipzi_sdk::Snapshot> {
        match self.outcome.as_ref().ok()? {
            Output::Open(prepared) => Some(prepared.snapshot()),
            Output::Import(prepared) => Some(&prepared.snapshot),
            Output::Publish(prepared) => Some(prepared.snapshot()),
            _ => None,
        }
    }
}
impl Work {
    /// Format decoders can request a dedicated stack without moving formal state.
    pub fn run_with_stack(self, name: &str, bytes: usize) -> Completion {
        let identity = self.identity;
        match std::thread::Builder::new()
            .name(name.into())
            .stack_size(bytes)
            .spawn(move || self.run())
        {
            Ok(worker) => worker.join().unwrap_or_else(|_| Completion {
                identity,
                outcome: Err(error("WORKER_PANIC", "Decoder worker panicked")),
            }),
            Err(error) => Completion {
                identity,
                outcome: Err(zipzi_sdk::Status::error("WORKER_START", error.to_string())),
            },
        }
    }
    pub fn job_id(&self) -> JobId {
        self.identity.job
    }
    pub fn source(&self) -> Option<QuerySource> {
        self.identity.source
    }
    pub fn session_key(&self) -> Option<SessionKey> {
        self.identity.source.map(|_| self.identity.base().session)
    }
    /// Converts unwinding task failures to terminal results. Dropping a candidate
    /// or decoder never affects the resident Session/history.
    pub fn run(self) -> Completion {
        let Self {
            identity,
            task,
            cancel,
            workspace,
            result_lease,
        } = self;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cancel.check()?;
            match task {
                Task::Batch { mut draft, run } => {
                    let Some(QuerySource::Draft(source)) = identity.source else {
                        unreachable!()
                    };
                    let report = draft.batch(source, |commands| match run {
                        Batch::Commands(run) => run(commands, &cancel).map(|()| None),
                        Batch::Reparent {
                            edit,
                            limits,
                            control,
                            max_result_bytes,
                        } => {
                            let control = control.linked(&cancel.conversion_control());
                            let outcome = commands.edit_scene(
                                SceneEdit::Reparent { edit },
                                limits,
                                &control,
                            )?;
                            let bytes = outcome.retained_result_bytes();
                            if bytes > max_result_bytes {
                                return Err(error(
                                    "RESOURCE_LIMIT",
                                    "Reparent result exceeds its admitted bound",
                                ));
                            }
                            result_lease.ensure_at_least(bytes)?;
                            control.check()?;
                            Ok(Some(outcome))
                        }
                    })?;
                    cancel.check()?;
                    let reparent = report
                        .map(|outcome| ReparentResult::new(draft.source(), outcome, result_lease));
                    Ok(Output::Draft { draft, reparent })
                }
                Task::Publish { draft, description } => {
                    if identity.source != Some(QuerySource::Draft(draft.source())) {
                        return Err(error("STALE_SOURCE", "Commit source changed"));
                    }
                    let prepared = draft.prepare(description)?;
                    cancel.check()?;
                    Ok(Output::Publish(prepared))
                }
                Task::Read {
                    snapshot,
                    run,
                    max_bytes,
                } => {
                    let bytes = run(snapshot, &cancel)?;
                    cancel.check()?;
                    if bytes.capacity() > max_bytes {
                        return Err(error(
                            "RESOURCE_LIMIT",
                            "Read result exceeds its admitted bound",
                        ));
                    }
                    Ok(Output::Read(ReadResult::new(
                        identity.source.expect("session-backed read"),
                        bytes,
                        result_lease,
                    )))
                }
                Task::ReadSteps {
                    snapshot,
                    mut run,
                    max_bytes,
                } => match run(&snapshot, &cancel)? {
                    ReadProgress::Yield => {
                        cancel.check()?;
                        Ok(Output::Yield(Box::new(Work {
                            identity,
                            task: Task::ReadSteps {
                                snapshot,
                                run,
                                max_bytes,
                            },
                            cancel,
                            workspace: workspace.clone(),
                            result_lease,
                        })))
                    }
                    ReadProgress::Complete(bytes) => {
                        cancel.check()?;
                        if bytes.capacity() > max_bytes {
                            return Err(error(
                                "RESOURCE_LIMIT",
                                "Read result exceeds its admitted bound",
                            ));
                        }
                        Ok(Output::Read(ReadResult::new(
                            identity.source.expect("session-backed read"),
                            bytes,
                            result_lease,
                        )))
                    }
                },
                Task::Open { io, path } => {
                    PreparedProject::load(identity.base(), &io, &path, || !cancel.is_cancelled())
                        .map(Output::Open)
                }
                Task::Import {
                    importer,
                    path,
                    format,
                    unmarked_atlas_alpha,
                } => {
                    let prepared = crate::runtime::imports::prepare(
                        &importer,
                        &path,
                        format,
                        unmarked_atlas_alpha,
                    )?;
                    cancel.check()?;
                    Ok(Output::Import(prepared))
                }
                Task::Export {
                    snapshot,
                    path,
                    format,
                    allow_loss,
                } => {
                    let receipt = snapshot.publish_with_options(
                        format,
                        &path,
                        &zipzi_project::TransferPublishOptions { allow_loss },
                    )?;
                    Ok(Output::Export(ExportReceipt {
                        source: identity.source.expect("session-backed export"),
                        path,
                        published: true,
                        durable: receipt.durable(),
                        warnings: receipt.warnings,
                        notices: receipt.notices,
                    }))
                }
                Task::Render { snapshot, job } => {
                    job.run(&snapshot, &workspace, result_lease, &cancel)
                }
                Task::MeshGenerate { input, max_bytes } => {
                    let geometry = input.run(|| !cancel.is_cancelled())?;
                    cancel.check()?;
                    // The legacy operation serializes through Value, expanding each f32
                    // into its exact f64 representation before encoding the wire bytes.
                    let bytes = serde_json::to_vec(&serde_json::json!(geometry))
                        .map_err(|e| error("MESH_GENERATION_FAILED", &e.to_string()))?;
                    if bytes.capacity() > max_bytes {
                        return Err(error(
                            "RESOURCE_LIMIT",
                            "Mesh result exceeds its admitted bound",
                        ));
                    }
                    result_lease.ensure_at_least(bytes.capacity())?;
                    Ok(Output::MeshGenerated(MeshGenerationResult::new(
                        bytes,
                        result_lease,
                    )))
                }
                // No cancellation check after write: a success means externally published.
                Task::Save(prepared) => prepared.write(|| !cancel.is_cancelled()).map(Output::Save),
            }
        }))
        .unwrap_or_else(|_| Err(error("WORKER_PANIC", "Worker task panicked")));
        drop(workspace);
        Completion { identity, outcome }
    }
}
