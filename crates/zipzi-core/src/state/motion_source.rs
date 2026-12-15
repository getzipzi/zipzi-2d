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
    pub curves: Arc<MotionCurves>,
    pub event_stream: Option<TimelineUse>,
    pub skeletal: Option<SkeletalSource>,
    pub extensions: BTreeMap<String, serde_json::Value>,
    pub meta_extensions: MotionMetadata,
    pub opaque_source_ids: Option<BTreeMap<String, String>>,
    pub opaque_source_content_hash: Option<String>,
}

impl MotionSource {
    fn event_keys(&self) -> Option<&SharedVec<MotionEvent>> {
        self.event_stream.as_ref().map(|usage| {
            let crate::function::Timeline::Events(events) = usage.definition.as_ref() else {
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

impl FunctionPayload for MotionClip {
    type Source = MotionSource;
    type Layout = Option<Arc<MotionSource>>;

    fn into_source(self, previous: Self::Layout) -> Self::Source {
        MotionSource {
            function_id: previous
                .as_ref()
                .map(|p| p.function_id.clone())
                .unwrap_or_else(|| format!("motion/{}", self.id)),
            event_stream: TimelineUse::events(
                &self.id,
                self.events,
                previous.as_ref().and_then(|s| s.event_stream.as_ref()),
            ),
            id: self.id,
            time: Input {
                id: "time".into(),
                name: previous
                    .as_ref()
                    .map_or_else(|| "Time".into(), |old| old.time.name.clone()),
                domain: Domain::Seconds {
                    duration: self.duration,
                    fps: self.fps,
                    restricted_beziers: self.restricted_beziers,
                },
            },
            driver: Driver::Clock {
                looping: self.looping,
            },
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            name: self.name,
            track_order: self.track_order,
            curves: MotionCurves::from_tracks(
                self.tracks,
                previous.as_ref().map(|p| p.curves.clone()),
            ),
            skeletal: self.skeletal.map(|s| {
                SkeletalSource::from_motion(s, previous.as_ref().and_then(|p| p.skeletal.as_ref()))
            }),
            extensions: self.extensions,
            meta_extensions: self.meta_extensions,
            opaque_source_ids: self.opaque_source_ids,
            opaque_source_content_hash: self.opaque_source_content_hash,
        }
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
            tracks: source.curves.project(),
            events: source.event_keys().cloned().unwrap_or_default(),
            skeletal: source.skeletal.as_ref().map(SkeletalSource::project),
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
