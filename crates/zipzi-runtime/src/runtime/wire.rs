use super::*;
use zipzi_contract::{
    kernel_commands::{Command, CommandOutcome},
    kernel_wire::Query,
};
fn check_command_count(commands: &[Command]) -> Result<()> {
    if commands.len() > 4096 {
        return Err(error("RESOURCE_LIMIT", "Batch command count exceeds limit"));
    }
    Ok(())
}

impl Runtime {
    pub fn instance_id(&self) -> RuntimeInstanceId {
        self.instance
    }
    pub fn limits(&self) -> RuntimeLimits {
        RuntimeLimits {
            task_bytes: self.budget.usage().limit_bytes,
            ..self.limits.clone()
        }
    }
    /// Set the base-level observation budget for newly admitted requests.
    pub fn set_observation_texture_budget(&mut self, bytes: std::num::NonZeroU64) {
        self.limits.observation_texture_rgba_bytes = bytes.get();
    }
    pub fn project_io(&self) -> &ProjectIo {
        &self.project_io
    }
    pub fn configure_project_io(&mut self, io: ProjectIo) {
        self.project_io = io;
    }
    pub fn resources(&self) -> &zipzi_project::ResourceStore {
        &self.resources
    }
    pub fn transfer_budget(&self) -> ImageMemoryBudget {
        self.budget.clone()
    }
    pub fn reserve_transfer(&self, bytes: usize) -> Result<TransferReservation> {
        self.budget.reserve_transfer(bytes)
    }
    pub fn list_sessions(&self, client: ClientId) -> Result<Vec<serde_json::Value>> {
        self.client(client)?;
        let mut ordered: Vec<_> = self.sessions.iter().collect();
        ordered.sort_by_key(|(&id, entry)| (entry.order, id));
        Ok(ordered
            .into_iter()
            .map(|(id, entry)| {
                serde_json::json!({"session":id,
            "version":entry.sdk.version(),"document_id":entry.sdk.snapshot().document().id(),
            "path":entry.sdk.project().map(|p| p.path()),"dirty":entry.sdk.is_dirty()})
            })
            .collect())
    }
    pub fn detach(&mut self, client: ClientId, session: SessionKey) -> Result<()> {
        self.session(client, session)?;
        self.sessions
            .get_mut(&session)
            .unwrap()
            .users
            .remove(&client);
        self.drafts
            .retain(|_, d| !(d.owner == client && d.source.base.session == session));
        for j in self.jobs.values_mut().filter(|j| {
            j.info.client == client
                && j.info
                    .source
                    .is_some_and(|source| source.session() == session)
                && !j.info.state.is_terminal()
        }) {
            j.cancel.cancel();
            j.info.state = JobState::Cancelling;
        }
        Ok(())
    }
    pub fn commands(
        &mut self,
        client: ClientId,
        expected: DraftSource,
        commands: Vec<Command>,
    ) -> DraftOperationResult<(DraftSource, Vec<CommandOutcome>)> {
        self.draft_operation(client, expected.draft, |rt| {
            rt.admit_draft(client, expected.draft)?;
            check_command_count(&commands)
        })?;
        let resources = self.resources.clone();
        self.batch(client, expected, move |c| {
            commands
                .into_iter()
                .map(|command| {
                    c.execute(command, &resources, Default::default(), &Default::default())
                })
                .collect()
        })
    }
    pub fn command_job(
        &mut self,
        client: ClientId,
        expected: DraftSource,
        commands: Vec<Command>,
    ) -> Result<JobId> {
        self.admit_draft(client, expected.draft)?;
        check_command_count(&commands)?;
        let resources = self.resources.clone();
        let limits = zipzi_core::state::ConversionLimits::default();
        self.request_batch(
            client,
            expected,
            TaskBudget {
                workspace_bytes: limits.max_workspace_bytes,
                result_bytes: 0,
            },
            move |c, cancel| {
                let control = cancel.conversion_control();
                for command in commands {
                    cancel.check()?;
                    c.execute(command, &resources, limits, &control)?;
                }
                Ok(())
            },
        )
    }
    pub fn preview_commands(
        &mut self,
        client: ClientId,
        expected: DraftSource,
        commands: Vec<Command>,
    ) -> DraftOperationResult<(DraftSource, Vec<CommandOutcome>)> {
        self.draft_operation(client, expected.draft, |rt| {
            rt.admit_draft(client, expected.draft)?;
            check_command_count(&commands)
        })?;
        let resources = self.resources.clone();
        self.preview(client, expected, move |c| {
            commands
                .into_iter()
                .map(|command| {
                    c.execute(command, &resources, Default::default(), &Default::default())
                })
                .collect()
        })
    }
    pub fn query(
        &self,
        client: ClientId,
        source: QuerySource,
        query: Query,
    ) -> Result<serde_json::Value> {
        let snapshot = match source {
            QuerySource::Published(expected) => {
                let snapshot = self.read_snapshot(client, expected.session)?;
                if snapshot.source != source {
                    return Err(error("STALE_SOURCE", "Query publication is stale"));
                }
                snapshot
            }
            QuerySource::Draft(expected) => self.read_draft(client, expected)?,
        };
        let baseline = match source {
            QuerySource::Published(_) => snapshot.snapshot.document(),
            QuerySource::Draft(expected) => match &self.draft(client, expected.draft)?.state {
                DraftState::Ready(draft) => draft.baseline().document(),
                DraftState::Working(_) => {
                    return Err(error("DRAFT_BUSY", "Worker owns this Draft"))
                }
            },
        };
        crate::query::read(
            &snapshot,
            baseline,
            query,
            self.limits.result_bytes.min(DEFAULT_QUERY_RESULT_BYTES),
            self.limits.observation_texture_rgba_bytes,
        )
    }
    pub fn cancel_host_jobs(&mut self) {
        for j in self
            .jobs
            .values_mut()
            .filter(|j| !j.info.state.is_terminal())
        {
            j.cancel.cancel();
            j.info.state = JobState::Cancelling;
        }
    }
    pub fn outstanding_jobs(&self) -> usize {
        self.jobs
            .values()
            .filter(|j| !j.info.state.is_terminal())
            .count()
    }
}
