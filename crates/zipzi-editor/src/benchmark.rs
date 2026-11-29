//! Opt-in window benchmark and nonblocking JSONL trace writer.
//! Synthetic events enter GPUI dispatch; they do not measure OS input delivery.
use super::*;
mod animation;
mod bone;
mod deformation;
mod first_frame;
pub(crate) mod parameter_overlay;
#[cfg(feature = "test-support")]
mod properties;
#[cfg(feature = "test-support")]
mod selection;
#[cfg(feature = "test-support")]
#[path = "../acceptance/timeline/variants.rs"]
mod timeline_variants;
use anyhow::{Context as _, ensure};
use std::{
    cell::Cell,
    fs::File,
    io::{BufWriter, Write},
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

struct Writer {
    sender: mpsc::SyncSender<Option<frame_trace::Event>>,
    thread: Mutex<Option<std::thread::JoinHandle<std::io::Result<()>>>>,
}
static WRITER: OnceLock<Writer> = OnceLock::new();
static STOPPED: AtomicBool = AtomicBool::new(false);
static LOST: AtomicU64 = AtomicU64::new(0);
static IN_SINK: AtomicU64 = AtomicU64::new(0);
// Explicit trace-mode path switches retain the historical GPUI baselines.
static METAL_MESH_OVERLAY: AtomicBool = AtomicBool::new(true);
static BATCH_MESH_EDGES: AtomicBool = AtomicBool::new(true);
static HIDE_MESH_EDGES: AtomicBool = AtomicBool::new(false);
static CONFIG: OnceLock<Config> = OnceLock::new();
static LAST_PRESENTED: AtomicU64 = AtomicU64::new(0);
thread_local! { static INJECTING_POINTER: Cell<bool> = const { Cell::new(false) }; }

struct Config {
    #[cfg(feature = "test-support")]
    timeline_fixture: Option<Mutex<Option<tempfile::TempDir>>>,
    model: PathBuf,
    samples: usize,
    warmup: usize,
    hz: u32,
    parameters_only: bool,
    navigation_only: bool,
    regular_deformers: Option<bool>,
    deformations: bool,
    mesh_only: bool,
    mesh_transforms: bool,
    drag_wide: bool,
    input_burst: usize,
    manual_mesh: bool,
    bone_drags: bool,
    bone_param_drags: bool,
    animation_bone_drags: bool,
    animation: bool,
    properties: bool,
    deformer_selection: bool,
    ui_only: bool,
    vertices: usize,
    mesh: Option<String>,
    warp: Option<String>,
    rotation: Option<String>,
}

#[cfg(target_os = "windows")]
fn clock_alignment() -> anyhow::Result<serde_json::Value> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    let mut frequency = 0i64;
    ensure!(
        unsafe { QueryPerformanceFrequency(&mut frequency) } != 0 && frequency > 0,
        "QueryPerformanceFrequency failed"
    );
    let before = frame_trace::now_ns();
    let mut qpc = 0i64;
    let ok = unsafe { QueryPerformanceCounter(&mut qpc) };
    let after = frame_trace::now_ns();
    ensure!(ok != 0 && qpc >= 0, "QueryPerformanceCounter failed");
    Ok(serde_json::json!({"qpc": qpc, "frequency": frequency,
        "trace_ns_before": before, "trace_ns_after": after}))
}

#[cfg(not(target_os = "windows"))]
fn clock_alignment() -> anyhow::Result<serde_json::Value> {
    Ok(serde_json::Value::Null)
}

