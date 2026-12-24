//! Direct tracks as seen by authoring clients. Ports, shared definition IDs and
//! local-to-definition key aliases belong to the graph, never to this payload.
use super::{MotionKey, MotionSegment, MotionTrack, MotionTrackView};
use crate::function::{
    BeforeFirst, Contribution, Curve, FunctionDef, PropertyKey, StepTarget, Target, Timeline,
    TimelineTarget,
};
use crate::skeleton::{
    AttachmentKey, DeformKey, DrawOrderKey, PhysicsResetKey, SequenceKey, WarpKey,
};
use crate::SharedVec;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use zipzi_api_derive::{ApiShape, BinaryWire};

/// An application target available to direct motion tracks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ApiShape, BinaryWire)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TrackBinding {
    Unspecified,
    Model {
        runtime_id: String,
    },
    Unresolved {
        category: String,
        runtime_id: String,
    },
    Property {
        key: PropertyKey,
        contribution: Contribution,
    },
    DrawOrder,
    PhysicsReset {
        constraint: String,
    },
    SourceDeform {
        attachment: String,
    },
}

/// Ordered key payload. Numeric intervals include their endpoint and the
/// settings governing the interval from the preceding key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ApiShape, BinaryWire)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TrackContent {
    Numeric {
        before_first: BeforeFirst,
        initial: MotionKey,
        segments: Arc<Vec<MotionSegment>>,
    },
    Attachment {
        keys: Vec<AttachmentKey>,
    },
    DrawOrder {
        keys: SharedVec<DrawOrderKey>,
    },
    PhysicsReset {
        keys: SharedVec<PhysicsResetKey>,
    },
    Sequence {
        keys: SharedVec<SequenceKey>,
    },
    Warp {
        keys: SharedVec<WarpKey>,
    },
    MeshDeform {
        keys: SharedVec<DeformKey>,
    },
    SourceDeform {
        keys: SharedVec<DeformKey>,
    },
}

/// One direct application in execution order. All key IDs are local to this
/// use, including when multiple tracks share their underlying definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ApiShape, BinaryWire)]
#[serde(deny_unknown_fields)]
pub struct TrackData {
    pub id: String,
    pub binding: TrackBinding,
    pub content: TrackContent,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl From<TrackBinding> for Target {
    fn from(value: TrackBinding) -> Self {
        use TrackBinding as B;
        match value {
            B::Unspecified => Self::Unspecified,
            B::Model { runtime_id } => Self::ModelEffect { runtime_id },
            B::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category,
                runtime_id,
            },
            B::Property { key, contribution } => Self::Property { key, contribution },
            B::DrawOrder => Self::Timeline {
                channel: TimelineTarget::DrawOrder,
            },
            B::PhysicsReset { constraint } => Self::Timeline {
                channel: TimelineTarget::PhysicsReset { constraint },
            },
            B::SourceDeform { attachment } => Self::Timeline {
                channel: TimelineTarget::SourceDeform { attachment },
            },
        }
    }
}

impl TryFrom<Target> for TrackBinding {
    type Error = ();
    fn try_from(value: Target) -> Result<Self, ()> {
        Ok(match value {
            Target::Unspecified => Self::Unspecified,
            Target::ModelEffect { runtime_id } => Self::Model { runtime_id },
            Target::Unresolved {
                category,
                runtime_id,
            } => Self::Unresolved {
                category,
                runtime_id,
            },
            Target::Property { key, contribution } => Self::Property { key, contribution },
            Target::Timeline {
                channel: TimelineTarget::DrawOrder,
            } => Self::DrawOrder,
            Target::Timeline {
                channel: TimelineTarget::PhysicsReset { constraint },
            } => Self::PhysicsReset { constraint },
            Target::Timeline {
                channel: TimelineTarget::SourceDeform { attachment },
            } => Self::SourceDeform { attachment },
            _ => return Err(()),
        })
    }
}

impl TrackContent {
    pub fn key_count(&self) -> usize {
        match self {
            Self::Numeric { segments, .. } => segments.len() + 1,
            Self::Attachment { keys } => keys.len(),
            Self::DrawOrder { keys } => keys.len(),
            Self::PhysicsReset { keys } => keys.len(),
            Self::Sequence { keys } => keys.len(),
            Self::Warp { keys } => keys.len(),
            Self::MeshDeform { keys } | Self::SourceDeform { keys } => keys.len(),
        }
    }

