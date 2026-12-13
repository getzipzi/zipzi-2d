//! Desktop lifetime is independent of window entities and background callers.
pub(crate) mod external_status;

use super::*;
use std::{cell::RefCell, rc::Rc};
use zipzi_editor_core::RuntimeHost;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackgroundStatus {
    Idle,
    Resident,
    Connected,
    Working,
}

impl Global for BackgroundStatus {}

#[cfg(windows)]
impl BackgroundStatus {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Idle => "background.idle",
            Self::Resident => "background.resident",
            Self::Connected => "background.connected",
            Self::Working => "background.working",
        }
    }
}

#[derive(Clone)]
pub(super) struct DesktopHost {
    pub(super) runtime: RuntimeHost,
    pub(super) protocol: Rc<RefCell<zipzi_runtime::protocol::Protocol>>,
    pub(super) project_queue:
        std::sync::Arc<std::sync::Mutex<zipzi_runtime::protocol::ProjectOpenQueue>>,
    resident: bool,
    parked: Rc<RefCell<Option<Editor>>>,
    outcomes: Rc<RefCell<std::collections::VecDeque<zipzi_editor_core::RuntimeJobInfo>>>,
    notices: Rc<RefCell<Vec<String>>>,
    runtime_activity: Rc<RefCell<Option<ActivityGuard>>>,
}
impl Global for DesktopHost {}
impl DesktopHost {
    #[cfg(test)]
    pub(super) fn new(resident: bool, cx: &mut App) -> Self {
        Self::with_projects(resident, Default::default(), cx)
    }
    pub(super) fn with_projects(
        resident: bool,
        project_queue: std::sync::Arc<std::sync::Mutex<zipzi_runtime::protocol::ProjectOpenQueue>>,
        _cx: &mut App,
    ) -> Self {
        let mut system = sysinfo::System::new();
        let runtime =
            RuntimeHost::from_runtime(zipzi_runtime::Runtime::with_system_headroom(move || {
                system.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
                let total = system.total_memory();
                // On macOS the available counter also includes active pages.
                // Bound it by physical RAM outside the system's used estimate.
                let available = system
                    .available_memory()
                    .min(total.saturating_sub(system.used_memory()));
                // Leave some physical RAM for allocations outside this budget.
                let headroom = available.saturating_sub(total / 16);
                usize::try_from(headroom).unwrap_or(usize::MAX)
            }));
        if let Some(value) = std::env::var_os("ZIPZI_OBSERVATION_TEXTURE_BYTES") {
            match value
                .to_str()
                .and_then(|n| n.parse::<std::num::NonZeroU64>().ok())
            {
                Some(bytes) => runtime.write().set_observation_texture_budget(bytes),
                None => eprintln!(
                    "ZIPZI_OBSERVATION_TEXTURE_BYTES must be a positive byte count; using the default"
                ),
            }
        }
        match zipzi_editor_core::platform_paths::cache_directory()
            .and_then(|root| runtime.configure_project_cache(root.join("projects")))
        {
            Ok(()) => {}
            Err(error) => eprintln!("Project cache configuration failed: {error}"),
        }
        let editor = Editor::with_runtime(runtime.clone());
        Self {
            runtime,
            protocol: Rc::new(RefCell::new(
                zipzi_runtime::protocol::Protocol::default()
                    .with_window_support()
                    .with_project_open_support(project_queue.clone()),
            )),
            project_queue,
            resident,
            parked: Rc::new(RefCell::new(Some(editor))),
            outcomes: Default::default(),
            notices: Default::default(),
            runtime_activity: Default::default(),
        }
    }
    /// A connected SDK client or admitted task is user-requested work even
    /// without a visible window. Prevent App Nap throttling until both finish;
    /// the platform activity still allows normal system idle sleep.
    pub(super) fn sync_runtime_activity(&self, cx: &mut App) {
        let status = self.background_status();
        if cx.try_global::<BackgroundStatus>() != Some(&status) {
            cx.set_global(status);
        }
        let mut activity = self.runtime_activity.borrow_mut();
        if matches!(
            status,
            BackgroundStatus::Connected | BackgroundStatus::Working
        ) {
            if activity.is_none() {
                *activity = Some(
                    cx.background_executor()
                        .prevent_app_nap("Serving Zipzi SDK clients and jobs"),
                );
            }
        } else {
            activity.take();
        }
    }
    #[cfg(test)]
    pub(super) fn has_runtime_activity(&self) -> bool {
        self.runtime_activity.borrow().is_some()
    }
    pub(super) fn keep_running_without_windows(&self) -> bool {
        self.background_status() != BackgroundStatus::Idle
    }
    fn background_status(&self) -> BackgroundStatus {
        if self.protocol.borrow().has_connected_clients() {
            BackgroundStatus::Connected
        } else if self.runtime.read().outstanding_jobs() > 0 {
            BackgroundStatus::Working
        } else if self.resident {
            BackgroundStatus::Resident
        } else {
            BackgroundStatus::Idle
        }
    }
    pub(super) fn release_disconnected_clients(&self) {
        self.protocol
            .borrow_mut()
            .release_disconnected_clients(&mut self.runtime.write());
    }
    pub(super) fn take_editor(&self) -> (Editor, Vec<String>) {
        let mut editor = self
            .parked
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Editor::with_runtime(self.runtime.clone()));
        let mut notices = std::mem::take(&mut *self.notices.borrow_mut());
        notices.extend(
            editor
                .attach_resident_sessions()
                .unwrap_or_else(|e| vec![e.to_string()]),
        );
        (editor, notices)
    }
    pub(super) fn park(&self, mut editor: Editor) {
        if let Some(document) = editor.document() {
            let _ = self
                .runtime
                .write()
                .set_editor_context(document.runtime_session_id(), None);
        }
        let _ = editor.suspend_window();
        if let Some(mut dev) = crate::dev_session::DevSession::from_env() {
            let _ = dev.sync(&editor);
        }
        *self.parked.borrow_mut() = Some(editor);
    }
    /// Complete presentation bookkeeping in a parked workspace, after Runtime
    /// already returned SDK ownership. This never opens a window.
    pub(super) fn completed(&self) {
        if let Ok(jobs) = self.runtime.read().client_jobs(self.runtime.client_id()) {
            let mut outcomes = self.outcomes.borrow_mut();
            for job in jobs {
                if job.state.is_terminal() && !outcomes.iter().any(|old| old.id == job.id) {
                    outcomes.push_back(job);
                }
            }
            while outcomes.len() > 32 {
                outcomes.pop_front();
            }
        }
        if let Some(editor) = self.parked.borrow_mut().as_mut() {
            self.notices.borrow_mut().extend(editor.sync_runtime_jobs());
            if let Some(mut dev) = crate::dev_session::DevSession::from_env() {
                let _ = dev.sync(editor);
            }
        }
    }
    #[cfg(test)]
    pub(super) fn outcomes(&self) -> Vec<zipzi_editor_core::RuntimeJobInfo> {
        self.outcomes.borrow().iter().cloned().collect()
    }
    pub(super) fn new_document(&self) {
        if let Some(editor) = self.parked.borrow_mut().as_mut() {
            if let Err(error) = editor.new_document() {
                self.notices.borrow_mut().push(error.to_string());
            }
        }
    }
}
impl Drop for EditorView {
    fn drop(&mut self) {
        if let Some(host) = &self.host {
            let editor =
                std::mem::replace(&mut self.editor, Editor::with_runtime(host.runtime.clone()));
            host.park(editor);
            host.project_queue.lock().unwrap().notify_pending();
        }
    }
}

