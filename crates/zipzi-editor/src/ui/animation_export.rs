mod calibration;
mod panel;
mod pixel_view;
use crate::status::TaskOutcome;
use calibration::{Calibration, FrameChange, PixelFrame, ReferenceArea, ReferenceKey};

use super::{
    color_picker::{ColorPickerEvent, ColorPickerState},
    compact,
};
use crate::{EditorView, t};
use gpui_kit::{
    component::{
        WindowExt,
        input::{InputEvent, InputState},
    },
    prelude::*,
    *,
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc, time::Duration};
use zipzi_contract::render_export::*;
use zipzi_editor_core::{DocumentId, RuntimeHost};
use zipzi_runtime::{JobId, JobValue, QuerySource, RenderResult, Work};

const SETTINGS: &str = "animation-export.json";

const REFERENCE_WIDTH: u32 = 960;
const REFERENCE_HEIGHT: u32 = 640;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RangeKind {
    Full,
    Seconds,
    Frames,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SizeMode {
    Hd,
    Uhd,
    Custom,
    MotionBounds,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QualityMode {
    Standard,
    High,
    Bitrate,
}

struct ExportMotion {
    id: String,
    name: String,
    fps: f32,
    duration: f32,
    looping: bool,
}

impl ExportMotion {
    fn end_frame(&self) -> u64 {
        let last = zipzi_animation::represented_timeline_frame(f64::from(self.duration), self.fps)
            .unwrap_or(f64::from(self.duration) * f64::from(self.fps))
            .ceil() as u64;
        last.saturating_add(1)
    }
}

struct Fields {
    width: Entity<InputState>,
    height: Entity<InputState>,
    fps: Entity<InputState>,
    seconds: [Entity<InputState>; 2],
    frames: [Entity<InputState>; 2],
    padding: Entity<InputState>,
    bitrate: Entity<InputState>,
    cycles: Entity<InputState>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Preferences {
    size: RenderSize,
    #[serde(default)]
    custom_size: bool,
    output: RenderOutput,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            size: RenderSize::Pixels {
                width: 1920,
                height: 1080,
            },
            custom_size: false,
            output: RenderOutput::Movie {
                codec: RenderCodec::H264,
                quality: RenderQuality::High,
                background: [55; 3],
                bitrate: None,
            },
        }
    }
}

#[derive(Clone)]
struct Request {
    document: DocumentId,
    source: QuerySource,
    scene: RenderScene,
    render: RenderSettings,
    output: RenderOutput,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Plan,
    Reference,
    Pixels([u32; 4]),
}

#[derive(Clone, Copy)]
enum CanvasFraming {
    Native { motion: Option<[f32; 4]> },
    AutoFit(Option<PixelFrame>),
    Manual(PixelFrame),
}

struct ExportDialog {
    owner: WeakEntity<EditorView>,
    host: RuntimeHost,
    fields: Fields,
    color: Entity<ColorPickerState>,
    background: [u8; 3],
    calibration: Entity<Calibration>,
    pending_reference: Option<ReferenceArea>,
    refresh_view_pending: bool,
    range: RangeKind,
    framing: CanvasFraming,
    bounds_density: f32,
    size_mode: SizeMode,
    advanced: bool,
    output: Option<RenderCodec>,
    quality: QualityMode,
    transparent: bool,
    replace: Option<PathBuf>,
    exact_loop: bool,
    document: DocumentId,
    motions: Vec<ExportMotion>,
    selected: usize,
    request: Option<Request>,
    plan: Option<RenderResult<RenderPlan>>,
    active: Option<(JobId, Purpose)>,
    picking: bool,
    debounce: Option<Task<()>>,
    replan_ready: bool,
    message: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EditorView {
    pub(crate) fn open_animation_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(document), Some(doc)) = (self.editor.active_id(), self.editor.document()) else {
            return;
        };
        let view = doc.view();
        let model = view.model();
        let motions = model
            .motion_order()
            .iter()
            .filter_map(|id| model.motion(id))
            .map(|clip| ExportMotion {
                id: clip.id.clone(),
                name: clip.name.clone(),
                fps: clip.fps,
                duration: clip.duration,
                looping: clip.looping,
            })
            .collect::<Vec<_>>();
        if motions.is_empty() {
            return;
        }
        let selected = self
            .editor
            .animation()
            .and_then(|a| a.motion.as_ref())
            .and_then(|motion| motions.iter().position(|m| m.id == motion.clip_id))
            .unwrap_or(0);
        let preferences = cx
            .global::<crate::settings::Settings>()
            .store
            .read(SETTINGS)
            .ok()
            .flatten()
            .unwrap_or_else(Preferences::default);
        let host = self.editor.runtime_host();
        let owner = cx.weak_entity();
        let view = cx.new(|cx| {
            ExportDialog::new(
                owner,
                host,
                preferences,
                document,
                motions,
                selected,
                window,
                cx,
            )
        });
        let calibration = view.read(cx).calibration.clone();
        let footer = cx.new(|cx| panel::ExportFooter {
            _subscriptions: [
                cx.observe(&view, |_, _, cx| cx.notify()),
                cx.subscribe(&calibration, |_, _, change, cx| {
                    if matches!(change, FrameChange::Dimensions(_)) {
                        cx.notify();
                    }
                }),
            ],
            view: view.clone(),
        });
        let plan = view.downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let cancel = view.clone();
            dialog
                .title(t!("render_export.title"))
                .w(compact::scaled(868., cx))
                .text_size(compact::rem(compact::BODY))
                .overlay_closable(false)
                .close_button_size(gpui_kit::component::Size::XSmall)
                .close_button(!view.read(cx).selecting_destination())
                .child(view.clone())
                .footer(footer.clone())
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| {
                    let calibration = cancel.read(cx).calibration.clone();
                    !calibration.update(cx, |cal, cx| cal.cancel(cx))
                        && !cancel.read(cx).selecting_destination()
                })
        });
        cx.defer(move |cx| {
            let _ = plan.update(cx, |view, cx| view.plan(cx));
        });
    }
}

