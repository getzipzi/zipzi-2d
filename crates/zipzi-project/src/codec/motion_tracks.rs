//! Native v47 and v48 store every authored track in one tagged array. Playback and
//! authoring keep their typed payloads, including allocated tracks without keys.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};
use zipzi_contract::document::ExpressionAsset as ExpressionPayload;
#[cfg(test)]
use zipzi_contract::document::NumericBinding;
use zipzi_core::{
    document::{ExpressionAsset, MotionClipView, MotionEvent, MotionMetadata},
    skeleton::{
        AttachmentTrack, BoundChannel, Channel, DeformKey, DrawOrderKey, NumericCurve,
        PhysicsResetKey, SequenceKey, SkeletalChannels, SkeletalKeyTrack, SkeletalMotion,
    },
    SharedVec, Status,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MotionWire {
    id: String,
    name: String,
    duration: f32,
    fps: f32,
    looping: bool,
    restricted_beziers: bool,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    track_order: Vec<String>,
    tracks: Vec<TrackWire>,
    events: SharedVec<MotionEvent>,
    extensions: BTreeMap<String, Value>,
    meta_extensions: MotionMetadata,
    opaque_source_ids: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opaque_source_content_hash: Option<String>,
    // A named binding may exist even when the clip has no skeletal keys or tracks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding_name: Option<String>,
}

use zipzi_contract::{
    document::MotionPoint,
    skeleton::{LegacyInterval, MeshInfluenceOffset, MeshVertexOffset},
};

#[derive(Serialize, Deserialize)]
#[serde(remote = "NumericCurve", deny_unknown_fields)]
struct HistoricalCurve {
    initial: MotionPoint,
    #[serde(serialize_with = "write_progress", deserialize_with = "read_progress")]
    segments: Arc<Vec<zipzi_contract::document::MotionSegment>>,
}

// Historical channel and deform-progress records use a point plus a separate
// endpoint ID. Only the file boundary sees this layout.
fn read_progress<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Arc<Vec<zipzi_contract::document::MotionSegment>>, D::Error> {
    Vec::<LegacyInterval>::deserialize(d)?
        .into_iter()
        .map(|s| s.try_into().map_err(serde::de::Error::custom))
        .collect::<Result<Vec<_>, _>>()
        .map(Arc::new)
}
fn write_progress<S: serde::Serializer>(
    segments: &[zipzi_contract::document::MotionSegment],
    s: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = s.serialize_seq(Some(segments.len()))?;
    for seg in segments {
        seq.serialize_element(&LegacyInterval::try_from(seg).map_err(serde::ser::Error::custom)?)?;
    }
    seq.end()
}

#[derive(Clone, Serialize, Deserialize)]
struct Progress(#[serde(with = "HistoricalCurve")] NumericCurve);

#[derive(Serialize, Deserialize)]
#[serde(remote = "DeformKey")]
struct HistoricalDeform {
    #[serde(default)]
    id: String,
    time: f32,
    offset: usize,
    values: SharedVec<f32>,
    #[serde(with = "optional_progress", default)]
    interpolation: Option<NumericCurve>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vertex_offsets: Option<SharedVec<MeshVertexOffset>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    influence_offsets: Option<SharedVec<MeshInfluenceOffset>>,
}

mod optional_progress {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        value: &Option<NumericCurve>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        value.clone().map(Progress).serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Option<NumericCurve>, D::Error> {
        Ok(Option::<Progress>::deserialize(d)?.map(|v| v.0))
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct DeformWire(#[serde(with = "HistoricalDeform")] DeformKey);

impl TargetTrack<DeformWire> {
    fn into_track(self) -> TargetTrack<DeformKey> {
        TargetTrack {
            target: self.target,
            id: self.id,
            keys: self
                .keys
                .into_iter()
                .map(|k| k.0)
                .collect::<Vec<_>>()
                .into(),
        }
    }
    #[cfg(test)]
    fn from_deform(target: &str, track: &SkeletalKeyTrack<DeformKey>) -> Self {
        Self {
            target: target.into(),
            id: track.id.clone(),
            keys: track
                .keys
                .iter()
                .cloned()
                .map(DeformWire)
                .collect::<Vec<_>>()
                .into(),
        }
    }
}

/// v47 and v48 stored the first key ID beside the channel and the
/// remaining IDs on segment records. Keep this spelling at the file boundary.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScalarWire {
    id: String,
    initial_key_id: String,
    target: String,
    channel: Channel,
    #[serde(with = "HistoricalCurve")]
    curve: NumericCurve,
}

impl From<ScalarWire> for BoundChannel {
    fn from(wire: ScalarWire) -> Self {
        Self {
            before_first: Default::default(),
            id: wire.id,
            initial_key_id: wire.initial_key_id,
            target: wire.target,
            channel: wire.channel,
            curve: wire.curve,
        }
    }
}

#[cfg(test)]
impl From<&BoundChannel> for ScalarWire {
    fn from(track: &BoundChannel) -> Self {
        Self {
            id: track.id.clone(),
            initial_key_id: track.initial_key_id.clone(),
            target: track.target.clone(),
            channel: track.channel,
            curve: track.curve.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum TrackWire {
    Curve(super::legacy_motion::Curve),
    Scalar(ScalarWire),
    Attachment(AttachmentTrack),
    DrawOrder(SkeletalKeyTrack<DrawOrderKey>),
    PhysicsReset(TargetTrack<PhysicsResetKey>),
    Sequence(TargetTrack<SequenceKey>),
    MeshDeform(TargetTrack<DeformWire>),
    SourceDeform(TargetTrack<DeformWire>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetTrack<K> {
    id: String,
    target: String,
    keys: SharedVec<K>,
}

impl<K> TargetTrack<K> {
    #[cfg(test)]
    fn new(target: &str, track: &SkeletalKeyTrack<K>) -> Self {
        Self {
            id: track.id.clone(),
            target: target.to_owned(),
            keys: track.keys.clone(),
        }
    }

    fn insert(self, tracks: &mut BTreeMap<String, SkeletalKeyTrack<K>>) -> Result<(), String> {
        if tracks.contains_key(&self.target) {
            return Err(format!("Duplicate motion track for target {}", self.target));
        }
        tracks.insert(
            self.target,
            SkeletalKeyTrack {
                id: self.id,
                keys: self.keys,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
impl From<&MotionClipView> for MotionWire {
    fn from(clip: &MotionClipView) -> Self {
        use zipzi_core::document::MotionTrackView;
        let tracks = clip
            .all_tracks()
            .map(|track| match track {
                MotionTrackView::Numeric(NumericBinding::Motion(t)) => {
                    TrackWire::Curve(t.clone().into())
                }
                MotionTrackView::Numeric(NumericBinding::Rig(t)) => TrackWire::Scalar(t.into()),
                MotionTrackView::Attachment(t) => TrackWire::Attachment(t.clone()),
                MotionTrackView::DrawOrder(t) => TrackWire::DrawOrder(t.clone()),
                MotionTrackView::PhysicsReset(id, t) => {
                    TrackWire::PhysicsReset(TargetTrack::new(id, t))
                }
                MotionTrackView::Sequence(id, t) => TrackWire::Sequence(TargetTrack::new(id, t)),
                MotionTrackView::Warp(..) => unreachable!("v48 has no Warp key type"),
                MotionTrackView::MeshDeform(id, t) => {
                    TrackWire::MeshDeform(TargetTrack::from_deform(id, t))
                }
                MotionTrackView::SourceDeform(id, t) => {
                    TrackWire::SourceDeform(TargetTrack::from_deform(id, t))
                }
            })
            .collect();
        Self {
            id: clip.id.clone(),
            name: clip.name.clone(),
            duration: clip.duration,
            fps: clip.fps,
            looping: clip.looping,
            restricted_beziers: clip.restricted_beziers,
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            track_order: if clip.track_order.is_empty() {
                vec![]
            } else {
                clip.display_tracks()
                    .into_iter()
                    .map(|t| t.id.clone())
                    .collect()
            },
            tracks,
            events: clip.events.clone(),
            extensions: clip.extensions.clone(),
            meta_extensions: clip.meta_extensions.clone(),
            opaque_source_ids: clip.opaque_source_ids.clone(),
            opaque_source_content_hash: clip.opaque_source_content_hash.clone(),
            binding_name: clip.skeletal.as_ref().map(|s| s.binding_name.clone()),
        }
    }
}

impl TryFrom<MotionWire> for MotionClipView {
    type Error = String;

    fn try_from(wire: MotionWire) -> Result<Self, Self::Error> {
        let mut curves = Vec::new();
        let mut channels = SkeletalChannels::default();
        for track in wire.tracks {
            if wire.binding_name.is_none() && !matches!(track, TrackWire::Curve(_)) {
                return Err("Skeletal motion tracks require a binding_name".into());
            }
            match track {
                TrackWire::Curve(t) => curves.push(zipzi_core::document::MotionTrack::from(t)),
                TrackWire::Scalar(t) => channels.scalars.push(t.into()),
                TrackWire::Attachment(t) => channels.attachments.push(t),
                TrackWire::DrawOrder(t) => {
                    if t.id.is_empty() || !channels.draw_order.id.is_empty() {
                        return Err("Draw order requires a unique track with an ID".into());
                    }
                    channels.draw_order = t;
                }
                TrackWire::PhysicsReset(t) => t.insert(&mut channels.physics_resets)?,
                TrackWire::Sequence(t) => t.insert(&mut channels.sequences)?,
                TrackWire::MeshDeform(t) => t.into_track().insert(&mut channels.deforms)?,
                TrackWire::SourceDeform(t) => {
                    t.into_track().insert(&mut channels.source_deforms)?
                }
            }
        }
        let mut display = wire.track_order;
        // Released files ordered ordinary curves only. The remaining rows
        // followed the grouped playback channels regardless of wire position.
        if !display.is_empty() {
            display.extend(channels.tracks().map(|t| t.id().to_owned()));
        }
        Ok(MotionClipView {
            id: wire.id,
            name: wire.name,
            duration: wire.duration,
            fps: wire.fps,
            looping: wire.looping,
            restricted_beziers: wire.restricted_beziers,
            fade_in: wire.fade_in,
            fade_out: wire.fade_out,
            execution_order: Vec::new(),
            track_order: display,
            tracks: curves.into(),
            events: wire.events,
            extensions: wire.extensions,
            meta_extensions: wire.meta_extensions,
            opaque_source_ids: wire.opaque_source_ids,
            opaque_source_content_hash: wire.opaque_source_content_hash,
            skeletal: wire.binding_name.map(|binding_name| SkeletalMotion {
                binding_name,
                channels: Arc::new(channels),
            }),
        })
    }
}

#[cfg(test)]
pub(super) fn encode_expression(expression: &ExpressionAsset) -> Result<ExpressionPayload, Status> {
    expression.encode_payload(|clip| serde_json::to_value(MotionWire::from(clip)).map_err(invalid))
}

pub(super) fn decode_expression(
    payload: ExpressionPayload,
    version: u64,
) -> Result<ExpressionAsset, Status> {
    if version <= 24 {
        return ExpressionAsset::decode_payload(payload, |id, scene| {
            serde_json::from_value::<super::legacy_motion::Clip>(scene)
                .map(Into::into)
                .map_err(|_| Status::error("INVALID_EXPRESSION_SOURCE_SCENE", id))
        });
    }
    ExpressionAsset::decode_payload(payload, |_, scene| {
        let wire: MotionWire = serde_json::from_value(scene).map_err(invalid)?;
        MotionClipView::try_from(wire).map_err(|e| Status::error("INVALID_PROJECT", e))
    })
}

fn invalid(error: serde_json::Error) -> Status {
    Status::error("INVALID_PROJECT", error.to_string())
}
