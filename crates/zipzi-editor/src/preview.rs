//! Immutable preview frames, coalesced independently for each viewport.
use crate::worker_queue::{Coalesced, MailboxReceiver, mailbox};
use gpui_kit::frame_trace;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex},
};
#[cfg(test)]
use zipzi_editor_core::SceneSnapshot;
use zipzi_editor_core::{DocumentId, ViewportBinding, ViewportId, ViewportScene};
impl Request {
    fn input(&self) -> zipzi_editor_render::SceneInput<'_> {
        use zipzi_editor_render::SceneInput;
        match &self.scene {
            ViewportScene::Full(scene) => SceneInput::Full(scene),
            ViewportScene::Playback { frame, textures } => {
                SceneInput::Playback(zipzi_editor_core::PlaybackFrame {
                    view: frame.view(),
                    textures,
                })
            }
        }
    }
}
#[cfg(target_os = "macos")]
mod metal;
#[cfg(target_os = "macos")]
pub use metal::*;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

#[derive(Clone, Copy)]
pub struct Target {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone)]
pub struct Presented {
    pub image: Image,
    pub canvas: zipzi_editor_core::CanvasFrame,
}

pub struct Request {
    pub binding: ViewportBinding,
    pub trace_id: u64,
    pub revision: u64,
    pub canvas: Option<zipzi_editor_core::CanvasFrame>,
    pub animation: Option<crate::animation::Presentation>,
    pub transform: zipzi_editor_core::ViewportTransform,
    pub scene: ViewportScene,
    pub target: Target,
}

pub struct Frame {
    pub binding: Option<ViewportBinding>,
    pub trace_id: u64,
    pub revision: u64,
    pub canvas: Option<zipzi_editor_core::CanvasFrame>,
    pub animation: Option<crate::animation::Presentation>,
    pub stats: (u64, u64, u64),
    pub image: Result<Image, String>,
}
type Connection = (
    RequestSender,
    MailboxReceiver<Option<ViewportId>, Frame>,
    Option<Device>,
);

#[derive(Default)]
struct Inbox {
    pending: Coalesced<ViewportId, QueuedRequest>,
    retain_documents: Option<HashSet<DocumentId>>,
    // A UI submission, cancellation or rebind revokes outstanding background
    // producers before they can replace newer pending work.
    producers: HashMap<ViewportId, (ViewportBinding, Arc<()>)>,
    next_ticket: u64,
    in_flight: Option<(ViewportBinding, u64)>,
    closed: bool,
}
struct QueuedRequest {
    request: Request,
    ticket: u64,
}
enum PreviewWork {
    Render(QueuedRequest),
    Retain(HashSet<DocumentId>),
}
impl Inbox {
    fn has_work(&self) -> bool {
        !self.pending.is_empty() || self.retain_documents.is_some()
    }
    fn pop_work(&mut self) -> Option<PreviewWork> {
        if let Some(live) = self.retain_documents.take() {
            return Some(PreviewWork::Retain(live));
        }
        let next = self.pending.pop()?;
        self.in_flight = Some((next.request.binding, next.ticket));
        Some(PreviewWork::Render(next))
    }
    /// A newer pending request keeps its FIFO position. If the old request still
    /// has a valid ticket, retry it after the other viewports waiting for a slot.
    fn requeue_after_backpressure(&mut self, queued: QueuedRequest) {
        let binding = queued.request.binding;
        if self.in_flight.take() != Some((binding, queued.ticket)) || self.closed {
            frame_trace::emit(queued.request.trace_id, "cancelled", &[]);
        } else if self.pending.contains(binding.viewport) {
            frame_trace::emit(queued.request.trace_id, "coalesced", &[]);
        } else {
            self.pending.insert(binding.viewport, queued);
        }
    }
}

trait PreviewBackend {
    type Completion;