impl Drop for ExportDialog {
    fn drop(&mut self) {
        self.cancel_active_job();
    }
}

impl ExportDialog {
    #[allow(clippy::too_many_arguments)]
    fn new(
        owner: WeakEntity<EditorView>,
        host: RuntimeHost,
        preferences: Preferences,
        document: DocumentId,
        motions: Vec<ExportMotion>,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (width, height, scale) = match preferences.size {
            RenderSize::Pixels { width, height } => (width, height, None),
            RenderSize::Density { pixels_per_unit } => (1920, 1080, Some(pixels_per_unit)),
        };
        let (output, high_quality, transparent, background, bitrate) = match preferences.output {
            RenderOutput::Frames { background } => (
                None,
                true,
                background.is_none(),
                background.unwrap_or([55; 3]),
                None,
            ),
            RenderOutput::Movie {
                codec,
                quality,
                background,
                bitrate,
            } => (
                Some(codec),
                quality == RenderQuality::High,
                true,
                background,
                bitrate,
            ),
        };
        let mut subscriptions = Vec::new();
        let mut field = |value: String| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            subscriptions.push(cx.subscribe(
                &input,
                |this: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.invalidate(cx);
                    }
                },
            ));
            input
        };
        let fps = motions[selected].fps;
        let end = motions[selected].end_frame();
        let fields = Fields {
            width: field(width.to_string()),
            height: field(height.to_string()),
            fps: field(fps.to_string()),
            seconds: [
                field("0".into()),
                field((end as f64 / f64::from(fps)).to_string()),
            ],
            frames: [field("0".into()), field(end.to_string())],
            padding: field("0".into()),
            bitrate: field(
                bitrate
                    .map(|bits| (f64::from(bits) / 1_000_000.).to_string())
                    .unwrap_or_default(),
            ),
            cycles: field("1".into()),
        };
        let color = cx.new(|cx| {
            ColorPickerState::with_input_size(
                crate::theme::rgb8(background),
                false,
                gpui_kit::component::Size::XSmall,
                window,
                cx,
            )
        });
        subscriptions.push(cx.subscribe(&color, |this: &mut Self, _, event, cx| {
            if let ColorPickerEvent::Commit(value) = event {
                let rgb = crate::theme::to_rgb8(*value);
                if rgb != this.background {
                    this.background = rgb;
                    this.invalidate(cx);
                }
            }
        }));
        let calibration = cx.new(|cx| {
            cx.observe_window_activation(window, |cal: &mut Calibration, window, cx| {
                if !window.is_window_active() {
                    cal.cancel(cx);
                }
            })
            .detach();
            Calibration::new(window, cx)
        });
        subscriptions.push(cx.subscribe_in(
            &calibration,
            window,
            |this: &mut Self, _, change: &FrameChange, window, cx| {
                match change {
                    FrameChange::Inspect => this.refresh_pixels(cx),
                    FrameChange::RefreshView => {
                        this.refresh_view_pending = true;
                        this.refresh_view_if_idle(cx);
                    }
                    FrameChange::RestoreFraming => {
                        this.framing = CanvasFraming::AutoFit(None);
                        this.calibration.update(cx, |cal, cx| cal.clear(cx));
                        this.invalidate(cx);
                    }
                    FrameChange::BeginCrop => {
                        let [w, h] = this.calibration.read(cx).output_pixels;
                        this.fields
                            .width
                            .update(cx, |input, cx| input.set_value(w.to_string(), window, cx));
                        this.fields
                            .height
                            .update(cx, |input, cx| input.set_value(h.to_string(), window, cx));
                        this.size_mode = SizeMode::Custom;
                        cx.notify();
                    }
                    FrameChange::Dimensions(size) => {
                        for (field, value) in [&this.fields.width, &this.fields.height]
                            .into_iter()
                            .zip(size)
                        {
                            let text = value.to_string();
                            if field.read(cx).value().as_ref() != text.as_str() {
                                field.update(cx, |input, cx| input.set_value(text, window, cx));
                            }
                        }
                    }
                    FrameChange::BoundsDensity(density) => {
                        this.bounds_density = *density;
                        this.invalidate(cx);
                    }
                    FrameChange::Commit(frame) => {
                        this.framing = CanvasFraming::Manual(*frame);
                        this.invalidate(cx);
                    }
                }
            },
        ));
        Self {
            owner,
            host,
            fields,
            color,
            background,
            calibration,
            pending_reference: None,
            refresh_view_pending: false,
            range: RangeKind::Full,
            framing: CanvasFraming::Native { motion: None },
            bounds_density: scale.unwrap_or(1.),
            size_mode: match (scale, width, height) {
                (Some(_), _, _) => SizeMode::MotionBounds,
                (_, 1920, 1080) if !preferences.custom_size => SizeMode::Hd,
                (_, 3840, 2160) if !preferences.custom_size => SizeMode::Uhd,
                _ => SizeMode::Custom,
            },
            advanced: false,
            output,
            quality: if bitrate.is_some() {
                QualityMode::Bitrate
            } else if high_quality {
                QualityMode::High
            } else {
                QualityMode::Standard
            },
            transparent,
            replace: None,
            exact_loop: false,
            document,
            motions,
            selected,
            request: None,
            plan: None,
            active: None,
            picking: false,
            debounce: None,
            replan_ready: false,
            message: None,
            _subscriptions: subscriptions,
        }
    }

    fn select_motion(&mut self, selected: usize, window: &mut Window, cx: &mut Context<Self>) {
        let follow_fps =
            self.fields.fps.read(cx).value().trim() == self.motions[self.selected].fps.to_string();
        self.framing = match self.framing {
            CanvasFraming::Native { .. } => CanvasFraming::Native { motion: None },
            CanvasFraming::AutoFit(_) => CanvasFraming::AutoFit(None),
            manual => manual,
        };
        self.selected = selected;
        let motion = &self.motions[selected];
        let end = motion.end_frame();
        let mut set = |field: &Entity<InputState>, value: String| {
            field.update(cx, |input, cx| input.set_value(value, window, cx));
        };
        if follow_fps {
            set(&self.fields.fps, motion.fps.to_string());
        }
        set(&self.fields.seconds[0], "0".into());
        set(
            &self.fields.seconds[1],
            (end as f64 / f64::from(motion.fps)).to_string(),
        );
        set(&self.fields.frames[0], "0".into());
        set(&self.fields.frames[1], end.to_string());
        set(&self.fields.cycles, "1".into());
        self.range = RangeKind::Full;
        self.exact_loop = false;
        self.calibration.update(cx, |cal, cx| cal.clear(cx));
    }

    fn selecting_destination(&self) -> bool {
        self.picking || self.replace.is_some()
    }

    fn cancel_active_job(&self) {
        if let Some((job, _)) = self.active {
            let _ = self.host.write().cancel_job(self.host.client_id(), job);
        }
    }

    fn invalidate(&mut self, cx: &mut Context<Self>) {
        if self.selecting_destination() {
            return;
        }
        self.request = None;
        self.plan = None;
        self.message = None;
        self.replan_ready = false;
        self.cancel_active_job();
        // Only plan settled inputs. If the previous job is still retiring,
        // its completion starts the latest request.
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.replan_ready = true;
                panel.plan(cx);
            });
        }));
        cx.notify();
    }

    fn read_request(&mut self, cx: &App) -> anyhow::Result<Request> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| anyhow::anyhow!("{}", t!("render_export.select_clip")))?;
        let editor = &owner.read(cx).editor;
        anyhow::ensure!(
            editor.active_id() == Some(self.document),
            "{}",
            t!("render_export.select_clip")
        );
        let view = editor.document().expect("active document").view();
        let clip = view
            .model()
            .motion(&self.motions[self.selected].id)
            .ok_or_else(|| anyhow::anyhow!("{}", t!("render_export.select_clip")))?;
        let size = match self.size_mode {
            SizeMode::Hd => RenderSize::Pixels {
                width: 1920,
                height: 1080,
            },
            SizeMode::Uhd => RenderSize::Pixels {
                width: 3840,
                height: 2160,
            },
            SizeMode::Custom => RenderSize::Pixels {
                width: number(&self.fields.width, "render_export.width", cx)?,
                height: number(&self.fields.height, "render_export.height", cx)?,
            },
            SizeMode::MotionBounds => RenderSize::Density {
                pixels_per_unit: self.bounds_density,
            },
        };
        let range = match self.range {
            RangeKind::Full => RenderRange::FullClip {
                cycles: if clip.looping {
                    number(&self.fields.cycles, "render_export.cycles", cx)?
                } else {
                    1
                },
            },
            RangeKind::Seconds => RenderRange::Seconds {
                start: number(&self.fields.seconds[0], "render_export.start", cx)?,
                end: number(&self.fields.seconds[1], "render_export.end", cx)?,
            },
            RangeKind::Frames => RenderRange::AuthorFrames {
                start: number(&self.fields.frames[0], "render_export.start", cx)?,
                end: number(&self.fields.frames[1], "render_export.end", cx)?,
            },
        };
        let framing = match size {
            RenderSize::Density { .. } => RenderFraming::AutoFit { padding_model: 0. },
            RenderSize::Pixels { width, height } => {
                let rect = match self.framing {
                    CanvasFraming::Native { motion } => {
                        motion.map(|roi| calibration::native_frame(roi, width, height))
                    }
                    CanvasFraming::Manual(frame) => {
                        Some(frame.resized(width, height).unwrap_or(frame.rect))
                    }
                    CanvasFraming::AutoFit(last) => {
                        last.and_then(|frame| frame.resized(width, height))
                    }
                };
                match rect {
                    Some(rect) => RenderFraming::FixedRoi { rect },
                    None => RenderFraming::AutoFit {
                        padding_model: if matches!(self.framing, CanvasFraming::AutoFit(_)) {
                            number(&self.fields.padding, "render_export.padding", cx)?
                        } else {
                            0.
                        },
                    },
                }
            }
        };
        let output = match self.output {
            None => RenderOutput::Frames {
                background: (!self.transparent).then_some(self.background),
            },
            Some(codec) => RenderOutput::Movie {
                codec,
                background: self.background,
                quality: if self.quality != QualityMode::Standard {
                    RenderQuality::High
                } else {
                    RenderQuality::Standard
                },
                bitrate: self.bitrate(cx)?,
            },
        };
        let fps = parse_rate(&self.fields.fps.read(cx).value())
            .ok()
            .filter(|rate| rate.num > 0 && rate.den > 0)
            .ok_or_else(|| anyhow::anyhow!("{}", t!("render_export.invalid_fps")))?;
        Ok(Request {
            document: self.document,
            source: view.source(),
            scene: RenderScene::Clip {
                clip: clip.id.clone(),
            },
            render: RenderSettings {
                fps,
                range,
                size,
                framing,
                textures: Default::default(),
                exact_loop: clip.looping && self.range == RangeKind::Full && self.exact_loop,
            },
            output,
        })
    }

    fn bitrate(&self, cx: &App) -> anyhow::Result<Option<u32>> {
        if self.quality != QualityMode::Bitrate {
            return Ok(None);
        }
        let text = self.fields.bitrate.read(cx).value();
        let bits = (text
            .trim()
            .parse::<f64>()
            .map_err(|_| anyhow::anyhow!("{}", t!("render_export.invalid_bitrate")))?
            * 1_000_000.)
            .round();
        anyhow::ensure!(
            (1. ..=f64::from(u32::MAX)).contains(&bits),
            "{}",
            t!("render_export.invalid_bitrate")
        );
        Ok(Some(bits as u32))
    }

    fn plan(&mut self, cx: &mut Context<Self>) {
        if self.active.is_some() || self.picking {
            return;
        }
        self.message = None;
        self.plan = None;
        self.request = None;
        self.replan_ready = false;
        match self.read_request(cx) {
            Ok(request) => {
                if self.start(&request, Purpose::Plan, cx) {
                    self.request = Some(request);
                }
            }
            Err(error) => self.message = Some(error.to_string()),
        }
        cx.notify();
    }

    fn refresh_view_if_idle(&mut self, cx: &mut Context<Self>) {
        if self.active.is_none() && std::mem::take(&mut self.refresh_view_pending) {
            self.prepare_reference(false, cx);
        }
    }

    fn prepare_reference(&mut self, new_plan: bool, cx: &mut Context<Self>) {
        let (Some(plan), Some(mut request)) = (&self.plan, self.request.clone()) else {
            return;
        };
        let Some(view) = plan.view else { return };
        let RenderScene::Clip { clip } = &request.scene else {
            return;
        };
        let key = ReferenceKey {
            source: request.source,
            clip: clip.clone(),
            time: plan.time.start_seconds,
        };
        let Some(reference) = self.calibration.update(cx, |cal, cx| {
            if new_plan {
                let overview = match self.framing {
                    CanvasFraming::Native { motion } => motion,
                    _ => None,
                };
                cal.set_frame(&key, view, overview, cx);
            }
            cal.reference_for_view(key)
        }) else {
            return;
        };
        // A single pose on an independent, padded model-space surface.
        // The output frame can move over this image without another render.
        request.render.fps = RenderRate { num: 1, den: 1 };
        request.render.range = RenderRange::Seconds {
            start: reference.key.time,
            end: reference.key.time + 1.,
        };
        request.render.exact_loop = false;
        request.render.framing = RenderFraming::FixedRoi {
            rect: reference.roi,
        };
        request.render.size = RenderSize::Pixels {
            width: REFERENCE_WIDTH,
            height: REFERENCE_HEIGHT,
        };
        request.output = RenderOutput::Frames { background: None };
        self.pending_reference = Some(reference);
        self.start(&request, Purpose::Reference, cx);
    }

    fn refresh_pixels(&mut self, cx: &mut Context<Self>) {
        if self.active.is_none()
            && self.plan.as_ref().is_some_and(|p| p.view.is_some())
            && let Some(region) = self.calibration.read(cx).pixels.pending()
            && let Some(request) = self.request.clone()
        {
            self.start(&request, Purpose::Pixels(region), cx);
        }
    }

    fn start(&mut self, request: &Request, purpose: Purpose, cx: &mut Context<Self>) -> bool {
        let entered = self.enter(request, purpose);
        let (job, work) = match entered {
            Ok(entered) => entered,
            Err(e) => {
                if let Purpose::Pixels(region) = purpose {
                    self.calibration.update(cx, |cal, cx| {
                        cal.pixels.fail(region, e.to_string());
                        cx.notify();
                    });
                } else {
                    self.message = Some(e.to_string());
                }
                cx.notify();
                return false;
            }
        };
        self.active = Some((job, purpose));
        let host = self.host.clone();
        let task = cx
            .background_executor()
            .spawn(async move { run_render_work(&host, job, work) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |panel, cx| panel.completed(job, purpose, result, cx));
        })
        .detach();
        cx.notify();
        true
    }

    fn enter(&self, request: &Request, purpose: Purpose) -> zipzi_runtime::Result<(JobId, Work)> {
        let mut rt = self.host.write();
        rt.admit_immediate_worker()?;
        let client = self.host.client_id();
        let Request {
            source,
            scene,
            render,
            output,
            ..
        } = request.clone();
        let job = match purpose {
            Purpose::Plan => rt.request_render_plan(client, source, scene, render, output),
            Purpose::Pixels(region) => rt.request_render_preview(
                client,
                source,
                scene,
                render,
                output,
                0,
                RenderPreviewView::Original { region },
            ),
            Purpose::Reference => rt.request_render_preview(
                client,
                source,
                scene,
                render,
                output,
                0,
                RenderPreviewView::Fit {
                    width: REFERENCE_WIDTH,
                    height: REFERENCE_HEIGHT,
                },
            ),
        }?;
        Ok((job, rt.take_work(job).expect("newly admitted render job")))
    }

    fn completed(
        &mut self,
        job: JobId,
        purpose: Purpose,
        result: zipzi_runtime::Result<JobValue>,
        cx: &mut Context<Self>,
    ) {
        if self.active != Some((job, purpose)) {
            return;
        }
        self.active = None;
        if (purpose == Purpose::Plan && self.request.is_none())
            || (purpose != Purpose::Plan && self.plan.is_none())
        {
            if self.replan_ready {
                self.plan(cx);
            }
            cx.notify();
            return;
        }
        if let Purpose::Pixels(region) = purpose {
            let image = match result {
                Ok(JobValue::Read(blob)) => {
                    decode_reference(blob.bytes()).map_err(|error| error.to_string())
                }
                Err(error) => Err(error.to_string()),
                _ => Err(t!("render_export.invalid_result").into_owned()),
            };
            self.calibration.update(cx, |cal, cx| {
                match image {
                    Ok(image) => cal.pixels.receive(region, image),
                    Err(error) => cal.pixels.fail(region, error),
                }
                cx.notify();
            });
            self.refresh_view_if_idle(cx);
            self.refresh_pixels(cx);
            cx.notify();
            return;
        }
        match result {
            Ok(JobValue::RenderPlan(plan)) => {
                if let (Some(view), Some(request)) = (plan.view, &self.request) {
                    // Locate the motion before centering the initial canvas at native density.
                    // Only the fixed, full-resolution plan may be presented or exported.
                    if matches!(self.framing, CanvasFraming::Native { motion: None })
                        && matches!(request.render.size, RenderSize::Pixels { .. })
                        && matches!(request.render.framing, RenderFraming::AutoFit { .. })
                    {
                        self.framing = CanvasFraming::Native {
                            motion: Some(view.roi),
                        };
                        self.plan(cx);
                        return;
                    }
                    if !matches!(self.framing, CanvasFraming::Native { .. })
                        && matches!(request.render.size, RenderSize::Pixels { .. })
                    {
                        let pixels = [view.width, view.height];
                        if let RenderFraming::FixedRoi { rect } = request.render.framing {
                            self.framing = CanvasFraming::Manual(PixelFrame { rect, pixels });
                        } else if let CanvasFraming::AutoFit(last) = &mut self.framing {
                            *last = Some(PixelFrame {
                                rect: view.roi,
                                pixels,
                            });
                        }
                    }
                }
                self.plan = Some(plan);
                self.refresh_view_pending = false;
                self.prepare_reference(true, cx);
            }
            Ok(JobValue::Read(blob)) => match decode_reference(blob.bytes()) {
                Ok(image) => {
                    if let Some(area) = self.pending_reference.take() {
                        self.calibration
                            .update(cx, |cal, cx| cal.set_reference(area, image, cx));
                    }
                }
                Err(error) => self.message = Some(error.to_string()),
            },
            Err(error) => self.message = Some(error.to_string()),
            _ => self.message = Some(t!("render_export.invalid_result").into_owned()),
        }
        if self.message.is_none() {
            self.refresh_view_if_idle(cx);
            self.refresh_pixels(cx);
        }
        cx.notify();
    }

    fn choose_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.is_some()
            || self.selecting_destination()
            || !self.plan.as_ref().is_some_and(|plan| plan.supported)
        {
            return;
        }
        let Some(request) = self.request.clone() else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let view = owner.read(cx);
        let Some(doc) = view.editor.document() else {
            self.invalidate(cx);
            return;
        };
        let capture = doc.view();
        if view.editor.active_id() != Some(request.document) || capture.source() != request.source {
            self.invalidate(cx);
            return;
        }
        let directory = doc
            .path()
            .and_then(|path| path.parent())
            .map(std::path::Path::to_owned)
            .or_else(|| zipzi_editor_core::platform_paths::user_home().ok())
            .unwrap_or_else(std::env::temp_dir);
        let model_name = capture
            .model()
            .model3_settings()
            .extensions
            .get("Name")
            .and_then(|name| name.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| doc.path()?.file_stem()?.to_str())
            .or_else(|| doc.import_name())
            .unwrap_or_default();
        let clip = capture
            .model()
            .motion(&self.motions[self.selected].id)
            .expect("planned clip in checked source");
        let suggested = output_name(model_name, &clip.name, &request.output);
        let picker = cx.prompt_for_new_path(&directory, Some(&suggested));
        self.picking = true;
        cx.spawn_in(window, async move |this, cx| {
            let chosen = picker.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.picking = false;
                match chosen {
                    Ok(Ok(Some(path))) if path.exists() => panel.replace = Some(path),
                    Ok(Ok(Some(path))) => panel.write(path, window, cx),
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => panel.message = Some(error.to_string()),
                    Err(error) => panel.message = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn write(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(request), Some(owner)) = (self.request.clone(), self.owner.upgrade()) else {
            return;
        };
        self.message = None;
        let overwrite = self.replace.take().is_some();
        let result = owner.update(cx, |editor, cx| {
            editor.start_animation_export(&request, path.clone(), overwrite, cx)
        });
        match result {
            Ok(()) => {
                let prefs = Preferences {
                    size: request.render.size,
                    custom_size: self.size_mode == SizeMode::Custom,
                    output: request.output,
                };
                if let Err(error) = cx
                    .global::<crate::settings::Settings>()
                    .store
                    .write(SETTINGS, &prefs)
                {
                    owner.update(cx, |editor, cx| {
                        editor.record_operation_warnings(
                            Some(request.document),
                            &t!("status.export_warnings"),
                            Some(path),
                            vec![error.to_string()],
                            cx,
                        );
                    });
                }
                window.close_dialog(cx);
            }
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
            }
        }
    }
}

