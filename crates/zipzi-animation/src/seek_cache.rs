//! Canonical replay checkpoints. The budget covers retained state estimates,
//! excluding the shared document, its immutable Pose projection, and temporary transactional seek state.
use crate::{
    expression::ExpressionRuntime, motion_runtime::MotionRuntime, physics::PhysicsStage,
    pose::PoseRuntime, MotionSnapshot,
};
use std::{collections::BTreeMap, sync::Arc};

pub use zipzi_eval::executor::SeekCacheStats;
pub(crate) type SeekCache = zipzi_eval::executor::SeekCache<CachedStep>;

// Keep a single predecessor per checkpoint, never a chain of older entries.
#[derive(Clone)]
pub(crate) struct CachedStep {
    pub state: Checkpoint,
    pub before: Option<Arc<Checkpoint>>,
}
impl zipzi_eval::executor::CheckpointTime for CachedStep {
    fn time(&self) -> f32 {
        self.state.snapshot.time
    }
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

impl Checkpoint {
    pub fn estimated_bytes(&self) -> usize {
        // Include Arc and cache-entry allocation overhead in each estimate.
        std::mem::size_of::<Checkpoint>()
            + 128
            + self.controls.as_ref().map_or(0, |c| c.estimated_bytes())
            + map_bytes(&self.snapshot.parameters)
            + map_bytes(&self.snapshot.part_opacity_channels)
            + map_bytes(&self.snapshot.part_opacities)
            + self
                .snapshot
                .mesh_offsets
                .keys()
                .map(|id| id.capacity() + 1024)
                .sum::<usize>()
            + self
                .snapshot
                .scene_offsets
                .iter()
                .map(|(id, delta)| id.capacity() + 2048 + vec_bytes(&delta.warp))
                .sum::<usize>()
            + strings_bytes(&self.snapshot.active_motions)
            + vec_bytes(&self.snapshot.motion_positions)
            + self
                .snapshot
                .motion_positions
                .iter()
                .map(|position| position.motion_id.capacity())
                .sum::<usize>()
            + strings_bytes(&self.snapshot.active_expressions)
            + vec_bytes(&self.snapshot.diagnostics)
            + self
                .snapshot
                .diagnostics
                .iter()
                .map(|issue| {
                    issue.owner_id.capacity()
                        + issue.object_id.capacity()
                        + issue.reference.capacity()
                        + issue.category.capacity()
                })
                .sum::<usize>()
            + vec_bytes(&self.snapshot.fired_events)
            + self
                .snapshot
                .fired_events
                .iter()
                .map(|e| e.motion_id.capacity() + e.event_id.capacity() + e.value.capacity())
                .sum::<usize>()
            + self.motion.heap_bytes()
            + self.expressions.heap_bytes()
            + self.physics.runtime.heap_bytes()
            + self.pose.heap_bytes()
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
