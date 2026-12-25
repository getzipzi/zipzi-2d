//! Shared authoring contract metadata and value types.
extern crate self as zipzi_contract;

pub mod animation;
pub mod api_shape;
pub mod authoring;
pub mod binary_wire;
pub mod document;
pub mod evaluation;
pub mod function;
pub mod json;
pub mod kernel;
pub mod kernel_commands;
pub mod kernel_wire;
pub mod model;
pub mod motion_curve;
pub mod observation;
pub mod physics;
pub mod physics_document;
pub mod project;
pub mod protocol;
pub mod render_export;
pub mod scene_reference;
pub mod serde_maps;
mod shared_vec;
pub mod skeleton;
pub mod spatial;
pub use shared_vec::SharedVec;

pub mod warp_bezier;

pub mod kernel_tasks;
