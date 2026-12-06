rust_i18n::i18n!("assets/locales", fallback = "en");

#[cfg(all(feature = "test-support", target_os = "macos"))]
#[path = "../acceptance/mod.rs"]
pub mod acceptance;
mod actions;
mod animation;
mod authoring;
#[cfg(feature = "benchmark")]
mod benchmark;
#[cfg(not(feature = "benchmark"))]
#[path = "benchmark_disabled.rs"]
mod benchmark;
mod canvas_overlay;
mod commands;
mod curve_authoring;
#[cfg(windows)]
mod dev_control;
mod dev_session;
mod docking;
mod editing;
mod frame_input;
#[cfg(test)]
#[path = "../headless_tests/mod.rs"]
mod headless_tests;
mod host;
mod i18n;
mod input_routing;
mod ipc;
mod keybindings;
mod launch;
mod menus;
mod mesh_edges;
mod mesh_thumbnails;
mod panel_lifecycle;
mod panels;
mod presentation;
mod preview;
mod project;
mod properties;
mod settings;
mod status;
#[cfg(any(test, feature = "test-support"))]
#[path = "../../zipzi-editor-core/tests/support/mod.rs"]
pub(crate) mod test_fixture;
mod theme;
mod tool_cursors;
mod transfer;
#[cfg(windows)]
mod tray;
mod ui;
mod updates;
mod viewports;
mod worker;
mod worker_queue;
mod workspace;

use gpui_kit::{prelude::*, *};
use rust_i18n::t;
use zipzi_editor_core::{CloseDisposition, Editor, EditorCommand, LoadRequest};

