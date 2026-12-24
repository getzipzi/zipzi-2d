//! Borrowed access to the authored tracks of a motion clip.
use super::{MotionClipView, MotionPoint, MotionTrack};
use crate::skeleton::{
    AttachmentTrack, DeformKey, DrawOrderKey, PhysicsResetKey, ScalarTrack, SequenceKey,
    SkeletalChannels, SkeletalKeyTrack, SkeletalTimedKey,
};

/// The payload retains its typed target and interpolation data. Map-backed tracks
/// also carry the target ID under which their payload is stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MotionTrackView<'a> {
    Curve(&'a MotionTrack),
    Scalar(&'a ScalarTrack),
    Attachment(&'a AttachmentTrack),
    DrawOrder(&'a SkeletalKeyTrack<DrawOrderKey>),
    PhysicsReset(&'a str, &'a SkeletalKeyTrack<PhysicsResetKey>),
    Sequence(&'a str, &'a SkeletalKeyTrack<SequenceKey>),
    Warp(&'a str, &'a SkeletalKeyTrack<crate::skeleton::WarpKey>),
    MeshDeform(&'a str, &'a SkeletalKeyTrack<DeformKey>),
    SourceDeform(&'a str, &'a SkeletalKeyTrack<DeformKey>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionKeyView<'a> {
    pub id: &'a str,
    pub time: f32,
    /// Only keys on scalar-valued tracks have a numeric channel value.
    pub value: Option<f32>,
}

impl<'a> MotionKeyView<'a> {
    fn scalar(id: &'a str, point: MotionPoint) -> Self {
        Self {
            id,
            time: point.time,
            value: Some(point.value),
        }
    }

    fn timed(key: &'a impl SkeletalTimedKey) -> Self {
        Self {
            id: key.id(),
            time: key.time(),
            value: None,
        }
    }
}

impl<'a> MotionTrackView<'a> {
    pub fn targets_constraint(self, id: &str) -> bool {
        match self {
            Self::Scalar(t) => {
                matches!(t.channel, crate::skeleton::Channel::Constraint(_)) && t.target == id
            }
            Self::PhysicsReset(target, _) => target == id,
            _ => false,
        }
    }

    pub fn id(self) -> &'a str {
        match self {
            Self::Curve(t) => &t.id,
            Self::Scalar(t) => &t.id,
            Self::Attachment(t) => &t.id,
            Self::DrawOrder(t) => &t.id,
            Self::PhysicsReset(_, t) => &t.id,
            Self::Sequence(_, t) => &t.id,
            Self::Warp(_, t) => &t.id,
            Self::MeshDeform(_, t) | Self::SourceDeform(_, t) => &t.id,
        }
    }

    /// Retiming a key can also edit the interpolation on adjacent intervals.
    pub fn protects_adjacent_intervals(self) -> bool {
        matches!(
            self,
            Self::Curve(_)
                | Self::Scalar(_)
                | Self::Warp(..)
                | Self::MeshDeform(..)
                | Self::SourceDeform(..)
        )
    }

    pub fn keys(self) -> impl ExactSizeIterator<Item = MotionKeyView<'a>> + DoubleEndedIterator {
        let count = match self {
            Self::Curve(t) => 1 + t.segments.len(),
            Self::Scalar(t) => 1 + t.curve.segments.len(),
            Self::Attachment(t) => t.keys.len(),
            Self::DrawOrder(t) => t.keys.len(),
            Self::PhysicsReset(_, t) => t.keys.len(),
            Self::Sequence(_, t) => t.keys.len(),
            Self::Warp(_, t) => t.keys.len(),
            Self::MeshDeform(_, t) | Self::SourceDeform(_, t) => t.keys.len(),
        };
        (0..count).map(move |index| match self {
            Self::Curve(t) => {
                let key = if index == 0 {
                    &t.initial
                } else {
                    t.segments[index - 1].end()
                };
                MotionKeyView::scalar(&key.id, key.point())
            }
            Self::Scalar(t) => {
                if index == 0 {
                    MotionKeyView::scalar(&t.initial_key_id, t.curve.initial)
                } else {
                    let segment = &t.curve.segments[index - 1];
                    MotionKeyView::scalar(&segment.key_id, segment.end)
                }
            }
            Self::Attachment(t) => MotionKeyView::timed(&t.keys[index]),
            Self::DrawOrder(t) => MotionKeyView::timed(&t.keys[index]),
            Self::PhysicsReset(_, t) => MotionKeyView::timed(&t.keys[index]),
            Self::Sequence(_, t) => MotionKeyView::timed(&t.keys[index]),
            Self::Warp(_, t) => MotionKeyView::timed(&t.keys[index]),
            Self::MeshDeform(_, t) | Self::SourceDeform(_, t) => {
                MotionKeyView::timed(&t.keys[index])
            }
        })
    }
}

impl SkeletalChannels {
    pub fn tracks(&self) -> impl Iterator<Item = MotionTrackView<'_>> {
        use MotionTrackView::*;
        self.scalars
            .iter()
            .map(Scalar)
            .chain(self.attachments.iter().map(Attachment))
            .chain((!self.draw_order.absent()).then_some(DrawOrder(&self.draw_order)))
            .chain(
                self.physics_resets
                    .iter()
                    .map(|(id, t)| PhysicsReset(id, t)),
            )
            .chain(self.sequences.iter().map(|(id, t)| Sequence(id, t)))
            .chain(self.warps.iter().map(|(id, t)| Warp(id, t)))
            .chain(self.deforms.iter().map(|(id, t)| MeshDeform(id, t)))
            .chain(
                self.source_deforms
                    .iter()
                    .map(|(id, t)| SourceDeform(id, t)),
            )
    }
}

impl MotionClipView {
    /// Append a curve in execution order and include it in any explicit display order.
    pub fn push_curve_track(&mut self, track: MotionTrack) {
        if !self.track_order.is_empty() {
            self.track_order.push(track.id.clone());
        }
        if !self.execution_order.is_empty() || self.skeletal.is_some() {
            let order = self
                .all_tracks()
                .map(|t| t.id().to_owned())
                .chain([track.id.clone()])
                .collect();
            self.tracks.push(track);
            self.set_execution_order(Vec::into_iter(order));
        } else {
            self.tracks.push(track);
        }
    }

    /// Keep the same curve IDs in the execution and display orders.
    pub fn retain_curve_tracks(&mut self, keep: impl Fn(&str) -> bool) {
        self.tracks.retain(|track| keep(&track.id));
        self.track_order.retain(|id| keep(id));
        self.execution_order.retain(|id| keep(id));
    }

    /// All persisted tracks, including allocated empty tracks. Events belong to the clip.
    pub fn grouped_tracks(&self) -> impl Iterator<Item = MotionTrackView<'_>> {
        self.tracks
            .iter()
            .map(MotionTrackView::Curve)
            .chain(self.skeletal.iter().flat_map(|s| s.channels.tracks()))
    }

    /// Keep the common case allocation-free. New tracks follow existing calls.
    pub fn all_tracks(&self) -> impl Iterator<Item = MotionTrackView<'_>> {
        let mut ordered = Vec::new();
        if !self.execution_order.is_empty() {
            let positions: std::collections::HashMap<_, _> = self
                .execution_order
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            ordered.extend(self.grouped_tracks());
            ordered.sort_by_key(|track| positions.get(track.id()).copied().unwrap_or(usize::MAX));
        }
        ordered.into_iter().chain(
            self.execution_order
                .is_empty()
                .then(|| self.grouped_tracks())
                .into_iter()
                .flatten(),
        )
    }

    pub fn set_execution_order(&mut self, ids: impl Iterator<Item = String>) {
        let order: Vec<_> = ids.collect();
        self.execution_order = if self
            .grouped_tracks()
            .map(|t| t.id())
            .eq(order.iter().map(String::as_str))
        {
            Vec::new()
        } else {
            order
        };
    }

    pub fn display_track_ids(&self) -> Vec<String> {
        if self.track_order.is_empty() {
            self.all_tracks().map(|t| t.id().to_owned()).collect()
        } else {
            self.track_order.clone()
        }
    }

    /// Call only after a local key edit. Full clip admission must reject an
    /// invalid explicit permutation rather than silently repairing it.
    pub fn sync_track_order(&mut self) {
        if self.track_order.is_empty() && self.execution_order.is_empty() {
            return;
        }
        let ids: Vec<_> = self.all_tracks().map(|t| t.id().to_owned()).collect();
        if !self.track_order.is_empty() {
            let mut missing: std::collections::HashSet<_> = ids.iter().collect();
            self.track_order.retain(|id| missing.remove(id));
            self.track_order
                .extend(ids.iter().filter(|id| missing.contains(id)).cloned());
        }
        self.set_execution_order(ids.into_iter());
    }

    pub fn child_ids(&self) -> impl Iterator<Item = &str> {
        self.all_tracks()
            .flat_map(|track| std::iter::once(track.id()).chain(track.keys().map(|key| key.id)))
            .chain(self.events.iter().map(|event| event.id.as_str()))
    }
}
