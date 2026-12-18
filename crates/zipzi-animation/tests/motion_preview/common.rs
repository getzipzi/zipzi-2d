pub use zipzi_animation::MotionPreview;
pub use zipzi_core::{state::DocumentState, Parameter};
pub use zipzi_project::import_physics3;

#[path = "../../../../fixtures/function/playback/cache.rs"]
mod cache;
pub use cache::{document, MINIMAL_POSE3, MOTION, PARAM, THIRTY_PHYSICS3};
pub const MISSING_PHYSICS3: &str =
    include_str!("../../../../fixtures/animation_cpu/missing.physics3.json");
pub const LOOP_MOTION3: &str = include_str!("../../../../fixtures/animation_cpu/loop.motion3.json");
pub const TYPED_MOTION3: &str =
    include_str!("../../../../fixtures/animation_cpu/typed.motion3.json");
pub const MINIMAL_MOTION3: &str =
    include_str!("../../../../fixtures/animation_cpu/minimal.motion3.json");

pub fn combined_cache_preview() -> MotionPreview {
    cache::Schedule::reference().preview(&cache::combined_cache_document())
}