impl EditorView {
    fn start_animation_export(
        &mut self,
        request: &Request,
        path: PathBuf,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) -> zipzi_runtime::Result<()> {
        let host = self.editor.runtime_host();
        let client = host.client_id();
        let (job, work) = {
            let mut runtime = host.write();
            runtime.admit_immediate_worker()?;
            let job = runtime.request_render_animation(
                client,
                request.source,
                request.scene.clone(),
                request.render.clone(),
                request.output.clone(),
                &path,
                overwrite,
            )?;
            (
                job,
                runtime.take_work(job).expect("newly admitted export job"),
            )
        };
        let activity = self.begin_render_status(path, host.clone(), job, cx);
        let document = request.document;
        let desktop = self.host.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run_render_work(&host, job, work) })
                .await;
            if let Some(desktop) = desktop {
                desktop.completed();
            }
            let _ = this.update(cx, |editor, cx| {
                let status = match &result {
                    Ok(JobValue::RenderFinished(_)) => TaskOutcome::Completed,
                    Err(error) if error.code == "CANCELLED" => TaskOutcome::Cancelled,
                    _ => TaskOutcome::Failed,
                };
                editor.finish_task_status(activity, status, cx);
                match result {
                    Ok(JobValue::RenderFinished(receipt)) => {
                        let mut warnings = receipt.warnings.clone();
                        if !receipt.durable {
                            warnings.push(t!("project.durability_warning").into_owned());
                        }
                        let mut message = t!(
                            "render_export.completed",
                            path = receipt.destination.display()
                        )
                        .into_owned();
                        if !warnings.is_empty() {
                            message.push_str(" · ");
                            message.push_str(&t!("status.warning_summary", count = warnings.len()));
                            editor.record_operation_warnings(
                                Some(document),
                                &t!("status.export_warnings"),
                                Some(receipt.destination.clone()),
                                warnings,
                                cx,
                            );
                        }
                        editor.set_status_message(message, cx);
                    }
                    Err(error) if error.code == "CANCELLED" => {
                        editor.set_status_message(t!("render_export.cancelled").into_owned(), cx);
                    }
                    Err(error) => editor.set_operation_error(Some(document), error.to_string(), cx),
                    _ => editor.set_operation_error(
                        Some(document),
                        t!("render_export.invalid_result").into_owned(),
                        cx,
                    ),
                }
            });
        })
        .detach();
        Ok(())
    }
}

