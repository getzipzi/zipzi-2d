//! Project direct uses into sampling channels. IDs on empty tracks are
//! significant. In particular an allocated draw-order track may have no keys.
use super::*;
use crate::function::{
    Application, Call, Contribution, Curve, FunctionDef, PropertyKey, StepTarget, Target, Timeline,
    TimelineTarget,
};
use crate::skeleton::{AttachmentTrack, BoundChannel, SkeletalChannels, SkeletalKeyTrack};
use crate::SharedVec;

impl TrackUse {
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
            key_aliases: Default::default(),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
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
}

/// Build the read-only sampling view with the same key arrays. Also used to
/// check application types and prevent two calls overwriting one map entry.
pub(crate) fn bind_channel_curve(
    channels: &mut SkeletalChannels,
    id: &str,
    target: &Target,
    curve: &Curve,
) -> Result<(), Status> {
    let (target, channel) = target
        .skeletal_channel()
        .ok_or_else(|| Status::error("INCOMPATIBLE_FUNCTION_TARGET", id))?;
    channels.scalars.push(BoundChannel {
        before_first: curve.before_first,
        id: id.into(),
        initial_key_id: curve.initial.id.clone(),
        target: target.clone(),
        channel,
        curve: curve
            .channel_curve()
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

impl MotionTracks {
    pub fn channels(&self) -> &Arc<SkeletalChannels> {
        self.try_channels().expect("validated timeline")
    }

    pub(super) fn try_channels(&self) -> Result<&Arc<SkeletalChannels>, Status> {
        if let Some(channels) = self.channels.get() {
            return Ok(channels);
        }
        let mut channels = SkeletalChannels::default();
        for usage in self.iter().filter(|u| !u.is_motion_channel()) {
            let app = &usage.application;
            match usage.definition.as_ref() {
                FunctionDef::Curve(c) => {
                    bind_channel_curve(&mut channels, &app.id, &app.target, c)?;
                    if !usage.key_aliases.is_empty() {
                        let track = channels.scalars.last_mut().unwrap();
                        track.initial_key_id = usage.local_key(&c.initial.id).to_owned();
                        for segment in Arc::make_mut(&mut track.curve.segments) {
                            if let Some(alias) = usage.key_aliases.get(&segment.end.id) {
                                segment.end.id.clone_from(alias);
                            }
                        }
                    }
                    Ok(())
                }
                FunctionDef::Timeline(t) => apply_timeline(&mut channels, &app.id, &app.target, t),
                _ => unreachable!("validated motion track"),
            }?;
        }
        Ok(self.channels.get_or_init(|| Arc::new(channels)))
    }
}
