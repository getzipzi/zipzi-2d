//! Background sampling of the composed parameter values shown by the viewport.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use zipzi_animation::MotionSnapshot;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{Editor, TimelineChannelId};

pub(super) struct Curve {
    pub channel: TimelineChannelId,
    pub points: Vec<(f32, f32)>,
}

#[derive(PartialEq)]
struct Request {
    document: DocumentId,
    clip: String,
    revision: u64,
    preview_revision: u64,
    generation: u64,
    candidate: Option<TimelineCandidateIdentity>,
    loop_index: u64,
    time: (f32, f32),
    channels: Vec<TimelineChannelId>,
}

struct Job {
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Plot {
    request: Option<Arc<Request>>,
    job: Option<Job>,
    curves: Arc<[Curve]>,
}

impl FunctionEditor {
    #[cfg(test)]
    pub(crate) fn composed_points(&self, channel: &TimelineChannelId) -> Option<&[(f32, f32)]> {
        self.effects
            .curves
            .iter()
            .find(|curve| &curve.channel == channel)
            .map(|curve| curve.points.as_slice())
    }

    pub(super) fn composed_curves(
        &mut self,
        owner: &Entity<EditorView>,
        projection: &Arc<TimelineProjection>,
        state: &TimelineViewState,
        duration: f64,
        cx: &mut Context<Self>,
    ) -> Arc<[Curve]> {
        let editor = &owner.read(cx).editor;
        let Some(request) = request(editor, projection, state, duration) else {
            if self.effects.request.is_some() {
                self.effects = Plot::default();
            }
            return self.effects.curves.clone();
        };
        if self.effects.request.as_deref() == Some(&request) {
            return self.effects.curves.clone();
        }
        let Some(source) = editor.timeline_effects_source() else {
            self.effects = Plot::default();
            return self.effects.curves.clone();
        };
        self.effects.job = None;
        // Retain the current plot during numerical edits to the same view.
        if !self.effects.request.as_ref().is_some_and(|previous| {
            previous.document == request.document
                && previous.clip == request.clip
                && previous.generation == request.generation
                && previous.loop_index == request.loop_index
                && previous.time == request.time
                && previous.channels == request.channels
        }) {
            self.effects.curves = Arc::from([]);
        }
        let request = Arc::new(request);
        self.effects.request = Some(request.clone());
        let work = request.clone();
        let projection = projection.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = cancel.clone();
        let background = cx.background_executor().spawn(async move {
            let (start, end) = work.time;
            let steps = ((end - start) * 60.).ceil().clamp(1., 480.) as usize;
            let times = (0..=steps).map(|i| {
                if i == steps {
                    end
                } else {
                    start + (end - start) * (i as f32 / steps as f32)
                }
            });
            let mut curves: Vec<_> = work
                .channels
                .iter()
                .map(|channel| Curve {
                    channel: channel.clone(),
                    points: Vec::with_capacity(steps + 1),
                })
                .collect();
            source
                .sample(
                    times,
                    || !stopped.load(Ordering::Relaxed),
                    |time, frame| {
                        for curve in &mut curves {
                            if let Some(value) = snapshot_value(frame, &curve.channel) {
                                curve.points.push((time, value));
                            }
                        }
                    },
                )
                .ok()?;
            curves.retain(|curve| {
                curve.points.len() >= 2
                    && curve.points.iter().any(|&(time, value)| {
                        let differs = |track| {
                            projection
                                .raw_value(&curve.channel, track, f64::from(time))
                                .is_ok_and(|raw| (raw - value).abs() > 1e-5)
                        };
                        let tracks = &projection.channel(&curve.channel).unwrap().tracks;
                        if tracks.len() <= 1 {
                            differs(None)
                        } else {
                            tracks.iter().any(|id| differs(Some(id.as_str())))
                        }
                    })
            });
            Some(Arc::<[Curve]>::from(curves))
        });
        let task = cx.spawn(async move |this, cx| {
            let curves = background.await;
            let _ = this.update(cx, |timeline, cx| {
                if timeline
                    .effects
                    .request
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &request))
                {
                    timeline.effects.job = None;
                    timeline.effects.curves = curves.unwrap_or_default();
                    cx.notify();
                }
            });
        });
        self.effects.job = Some(Job {
            cancel,
            _task: task,
        });
        self.effects.curves.clone()
    }
}

fn request(
    editor: &Editor,
    projection: &TimelineProjection,
    state: &TimelineViewState,
    duration: f64,
) -> Option<Request> {
    let animation = editor.animation()?;
    if state.mode != TimelineDisplayMode::Curves
        || animation.preview_mode != AnimationPreviewMode::Result
        || animation.physics_preview.manual
    {
        return None;
    }
    let time = (
        state.time_range.0.max(0.) as f32,
        state.time_range.1.min(duration) as f32,
    );
    if time.0 >= time.1 {
        return None;
    }
    let channels: Vec<_> = axis::channels(projection, state)
        .into_iter()
        .filter_map(|channel| match &channel.id {
            TimelineChannelId::Property(StateProperty::Parameter { .. })
            | TimelineChannelId::Property(StateProperty::MeshAppearance { .. })
            | TimelineChannelId::Property(StateProperty::PartOpacity { .. }) => {
                Some(channel.id.clone())
            }
            TimelineChannelId::Property(StateProperty::ModelOpacity) => Some(channel.id.clone()),
            _ => None,
        })
        .collect();
    if channels.is_empty() {
        return None;
    }
    let doc = editor.document()?;
    Some(Request {
        document: editor.active_id()?,
        clip: projection.clip_id.clone(),
        revision: doc.model_generation(),
        preview_revision: doc.preview_revision(),
        generation: animation.preview_generation,
        candidate: animation.candidate,
        loop_index: animation
            .result_playback_position()
            .map_or(0, |position| position.loop_index),
        time,
        channels,
    })
}

fn snapshot_value(frame: &MotionSnapshot, channel: &TimelineChannelId) -> Option<f32> {
    match channel {
        TimelineChannelId::Property(StateProperty::Parameter { parameter: id }) => {
            frame.parameters.get(id).copied()
        }
        TimelineChannelId::Property(StateProperty::MeshAppearance {
            mesh: mesh_id,
            channel,
        }) => frame
            .mesh_offsets
            .get(mesh_id)
            .map(|v| v[*channel as usize]),
        TimelineChannelId::Property(StateProperty::PartOpacity { part: id }) => {
            frame.part_opacities.get(id).copied()
        }
        TimelineChannelId::Property(StateProperty::ModelOpacity) => Some(frame.model_opacity),
        _ => None,
    }
}
