//! Adapt worker progress to the states shared by the status bar and task panel.
use super::StatusBar;
use crate::t;
use gpui_kit::{prelude::*, *};
use std::{borrow::Cow, num::NonZeroU64, path::PathBuf, rc::Rc, time::Duration};
use uuid::Uuid;
use zipzi_contract::render_export::RenderPhase;
use zipzi_editor_core::{
    LoadProgress, LoadStage, ProjectSaveProgress, ProjectSaveStage, ProjectSaveState, RuntimeHost,
};
use zipzi_runtime::{JobId, JobState};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum TaskOutcome {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum TaskState {
    Queued,
    Running,
    Measured { completed: u64, total: NonZeroU64 },
    Cancelling,
}

impl TaskState {
    fn measure(completed: u64, total: u64) -> Self {
        match NonZeroU64::new(total) {
            Some(total) => Self::Measured {
                completed: completed.min(total.get()),
                total,
            },
            None => Self::Running,
        }
    }

    pub(super) fn percentage(self) -> Option<f32> {
        match self {
            Self::Measured { completed, total } => {
                Some((completed as f64 / total.get() as f64 * 100.) as f32)
            }
            _ => None,
        }
    }

    pub(super) fn is_working(self) -> bool {
        self != Self::Queued
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct TaskProgress {
    state: TaskState,
    phase: Option<&'static str>,
    show_units: bool,
}

impl TaskProgress {
    fn new(state: TaskState, phase: Option<&'static str>) -> Self {
        Self {
            state,
            phase,
            show_units: false,
        }
    }

    fn label(self) -> Option<String> {
        let phase = t!(self.phase?);
        if self.show_units
            && let TaskState::Measured { completed, total } = self.state
        {
            return Some(format!("{phase} · {completed} / {total}"));
        }
        Some(phase.into_owned())
    }
}

pub(super) enum TaskLabel {
    Localized(&'static str),
    Text(String),
}

impl TaskLabel {
    pub(super) fn text(&self) -> Cow<'_, str> {
        match self {
            Self::Localized(key) => t!(*key),
            Self::Text(text) => Cow::Borrowed(text),
        }
    }
}

pub(super) struct FinishedTask {
    pub(super) id: Uuid,
    pub(super) source: Option<PathBuf>,
    pub(super) operation: TaskLabel,
    pub(super) outcome: TaskOutcome,
}

pub(super) struct TaskActivity {
    pub(super) id: Uuid,
    pub(super) source: Option<PathBuf>,
    pub(super) cancel: Option<Rc<dyn Fn()>>,
    pub(super) operation: TaskLabel,
    progress: TaskProgress,
    _refresh: Option<Task<()>>,
}

impl StatusBar {
    pub(crate) fn begin_task(
        &mut self,
        operation: String,
        source: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Uuid {
        self.register_task(
            TaskLabel::Text(operation),
            source,
            TaskProgress::new(TaskState::Running, None),
            cx,
        )
        .id
    }

    pub(crate) fn begin_load(
        &mut self,
        source: PathBuf,
        importing: bool,
        progress: LoadProgress,
        cx: &mut Context<Self>,
    ) -> Uuid {
        let operation = TaskLabel::Localized(if importing {
            "project.import"
        } else {
            "project.open"
        });
        let read = move || load_progress(progress.stage(), importing);
        let task = self.register_task(operation, Some(source), read(), cx);
        task.watch(Duration::from_millis(250), move || Some(read()), cx);
        task.id
    }

    pub(crate) fn begin_save(
        &mut self,
        source: PathBuf,
        progress: ProjectSaveProgress,
        cx: &mut Context<Self>,
    ) -> Uuid {
        let read = move || save_progress(progress.state());
        let task = self.register_task(
            TaskLabel::Localized("status.saving"),
            Some(source),
            read(),
            cx,
        );
        task.watch(Duration::from_millis(100), move || Some(read()), cx);
        task.id
    }

    pub(crate) fn begin_render(
        &mut self,
        source: PathBuf,
        host: RuntimeHost,
        job: JobId,
        cx: &mut Context<Self>,
    ) -> Uuid {
        let progress = render_progress(&host, job).expect("newly admitted render job");
        let task = self.register_task(
            TaskLabel::Localized("render_export.title"),
            Some(source),
            progress,
            cx,
        );
        let owner = host.clone();
        task.cancel = Some(Rc::new(move || {
            let _ = owner.write().cancel_job(owner.client_id(), job);
        }));
        task.watch(
            Duration::from_millis(125),
            move || render_progress(&host, job),
            cx,
        );
        task.id
    }

    fn register_task(
        &mut self,
        operation: TaskLabel,
        source: Option<PathBuf>,
        progress: TaskProgress,
        cx: &mut Context<Self>,
    ) -> &mut TaskActivity {
        self.tasks.push(TaskActivity {
            id: Uuid::new_v4(),
            source,
            progress,
            operation,
            cancel: None,
            _refresh: None,
        });
        cx.notify();
        self.tasks.last_mut().unwrap()
    }

    pub(crate) fn finish_task(&mut self, id: Uuid, outcome: TaskOutcome, cx: &mut Context<Self>) {
        let Some(index) = self.tasks.iter().position(|task| task.id == id) else {
            return;
        };
        let task = self.tasks.remove(index);
        // Retain only display data. The cancellation handle and polling task drop here.
        self.recent.push_front(FinishedTask {
            id,
            outcome,
            operation: task.operation,
            source: task.source,
        });
        self.recent.truncate(12);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn task_phases(&self) -> Vec<(PathBuf, Option<&'static str>)> {
        self.tasks
            .iter()
            .filter_map(|task| Some((task.source.clone()?, task.progress.phase)))
            .collect()
    }
}

impl TaskActivity {
    fn watch(
        &mut self,
        interval: Duration,
        read: impl Fn() -> Option<TaskProgress> + 'static,
        cx: &mut Context<StatusBar>,
    ) {
        let id = self.id;
        self._refresh = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let Some(progress) = read() else { break };
                let active = this.update(cx, |bar, cx| {
                    let summary_visible = bar.tasks.len() == 1;
                    let Some(task) = bar.tasks.iter_mut().find(|task| task.id == id) else {
                        return false;
                    };
                    if task.progress != progress {
                        let working_changed =
                            task.state().is_working() != progress.state.is_working();
                        task.progress = progress;
                        if bar.tasks_open || summary_visible || working_changed {
                            cx.notify();
                        }
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(super) fn state(&self) -> TaskState {
        self.progress.state
    }

    pub(super) fn detail(&self) -> String {
        let operation = self.operation.text();
        match self.progress.label() {
            Some(phase) => format!("{operation} · {phase}"),
            None => operation.into_owned(),
        }
    }

    pub(super) fn phase_label(&self) -> Option<String> {
        self.progress.label()
    }
}

fn load_progress(stage: LoadStage, importing: bool) -> TaskProgress {
    let (state, phase) = match stage {
        LoadStage::Queued => (TaskState::Queued, "project.load_queued"),
        LoadStage::Reading if importing => (TaskState::Running, "project.load_importing"),
        LoadStage::Reading => (TaskState::Running, "project.load_reading"),
        LoadStage::PreparingView => (TaskState::Running, "project.load_preparing_view"),
    };
    TaskProgress::new(state, Some(phase))
}

fn save_progress(progress: ProjectSaveState) -> TaskProgress {
    use ProjectSaveStage::*;
    let (state, phase) = match progress.stage {
        Queued => (TaskState::Queued, "project.load_queued"),
        PreparingResources => (TaskState::Running, "project.save_preparing"),
        Writing => (
            TaskState::measure(progress.completed_bytes, progress.total_bytes),
            "project.save_writing",
        ),
        Finishing => (TaskState::Running, "project.save_finishing"),
        Published => (TaskState::Running, "project.save_published"),
    };
    TaskProgress::new(state, Some(phase))
}

fn render_progress(host: &RuntimeHost, job: JobId) -> Option<TaskProgress> {
    let runtime = host.read();
    let info = runtime.job(host.client_id(), job).ok()?;
    let progress = info.render_progress()?;
    let (state, phase) = match info.state {
        JobState::Queued => (TaskState::Queued, "project.load_queued"),
        JobState::Cancelling => (TaskState::Cancelling, "status.task_cancelling"),
        _ => match progress.phase {
            RenderPhase::Planning => (TaskState::Running, "render_export.planning"),
            RenderPhase::Preparing => (TaskState::Running, "render_export.preparing"),
            RenderPhase::Rendering => (
                TaskState::measure(progress.encoded.into(), progress.total.into()),
                "render_export.rendering",
            ),
            RenderPhase::Draining => (TaskState::Running, "render_export.draining"),
            RenderPhase::Publishing => (TaskState::Running, "render_export.publishing"),
        },
    };
    Some(TaskProgress {
        state,
        phase: Some(phase),
        show_units: true,
    })
}

#[cfg(test)]
mod tests {
    use super::{ProjectSaveStage, ProjectSaveState, TaskState, save_progress};

    #[test]
    fn status_task_progress_formats_counts_only_when_total_is_known() {
        let mut save = ProjectSaveState {
            stage: ProjectSaveStage::PreparingResources,
            completed_bytes: 0,
            total_bytes: 0,
        };
        assert_eq!(save_progress(save).state.percentage(), None);

        save.stage = ProjectSaveStage::Writing;
        assert_eq!(save_progress(save).state.percentage(), None);
        save.completed_bytes = 50;
        save.total_bytes = 120;
        assert_eq!(
            format!("{:.0}%", save_progress(save).state.percentage().unwrap()),
            "42%"
        );
        assert_eq!(TaskState::measure(5, 4).percentage(), Some(100.));
    }
}