fn editor_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1100.), px(740.)),
            cx,
        ))),
        window_min_size: Some(size(px(800.), px(480.))),
        ..workspace::title_bar::window_options()
    }
}

// These tests reopen before pending host jobs complete, so advancing the
// dispatcher here would remove the race they exercise.
#[cfg(test)]
pub(crate) fn reopen_fixture(cx: &mut App) -> (AnyWindowHandle, Entity<EditorView>) {
    assert!(cx.windows().is_empty());
    open_test_window(editor_options(cx), cx, |window, cx| {
        cx.new(|cx| EditorView::new(window, cx))
    })
    .unwrap()
}

type OnOpen = Box<dyn FnOnce(AnyWindowHandle, Entity<EditorView>, &mut App)>;

#[derive(Default)]
struct PendingWindow {
    activate: bool,
    actions: Vec<OnOpen>,
}
impl Global for PendingWindow {}

pub(super) fn open_window(cx: &mut App, activate: bool) {
    request_window(cx, activate, None);
}

pub(super) fn on_open(
    cx: &mut App,
    action: impl FnOnce(AnyWindowHandle, Entity<EditorView>, &mut App) + 'static,
) {
    request_window(cx, true, Some(Box::new(action)));
}

fn request_window(cx: &mut App, activate: bool, action: Option<OnOpen>) {
    // Kit creates the window on the next event-loop turn. Coalesce launch,
    // file-open and menu requests while the first window is in flight.
    if cx.has_global::<PendingWindow>() {
        let pending = cx.global_mut::<PendingWindow>();
        pending.activate |= activate;
        pending.actions.extend(action);
        return;
    }
    if !cx.windows().is_empty() {
        if activate {
            cx.activate(true);
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        }
        return;
    }
    cx.set_global(PendingWindow {
        activate,
        actions: action.into_iter().collect(),
    });
    let opened = gpui_kit::open_window(editor_options(cx), cx, |window, cx| {
        cx.new(|cx| EditorView::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opened.await;
        cx.update(|cx| {
            let pending = cx.remove_global::<PendingWindow>();
            let (handle, view) = result.expect("open Editor window");
            #[cfg(windows)]
            crate::tray::sync(cx);
            if pending.activate {
                cx.activate(true);
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
            for action in pending.actions {
                action(handle, view.clone(), cx);
            }
        });
    })
    .detach();
}

#[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
pub(crate) fn open_test_window<V: gpui_kit::Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    let mut content = None;
    let handle = cx.open_fixture_window(options, |window, cx| {
        let view = build(window, cx);
        content = Some(view.clone());
        cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
    })?;
    Ok((handle.into(), content.expect("window builder ran")))
}

/// Platform events may arrive during launch or while no window exists.
pub(super) fn start_project_requests(cx: &mut App) {
    let (wake, requests) = async_channel::bounded(1);
    cx.global::<DesktopHost>()
        .project_queue
        .lock()
        .unwrap()
        .notify_on_enqueue(wake);
    cx.spawn(async move |cx| {
        while requests.recv().await.is_ok() {
            cx.update(|cx| {
                let queued = !cx
                    .global::<DesktopHost>()
                    .project_queue
                    .lock()
                    .unwrap()
                    .is_empty();
                if queued {
                    open_window(cx, true);
                }
            });
        }
    })
    .detach();
}
