//! Backend-neutral render contracts and resource planning.
//!
//! This crate describes what a backend must render without owning any GPU or
//! host-engine resource. Backends consume the same plan but
//! are free to choose different physical resource implementations.

mod color_surfaces;
pub use color_surfaces::{
    color_layout, item_reads_destination, ColorLayout, ColorPass, ColorPlan, ColorPool,
    SurfaceLayout,
};
pub mod draw;
pub mod geometry;
pub mod gpu;
pub mod mask_jobs;
mod material;
pub use material::{Material, Materials, PlaybackMaterials};
pub use zipzi_eval::model::RenderFrameView;
pub use zipzi_eval::polygon_clip::clip_render_geometry;
mod retained;
pub use retained::RetainedScene;
mod scene;
pub mod sources;
#[cfg(feature = "test-support")]
pub mod test_support;
pub mod texture;
mod validation;

use std::collections::HashMap;

use zipzi_contract::model::Vec2;

pub use scene::{
    surface_layout, surface_layout_bounds, texture_runs, Bounds2, MaskId, MaskPlan, MeshId,
    MeshPlan, ScenePlan, TargetId, TargetItem, TargetPlan,
};
pub use validation::validate_frame;

/// Optional presentation effects indexed by offscreen slot. They are local to
/// this submission and never change evaluation data or the project format.
#[derive(Clone, Copy, Debug, Default)]
#[repr(u32)]
pub enum CompositeFilter {
    #[default]
    Normal = 0,
    Tint = 1,
    Silhouette = 2,
    Outline = 3,
}

#[derive(Clone, Default)]
pub struct RenderModel {
    pub frame: std::sync::Arc<zipzi_contract::evaluation::DrawableFrame>,
    pub filters: Vec<CompositeFilter>,
}

impl From<std::sync::Arc<zipzi_contract::evaluation::DrawableFrame>> for RenderModel {
    fn from(frame: std::sync::Arc<zipzi_contract::evaluation::DrawableFrame>) -> Self {
        Self {
            frame,
            filters: Vec::new(),
        }
    }
}

/// Default attachment budget for render planning.
pub const OFFSCREEN_BUDGET_BYTES: i64 = zipzi_contract::model::OFFSCREEN_BUDGET_BYTES;

/// A 2D affine transform in target-space coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine2 {
    pub a: Vec2,
    pub b: Vec2,
    pub origin: Vec2,
}

impl Affine2 {
    pub const IDENTITY: Self = Self {
        a: Vec2::new(1.0, 0.0),
        b: Vec2::new(0.0, 1.0),
        origin: Vec2::new(0.0, 0.0),
    };

    pub fn determinant(self) -> f32 {
        self.a.x * self.b.y - self.a.y * self.b.x
    }

    pub fn is_finite(self) -> bool {
        [
            self.a.x,
            self.a.y,
            self.b.x,
            self.b.y,
            self.origin.x,
            self.origin.y,
        ]
        .into_iter()
        .all(f32::is_finite)
    }

    pub fn transform_point(self, point: Vec2) -> Vec2 {
        Vec2::new(
            self.a
                .x
                .mul_add(point.x, self.b.x.mul_add(point.y, self.origin.x)),
            self.a
                .y
                .mul_add(point.x, self.b.y.mul_add(point.y, self.origin.y)),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportConfig {
    pub transform: Affine2,
    pub target_extent: Vec2,
    pub mask_scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size2 {
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureInfo {
    pub width: u32,
    pub height: u32,
}

/// Backend-provided texture metadata lookup used during frame preflight.
///
/// The lookup is borrowed so adapters do not have to clone their native
/// texture map just to validate a frame.
pub trait TextureCatalog {
    fn texture_info(&self, id: &str) -> Option<TextureInfo>;
}

impl TextureCatalog for HashMap<String, TextureInfo> {
    fn texture_info(&self, id: &str) -> Option<TextureInfo> {
        self.get(id).copied()
    }
}
