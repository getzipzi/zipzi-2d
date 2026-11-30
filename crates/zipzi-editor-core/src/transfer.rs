//! Export form values are independent of view framing and parameter previews.
use anyhow::{Result, ensure};
use zipzi_core::{Canvas, ExportSettings};
pub use zipzi_project::{TransferFormat, TransferPublishOptions, TransferSnapshot};
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ImportSettings {
    pub spine_merge_single_mesh_slots: bool,
}
impl Default for ImportSettings {
    fn default() -> Self {
        Self {
            spine_merge_single_mesh_slots: true,
        }
    }
}
impl ImportSettings {
    pub(crate) fn spine_format(self) -> zipzi_contract::kernel_wire::ImportFormat {
        use zipzi_contract::kernel_wire::ImportFormat;
        if self.spine_merge_single_mesh_slots {
            ImportFormat::SpineMergeSingleMeshSlots
        } else {
            ImportFormat::Spine
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportCanvas {
    pub manual: bool,
    pub width: f32,
    pub height: f32,
    pub origin_x: f32,
    pub origin_y: f32,
    pub settings: ExportSettings,
}
impl ExportCanvas {
    pub(crate) fn new(settings: ExportSettings, canvas: Canvas) -> Self {
        Self {
            manual: settings.bounds.is_some(),
            width: canvas.width,
            height: canvas.height,
            origin_x: canvas.origin.x,
            origin_y: canvas.origin.y,
            settings,
        }
    }
    pub fn validated(self) -> Result<ExportSettings> {
        let mut settings = self.settings;
        settings.bounds = if self.manual {
            ensure!(
                [self.width, self.height, self.origin_x, self.origin_y]
                    .iter()
                    .all(|v| v.is_finite())
                    && self.width > 0.
                    && self.height > 0.,
                "Invalid canvas size or origin"
            );
            Some([
                -self.origin_x,
                self.origin_y - self.height,
                self.width - self.origin_x,
                self.origin_y,
            ])
        } else {
            None
        };
        ensure!(settings.is_valid(), "Invalid export settings");
        Ok(settings)
    }
}
