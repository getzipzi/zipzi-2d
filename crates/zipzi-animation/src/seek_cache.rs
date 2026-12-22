//! Canonical replay checkpoints. The budget covers retained state estimates,
//! excluding the shared document, its immutable Pose projection, and temporary transactional seek state.
use crate::{
    expression::ExpressionRuntime, motion_runtime::MotionRuntime, physics::PhysicsStage,
    pose::PoseRuntime, MotionSnapshot,
};
use std::{collections::BTreeMap, sync::Arc};

pub use zipzi_eval::executor::SeekCacheStats;
pub(crate) type SeekCache = zipzi_eval::executor::SeekCache<Checkpoint>;
impl zipzi_eval::executor::CheckpointTime for Checkpoint {
    fn time(&self) -> f32 {
        self.snapshot.time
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