    /// Keep graph-specific ports and units when a definition is edited.
    pub fn into_definition(self, previous: Option<&Curve>) -> FunctionDef {
        FunctionDef::Timeline(match self {
            Self::Numeric {
                before_first,
                initial,
                segments,
            } => {
                return FunctionDef::Curve(Curve {
                    before_first,
                    initial,
                    segments,
                    signature: previous.and_then(|c| c.signature),
                    input_id: previous
                        .map_or_else(|| Timeline::INPUT.into(), |c| c.input_id.clone()),
                    output_id: previous
                        .map_or_else(|| Timeline::OUTPUT.into(), |c| c.output_id.clone()),
                })
            }
            Self::Attachment { keys } => Timeline::Attachment(keys),
            Self::DrawOrder { keys } => Timeline::DrawOrder(keys),
            Self::PhysicsReset { keys } => Timeline::PhysicsReset(keys),
            Self::Sequence { keys } => Timeline::Sequence(keys),
            Self::Warp { keys } => Timeline::Warp(keys),
            Self::MeshDeform { keys } => Timeline::MeshDeform(keys),
            Self::SourceDeform { keys } => Timeline::SourceDeform(keys),
        })
    }
}

impl TrackContent {
    /// Numeric pages count intervals and repeat the left boundary. A single
    /// key or allocated empty timeline still needs one page position.
    pub fn page_units(definition: &FunctionDef) -> Option<usize> {
        let count = match definition {
            FunctionDef::Curve(c) => c.segments.len(),
            FunctionDef::Timeline(t) => match t {
                Timeline::Attachment(keys) => keys.len(),
                Timeline::DrawOrder(keys) => keys.len(),
                Timeline::PhysicsReset(keys) => keys.len(),
                Timeline::Sequence(keys) => keys.len(),
                Timeline::Warp(keys) => keys.len(),
                Timeline::MeshDeform(keys) => keys.len(),
                Timeline::SourceDeform(keys) => keys.len(),

                Timeline::Events(_) => return None,
            },
            _ => return None,
        };
        Some(count.max(1))
    }

    pub fn from_page(definition: &FunctionDef, offset: usize, limit: usize) -> Option<Self> {
        let count = Self::page_units(definition)?;
        if offset >= count || limit == 0 {
            return None;
        }
        let end = offset.saturating_add(limit).min(count);
        macro_rules! page {
            ($keys:expr) => {
                if offset == 0 && end == count {
                    $keys.clone()
                } else {
                    $keys[offset..end].to_vec().into()
                }
            };
        }
        Some(match definition {
            FunctionDef::Curve(c) => Self::Numeric {
                before_first: c.before_first,
                initial: if offset == 0 {
                    c.initial.clone()
                } else {
                    c.segments[offset - 1].end.clone()
                },
                segments: page!(c.segments),
            },
            FunctionDef::Timeline(t) => match t {
                Timeline::Attachment(keys) => Self::Attachment { keys: page!(keys) },
                Timeline::DrawOrder(keys) => Self::DrawOrder { keys: page!(keys) },
                Timeline::PhysicsReset(keys) => Self::PhysicsReset { keys: page!(keys) },
                Timeline::Sequence(keys) => Self::Sequence { keys: page!(keys) },
                Timeline::Warp(keys) => Self::Warp { keys: page!(keys) },
                Timeline::MeshDeform(keys) => Self::MeshDeform { keys: page!(keys) },
                Timeline::SourceDeform(keys) => Self::SourceDeform { keys: page!(keys) },

                Timeline::Events(_) => return None,
            },
            _ => return None,
        })
    }
}

impl From<MotionTrack> for TrackData {
    fn from(track: MotionTrack) -> Self {
        Self {
            id: track.id,
            binding: Target::from_motion(track.target)
                .try_into()
                .expect("direct target"),
            content: TrackContent::Numeric {
                before_first: BeforeFirst::Evaluate,
                initial: track.initial,
                segments: track.segments,
            },
            fade_in: track.fade_in,
            fade_out: track.fade_out,
            extensions: track.extensions,
        }
    }
}