struct EditorView {
    tool_cursors: tool_cursors::ToolCursors,
    host: Option<host::DesktopHost>,
    window: AnyWindowHandle,
    _runtime_events: Option<Task<()>>,
    project_queue: std::sync::Arc<std::sync::Mutex<zipzi_runtime::protocol::ProjectOpenQueue>>,
    dropped_files: std::collections::VecDeque<project::DroppedFile>,
    project_wake: async_channel::Sender<()>,
    _project_requests: Task<()>,
    project_queue_dialog: Option<Subscription>,
    input_router: input_routing::InputRouter,
    focus: FocusHandle,
    modal: bool,
    native_modals: std::collections::HashSet<uuid::Uuid>,
    welcome: Option<Entity<ui::welcome::WelcomePanel>>,
    welcome_pending: bool,
    constraint_draft: Option<authoring::constraints::ConstraintDraft>,
    path_position: Option<authoring::constraints::path::PositionDrag>,
    constraint_audition: Option<authoring::constraints::audition::Audition>,
    constraint_order: Option<authoring::constraints::management::OrderPreview>,
    dialog_property_preview: Option<zipzi_editor_core::PropertyEditToken>,
    exit_on_window_close: bool,
    focused_viewport: Option<zipzi_editor_core::ViewportId>,
    frozen_frames: std::collections::HashMap<
        zipzi_editor_core::DocumentId,
        std::collections::HashMap<zipzi_editor_core::ViewportId, presentation::ViewportFrames>,
    >,
    project_io_activity: std::collections::HashMap<zipzi_runtime::JobId, uuid::Uuid>,
    editor: Editor,
    pub(crate) mesh_generation: Option<Entity<ui::mesh_generation::MeshGenerationPanel>>,
    property_forms: properties::form::PropertyForms,
    playback_dialog: Option<authoring::PlaybackDialogGuard>,
    texture_loads: std::collections::HashMap<String, authoring::texture::TextureLoad>,
    viewport_slots: [zipzi_editor_core::ViewportId; 2],
    #[cfg(any(test, feature = "test-support"))]
    viewport_scene: Option<viewports::ViewportScene>,
    mesh_thumbnails: Entity<mesh_thumbnails::MeshThumbnails>,
    dock: Option<docking::DockWorkspace>,
    ui_subscriptions: Vec<Subscription>,
    viewport_frames:
        std::collections::HashMap<zipzi_editor_core::ViewportId, presentation::ViewportFrames>,
    animation_content: Option<zipzi_editor_core::AnimationEvaluated>,
    animation_worker: Option<animation::AnimationWorker>,
    _animation_results: Option<Task<()>>,
    animation_anchor: Option<(std::time::Instant, f64)>,
    animation_clock_running: bool,
    menu_state: menus::MenuState,
    native_menu_refresh_pending: bool,
    scene_creation_menus: menus::SceneCreationMenuCache,
    edit_error: Option<String>,
    message: String,
    feedback: Option<status::Feedback>,
    viewport_notice: Option<(zipzi_editor_core::DocumentId, String)>,
    requests: Option<preview::RequestSender>,
    gpu_device: Option<preview::Device>,
    _frames: Option<Task<()>>,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    ready_previews:
        Option<worker_queue::MailboxDrain<Option<zipzi_editor_core::ViewportId>, preview::Frame>>,
    status_bar: Entity<workspace::status_bar::StatusBar>,
    dev_session: Option<dev_session::DevSession>,
}
impl EditorView {
    pub(crate) const STATUS_MESSAGE_TIMEOUT: std::time::Duration =
        std::time::Duration::from_secs(4);

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = cx.try_global::<host::DesktopHost>().cloned();
        let (mut editor, runtime_notices) = host
            .as_ref()
            .map(|host| host.take_editor())
            .unwrap_or_else(|| (Editor::empty(), vec![]));
        editor
            .set_workspace(cx.global::<settings::Settings>().workspace)
            .unwrap();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let project_queue = host
            .as_ref()
            .map(|host| host.project_queue.clone())
            .unwrap_or_default();
        let (project_wake, project_requests) = async_channel::bounded(1);
        project_queue
            .lock()
            .unwrap()
            .notify_on_enqueue(project_wake.clone());
        let mut editor = Self {
            tool_cursors: tool_cursors::ToolCursors::get_or_init(cx),
            host: host.clone(),
            window: window.window_handle(),
            project_queue,
            dropped_files: Default::default(),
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
            _runtime_events: None,
            input_router: Default::default(),
            focus,
            modal: false,
            native_modals: Default::default(),
            welcome: None,
            welcome_pending: true,
            dialog_property_preview: None,
            constraint_draft: None,
            constraint_order: None,
            constraint_audition: None,
            path_position: None,
            exit_on_window_close: false,
            focused_viewport: None,
            frozen_frames: Default::default(),
            project_io_activity: Default::default(),
            editor,
            property_forms: Default::default(),
            mesh_generation: None,
            playback_dialog: None,
            texture_loads: Default::default(),
            viewport_slots: std::array::from_fn(|_| zipzi_editor_core::ViewportId::new()),
            #[cfg(any(test, feature = "test-support"))]
            viewport_scene: None,
            mesh_thumbnails: mesh_thumbnails::MeshThumbnails::new(cx),
            dock: None,
            ui_subscriptions: Vec::new(),
            viewport_frames: Default::default(),
            animation_content: None,
            animation_worker: None,
            _animation_results: None,
            animation_anchor: None,
            animation_clock_running: false,
            menu_state: menus::MenuState::default(),
            native_menu_refresh_pending: false,
            scene_creation_menus: Default::default(),
            edit_error: None,
            message: String::new(),
            feedback: None,
            viewport_notice: None,
            requests: None,
            gpu_device: None,
            _frames: None,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            ready_previews: None,
            status_bar: workspace::status_bar::StatusBar::new(cx.weak_entity(), cx),
            dev_session: dev_session::DevSession::from_env(),
        };
        let message = if cx.global::<settings::Settings>().notices.is_empty() {
            t!("editor.welcome").into_owned()
        } else {
            cx.global::<settings::Settings>().notices.join("; ")
        };
        editor.set_status_message(message, cx);
        let entity = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            entity
                .update(cx, |this, cx| this.request_window_close(window, cx))
                .unwrap_or(true)
        });
        editor.connect_panel_lifecycle(window, cx);
        editor.sync_viewports();
        editor.init_dock(window, cx);
        if editor.editor.document_count() == 0 {
            if let Some(session) = &mut editor.dev_session {
                if let Err(error) = session.restore(&mut editor.editor) {
                    editor.set_edit_error(error.to_string(), cx);
                }
            }
        }
        if !runtime_notices.is_empty() {
            editor.set_edit_error(runtime_notices.join("; "), cx);
        }
        editor.connect_runtime_events(cx);
        editor.connect_preview(window, cx);
        cx.defer_in(window, |this, window, cx| {
            this.reconcile_project_io(window, cx);
        });
        benchmark::start(&mut editor, window, cx);
        editor
    }

    fn connect_runtime_events(&mut self, cx: &mut Context<Self>) {
        let runtime = self.editor.runtime_host();
        let changes = runtime.subscribe_changes();
        let window = self.window;
        let mut external_changes = host::external_status::ExternalChanges::new(&runtime);
        // Catch publications between taking the parked workspace and subscribing.
        match self.editor.sync_runtime() {
            Ok(true) => self.redraw(cx),
            Ok(false) => {}
            Err(error) => self.set_edit_error(error.to_string(), cx),
        }
        self._runtime_events = Some(cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if !window
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| {
                            let io_changed = this.reconcile_project_io(window, cx);
                            match this.editor.sync_runtime() {
                                Ok(changed) if changed || io_changed => {
                                    this.redraw(cx);
                                    this.wake_project_queue();
                                }
                                Ok(_) => {}
                                Err(error) => this.set_edit_error(error.to_string(), cx),
                            }
                            if let Some(message) = external_changes.poll(&this.editor) {
                                this.set_status_message(message, cx);
                            }
                        })
                    })
                    .is_ok_and(|result| result.is_ok())
                {
                    break;
                }
            }
        }));
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn replace_editor(&mut self, mut editor: Editor, cx: &mut Context<Self>) {
        if let Some(host) = &self.host {
            editor.rehost(host.runtime.clone()).expect("fixture host");
        }
        self.editor = editor;
        self.connect_runtime_events(cx);
    }
    /// Show a changed editing restriction once, through the timed status channel.
    /// Retaining its identity after timeout prevents pointer redraws from reviving it.
    fn sync_viewport_notice(&mut self, cx: &mut Context<Self>) {
        let notice = (self.editor.editing_context()
            == Some(zipzi_editor_core::EditingContext::Modeling))
        .then(|| benchmark::parameter_overlay::capture(2, || self.editor.canvas_notice()))
        .flatten()
        .zip(self.editor.active_id())
        .map(|(reason, document)| (document, reason));
        if notice == self.viewport_notice {
            return;
        }
        let previous = std::mem::replace(&mut self.viewport_notice, notice.clone());
        if let Some((_, reason)) = notice {
            if self.edit_error.is_none() {
                self.set_status_message(reason, cx);
            }
        } else if let Some((_, reason)) = previous {
            self.clear_status_message(&reason, cx);
        }
    }

    fn complete_edit(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.complete_edit_for_input(result, frame_trace::current_input(), cx);
    }

    fn complete_edit_for_input(
        &mut self,
        result: anyhow::Result<()>,
        input: u64,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => self.clear_edit_error(cx),
            Err(error) => self.set_edit_error(error.to_string(), cx),
        }
        self.redraw_for_input(input, cx);
    }

    fn complete_preview_edit(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.complete_preview_edit_for_input(result, frame_trace::current_input(), cx);
    }

    fn complete_preview_edit_for_input(
        &mut self,
        result: anyhow::Result<()>,
        input: u64,
        cx: &mut Context<Self>,
    ) {
        self.refresh_modeling_preview_for_input(result, input, cx);
        if let Some(dock) = &self.dock {
            for kind in [
                zipzi_editor_core::PanelKind::Keyforms,
                zipzi_editor_core::PanelKind::DrawOrder,
            ] {
                // Hidden tabs read the current pose when activated. Notifying
                // them also invalidates any retained dock header dependencies.
                if dock.displayed(kind, cx) {
                    App::notify(cx, dock.document_panels[&kind].entity_id());
                }
            }
        }
    }

    fn refresh_modeling_preview(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.refresh_modeling_preview_for_input(result, frame_trace::current_input(), cx);
    }

    fn refresh_modeling_preview_for_input(
        &mut self,
        result: anyhow::Result<()>,
        input: u64,
        cx: &mut Context<Self>,
    ) {
        frame_trace::emit(input, "preview_input_refresh", &[]);
        match result {
            Ok(()) => self.clear_edit_error(cx),
            Err(error) => self.set_edit_error(error.to_string(), cx),
        }
        self.refresh_canvas_preview(input, cx);
    }

    fn refresh_canvas_preview(&mut self, input: u64, cx: &mut Context<Self>) {
        // Retain the displayed pose while its parameter preview is in flight.
        // Focus-only changes and render errors still invalidate immediately.
        let pending =
            benchmark::parameter_overlay::capture(6, || self.request_preview_for_input(input));
        self.sync_viewport_notice(cx);
        if !pending {
            self.notify_canvas(cx);
        }
        workspace::status_bar::StatusBar::sync(&self.status_bar, self, cx);
    }

    fn redraw(&mut self, cx: &mut Context<Self>) {
        self.redraw_for_input(frame_trace::current_input(), cx);
    }

    fn redraw_for_input(&mut self, input: u64, cx: &mut Context<Self>) {
        if self.constraint_audition.is_some() && self.audition_active().is_none() {
            self.constraint_audition = None;
        }
        if self.constraint_draft.is_some() && self.constraint_draft().is_none() {
            self.constraint_draft = None;
            if let Some(dock) = &self.dock {
                App::notify(cx, dock.properties.entity_id());
                App::notify(cx, dock.bone_tree.entity_id());
            }
        }
        self.sync_runtime_editor_context();
        self.sync_viewports();
        self.request_preview_for_input(input);
        self.sync_animation_clock(cx);
        self.sync_viewport_notice(cx);
        workspace::status_bar::StatusBar::sync(&self.status_bar, self, cx);
        cx.notify();
    }

    fn sync_runtime_editor_context(&self) {
        if let Some(document) = self.editor.document() {
            use zipzi_runtime::editor_context::EditorContextProvider;
            let session = document.runtime_session_id();
            let context = self.editor.editor_context(session);
            let _ = self
                .editor
                .runtime_host()
                .write()
                .set_editor_context(session, context);
        }
    }

    fn refresh_motion_candidate(&mut self, input: u64, cx: &mut Context<Self>) {
        if let Some(worker) = &mut self.animation_worker
            && let Some(request) = self.editor.animation_request()
        {
            worker.send_for_input(request, input);
        }
        if let Some(dock) = &self.dock {
            App::notify(cx, dock.properties.entity_id());
            App::notify(cx, dock.timeline.entity_id());
        }
    }
    fn notify_animation(&self, cx: &mut Context<Self>) {
        self.notify_canvas(cx);
        if let Some(dock) = &self.dock {
            dock.notify_displayed(&[zipzi_editor_core::PanelKind::DrawOrder], cx);
            // Timeline controls already show the pending motion values.
            let timeline_candidate = self.editor.timeline_edit().is_some()
                && self
                    .editor
                    .animation()
                    .is_some_and(|a| !a.playing && a.error.is_none());
            let editing_candidate = timeline_candidate
                && self.editor.animation().is_some_and(|a| {
                    a.preview_mode == zipzi_editor_core::AnimationPreviewMode::Editing
                });
            if !editing_candidate && dock.displayed(zipzi_editor_core::PanelKind::Parameters, cx) {
                App::notify(cx, dock.parameters.entity_id());
            }
            if !editing_candidate
                && dock.displayed(zipzi_editor_core::PanelKind::Properties, cx)
                && !self.editor.motion_head_editable()
                && self
                    .editor
                    .active_inspection()
                    .and_then(|i| i.object())
                    .is_some_and(|o| {
                        matches!(
                            o.kind,
                            zipzi_editor_core::ObjectKind::Parameter
                                | zipzi_editor_core::ObjectKind::Bone
                                | zipzi_editor_core::ObjectKind::Part
                                | zipzi_editor_core::ObjectKind::RigConstraint
                        )
                    })
            {
                App::notify(cx, dock.properties.entity_id());
            }
            if !timeline_candidate {
                App::notify(cx, dock.timeline.entity_id());
            }
            if dock.displayed(zipzi_editor_core::PanelKind::Properties, cx)
                && self
                    .editor
                    .active_inspection()
                    .and_then(|i| i.object())
                    .is_some_and(|o| {
                        matches!(
                            o.kind,
                            zipzi_editor_core::ObjectKind::PhysicsGroup
                                | zipzi_editor_core::ObjectKind::PhysicsInput
                                | zipzi_editor_core::ObjectKind::PhysicsOutput
                                | zipzi_editor_core::ObjectKind::PhysicsNode
                        )
                    })
            {
                App::notify(cx, dock.properties.entity_id());
            }
            for kind in [zipzi_editor_core::PanelKind::AnimationPose] {
                if dock.contains(kind, cx) {
                    App::notify(cx, dock.animation_inspectors[&kind].entity_id());
                }
            }
        }
    }
    fn notify_canvas(&self, cx: &mut Context<Self>) {
        if let Some(dock) = &self.dock {
            for canvas in dock.viewport_surfaces() {
                App::notify(cx, canvas.entity_id());
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(scene) = &self.viewport_scene {
            for surface in &scene.surfaces {
                App::notify(cx, surface.entity_id());
            }
        }
    }

    fn redraw_canvas(&mut self, cx: &mut Context<Self>) {
        self.redraw_canvas_for_input(cx, frame_trace::current_input());
    }

    fn redraw_canvas_for_input(&mut self, cx: &mut Context<Self>, input: u64) {
        self.request_preview_for_input(input);
        self.sync_viewport_notice(cx);
        self.notify_canvas(cx);
        workspace::status_bar::StatusBar::sync(&self.status_bar, self, cx);
    }

    fn request_preview(&mut self) {
        self.request_preview_for_input(frame_trace::current_input());
    }
}

pub fn run() {
    updates::bootstrap();
    let options = match launch::LaunchOptions::parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let project_queue = std::sync::Arc::new(std::sync::Mutex::new(
        zipzi_runtime::protocol::ProjectOpenQueue::default(),
    ));
    if !options.projects.is_empty() {
        if let Err(error) = project_queue
            .lock()
            .unwrap()
            .enqueue(options.projects.clone())
        {
            eprintln!("{error}");
            std::process::exit(2);
        }
    }
    let endpoint = zipzi_runtime::local::Endpoint::from_env().expect("private Runtime endpoint");
    let owner = match endpoint.inherit_or_claim().expect("Runtime owner lock") {
        Some(owner) => owner,
        None => {
            let host_pid = match ipc::reopen(&endpoint, &options.projects) {
                Ok(pid) => pid,
                Err(error) => {
                    eprintln!(
                        "Could not reopen the Editor on the selected Runtime endpoint: {error}"
                    );
                    eprintln!(
                        "Quit the Editor using that endpoint, or select another ZIPZI_RUNTIME_PROFILE for the Editor and its SDK clients."
                    );
                    std::process::exit(1);
                }
            };
            if let Some(pid_file) = std::env::var_os("ZIPZI_DEV_PID_FILE") {
                let _ = std::fs::write(pid_file, format!("reused:{host_pid}"));
            }
            return;
        }
    };
    // Record ownership before window creation and session restoration, which
    // can take longer than the dev launcher's startup timeout.
    if let Some(pid_file) = std::env::var_os("ZIPZI_DEV_PID_FILE") {
        let _ = std::fs::write(pid_file, std::process::id().to_string());
    }
    benchmark::init().expect("initialize benchmark trace");
    i18n::activate(None);
    let background_launch = std::env::var_os("ZIPZI_DEV_BACKGROUND").is_some();
    let no_window = options.no_window;
    let application = gpui_kit::application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(gpui_kit::assets::AllAssets);
    let file_events = project_queue.clone();
    application.on_open_urls(move |urls| {
        for url in urls {
            match url::Url::parse(&url)
                .ok()
                .and_then(|url| url.to_file_path().ok())
            {
                Some(path) => {
                    if let Err(error) = file_events.lock().unwrap().enqueue(vec![path]) {
                        eprintln!("{error}");
                    }
                }
                None => eprintln!("Invalid project file URL: {url}"),
            }
        }
    });
    application.on_reopen(|cx| {
        host::open_window(cx, true);
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        #[cfg(target_os = "windows")]
        preview::init(cx);
        cx.on_app_quit(|cx| {
            #[cfg(windows)]
            tray::hide(cx);
            updates::on_quit(cx);
            async {
                benchmark::finish();
            }
        })
        .detach();
        let settings = settings::Settings::load(cx);
        i18n::activate(settings.language.as_deref());
        cx.set_global(settings);
        updates::init(cx);
        actions::init(cx);
        theme::init(cx);
        let host = host::DesktopHost::with_projects(no_window, project_queue, cx);
        host.sync_runtime_activity(cx);
        cx.set_global(host);
        #[cfg(windows)]
        dev_control::start(cx);
        ipc::start(owner, cx).expect("start local Runtime listener");
        host::start_project_requests(cx);
        if !no_window {
            host::open_window(cx, !background_launch);
        }
        #[cfg(windows)]
        tray::start(cx);
        if !background_launch && !no_window {
            cx.activate(true);
        }
    });
    benchmark::finish();
}

#[cfg(test)]
mod i18n_tests {
    use super::t;

    #[test]
    fn editor_catalog_is_wired_up() {
        assert_eq!(t!("editor.layers", locale = "en"), "Layers");
        assert_eq!(t!("editor.layers", locale = "zh-CN"), "图层");
        assert_eq!(t!("editor.layers", locale = "ja"), "レイヤー");
        assert_eq!(
            t!("project.saved", locale = "ja", path = "test.zipzi"),
            "test.zipzi を保存しました"
        );
        assert_eq!(
            t!("project.saved", locale = "zh-CN", path = "test.zipzi"),
            "已保存 test.zipzi"
        );
    }
}
