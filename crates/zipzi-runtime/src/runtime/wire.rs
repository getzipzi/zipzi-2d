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

// Batch adjacent edits only. Interpolation, target changes and non-curve
// commands are ordering barriers. Preserve one outcome per input command.
fn execute_commands(
    c: &mut Commands<'_>,
    commands: Vec<Command>,
    mut execute: impl FnMut(&mut Commands<'_>, Command) -> Result<CommandOutcome>,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Vec<CommandOutcome>> {
    use zipzi_contract::kernel_commands::MotionCurveEdit as E;
    let mut outcomes = Vec::with_capacity(commands.len());
    let mut commands = commands.into_iter().peekable();
    while let Some(command) = commands.next() {
        check()?;
        match command {
            Command::MotionCurve {
                clip,
                edit: edit @ (E::WriteBoneKey { .. } | E::BezierHandle { .. }),
            } => {
                let mut edits = vec![edit];
                while edits.len() < 256
                    && matches!(commands.peek(), Some(Command::MotionCurve { clip: next, edit }) if *next == clip && std::mem::discriminant(edit) == std::mem::discriminant(&edits[0]))
                {
                    check()?;
                    let Some(Command::MotionCurve { edit, .. }) = commands.next() else {
                        unreachable!()
                    };
                    edits.push(edit);
                }
                let count = edits.len();
                c.edit_motion_curves(&clip, edits)?;
                outcomes.resize_with(outcomes.len() + count, || CommandOutcome { created: None });
            }
            other => outcomes.push(execute(c, other)?),
        }
    }
    Ok(outcomes)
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
            execute_commands(
                c,
                commands,
                |c, command| {
                    c.execute(command, &resources, Default::default(), &Default::default())
                },
                || Ok(()),
            )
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
                execute_commands(
                    c,
                    commands,
                    |c, command| c.execute(command, &resources, limits, &control),
                    || cancel.check(),
                )?;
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
            execute_commands(
                c,
                commands,
                |c, command| {
                    c.execute(command, &resources, Default::default(), &Default::default())
                },
                || Ok(()),
            )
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
