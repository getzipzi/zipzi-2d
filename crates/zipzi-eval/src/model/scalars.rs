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
        let plan = ScalarPlan::compile(self.topology(), channels, budget)?;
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
                let mut budget = usize::MAX;
                binding.bind_scalars(id, channels, &mut budget)
            }
            None if channels.scalars.is_empty() => Ok(Self::default()),
            None => Err(Status::error("INVALID_SKELETAL_CLIP", id)),
        }
    }
    pub(super) fn compile(
        topology: &Topology,
        channels: &SkeletalChannels,
        budget: &mut usize,
    ) -> Result<Self, Status> {
        if channels.scalars.is_empty() {
            return Ok(Self::default());
        }
        #[cfg(feature = "bench-instrumentation")]
        BUILDS.set(BUILDS.get() + 1);
        let initial = *budget;
        let mut tracks = Vec::with_capacity(channels.scalars.len());
        for t in &channels.scalars {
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
                let interior = if seg.continuous {
                    0
                } else if seg.spine_bezier.is_some() {
                    9
                } else {
                    seg.interior.len()
                };
                if seg
                    .interior
                    .iter()
                    .chain(seg.spine_bezier.iter().flatten())
                    .any(|p| !p.time.is_finite() || !p.value.is_finite())
                {
                    return Err(invalid(&t.id));
                }
                *budget = budget
                    .checked_sub(48 + interior * 8)
                    .ok_or_else(|| invalid("Curve budget exceeded"))?;
                start = seg.end;
            }
            tracks.push(Track {
                target: topology.scalar_target(t.channel, &t.target)?,
                channel: t.channel,
                curve: crate::motion::CompiledCurve::from_scalar(
                    t.curve.initial,
                    &t.curve.segments,
                ),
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
        mut enabled: impl FnMut(usize) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, Channel, usize, f32)> + 'a {
        self.tracks
            .iter()
            .enumerate()
            .filter_map(move |(ordinal, t)| {
                if !enabled(ordinal) {
                    return None;
                }
                let value = t.curve.sample(time, false)?;
                Some((ordinal, t.channel, t.target, value))
            })
    }
}
