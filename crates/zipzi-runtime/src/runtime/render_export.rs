//! Host-owned render jobs. Only frozen content crosses the worker boundary.
use super::{tasks, *};
use crate::jobs::{Output, TaskKind};
use zipzi_contract::{observation::ObservationTexturePlanning, render_export::*};

mod time;
use time::Schedule;

#[cfg(feature = "gpu-observation")]
mod disk;
#[cfg(feature = "gpu-observation")]
mod frames;
#[cfg(feature = "gpu-observation")]
mod movie;
#[cfg(feature = "gpu-observation")]
mod pixels;
#[cfg(feature = "gpu-observation")]
mod scene;

const BASE_WORKSPACE: usize = 128 << 20;
const RESULT_LIMIT: usize = 4 << 20;

struct Destination {
    path: PathBuf,
    #[cfg_attr(not(feature = "gpu-observation"), allow(dead_code))]
    overwrite: bool,
}

enum Delivery {
    Plan,
    Preview { frame: u32, view: RenderPreviewView },
    Export(Destination),
}

// A single recent fit lets the dialog change size, background or codec without
// rescanning every pose. It holds no snapshot, textures or GPU resources.
#[cfg(feature = "gpu-observation")]
pub(super) type ClipBoundsCache = Arc<Mutex<Option<(ClipBoundsKey, zipzi_observe::ModelRoi)>>>;

#[cfg(feature = "gpu-observation")]
#[derive(PartialEq)]
pub(super) struct ClipBoundsKey {
    source: QuerySource,
    content: zipzi_sdk::ContentId,
    clip: String,
    start: f64,
    fps: RenderRate,
    frame_count: u32,
    textures: zipzi_contract::observation::ObservationTexturePolicy,
}

pub(crate) struct RenderJob {
    schedule: Schedule,
    settings: RenderSettings,
    plan: RenderPlan,
    delivery: Delivery,
    result_limit: usize,
    #[cfg_attr(not(feature = "gpu-observation"), allow(dead_code))]
    texture_budget: u64,
    pub(crate) progress: Arc<Mutex<RenderProgress>>,
    #[cfg(feature = "gpu-observation")]
    clip_bounds: ClipBoundsCache,
}