pub fn init() -> anyhow::Result<()> {
    let automatic = std::env::var("ZIPZI_WINDOW_BENCH").is_ok_and(|s| s == "1");
    first_frame::init(automatic)?;
    let Some(path) = std::env::var_os("ZIPZI_FRAME_TRACE") else {
        ensure!(!automatic, "ZIPZI_WINDOW_BENCH requires ZIPZI_FRAME_TRACE");
        return Ok(());
    };
    parameter_overlay::init(automatic)?;
    for (name, valid) in [
        ("GPUI_TRACE_DRAWABLES", ["2", "3"]),
        ("GPUI_TRACE_DISPLAY_SYNC", ["0", "1"]),
        ("GPUI_TRACE_OFFSCREEN", ["0", "1"]),
        ("ZIPZI_TRACE_HIDE_MESH_EDGES", ["0", "1"]),
        ("ZIPZI_TRACE_BATCH_MESH_EDGES", ["0", "1"]),
    ] {
        if let Ok(value) = std::env::var(name) {
            ensure!(valid.contains(&value.as_str()), "invalid {name}");
        }
    }
    METAL_MESH_OVERLAY.store(
        std::env::var_os("ZIPZI_TRACE_BATCH_MESH_EDGES").is_none(),
        Ordering::Relaxed,
    );
    HIDE_MESH_EDGES.store(
        std::env::var("ZIPZI_TRACE_HIDE_MESH_EDGES").is_ok_and(|v| v == "1"),
        Ordering::Relaxed,
    );
    BATCH_MESH_EDGES.store(
        !std::env::var("ZIPZI_TRACE_BATCH_MESH_EDGES").is_ok_and(|v| v == "0"),
        Ordering::Relaxed,
    );
    if automatic {
        let number = |name: &str, fallback: usize| -> anyhow::Result<usize> {
            Ok(std::env::var(name)
                .map(|s| s.parse())
                .unwrap_or(Ok(fallback))?)
        };
        let samples = number("ZIPZI_BENCH_SAMPLES", 300)?;
        let warmup = number("ZIPZI_BENCH_WARMUP", 30)?;
        let hz = number("ZIPZI_BENCH_HZ", 120)?;
        ensure!(
            (1..=100_000).contains(&samples) && warmup <= 10_000,
            "invalid sample count"
        );
        ensure!((1..=1000).contains(&hz), "invalid benchmark frequency");
        #[allow(unused_mut)]
        let mut model = PathBuf::from(
            std::env::var_os("ZIPZI_BENCH_MODEL").context("ZIPZI_BENCH_MODEL is required")?,
        )
        .canonicalize()?;
        let parameters_only = std::env::var("ZIPZI_BENCH_PARAMETERS").is_ok_and(|s| s == "1");
        let navigation_only = std::env::var("ZIPZI_BENCH_NAVIGATION_ONLY").is_ok_and(|s| s == "1");
        let regular_deformers = std::env::var("ZIPZI_BENCH_REGULAR_DEFORMERS")
            .ok()
            .map(|value| match value.as_str() {
                "on" => Ok(true),
                "off" => Ok(false),
                _ => anyhow::bail!("ZIPZI_BENCH_REGULAR_DEFORMERS must be on or off"),
            })
            .transpose()?;
        let deformations = std::env::var("ZIPZI_BENCH_DEFORMATIONS").is_ok_and(|s| s == "1");
        let mesh_only = std::env::var("ZIPZI_BENCH_MESH_ONLY").is_ok_and(|s| s == "1");
        let mesh_transforms = std::env::var("ZIPZI_BENCH_MESH_TRANSFORMS").is_ok_and(|s| s == "1");
        let drag_wide = std::env::var("ZIPZI_BENCH_DRAG_WIDE").is_ok_and(|s| s == "1");
        let input_burst = number("ZIPZI_BENCH_INPUT_BURST", 1)?;
        let animation = std::env::var("ZIPZI_BENCH_ANIMATION").is_ok_and(|s| s == "1");
        let timeline_seek = animation
            && std::env::var("ZIPZI_BENCH_ANIMATION_DRAG").as_deref() == Ok("timeline_seek");
        ensure!(
            !mesh_only || deformations,
            "mesh-only requires deformations"
        );
        ensure!(
            (1..=16).contains(&input_burst)
                && (!drag_wide || mesh_only)
                && (input_burst == 1 || deformations || parameters_only || timeline_seek),
            "wide input requires mesh-only; burst requires deformations, parameters-only or Timeline Seek and must be 1..16"
        );
        let manual_mesh = std::env::var("ZIPZI_BENCH_MANUAL_MESH").is_ok_and(|s| s == "1");
        let bone_drags = std::env::var("ZIPZI_BENCH_BONE_DRAGS").is_ok_and(|s| s == "1");
        let bone_param_drags =
            std::env::var("ZIPZI_BENCH_BONE_PARAM_DRAGS").is_ok_and(|s| s == "1");
        let animation_bone_drags =
            std::env::var("ZIPZI_BENCH_ANIMATION_BONE_DRAGS").is_ok_and(|s| s == "1");
        let properties = std::env::var("ZIPZI_BENCH_PROPERTIES").is_ok_and(|s| s == "1");
        let deformer_selection =
            std::env::var("ZIPZI_BENCH_DEFORMER_SELECTION").is_ok_and(|s| s == "1");
        #[cfg(feature = "test-support")]
        let timeline_fixture = if let Ok(variant) = std::env::var("ZIPZI_BENCH_TIMELINE_VARIANT") {
            ensure!(
                animation && matches!(variant.as_str(), "Natural" | "Dense"),
                "Timeline variants require an animation workload and Natural/Dense"
            );
            let (assets, path, info) = timeline_variants::variants(&model)?;
            std::fs::write(
                PathBuf::from(&path).with_file_name("benchmark-fixture.json"),
                serde_json::to_vec_pretty(&info)?,
            )?;
            std::fs::write(
                PathBuf::from(&std::env::var_os("ZIPZI_FRAME_TRACE").unwrap())
                    .with_file_name("timeline-fixture.json"),
                serde_json::to_vec_pretty(&info)?,
            )?;
            model = path;
            Some(Mutex::new(Some(assets)))
        } else {
            None
        };
        let ui_only = std::env::var("ZIPZI_BENCH_UI_ONLY").is_ok_and(|s| s == "1");
        ensure!(
            !(properties || deformer_selection) || cfg!(feature = "test-support"),
            "properties and selection benchmarks require --features test-support"
        );
        ensure!(
            (parameters_only as u8
                + deformations as u8
                + mesh_transforms as u8
                + manual_mesh as u8
                + bone_drags as u8
                + bone_param_drags as u8
                + animation_bone_drags as u8
                + animation as u8
                + properties as u8
                + deformer_selection as u8
                + ui_only as u8)
                + first_frame::enabled() as u8
                <= 1,
            "choose one benchmark workload"
        );
        ensure!(
            !navigation_only
                || !(parameters_only
                    || deformations
                    || mesh_transforms
                    || manual_mesh
                    || bone_drags
                    || bone_param_drags
                    || animation_bone_drags
                    || animation
                    || properties
                    || deformer_selection
                    || ui_only),
            "navigation-only requires the default viewport workload"
        );
        #[cfg(feature = "test-support")]
        if properties {
            properties::selected_cases()?;
        }
        let vertices = number("ZIPZI_BENCH_VERTICES", 8)?;
        ensure!(
            (2..=10_000).contains(&vertices),
            "invalid multi-vertex count"
        );
        CONFIG
            .set(Config {
                #[cfg(feature = "test-support")]
                timeline_fixture,
                model,
                samples,
                warmup,
                hz: hz as u32,
                parameters_only,
                navigation_only,
                regular_deformers,
                deformations,
                mesh_only,
                mesh_transforms,
                drag_wide,
                input_burst,
                manual_mesh,
                bone_drags,
                bone_param_drags,
                animation_bone_drags,
                animation,
                properties,
                deformer_selection,
                ui_only,
                vertices,
                mesh: std::env::var("ZIPZI_BENCH_MESH").ok(),
                warp: std::env::var("ZIPZI_BENCH_WARP").ok(),
                rotation: std::env::var("ZIPZI_BENCH_ROTATION").ok(),
            })
            .ok();
    }
    // Refuse to overwrite an earlier run's measurements.
    let file = File::options().write(true).create_new(true).open(path)?;
    // Opt-in only. Bracket QPC with trace-clock reads so PresentMon's absolute
    // timestamps can be joined without estimating process startup duration.
    let clock_alignment = clock_alignment()?;
    let (sender, receiver) = mpsc::sync_channel::<Option<frame_trace::Event>>(65_536);
    let thread = std::thread::spawn(move || -> std::io::Result<()> {
        let mut out = BufWriter::new(file);
        let config = CONFIG.get();
        #[cfg(feature = "test-support")]
        let property_cases: Vec<_> = if config.is_some_and(|c| c.properties) {
            properties::selected_cases()
                .expect("validated property cases")
                .into_iter()
                .map(|(_, name)| name)
                .collect()
        } else {
            vec![]
        };
        #[cfg(not(feature = "test-support"))]
        let property_cases: Vec<&str> = vec![];
        #[cfg(feature = "test-support")]
        let property_workloads: Vec<_> = property_cases
            .iter()
            .map(|name| {
                210u64
                    + properties::CASES
                        .iter()
                        .position(|case| case == name)
                        .unwrap() as u64
            })
            .collect();
        #[cfg(not(feature = "test-support"))]
        let property_workloads: Vec<u64> = vec![];
        let mesh_drag = config.map(|c| {
            serde_json::json!({
                "mesh_only": c.mesh_only, "transforms": c.mesh_transforms,
                "wide": c.drag_wide, "input_burst": c.input_burst,
            })
        });
        writeln!(
            out,
            "{}",
            serde_json::json!({
                "type": "metadata", "schema": 1,
                "clock": if cfg!(target_os = "macos") { "mach_host_nanoseconds" } else { "monotonic_process_nanoseconds" },
                "platform": std::env::consts::OS,
                "clock_alignment": clock_alignment,
                "debug_assertions": cfg!(debug_assertions), "automatic": automatic,
                "gpui_backend": "gpui-fast",
                "view_retention": std::env::var("GPUI_VIEW_RETENTION").map_or(true, |v| v != "0"),
                "scroll_layers": std::env::var("GPUI_SCROLL_LAYERS").map_or(true, |v| v != "0"),
                "model": config.map(|c| c.model.display().to_string()),
                "samples": config.map(|c| c.samples), "warmup": config.map(|c| c.warmup),
                "parameters_only": config.map(|c| c.parameters_only),
                "regular_deformers": config.and_then(|c| c.regular_deformers),
                "ui_only": config.map(|c| c.ui_only),
                "first_frame": first_frame::enabled(),
                "parameter_overlay": parameter_overlay::metadata(),
                "manual_mesh": config.is_some_and(|c| c.manual_mesh),
                "mesh_drag": mesh_drag,
                "animation_drag": std::env::var("ZIPZI_BENCH_ANIMATION_DRAG").ok(),
                "properties": config.map(|c| c.properties),
                "deformer_selection": config.map(|c| c.deformer_selection),
                "selection_objects": std::env::var("ZIPZI_BENCH_SELECTION_OBJECTS").ok(),
                "property_cases": property_cases,
                "property_case": std::env::var("ZIPZI_BENCH_PROPERTY_CASE").ok(),
                "workloads": config.map(|c| if first_frame::enabled() { vec![10] } else if c.deformer_selection { vec![310] } else if c.ui_only { vec![0] } else if c.properties { property_workloads.clone() } else if c.animation { vec![9] } else if c.animation_bone_drags { bone::animation_workloads() } else if c.bone_param_drags { bone::parameter_workloads() } else if c.bone_drags { bone::workloads() } else if c.mesh_transforms { deformation::MESH_WORKLOADS.to_vec() } else if c.manual_mesh { vec![5] } else if c.mesh_only { vec![5, 6] } else if c.deformations { vec![5, 6, 7, 8] }
                    else if c.parameters_only { vec![4] } else if c.navigation_only { vec![1, 2] } else { vec![1, 2, 3] }),
                "multi_vertices": config.map(|c| c.vertices),
                "input_hz": config.map(|c| c.hz), "pid": std::process::id(),
                "diagnostics": {
                    "drawables": std::env::var("GPUI_TRACE_DRAWABLES").ok(),
                    "display_sync": std::env::var("GPUI_TRACE_DISPLAY_SYNC").ok(),
                    "offscreen": std::env::var("GPUI_TRACE_OFFSCREEN").ok(),
                    "default_worker_qos": std::env::var("ZIPZI_TRACE_DEFAULT_WORKER_QOS").is_ok_and(|v| v == "1"),
                    "hide_mesh_edges": HIDE_MESH_EDGES.load(Ordering::Relaxed),
                    "batch_mesh_edges": BATCH_MESH_EDGES.load(Ordering::Relaxed),
                    "metal_mesh_overlay": METAL_MESH_OVERLAY.load(Ordering::Relaxed),
                    "native_mesh_overlay": METAL_MESH_OVERLAY.load(Ordering::Relaxed),
                    "native_canvas_overlay": METAL_MESH_OVERLAY.load(Ordering::Relaxed),
                },
            })
        )?;
        loop {
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(Some(event)) => {
                    let fields: serde_json::Map<_, _> = event
                        .fields
                        .into_iter()
                        .map(|(key, value)| (key.to_owned(), value.into()))
                        .collect();
                    writeln!(
                        out,
                        "{}",
                        serde_json::json!({
                            "type": "event", "at_ns": event.at_ns, "id": event.id,
                            "stage": event.stage, "fields": fields,
                        })
                    )?;
                }
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => out.flush()?,
            }
        }
        writeln!(
            out,
            "{}",
            serde_json::json!({"type": "end", "lost_events": LOST.load(Ordering::Relaxed)})
        )?;
        out.flush()
    });
    WRITER
        .set(Writer {
            sender,
            thread: Mutex::new(Some(thread)),
        })
        .ok();
    ensure!(
        frame_trace::install(|event| {
            first_frame::observe(&event);
            if event.stage == "presented" {
                LAST_PRESENTED.fetch_max(event.at_ns, Ordering::Relaxed);
            }
            IN_SINK.fetch_add(1, Ordering::SeqCst);
            if !STOPPED.load(Ordering::SeqCst) {
                if let Some(writer) = WRITER.get() {
                    if writer.sender.try_send(Some(event)).is_err() {
                        LOST.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            IN_SINK.fetch_sub(1, Ordering::SeqCst);
        }),
        "frame trace sink already installed"
    );
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn native_canvas_overlay() -> bool {
    METAL_MESH_OVERLAY.load(Ordering::Relaxed)
}

pub fn batch_mesh_edges() -> bool {
    BATCH_MESH_EDGES.load(Ordering::Relaxed)
}

pub fn hide_mesh_edges() -> bool {
    HIDE_MESH_EDGES.load(Ordering::Relaxed)
}

// AppKit may deliver an unpressed hover move between synthetic drag samples.
// Scripted pointer events own the editor during an automatic benchmark.
// Manual tracing and ordinary editor sessions keep all native mouse behavior.
pub fn ignore_native_pointer_event() -> bool {
    CONFIG.get().is_some() && !INJECTING_POINTER.get()
}

fn dispatch_pointer(
    window: &mut Window,
    event: PlatformInput,
    cx: &mut App,
) -> DispatchEventResult {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            INJECTING_POINTER.set(self.0);
        }
    }
    let _restore = Restore(INJECTING_POINTER.replace(true));
    window.dispatch_event(event, cx)
}

pub fn finish() {
    if STOPPED.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(writer) = WRITER.get() {
        // Finish only after callbacks that observed the open sink have enqueued.
        while IN_SINK.load(Ordering::SeqCst) != 0 {
            std::thread::yield_now();
        }
        let _ = writer.sender.send(None);
        if let Some(thread) = writer.thread.lock().unwrap().take() {
            match thread.join() {
                Ok(Ok(())) => {}
                error => eprintln!("frame trace writer failed: {error:?}"),
            }
        }
    }
    #[cfg(feature = "test-support")]
    if let Some(fixture) = CONFIG
        .get()
        .and_then(|config| config.timeline_fixture.as_ref())
    {
        fixture.lock().unwrap().take();
    }
}

pub fn start(view: &mut EditorView, window: &mut Window, cx: &mut Context<EditorView>) {
    let Some(config) = CONFIG.get() else {
        return;
    };
    if first_frame::enabled() {
        first_frame::start(view, window, cx, config);
        return;
    }
    let request = if config
        .model
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("skel"))
    {
        LoadRequest::Spine(config.model.clone())
    } else if config.model.to_string_lossy().ends_with(".model3.json") {
        LoadRequest::Model3(config.model.clone())
    } else if config.model.extension().is_some_and(|s| s == "cmo3") {
        LoadRequest::Cubism(config.model.clone())
    } else {
        LoadRequest::Open(config.model.clone())
    };
    let task = match view.editor.prepare_load(request) {
        Ok(Some(task)) => task,
        other => {
            eprintln!(
                "benchmark could not prepare model: {}",
                other
                    .err()
                    .map_or_else(|| "no load task".into(), |e| e.to_string())
            );
            frame_trace::emit(frame_trace::next_id(), "benchmark_failed", &[]);
            cx.defer(|cx| {
                finish();
                cx.quit();
            });
            return;
        }
    };
    let runtime = view.editor.runtime_host();
    let host = view.host.clone();
    cx.spawn_in(window, async move |view, cx| {
        let result: anyhow::Result<()> = async {
            let executor = cx.background_executor().clone();
            let mut completion = executor.spawn(async move { task.run() }).await;
            completion.publish(&runtime);
            if let Some(host) = &host {
                host.completed();
            }
            view.update_in(cx, |view, window, cx| -> anyhow::Result<()> {
                view.editor.finish_load(completion)?;
                if !(config.bone_drags || config.bone_param_drags || config.animation_bone_drags) && let Some(layer) = view
                    .editor
                    .layers()
                    .into_iter()
                    .find(|l| l.visible && l.vertices > 0)
                {
                    view.editor.execute(EditorCommand::Select(layer.id))?;
                }
                view.refresh_document(window, cx);
                window.activate_window();
                cx.activate(true);
                Ok(())
            })??;
            // Await a usable frame, not just import completion. First uploads are cold work.
            let ready_deadline = Instant::now() + Duration::from_secs(30);
            loop {
                executor.timer(Duration::from_millis(25)).await;
                if view.update_in(cx, |v, _, _| v.modeling_frame().is_some())? {
                    break;
                }
                ensure!(
                    Instant::now() < ready_deadline,
                    "timed out waiting for first preview"
                );
            }
            executor.timer(Duration::from_millis(500)).await;
            if config.animation_bone_drags {
                bone::run_animation(&view, cx, config).await?;
                executor.timer(Duration::from_secs(2)).await;
                frame_trace::emit(frame_trace::next_id(), "benchmark_done", &[]);
                return Ok(());
            }
            if config.bone_param_drags {
                bone::run_parameter_bound(&view, cx, config).await?;
                executor.timer(Duration::from_secs(2)).await;
                frame_trace::emit(frame_trace::next_id(), "benchmark_done", &[]);
                return Ok(());
            }
            if config.bone_drags {
                bone::run(&view, cx, config).await?;
                executor.timer(Duration::from_secs(2)).await;
                frame_trace::emit(frame_trace::next_id(), "benchmark_done", &[]);
                return Ok(());
            }
            #[cfg(feature = "test-support")]
            if config.deformer_selection {
                selection::run(&view, cx, config).await?;
                frame_trace::emit(frame_trace::next_id(), "benchmark_done", &[]);
                return Ok(());
            }
            if config.parameters_only {
                view.update_in(cx, |view, window, cx| {
                    parameter_overlay::prepare(view, window, cx)
                })??;
                executor.timer(Duration::from_millis(500)).await;
            }
            if let Some(visible) = config.regular_deformers {
                view.update_in(cx, |view, _, cx| -> anyhow::Result<()> {
                    let binding = view.modeling_frame().context("no displayed canvas")?.canvas.version.binding;
                    let history = view.editor.document().context("no document")?.history_lengths();
                    let evaluations = view.editor.evaluation_count();
                    for kind in [zipzi_editor_core::ControlKind::Warp, zipzi_editor_core::ControlKind::Rotation] {
                        view.editor.set_regular_deformers_visible(binding, kind, visible);
                        ensure!(view.editor.regular_deformers_visible(binding, kind) == visible,
                            "deformer visibility did not change");
                    }
                    ensure!(view.editor.evaluation_count() == evaluations
                        && view.editor.document().unwrap().history_lengths() == history,
                        "deformer display toggle changed model evaluation or history");
                    let overlay = view.editor.overlay();
                    let audit = serde_json::json!({
                        "visible": visible, "history": history, "evaluations": evaluations,
                        "selected_objects": view.editor.document().unwrap().context().selections,
                        "mesh_vertices": overlay.vertices.len(), "mesh_edges": overlay.lines.len(),
                        "mesh_boundary_edges": overlay.accent_lines.len(),
                        "unselected_warp_outlines": overlay.deformers.iter().filter(|d|
                            d.kind == zipzi_editor_core::ControlKind::Warp && !d.selected).count(),
                        "unselected_rotation_bones": overlay.rotation_bones.iter().filter(|b| !b.selected).count(),
                    });
                    let trace = PathBuf::from(std::env::var_os("ZIPZI_FRAME_TRACE").unwrap());
                    std::fs::write(trace.with_file_name("deformer-audit.json"), serde_json::to_vec_pretty(&audit)?)?;
                    view.redraw(cx);
                    Ok(())
                })??;
                executor.timer(Duration::from_millis(250)).await;
            }
            #[cfg(feature = "test-support")]
            if config.properties {
                properties::run(&view, cx, config).await?;
                frame_trace::emit(frame_trace::next_id(), "benchmark_done", &[]);
                return Ok(());
            }
            let modes = if config.ui_only {
                0..=0u64
            } else if config.animation {
                animation::run(&view, cx, config).await?;
                1..=0u64
            } else if config.manual_mesh {
                5..=5u64
            } else if config.mesh_only {
                5..=6u64
            } else if config.deformations {
                5..=8u64
            } else if config.parameters_only {
                4..=4u64
            } else {
                1..=if config.navigation_only { 2u64 } else { 3u64 }
            };
            let modes = if config.mesh_transforms {
                deformation::MESH_WORKLOADS.to_vec()
            } else {
                modes.collect()
            };
            let mut fixed_mesh = None;
            for mode in modes {
                let center = view
                    .update_in(cx, |view, window, cx| {
                        view.editor.cancel_gesture();
                        view.redraw(cx);
                        view.dock
                            .as_ref()
                            .unwrap()
                            .active_viewport()
                            .read(cx)
                            .benchmark_center()
                            .map(|center| (center, window.is_visible()))
                    })?
                    .context("canvas has no measured bounds")?;
                ensure!(center.1, "benchmark window is hidden");
                let drag = if mode >= 5 {
                    // Pick from the restored model and viewport actually displayed.
                    let deadline = Instant::now() + Duration::from_secs(30);
                    while !view.update_in(cx, |view, _, _| deformation::frame_ready(view))? {
                        ensure!(
                            Instant::now() < deadline,
                            "timed out waiting for deformation fixture"
                        );
                        executor.timer(Duration::from_millis(25)).await;
                    }
                    Some(view.update_in(cx, |view, _, cx| {
                        deformation::prepare(view, mode, fixed_mesh.as_ref(), cx)
                    })??)
                } else {
                    None
                };
                let undo_count = if drag.is_some() {
                    Some(view.update_in(cx, |view, _, _| {
                        view.editor.document().unwrap().history_lengths().0
                    })?)
                } else {
                    None
                };
                let mesh_before = if config.mesh_transforms {
                    let drag = drag.as_ref().unwrap();
                    fixed_mesh = Some(drag.object.clone());
                    Some(view.update_in(cx, |view, _, _| drag.mesh_positions(view))??)
                } else {
                    None
                };
                let slider = if mode == 4 {
                    Some(
                        view.update_in(cx, |view, _, cx| {
                            view.dock
                                .as_ref()
                                .unwrap()
                                .parameters
                                .read(cx)
                                .benchmark_slider(cx)
                        })?
                        .context("parameters panel has no visible slider")?,
                    )
                } else {
                    None
                };
                if mode == 4 && parameter_overlay::parameter_input() == "number" {
                    view.update_in(cx, |v, _, cx| {
                        if let Some(number) = v.dock.as_ref().unwrap().parameters.read(cx).benchmark_number_input(cx) {
                            number.update(cx, |number, _| number.ignore_mouse_moves_when(Some(ignore_native_pointer_event)));
                        }
                    })?;
                }
                // Press the actual thumb: a fixed fraction can hit a keyframe
                // marker, which selects a value without starting a drag.
                let center = slider.map_or(center.0, |(_, thumb)| thumb);
                let center = drag.as_ref().map_or(center, |drag| drag.start);
                executor.timer(Duration::from_millis(250)).await;
                if let Some(drag) = &drag {
                    cx.update(|window, cx| {
                        deformation::select_components(&view, drag, window, cx)
                    })??;
                }
                if mode == 1 || mode == 4 || mode >= 5 {
                    cx.update(|window, cx| {
                        dispatch_pointer(
                            window,
                            MouseDownEvent {
                                button: if mode >= 4 {
                                    MouseButton::Left
                                } else {
                                    MouseButton::Middle
                                },
                                position: center,
                                click_count: 1,
                                modifiers: Default::default(),
                                first_mouse: false,
                            }
                            .to_platform_input(),
                            cx,
                        )
                    })?;
                }
                if config.mesh_transforms {
                    cx.update(|window, cx| {
                        dispatch_pointer(window, MouseMoveEvent {
                            position: center + point(px(1.), px(0.)),
                            pressed_button: Some(MouseButton::Left),
                            modifiers: Default::default(),
                        }.to_platform_input(), cx)
                    })?;
                    view.update_in(cx, |view, _, _| -> anyhow::Result<()> {
                        ensure!(
                            view.edit_error.is_none()
                                && view.editor.gesture_active()
                                && view.editor.overlay().active_gesture == Some(deformation::mesh_gesture(mode))
                                && !view.editor.document().unwrap().has_pending_edit(),
                            "mode {mode}: wrong canvas gesture or edit started below the drag threshold"
                        );
                        Ok(())
                    })??;
                }
                if mode == 4 && parameter_overlay::parameter_input() != "number" {
                    ensure!(
                        view.update_in(cx, |v, _, cx| v
                            .dock
                            .as_ref()
                            .unwrap()
                            .parameters
                            .read(cx)
                            .benchmark_slider_dragging())?,
                        "parameter benchmark did not start a slider drag"
                    );
                }
                let interval = Duration::from_secs_f64(1. / config.hz as f64);
                let mut deadline = Instant::now() + interval;
                if mode == 4 {
                    if let Ok(phase) = std::env::var("ZIPZI_BENCH_PHASE_US") {
                        ensure!(
                            config.hz == 120,
                            "phase diagnostic requires a 120 Hz input/display setup"
                        );
                        let phase_ns = phase
                            .parse::<u64>()?
                            .checked_mul(1000)
                            .context("input phase overflow")?;
                        let period = interval.as_nanos() as u64;
                        ensure!(phase_ns < period, "input phase exceeds one display period");
                        let reference = LAST_PRESENTED.load(Ordering::Relaxed);
                        ensure!(reference > 0, "no presentation phase reference");
                        let now = frame_trace::now_ns();
                        let elapsed = now
                            .checked_sub(reference)
                            .context("presentation reference is ahead of the host clock")?;
                        let delay = (phase_ns + period - elapsed % period) % period + 2 * period;
                        deadline = Instant::now() + Duration::from_nanos(delay);
                        frame_trace::emit(
                            frame_trace::next_id(),
                            "benchmark_input_phase",
                            &[
                                ("reference_ns", reference),
                                ("phase_ns", phase_ns),
                                ("period_ns", period),
                                ("target_ns", now + delay),
                            ],
                        );
                    }
                }
                let mut last_position = center;
                let motion_started = Instant::now();
                for sample in 0..config.samples + config.warmup {
                    if sample % config.input_burst == 0 {
                        executor
                            .timer(deadline.saturating_duration_since(Instant::now()))
                            .await;
                    }
                    let late_ns = Instant::now()
                        .saturating_duration_since(deadline)
                        .as_nanos() as u64;
                    // Slider subscriptions run when App::update flushes effects, after
                    // dispatch_event returns. Keep attribution alive through that flush.
                    let input = frame_trace::InputScope::begin(100 + mode);
                    #[cfg(feature = "bench-instrumentation")]
                    let detail = std::env::var_os("ZIPZI_BENCH_INPUT_DETAIL")
                        .filter(|_| drag.is_some())
                        .map(|_| zipzi_core::benchmark::Capture::start());
                    cx.update(|window, cx| -> anyhow::Result<()> {
                        frame_trace::emit(
                            input.id(),
                            "benchmark_tick",
                            &[
                                ("mode", mode),
                                ("sample", sample as u64),
                                ("warmup", u64::from(sample < config.warmup)),
                                ("timer_late_ns", late_ns),
                            ],
                        );
                        ensure!(
                            window.is_visible() && window.is_window_active(),
                            "benchmark window lost visibility or focus"
                        );
                        match mode {
                            0 => {
                                // Control: rebuild/repaint the same canvas image,
                                // without requesting model rendering or readback.
                                view.update(cx, |view, cx| view.notify_canvas(cx))?;
                            }
                            1 => {
                                dispatch_pointer(
                                    window,
                                    MouseMoveEvent {
                                        position: center
                                            + point(
                                                px((sample as f32 * 0.13).sin() * 60.),
                                                px((sample as f32 * 0.07).cos() * 30.),
                                            ),
                                        pressed_button: Some(MouseButton::Middle),
                                        modifiers: Default::default(),
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            }
                            2 => {
                                dispatch_pointer(
                                    window,
                                    ScrollWheelEvent {
                                        position: center,
                                        delta: ScrollDelta::Lines(point(
                                            0.,
                                            if sample % 40 < 20 { 1. } else { -1. },
                                        )),
                                        ..Default::default()
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            }
                            4 => {
                                let (bounds, _) = slider.unwrap();
                                let input_kind = parameter_overlay::parameter_input();
                                last_position = if input_kind == "number" {
                                    center + point(px((sample as f32 * 0.13).sin() * 140. + 8.), px(0.))
                                } else {
                                    point(
                                        bounds.left() + bounds.size.width * (0.5 + (sample as f32 * 0.13).sin() * 0.35),
                                        if input_kind == "pad" {
                                            bounds.center().y + bounds.size.height * (sample as f32 * 0.17).sin() * 0.3
                                        } else {
                                            center.y
                                        },
                                    )
                                };
                                frame_trace::emit(input.id(), "benchmark_pointer", &[
                                    ("x_millipx", (last_position.x.as_f32() * 1000.) as u64),
                                    ("y_millipx", (last_position.y.as_f32() * 1000.) as u64),
                                ]);
                                dispatch_pointer(
                                    window,
                                    MouseMoveEvent {
                                        position: last_position,
                                        pressed_button: Some(MouseButton::Left),
                                        modifiers: Default::default(),
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            }
                            _ if drag.is_some() => {
                                last_position = drag.as_ref().unwrap().position(sample, motion_started.elapsed());
                                frame_trace::emit(input.id(), "benchmark_pointer", &[
                                    ("x_millipx", (last_position.x.as_f32() * 1000.) as u64),
                                    ("y_millipx", (last_position.y.as_f32() * 1000.) as u64),
                                ]);
                                dispatch_pointer(
                                    window,
                                    MouseMoveEvent {
                                        position: last_position,
                                        pressed_button: Some(MouseButton::Left),
                                        modifiers: Default::default(),
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            }
                            _ => {
                                view.update(cx, |view, cx| -> anyhow::Result<()> {
                                    // Real SDK edit/evaluation; bypasses only the slider widget.
                                    view.editor.execute(EditorCommand::PreviewOpacity(
                                        0.5 + (sample % 50) as f32 * 0.01,
                                    ))?;
                                    view.redraw_canvas(cx);
                                    Ok(())
                                })??;
                            }
                        }
                        Ok(())
                    })??;
                    #[cfg(feature = "bench-instrumentation")]
                    if let Some(detail) = detail {
                        for (stage, value) in detail.finish() {
                            frame_trace::emit(input.id(), stage, &[
                                ("calls", value.calls),
                                ("inclusive_ns", value.inclusive_ns),
                                ("self_ns", value.self_ns),
                            ]);
                        }
                    }
                    drop(input);
                    if mode == 4 {
                        ensure!(
                            view.update_in(cx, |v, _, cx| v
                                .dock
                                .as_ref()
                                .unwrap()
                                .parameters
                                .read(cx)
                                .benchmark_input_dragging(cx))?,
                            "parameter slider drag interrupted at sample {sample}"
                        );
                    }
                    if drag.is_some() {
                        view.update_in(cx, |view, _, _| -> anyhow::Result<()> {
                            ensure!(
                                view.edit_error.is_none(),
                                "canvas edit failed: {:?}",
                                view.edit_error
                            );
                            ensure!(
                                view.editor.gesture_active(),
                                "mode {mode} sample {sample}: canvas drag was interrupted"
                            );
                            if config.mesh_transforms {
                                ensure!(
                                    view.editor.document().unwrap().has_pending_edit(),
                                    "mode {mode} sample {sample}: no active mesh draft"
                                );
                            }
                            Ok(())
                        })??;
                    }
                    // Explicit bursts model dense delivery without an unbounded
                    // catch-up queue. Ordinary benchmarks still yield every input.
                    if (sample + 1) % config.input_burst == 0 {
                        deadline += interval;
                        if deadline < Instant::now() {
                            deadline = Instant::now() + interval;
                        }
                    }
                }
                let mut release_id = None;
                if mode == 1 || mode == 4 || mode >= 5 {
                    let release = frame_trace::InputScope::begin(200 + mode);
                    release_id = Some(release.id());
                    frame_trace::emit(release.id(), "benchmark_release", &[("mode", mode)]);
                    #[cfg(feature = "bench-instrumentation")]
                    let detail = std::env::var_os("ZIPZI_BENCH_INPUT_DETAIL")
                        .map(|_| zipzi_core::benchmark::Capture::start());
                    cx.update(|window, cx| {
                        dispatch_pointer(
                            window,
                            MouseUpEvent {
                                button: if mode >= 4 {
                                    MouseButton::Left
                                } else {
                                    MouseButton::Middle
                                },
                                position: last_position,
                                ..Default::default()
                            }
                            .to_platform_input(),
                            cx,
                        )
                    })?;
                    #[cfg(feature = "bench-instrumentation")]
                    if let Some(detail) = detail {
                        for (stage, value) in detail.finish() {
                            frame_trace::emit(release.id(), stage, &[
                                ("calls", value.calls),
                                ("inclusive_ns", value.inclusive_ns),
                                ("self_ns", value.self_ns),
                            ]);
                        }
                    }
                    drop(release);
                    if drag.is_some() || mode == 4 {
                        let settle_deadline = Instant::now() + Duration::from_secs(2);
                        while !view.update_in(cx, |view, _, _| deformation::frame_ready(view))? {
                            ensure!(Instant::now() < settle_deadline, "preview did not catch up after release");
                            executor.timer(Duration::from_millis(5)).await;
                        }
                        frame_trace::emit(release_id.unwrap(), "benchmark_settled", &[("mode", mode)]);
                    }
                }
                executor.timer(Duration::from_millis(500)).await;
                if mode == 4 {
                    view.update_in(cx, |view, _, cx| {
                        parameter_overlay::finish_workload(view, cx)
                    })??;
                }
                if let Some(undo_count) = undo_count {
                    let changed_vertices = view.update_in(cx, |view, _, cx| -> anyhow::Result<_> {
                        ensure!(view.edit_error.is_none(), "could not commit canvas gesture");
                        ensure!(
                            !view.editor.gesture_active()
                                && view.editor.document().unwrap().history_lengths().0 == undo_count + 1,
                            "mode {mode}: canvas drag did not commit exactly one edit"
                        );
                        let changed = mesh_before.as_ref()
                            .map(|before| drag.as_ref().unwrap().verify_mesh_edit(view, before))
                            .transpose()?;
                        view.editor.execute(EditorCommand::Undo)?;
                        view.redraw(cx);
                        Ok(changed)
                    })??;
                    if let Some(changed) = changed_vertices {
                        let deadline = Instant::now() + Duration::from_secs(2);
                        while !view.update_in(cx, |view, _, _| deformation::frame_ready(view))? {
                            ensure!(Instant::now() < deadline, "preview did not catch up after undo");
                            executor.timer(Duration::from_millis(5)).await;
                        }
                        view.update_in(cx, |view, _, _| -> anyhow::Result<()> {
                            ensure!(
                                drag.as_ref().unwrap().mesh_positions(view)? == *mesh_before.as_ref().unwrap()
                                    && view.editor.document().unwrap().history_lengths().0 == undo_count,
                                "mode {mode}: undo did not restore the mesh and history"
                            );
                            frame_trace::emit(release_id.unwrap(), "mesh_drag_verified",
                                &[("mode", mode), ("changed_vertices", changed as u64)]);
                            Ok(())
                        })??;
                    }
                }
            }
            executor.timer(Duration::from_secs(2)).await;
            frame_trace::emit(frame_trace::next_id(), "benchmark_done", &[]);
            Ok(())
        }
        .await;
        if let Err(error) = result {
            eprintln!("window benchmark failed: {error:#}");
            frame_trace::emit(frame_trace::next_id(), "benchmark_failed", &[]);
        }
        finish();
        let _ = cx.update(|_, cx| cx.quit());
    })
    .detach();
}
