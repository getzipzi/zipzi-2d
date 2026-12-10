//! The output frame and preview viewport share model coordinates; the cached pose has its own bounds.
mod navigation;
mod presentation;
use navigation::Navigation;

use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(PartialEq)]
pub(super) struct ReferenceKey {
    pub source: QuerySource,
    pub clip: String,
    pub time: f64,
}

pub(super) struct ReferenceArea {
    pub key: ReferenceKey,
    pub roi: [f32; 4],
}

fn padded_viewport([x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
    let aspect = REFERENCE_WIDTH as f32 / REFERENCE_HEIGHT as f32;
    // Leave room to grab any corner and move the frame in either axis.
    let width = (x1 - x0).max((y1 - y0) * aspect) * 1.35;
    let height = width / aspect;
    let x = x0 + (x1 - x0 - width) * 0.5;
    let y = y0 + (y1 - y0 - height) * 0.5;
    [x, y, x + width, y + height]
}

fn contains([l, b, r, t]: [f32; 4], [x0, y0, x1, y1]: [f32; 4]) -> bool {
    let epsilon = (r - l).max(t - b) * 1e-6;
    x0 >= l - epsilon && y0 >= b - epsilon && x1 <= r + epsilon && y1 <= t + epsilon
}

fn scaled_about(rect: [f32; 4], center: [f32; 2], factor: f32) -> [f32; 4] {
    std::array::from_fn(|i| center[i % 2] + (rect[i] - center[i % 2]) * factor)
}

fn shifted([l, b, r, t]: [f32; 4], x: f32, y: f32) -> [f32; 4] {
    [l + x, b + y, r + x, t + y]
}

fn artwork_bounds(area: &ReferenceArea, image: &RenderImage) -> Option<[f32; 4]> {
    let size = image.size(0);
    let w = size.width.0 as usize;
    let h = size.height.0 as usize;
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (y, row) in image.as_bytes(0)?.chunks_exact(w * 4).enumerate() {
        let mut pixels = row.chunks_exact(4);
        if let Some(x) = pixels.position(|p| p[3] > 0) {
            left = left.min(x);
            right = right.max(
                pixels
                    .rposition(|p| p[3] > 0)
                    .map_or(x + 1, |last| x + last + 2),
            );
            top = top.min(y);
            bottom = y + 1;
        }
    }
    let [l, b, r, t] = area.roi;
    (left < right).then(|| {
        [
            l + (r - l) * left as f32 / w as f32,
            t - (t - b) * bottom as f32 / h as f32,
            l + (r - l) * right as f32 / w as f32,
            t - (t - b) * top as f32 / h as f32,
        ]
    })
}

pub(super) fn native_frame(roi: [f32; 4], width: u32, height: u32) -> [f32; 4] {
    let [x, y] = center(roi);
    let (w, h) = (width as f32, height as f32);
    let left = (x - w * 0.5).round();
    let bottom = (y - h * 0.5).round();
    [left, bottom, left + w, bottom + h]
}

fn center([l, b, r, t]: [f32; 4]) -> [f32; 2] {
    [l + (r - l) * 0.5, b + (t - b) * 0.5]
}

#[derive(Clone, Copy)]
pub(super) struct PixelFrame {
    pub rect: [f32; 4],
    pub pixels: [u32; 2],
}

impl PixelFrame {
    pub(super) fn resized(self, width: u32, height: u32) -> Option<[f32; 4]> {
        if self.pixels == [width, height] {
            return None;
        }
        let [x, y] = center(self.rect);
        let density = self.pixels[0] as f32 / (self.rect[2] - self.rect[0]);
        let half_w = width as f32 * 0.5 / density;
        let half_h = height as f32 * 0.5 / density;
        Some([x - half_w, y - half_h, x + half_w, y + half_h])
    }
}

#[derive(Clone, Copy)]
enum Grip {
    MoveArtwork,
    ScaleArtwork { anchor: [f32; 2], handle: [f32; 2] },
    Body,
    Crop { x: i8, y: i8 },
}

#[derive(Clone, Copy)]
struct Drag {
    grip: Grip,
    initial: [f32; 4],
    viewport: [f32; 4],
    initial_pixels: [u32; 2],
    density: f32,
    press: Point<Pixels>,
    units_per_pixel: f32,
}

pub(super) struct Calibration {
    reference: Option<(ReferenceArea, Arc<RenderImage>)>,
    overview: Option<(ReferenceArea, Arc<RenderImage>)>,
    viewport: [f32; 4],
    custom_view: bool,
    navigation: Option<Navigation>,
    detail_timer: Option<Task<()>>,
    can_restore: bool,
    zoom_range: [f32; 2],
    focus: FocusHandle,
    scale_input: Entity<InputState>,
    shown_percent: String,
    artwork: Option<[f32; 4]>,
    selected: bool,
    crop: bool,
    pub(super) pixels: super::pixel_view::PixelView,
    frame: [f32; 4],
    pub(super) output_pixels: [u32; 2],
    // Custom crops retain their output density. Movies use even-sized frames.
    resize_step: Option<u32>,
    drag: Option<Drag>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    bounds_density: Option<f32>,
    enabled: bool,
    background: Option<[u8; 3]>,
}

pub(super) enum FrameChange {
    Inspect,
    BeginCrop,
    RefreshView,
    RestoreFraming,
    Dimensions([u32; 2]),
    Commit(PixelFrame),
    BoundsDensity(f32),
}

impl EventEmitter<FrameChange> for Calibration {}

// Move the active corner in output-pixel increments while keeping its
// opposite corner and the artwork's sampling density fixed.
fn resize_axis(initial: u32, delta: f32, available: f32, density: f32, step: u32) -> u32 {
    if delta == 0. {
        return initial;
    }
    let limit = ((available * density) as u32 / step).max(1);
    let units = (f64::from(initial) + f64::from(delta) * f64::from(density)) / f64::from(step);
    (units.round() as u32).clamp(1, limit) * step
}

impl Calibration {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scale_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(
            &scale_input,
            window,
            |cal, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur
                    if input.read(cx).value().trim() != cal.shown_percent =>
                {
                    cal.shown_percent.clear();
                    if cal.enabled
                        && let Ok(percent) = input.read(cx).value().trim().parse::<f32>()
                        && percent.is_finite()
                        && percent > 0.
                    {
                        if cal.bounds_density.is_some() {
                            cx.emit(FrameChange::BoundsDensity(percent / 100.));
                        } else {
                            let [lo, hi] = cal.zoom_range;
                            let target = (percent / 100.).clamp(lo.exp2(), hi.exp2());
                            let anchor = center(cal.artwork.unwrap_or(cal.frame));
                            let factor = cal.density() / target;
                            cal.viewport = scaled_about(cal.viewport, anchor, factor);
                            cal.frame = scaled_about(cal.frame, anchor, factor);
                            cal.commit(cx);
                        }
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        cal.focus.focus(window, cx);
                    }
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        Self {
            focus: cx.focus_handle(),
            scale_input,
            shown_percent: String::new(),
            viewport: [0.; 4],
            frame: [0.; 4],
            output_pixels: [0; 2],
            custom_view: false,
            navigation: None,
            detail_timer: None,
            can_restore: false,
            zoom_range: [-3., 3.],
            reference: None,
            overview: None,
            artwork: None,
            selected: false,
            crop: false,
            pixels: Default::default(),
            resize_step: None,
            drag: None,
            bounds: Default::default(),
            bounds_density: None,
            enabled: false,
            background: None,
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.custom_view = false;
        self.navigation = None;
        self.detail_timer = None;
        self.reference = None;
        self.overview = None;
        self.output_pixels = [0, 0];
        self.artwork = None;
        self.selected = false;
        self.pixels.set_output([0, 0]);
        self.drag = None;
        cx.notify();
    }

    pub fn set_frame(
        &mut self,
        key: &ReferenceKey,
        view: RenderView,
        overview: Option<[f32; 4]>,
        cx: &mut Context<Self>,
    ) {
        let same_pose = self
            .reference
            .as_ref()
            .is_some_and(|(area, _)| area.key == *key);
        let frame = view.roi;
        if !same_pose && let Some([l, b, r, t]) = overview {
            // Keep the character handles reachable even when native-size artwork is cropped.
            self.viewport = padded_viewport([
                l.min(frame[0]),
                b.min(frame[1]),
                r.max(frame[2]),
                t.max(frame[3]),
            ]);
        } else if !same_pose || (!self.custom_view && !contains(self.viewport, frame)) {
            self.viewport = padded_viewport(frame);
        }
        if !same_pose {
            self.custom_view = false;
            self.navigation = None;
            self.detail_timer = None;
            self.artwork = None;
            self.selected = false;
            self.reference = None;
            self.overview = None;
            // A logarithmic axis keeps 1:1 accessible even on models with a very different fitted density.
            let exponent = view.pixels_per_unit.log2();
            self.zoom_range = [
                (-3_f32).min(exponent.floor() - 1.),
                3_f32.max(exponent.ceil() + 1.),
            ];
        }
        self.frame = frame;
        self.output_pixels = [view.width, view.height];
        self.pixels.set_output(self.output_pixels);
        self.drag = None;
        cx.notify();
    }

    pub fn reference_for_view(&self, key: ReferenceKey) -> Option<ReferenceArea> {
        let roi = self.viewport;
        (!self
            .reference
            .as_ref()
            .is_some_and(|(area, _)| area.roi == roi))
        .then_some(ReferenceArea { key, roi })
    }

    fn fit_view(&mut self, cx: &mut Context<Self>) {
        self.pixels.active = false;
        self.navigation = None;
        self.detail_timer = None;
        self.custom_view = false;
        if self.output_pixels[0] > 0 {
            self.viewport = padded_viewport(self.frame);
            cx.emit(FrameChange::RefreshView);
        }
        cx.notify();
    }

    fn density(&self) -> f32 {
        self.output_pixels[0] as f32 / (self.frame[2] - self.frame[0])
    }

    fn commit(&self, cx: &mut Context<Self>) {
        cx.emit(FrameChange::Commit(PixelFrame {
            rect: self.frame,
            pixels: self.output_pixels,
        }));
    }

    pub fn align_pixels(&mut self, cx: &mut Context<Self>) {
        let factor = self.density();
        let anchor = center(self.frame);
        self.viewport = scaled_about(self.viewport, anchor, factor);
        let [w, h] = self.output_pixels.map(|n| n as f32);
        let x = (anchor[0] - w * 0.5).round();
        let y = (anchor[1] - h * 0.5).round();
        let dx = x - (anchor[0] - w * 0.5);
        let dy = y - (anchor[1] - h * 0.5);
        self.viewport = [
            self.viewport[0] + dx,
            self.viewport[1] + dy,
            self.viewport[2] + dx,
            self.viewport[3] + dy,
        ];
        self.frame = [x, y, x + w, y + h];
        self.commit(cx);
        cx.notify();
    }

    pub fn set_reference(
        &mut self,
        area: ReferenceArea,
        image: Arc<RenderImage>,
        cx: &mut Context<Self>,
    ) {
        // Use the visible alpha of the transparent pose, including disconnected parts.
        // A close-up can cut off the silhouette, so retain wider known bounds in that case.
        if let Some(bounds) = artwork_bounds(&area, &image) {
            self.artwork = Some(match self.artwork {
                Some(old) if !contains(area.roi, old) => [
                    old[0].min(bounds[0]),
                    old[1].min(bounds[1]),
                    old[2].max(bounds[2]),
                    old[3].max(bounds[3]),
                ],
                _ => bounds,
            });
        }
        // Keep a wider pose when replacing it with a close-up. Zooming back out
        // can then reveal the surrounding artwork on the very next pointer move.
        if self
            .overview
            .as_ref()
            .is_some_and(|(wide, _)| contains(area.roi, wide.roi))
        {
            self.overview = None;
        }
        if let Some(previous) = self.reference.take()
            && contains(previous.0.roi, area.roi)
            && self
                .overview
                .as_ref()
                .is_none_or(|(wide, _)| contains(previous.0.roi, wide.roi))
        {
            self.overview = Some(previous);
        }
        self.reference = Some((area, image));
        cx.notify();
    }

    pub fn set_appearance(
        &mut self,
        bounds_density: Option<f32>,
        enabled: bool,
        can_restore: bool,
        resize_step: Option<u32>,
        background: Option<[u8; 3]>,
        cx: &mut Context<Self>,
    ) {
        if self.bounds_density != bounds_density
            || self.can_restore != can_restore
            || self.enabled != enabled
            || self.resize_step != resize_step
            || self.background != background
        {
            self.bounds_density = bounds_density;
            self.can_restore = can_restore;
            self.resize_step = resize_step;
            if resize_step.is_none() {
                self.crop = false;
            }
            self.background = background;
            self.enabled = enabled;
            if !enabled && self.drag.is_some() {
                self.cancel(cx);
            }
            cx.notify();
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.navigation.is_some() {
            self.cancel_navigation(cx);
            return true;
        }
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.viewport = drag.viewport;
        self.frame = drag.initial;
        self.set_pixels(drag.initial_pixels, cx);
        cx.notify();
        true
    }

    fn set_pixels(&mut self, size: [u32; 2], cx: &mut Context<Self>) {
        if size != self.output_pixels {
            self.output_pixels = size;
            cx.emit(FrameChange::Dimensions(size));
        }
    }

    fn press(
        &mut self,
        grip: Grip,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.enabled || self.reference.is_none() || self.panning() {
            return;
        }
        self.focus.focus(window, cx);
        self.navigation = None;
        self.selected = matches!(grip, Grip::MoveArtwork | Grip::ScaleArtwork { .. });
        self.drag = Some(Drag {
            grip,
            initial: self.frame,
            viewport: self.viewport,
            initial_pixels: self.output_pixels,
            density: self.density(),
            press: event.position,
            units_per_pixel: (self.viewport[2] - self.viewport[0])
                / f32::from(self.bounds.get().size.width),
        });
        cx.stop_propagation();
        cx.notify();
    }

    fn move_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else {
            return;
        };
        // Magnifying an edge must not constrain the crop to the visible detail.
        let [mut left, mut bottom, mut right, mut top] = drag.viewport;
        if self.custom_view {
            let margin = padded_viewport(drag.initial);
            left = left.min(margin[0]);
            bottom = bottom.min(margin[1]);
            right = right.max(margin[2]);
            top = top.max(margin[3]);
        }
        let [x0, y0, x1, y1] = drag.initial;
        let dx = f32::from(position.x - drag.press.x) * drag.units_per_pixel;
        let dy = f32::from(drag.press.y - position.y) * drag.units_per_pixel;
        self.frame = match drag.grip {
            Grip::MoveArtwork => {
                let x = -(dx * drag.density).round() / drag.density;
                let y = -(dy * drag.density).round() / drag.density;
                self.viewport = shifted(drag.viewport, x, y);
                shifted(drag.initial, x, y)
            }
            Grip::ScaleArtwork { anchor, handle } => {
                let ax = handle[0] - anchor[0];
                let ay = handle[1] - anchor[1];
                let [lo, hi] = self.zoom_range;
                let scale = (1. + (dx * ax + dy * ay) / (ax * ax + ay * ay))
                    .clamp(lo.exp2() / drag.density, hi.exp2() / drag.density);
                self.viewport = scaled_about(drag.viewport, anchor, 1. / scale);
                scaled_about(drag.initial, anchor, 1. / scale)
            }
            Grip::Body => {
                let translate = |origin: f32, delta: f32, min: f32, max: f32| {
                    let (min, max) = (min.min(0.), max.max(0.));
                    if self.resize_step.is_some() && delta != 0. {
                        let first = ((origin + min) * drag.density).ceil();
                        let last = ((origin + max) * drag.density).floor();
                        if first <= last {
                            let pixel =
                                ((origin + delta) * drag.density).round().clamp(first, last);
                            return pixel / drag.density - origin;
                        }
                        return 0.;
                    }
                    delta.clamp(min, max)
                };
                let x = translate(x0, dx, left - x0, right - x1);
                let y = translate(y1, dy, bottom - y0, top - y1);
                [x0 + x, y0 + y, x1 + x, y1 + y]
            }
            Grip::Crop {
                x: horizontal,
                y: vertical,
            } => {
                let east = horizontal >= 0;
                let north = vertical >= 0;
                let (x, sx, mx) = if east {
                    (x0, 1., right - x0)
                } else {
                    (x1, -1., x1 - left)
                };
                let (y, sy, my) = if north {
                    (y0, 1., top - y0)
                } else {
                    (y1, -1., y1 - bottom)
                };
                let step = self
                    .resize_step
                    .expect("only custom sizes have corner grips");
                let [iw, ih] = drag.initial_pixels;
                let width = resize_axis(iw, f32::from(horizontal) * dx, mx, drag.density, step);
                let height = resize_axis(ih, f32::from(vertical) * dy, my, drag.density, step);
                self.set_pixels([width, height], cx);
                let xx =
                    (if east { x1 } else { x0 }) + sx * (width as f32 - iw as f32) / drag.density;
                let yy =
                    (if north { y1 } else { y0 }) + sy * (height as f32 - ih as f32) / drag.density;
                [x.min(xx), y.min(yy), x.max(xx), y.max(yy)]
            }
        };
        cx.notify();
    }

    fn nudge(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.selected
            || self.crop
            || self.bounds_density.is_some()
            || self.drag.is_some()
            || self.panning()
        {
            return;
        }
        let (x, y) = match event.keystroke.key.as_str() {
            "left" => (1., 0.),
            "right" => (-1., 0.),
            "up" => (0., -1.),
            "down" => (0., 1.),
            _ => return,
        };
        let density = self.density();
        self.frame = shifted(self.frame, x / density, y / density);
        self.viewport = shifted(self.viewport, x / density, y / density);
        self.commit(cx);
        cx.stop_propagation();
        cx.notify();
    }
}
