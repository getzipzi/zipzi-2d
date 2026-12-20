//! CPU and optional GPU playback of immutable Zipzi projects. Share a model or compiled clip
//! between instances. A returned frame borrows its player's reusable storage.
#![forbid(unsafe_code)]
mod clip;
mod geometry;
mod tracks;

pub use clip::{RigClip, RigPlayer};
#[cfg(feature = "gpu")]
pub use geometry::gpu;
pub use geometry::{Draw, Frame};
pub use zipzi_animation::{AnimationError, MotionPreview, MotionSnapshot};
pub use zipzi_core::{state::DocumentState, DrawableFrame, Status, Vec2};
pub use zipzi_project::ResourceView;

use std::{path::Path, sync::Arc};
use zipzi_project::{
    archive::ArchiveError, ProjectImporter, ProjectIo, ResourceDiagnostic, ResourceStore,
};

/// Holds the resource leases for every player created from this model.
#[derive(Clone)]
pub struct Model(Arc<Source>);

struct Source {
    document: DocumentState,
    resources: ResourceView,
    diagnostics: Vec<ResourceDiagnostic>,
}

impl Model {
    pub fn new(document: DocumentState, resources: ResourceView) -> Self {
        Self(Arc::new(Source {
            document,
            resources,
            diagnostics: Vec::new(),
        }))
    }

    /// Open a native project using the caller's directory for resource leases.
    pub fn open(path: &Path, workspace: &Path) -> Result<Self, ArchiveError> {
        let loaded = ProjectIo::new(workspace, ResourceStore::default()).load(path, || true)?;
        Ok(Self(Arc::new(Source {
            document: loaded.document,
            resources: loaded.resources,
            diagnostics: loaded.diagnostics,
        })))
    }

    /// Import JSON or binary with the matching atlas. Import is outside playback.
    pub fn import_spine(path: &Path) -> Result<Self, Status> {
        let imported = ProjectImporter {
            resources: ResourceStore::default(),
        }
        .import_spine(path)?;
        Ok(Self::new(imported.document, imported.resources))
    }

    pub fn document(&self) -> &DocumentState {
        &self.0.document
    }
    pub fn resources(&self) -> &ResourceView {
        &self.0.resources
    }
    pub fn diagnostics(&self) -> &[ResourceDiagnostic] {
        &self.0.diagnostics
    }

    /// Full live animation, including native Functions, mixing, physics and expressions.
    pub fn player(&self) -> Player {
        Player {
            model: self.clone(),
            playback: MotionPreview::new(self.document()),
            frame: DrawableFrame::default(),
        }
    }

    /// Compile a raw, single skeletal motion by document ID. Unsupported features
    /// return an explicit error. Use Player for mixed models and stateful effects.
    pub fn compile_rig(&self, motion_id: &str) -> Result<RigClip, Status> {
        RigClip::compile(self.clone(), motion_id)
    }
}

/// One independent playback clock and its geometry workspace.
pub struct Player {
    model: Model,
    playback: MotionPreview,
    frame: DrawableFrame,
}
impl Player {
    pub fn model(&self) -> &Model {
        &self.model
    }
    /// Schedule motion IDs, expressions and live parameter inputs on the shared clock.
    pub fn playback_mut(&mut self) -> &mut MotionPreview {
        &mut self.playback
    }
    pub fn snapshot(&self) -> &MotionSnapshot {
        self.playback.snapshot()
    }

    /// Advance in seconds. The returned drawables already include model opacity.
    pub fn advance(&mut self, dt: f32) -> Result<&DrawableFrame, AnimationError> {
        self.playback.advance(dt)?;
        self.evaluate()
    }
    pub fn seek(&mut self, seconds: f32) -> Result<&DrawableFrame, AnimationError> {
        self.playback.seek(seconds)?;
        self.evaluate()
    }
    fn evaluate(&mut self) -> Result<&DrawableFrame, AnimationError> {
        self.playback.evaluate_drawables_into(&mut self.frame)?;
        zipzi_animation::apply_model_opacity(
            &mut self.frame,
            self.playback.snapshot().model_opacity,
        )?;
        Ok(&self.frame)
    }
}
