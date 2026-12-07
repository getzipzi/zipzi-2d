//! Metal color surfaces use the shared CPU buffer plan.
use super::{MetalOutputMode, MetalRenderer};
use zipzi_core::Status;
pub(super) use zipzi_render::SurfaceLayout;
use zipzi_render::{ColorLayout, TargetItem, ViewportConfig};

impl MetalRenderer {
    pub(super) fn color_layout(
        &self,
        view: ViewportConfig,
        mode: MetalOutputMode,
    ) -> Result<ColorLayout, Status> {
        zipzi_render::color_layout(
            &self.scene,
            view,
            (self.target.width, self.target.height),
            mode == MetalOutputMode::Composite,
            cfg!(feature = "benchmark-global-surfaces"),
            |item| self.item_reads_destination(item),
        )
    }

    pub(super) fn item_reads_destination(&self, item: TargetItem) -> bool {
        zipzi_render::item_reads_destination(
            &self.scene,
            self.frame.as_ref().expect("model submitted"),
            item,
        )
    }
}
