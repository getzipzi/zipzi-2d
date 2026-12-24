//! Track order follows SkeletalChannels::tracks. IDs on empty tracks are
//! significant. In particular an allocated draw-order track may have no keys.
use super::*;
use crate::function::{
    Application, Call, Contribution, Curve, CurveSampling, Export, FunctionDef, PropertyKey,
    StepTarget, Target, Timeline, TimelineTarget,
};
use crate::skeleton::{
    AttachmentTrack, ScalarTrack, SkeletalChannels, SkeletalKeyTrack, SkeletalMotion,
};
use crate::SharedVec;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineUse {
    pub call: Call,
    pub application: Application,
    pub definition: Arc<FunctionDef>,
}

impl TimelineUse {
    pub fn export(&self) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: Timeline::OUTPUT.into(),
        }
    }

    fn new(id: &str, function_id: String, target: Target, definition: FunctionDef) -> Self {
        Self {
            call: Call {
                id: id.into(),
                function_id,
                arguments: BTreeMap::from([(Timeline::INPUT.into(), "time".into())]),
                weights: None,
            },
            application: Application {
                weight: None,
                id: id.into(),
                output_id: id.into(),
                target,
            },
            definition: Arc::new(definition),
        }
    }

    pub(super) fn events(
        id: &str,
        events: SharedVec<MotionEvent>,
        previous: Option<&Self>,
    ) -> Option<Self> {
        (!events.is_empty()).then(|| {
            if let Some(old) = previous {
                return Self {
                    definition: Arc::new(FunctionDef::Timeline(Timeline::Events(events))),
                    ..old.clone()
                };
            }
            Self::new(
                "events",
                format!("events/{id}"),
                Target::Timeline {
                    channel: TimelineTarget::Events,
                },
                FunctionDef::Timeline(Timeline::Events(events)),
            )
        })
    }

    fn from_track(track: MotionTrackView<'_>, private_owner: Option<&str>) -> Self {
        use MotionTrackView as V;
        use Timeline as T;
        use TimelineTarget as A;
        let (target, body) = match track {
            V::Scalar(t) => {
                let target = Target::skeletal(t.target.clone(), t.channel);
                let definition = Curve {
                    sampling: CurveSampling::Spine,
                    input_id: Timeline::INPUT.into(),
                    output_id: Timeline::OUTPUT.into(),
                    signature: None,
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
                        .map(|s| MotionSegment::try_from(s).expect("validated scalar interval"))
                        .collect::<Vec<_>>()
                        .into(),
                };
                let id = &t.id;
                let function_id = match private_owner {
                    Some(owner) => format!("curve/{owner}/{id}"),
                    None => format!("curve/{id}"),
                };
                return Self::new(id, function_id, target, FunctionDef::Curve(definition));
            }
            V::Attachment(t) => (
                Target::Property {
                    key: PropertyKey::Selection {
                        member: StepTarget::Attachment {
                            slot: t.slot.clone(),
                        },
                    },
                    contribution: Contribution::Selection,
                },
                T::Attachment(t.keys.clone()),
            ),
            V::DrawOrder(t) => (
                Target::Timeline {
                    channel: A::DrawOrder,
                },
                T::DrawOrder(t.keys.clone()),
            ),
            V::PhysicsReset(key, t) => (
                Target::Timeline {
                    channel: A::PhysicsReset {
                        constraint: key.into(),
                    },
                },
                T::PhysicsReset(t.keys.clone()),
            ),
            V::Sequence(key, t) => (
                Target::Property {
                    key: PropertyKey::Selection {
                        member: StepTarget::Sequence { mesh: key.into() },
                    },
                    contribution: Contribution::Selection,
                },
                T::Sequence(t.keys.clone()),
            ),
            V::Warp(key, t) => (
                Target::Property {
                    key: PropertyKey::WarpPoints {
                        deformer: key.into(),
                    },
                    contribution: Contribution::Offset,
                },
                T::Warp(t.keys.clone()),
            ),
            V::MeshDeform(key, t) => (
                Target::Property {
                    key: PropertyKey::MeshGeometry { mesh: key.into() },
                    contribution: Contribution::Offset,
                },
                T::MeshDeform(t.keys.clone()),
            ),
            V::SourceDeform(key, t) => (
                Target::Timeline {
                    channel: A::SourceDeform {
                        attachment: key.into(),
                    },
                },
                T::SourceDeform(t.keys.clone()),
            ),
            V::Curve(_) => unreachable!("skeletal tracks only"),
        };
        let function_id = match private_owner {
            Some(id) => format!("timeline/{id}/{}", track.id()),
            None => format!("timeline/{}", track.id()),
        };
        Self::new(track.id(), function_id, target, FunctionDef::Timeline(body))
    }
}

/// Build the read-only sampling view with the same key arrays. Also used to
/// check application types and prevent two calls overwriting one map entry.
pub(crate) fn apply_spine_curve(
    channels: &mut SkeletalChannels,
    id: &str,
    target: &Target,
    curve: &Curve,
) -> Result<(), Status> {
    let (target, channel) = target
        .skeletal_channel()
        .ok_or_else(|| Status::error("INCOMPATIBLE_FUNCTION_TARGET", id))?;
    channels.scalars.push(ScalarTrack {
        id: id.into(),
        initial_key_id: curve.initial.id.clone(),
        target: target.clone(),
        channel,
        curve: curve
            .scalar_playback()
            .map_err(|_| Status::error("INVALID_SKELETAL_CLIP", id))?,
    });
    Ok(())
}

