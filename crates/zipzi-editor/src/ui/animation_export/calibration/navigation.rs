use super::*;

#[derive(Clone, Copy)]
enum ViewPosition {
    Framing { viewport: [f32; 4], custom: bool },
    Pixels([f32; 2]),
}

pub(super) struct Navigation {
    start: ViewPosition,
    // Mouse drags keep tracking outside the stage. Native touch gestures supply deltas.
    pointer: Option<Point<Pixels>>,
}

impl Calibration {
    fn begin_navigation(&mut self, pointer: Option<Point<Pixels>>) {
        let start = if self.pixels.active {
            ViewPosition::Pixels(self.pixels.offset)
        } else {
            ViewPosition::Framing {
                viewport: self.viewport,
                custom: self.custom_view,
            }
        };
        self.navigation = Some(Navigation { start, pointer });
    }

    pub(super) fn cancel_navigation(&mut self, cx: &mut Context<Self>) {
        let Some(gesture) = self.navigation.take() else {
            return;
        };
        match gesture.start {
            ViewPosition::Pixels(offset) => {
                self.pixels.offset = offset;
                cx.emit(FrameChange::Inspect);
            }
            ViewPosition::Framing { viewport, custom } => {
                self.viewport = viewport;
                self.custom_view = custom;
                self.detail_timer = None;
                cx.emit(FrameChange::RefreshView);
            }
        }
        cx.notify();
    }

    pub(super) fn panning(&self) -> bool {
        self.navigation
            .as_ref()
            .is_some_and(|g| g.pointer.is_some())
    }

    pub(super) fn start_pan(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_some() || self.output_pixels[0] == 0 {
            return;
        }
        self.begin_navigation(Some(event.position));
        self.focus.focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn pan_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(previous) = self
            .navigation
            .as_mut()
            .and_then(|g| g.pointer.replace(position))
        {
            self.pan_by(position - previous, cx);
        }
    }

    fn pan_by(&mut self, delta: Point<Pixels>, cx: &mut Context<Self>) {
        if !delta.x.as_f32().is_finite()
            || !delta.y.as_f32().is_finite()
            || delta == Point::default()
        {
            return;
        }
        if self.pixels.active {
            if self.pixels.scroll(delta) {
                cx.emit(FrameChange::Inspect);
                cx.notify();
            }
            return;
        }
        let size = self.bounds.get().size;
        if size.width <= px(0.) || size.height <= px(0.) {
            return;
        }
        let [l, b, r, t] = self.viewport;
        self.update_viewport(
            shifted(
                self.viewport,
                -(delta.x / size.width) * (r - l),
                (delta.y / size.height) * (t - b),
            ),
            cx,
        );
    }

    fn touch_phase(&mut self, phase: TouchPhase, cx: &mut Context<Self>) -> bool {
        cx.stop_propagation();
        if self.drag.is_some() || self.panning() || self.output_pixels[0] == 0 {
            return false;
        }
        match phase {
            TouchPhase::Started => self.begin_navigation(None),
            TouchPhase::Cancelled => {
                self.cancel_navigation(cx);
                return false;
            }
            TouchPhase::Ended => self.navigation = None,
            TouchPhase::Moved => {}
        }
        true
    }

    pub(super) fn scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        if !self.touch_phase(event.touch_phase, cx) {
            return;
        }
        let mut delta = event.delta.pixel_delta(px(16.));
        if self.pixels.active {
            if event.modifiers.shift && delta.x == px(0.) {
                delta = point(delta.y, px(0.));
            }
            self.pan_by(delta, cx);
        } else if event.delta.precise() && !event.modifiers.control && !event.modifiers.platform {
            self.pan_by(delta, cx);
        } else {
            self.zoom_at(event.position, 1.1_f32.powf(delta.y.as_f32() / 16.), cx);
        }
    }

    pub(super) fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        if self.touch_phase(event.phase, cx) && !self.pixels.active {
            self.zoom_at(event.position, 1. + event.delta, cx);
        }
    }

    fn zoom_at(&mut self, position: Point<Pixels>, factor: f32, cx: &mut Context<Self>) {
        let bounds = self.bounds.get();
        if !factor.is_finite()
            || factor <= 0.
            || factor == 1.
            || bounds.size.width <= px(0.)
            || bounds.size.height <= px(0.)
        {
            return;
        }
        let [l, b, r, t] = self.viewport;
        let fit = padded_viewport(self.frame);
        let zoom = (fit[2] - fit[0]) / (r - l);
        let target = (zoom * factor).clamp(0.125, 64.);
        let anchor = [
            l + (r - l) * ((position.x - bounds.left()) / bounds.size.width),
            t - (t - b) * ((position.y - bounds.top()) / bounds.size.height),
        ];
        self.update_viewport(scaled_about(self.viewport, anchor, zoom / target), cx);
    }

    fn update_viewport(&mut self, next: [f32; 4], cx: &mut Context<Self>) {
        if next == self.viewport
            || !next.iter().all(|v| v.is_finite())
            || next[0] >= next[2]
            || next[1] >= next[3]
        {
            return;
        }
        self.viewport = next;
        self.custom_view = true;
        cx.notify();
        // Reposition the cached pose immediately and render detail when input settles.
        self.detail_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(140))
                .await;
            let _ = this.update(cx, |cal, cx| {
                if !cal.pixels.active {
                    cx.emit(FrameChange::RefreshView);
                }
            });
        }));
    }
}