impl TryFrom<MotionTrackView<'_>> for TrackData {
    type Error = &'static str;
    fn try_from(track: MotionTrackView<'_>) -> Result<Self, Self::Error> {
        use MotionTrackView as V;
        use TrackContent as T;

        let (target, body) = match track {
            V::Scalar(t) => {
                let target = Target::skeletal(t.target.clone(), t.channel);
                (
                    TrackBinding::try_from(target).expect("skeletal property"),
                    TrackContent::Numeric {
                        before_first: BeforeFirst::Inactive,
                        initial: MotionKey {
                            id: t.initial_key_id.clone(),
                            time: t.curve.initial.time,
                            value: t.curve.initial.value,
                        },
                        segments: t
                            .curve
                            .segments
                            .iter()
                            .cloned()
                            .map(MotionSegment::try_from)
                            .collect::<Result<Vec<_>, _>>()?
                            .into(),
                    },
                )
            }
            V::Attachment(t) => (
                TrackBinding::Property {
                    key: PropertyKey::Selection {
                        member: StepTarget::Attachment {
                            slot: t.slot.clone(),
                        },
                    },
                    contribution: Contribution::Selection,
                },
                T::Attachment {
                    keys: t.keys.clone(),
                },
            ),
            V::DrawOrder(t) => (
                TrackBinding::DrawOrder,
                T::DrawOrder {
                    keys: t.keys.clone(),
                },
            ),
            V::PhysicsReset(key, t) => (
                TrackBinding::PhysicsReset {
                    constraint: key.into(),
                },
                T::PhysicsReset {
                    keys: t.keys.clone(),
                },
            ),
            V::Sequence(key, t) => (
                TrackBinding::Property {
                    key: PropertyKey::Selection {
                        member: StepTarget::Sequence { mesh: key.into() },
                    },
                    contribution: Contribution::Selection,
                },
                T::Sequence {
                    keys: t.keys.clone(),
                },
            ),
            V::Warp(key, t) => (
                TrackBinding::Property {
                    key: PropertyKey::WarpPoints {
                        deformer: key.into(),
                    },
                    contribution: Contribution::Offset,
                },
                T::Warp {
                    keys: t.keys.clone(),
                },
            ),
            V::MeshDeform(key, t) => (
                TrackBinding::Property {
                    key: PropertyKey::MeshGeometry { mesh: key.into() },
                    contribution: Contribution::Offset,
                },
                T::MeshDeform {
                    keys: t.keys.clone(),
                },
            ),
            V::SourceDeform(key, t) => (
                TrackBinding::SourceDeform {
                    attachment: key.into(),
                },
                T::SourceDeform {
                    keys: t.keys.clone(),
                },
            ),
            V::Curve(t) => return Ok(t.clone().into()),
        };

        Ok(Self {
            id: track.id().into(),
            binding: target,
            content: body,
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{MotionCurve, MotionPoint};

    #[test]
    fn numeric_pages_keep_the_raw_intervals_and_the_repeated_boundary() {
        let key = |id: &str, time: f32| MotionKey {
            id: id.into(),
            time,
            value: time,
        };
        let a = MotionPoint {
            time: 0.9,
            value: 0.25,
        };
        let b = MotionPoint {
            time: 0.1,
            value: 0.75,
        };
        let body = TrackContent::Numeric {
            before_first: BeforeFirst::Inactive,
            initial: key("left", 0.),
            segments: Arc::new(vec![
                MotionSegment::new(
                    key("middle", 1.),
                    MotionCurve::Bezier {
                        control1: a,
                        control2: b,
                        preset: None,
                    },
                ),
                MotionSegment::new(
                    key("right", 1.),
                    MotionCurve::Sampled {
                        interior: vec![a, b],
                        stepped: true,
                    },
                ),
            ]),
        };
        let def = body.clone().into_definition(None);
        assert_eq!(
            TrackContent::from_page(&def, 0, usize::MAX),
            Some(body.clone())
        );
        let TrackContent::Numeric { segments, .. } = body else {
            unreachable!()
        };
        for i in 0..2 {
            let page = TrackContent::from_page(&def, i, 1).unwrap();
            assert_eq!(page.key_count(), 2);
            let TrackContent::Numeric {
                initial,
                segments: page,
                ..
            } = page
            else {
                unreachable!()
            };
            assert_eq!(
                initial,
                if i == 0 {
                    key("left", 0.)
                } else {
                    segments[i - 1].end.clone()
                }
            );
            assert_eq!(page[..], segments[i..=i]);
        }
        assert!(TrackContent::from_page(&def, 2, 1).is_none());
        assert!(TrackContent::from_page(&def, 0, 0).is_none());
    }

    #[test]
    fn allocated_empty_tracks_have_a_page_and_events_do_not() {
        for body in [
            TrackContent::Attachment { keys: vec![] },
            TrackContent::DrawOrder {
                keys: Default::default(),
            },
            TrackContent::PhysicsReset {
                keys: Default::default(),
            },
            TrackContent::Sequence {
                keys: Default::default(),
            },
            TrackContent::Warp {
                keys: Default::default(),
            },
            TrackContent::MeshDeform {
                keys: Default::default(),
            },
            TrackContent::SourceDeform {
                keys: Default::default(),
            },
        ] {
            let def = body.clone().into_definition(None);
            assert_eq!(TrackContent::page_units(&def), Some(1));
            assert_eq!(TrackContent::from_page(&def, 0, 1), Some(body));
            assert_eq!(TrackContent::from_page(&def, 1, 1), None);
        }
        let stream = FunctionDef::Timeline(Timeline::Events(Default::default()));
        assert_eq!(TrackContent::page_units(&stream), None);
        assert!(TrackContent::from_page(&stream, 0, 1).is_none());
    }
}
