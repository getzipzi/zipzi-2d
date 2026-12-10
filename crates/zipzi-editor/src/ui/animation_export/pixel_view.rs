//! Inspect a region rendered on the export pixel grid at physical display size.
use super::*;

#[derive(Default)]
pub(super) struct PixelView {
    pub active: bool,
    pub scale: f32,
    screen: [u32; 2],
    output: [u32; 2],
    pub(super) offset: [f32; 2],
    image: Option<([u32; 4], Arc<RenderImage>)>,
    failed: Option<([u32; 4], String)>,
}

impl PixelView {
    pub fn retry(&mut self) {
        self.failed = None;
    }

    pub fn fail(&mut self, region: [u32; 4], error: String) {
        self.failed = Some((region, error));
    }

    pub fn set_output(&mut self, size: [u32; 2]) {
        if self.output != size {
            self.offset = [0.; 2];
        }
        self.output = size;
        self.image = None;
        self.failed = None;
    }

    pub fn resize(&mut self, size: Size<Pixels>, scale: f32) {
        self.scale = scale;
        self.screen = [size.width, size.height].map(|n| (f32::from(n) * scale).floor() as u32);
    }

    fn region(&self) -> Option<[u32; 4]> {
        if !self.active || self.output.contains(&0) || self.screen.contains(&0) {
            return None;
        }
        let axis = |i: usize| {
            let span = self.screen[i].min(self.output[i]);
            let limit = self.output[i] - span;
            let start = (limit as f32 * 0.5 + self.offset[i])
                .round()
                .clamp(0., limit as f32) as u32;
            (start, start + span)
        };
        let (l, r) = axis(0);
        let (t, b) = axis(1);
        Some([l, t, r, b])
    }

    pub fn pending(&self) -> Option<[u32; 4]> {
        self.region()
            .filter(|r| self.failed.as_ref().is_none_or(|(failed, _)| r != failed))
            .filter(|r| self.image.as_ref().is_none_or(|(shown, _)| r != shown))
    }

    pub fn receive(&mut self, region: [u32; 4], image: Arc<RenderImage>) {
        if self.region() == Some(region) {
            self.image = Some((region, image));
        }
    }

    pub fn scroll(&mut self, delta: Point<Pixels>) -> bool {
        let before = self.region();
        for (i, value) in [delta.x, delta.y].into_iter().enumerate() {
            let limit = self.output[i].saturating_sub(self.screen[i]) as f32 * 0.5;
            self.offset[i] = (self.offset[i] - f32::from(value) * self.scale).clamp(-limit, limit);
        }
        before != self.region()
    }

    pub fn content(&self, bounds: Bounds<Pixels>) -> Div {
        let mut panel = div()
            .id("render-pixel-panel")
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center();
        let wanted = self.region();
        if let Some((region, message)) = &self.failed
            && wanted == Some(*region)
        {
            panel = panel.child(message.clone());
        } else if let (Some((region, image)), Some(wanted)) = (&self.image, wanted) {
            let scale = self.scale;
            let [l, t, r, b] = *region;
            let width = (r - l) as f32;
            let height = (b - t) as f32;
            let place = |origin: Pixels, extent: Pixels, span: f32| {
                let physical = f32::from(origin) * scale;
                px(
                    ((physical + (f32::from(extent) * scale - span) * 0.5).round() - physical)
                        / scale,
                )
            };
            panel = panel.child(
                div()
                    .id("render-native-pixels")
                    .test_support()
                    .absolute()
                    .left(
                        place(
                            bounds.left(),
                            bounds.size.width,
                            (wanted[2] - wanted[0]) as f32,
                        ) + px((l as f32 - wanted[0] as f32) / scale),
                    )
                    .top(
                        place(
                            bounds.top(),
                            bounds.size.height,
                            (wanted[3] - wanted[1]) as f32,
                        ) + px((t as f32 - wanted[1] as f32) / scale),
                    )
                    .w(px(width / scale))
                    .h(px(height / scale))
                    .child(img(image.clone()).absolute().size_full()),
            );
        } else {
            panel = panel.child(t!("render_export.preparing"));
        }
        div().absolute().inset_0().child(panel)
    }
}