    fn render(&mut self, request: &Request) -> anyhow::Result<Option<(Image, Self::Completion)>>;
    fn stats(&self) -> (u64, u64, u64);
    fn retain_cached_textures(&mut self, keys: &HashSet<String>);
    fn poll(&self) {}
    fn complete(&mut self, _completion: Self::Completion, _trace_id: u64) {}
    fn published(&self, trace_id: u64, _image: &Image) {
        frame_trace::emit(trace_id, "published", &[]);
    }
}

fn start_worker<B: PreviewBackend>(
    name: &str,
    device: Device,
    make_backend: impl FnOnce() -> anyhow::Result<B> + Send + 'static,
) -> anyhow::Result<Connection> {
    let shared = Arc::new((Mutex::new(Inbox::default()), Condvar::new()));
    let requests = RequestSender {
        shared: shared.clone(),
    };
    let (frames, receiver) = mailbox();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut backend = match make_backend() {
                Ok(backend) => backend,
                Err(error) => {
                    eprintln!("Editor preview initialization failed: {error:#}");
                    let _ = frames.send(
                        None,
                        Frame {
                            binding: None,
                            trace_id: 0,
                            revision: 0,
                            canvas: None,
                            animation: None,
                            stats: (0, 0, 0),
                            image: Err(error.to_string()),
                        },
                    );
                    return;
                }
            };
            let (lock, ready) = &*shared;
            let mut cache_owners = PreviewCacheOwners::default();
            loop {
                let work = {
                    let mut inbox = lock.lock().unwrap();
                    while !inbox.has_work() && !inbox.closed {
                        inbox = ready.wait(inbox).unwrap();
                    }
                    if inbox.closed {
                        break;
                    }
                    inbox.pop_work().unwrap()
                };
                let queued = match work {
                    PreviewWork::Retain(live) => {
                        backend.retain_cached_textures(&cache_owners.retain(&live));
                        continue;
                    }
                    PreviewWork::Render(queued) => queued,
                };
                let (image, completion) = match backend.render(&queued.request) {
                    Ok(Some((image, completion))) => (Ok(image), Some(completion)),
                    Ok(None) => {
                        let mut inbox = lock.lock().unwrap();
                        if inbox.closed {
                            break;
                        }
                        inbox.requeue_after_backpressure(queued);
                        drop(
                            ready
                                .wait_timeout(inbox, std::time::Duration::from_millis(2))
                                .unwrap(),
                        );
                        backend.poll();
                        continue;
                    }
                    Err(error) => {
                        eprintln!("Editor preview render failed: {error:#}");
                        (Err(error.to_string()), None)
                    }
                };
                let QueuedRequest { request, ticket } = queued;
                cache_owners.note(&request);
                let trace_id = request.trace_id;
                let receiver_alive = {
                    let mut inbox = lock.lock().unwrap();
                    if inbox.in_flight.take() == Some((request.binding, ticket)) && !inbox.closed {
                        match &image {
                            Ok(image) => backend.published(trace_id, image),
                            Err(_) => frame_trace::emit(trace_id, "render_error", &[]),
                        }
                        let sent = frames
                            .send_with_replaced(
                                Some(request.binding.viewport),
                                Frame {
                                    binding: Some(request.binding),
                                    trace_id,
                                    revision: request.revision,
                                    canvas: request.canvas,
                                    animation: request.animation,
                                    stats: backend.stats(),
                                    image,
                                },
                                |old| {
                                    frame_trace::emit(
                                        old.trace_id,
                                        "delivery_coalesced",
                                        &[("replaced_by", trace_id)],
                                    )
                                },
                            )
                            .is_ok();
                        if sent {
                            frame_trace::emit(trace_id, "delivery_sent", &[]);
                        }
                        sent
                    } else {
                        frame_trace::emit(trace_id, "cancelled", &[]);
                        !inbox.closed
                    }
                };
                // Same-queue backends can publish first, then bound their in-flight work here.
                if let Some(completion) = completion {
                    backend.complete(completion, trace_id);
                }
                if !receiver_alive {
                    break;
                }
            }
        })?;
    Ok((requests, receiver, Some(device)))
}
#[derive(Default)]
struct PreviewCacheOwners(HashMap<(DocumentId, ViewportId), HashSet<String>>);
impl PreviewCacheOwners {
    fn note(&mut self, request: &Request) {
        self.0.insert(
            (request.binding.document, request.binding.viewport),
            request
                .input()
                .textures()
                .iter()
                .map(zipzi_editor_render::scene_texture_key)
                .collect(),
        );
    }
    fn retain(&mut self, live: &HashSet<DocumentId>) -> HashSet<String> {
        self.0.retain(|(id, _), _| live.contains(id));
        self.0
            .values()
            .flat_map(|keys| keys.iter().cloned())
            .collect()
    }
}
pub struct RequestSender {
    shared: Arc<(Mutex<Inbox>, Condvar)>,
}
pub(crate) struct PreviewProducer {
    shared: std::sync::Weak<(Mutex<Inbox>, Condvar)>,
    epoch: Arc<()>,
    binding: ViewportBinding,
}
impl PreviewProducer {
    pub(crate) fn submit(self, request: Request) -> bool {
        let Some(shared) = self.shared.upgrade() else {
            return false;
        };
        let (lock, ready) = &*shared;
        let Ok(mut inbox) = lock.lock() else {
            return false;
        };
        if inbox.closed
            || request.binding != self.binding
            || !inbox
                .producers
                .get(&self.binding.viewport)
                .is_some_and(|(b, epoch)| *b == self.binding && Arc::ptr_eq(epoch, &self.epoch))
        {
            return false;
        }
        inbox.enqueue(request, ready);
        true
    }
}
impl RequestSender {
    pub(crate) fn producer(&self, binding: ViewportBinding) -> Option<PreviewProducer> {
        let mut inbox = self.shared.0.lock().ok()?;
        if inbox.closed {
            return None;
        }
        let entry = inbox
            .producers
            .entry(binding.viewport)
            .or_insert_with(|| (binding, Arc::new(())));
        if entry.0 != binding {
            *entry = (binding, Arc::new(()));
        }
        Some(PreviewProducer {
            shared: Arc::downgrade(&self.shared),
            epoch: entry.1.clone(),
            binding,
        })
    }
    /// Hold work without a worker so UI tests can deliver frames deterministically.
    #[cfg(test)]
    pub(crate) fn deferred() -> Self {
        Self {
            shared: Arc::new((Mutex::new(Inbox::default()), Condvar::new())),
        }
    }
    #[cfg(test)]
    pub(crate) fn take_pending(&self) -> Option<Request> {
        self.shared
            .0
            .lock()
            .unwrap()
            .pending
            .pop()
            .map(|queued| queued.request)
    }
    pub fn cancel(&self, viewport: ViewportId) {
        if let Ok(mut inbox) = self.shared.0.lock() {
            inbox.producers.remove(&viewport);
            if inbox
                .in_flight
                .is_some_and(|(binding, _)| binding.viewport == viewport)
            {
                inbox.in_flight = None;
            }
            if let Some(old) = inbox.pending.remove(viewport) {
                frame_trace::emit(old.request.trace_id, "cancelled", &[]);
            }
        }
    }
    pub fn retain_documents(&self, live: HashSet<DocumentId>) {
        let (lock, ready) = &*self.shared;
        if let Ok(mut inbox) = lock.lock() {
            if inbox
                .in_flight
                .is_some_and(|(binding, _)| !live.contains(&binding.document))
            {
                inbox.in_flight = None;
            }
            inbox
                .producers
                .retain(|_, (binding, _)| live.contains(&binding.document));
            let mut pending = Vec::new();
            while let Some(request) = inbox.pending.pop() {
                if live.contains(&request.request.binding.document) {
                    pending.push(request);
                } else {
                    frame_trace::emit(request.request.trace_id, "cancelled", &[]);
                }
            }
            for request in pending {
                inbox
                    .pending
                    .insert(request.request.binding.viewport, request);
            }
            inbox.retain_documents = Some(live);
            ready.notify_one();
        }
    }
    pub fn send(&self, request: Request) -> Result<(), ()> {
        let (lock, ready) = &*self.shared;
        let mut inbox = lock.lock().map_err(|_| ())?;
        if inbox.closed {
            return Err(());
        }
        inbox.producers.remove(&request.binding.viewport);
        inbox.enqueue(request, ready);
        Ok(())
    }
}
impl Inbox {
    fn enqueue(&mut self, request: Request, ready: &Condvar) {
        let trace_id = request.trace_id;
        let viewport = request.binding.viewport;
        self.next_ticket += 1;
        let queued = QueuedRequest {
            request,
            ticket: self.next_ticket,
        };
        if let Some(old) = self.pending.insert(viewport, queued) {
            frame_trace::emit(old.request.trace_id, "coalesced", &[]);
        }
        frame_trace::emit(trace_id, "enqueued", &[]);
        ready.notify_one();
    }
}
impl Drop for RequestSender {
    fn drop(&mut self) {
        let (lock, ready) = &*self.shared;
        if let Ok(mut inbox) = lock.lock() {
            inbox.closed = true;
            while let Some(old) = inbox.pending.pop() {
                frame_trace::emit(old.request.trace_id, "cancelled", &[]);
            }
            ready.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(document: DocumentId, viewport: ViewportId) -> Request {
        let frame: Arc<zipzi_core::DrawableFrame> = Arc::default();
        Request {
            binding: ViewportBinding {
                viewport,
                kind: zipzi_editor_core::ViewportKind::Modeling,
                document,
                generation: 0,
            },
            trace_id: 0,
            revision: 0,
            canvas: None,
            animation: None,
            transform: zipzi_editor_core::ViewportTransform::new(
                zipzi_editor_core::ViewportMetrics {
                    width: 1.,
                    height: 1.,
                    scale_factor: 1.,
                },
                zipzi_editor_core::ViewState::default(),
            )
            .unwrap(),
            scene: ViewportScene::Full(SceneSnapshot {
                model_opacity: 1.,
                runtime_frame: frame.clone(),
                viewport_frame: frame,
                onion: None,
                modeling_rig_pose: None,
                textures: Arc::from([]),
            }),
            target: Target {
                width: 1,
                height: 1,
            },
        }
    }

    fn dequeue(sender: &RequestSender) -> QueuedRequest {
        let Some(PreviewWork::Render(request)) = sender.shared.0.lock().unwrap().pop_work() else {
            panic!("expected pending preview request");
        };
        request
    }

    #[test]
    fn direct_producer_cannot_displace_newer_ui_work_or_survive_cancellation() {
        let sender = RequestSender::deferred();
        let doc = zipzi_editor_core::Editor::new()
            .unwrap()
            .active_id()
            .unwrap();
        let view = ViewportId::new();
        let binding = request(doc, view).binding;
        let producer = || sender.producer(binding).unwrap();
        let first = producer();
        let second = producer();
        assert!(first.submit(request(doc, view)));
        assert!(second.submit(request(doc, view)));
        assert!(sender.take_pending().is_some());
        let late = producer();
        let mut newer = request(doc, view);
        newer.revision = 55;
        sender.send(newer).unwrap();
        assert!(!late.submit(request(doc, view)));
        assert_eq!(sender.take_pending().unwrap().revision, 55);
        let late = producer();
        sender.cancel(view);
        assert!(!late.submit(request(doc, view)));
        let late = producer();
        sender.retain_documents(HashSet::new());
        assert!(!late.submit(request(doc, view)));
        let late = producer();
        drop(sender);
        assert!(!late.submit(request(doc, view)));
    }

    #[test]
    fn backpressured_closed_document_does_not_return_after_retention() {
        let mut editor = zipzi_editor_core::Editor::new().unwrap();
        let closed = editor.active_id().unwrap();
        let live = editor.new_document().unwrap();
        let viewport = ViewportId::new();
        let sender = RequestSender::deferred();
        sender.send(request(closed, viewport)).unwrap();
        let in_flight = dequeue(&sender);
        sender.retain_documents(HashSet::from([live]));

        let mut inbox = sender.shared.0.lock().unwrap();
        assert!(matches!(inbox.pop_work(), Some(PreviewWork::Retain(_))));
        inbox.requeue_after_backpressure(in_flight);
        assert!(inbox.pop_work().is_none());
    }

    #[test]
    fn backpressure_keeps_a_request_sent_after_retention() {
        let mut editor = zipzi_editor_core::Editor::new().unwrap();
        let closed = editor.active_id().unwrap();
        let viewport = ViewportId::new();
        let sender = RequestSender::deferred();
        sender.send(request(closed, viewport)).unwrap();
        let in_flight = dequeue(&sender);
        assert!(editor.close_document(closed, false).unwrap());
        sender.retain_documents(HashSet::new());
        let opened_later = editor.new_document().unwrap();
        sender.send(request(opened_later, viewport)).unwrap();

        let mut inbox = sender.shared.0.lock().unwrap();
        inbox.requeue_after_backpressure(in_flight);
        assert!(matches!(inbox.pop_work(), Some(PreviewWork::Retain(_))));
        assert!(
            matches!(inbox.pop_work(), Some(PreviewWork::Render(next)) if next.request.binding.document == opened_later)
        );
    }

    #[test]
    fn backpressure_cancellation_preserves_new_requests_and_fifo_order() {
        let editor = zipzi_editor_core::Editor::new().unwrap();
        let document = editor.active_id().unwrap();
        let hidden = ViewportId::new();
        let visible = ViewportId::new();
        let sender = RequestSender::deferred();
        sender.send(request(document, hidden)).unwrap();
        let stale = dequeue(&sender);
        sender.cancel(hidden);
        sender.send(request(document, visible)).unwrap();
        {
            let mut inbox = sender.shared.0.lock().unwrap();
            inbox.requeue_after_backpressure(stale);
            assert!(
                matches!(inbox.pop_work(), Some(PreviewWork::Render(next)) if next.request.binding.viewport == visible)
            );
            assert!(inbox.pop_work().is_none());
        }

        sender.send(request(document, hidden)).unwrap();
        let stale = dequeue(&sender);
        sender.cancel(hidden);
        let mut reopened = request(document, hidden);
        reopened.revision = 1;
        sender.send(reopened).unwrap();
        sender.send(request(document, visible)).unwrap();
        sender
            .shared
            .0
            .lock()
            .unwrap()
            .requeue_after_backpressure(stale);
        assert_eq!(dequeue(&sender).request.revision, 1);
        assert_eq!(dequeue(&sender).request.binding.viewport, visible);
    }

    #[test]
    fn closing_a_document_keeps_only_textures_used_by_other_documents() {
        let mut editor = zipzi_editor_core::Editor::new().unwrap();
        let first = editor.active_id().unwrap();
        let second = editor.new_document().unwrap();
        let mut owners = PreviewCacheOwners::default();
        owners.0.insert(
            (first, ViewportId::new()),
            HashSet::from(["first".into(), "shared".into()]),
        );
        owners.0.insert(
            (second, ViewportId::new()),
            HashSet::from(["second".into(), "shared".into()]),
        );
        assert_eq!(
            owners.retain(&HashSet::from([second])),
            HashSet::from(["second".into(), "shared".into()])
        );
        assert!(owners.retain(&HashSet::new()).is_empty());
    }
}
