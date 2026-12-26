//! Model and viewport lifetime for renderers with ordered submissions.
use crate::{ScenePlan, TextureCatalog, ViewportConfig};
use std::sync::Arc;
use zipzi_contract::{
    evaluation::DrawableFrame,
    model::{Status, Vec2},
};

pub struct RetainedScene<T> {
    target: T,
    playback: Option<crate::material::PlaybackMaterials>,
    scene: ScenePlan,
    frame: Arc<DrawableFrame>,
    filters: Vec<crate::CompositeFilter>,
    view: Option<ViewportConfig>,
}

impl<T: Copy + PartialEq> RetainedScene<T> {
    pub fn new(target: T) -> Self {
        Self {
            target,
            playback: None,
            scene: ScenePlan::default(),
            frame: Arc::default(),
            filters: Vec::new(),
            view: None,
        }
    }

    pub fn target(&self) -> T {
        self.target
    }
    pub fn plan(&self) -> &ScenePlan {
        &self.scene
    }
    pub fn frame(&self) -> &DrawableFrame {
        &self.frame
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.target);
    }

    pub fn resize(&mut self, target: T) {
        if self.target != target {
            self.target = target;
            self.view = None;
        }
    }

    /// Validate before replacing the snapshot. Geometry uploads can compare
    /// against the returned frame without cloning either snapshot.
    pub fn sync(
        &mut self,
        model: crate::RenderModel,
        textures: &impl TextureCatalog,
    ) -> Result<Arc<DrawableFrame>, Status> {
        let crate::RenderModel { frame, filters } = model;
        self.scene.update(&frame, textures)?;
        self.filters = filters;
        self.playback = None;
        Ok(std::mem::replace(&mut self.frame, frame))
    }

    pub fn filters(&self) -> &[crate::CompositeFilter] {
        &self.filters
    }

    pub fn materials(&self) -> &dyn crate::Materials {
        match &self.playback {
            Some(v) => v,
            None => self.frame.as_ref(),
        }
    }
    /// The renderer uploads vertex slices now and keeps only draw state for encoding.
    pub fn sync_playback(
        &mut self,
        frame: crate::RenderFrameView<'_>,
        textures: &impl TextureCatalog,
    ) -> Result<(), Status> {
        self.scene.update_playback(frame, textures)?;
        self.filters.clear();
        if self.playback.is_none() {
            self.frame = Arc::default();
        }
        self.playback
            .get_or_insert_with(Default::default)
            .update(frame);
        Ok(())
    }

    fn require_model(&self) -> Result<(), Status> {
        if self.scene.targets().is_empty() {
            return Err(Status::error("MISSING_MODEL", "Submit a model first."));
        }
        Ok(())
    }

    pub fn update_view(
        &mut self,
        view: ViewportConfig,
        size: (u32, u32),
        check_layout: impl FnOnce(&ScenePlan, &DrawableFrame) -> Result<(), Status>,
    ) -> Result<(), Status> {
        self.require_model()?;
        if view.target_extent != Vec2::new(size.0 as f32, size.1 as f32) {
            return Err(Status::error(
                "INVALID_TARGET",
                "Viewport extent must match the output target.",
            ));
        }
        if !view.mask_scale.is_finite() || view.mask_scale <= 0.0 {
            return Err(Status::error(
                "INVALID_MASK_SCALE",
                "Mask scale must be positive and finite.",
            ));
        }
        check_layout(&self.scene, &self.frame)?;
        self.view = Some(view);
        Ok(())
    }

    pub fn view(&self) -> Result<ViewportConfig, Status> {
        self.require_model()?;
        self.view
            .ok_or_else(|| Status::error("MISSING_VIEW", "Update the view before encoding."))
    }
}

#[test]
fn failed_view_changes_preserve_the_previous_view_and_resize_invalidates_it() {
    let mut model = RetainedScene::new(1);
    assert_eq!(model.view().unwrap_err().code, "MISSING_MODEL");
    model
        .sync(Default::default(), &std::collections::HashMap::new())
        .unwrap();
    let view = ViewportConfig {
        target_extent: Vec2::new(5., 6.),
        transform: crate::Affine2::IDENTITY,
        mask_scale: 1.,
    };
    model.update_view(view, (5, 6), |_, _| Ok(())).unwrap();
    assert!(model
        .update_view(
            ViewportConfig {
                mask_scale: 2.,
                ..view
            },
            (5, 6),
            |_, _| Err(Status::error("LIMIT", "too large"))
        )
        .is_err());
    model.resize(1);
    assert_eq!(model.view().unwrap(), view);
    model.resize(2);
    assert_eq!(model.view().unwrap_err().code, "MISSING_VIEW");
    model.clear();
    assert_eq!(model.view().unwrap_err().code, "MISSING_MODEL");
}
