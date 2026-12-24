//! Motion identity belongs to the instance. Multiple registrations can point
//! at that instance. Playback offsets, active fades and cursors live in the
//! animation host, never here.
use super::*;
use crate::function::{Domain, Driver, Input};
use crate::SharedVec;

#[derive(Debug, Clone, PartialEq)]
pub struct MotionSource {
    pub id: String,
    pub function_id: String,
    pub time: Input,
    pub driver: Driver,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub name: String,
    pub track_order: Vec<String>,
    pub tracks: Arc<MotionTracks>,
    pub event_stream: Option<TrackUse>,
    pub skeletal_binding: Option<String>,
    pub extensions: BTreeMap<String, serde_json::Value>,
    pub meta_extensions: MotionMetadata,
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    pub opaque_source_content_hash: Option<String>,
}

impl MotionSource {
    fn event_keys(&self) -> Option<&SharedVec<MotionEvent>> {
        self.event_stream.as_ref().map(|usage| {
            let crate::function::FunctionDef::Timeline(crate::function::Timeline::Events(events)) =
                usage.definition.as_ref()
            else {
                unreachable!("validated event stream")
            };
            events
        })
    }
    pub fn events(&self) -> &[MotionEvent] {
        self.event_keys().map_or(&[], |v| v.as_slice())
    }
    pub fn preview_events(&self) -> impl Iterator<Item = &MotionEvent> {
        self.events()
            .iter()
            .filter(|event| event.fires_in_motion_preview())
    }
    pub fn fps(&self) -> f32 {
        let Domain::Seconds { fps, .. } = self.time.domain else {
            unreachable!("motion time port")
        };
        fps
    }
    pub fn duration(&self) -> f32 {
        let Domain::Seconds { duration, .. } = self.time.domain else {
            unreachable!("motion time port")
        };
        duration
    }
    pub fn looping(&self) -> bool {
        matches!(self.driver, Driver::Clock { looping: true })
    }
}

impl MotionSource {
    pub(super) fn from_clip(
        clip: MotionClip,
        previous: Option<Arc<Self>>,
        private_owner: Option<&str>,
    ) -> Self {
        MotionSource {
            function_id: previous
                .as_ref()
                .map(|p| p.function_id.clone())
                .unwrap_or_else(|| format!("motion/{}", clip.id)),
            event_stream: TrackUse::events(
                &clip.id,
                clip.events,
                previous.as_ref().and_then(|s| s.event_stream.as_ref()),
            ),
            id: clip.id,
            time: Input {
                id: "time".into(),
                name: previous
                    .as_ref()
                    .map_or_else(|| "Time".into(), |old| old.time.name.clone()),
                domain: Domain::Seconds {
                    duration: clip.duration,
                    fps: clip.fps,
                    restricted_beziers: clip.restricted_beziers,
                },
            },
            driver: Driver::Clock {
                looping: clip.looping,
            },
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            name: clip.name,
            track_order: clip.track_order,
            tracks: {
                let channels = clip.skeletal.as_ref().map(|s| &s.channels);
                match previous.as_ref() {
                    Some(old)
                        if old.skeletal_binding.is_some() == channels.is_some()
                            && old.tracks.unchanged(&clip.tracks, channels) =>
                    {
                        old.tracks.clone()
                    }
                    _ => MotionTracks::from_tracks(
                        clip.tracks,
                        channels.cloned(),
                        private_owner,
                        previous.as_ref().map(|p| p.tracks.as_ref()),
                    ),
                }
            },
            skeletal_binding: clip.skeletal.map(|s| s.binding_name),
            extensions: clip.extensions,
            meta_extensions: clip.meta_extensions,
            opaque_source_ids: clip.opaque_source_ids,
            opaque_source_content_hash: clip.opaque_source_content_hash,
        }
    }
}

impl FunctionPayload for MotionClip {
    type Source = MotionSource;
    type Layout = Option<Arc<MotionSource>>;

    fn into_source(self, previous: Self::Layout) -> Self::Source {
        MotionSource::from_clip(self, previous, None)
    }

    fn project(source: &Self::Source) -> Self {
        let Domain::Seconds {
            duration,
            fps,
            restricted_beziers,
        } = source.time.domain
        else {
            unreachable!("motion time port")
        };
        MotionClip {
            id: source.id.clone(),
            duration,
            fps,
            restricted_beziers,
            looping: source.looping(),
            fade_in: source.fade_in,
            fade_out: source.fade_out,
            name: source.name.clone(),
            track_order: source.track_order.clone(),
            tracks: source.tracks.project(),
            events: source.event_keys().cloned().unwrap_or_default(),
            skeletal: source.skeletal_binding.clone().map(|binding_name| {
                crate::skeleton::SkeletalMotion {
                    binding_name,
                    channels: source.tracks.channels().clone(),
                }
            }),
            extensions: source.extensions.clone(),
            meta_extensions: source.meta_extensions.clone(),
            opaque_source_ids: source.opaque_source_ids.clone(),
            opaque_source_content_hash: source.opaque_source_content_hash.clone(),
        }
    }
}

impl DocumentState {
    pub fn motion_source(&self, id: &str) -> Option<&MotionSource> {
        self.content.motions.get(id)?.source()
    }
    pub fn registered_motion_source(&self, registration: &str) -> Option<&MotionSource> {
        self.motion_source(&self.motion_registration(registration)?.1.clip_id)
    }
}
