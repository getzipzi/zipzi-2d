//! One background SDK evaluator with a bounded, replaceable request slot.
use crate::*;
use gpui_kit::component::WindowExt;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;
use zipzi_editor_core::{AnimationEvaluator, AnimationIdentity, AnimationRequest};
pub(crate) type AnimationEvaluated =
    zipzi_editor_core::AnimationEvaluated<zipzi_editor_core::ViewportScene>;

enum Work {
    Evaluate(AnimationRequest, u64, Option<Box<DirectTarget>>),
    Suspend,
}
#[derive(Default)]
struct Inbox {
    latest: Option<Work>,
    closed: bool,
}
#[derive(Default)]
pub struct AnimationWorker {
    shared: Arc<(Mutex<Inbox>, Condvar)>,
    cancellation: Arc<AtomicU64>,
    key: Option<(
        zipzi_editor_core::DocumentId,
        u64,
        u64,
        u64,
        u64,
        zipzi_editor_core::AnimationPreviewMode,
        Option<u64>,
    )>,
}
struct DirectTarget {
    viewport: zipzi_editor_core::AnimationViewportIdentity,
    transform: zipzi_editor_core::ViewportTransform,
    producer: preview::PreviewProducer,
}

pub struct ResultFrame {
    submitted: bool,
    pub trace_id: u64,
    pub identity: AnimationIdentity,
    pub result: anyhow::Result<AnimationEvaluated>,
}
impl ResultFrame {
    // Submit before waking the UI. Keep the ordinary result for the
    // content cache and for error handling.
    fn complete(
        identity: AnimationIdentity,
        trace_id: u64,
        result: anyhow::Result<AnimationEvaluated>,
        direct: Option<Box<DirectTarget>>,
    ) -> Self {
        let submitted = if let (Some(target), Ok(evaluated)) = (direct, &result) {
            let req = render_request(
                target.viewport,
                target.transform,
                evaluated.clone(),
                trace_id,
            );
            let sent = req.is_some_and(|r| target.producer.submit(r));
            frame_trace::emit(trace_id, "animation_direct", &[("sent", sent as u64)]);
            sent
        } else {
            false
        };
        Self {
            submitted,
            trace_id,
            identity,
            result,
        }
    }
}

