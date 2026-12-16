//! Canonical replay checkpoints. The budget covers retained state estimates,
//! excluding the shared document, its immutable Pose projection, and temporary transactional seek state.
use crate::{
    expression::ExpressionRuntime, motion_runtime::MotionRuntime, physics::PhysicsStage,
    pose::PoseRuntime, MotionSnapshot,
};
use std::{
    collections::{BTreeMap, LinkedList},
    sync::Arc,
};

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
pub(crate) struct Checkpoint {
    pub step: u32,
    pub snapshot: MotionSnapshot,
    pub controls: Option<Arc<zipzi_core::function::ControlFrame>>,
    pub motion: MotionRuntime,
    pub expressions: ExpressionRuntime,
    pub physics: PhysicsStage,
    pub pose: PoseRuntime,
}

#[derive(Clone)]
pub(crate) struct SeekCache {
    entries: LinkedList<(usize, Arc<Checkpoint>)>,
    pub stats: SeekCacheStats,
}
impl Default for SeekCache {
    fn default() -> Self {
        Self {
            entries: LinkedList::new(),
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
impl SeekCache {
    pub fn clear(&mut self) {
        self.entries = LinkedList::new();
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
        self.entries = std::mem::take(&mut self.entries)
            .into_iter()
            .filter(|(_, state)| state.snapshot.time < time)
            .collect();
        self.stats.estimated_bytes = self.entries.iter().map(|(bytes, _)| bytes).sum();
        self.stats.checkpoints = self.entries.len();
        self.stats.evictions = 0;
        self.stats.last_restored_time = 0.0;
        self.stats.last_replayed_steps = 0;
    }
    pub fn nearest(&self, time: f32) -> Option<Arc<Checkpoint>> {
        self.entries
            .iter()
            .filter(|(_, state)| state.snapshot.time <= time)
            .max_by_key(|(_, state)| state.step)
            .map(|(_, state)| Arc::clone(state))
    }
    pub fn insert(&mut self, bytes: usize, checkpoint: impl FnOnce() -> Checkpoint) {
        if bytes > self.stats.budget_bytes {
            return;
        }
        while self.stats.estimated_bytes > self.stats.budget_bytes - bytes {
            if let Some((size, _)) = self.entries.pop_front() {
                self.stats.estimated_bytes -= size;
                self.stats.evictions += 1;
            }
        }
        self.entries.push_back((bytes, Arc::new(checkpoint())));
        self.stats.estimated_bytes += bytes;
        self.stats.checkpoints = self.entries.len();
    }
}

// Conservative retained-allocation accounting, including container overhead.
// BTree nodes can have spare slots; charge a full node per entry.
pub(crate) fn map_bytes(map: &BTreeMap<String, f32>) -> usize {
    map.keys().map(|key| 512 + key.capacity()).sum()
}
pub(crate) fn vec_bytes<T>(values: &Vec<T>) -> usize {
    values.capacity() * std::mem::size_of::<T>()
}
pub(crate) fn strings_bytes(values: &Vec<String>) -> usize {
    vec_bytes(values) + values.iter().map(String::capacity).sum::<usize>()
}