pub(crate) fn apply_timeline(
    channels: &mut SkeletalChannels,
    id: &str,
    target: &Target,
    body: &Timeline,
) -> Result<(), Status> {
    use Timeline as T;
    use TimelineTarget as A;
    let duplicate = match (target, body) {
        (
            Target::Property {
                key:
                    PropertyKey::Selection {
                        member: StepTarget::Attachment { slot },
                    },
                contribution: Contribution::Selection,
            },
            T::Attachment(keys),
        ) => {
            channels.attachments.push(AttachmentTrack {
                id: id.into(),
                slot: slot.clone(),
                keys: keys.clone(),
            });
            false
        }
        (
            Target::Timeline {
                channel: A::DrawOrder,
            },
            T::DrawOrder(keys),
        ) if channels.draw_order.id.is_empty() => {
            channels.draw_order = SkeletalKeyTrack {
                id: id.into(),
                keys: keys.clone(),
            };
            false
        }
        (
            Target::Timeline {
                channel: A::PhysicsReset { constraint },
            },
            T::PhysicsReset(keys),
        ) => channels
            .physics_resets
            .insert(
                constraint.clone(),
                SkeletalKeyTrack {
                    id: id.into(),
                    keys: keys.clone(),
                },
            )
            .is_some(),
        (
            Target::Property {
                key:
                    PropertyKey::Selection {
                        member: StepTarget::Sequence { mesh: attachment },
                    },
                contribution: Contribution::Selection,
            },
            T::Sequence(keys),
        ) => channels
            .sequences
            .insert(
                attachment.clone(),
                SkeletalKeyTrack {
                    id: id.into(),
                    keys: keys.clone(),
                },
            )
            .is_some(),
        (
            Target::Property {
                key: PropertyKey::WarpPoints { deformer },
                contribution: Contribution::Offset,
            },
            T::Warp(keys),
        ) => channels
            .warps
            .insert(
                deformer.clone(),
                SkeletalKeyTrack {
                    id: id.into(),
                    keys: keys.clone(),
                },
            )
            .is_some(),
        (
            Target::Property {
                key: PropertyKey::MeshGeometry { mesh },
                contribution: Contribution::Offset,
            },
            T::MeshDeform(keys),
        ) => channels
            .deforms
            .insert(
                mesh.clone(),
                SkeletalKeyTrack {
                    id: id.into(),
                    keys: keys.clone(),
                },
            )
            .is_some(),
        (
            Target::Timeline {
                channel: A::SourceDeform { attachment },
            },
            T::SourceDeform(keys),
        ) => channels
            .source_deforms
            .insert(
                attachment.clone(),
                SkeletalKeyTrack {
                    id: id.into(),
                    keys: keys.clone(),
                },
            )
            .is_some(),
        _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", id)),
    };
    if duplicate {
        return Err(Status::error("BINDING_CONFLICT", id));
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct MotionTimelines {
    pub(super) uses: Vec<TimelineUse>,
    projection: OnceLock<Arc<SkeletalChannels>>,
}

impl PartialEq for MotionTimelines {
    fn eq(&self, other: &Self) -> bool {
        self.uses == other.uses
    }
}

impl MotionTimelines {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &TimelineUse> {
        self.uses.iter()
    }

    pub fn get(&self, id: &str) -> Option<&TimelineUse> {
        self.uses.iter().find(|t| t.application.id == id)
    }

    pub fn channels(&self) -> &Arc<SkeletalChannels> {
        self.projection.get_or_init(|| {
            let mut channels = SkeletalChannels::default();
            for usage in self.iter() {
                let app = &usage.application;
                match usage.definition.as_ref() {
                    FunctionDef::Curve(c) => {
                        apply_spine_curve(&mut channels, &app.id, &app.target, c)
                    }
                    FunctionDef::Timeline(t) => {
                        apply_timeline(&mut channels, &app.id, &app.target, t)
                    }
                    _ => unreachable!("validated motion track"),
                }
                .expect("validated timeline");
            }
            Arc::new(channels)
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkeletalSource {
    pub binding_name: String,
    pub timelines: Arc<MotionTimelines>,
}

impl SkeletalSource {
    pub(super) fn from_motion(
        value: SkeletalMotion,
        private_owner: Option<&str>,
        previous: Option<&Self>,
    ) -> Self {
        let SkeletalMotion {
            binding_name,
            channels,
        } = value;
        let timelines = match previous {
            Some(old)
                if old
                    .timelines
                    .projection
                    .get()
                    .is_some_and(|p| Arc::ptr_eq(p, &channels)) =>
            {
                old.timelines.clone()
            }
            _ => {
                let old: HashMap<_, _> = previous
                    .into_iter()
                    .flat_map(|s| s.timelines.iter())
                    .map(|u| (u.call.id.as_str(), &u.call.function_id))
                    .collect();
                let uses = channels
                    .tracks()
                    .map(|track| {
                        let mut usage = TimelineUse::from_track(track, private_owner);
                        if let Some(id) = old.get(usage.call.id.as_str()) {
                            usage.call.function_id.clone_from(id);
                        }
                        usage
                    })
                    .collect();
                Arc::new(MotionTimelines {
                    uses,
                    projection: OnceLock::new(),
                })
            }
        };
        Self {
            binding_name,
            timelines,
        }
    }

    pub(super) fn project(&self) -> SkeletalMotion {
        SkeletalMotion {
            binding_name: self.binding_name.clone(),
            channels: self.timelines.channels().clone(),
        }
    }
}
