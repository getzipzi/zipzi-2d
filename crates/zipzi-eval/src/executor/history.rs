//! Canonical history. A display-only step always branches from a complete
//! checkpoint, even when the caller chooses to publish its geometry.
use crate::time::{ReplayStep, ReplaySteps};
use std::{collections::VecDeque, sync::Arc};

/// The checkpoint representation is chosen by each state owner. The driver
/// alone decides which state can seed the next operation.
pub fn replay<S, C, E>(
    state: &mut S,
    steps: ReplaySteps,
    completed: u32,
    capture: impl Fn(&S, u32) -> C,
    mut step: impl FnMut(&mut S, ReplayStep) -> Result<(), E>,
    mut accepted: impl FnMut(&mut S, ReplayStep, Option<C>) -> Result<(), E>,
) -> Result<(), E> {
    for update in steps.after(completed) {
        let base = (!update.whole).then(|| capture(state, update.index - 1));
        step(state, update)?;
        accepted(state, update, base)?;
    }
    Ok(())
}

pub trait CheckpointTime {
    fn time(&self) -> f32;
}

/// Retained cache usage and work performed by the last successful seek.
///
/// Clearing the cache resets all fields except `budget_bytes` to zero.
/// Expression schedule edits retain unaffected checkpoints and reset replay statistics.
/// Failed or cancelled seeks leave these statistics unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeekCacheStats {
    /// Configured retained-memory budget in bytes; zero disables caching.
    pub budget_bytes: usize,
    /// Conservative retained allocation estimate in bytes, at most the budget.
    /// Excludes shared document/curve data and temporary seek state.
    pub estimated_bytes: usize,
    /// Number of retained complete playback checkpoints.
    pub checkpoints: usize,
    /// Complete checkpoints removed to stay within the retained memory budget.
    pub evictions: u64,
    /// Restored checkpoint time in seconds; zero means replay from the initial state.
    pub last_restored_time: f32,
    /// Steps actually replayed by the last successful seek, including a partial tail.
    /// An exact cache hit takes zero steps; seek to zero without a checkpoint takes one.
    pub last_replayed_steps: u32,
}
#[derive(Clone)]
pub struct SeekCache<S> {
    entries: Arc<VecDeque<(usize, Arc<S>)>>,
    pub stats: SeekCacheStats,
}
impl<S> Default for SeekCache<S> {
    fn default() -> Self {
        Self {
            entries: Arc::default(),
            stats: SeekCacheStats {
                budget_bytes: 16 * 1024 * 1024,
                estimated_bytes: 0,
                checkpoints: 0,
                evictions: 0,
                last_restored_time: 0.0,
                last_replayed_steps: 0,
            },
        }
    }
}
impl<S: CheckpointTime> SeekCache<S> {
    pub fn clear(&mut self) {
        self.entries = Arc::default();
        self.stats.estimated_bytes = 0;
        self.stats.checkpoints = 0;
        self.stats.evictions = 0;
        self.stats.last_restored_time = 0.0;
        self.stats.last_replayed_steps = 0;
    }
    pub fn set_budget(&mut self, bytes: usize) {
        self.clear();
        self.stats.budget_bytes = bytes;
    }
    pub fn retain_before(&mut self, time: f32) {
        Arc::make_mut(&mut self.entries).retain(|(_, state)| state.time() < time);
        self.stats.estimated_bytes = self.entries.iter().map(|(bytes, _)| bytes).sum();
        self.stats.checkpoints = self.entries.len();
        self.stats.evictions = 0;
        self.stats.last_restored_time = 0.0;
        self.stats.last_replayed_steps = 0;
    }
    pub fn nearest(&self, time: f32) -> Option<Arc<S>> {
        self.entries
            .iter()
            .filter(|(_, state)| state.time() <= time)
            .max_by_key(|(_, state)| state.time().to_bits())
            .map(|(_, state)| Arc::clone(state))
    }
    pub fn insert(&mut self, bytes: usize, checkpoint: impl FnOnce() -> S) {
        if bytes > self.stats.budget_bytes {
            return;
        }
        let entries = Arc::make_mut(&mut self.entries);
        while self.stats.estimated_bytes > self.stats.budget_bytes - bytes {
            if let Some((size, _)) = entries.pop_front() {
                self.stats.estimated_bytes -= size;
                self.stats.evictions += 1;
            }
        }
        entries.push_back((bytes, Arc::new(checkpoint())));
        self.stats.estimated_bytes += bytes;
        self.stats.checkpoints = self.entries.len();
    }
}