impl Runtime {
    pub fn request_render_plan(
        &mut self,
        client: ClientId,
        source: QuerySource,
        scene: RenderScene,
        render: RenderSettings,
        output: RenderOutput,
    ) -> Result<JobId> {
        self.request_render(client, source, scene, render, output, Delivery::Plan)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request_render_preview(
        &mut self,
        client: ClientId,
        source: QuerySource,
        scene: RenderScene,
        render: RenderSettings,
        output: RenderOutput,
        frame: u32,
        view: RenderPreviewView,
    ) -> Result<JobId> {
        self.request_render(
            client,
            source,
            scene,
            render,
            output,
            Delivery::Preview { frame, view },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request_render_animation(
        &mut self,
        client: ClientId,
        source: QuerySource,
        scene: RenderScene,
        render: RenderSettings,
        output: RenderOutput,
        destination: &Path,
        overwrite: bool,
    ) -> Result<JobId> {
        self.session(client, source.session())?;
        let name = destination
            .file_name()
            .ok_or_else(|| error("INVALID_DESTINATION", "Output name is missing"))?;
        let parent = destination
            .parent()
            .ok_or_else(|| error("INVALID_DESTINATION", "Output parent is missing"))?;
        // Resolve the parent only. Check the final entry itself, including symlinks.
        let parent = self
            .project_io
            .normalize_path(parent)
            .map_err(|e| error("INVALID_DESTINATION", &e.message))?;
        let path = parent.join(name);
        if !parent.is_dir() {
            return Err(error("INVALID_DESTINATION", "Output parent must exist"));
        }
        if self
            .paths
            .keys()
            .chain(self.reservations.keys())
            .any(|p| overlaps(p, &path))
            || self
                .sessions
                .values()
                .flat_map(|session| &session.protected_paths)
                .any(|p| overlaps(p, &path))
        {
            return Err(error(
                "PROJECT_BUSY",
                "Output overlaps a source project or pending job",
            ));
        }
        if let Ok(info) = std::fs::symlink_metadata(&path) {
            if info.file_type().is_symlink() {
                return Err(error("INVALID_DESTINATION", "Output is a symlink"));
            }
            if !overwrite {
                return Err(error("DESTINATION_EXISTS", "Output already exists"));
            }
        }
        self.request_render(
            client,
            source,
            scene,
            render,
            output,
            Delivery::Export(Destination { path, overwrite }),
        )
    }

    fn request_render(
        &mut self,
        client: ClientId,
        source: QuerySource,
        scene: RenderScene,
        render: RenderSettings,
        output: RenderOutput,
        delivery: Delivery,
    ) -> Result<JobId> {
        let snapshot = self.capture(client, source)?;
        tasks::sampling_admission(&snapshot)?;
        let document = snapshot.snapshot.document();
        let clip = match &scene {
            RenderScene::Clip { clip } => Some(
                document
                    .motion(clip)
                    .ok_or_else(|| error("MISSING_MOTION", clip))?,
            ),
            RenderScene::Playback {
                motions,
                expressions,
                inputs,
                ..
            } => {
                if motions
                    .len()
                    .saturating_add(expressions.len())
                    .saturating_add(inputs.len())
                    > 256
                {
                    return Err(error("RESOURCE_LIMIT", "Playback activation limit"));
                }
                None
            }
        };
        let schedule = Schedule::new(render.fps, render.range, clip, render.exact_loop)?;
        if matches!(delivery, Delivery::Preview { frame, .. } if frame >= schedule.time.frame_count)
        {
            return Err(error(
                "INVALID_FRAME",
                "Preview frame is outside the output range",
            ));
        }
        let mut plan = RenderPlan {
            version: RENDER_EXPORT_VERSION,
            source,
            content: snapshot.snapshot.content_id(),
            scene,
            output,
            time: schedule.time,
            view: None,
            textures: None,
            estimated_workspace_bytes: BASE_WORKSPACE as u64,
            estimated_output_bytes: 0,
            supported: false,
            movie: None,
            alternatives: vec![],
            issues: schedule.issues.clone(),
        };
        let includes_audio = |id: &str| {
            document
                .motion_registrations()
                .any(|r| r.clip_id == id && r.sound.is_some())
                || document.motion(id).is_some_and(|clip| {
                    clip.events.iter().any(|event| {
                        event
                            .skeletal
                            .as_ref()
                            .is_some_and(|event| event.audio.is_some())
                    })
                })
        };
        let has_audio = match &plan.scene {
            RenderScene::Clip { clip } => includes_audio(clip),
            RenderScene::Playback { motions, .. } => {
                motions.iter().any(|(clip, _)| includes_audio(clip))
            }
        };
        if has_audio {
            issue(
                &mut plan,
                "AUDIO_OMITTED",
                "Export has no audio track",
                false,
            );
        }
        let sources = zipzi_observe::planning::texture_sources(document)
            .map_err(|e| error(&e.code, &e.message))?;
        // Admission accounts for base levels, mips and conversion workspace.
        let texture_budget = (self.limits.task_bytes as u64) / 4;
        let textures = zipzi_observe::planning::plan_textures(
            sources,
            render.textures.clone(),
            texture_budget,
        )
        .map_err(|e| error(&e.code, &e.message))?;
        match textures {
            ObservationTexturePlanning::Ready { plan: textures } => plan.textures = Some(textures),
            ObservationTexturePlanning::InsufficientBudget {
                minimum_required_rgba_bytes,
                effective_max_rgba_bytes,
                ..
            } => {
                issue(&mut plan, "TEXTURE_BUDGET",
                    format!("Textures require {minimum_required_rgba_bytes} RGBA bytes; budget is {effective_max_rgba_bytes}"), true);
            }
        }
        let result_limit = match delivery {
            Delivery::Preview { .. } => self.limits.result_bytes,
            _ => RESULT_LIMIT.min(self.limits.result_bytes),
        };
        let leases = self.admit_job(TaskBudget {
            workspace_bytes: BASE_WORKSPACE,
            result_bytes: if matches!(delivery, Delivery::Preview { .. }) {
                0
            } else {
                result_limit
            },
        })?;
        let target = match &delivery {
            Delivery::Export(destination) => Some(destination.path.clone()),
            _ => None,
        };
        let progress = Arc::new(Mutex::new(RenderProgress {
            phase: RenderPhase::Planning,
            rendered: 0,
            encoded: 0,
            total: plan.time.frame_count,
        }));
        Ok(self.enqueue(
            client,
            source,
            Task::Render {
                snapshot,
                job: Box::new(RenderJob {
                    schedule,
                    settings: render,
                    plan,
                    delivery,
                    result_limit,
                    texture_budget,
                    progress,
                    #[cfg(feature = "gpu-observation")]
                    clip_bounds: self.clip_bounds.clone(),
                }),
            },
            leases,
            target,
        ))
    }
}

fn overlaps(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

fn issue(plan: &mut RenderPlan, code: &str, message: impl Into<String>, blocking: bool) {
    plan.issues.push(RenderIssue {
        code: code.into(),
        message: message.into(),
        blocking,
    });
}

impl RenderJob {
    pub(crate) fn kind(&self) -> TaskKind {
        if matches!(self.delivery, Delivery::Export(_)) {
            TaskKind::Export
        } else {
            TaskKind::Read
        }
    }

    pub(crate) fn run(
        mut self,
        snapshot: &SourcedSnapshot,
        workspace: &zipzi_project::TransferReservation,
        result_lease: Arc<zipzi_project::TransferReservation>,
        cancel: &Cancellation,
    ) -> Result<Output> {
        #[cfg(feature = "gpu-observation")]
        if let Delivery::Preview { frame, view } = self.delivery {
            return self.preview(snapshot, workspace, result_lease, frame, view, cancel);
        }
        #[cfg(feature = "gpu-observation")]
        let prepared = match self.prepare(snapshot, workspace, cancel) {
            Ok(prepared) => Some(prepared),
            Err(e) => {
                cancel.check()?;
                issue(&mut self.plan, &e.code, e.message, true);
                None
            }
        };
        #[cfg(not(feature = "gpu-observation"))]
        {
            let _ = (snapshot, workspace, &self.schedule, &self.settings);
            if let Delivery::Preview { view, .. } = self.delivery {
                let _ = view;
                return Err(error("GPU_UNAVAILABLE", "Host has no GPU render service"));
            }
            issue(
                &mut self.plan,
                "GPU_UNAVAILABLE",
                "Host has no GPU render service",
                true,
            );
        }
        self.plan.supported = !self.plan.issues.iter().any(|issue| issue.blocking);
        let Delivery::Export(destination) = std::mem::replace(&mut self.delivery, Delivery::Plan)
        else {
            cancel.check()?;
            check_result_size(&self.plan, self.result_limit)?;
            return Ok(Output::RenderPlan(RenderResult::new(
                self.plan,
                result_lease,
            )));
        };
        if let Some(problem) = self.plan.issues.iter().find(|issue| issue.blocking) {
            return Err(error(&problem.code, &problem.message));
        }
        #[cfg(feature = "gpu-observation")]
        {
            self.render(
                snapshot,
                destination,
                prepared.expect("supported render"),
                result_lease,
                cancel,
            )
        }
        #[cfg(not(feature = "gpu-observation"))]
        {
            let _ = destination;
            unreachable!("GPU-unavailable planning always records a blocking issue")
        }
    }
}

/// Bound wire metadata before handing it back or committing a published file.
fn check_result_size(value: &impl serde::Serialize, limit: usize) -> Result<()> {
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.checked_sub(bytes.len()).ok_or_else(|| {
                std::io::Error::other("Render metadata exceeds the host result bound")
            })?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Counter(limit), value).map_err(|e| error("RESULT_LIMIT", &e.to_string()))
}

#[cfg(feature = "gpu-observation")]
impl RenderJob {
    fn report(&self, phase: RenderPhase, rendered: u32, encoded: u32) {
        *self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = RenderProgress {
            phase,
            rendered,
            encoded,
            total: self.plan.time.frame_count,
        };
    }

    fn record_view(&mut self, request: &zipzi_observe::RenderRequest) -> Result<()> {
        let mapping = request.mapping().map_err(tasks::observation_error)?;
        let roi = mapping.visible_roi;
        self.plan.view = Some(RenderView {
            width: request.width,
            height: request.height,
            roi: [roi.x0, roi.y0, roi.x1, roi.y1],
            pixels_per_unit: mapping.scale,
        });
        Ok(())
    }

    fn reserve_frame_workspace(
        &mut self,
        request: &zipzi_observe::RenderRequest,
        workspace: &zipzi_project::TransferReservation,
    ) -> Result<()> {
        let pixel_bytes = u64::from(request.width) * u64::from(request.height);
        let mut retained_texture_bytes = 0u64;
        let mut upload_transient_bytes = 0u64;
        if let Some(textures) = &self.plan.textures {
            retained_texture_bytes = textures
                .render_rgba_bytes
                .saturating_add(textures.estimated_mipmap_bytes);
            for target in &textures.textures {
                let size = target.render_size;
                let base = u64::from(size.width) * u64::from(size.height) * 4;
                let mips = zipzi_observe::planning::estimated_mipmap_bytes(size)
                    .map_err(tasks::observation_error)?;
                if size != target.source.source_size {
                    retained_texture_bytes = retained_texture_bytes.saturating_add(base);
                }
                // Upload generates straight mips and premultiplied copies for
                // one texture at a time. Original source pixels are already
                // accounted for by the captured ResourceView's image lease.
                upload_transient_bytes =
                    upload_transient_bytes.max(base.saturating_add(mips.saturating_mul(2)));
            }
            if cfg!(any(
                feature = "wgpu-backend",
                not(any(target_os = "macos", target_os = "windows"))
            )) {
                upload_transient_bytes = upload_transient_bytes.saturating_add(
                    textures
                        .render_rgba_bytes
                        .saturating_add(textures.estimated_mipmap_bytes),
                );
            }
        }
        let working_bytes = pixel_bytes
            .checked_mul(32)
            .map(|frame| frame.max(upload_transient_bytes))
            .and_then(|bytes| bytes.checked_add(retained_texture_bytes))
            .and_then(|bytes| bytes.checked_add(BASE_WORKSPACE as u64))
            .ok_or_else(|| error("RESOURCE_LIMIT", "Render workspace size overflow"))?;
        self.plan.estimated_workspace_bytes =
            self.plan.estimated_workspace_bytes.max(working_bytes);
        workspace.ensure_at_least(usize::try_from(working_bytes).map_err(|_| {
            error(
                "RESOURCE_LIMIT",
                "Render workspace size cannot be represented on this host",
            )
        })?)
    }

    fn resolve_view(
        &mut self,
        snapshot: &SourcedSnapshot,
        workspace: &zipzi_project::TransferReservation,
        observer: &mut zipzi_observe::Observer,
        cancel: &Cancellation,
    ) -> Result<(
        zipzi_observe::RenderRequest,
        Option<zipzi_observe::PreparedObservationTextures>,
    )> {
        if !matches!(self.settings.framing, RenderFraming::AutoFit { .. }) {
            return Ok((scene::view(&self.settings, &self.plan.output, None)?, None));
        }
        let key = match &self.plan.scene {
            RenderScene::Clip { clip } => Some(ClipBoundsKey {
                source: self.plan.source,
                content: self.plan.content,
                clip: clip.clone(),
                start: self.plan.time.start_seconds,
                fps: self.plan.time.fps,
                frame_count: self.plan.time.frame_count,
                textures: self.settings.textures.clone(),
            }),
            RenderScene::Playback { .. } => None,
        };
        let cached = self
            .clip_bounds
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(previous, _)| key.as_ref() == Some(previous))
            .map(|(_, bounds)| *bounds);
        if let Some(bounds) = cached {
            return Ok((
                scene::view(&self.settings, &self.plan.output, Some(bounds))?,
                None,
            ));
        }
        let edge = scene::BOUNDS_EDGE;
        let probe = scene::surface(
            edge,
            edge,
            zipzi_observe::ModelRoi {
                x0: 0.,
                y0: 0.,
                x1: 1.,
                y1: 1.,
            },
        );
        self.reserve_frame_workspace(&probe, workspace)?;
        let textures = self.textures(snapshot, cancel)?;
        let player = scene::Evaluator::new(snapshot, &self.plan.scene)?;
        let bounds = scene::content_bounds(player, &self.schedule, observer, &textures, cancel)?;
        cancel.check()?;
        if let Some(key) = key {
            *self.clip_bounds.lock().unwrap() = Some((key, bounds));
        }
        Ok((
            scene::view(&self.settings, &self.plan.output, Some(bounds))?,
            Some(textures),
        ))
    }

    fn prepare(
        &mut self,
        snapshot: &SourcedSnapshot,
        workspace: &zipzi_project::TransferReservation,
        cancel: &Cancellation,
    ) -> Result<Prepared> {
        use zipzi_observe::{Observer, ObserverConfig};
        let mut observer = Observer::for_export(ObserverConfig {
            width: 1,
            height: 1,
        })
        .map_err(tasks::observation_error)?;
        let (request, textures) = self.resolve_view(snapshot, workspace, &mut observer, cancel)?;
        self.record_view(&request)?;
        self.reserve_frame_workspace(&request, workspace)
            .map_err(|e| {
                if e.code == "BUDGET_EXCEEDED" {
                    error(
                        &e.code,
                        &format!("The {} × {} output exceeds available working memory. Lower the pixel density or choose smaller output dimensions.",
                            request.width, request.height),
                    )
                } else {
                    e
                }
            })?;
        let png_capacity = zipzi_core::image::rgba_png_capacity(request.width, request.height)?;
        self.plan.estimated_output_bytes = (png_capacity as u64)
            .checked_mul(u64::from(self.plan.time.frame_count))
            .ok_or_else(|| error("RESOURCE_LIMIT", "Sequence size overflow"))?;
        cancel.check()?;
        if observer.needs_tiles(request.width, request.height) {
            let mut evaluator = scene::Evaluator::new(snapshot, &self.plan.scene)?;
            for frame in 0..self.plan.time.frame_count {
                let pose = evaluator.capture(self.schedule.sample_seconds(frame), cancel)?;
                observer
                    .check_scene_surface(&pose, &request)
                    .map_err(|e| {
                        error(
                            &e.code,
                            &format!("{} × {}: {}. Lower the pixel density or choose smaller output dimensions.",
                                request.width, request.height, e.message),
                        )
                    })?;
            }
        }
        let mut movie = None;
        if let RenderOutput::Movie {
            background, codec, ..
        } = self.plan.output
        {
            self.plan.alternatives.push(RenderOutput::Frames {
                background: Some(background),
            });
            if request.width % 2 != 0 || request.height % 2 != 0 {
                issue(
                    &mut self.plan,
                    "ENCODER_ALIGNMENT",
                    format!(
                        "4:2:0 requires even dimensions. Closest candidate is {} × {}.",
                        request.width - request.width % 2 + u32::from(request.width == 1) * 2,
                        request.height - request.height % 2 + u32::from(request.height == 1) * 2,
                    ),
                    true,
                );
            } else if !self.plan.issues.iter().any(|issue| issue.blocking) {
                let spec = movie::Spec::new(
                    self.plan.view.expect("resolved view"),
                    self.plan.time.fps,
                    &self.plan.output,
                )?;
                self.plan.estimated_output_bytes =
                    (f64::from(spec.bitrate) * self.plan.time.display_seconds / 8.).ceil() as u64;
                match movie::probe(spec, cancel) {
                    Ok(()) => {
                        movie = Some(spec);
                        self.plan.movie = Some(spec.config());
                        if codec == RenderCodec::Hevc {
                            issue(
                                &mut self.plan,
                                "HEVC_COMPATIBILITY",
                                "Playback requires a device and player with HEVC support",
                                false,
                            );
                        }
                    }
                    Err(e) => {
                        cancel.check()?;
                        issue(&mut self.plan, &e.code, format!(
                            "{codec:?} cannot encode {} × {} on this device. Choose a smaller output or PNG sequence. ({})",
                            request.width, request.height, e.message,
                        ), true);
                    }
                }
            }
        }
        Ok(Prepared {
            request,
            observer,
            textures,
            movie,
        })
    }

    fn textures(
        &self,
        snapshot: &SourcedSnapshot,
        cancel: &Cancellation,
    ) -> Result<zipzi_observe::PreparedObservationTextures> {
        use zipzi_observe::{ObservationCaptureLimits, PreparedObservationTextures};
        let textures = self
            .plan
            .textures
            .as_ref()
            .ok_or_else(|| error("TEXTURE_BUDGET", "Render texture plan exceeds its budget"))?;
        PreparedObservationTextures::from_snapshot(
            snapshot,
            textures,
            ObservationCaptureLimits {
                max_frames: 1,
                max_rgba_bytes: self.texture_budget,
                png: zipzi_core::image::PngDecodeLimits {
                    max_encoded_bytes: 64 << 20,
                    max_workspace_bytes: 256 << 20,
                },
            },
            false,
            &cancel.conversion_control(),
        )
        .map_err(tasks::observation_error)
    }

    fn preview(
        mut self,
        snapshot: &SourcedSnapshot,
        workspace: &zipzi_project::TransferReservation,
        result_lease: Arc<zipzi_project::TransferReservation>,
        frame: u32,
        view: RenderPreviewView,
        cancel: &Cancellation,
    ) -> Result<Output> {
        use zipzi_observe::{Observer, ObserverConfig};
        let mut observer = Observer::for_export(ObserverConfig {
            width: 1,
            height: 1,
        })
        .map_err(tasks::observation_error)?;
        let (mut request, textures) =
            self.resolve_view(snapshot, workspace, &mut observer, cancel)?;
        let region = match view {
            RenderPreviewView::Fit { width, height } => {
                if width == 0 || height == 0 {
                    return Err(error("INVALID_VIEW", "Preview dimensions must be positive"));
                }
                let mapping = request.mapping().map_err(tasks::observation_error)?;
                let scale = (f64::from(width) / f64::from(request.width))
                    .min(f64::from(height) / f64::from(request.height))
                    .min(1.);
                request.width = (f64::from(request.width) * scale).round().max(1.) as u32;
                request.height = (f64::from(request.height) * scale).round().max(1.) as u32;
                request.roi = mapping.visible_roi;
                [0, 0, request.width, request.height]
            }
            RenderPreviewView::Original {
                region: [x0, y0, x1, y1],
            } => {
                if x0 >= x1 || y0 >= y1 || x1 > request.width || y1 > request.height {
                    return Err(error(
                        "INVALID_VIEW",
                        "Preview region must fit inside the planned frame",
                    ));
                }
                [x0, y0, x1, y1]
            }
        };
        let [x0, y0, x1, y1] = region;
        let (width, height) = (x1 - x0, y1 - y0);
        let png_capacity = zipzi_core::image::rgba_png_capacity(width, height)?;
        if png_capacity > self.result_limit {
            return Err(error(
                "RESOURCE_LIMIT",
                "Preview exceeds the host result size; choose a smaller region",
            ));
        }
        result_lease.ensure_at_least(png_capacity)?;
        self.reserve_frame_workspace(&request, workspace)?;
        let textures = match textures {
            Some(textures) => textures,
            None => self.textures(snapshot, cancel)?,
        };
        let mut player = scene::Evaluator::new(snapshot, &self.plan.scene)?;
        let pose = player.capture(self.schedule.sample_seconds(frame), cancel)?;
        let rgba = observer
            .render_scene(&pose, &textures, &request, &cancel.conversion_control())
            .map_err(tasks::observation_error)?;
        let mut rgba = if width == request.width && height == request.height {
            rgba
        } else {
            let stride = request.width as usize * 4;
            let mut crop = Vec::with_capacity(width as usize * height as usize * 4);
            for row in y0 as usize..y1 as usize {
                cancel.check()?;
                crop.extend_from_slice(
                    &rgba[row * stride + x0 as usize * 4..row * stride + x1 as usize * 4],
                );
            }
            crop
        };
        let background = match self.plan.output {
            RenderOutput::Frames { background } => background,
            RenderOutput::Movie { background, .. } => Some(background),
        };
        pixels::straighten(&mut rgba, background, cancel)?;
        let png = zipzi_observe::encode_render_png(width, height, &rgba)
            .map_err(tasks::observation_error)?;
        cancel.check()?;
        Ok(Output::Read(ReadResult::new(
            snapshot.source,
            png,
            result_lease,
        )))
    }

    fn render(
        mut self,
        snapshot: &SourcedSnapshot,
        destination: Destination,
        Prepared {
            request,
            mut observer,
            textures,
            movie,
        }: Prepared,
        result_lease: Arc<zipzi_project::TransferReservation>,
        cancel: &Cancellation,
    ) -> Result<Output> {
        let count = self.plan.time.frame_count;
        let parent = destination.path.parent().expect("admitted destination");
        if let Some(free) = disk::available(parent)? {
            if free == 0 {
                return Err(error(
                    "DISK_FULL",
                    "Insufficient space to start writing the output",
                ));
            }
            if free < self.plan.estimated_output_bytes {
                let estimated = self.plan.estimated_output_bytes;
                issue(&mut self.plan, "DISK_ESTIMATE", format!(
                    "The destination reports {free} free bytes; the estimated output is {estimated} bytes."
                ), false);
            }
        }
        self.report(RenderPhase::Preparing, 0, 0);
        let mut evaluator = scene::Evaluator::new(snapshot, &self.plan.scene)?;
        let control = cancel.conversion_control();
        let textures = match textures {
            Some(textures) => textures,
            None => self.textures(snapshot, cancel)?,
        };
        let mut sink = FrameSink::new(&destination.path, &self.plan.output, movie)?;
        self.report(RenderPhase::Rendering, 0, 0);
        for index in 0..count {
            cancel.check()?;
            let at_frame = |stage: &str, e: zipzi_sdk::Status| {
                if cancel.is_cancelled() {
                    error("CANCELLED", "Task cancelled")
                } else {
                    error(&e.code, &format!("{stage} frame {index}: {}", e.message))
                }
            };
            let pose = evaluator
                .capture(self.schedule.sample_seconds(index), cancel)
                .map_err(|e| at_frame("Evaluate", e))?;
            let mut rgba = observer
                .render_scene(&pose, &textures, &request, &control)
                .map_err(|e| at_frame("Render", tasks::observation_error(e)))?;
            self.report(RenderPhase::Rendering, index + 1, index);
            sink.write(&request, &mut rgba, index, cancel)
                .map_err(|e| at_frame("Encode or write", e))?;
            self.report(RenderPhase::Rendering, index + 1, index + 1);
        }
        if matches!(&sink, FrameSink::Movie { .. }) {
            self.report(RenderPhase::Draining, count, count);
        }
        let staged = sink.finish(count, cancel)?;
        self.report(RenderPhase::Publishing, count, count);
        let mut receipt = RenderReceipt {
            plan: self.plan,
            destination: destination.path,
            backend: observer.backend_name().into(),
            textures: textures.texture_report().clone(),
            published: true,
            durable: false,
            warnings: vec![],
        };
        // Leave space for bounded durability warnings written after the commit point.
        check_result_size(&receipt, self.result_limit.saturating_sub(4096))?;
        let publication = staged.publish(&receipt, destination.overwrite, cancel)?;
        receipt.durable = publication.durable();
        receipt.warnings = publication.warnings;
        Ok(Output::RenderFinished(RenderResult::new(
            receipt,
            result_lease,
        )))
    }
}

#[cfg(feature = "gpu-observation")]
struct Prepared {
    request: zipzi_observe::RenderRequest,
    observer: zipzi_observe::Observer,
    textures: Option<zipzi_observe::PreparedObservationTextures>,
    movie: Option<movie::Spec>,
}

#[cfg(feature = "gpu-observation")]
enum FrameSink {
    Png {
        sequence: frames::Sequence,
        background: Option<[u8; 3]>,
    },
    // Drop the encoder before the unfinished staging directory.
    Movie {
        writer: movie::Writer,
        pixels: pixels::MoviePixels,
        stage: zipzi_project::StagedExport,
    },
}

#[cfg(feature = "gpu-observation")]
enum RenderStaging {
    Png(frames::Sequence),
    Movie(zipzi_project::StagedExport),
}

#[cfg(feature = "gpu-observation")]
impl FrameSink {
    fn new(destination: &Path, output: &RenderOutput, spec: Option<movie::Spec>) -> Result<Self> {
        match output {
            RenderOutput::Frames { background } => Ok(Self::Png {
                sequence: frames::Sequence::new(destination)?,
                background: *background,
            }),
            RenderOutput::Movie { .. } => {
                let spec = spec.expect("admitted movie configuration");
                let stage = zipzi_project::StagedExport::new(destination)?;
                let writer = movie::Writer::new(&stage.payload(), spec)?;
                let pixels = pixels::MoviePixels::new(spec)?;
                Ok(Self::Movie {
                    writer,
                    pixels,
                    stage,
                })
            }
        }
    }

    fn write(
        &mut self,
        request: &zipzi_observe::RenderRequest,
        rgba: &mut [u8],
        index: u32,
        cancel: &Cancellation,
    ) -> Result<()> {
        match self {
            Self::Png {
                sequence,
                background,
            } => {
                pixels::straighten(rgba, *background, cancel)?;
                let png = zipzi_observe::encode_render_png(request.width, request.height, rgba)
                    .map_err(tasks::observation_error)?;
                cancel.check()?;
                sequence.write(index, &png)
            }
            Self::Movie { writer, pixels, .. } => {
                writer.append(pixels.convert(rgba, cancel)?, index, cancel)
            }
        }
    }

    fn finish(self, count: u32, cancel: &Cancellation) -> Result<RenderStaging> {
        match self {
            Self::Png { sequence, .. } => Ok(RenderStaging::Png(sequence)),
            Self::Movie { writer, stage, .. } => {
                writer.finish(count, cancel)?;
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(stage.payload())
                    .and_then(|file| file.sync_all())
                    .map_err(|e| error("RENDER_IO", &e.to_string()))?;
                Ok(RenderStaging::Movie(stage))
            }
        }
    }
}

#[cfg(feature = "gpu-observation")]
impl RenderStaging {
    fn publish(
        self,
        receipt: &RenderReceipt,
        overwrite: bool,
        cancel: &Cancellation,
    ) -> Result<zipzi_project::Publication> {
        match self {
            Self::Png(sequence) => sequence.publish(receipt, overwrite, cancel),
            Self::Movie(stage) => stage.publish(
                overwrite,
                |_, metadata| {
                    if !metadata.is_file() {
                        return Err(error(
                            "INVALID_DESTINATION",
                            "A movie can only replace an existing file",
                        ));
                    }
                    Ok(())
                },
                || cancel.check(),
            ),
        }
    }
}
