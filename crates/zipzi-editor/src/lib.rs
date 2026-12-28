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
mod invalidation;
mod ipc;
mod keybindings;
mod launch;
mod menus;
mod mesh_thumbnails;
mod panel_lifecycle;
mod panels;
mod presentation;
mod preview;
mod project;
mod properties;
mod sdk_info;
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
mod window_sync;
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
    input_router: input_routing::InputRouter,
    focus: FocusHandle,
    modal: bool,
    welcome: Option<Entity<ui::welcome::WelcomePanel>>,
    welcome_pending: bool,
    editor: Editor,
    mesh_thumbnails: Entity<mesh_thumbnails::MeshThumbnails>,
    dock: Option<docking::DockWorkspace>,
    ui_subscriptions: Vec<Subscription>,
    menus: menus::MenuController,
    setup_light: Entity<workspace::title_bar::SetupLight>,
    application_menu: Entity<workspace::application_menu::ApplicationMenu>,
    dev_session: Option<dev_session::DevSession>,
    presentation: presentation::PresentationHost,
    source_trace: Option<panels::properties::functions::FrozenTrace>,
    project_io: project::ProjectIoController,
    authoring: authoring::AuthoringSession,
    feedback: status::FeedbackHost,
    window_sync: window_sync::WindowSync,
    invalidations: invalidation::InvalidationState,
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

        editor.shortcut_preset = cx.global::<settings::Settings>().shortcut_preset;
        editor
            .set_layout(cx.global::<settings::Settings>().layouts.active)
            .unwrap();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let project_queue = host
            .as_ref()
            .map(|host| host.project_queue.clone())
            .unwrap_or_default();
        let application_menu = cx.new(workspace::application_menu::ApplicationMenu::new);
        let application_menu_subscription = cx.subscribe(
            &application_menu,
            |_, _, _: &workspace::application_menu::ExpansionChanged, cx| cx.notify(),
        );
        let mut editor = Self {
            tool_cursors: tool_cursors::ToolCursors::get_or_init(cx),
            host: host.clone(),
            window: window.window_handle(),
            _runtime_events: None,
            input_router: Default::default(),
            focus,
            modal: false,
            welcome: None,
            welcome_pending: true,
            editor,
            mesh_thumbnails: mesh_thumbnails::MeshThumbnails::new(cx),
            dock: None,
            ui_subscriptions: vec![application_menu_subscription],
            menus: menus::MenuController::default(),
            setup_light: cx.new(|_| Default::default()),
            application_menu,
            dev_session: dev_session::DevSession::from_env(),
            presentation: Default::default(),
            source_trace: None,
            project_io: project::ProjectIoController::new(project_queue, window, cx),
            authoring: Default::default(),
            feedback: status::FeedbackHost::new(cx),
            window_sync: Default::default(),
            invalidations: Default::default(),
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
        editor.connect_window_sync(window, cx);
        cx.defer_in(window, |this, window, cx| {
            this.reconcile_project_io(window, cx);
            this.sync_development_session(cx);
        });
        benchmark::start(&mut editor, window, cx);
        editor
    }

    fn connect_runtime_events(&mut self, cx: &mut Context<Self>) {
        let runtime = self.editor.runtime_host();
        let changes = runtime.subscribe_changes();
        self.window_sync.subscribe_runtime(&runtime);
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
                            match this.sync_runtime_documents(window, cx) {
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
                            this.sync_development_session(cx);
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
        editor.shortcut_preset = cx.global::<settings::Settings>().shortcut_preset;
        if let Some(host) = &self.host {
            editor.rehost(host.runtime.clone()).expect("fixture host");
        }
        self.source_trace = None;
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
        if notice == self.feedback.viewport_notice {
            return;
        }
        let previous = std::mem::replace(&mut self.feedback.viewport_notice, notice.clone());
        if let Some((_, reason)) = notice {
            if self.feedback.error.is_none() {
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
        workspace::title_bar::SetupLight::sync(self, cx);
        self.refresh_modeling_preview_for_input(result, input, cx);
        if let Some(dock) = &self.dock {
            if dock.displayed(zipzi_editor_core::PanelKind::FunctionEditor, cx)
                && self.editor.editing_context()
                    == Some(zipzi_editor_core::EditingContext::Modeling)
            {
                App::notify(cx, dock.timeline.entity_id());
            }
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
        workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
    }

    fn redraw(&mut self, cx: &mut Context<Self>) {
        self.redraw_for_input(frame_trace::current_input(), cx);
    }

    fn redraw_for_input(&mut self, input: u64, cx: &mut Context<Self>) {
        self.redraw_after_edit(input, false, cx);
    }

    fn redraw_after_edit(&mut self, input: u64, motion_commit: bool, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if let Some(layer) = &self.presentation.layer_probe {
            layer.check_capture(self);
        }
        if self.authoring.constraint_audition.is_some() && self.audition_active().is_none() {
            self.authoring.constraint_audition = None;
        }
        if self.authoring.constraint_draft.is_some() && self.constraint_draft().is_none() {
            self.authoring.constraint_draft = None;
            if let Some(dock) = &self.dock {
                App::notify(cx, dock.properties.entity_id());
                App::notify(cx, dock.bone_tree.entity_id());
            }
        }
        let first = motion_commit && Self::first_compose_enabled();
        if !first {
            self.sync_runtime_editor_context();
        }
        self.sync_viewports();
        self.request_edit_preview(input, motion_commit, false);
        if first {
            // Start evaluation before exporting editor context and rebuilding
            // menus. A retained viewport must participate in the first frame
            // to latch a result completed during layout.
            self.sync_runtime_editor_context();
            self.menus.after_commit = self.presentation.pending_commit;
            if self.menus.after_commit.is_some() {
                self.notify_canvas(cx);
            }
        } else {
            self.menus.after_commit = None;
        }
        self.sync_animation_clock(cx);
        self.sync_viewport_notice(cx);
        workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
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

    fn request_animation_candidate(&mut self, input: u64) {
        if self.presentation.animation_worker.is_some()
            && let Some(request) = self.editor.animation_request()
        {
            self.queue_animation(request, input, false);
        }
    }

    fn refresh_motion_candidate(&mut self, input: u64, cx: &mut Context<Self>) {
        self.request_animation_candidate(input);
        self.invalidate_panels(invalidation::ScopedChange::MotionCandidate, cx);
    }

    fn notify_animation(&mut self, cx: &mut Context<Self>) {
        use zipzi_editor_core::{AnimationPreviewMode, ObjectKind as K};
        self.notify_canvas(cx);
        // Existing controls already show the unpresented timeline candidate.
        let timeline_candidate = self.editor.timeline_edit().is_some()
            && self
                .editor
                .animation()
                .is_some_and(|a| !a.playing && a.error.is_none());
        let editing_candidate = timeline_candidate
            && self
                .editor
                .animation()
                .is_some_and(|a| a.preview_mode == AnimationPreviewMode::Editing);
        let inspector = self
            .editor
            .active_inspection()
            .and_then(|i| i.object())
            .is_some_and(|object| {
                matches!(
                    object.kind,
                    K::PhysicsGroup | K::PhysicsInput | K::PhysicsOutput | K::PhysicsNode
                ) || (!editing_candidate
                    && !self.editor.motion_head_editable()
                    && matches!(
                        object.kind,
                        K::Parameter | K::Bone | K::Part | K::RigConstraint
                    ))
            });
        let expressions = self.sync_expression_preview();
        self.invalidate_panels(
            invalidation::ScopedChange::AnimationFrame {
                parameters: !editing_candidate,
                timeline: !timeline_candidate,
                inspector,
                expressions,
            },
            cx,
        );
    }

    fn notify_canvas(&self, cx: &mut Context<Self>) {
        if let Some(dock) = &self.dock {
            for canvas in dock.viewport_surfaces() {
                App::notify(cx, canvas.entity_id());
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(scene) = &self.presentation.viewport_scene {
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
        workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
    }

    fn request_preview(&mut self) {
        self.request_preview_for_input(frame_trace::current_input());
    }
}

pub fn run() {
    if let Some(result) = sdk_info::query(std::env::args_os().skip(1)) {
        #[cfg(windows)]
        // GUI executables do not inherit a console. Preserve redirected pipes.
        unsafe {
            use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        match result {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        }
        return;
    }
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