fn run_render_work(host: &RuntimeHost, job: JobId, work: Work) -> zipzi_runtime::Result<JobValue> {
    use zipzi_sdk::Status;
    let completion = work.run();
    let client = host.client_id();
    let mut runtime = host.write();
    runtime
        .complete(completion)
        .map_err(|_| Status::error("WRONG_HOST", "Render work belongs to another host"))?;
    let result = runtime.job(client, job)?.result.clone();
    runtime.release_job(client, job)?;
    result.ok_or_else(|| Status::error("RENDER_INCOMPLETE", "Render did not complete"))?
}

fn output_name(model: &str, motion: &str, output: &RenderOutput) -> String {
    fn component(name: &str) -> String {
        let clean = name
            .trim()
            .replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), "_");
        let clean = clean.trim_matches([' ', '.']);
        if clean.is_empty() {
            t!("project.untitled").into_owned()
        } else {
            clean.to_owned()
        }
    }
    let model = component(model);
    let motion = component(motion);
    let extension = if matches!(output, RenderOutput::Movie { .. }) {
        ".mp4"
    } else {
        ""
    };
    // Keep the suggested component within 255 UTF-8 bytes, retaining both names.
    let available = 254 - extension.len();
    let model_limit = (available - motion.len().min(available / 2)).min(model.len());
    let model = &model[..model.floor_char_boundary(model_limit)];
    let motion = &motion[..motion.floor_char_boundary((available - model.len()).min(motion.len()))];
    format!("{model}-{motion}{extension}")
}

