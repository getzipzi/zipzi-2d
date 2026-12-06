//! Bounded, independent samples for the explicit Warp resize preview.
use super::*;
use crate::{ObjectKind, ObjectRef};
pub use zipzi_sdk::WarpGridPreviewMetrics;
impl Document {
    pub fn warp_density_preview_metrics(
        &self,
        object: &ObjectRef,
        bezier: bool,
    ) -> Result<WarpGridPreviewMetrics> {
        ensure!(
            object.kind == ObjectKind::Deformer,
            "Select a Warp deformer"
        );
        Ok(zipzi_sdk::warp_grid_metrics(
            &self.session.document(),
            &self.model(),
            &object.id,
            bezier,
        )?)
    }
    pub(crate) fn shape_warp(
        &mut self,
        object: &ObjectRef,
        action: zipzi_core::WarpShapeAction,
    ) -> Result<()> {
        self.finish_edit()?;
        let target = match self.property_scope(object) {
            crate::PropertyScope::Object => zipzi_core::document::ShapeTarget::Base,
            crate::PropertyScope::DeformerKeyform { binding, samples } => {
                zipzi_core::document::ShapeTarget::Ordinary {
                    binding_id: binding,
                    samples,
                }
            }
            _ => anyhow::bail!("Select a stored Warp shape before shaping the controller"),
        };
        let snapshot = self.snapshot()?;
        let scene = self.geometry(&snapshot);
        let prepared = crate::control_edit::ControlEdit::prepare(self, &scene, object)?;
        self.begin_control_edit(&[prepared])?;
        let result = (|| {
            self.active_candidate
                .as_mut()
                .and_then(ActiveCandidate::gesture_mut)
                .unwrap()
                .edit
                .apply(|edit| {
                    edit.edit_scene_content(
                        zipzi_contract::document::SceneContentEdit::WarpShape {
                            transform_id: object.id.clone(),
                            target,
                            action,
                        },
                        Default::default(),
                        &Default::default(),
                    )?;
                    Ok(())
                })?;
            self.active_candidate
                .as_mut()
                .and_then(ActiveCandidate::gesture_mut)
                .unwrap()
                .topology_changed = true;
            self.invalidate_projection(true);
            self.finish_edit()
        })();
        if result.is_err() {
            self.cancel_edit();
        }
        result
    }
    pub fn warp_grid_preview_metrics(&self, object: &ObjectRef) -> Result<WarpGridPreviewMetrics> {
        self.warp_density_preview_metrics(object, false)
    }
}