impl AnimationWorker {
    pub fn start() -> (Self, async_channel::Receiver<ResultFrame>) {
        let worker = Self::default();
        let shared = worker.shared.clone();
        let cancellation = worker.cancellation.clone();
        let (sender, receiver) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name("zipzi-animation".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                worker::configure(0);
                let mut evaluator = AnimationEvaluator::default();
                loop {
                    let (work, version) = {
                        let (lock, ready) = &*shared;
                        let mut inbox = lock.lock().unwrap();
                        while inbox.latest.is_none() && !inbox.closed {
                            inbox = ready.wait(inbox).unwrap();
                        }
                        if inbox.closed {
                            break;
                        }
                        let work = inbox.latest.take().unwrap();
                        if let Work::Evaluate(_, trace_id, _) = &work {
                            frame_trace::emit(*trace_id, "animation_dequeued", &[]);
                        }
                        (work, cancellation.load(Ordering::Acquire))
                    };
                    let Work::Evaluate(request, trace_id, direct) = work else {
                        evaluator = AnimationEvaluator::default();
                        continue;
                    };
                    let identity = request.identity;
                    frame_trace::emit(trace_id, "animation_evaluate_begin", &[]);
                    let cpu_start = worker::cpu_time(trace_id);
                    let result = evaluator.evaluate_viewport(&request, |_, _| {
                        cancellation.load(Ordering::Acquire) == version
                    });
                    frame_trace::emit(
                        trace_id,
                        "animation_evaluate_end",
                        &[
                            ("success", result.is_ok() as u64),
                            (
                                "compact",
                                result.as_ref().is_ok_and(|frame| {
                                    matches!(
                                        frame.scene,
                                        zipzi_editor_core::ViewportScene::Playback { .. }
                                    )
                                }) as u64,
                            ),
                        ],
                    );
                    worker::record_cpu_time(trace_id, "animation_cpu", cpu_start);
                    if trace_id != 0 {
                        if let Some(stats) = evaluator.seek_cache_stats() {
                            frame_trace::emit(
                                trace_id,
                                "animation_cache",
                                &[
                                    ("bytes", stats.estimated_bytes as u64),
                                    ("budget", stats.budget_bytes as u64),
                                    ("checkpoints", stats.checkpoints as u64),
                                ],
                            );
                        }
                    }
                    if cancellation.load(Ordering::Acquire) != version {
                        frame_trace::emit(trace_id, "animation_cancelled", &[]);
                        continue;
                    }
                    if sender
                        .send_blocking(ResultFrame::complete(identity, trace_id, result, direct))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("start animation worker");
        (worker, receiver)
    }
    #[cfg(test)]
    pub(crate) fn evaluate_pending(
        &self,
        evaluator: &mut AnimationEvaluator,
    ) -> Option<ResultFrame> {
        let work = self.shared.0.lock().unwrap().latest.take()?;
        let Work::Evaluate(request, trace_id, direct) = work else {
            return None;
        };
        let result = evaluator.evaluate_viewport(&request, |_, _| true);
        Some(ResultFrame::complete(
            request.identity,
            trace_id,
            result,
            direct,
        ))
    }
    #[cfg(test)]
    pub(crate) fn send(&mut self, request: AnimationRequest) {
        self.send_for_input(request, frame_trace::current_input(), None);
    }
    fn send_for_input(
        &mut self,
        request: AnimationRequest,
        input: u64,
        direct: Option<Box<DirectTarget>>,
    ) {
        let id = request.identity;
        let key = (
            id.document,
            id.workspace_revision,
            id.model_generation,
            id.preview_generation,
            id.acceptance_floor,
            id.preview_mode,
            // A live edit replaces queued revisions without cancelling the
            // revision already being evaluated. Commit/cancel changes the epoch.
            id.candidate.map(|candidate| candidate.edit),
        );
        let (lock, ready) = &*self.shared;
        let mut inbox = lock.lock().unwrap();
        // Publish the recipe and its cancellation epoch under the same lock.
        // Otherwise a worker could take an old slot with the new epoch and run
        // a long obsolete replay without noticing the replacement.
        if self.key != Some(key) {
            self.cancellation.fetch_add(1, Ordering::AcqRel);
            self.key = Some(key);
        }
        let trace_id = frame_trace::next_id();
        if let Some(Work::Evaluate(_, old_trace, _)) = inbox
            .latest
            .replace(Work::Evaluate(request, trace_id, direct))
        {
            frame_trace::emit(old_trace, "animation_coalesced", &[]);
        }
        frame_trace::emit(
            trace_id,
            "animation_enqueued",
            &[
                ("request", id.request),
                ("input", input),
                ("time_us", (id.time as f64 * 1e6) as u64),
            ],
        );
        ready.notify_one();
    }
    /// Return whether an evaluation epoch was cancelled, so the caller can
    /// invalidate its request bookkeeping before the viewport becomes visible.
    pub fn suspend(&mut self) -> bool {
        if self.key.take().is_none() {
            return false;
        }
        let (lock, ready) = &*self.shared;
        let mut inbox = lock.lock().unwrap();
        self.cancellation.fetch_add(1, Ordering::AcqRel);
        if let Some(Work::Evaluate(_, trace_id, _)) = inbox.latest.replace(Work::Suspend) {
            frame_trace::emit(trace_id, "animation_cancelled", &[]);
        }
        ready.notify_one();
        true
    }
}
impl Drop for AnimationWorker {
    fn drop(&mut self) {
        let (lock, ready) = &*self.shared;
        let mut inbox = lock.lock().unwrap();
        self.cancellation.fetch_add(1, Ordering::AcqRel);
        inbox.closed = true;
        if let Some(Work::Evaluate(_, trace_id, _)) = inbox.latest.take() {
            frame_trace::emit(trace_id, "animation_cancelled", &[]);
        }
        ready.notify_one();
    }
}

#[derive(Clone)]
pub struct Presentation {
    pub identity: AnimationIdentity,
    pub viewport: zipzi_editor_core::AnimationViewportIdentity,
    pub snapshot: Arc<zipzi_animation::MotionSnapshot>,
    pub drawing_model: zipzi_core::state::DocumentState,
    pub drawable_frame: Option<Arc<zipzi_core::DrawableFrame>>,
    pub transform: zipzi_editor_core::ViewportTransform,
    pub geometry: Option<Arc<zipzi_editor_core::AnimationCanvasGeometry>>,
}
#[derive(Clone)]
pub struct Presented {
    pub image: preview::Image,
    pub state: Presentation,
}

fn render_request(
    viewport: zipzi_editor_core::AnimationViewportIdentity,
    transform: zipzi_editor_core::ViewportTransform,
    evaluated: AnimationEvaluated,
    trace_id: u64,
) -> Option<preview::Request> {
    let (width, height) = transform.metrics.physical_size()?;
    Some(preview::Request {
        binding: viewport.binding,
        trace_id,
        revision: viewport.request,
        canvas: None,
        animation: Some(Presentation {
            identity: evaluated.identity,
            viewport,
            snapshot: evaluated.snapshot,
            drawing_model: evaluated.model,
            drawable_frame: evaluated.scene.runtime_frame().cloned(),
            transform,
            geometry: evaluated.geometry,
        }),
        transform,
        scene: evaluated.scene,
        target: preview::Target { width, height },
    })
}

impl EditorView {
    pub(crate) fn first_compose_enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            cfg!(target_os = "macos") && std::env::var("ZIPZI_FIRST_COMPOSE").as_deref() == Ok("1")
        })
    }

    pub(crate) fn direct_commit_enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            cfg!(target_os = "macos") && std::env::var("ZIPZI_DIRECT_COMMIT").as_deref() == Ok("1")
        })
    }

    fn direct_target(
        &mut self,
        identity: AnimationIdentity,
        motion_commit: bool,
    ) -> Option<Box<DirectTarget>> {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let candidate = identity.candidate.is_some()
            && *ENABLED.get_or_init(|| std::env::var("ZIPZI_DIRECT_PREVIEW").as_deref() == Ok("1"));
        if !cfg!(target_os = "macos")
            || !(candidate || motion_commit && identity.candidate.is_none())
            || identity.preview_mode != zipzi_editor_core::AnimationPreviewMode::Editing
            || !self.editor.accepts_animation(identity)
        {
            return None;
        }
        let bindings = self.editor.visible_viewport_bindings();
        let [binding] = bindings.as_slice() else {
            return None;
        };
        let binding = *binding;
        if binding.kind != zipzi_editor_core::ViewportKind::Animation
            || self.editor.viewport_isolated(binding)
        {
            return None;
        }
        let producer = self.presentation.requests.as_ref()?.producer(binding)?;
        let (viewport, transform) = self.editor.animation_viewport_request(binding, identity)?;
        Some(Box::new(DirectTarget {
            viewport,
            transform,
            producer,
        }))
    }

    pub(super) fn queue_animation(
        &mut self,
        request: AnimationRequest,
        input: u64,
        motion_commit: bool,
    ) -> bool {
        if self.presentation.animation_worker.is_none() {
            return false;
        }
        let target = self.direct_target(request.identity, motion_commit);
        let direct = target.is_some();
        // Only a committed pose may be latched during window paint. A new
        // request expires the old hint, even if sent via the UI route.
        self.presentation.pending_commit = target
            .as_ref()
            .filter(|_| {
                motion_commit && (Self::direct_commit_enabled() || Self::first_compose_enabled())
            })
            .map(|target| target.viewport);
        self.presentation
            .animation_worker
            .as_mut()
            .unwrap()
            .send_for_input(request, input, target);
        direct
    }

    pub(crate) fn displayed_animation(&self) -> Option<&zipzi_animation::MotionSnapshot> {
        self.animation_frame()
            .filter(|frame| {
                self.editor
                    .can_display_animation_viewport(frame.state.viewport)
            })
            .map(|frame| frame.state.snapshot.as_ref())
            .or_else(|| self.editor.animation().and_then(|a| a.presented.as_deref()))
    }
    pub(super) fn init_animation(&mut self, cx: &mut Context<Self>) {
        let (worker, results) = AnimationWorker::start();
        self.presentation.animation_worker = Some(worker);
        self.presentation._animation_results = Some(cx.spawn(async move |this, cx| {
            while let Ok(frame) = results.recv().await {
                if this
                    .update(cx, |this, cx| this.receive_animation_result(frame, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    pub(crate) fn receive_animation_result(&mut self, frame: ResultFrame, cx: &mut Context<Self>) {
        if frame.submitted {
            // The GPU result may already have been adopted by the viewport.
            if self.editor.animation_content_valid(frame.identity)
                && let Ok(evaluated) = frame.result
            {
                self.presentation.animation_content = Some(evaluated);
            }
            return;
        }
        if !self.editor.accepts_animation(frame.identity) {
            frame_trace::emit(frame.trace_id, "animation_rejected_cpu", &[]);
            return;
        }
        match frame.result {
            Ok(evaluated) => {
                self.presentation.animation_content = Some(evaluated.clone());
                self.render_animation(evaluated, frame.trace_id);
            }
            Err(error) => {
                self.editor.fail_animation(
                    frame.identity,
                    zipzi_editor_core::AnimationFailure::from_error(&error),
                );
                self.sync_animation_clock(cx);
                self.notify_animation(cx);
            }
        }
    }
    pub(crate) fn render_animation(&mut self, evaluated: AnimationEvaluated, trace_id: u64) {
        for binding in self
            .editor
            .visible_viewport_bindings()
            .into_iter()
            .filter(|binding| binding.kind == zipzi_editor_core::ViewportKind::Animation)
        {
            let Some((viewport, transform)) = self
                .editor
                .animation_viewport_request(binding, evaluated.identity)
            else {
                continue;
            };
            let Some(projected) = self.editor.project_playback_viewport(binding, &evaluated) else {
                continue;
            };
            if let Some(request) = render_request(viewport, transform, projected, trace_id) {
                self.send_viewport_request(request);
            }
        }
    }
    pub(super) fn sync_animation_clock(&mut self, cx: &mut Context<Self>) {
        let playing = self.editor.animation().is_some_and(|animation| {
            animation.playing
                && (animation.physics_preview.manual
                    || self.editor.editing_context()
                        == Some(zipzi_editor_core::EditingContext::Animation))
        });
        if !playing {
            self.presentation.animation_anchor = None;
            return;
        }
        if self.presentation.animation_anchor.is_none() {
            self.presentation.animation_anchor = Some((
                Instant::now(),
                self.editor.animation().unwrap().playback_clock_time(),
            ));
        }
        if !self.presentation.animation_clock_running {
            self.queue_window_sync(cx);
        }
    }

    fn cursor_preview_clock_blocked(&self, window: &mut Window, cx: &mut App) -> bool {
        self.editor.cursor_physics_active()
            && (!window.is_window_active()
                || !window.is_visible()
                || self.modal
                || window.has_active_dialog(cx))
    }

    pub(super) fn schedule_animation_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cursor_preview_clock_blocked(window, cx) {
            self.presentation.animation_anchor = None;
            return;
        }
        if self.editor.cursor_physics_active() && self.presentation.animation_anchor.is_none() {
            self.sync_animation_clock(cx);
        }
        if self.presentation.animation_anchor.is_none() || self.presentation.animation_clock_running
        {
            return;
        }
        self.presentation.animation_clock_running = true;
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.cursor_preview_clock_blocked(window, cx) {
                    this.presentation.animation_clock_running = false;
                    this.presentation.animation_anchor = None;
                    return;
                }
                this.sync_animation_clock(cx);
                this.presentation.animation_clock_running = false;
                if this.presentation.animation_anchor.is_none() {
                    return;
                }
                // Display cadence chooses the sample time, never the physics
                // integration step. The SDK retains its canonical 60 Hz history.
                this.settle_animation_clock();
                this.request_playback_frame(cx);
                if !this.editor.animation().is_some_and(|a| a.playing) {
                    this.presentation.animation_anchor = None;
                    this.notify_animation(cx);
                    return;
                }
                this.schedule_animation_frame(window, cx);
            });
        });
    }

    pub(crate) fn request_playback_frame(&mut self, cx: &App) {
        let drawing = self
            .dock
            .as_ref()
            .is_some_and(|dock| dock.displayed(zipzi_editor_core::PanelKind::DrawOrder, cx));
        #[cfg(feature = "benchmark")]
        let drawing = drawing || {
            static CAPTURE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *CAPTURE.get_or_init(|| std::env::var("ZIPZI_BENCH_CAPTURE_POSE").as_deref() == Ok("1"))
        };
        self.request_edit_preview(frame_trace::current_input(), false, !drawing);
    }
    pub(crate) fn settle_animation_clock(&mut self) {
        self.settle_animation_clock_at(Instant::now());
    }

    pub(crate) fn settle_animation_clock_at(&mut self, now: Instant) {
        let Some((anchor, time)) = self.presentation.animation_anchor else {
            return;
        };
        let elapsed = now.duration_since(anchor);
        let speed = if self.editor.cursor_physics_active() || self.editor.is_setup_target() {
            1.
        } else {
            self.editor.animation().unwrap().playback_speed
        };
        if self.editor.animation().unwrap().is_range_playing() {
            self.editor
                .advance_animation_clock_precise(time + elapsed.as_secs_f64() * f64::from(speed));
        } else {
            self.editor
                .advance_animation_clock(time as f32 + elapsed.as_secs_f32() * speed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AnimationEvaluated, AnimationIdentity, AnimationWorker, Duration, Instant};
    use zipzi_editor_core::LayoutTemplate;
    #[test]
    fn worker_keeps_candidate_work_alive_until_the_edit_ends() -> anyhow::Result<()> {
        use std::sync::atomic::Ordering;
        use zipzi_editor_core::{AnimationPreviewMode, Editor, TimelineCommand, ViewportMetrics};
        let (document, _assets) = crate::headless_tests::document_fixture::animation_document()?;
        let mut editor = Editor::from_document(document);
        editor.register_primary_viewport(
            zipzi_editor_core::ViewportId::new(),
            zipzi_editor_core::LayoutTemplate::Animation,
        )?;
        editor.set_workspace(LayoutTemplate::Animation)?;
        let doc = editor.active_id().unwrap();
        editor.set_canvas_metrics(ViewportMetrics {
            width: 256.,
            height: 256.,
            scale_factor: 1.,
        });
        let motion = editor.document().unwrap().motion_resources()[0]
            .selection
            .clone();
        editor.select_motion(doc, motion)?;
        let (mut worker, receiver) = AnimationWorker::start();
        for mode in [AnimationPreviewMode::Editing, AnimationPreviewMode::Result] {
            editor.set_animation_preview_mode(doc, mode)?;
            if mode == AnimationPreviewMode::Result {
                assert!(editor.begin_timeline_edit(doc, "Read only").is_err());
                assert!(editor.timeline_edit().is_none());
                continue;
            }
            let projection = editor.timeline_projection().unwrap();
            let row = projection
                .rows
                .iter()
                .find(|row| row.channel.is_some() && row.track_id.is_some())
                .unwrap();
            let token = editor.begin_timeline_edit(doc, "Worker scrub")?;
            worker.send(editor.animation_request().unwrap());
            let epoch = worker.cancellation.load(Ordering::Acquire);
            let mut latest = None;
            for sample in 1..=24 {
                editor.update_timeline_edit(
                    doc,
                    token,
                    TimelineCommand::WriteValue {
                        channel: row.channel.clone().unwrap(),
                        track_id: row.track_id.clone(),
                        selected_key: None,
                        value: sample as f32 * 0.01,
                    },
                )?;
                let request = editor.animation_request().unwrap();
                latest = Some(request.identity);
                worker.send(request);
                assert_eq!(
                    worker.cancellation.load(Ordering::Acquire),
                    epoch,
                    "continuous input cancelled the in-flight candidate"
                );
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok(frame) = receiver.try_recv() {
                    if Some(frame.identity) == latest {
                        let result = frame.result?;
                        assert!(editor.present_animation(result.identity, result.snapshot));
                        break;
                    }
                }
                anyhow::ensure!(
                    Instant::now() < deadline,
                    "latest candidate was never delivered"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            editor.cancel_timeline_edit();
            worker.send(editor.animation_request().unwrap());
            assert!(worker.cancellation.load(Ordering::Acquire) > epoch);
        }
        Ok(())
    }

    #[test]
    fn direct_preview_submits_matching_pose_before_ui_and_rejects_cancelled_frame()
    -> anyhow::Result<()> {
        check_direct_pose(false)
    }

    #[test]
    fn direct_preview_of_committed_key_is_rejected_after_undo() -> anyhow::Result<()> {
        check_direct_pose(true)
    }

    fn check_direct_pose(commit: bool) -> anyhow::Result<()> {
        use zipzi_editor_core::{AnimationPreviewMode, Editor, TimelineCommand, ViewportMetrics};
        let (document, _assets) = crate::headless_tests::document_fixture::animation_document()?;
        let mut editor = Editor::from_document(document);
        editor.register_primary_viewport(
            zipzi_editor_core::ViewportId::new(),
            zipzi_editor_core::LayoutTemplate::Animation,
        )?;
        editor.set_workspace(LayoutTemplate::Animation)?;
        let doc = editor.active_id().unwrap();
        editor.set_canvas_metrics(ViewportMetrics {
            width: 256.,
            height: 256.,
            scale_factor: 1.,
        });
        let motion = editor.document().unwrap().motion_resources()[0]
            .selection
            .clone();
        editor.select_motion(doc, motion)?;
        editor.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
        let binding = editor.visible_viewport_bindings()[0];
        let projection = editor.timeline_projection().unwrap();
        let row = projection
            .rows
            .iter()
            .find(|row| row.channel.is_some() && row.track_id.is_some())
            .unwrap();
        let write = TimelineCommand::WriteValue {
            channel: row.channel.clone().unwrap(),
            track_id: row.track_id.clone(),
            selected_key: None,
            value: 0.25,
        };
        if commit {
            editor.execute_timeline(doc, TimelineCommand::WriteSelection(vec![write]))?;
        } else {
            let gesture = editor.begin_timeline_edit(doc, "direct")?;
            editor.update_timeline_edit(doc, gesture, write)?;
        }
        let request = editor.animation_request().unwrap();
        assert_eq!(request.identity.candidate.is_none(), commit);
        let (viewport, transform) = editor
            .animation_viewport_request(binding, request.identity)
            .unwrap();
        let previews = crate::preview::RequestSender::deferred();
        let target = super::DirectTarget {
            viewport,
            transform,
            producer: previews.producer(binding).unwrap(),
        };
        let (mut worker, receiver) = AnimationWorker::start();
        worker.send_for_input(request, 0, Some(Box::new(target)));
        let deadline = Instant::now() + Duration::from_secs(10);
        let pending = loop {
            if let Some(next) = previews.take_pending() {
                break next;
            }
            anyhow::ensure!(Instant::now() < deadline, "preview waited for the UI");
            std::thread::sleep(Duration::from_millis(2));
        };
        let result = receiver.recv_blocking()?;
        assert!(result.submitted);
        let evaluated = result.result?;
        let frame = pending.animation.unwrap();
        assert_eq!(frame.viewport, viewport);
        assert_eq!(frame.identity, evaluated.identity);
        assert!(std::sync::Arc::ptr_eq(&frame.snapshot, &evaluated.snapshot));
        assert!(std::sync::Arc::ptr_eq(
            pending.scene.runtime_frame().unwrap(),
            frame.drawable_frame.as_ref().unwrap()
        ));
        if commit {
            editor.execute(zipzi_editor_core::EditorCommand::Undo)?;
        } else {
            editor.cancel_timeline_edit();
        }
        assert!(!editor.present_animation_canvas(viewport, frame.snapshot, None));
        Ok(())
    }

    #[test]
    fn worker_cancels_obsolete_recipe_and_delivers_latest_target_after_suspension()
    -> anyhow::Result<()> {
        let (document, _assets) = crate::headless_tests::document_fixture::animation_document()?;
        let mut editor = zipzi_editor_core::Editor::from_document(document);
        editor.register_primary_viewport(
            zipzi_editor_core::ViewportId::new(),
            zipzi_editor_core::LayoutTemplate::Animation,
        )?;
        editor.set_workspace(LayoutTemplate::Animation)?;
        editor.set_animation_preview_mode(
            editor.active_id().unwrap(),
            zipzi_editor_core::AnimationPreviewMode::Result,
        )?;
        editor.set_canvas_metrics(zipzi_editor_core::ViewportMetrics {
            width: 256.,
            height: 256.,
            scale_factor: 1.,
        });
        let resources = editor.document().unwrap().motion_resources();
        editor.select_motion(editor.active_id().unwrap(), resources[2].selection.clone())?;
        editor.toggle_animation()?;
        editor.advance_animation_clock(10_000.);
        let (mut worker, receiver) = AnimationWorker::start();
        worker.send(editor.animation_request().unwrap());
        editor.select_motion(editor.active_id().unwrap(), resources[0].selection.clone())?;
        let request = editor.animation_request().unwrap();
        let target = request.identity;
        worker.send(request);
        let receive = |target: AnimationIdentity| -> anyhow::Result<AnimationEvaluated> {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok(frame) = receiver.try_recv() {
                    if frame.identity == target {
                        return frame.result;
                    }
                }
                anyhow::ensure!(
                    Instant::now() < deadline,
                    "Latest animation target was starved by obsolete work"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        assert_eq!(receive(target)?.snapshot.time, 0.);
        // A long seek within the same recipe must also yield to a newer scrub.
        editor.invalidate_animation();
        let mut long = editor.animation_request().unwrap();
        long.identity.time = 10_000.;
        worker.send(long);
        let document = editor.active_id().unwrap();
        for time in [1.5, 0.2, 1., 0.4] {
            editor.seek_animation(document, time)?;
            worker.send(editor.animation_request().unwrap());
        }
        // Reissue the current target after another barrier to obtain its identity.
        editor.seek_animation(document, 0.4)?;
        let request = editor.animation_request().unwrap();
        let expected =
            zipzi_editor_core::AnimationEvaluator::default().evaluate(&request, |_, _| true)?;
        let target = request.identity;
        worker.send(request);
        assert_eq!(receive(target)?.snapshot, expected.snapshot);
        worker.suspend();
        editor.invalidate_animation();
        let request = editor.animation_request().unwrap();
        let target = request.identity;
        worker.send(request);
        assert_eq!(receive(target)?.snapshot.time, 0.4);
        Ok(())
    }
}