fn number<T: std::str::FromStr>(
    field: &Entity<InputState>,
    label: &str,
    cx: &App,
) -> anyhow::Result<T> {
    field
        .read(cx)
        .value()
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("{}", t!("render_export.invalid_number", field = t!(label))))
}

fn parse_rate(input: &str) -> anyhow::Result<RenderRate> {
    let input = input.trim();
    if let Some((num, den)) = input.split_once('/') {
        return Ok(RenderRate {
            num: num.trim().parse()?,
            den: den.trim().parse()?,
        });
    }
    if let Some((whole, decimal)) = input.split_once('.') {
        let den = 10u32
            .checked_pow(decimal.len() as u32)
            .ok_or_else(|| anyhow::anyhow!("{}", t!("render_export.invalid_fps")))?;
        let num = whole
            .parse::<u32>()?
            .checked_mul(den)
            .and_then(|v| v.checked_add(decimal.parse::<u32>().ok()?))
            .ok_or_else(|| anyhow::anyhow!("{}", t!("render_export.invalid_fps")))?;
        Ok(RenderRate { num, den })
    } else {
        Ok(RenderRate {
            num: input.parse()?,
            den: 1,
        })
    }
}

fn decode_reference(bytes: &[u8]) -> anyhow::Result<Arc<RenderImage>> {
    let mut reference = zipzi_core::image::decode_png(bytes)?;
    for pixel in reference.rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(reference.width, reference.height, reference.rgba)
        .ok_or_else(|| anyhow::anyhow!("Invalid calibration image"))?;
    Ok(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}

#[cfg(test)]
mod tests {
    use super::{Preferences, RenderOutput, output_name};

    #[test]
    fn animation_export_names_the_movie_and_frames_from_model_and_motion() {
        let movie = Preferences::default().output;
        assert_eq!(output_name("星灯堡", "normal", &movie), "星灯堡-normal.mp4");
        let frames = RenderOutput::Frames { background: None };
        assert_eq!(
            output_name("星灯堡", "idle/left", &frames),
            "星灯堡-idle_left"
        );
        let long = output_name(&"模型".repeat(100), &"动作".repeat(100), &movie);
        assert!(long.len() <= 255 && long.ends_with(".mp4") && long.contains("-动"));
    }
}
