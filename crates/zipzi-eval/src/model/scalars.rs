//! Bound skeletal curves. Only the authoring preparation holds the cache.
//! A compact actor never reads document identifiers while sampling.
use super::*;
use std::sync::{Mutex, Weak};

#[derive(Clone, Debug, Default)]
pub struct ScalarPlan {
    tracks: Arc<[Track]>,
    pub(super) color_slots: Arc<[usize]>,
    cost: usize,
}

#[derive(Debug, Default)]
pub(super) struct ScalarCache(Mutex<HashMap<String, (Weak<SkeletalChannels>, ScalarPlan)>>);

impl PreparedSkeleton {
    pub(super) fn bind_scalars(
        &self,
        id: &str,
        channels: &Arc<SkeletalChannels>,
        budget: &mut usize,
    ) -> Result<ScalarPlan, Status> {
        if channels.scalars.is_empty() {
            return Ok(ScalarPlan::default());
        }
        // Setup-only edits share the same indices. Edits to a curve replace
        // its source Arc, even when the motion ID and target are unchanged.
        let mut cache = self.scalars.0.lock().unwrap();
        if let Some((source, plan)) = cache.get(id) {
            if source.as_ptr() == Arc::as_ptr(channels) {
                *budget = budget
                    .checked_sub(plan.cost)
                    .ok_or_else(|| invalid("Curve budget exceeded"))?;
                return Ok(plan.clone());
            }
        }
        let prior = cache.get(id).map(|(_, p)| p);
        let plan = ScalarPlan::compile(self.topology(), channels, budget, prior)?;
        if cache.len() == cache.capacity() && !cache.contains_key(id) {
            cache.retain(|_, (source, _)| source.strong_count() != 0);
        }
        let entry = (Arc::downgrade(channels), plan.clone());
        if let Some(current) = cache.get_mut(id) {
            *current = entry;
        } else {
            cache.insert(id.to_owned(), entry);
        }
        Ok(plan)
    }
}

#[cfg(feature = "bench-instrumentation")]
thread_local! {
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ScalarPlan {
    #[cfg(feature = "bench-instrumentation")]
    pub fn build_count() -> usize {
        BUILDS.get()
    }

    pub fn for_clip(
        binding: Option<&PreparedSkeleton>,
        id: &str,
        channels: &Arc<SkeletalChannels>,
    ) -> Result<Self, Status> {
        match binding {
            Some(binding) => {
                let mut budget = 256usize << 20;
                binding.bind_scalars(id, channels, &mut budget)
            }
            None if channels.scalars.is_empty() => Ok(Self::default()),
            None => Err(Status::error("INVALID_SKELETAL_CLIP", id)),
        }
    }
    /// Compiled buffers and bound indices, excluding source document storage.
    pub fn retained_bytes(&self) -> usize {
        self.cost
    }

    pub(super) fn compile(
        topology: &Topology,
        channels: &SkeletalChannels,
        budget: &mut usize,
        prior: Option<&Self>,
    ) -> Result<Self, Status> {
        if channels.scalars.is_empty() {
            return Ok(Self::default());
        }
        #[cfg(feature = "bench-instrumentation")]
        BUILDS.set(BUILDS.get() + 1);
        let initial = *budget;
        let exceeded = || invalid("Curve budget exceeded");
        let rows = channels
            .scalars
            .len()
            .saturating_mul(std::mem::size_of::<Track>());
        *budget = budget
            .checked_sub(rows.saturating_add(4 * std::mem::size_of::<usize>()))
            .ok_or_else(exceeded)?;
        let mut tracks = Vec::with_capacity(channels.scalars.len());
        for (i, t) in channels.scalars.iter().enumerate() {
            let target = topology.scalar_target(t.channel, &t.target)?;
            if matches!(t.channel, Channel::Bone(c) if c.discrete())
                && (!matches!(t.curve.initial.value, 0. | 1.)
                    || t.curve.segments.iter().any(|s| {
                        !matches!(s.end.value, 0. | 1.)
                            || !matches!(s.curve, zipzi_contract::document::MotionCurve::Stepped {})
                    }))
            {
                return Err(Status::error("INVALID_REFLECTION_KEYS", &t.id));
            }
            // Editing one track detaches the channels Arc. Unchanged segment
            // allocations can still share compiled buffers with old readers.
            if let Some(old) = prior.and_then(|p| p.tracks.get(i)).filter(|old| {
                old.source.as_ptr() == Arc::as_ptr(&t.curve.segments)
                    && old.curve.initial == t.curve.initial
                    && old.before_first == t.before_first
            }) {
                *budget = budget.checked_sub(old.bytes).ok_or_else(exceeded)?;
                tracks.push(Track {
                    source: old.source.clone(),
                    before_first: t.before_first,
                    bytes: old.bytes,
                    target,
                    channel: t.channel,
                    curve: old.curve.clone(),
                });
                continue;
            }
            let bytes = crate::motion::CompiledCurve::storage_bytes(&t.curve.segments);
            *budget = budget.checked_sub(bytes).ok_or_else(exceeded)?;
            let mut start = t.curve.initial;
            if !start.time.is_finite() || !start.value.is_finite() {
                return Err(invalid(&t.id));
            }

            for seg in t.curve.segments.iter() {
                if !seg.end.time.is_finite()
                    || !seg.end.value.is_finite()
                    || seg.end.time < start.time
                {
                    return Err(invalid(&t.id));
                }
                if !seg.channel_compatible() || !seg.curve.valid_samples() {
                    return Err(invalid(&t.id));
                }
                start = seg.end.point();
            }
            tracks.push(Track {
                source: Arc::downgrade(&t.curve.segments),
                before_first: t.before_first,
                bytes,
                target,
                channel: t.channel,
                curve: crate::motion::CompiledCurve::from_channel(t),
            });
        }
        Ok(Self {
            color_slots: {
                let mut slots: Vec<_> = tracks
                    .iter()
                    .filter(|t| !matches!(t.channel, Channel::Bone(_) | Channel::Constraint(_)))
                    .map(|t| t.target)
                    .collect();
                slots.sort_unstable();
                slots.dedup();
                *budget = budget
                    .checked_sub(std::mem::size_of_val(slots.as_slice()))
                    .ok_or_else(exceeded)?;
                slots.into()
            },
            tracks: tracks.into(),
            cost: initial - *budget,
        })
    }
    /// Each yielded value is an explicit write, including zero and setup.
    /// The ordinal is the index in the source scalar array for observation.
    #[inline]
    pub fn samples<'a>(
        &'a self,
        time: f32,
        restricted: bool,
        mut enabled: impl FnMut(usize) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, Channel, usize, f32)> + 'a {
        self.tracks
            .iter()
            .enumerate()
            .filter_map(move |(ordinal, t)| {
                if !enabled(ordinal)
                    || (matches!(t.channel, Channel::Bone(c) if c.discrete())
                        && time < t.curve.initial.time)
                {
                    return None;
                }
                let value = t.curve.sample(time, restricted)?;
                Some((ordinal, t.channel, t.target, value))
            })
    }
}
