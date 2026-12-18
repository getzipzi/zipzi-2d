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
use zipzi_editor_core::{
    AnimationEvaluated, AnimationEvaluator, AnimationIdentity, AnimationOnionSkin,
    AnimationRequest, WorkspaceKind,
};

enum Work {
    Evaluate(AnimationRequest, u64),
    Suspend,
}
#[derive(Default)]
struct Inbox {
    latest: Option<Work>,
    closed: bool,
}

fn onion_skin_times(request: &AnimationRequest) -> Vec<f32> {
    if !request.onion_skin || !request.capture_meshes {
        return Vec::new();
    }
    let Some(motion) = &request.motion else {
        return Vec::new();
    };
    let Some(clip) = request.source.document().motion(&motion.clip_id) else {
        return Vec::new();
    };
    if !clip.fps.is_finite() || clip.fps <= 0. {
        return Vec::new();
    }
    let step = 1. / clip.fps;
    let time = request.identity.time;
    let period = clip.playback_period();
    let mut samples = Vec::with_capacity(2);
    if time.is_finite() && time > step {
        samples.push(time - step);
    } else if time.is_finite() && clip.looping && period > 0. {
        samples.push((period - (step - time)).max(0.));
    }
    if time.is_finite() && (clip.looping || time + step <= clip.duration) {
        samples.push(time + step);
    }
    samples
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
pub struct ResultFrame {
    pub trace_id: u64,
    pub identity: AnimationIdentity,
    pub result: anyhow::Result<AnimationEvaluated>,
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
                        if let Work::Evaluate(_, trace_id) = &work {
                            frame_trace::emit(*trace_id, "animation_dequeued", &[]);
                        }
                        (work, cancellation.load(Ordering::Acquire))
                    };
                    let Work::Evaluate(request, trace_id) = work else {
                        evaluator = AnimationEvaluator::default();
                        continue;
                    };
                    let identity = request.identity;
                    frame_trace::emit(trace_id, "animation_evaluate_begin", &[]);
                    let cpu_start = worker::cpu_time(trace_id);
                    let mut result = evaluator.evaluate(&request, |_, _| {
                        cancellation.load(Ordering::Acquire) == version
                    });
                    if request.onion_skin
                        && let Ok(current) = &mut result
                    {
                        let mut skins = Vec::with_capacity(2);
                        for time in onion_skin_times(&request) {
                            let mut sample = request.clone();
                            sample.identity.time = time;
                            if let Ok(frame) = evaluator.evaluate(&sample, |_, _| {
                                cancellation.load(Ordering::Acquire) == version
                            }) && let Some(geometry) = frame.geometry
                            {
                                skins.push(AnimationOnionSkin { time, geometry });
                            }
                        }
                        current.onion_skins = skins.into();
                    }
                    frame_trace::emit(
                        trace_id,
                        "animation_evaluate_end",
                        &[("success", result.is_ok() as u64)],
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
                        .send_blocking(ResultFrame {
                            trace_id,
                            identity,
                            result,
                        })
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
    pub(crate) fn take_pending(&self) -> Option<(AnimationRequest, u64)> {
        match self.shared.0.lock().unwrap().latest.take()? {
            Work::Evaluate(request, trace_id) => Some((request, trace_id)),
            Work::Suspend => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn send(&mut self, request: AnimationRequest) {
        self.send_for_input(request, frame_trace::current_input());
    }
    pub fn send_for_input(&mut self, request: AnimationRequest, input: u64) {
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
        if let Some(Work::Evaluate(_, old_trace)) =
            inbox.latest.replace(Work::Evaluate(request, trace_id))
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
        if let Some(Work::Evaluate(_, trace_id)) = inbox.latest.replace(Work::Suspend) {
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
        if let Some(Work::Evaluate(_, trace_id)) = inbox.latest.take() {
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
    pub drawable_frame: Arc<zipzi_core::DrawableFrame>,
    pub transform: zipzi_editor_core::ViewportTransform,
    pub geometry: Option<Arc<zipzi_editor_core::AnimationCanvasGeometry>>,
    pub onion_skin: Arc<[zipzi_editor_core::OverlayOnionEdge]>,
}
#[derive(Clone)]
pub struct Presented {
    pub image: preview::Image,
    pub state: Presentation,
}

impl EditorView {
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
            let Some((width, height)) = transform.metrics.physical_size() else {
                continue;
            };
            const ONION_EDGE_LIMIT: usize = 40_000;
            let mut onion_skin = Vec::with_capacity(4_096);
            if let Some(current_geometry) = evaluated.geometry.as_deref() {
                for sample in evaluated.onion_skins.iter() {
                    let (color, opacity) = if sample.time < evaluated.identity.time {
                        ([32, 192, 255], 0.9)
                    } else {
                        ([255, 160, 72], 0.9)
                    };
                    let remaining = ONION_EDGE_LIMIT.saturating_sub(onion_skin.len());
                    if remaining == 0 {
                        break;
                    }
                    onion_skin.extend(sample.geometry.onion_skin_edges(
                        current_geometry,
                        transform,
                        color,
                        opacity,
                        remaining,
                    ));
                }
            }
            let state = Presentation {
                identity: evaluated.identity,
                viewport,
                snapshot: evaluated.snapshot.clone(),
                drawing_model: evaluated.model.clone(),
                drawable_frame: evaluated.scene.runtime_frame.clone(),
                transform,
                geometry: evaluated.geometry.clone(),
                onion_skin: onion_skin.into(),
            };
            self.send_viewport_request(preview::Request {
                binding,
                trace_id,
                revision: viewport.request,
                canvas: None,
                animation: Some(state),
                transform,
                scene: evaluated.scene.clone(),
                target: preview::Target { width, height },
            });
        }
    }
    pub(super) fn sync_animation_clock(&mut self, cx: &mut Context<Self>) {
        let playing = self.editor.workspace() == WorkspaceKind::Animation
            && self
                .editor
                .animation()
                .is_some_and(|animation| animation.playing);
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
                this.request_preview();
                if !this.editor.animation().is_some_and(|a| a.playing) {
                    this.presentation.animation_anchor = None;
                    this.notify_animation(cx);
                    return;
                }
                this.schedule_animation_frame(window, cx);
            });
        });
    }

    pub(crate) fn settle_animation_clock(&mut self) {
        self.settle_animation_clock_at(Instant::now());
    }

    pub(crate) fn settle_animation_clock_at(&mut self, now: Instant) {
        let Some((anchor, time)) = self.presentation.animation_anchor else {
            return;
        };
        let elapsed = now.duration_since(anchor);
        let speed = if self.editor.cursor_physics_active() {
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
    use super::{
        AnimationEvaluated, AnimationIdentity, AnimationWorker, Duration, Instant, WorkspaceKind,
    };
    #[test]
    fn worker_keeps_candidate_work_alive_until_the_edit_ends() -> anyhow::Result<()> {
        use std::sync::atomic::Ordering;
        use zipzi_editor_core::{AnimationPreviewMode, Editor, TimelineCommand, ViewportMetrics};
        let (document, _assets) = crate::headless_tests::document_fixture::animation_document()?;
        let mut editor = Editor::from_document(document);
        editor.register_primary_viewport(
            zipzi_editor_core::ViewportId::new(),
            zipzi_editor_core::ViewportKind::Animation,
        )?;
        editor.set_workspace(WorkspaceKind::Animation)?;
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
    fn worker_cancels_obsolete_recipe_and_delivers_latest_target_after_suspension()
    -> anyhow::Result<()> {
        let (document, _assets) = crate::headless_tests::document_fixture::animation_document()?;
        let mut editor = zipzi_editor_core::Editor::from_document(document);
        editor.register_primary_viewport(
            zipzi_editor_core::ViewportId::new(),
            zipzi_editor_core::ViewportKind::Animation,
        )?;
        editor.set_workspace(WorkspaceKind::Animation)?;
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
