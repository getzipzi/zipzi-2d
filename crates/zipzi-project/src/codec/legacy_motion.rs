//! Pre-Function curve destinations. The same spelling is part of the opaque
//! motion3 content fingerprint, even after the document has been upgraded.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zipzi_core::{
    document::{
        MeshAppearanceChannel, MotionClipView, MotionSegment, MotionTrack, MotionTrackTarget as M,
    },
    function::PropertyKey as K,
};

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Destination {
    Unspecified,
    Model {
        runtime_id: String,
    },
    Parameter {
        parameter_id: String,
    },
    PartOpacity {
        part_id: String,
    },
    Unresolved {
        category: String,
        runtime_id: String,
    },
    MeshAppearance {
        mesh_id: String,
        channel: MeshAppearanceChannel,
    },
}

impl From<Destination> for M {
    fn from(old: Destination) -> Self {
        match old {
            Destination::Unspecified => Self::Unspecified,
            Destination::Model { runtime_id } => Self::model(runtime_id),
            Destination::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category,
                runtime_id,
            },
            Destination::Parameter { parameter_id } => Self::Property {
                key: K::Parameter {
                    parameter: parameter_id,
                },
            },
            Destination::PartOpacity { part_id } => Self::Property {
                key: K::PartOpacity { part: part_id },
            },
            Destination::MeshAppearance { mesh_id, channel } => Self::Property {
                key: K::MeshAppearance {
                    mesh: mesh_id,
                    channel,
                },
            },
        }
    }
}

impl Destination {
    pub(crate) fn fingerprint(target: &M) -> Option<Self> {
        Some(match target {
            M::Unspecified => Self::Unspecified,
            M::Model { runtime_id } => Self::Model {
                runtime_id: runtime_id.clone(),
            },
            M::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category: category.clone(),
                runtime_id: runtime_id.clone(),
            },
            M::Property {
                key: K::ModelOpacity,
            } => Self::Model {
                runtime_id: "Opacity".into(),
            },
            M::Property {
                key: K::Parameter { parameter },
            } => Self::Parameter {
                parameter_id: parameter.clone(),
            },
            M::Property {
                key: K::PartOpacity { part },
            } => Self::PartOpacity {
                part_id: part.clone(),
            },
            M::Property {
                key: K::MeshAppearance { mesh, channel },
            } => Self::MeshAppearance {
                mesh_id: mesh.clone(),
                channel: *channel,
            },
            _ => return None,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Curve<S = MotionSegment> {
    id: String,
    target: Destination,
    initial: zipzi_core::document::MotionKey,
    segments: Vec<S>,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    extensions: std::collections::BTreeMap<String, Value>,
}

impl<S: Into<MotionSegment>> From<Curve<S>> for MotionTrack {
    fn from(c: Curve<S>) -> Self {
        Self {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: c.id,
            target: c.target.into(),
            initial: c.initial,
            segments: std::sync::Arc::new(c.segments.into_iter().map(Into::into).collect()),
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            extensions: c.extensions,
        }
    }
}

#[cfg(test)]
impl From<MotionTrack> for Curve {
    fn from(c: MotionTrack) -> Self {
        Self {
            id: c.id,
            target: Destination::fingerprint(&c.target).expect("representable v48 target"),
            initial: c.initial,
            segments: std::sync::Arc::unwrap_or_clone(c.segments),
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            extensions: c.extensions,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Clip<S = MotionSegment> {
    id: String,
    name: String,
    duration: f32,
    fps: f32,
    looping: bool,
    restricted_beziers: bool,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    track_order: Vec<String>,
    tracks: Vec<Curve<S>>,
    events: zipzi_contract::SharedVec<zipzi_core::document::MotionEvent>,
    extensions: std::collections::BTreeMap<String, Value>,
    meta_extensions: zipzi_core::document::MotionMetadata,
    opaque_source_ids: Option<std::collections::BTreeMap<String, String>>,
    opaque_source_content_hash: Option<String>,
    skeletal: Option<zipzi_core::skeleton::SkeletalMotion>,
}

impl<S: Into<MotionSegment>> From<Clip<S>> for MotionClipView {
    fn from(c: Clip<S>) -> Self {
        let mut order = c.track_order;
        if !order.is_empty() {
            if let Some(s) = &c.skeletal {
                order.extend(s.channels.tracks().map(|t| t.id().to_owned()));
            }
        }
        Self {
            id: c.id,
            name: c.name,
            duration: c.duration,
            fps: c.fps,
            looping: c.looping,
            restricted_beziers: c.restricted_beziers,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            execution_order: Vec::new(),
            track_order: order,
            tracks: c
                .tracks
                .into_iter()
                .map(Into::into)
                .collect::<Vec<_>>()
                .into(),
            events: c.events,
            extensions: c.extensions,
            meta_extensions: c.meta_extensions,
            opaque_source_ids: c.opaque_source_ids,
            opaque_source_content_hash: c.opaque_source_content_hash,
            skeletal: c.skeletal,
        }
    }
}
