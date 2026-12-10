//! Immutable authoring snapshots, isolated Drafts, publication and native project I/O.
//! Domain commands write through Builder. Published snapshots retain frozen model
//! state and the exact resource versions referenced by that state.
mod authoring;
pub use authoring::*;
pub use zipzi_core::Status;
pub use zipzi_project::{ProjectIo, ResourceStore, ResourceView};

mod manual_mesh;
pub use manual_mesh::*;
pub mod adaptive_mesh;
mod alpha_mesh;
pub use alpha_mesh::*;
mod mesh_quality;
mod mesh_selection;
pub mod observed_bones;
pub mod skin_weights;
pub use mesh_quality::*;

mod export_diagnostics;
pub use export_diagnostics::*;
mod warp_metrics;
pub use warp_metrics::*;
pub mod dependencies;
mod geometry;
pub use geometry::*;
mod manual_mesh_transfer;
pub use manual_mesh_transfer::{
    ManualMeshInspection, ManualMeshOutcome, ManualMeshTransferReport, ManualMeshUvMap,
    VertexProvenance,
};

pub use zipzi_animation::{sample_mesh_deform, MeshDeformSample, MeshDeformSpace};
mod motion_curve;
pub use motion_curve::{
    bone_bezier_time_editable, motion_interval_locked, motion_intervals, MotionBezierHandle,
    MotionCurveEdit, MotionInterpolation, MotionIntervalCapabilities, MotionIntervalReport,
    MotionIntervalRow, MotionKeyMove, MotionKeyRef, MotionRetimeFixedEnd,
};

mod spatial;
pub use spatial::{
    hit_test_geometry, object_bounds, query_spatial_frame, query_spatial_frame_with_opacity,
    query_spatial_frame_with_pose, validate_spatial_queries, GeometryHit, GeometryQuery,
    ObjectBounds, SpatialError, SpatialQuery, SpatialResult, TriangleHit,
};

#[cfg(test)]
#[path = "../tests/motion_editing.rs"]
mod motion_curve_regression;

pub use zipzi_contract::motion_curve::{MotionEasingPreset, MotionFrameStep};
