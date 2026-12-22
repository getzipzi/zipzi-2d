extern crate self as zipzi_core;
pub use zipzi_contract::model::OFFSCREEN_BUDGET_BYTES;
pub use zipzi_contract::{api_field, api_record, api_record_attributes, api_union};
pub use zipzi_contract::{api_shape, binary_wire, serde_maps, SharedVec};
#[cfg(feature = "bench-instrumentation")]
pub mod benchmark;
pub mod cubism;
pub mod curve;
pub use zipzi_eval::deformers;
pub mod document;
pub mod draw_order;
pub mod evaluation;
pub mod function;
pub mod geometry;
pub mod image;
pub use zipzi_eval::keyforms;
mod model_validation;
pub mod physics;
pub mod preview;
mod scene_reference;
pub mod skeleton;
pub mod state;
pub use scene_reference::SceneReference;
pub mod types;

pub use evaluation::{
    evaluate_frame, parent_positions, Drawable, DrawableFrame, DrawableFrameBounds,
    EvaluatedParameter, FrameEvaluator, PreviewValues,
};
pub use geometry::{is_renderable_mesh, validate_positions, validate_render_mesh};
pub use types::*;

pub mod warp_bezier;
pub use warp_bezier::{
    WarpAuthoringSettings, WarpBezier, WarpBezierControlPatch, WarpBezierEditMode,
    WarpBezierEvaluation, WarpBezierGrid, WarpBezierNode, WarpShapeAction,
};
