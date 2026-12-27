# Benchmark guides

Run commands from the repository root. These guides document existing harnesses
and how to interpret their output. Historical results are kept in
[`docs/archive/benchmarks/`](../../docs/archive/benchmarks/).

| Guide | Use it for |
| --- | --- |
| [Authoring workflow comparison](#authoring-workflow-comparison) | Paired SDK history, project I/O, latency and process memory |
| [Motion track authoring](../../docs/archive/plans/motion-track-authoring.md#重构前后对比) | Python Local motion creation, Bézier edits and replay of complete clips |
| [Project import and open](#project-import-and-open) | Fresh-process project I/O and Editor CPU preparation |
| [Viewport first frame](#viewport-first-frame) | Native load-to-GPU completion and first model presentation |
| [Standalone GPUI comparison](gpui-standalone/README.md) | Compare Kit and GPUI backends with five display-paced macOS workloads |
| [Canvas frame pacing](#canvas-frame-pacing) | Compare macOS shared Metal canvas scheduling and visible input age |
| [Manual Mesh drag](#manual-mesh-drag) | Continuous model-space topology dragging, CPU cost and native presentation |
| [Modeling bone drags](#modeling-bone-drags) | Setup-pose translation, rotation and local X scale, with native preview presentation and undo verification |
| [Modeling mesh drags](#modeling-mesh-drags) | Single and multiple vertex moves, whole-mesh scale, rotation and translation |
| [Native Properties: Mesh and Physics](#properties-native-window-benchmark) | Real-window input, UI/Metal work and presentation correlation |
| [Property editing chain](#property-editing-chain-benchmark) | Synchronous CPU editing cost, stage attribution and ownership controls |
| [Whole-model parameter overlays](#whole-model-parameter-overlays) | Parameter dragging with every visible Mesh selected, rendering ablations and CPU/GPU attribution |

Choose checks using the [UI performance reference](../../docs/references/ui-performance.md).

For the dense-input architecture study, run `uv run --locked python tools/benchmarks/dense-input-scheduling-study.py --output target/python/scratch/dense-input-study/results.json`.
It runs deterministic scheduling cases without launching the Editor. Optional
`--trace-dir` and repeated `--trace` arguments analyze existing complete traces.
Synthetic readiness/latch timings are assumptions, not native CPU/GPU results;
see the [research findings and reproduction command](../../docs/archive/plans/dense-input-two-directions.md).

See the [tool index](../README.md#benchmarks-and-research-tools) for Timeline,
window and offscreen benchmark commands. Native window harnesses require macOS,
Metal and the documented local model; CPU chain measurements do not measure
window or GPU latency.

## Canvas frame pacing

On macOS, use the same Release binary and keep display scale, foreground
window, native overlays and drawable settings fixed. Start with a short
parameter drag, then reverse the order and repeat. Never compile in parallel
with a timed window.

```sh
base="$PWD/target/pacing-$(date +%Y%m%d-%H%M%S)"
model="$PWD/models/local/mao/runtime/mao_pro.model3.json"
for trial in 1-0 1-1 2-1 2-0; do
  env -u ZIPZI_DEV_SESSION_DIR -u ZIPZI_RUNTIME_OWNER_FD \
    GPUI_METAL_FRAME_PACING="${trial#*-}" ZIPZI_BENCH_PARAMETERS=1 \
    ZIPZI_BENCH_WARMUP=45 tools/benchmarks/window-benchmark.sh \
    "$model" "$base/$trial" 180 120 || exit 1
done
```

Repeat at 60 and 240 Hz input, with `ZIPZI_BENCH_PARAMETER_INPUT=pad` or
`number`, or with `ZIPZI_BENCH_INPUT_BURST=4` for four events per timer
tick. Remove `ZIPZI_BENCH_PARAMETERS` to exercise pan, zoom and opacity.
For separate modeling runs enable `ZIPZI_BENCH_DEFORMATIONS=1` or
`ZIPZI_BENCH_MESH_TRANSFORMS=1` on an editable mesh. Check changed vertices
and the verified release. Animation number dragging uses
`ZIPZI_BENCH_ANIMATION=1 ZIPZI_BENCH_ANIMATION_DRAG=number`. For that mode
also run `uv run --locked python tools/benchmarks/frame-trace-report.py
"$dir/trace.jsonl" --output "$dir/presentation"` to check actual preview
presentations alongside the animation-specific report.

`frame-trace-report.py` reports `visible_input_age_ms` by sampling the time
since the input responsible for the last displayed preview. It excludes the
first 150 ms and samples every millisecond through the last measured input,
with at most 100,000 samples per mode. Repainting a previous preview does
not make its input younger. Short captures and captures with no correlated
presentation have no samples. `view_frame_dispatch_ms` includes timer jitter.
`view_frame_drain_count` counts ticks deliberately left for queued work.
These fields help distinguish GPU duration from the time an edit spends
waiting for the next display update. The presentation timestamps do not
measure physical input-to-photon latency.

## Authoring workflow comparison

The phase-six driver runs the same sequence against the frozen main baseline
and the completed rewrite. It uses the default SDK history and resource limits,
the local Mao Model3 tree, fresh Release processes and alternating AB/BA
order. It measures SDK authoring and project I/O on macOS. The desktop view,
GPU and IPC are outside this benchmark.

Run from this checkout with the benchmark sources present. Use new output and
worktree paths for an independent run.

```sh
probe="$PWD/tools/benchmarks/authoring-workflow"
base_rev=0262b0108b920a2b573c7a3e6d689591566e5099
candidate_rev=c7ca7fe9b2a05646008c21a3c923bd3a62471ee2
base_tree="$PWD/target/workflow-baseline"
candidate_tree="$PWD/target/workflow-candidate"
git worktree add --detach "$base_tree" "$base_rev"
git worktree add --detach "$candidate_tree" "$candidate_rev"

for side in baseline candidate; do
  tree="$base_tree"
  if [ "$side" = candidate ]; then tree="$candidate_tree"; fi
  examples="$tree/crates/zipzi-sdk/examples"
  cp "$probe/workflow.rs" "$examples/authoring_workflow.rs"
  cp "$probe/$side.rs" "$examples/support/authoring_workflow_adapter.rs"
  cargo build --locked --release --manifest-path "$tree/Cargo.toml" \
    -p zipzi-sdk --example authoring_workflow
done

uv run --locked python "$probe/compare.py" \
  --baseline "$base_tree/target/release/examples/authoring_workflow" \
  --candidate "$candidate_tree/target/release/examples/authoring_workflow" \
  --baseline-commit "$base_rev" --candidate-commit "$candidate_rev" \
  --model "$PWD/models/local/mao/runtime/mao_pro.model3.json" \
  --output "$PWD/target/authoring-workflow-comparison"
```

The driver verifies the source tree and decoded pixels, reloads the saved copy,
and checks an edit after reopening. It records every sample, input and binary
fingerprint under the output directory. Stop other benchmarks and builds while
measuring. The first run of each binary primes the filesystem cache. Allocation
counters measure requested Rust bytes, and `/usr/bin/time -l` supplies process
peak RSS and peak footprint. [Phase-six results](../../docs/archive/plans/authoring-architecture/phase-6.md)

## Project import and open

`project_io_benchmark` separates project import/save/open from the Editor's
admission, load worker, publication and first CPU preview. It accepts absolute
paths and prints one JSON record per phase. Import with a new output also saves
and verifies a full document round trip outside the import/save timings:

```sh
git submodule update --init third_party/purism-core
env -u ZIPZI_DEV_SESSION_DIR cargo build --locked --release \
  -p zipzi-editor-core --example project_io_benchmark
target/release/examples/project_io_benchmark project-import \
  "$PWD/models/local/DeepSeek/大肥鱼.model3.json" "$PWD/target/deepseek.zipzi"
target/release/examples/project_io_benchmark project-open "$PWD/target/deepseek.zipzi"
target/release/examples/project_io_benchmark editor-import \
  "$PWD/models/local/DeepSeek/大肥鱼.model3.json"
target/release/examples/project_io_benchmark editor-open "$PWD/target/deepseek.zipzi"
```

`editor-psd` accepts a PSD instead of model3. An optional new output on Editor
commands records the production save admission/worker/publication phases too.
The Editor worker includes SDK loading, texture preparation and object indexing;
first CPU preview includes evaluation and viewport geometry. No timing includes
window layout, GPU uploads or screen presentation.

For version comparisons, copy this same example into both isolated checkouts,
build Release executables before measuring, and preserve copied binaries plus
source/model/binary SHA-256 values. Give each process a private temporary directory
(`TMPDIR` on macOS), `ZIPZI_CACHE_DIR`, `ZIPZI_RUNTIME_DIR` and
`ZIPZI_RUNTIME_PROFILE`, clearing `ZIPZI_DEV_SESSION_DIR`
and `ZIPZI_RUNTIME_OWNER_FD`. Prime both versions once, then alternate AB/BA in
fresh processes; retain every sample and report per-case medians and ranges.
These are warmed filesystem-cache measurements, not cold-storage measurements.
Generate an independent project using each version when native formats differ.
Do not include the untimed round-trip check in import/save figures or claim that
an OS process's total duration measures a single recorded phase.

## Viewport first frame

On macOS, `ZIPZI_BENCH_FIRST_FRAME=1` selects a single load in a fresh native
window. It keeps the ordinary empty selection and exits after an accepted model
preview has completed GPU rendering and appeared in a presented composition.
If a model-containing drawable is dropped, it requests another composition of
the retained image, without evaluating or rendering a new model frame. The
report counts those redraws and requires the same preview identity throughout.
It does not run interaction warmups or gestures. Use model3 for import or a saved
`.zipzi` for open, with an unlocked desktop and an otherwise unused output path:

```sh
vff_runtime=$(mktemp -d /tmp/zff.XXXXXX)
env -u ZIPZI_DEV_SESSION_DIR -u ZIPZI_RUNTIME_OWNER_FD \
  ZIPZI_RUNTIME_DIR="$vff_runtime" ZIPZI_RUNTIME_PROFILE=first-frame \
  ZIPZI_CACHE_DIR="$vff_runtime/cache" TMPDIR="$vff_runtime" \
  ZIPZI_BENCH_FIRST_FRAME=1 ZIPZI_BENCH_WARMUP=0 \
  ./tools/benchmarks/window-benchmark.sh \
  "$PWD/models/local/DeepSeek/大肥鱼.model3.json" target/first-frame-import 1 120
```

The wrapper writes `summary.json` using `first-frame-trace-report.py`. To inspect
an existing capture:

```sh
uv run --locked python tools/benchmarks/first-frame-trace-report.py \
  target/first-frame-import/trace.jsonl
uv run --locked python tools/test_tools.py -p test_first_frame_trace_report.py
```

The report requires a complete trace with zero lost events, successful preview
and composition GPU commands, a nonempty model, and a composition carrying the
accepted preview texture's trace label. Empty-window presents and dropped frames
cannot satisfy the gate; a later redraw cannot replace the first presentation.
Metal GPU and drawable timestamps use the same host clock as the load markers.

`load_to_viewport_gpu_end_ms` ends at the model rendering command's GPU end;
`load_to_present_ms` ends at the first corresponding drawable `presentedTime`.
The latter is compositor confirmation, not display scanout or input-to-photon.
Application initialization and file-picker interaction precede `load_begin`.
Texture preparation includes CPU mipmap generation, premultiplication, texture
allocation and upload calls; it is separate from the model command's GPU time.
UI draw and composition scopes can overlap other stages; do not sum independent
percentiles. Compare frozen Release binaries outside builds, alternate fresh
process order, retain all traces, and keep viewport dimensions, display settings
and inputs identical. System/driver caches are not cleared by a fresh process.

To isolate rendering from project loading, use the macOS fixed-scene probe:

```sh
cargo build --locked --release -p zipzi-editor-render --example first_frame_benchmark
target/release/examples/first_frame_benchmark /absolute/path/to/model.zipzi 3 target/first-frame.rgba
```

Each sample starts with an empty texture cache after loading the same scene.
JSON lines separate texture preparation/upload calls, submission and GPU completion;
renderer creation, project loading, pixel readback and reference checks are untimed.
The probe checks artwork mipmaps against the general area filter before sampling
and requires repeated GPU readbacks to match. Compare the optional raw RGBA bytes
between builds too. This probe measures an offscreen 941×1312 target; native
window/presentation claims still require the trace gate above.

## Manual Mesh drag

The CPU probe uses the normal Editor gesture, candidate, panel-index and preview
paths. It validates changed inputs and cancellation without saving the model:

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo run --locked --release -p zipzi-editor-core \
  --example manual_mesh_drag_benchmark -- models/local/mao/runtime/mao_pro.model3.json ArtMesh215 60
cargo run --locked --release -p zipzi-sdk --example manual_mesh_benchmark
```

The Editor probe accepts `MODEL [MESH_ID_OR_RUNTIME_ID] [SAMPLES]`. It focuses an
editable mesh and moves one interior vertex towards an incident triangle's center,
using the same frozen pose and UV transfer as ordinary input. The SDK probe uses
1,089 vertices and 58 stored channels and counts cumulative allocator requests;
those bytes are not peak RSS. CPU probes do not measure presentation or FPS.

For the native window, enable the manual workload (exclusive with other workloads):

```sh
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_BENCH_MANUAL_MESH=1 ZIPZI_BENCH_WARMUP=20 \
  ./tools/benchmarks/window-benchmark.sh \
  models/local/mao/runtime/mao_pro.model3.json target/manual-mesh-window 120 120
```

It uses the production pointer path, verifies every input produces a model
candidate/evaluation, and commits then undoes the gesture without saving. Fixture
selection records the mesh ID, vertex ID and vertex count. A vertex moves along an
interior triangle direction instead of an arbitrary circle crossing the outline.
The trace identifies this as `manual_mesh: true`, workload 5. Preserve raw traces,
binary hashes and reports. Keep the same chosen mesh, vertex, viewport and input
trajectory across before/after runs; discard failed or incomplete runs. Build
outside sampling intervals. Frame reports measure from GPUI dispatch through
correlated Metal presentation, excluding OS input delivery and input-to-photon.

## Modeling mesh drags

Use the native Metal window benchmark with a Spine `.skel` and its adjacent
atlas and textures, or a `.zipzi` project.

```sh
mesh_runtime=$(mktemp -d /tmp/zmeshes.XXXXXX)
env -u ZIPZI_DEV_SESSION_DIR -u ZIPZI_RUNTIME_OWNER_FD \
  ZIPZI_RUNTIME_DIR="$mesh_runtime" ZIPZI_RUNTIME_PROFILE=mesh-drags \
  ZIPZI_CACHE_DIR="$mesh_runtime/cache" TMPDIR="$mesh_runtime" \
  ZIPZI_BENCH_MESH_TRANSFORMS=1 ZIPZI_BENCH_WARMUP=30 \
  ./tools/benchmarks/window-benchmark.sh \
  models/local/c474/c474_00.skel target/c474-mesh-drags 120 120
```

The runner chooses one visible, editable mesh. It moves a selection of eight
vertices (set by `ZIPZI_BENCH_VERTICES`), then one vertex, then uses the whole
mesh's corner-scale, rotation and translation handles. Set `ZIPZI_BENCH_MESH`
to a mesh name or object ID to target it. The runner verifies a 1-pixel start,
checks the resulting geometry and requires one undoable edit per gesture.
The summary includes actual input Hz, window FPS, distinct new preview FPS,
input-to-present latency and the number of vertices changed at release.

## Modeling bone drags

Run the native Metal window benchmark with a Spine `.skel` and its adjacent
atlas and textures, or a rigged `.zipzi` project. The local c474 fixture goes in
`models/local/c474/`.

```sh
bone_runtime=$(mktemp -d /tmp/zbones.XXXXXX)
env -u ZIPZI_DEV_SESSION_DIR -u ZIPZI_RUNTIME_OWNER_FD \
  ZIPZI_RUNTIME_DIR="$bone_runtime" ZIPZI_RUNTIME_PROFILE=bone-drags \
  ZIPZI_CACHE_DIR="$bone_runtime/cache" TMPDIR="$bone_runtime" \
  ZIPZI_BENCH_BONE_DRAGS=1 ZIPZI_BENCH_WARMUP=30 \
  ./tools/benchmarks/window-benchmark.sh \
  models/local/c474/c474_00.skel target/c474-bone-drags 240 120
```

The runner selects an editable setup-pose bone whose grips fit the visible
canvas, preferring bones with more descendants. Set `ZIPZI_BENCH_BONE` to the
exact recorded bone name for comparisons. `bone-fixture.json` records the
target, model counts, grip positions and raster size. Before timing each grip,
the runner moves one logical pixel and checks that the viewport still owns
the drag and that the pose and undo history are unchanged. Every timed pointer move
must change the draft, and each release must commit the final candidate in one
undo step, change visible artwork geometry and restore the setup pose on undo.
The model is not saved.

Compare `input_handler_ms`, `scene_ms`, `preview_gpu_ms`, `input_to_present_ms`,
actual input intervals, and request outcomes in `summary.json`. `actual_input_hz`
counts delivered benchmark inputs per second, `window_present_fps` counts all
presented window frames during measured input, and `new_preview_present_fps`
counts first presentations of distinct, input-correlated model previews.
`new_preview_present_interval_ms` describes the cadence of those new frames.
The presentation percentiles cover moves with a correlated Metal presentation.
Read them with the presented and coalesced counts. `release.dispatch_ms` measures the release
dispatch and `release.current_preview_ms` ends when the runner observes the
current preview accepted by the Editor (polled at 5 ms). Import, fixture setup
and undo are outside these timings. Keep the bone, viewport size and zoom,
display settings and requested input rate fixed when comparing Release builds.

For Modeling bone keyforms and the Parameter slider, replace
`ZIPZI_BENCH_BONE_DRAGS=1` with `ZIPZI_BENCH_BONE_PARAM_DRAGS=1`. The c474 fixture
uses `ZIPZI_BENCH_BONE=bone ZIPZI_BENCH_BONE_PARAM_COUNT=96`.

The Modeling fixture binds the chosen bone and editable descendants to one
parameter in a single edit. The count defaults to 16 and is limited by available
descendants. Read the actual count in `bone-param-fixture.json`. The three grip
cases verify the committed keyform and its restoration on Undo. The fourth
case drags the parameter slider and checks that visible artwork moves.
See the [c474 Animation and parameter-bound Modeling measurements](../../docs/archive/benchmarks/2026-11-29-bone-drags.md)
for the paired Release results, viewport sizes and input-to-presentation timings.

## Windows GPUI CPU and image-upload diagnosis

For ordinary Mesh control-point dragging, use `ZIPZI_BENCH_DEFORMATIONS=1`.
Workloads 5 and 6 drag one and eight selected vertices respectively; workloads
7 and 8 exercise Warp points and the Bone rotation ring. Use `ZIPZI_BENCH_BONE` to select a specific bone. This is separate from manual
topology editing. The harness checks the gesture stays active during movement,
the preview catches up after release and the gesture commits one edit that can
be undone. Compare
identical fixture IDs, component IDs and raster extents between binaries.

For rapid, wide Mesh dragging, also set `ZIPZI_BENCH_MESH_ONLY=1` and
`ZIPZI_BENCH_DRAG_WIDE=1`. The pointer follows a wall-clock figure eight at two
horizontal cycles per second, up to 600 by 440 logical pixels, fitted inside the
canvas. `ZIPZI_BENCH_INPUT_BURST=4` dispatches four moves per timer wake-up
without yielding. Its default is 1. This is a bounded synthetic
input-pressure experiment, not an OS mouse polling-rate simulation. Compare
small/single, wide/single and wide/burst on the same binary; report actual input
delivery and new-preview rates rather than treating `ZIPZI_BENCH_HZ` as achieved.
Burst delivery also works for the full deformation workload (5–8). The wide
trajectory is specific to Mesh. Measure Warp and Bone with the same
fixtures and sample-indexed trajectories before and after a candidate change.
Count preview requests and report update intervals alongside the latency of
inputs correlated to a new preview. For historical cadence or immediate-mode
comparisons, use the saved binaries and run configurations from the
[dense-input plan](../../docs/archive/plans/dense-input-scheduling.md#8-验证与观测).
`mesh_candidate_begin/end` bracket Core input processing,
`scene_begin/end` bracket per-viewport preview preparation, and
`mesh_frame_begin/end` include the deferred work in the frame callback.
The scene-demand batch records the first and latest input trace IDs and its
update count at leading, frame, modifier, or release flush.
The trace records pointer positions and release/catch-up markers. The Windows
reporter additionally measures preview source age, how many newer inputs exist,
and the distance between that source input and the newest delivered position at
correlated CPU platform returns during the gesture. These position gaps are not
screen measurements; retained frames without a paint correlation are omitted.
The wall-sampled metrics hold the last correlated submitted pose at 1 ms
intervals through the active gesture, including intervals without a fresh
image. For the wide trajectory, the report also samples the interpolated
pointer-to-pose gap over those intervals.
Release-to-current-canvas uses a 5 ms polling check of the displayed canvas's
evaluated-frame identity and excludes GPU/display completion.

With `--features bench-instrumentation`, `ZIPZI_BENCH_INPUT_DETAIL=1` also records
the synchronous core/Editor spans during deformation input dispatch. Sum only `self_ns`;
`inclusive_ns` contains nested spans. Keep detailed diagnosis separate from the
normal timing runs. Windows latency ends at CPU platform draw return and excludes
OS mouse delivery and screen scanout.

Use the production Editor's automatic window workload after building; do not
compile during measurement. It dispatches GPUI events inside a native window,
not OS mouse input. The default workloads are pan (1), zoom (2), and opacity (3).
For a control that only repaints the existing canvas, set
`ZIPZI_BENCH_UI_ONLY=1` (workload 0): no new preview requests or image uploads
should appear after warmup. This isolates the existing Editor/Kit UI tree from
model rendering/readback; it is not a benchmark of an empty GPUI application.

Example from PowerShell, with an otherwise unused output directory/profile:

```powershell
cargo build --locked --release -p zipzi-editor
New-Item -ItemType Directory -Force target/gpui-probe | Out-Null
Remove-Item Env:ZIPZI_DEV_SESSION_DIR -ErrorAction SilentlyContinue
$env:ZIPZI_RUNTIME_PROFILE='gpui-probe'
$env:ZIPZI_CONFIG_DIR=Join-Path $PWD 'target/gpui-probe/config'
$env:ZIPZI_FRAME_TRACE=Join-Path $PWD 'target/gpui-probe/trace.jsonl'
$env:ZIPZI_WINDOW_BENCH='1'
$env:ZIPZI_BENCH_MODEL=(Resolve-Path models/local/mao/runtime/mao_pro.model3.json).Path
$env:ZIPZI_BENCH_SAMPLES='180'
$env:ZIPZI_BENCH_WARMUP='30'
$env:ZIPZI_BENCH_HZ='120'
uv run --locked python -c "import subprocess; subprocess.run(['target/release/zipzi-editor.exe'], check=True)"
uv run --locked python tools/benchmarks/windows-gpui-trace-report.py target/gpui-probe/trace.jsonl --output target/gpui-probe/summary.json
```

Keep the test window active. Repeat with separate trace/config paths for Dev,
Release and the UI-only control. Preserve raw traces and binary hashes; alternate
profile order when repeating. No model is saved by this harness. The report
requires a completed run, all declared workload samples and zero lost events.
It preserves inputs without a joined new image and repeated platform calls for
the same CPU scene. Test the reporter with
`uv run --locked python tools/test_tools.py -p test_windows_gpui_trace_report.py`.

`ui_draw_ms` includes Editor/Kit element construction, prepaint/layout and paint.
`image_atlas` spans atlas lookup and, on misses, allocation/upload API work; it
does not time asynchronous GPU transfer completion. `platform_draw_cpu_ms` covers
the platform drawing call, including D3D11 submission and synchronous Present
work on Windows. None of these is a GPU timestamp or DWM/scanout measurement.
`input_to_first_image_platform_return_ms` ends when the CPU platform call returns;
it excludes OS input delivery and actual screen presentation. A requested 120 Hz
input timer is not evidence of 120 Hz input delivery or display/FPS. Build,
prepaint, paint and atlas scopes are nested; do not add their independent P95s.

## Native Timeline on macOS

Build the Editor with `benchmark,test-support` and run each probe in a fresh
window with a separate Runtime/config and trace. For example, from the repo
root on an unlocked Mac with the Mao assets installed, run

```sh
cargo build --release --locked -p zipzi-editor --features benchmark,test-support
out=$(mktemp -d /tmp/zipzi-timeline.XXXXXX)
env -u ZIPZI_DEV_SESSION_DIR -u ZIPZI_RUNTIME_OWNER_FD \
  ZIPZI_RUNTIME_PROFILE=benchmark ZIPZI_RUNTIME_DIR="$out" \
  ZIPZI_CONFIG_DIR="$out/config" ZIPZI_CACHE_DIR="$out/cache" \
  ZIPZI_BENCH_MODEL="$PWD/models/local/mao/runtime/mao_pro.model3.json" \
  ZIPZI_WINDOW_BENCH=1 ZIPZI_BENCH_ANIMATION=1 ZIPZI_BENCH_HZ=120 \
  ZIPZI_BENCH_TIMELINE_VARIANT=Dense ZIPZI_BENCH_ANIMATION_DRAG=timeline_key \
  ZIPZI_BENCH_SAMPLES=144 ZIPZI_FRAME_TRACE="$out/trace.jsonl" \
  "${CARGO_TARGET_DIR:-target}/release/zipzi-editor"
uv run --locked python tools/benchmarks/animation-trace-report.py "$out/trace.jsonl"
```

Use `timeline_scroll`, `timeline_zoom`, `timeline_seek`, or `timeline_key` for
navigation. The report's `timeline` section counts input scopes and window
draws during the measured phase even if navigation reused the canvas texture.
The driver's changed count includes warmup. The dispatch distribution omits it.
The `playback` section tracks animation requests and their first presentation.
For playback without a drag, omit the Timeline variant and drag variables.
Use `ZIPZI_BENCH_EDITING_MOTION=Idle` with Joy and set
`ZIPZI_BENCH_REGULAR_DEFORMERS=off` for a view without deformer handles.
Set `ZIPZI_BENCH_PLAYBACK_SWITCH=1` with an unselected compact-capable motion
to exercise pointer inspection, visible controls, pause, canvas picking and
resume before timing. The probe compares the paused snapshot and drawable
frame with an independent full evaluation. Use a separate run for forced capture.
Set `ZIPZI_BENCH_CAPTURE_POSE=1` for the full capture control. Check
`animation_evaluate_end.compact` in the trace to confirm the active route.
`enqueue_to_present_ms` measures the time from animation enqueue to the first
presentation of that request's surface. It excludes unpublished frames and
headless runs. Use the request and present counts to track those separately.

The reporter verifies the preview ID and Metal texture together on tagged
captures. Keep `frame-trace-report.py` beside the animation reporter. Run it
separately for measured input latency on `number` and `timeline_seek`.

## Windows visible Timeline diagnosis

For visible Timeline diagnosis on Windows, build with `test-support` and use
the same automatic window harness with `ZIPZI_BENCH_ANIMATION=1`.
`ZIPZI_BENCH_TIMELINE_VARIANT=Natural|Dense` reuses the existing acceptance
fixture generator in a disposable copy of the supplied model. The original
assets are never saved. With `ZIPZI_BENCH_ANIMATION_DRAG` unset it measures
playback; `canvas` and `number` dispatch the existing production drag handlers.
The `number` case slides the Timeline `ParamAngleX` channel value through the
real candidate-key editing path. Number/canvas drags honor `ZIPZI_BENCH_WARMUP`
and emit workload-9 input ticks. On Windows, use
`windows-gpui-trace-report.py` to join those ticks through
`animation_enqueued.input` to shared-texture paints and CPU platform returns.
The [2026-10-30 real Timeline baseline](../../docs/archive/benchmarks/2026-10-30-windows-timeline-number.md)
is the reference for subsequent Modeling interaction comparisons: UI draw P50
5.26 ms and input-to-associated-platform-return P50 23.83 ms (medians across
three per-run P50s). Preserve the documented input cadence, camera/workspace,
association counts and measurement boundary when comparing against it.
The additional `timeline_scroll`, `timeline_zoom`, `timeline_seek` and
`timeline_key` probes verify navigation/candidate changes and preserve authoring
history. These visible probes do not cover the macOS headless Timeline pixel
restoration and persistence suite.

Set `ZIPZI_BENCH_ANIMATION_DRAG=timeline_seek` for the Seek probe. The driver
supports `ZIPZI_BENCH_INPUT_BURST=1` and `=4` and records workload-9 ticks
after warmup. `timeline_seek_apply_begin/end` bracket the immediate scrub
update and preview request. The driver checks the Core playhead on release,
then waits for the matching canvas frame.

Add `bench-instrumentation` and `ZIPZI_BENCH_ANIMATION_DETAIL=1` to capture
synchronous core/SDK spans for each canvas/number input. These spans report
inclusive/self wall time on the UI thread; they do not measure GPU work or
presentation FPS. Disable detailed recording for primary FPS comparisons. Keep
builds out of the sampling interval and retain the unchanged driver and binary
for before/after measurements.

## Whole-model parameter overlays

For a same-binary native canvas / unified GPUI fallback comparison, use the
viewport runner. It covers pan, zoom, direct opacity preview, parameter dragging
with no selection or all visible Meshes selected, and Mesh/Warp/Bone drags.
Each process uses an isolated Runtime/config; four rounds counterbalance the
native/fallback order. The output preserves the copied binary, source diff/new
source files, model hashes, traces, audits and background compiler samples.

```sh
cargo build --locked --release -p zipzi-editor --features test-support,bench-instrumentation
uv run --locked python tools/benchmarks/viewport-ui-benchmark.py \
  --binary target/release/zipzi-editor \
  --model models/local/mao/runtime/mao_pro.model3.json \
  --warp 84128150-2a83-4895-9771-4a7676d9b71b \
  --output target/viewport-ui-comparison
```

Use a fresh output directory. `--warp` must identify an editable control in the
supplied model. The command uses Mao's Warp9; historical Warp57 fixtures may
fail the complete path through a nonlinear parent. Compiler-interfered pairs are
retained in `attempts.json` and retried together; `results.json` contains only
completed pairs without observed compiler activity. For a separate instrumented attribution run, add
`--scenes parameter_selected --detail`; do not mix its timings with primary
results. The boundary is GPUI dispatch through compositor presentation, excluding
OS input delivery and physical display response. The comparison isolates the
current rendering backends; it does not substitute for an older-source baseline.

To measure the viewport's regular deformer display button with the native backend
held fixed, compare `on`/`off` in a few representative scenes:

```sh
uv run --locked python tools/benchmarks/viewport-ui-benchmark.py \
  --binary target/release/zipzi-editor \
  --model models/local/mao/runtime/mao_pro.model3.json \
  --comparison deformers --scenes navigation parameter_unselected parameter_selected \
  --output target/deformer-display-comparison
```

This hides unselected Warp outlines and bones through the same viewport
API as the button. Model deformation evaluation, Mesh overlays and selected
deformer controls keep their usual behavior. Navigation measures pan/zoom only.
`deformer-audit.json` verifies visibility and geometry counts, unchanged selection
and authoring history, and that applying the display setting caused no evaluation.

Build once, then benchmark the saved Release executable without concurrent builds.
The default workload uses Mao, 30 warmup inputs and 360 measured inputs at 120 Hz,
with three rounds in alternating order. Keep the benchmark window in front.

```sh
cargo build --locked --release -p zipzi-editor --features test-support,bench-instrumentation
python3 tools/benchmarks/parameter-overlay-benchmark.py \
  --binary target/release/zipzi-editor --output target/parameter-overlays
python3 tools/benchmarks/parameter-overlay-benchmark.py \
  --binary target/release/zipzi-editor --output target/parameter-overlay-detail \
  --cases detail_unselected detail detail_no_paint --rounds 1
```

The main comparison disables detailed timers. Cases include no selection, all
visible unlocked Meshes selected, the same selection with painting skipped, only
vertices, and only lines. Skipping painting retains overlay construction and
selection-dependent panel behavior. The all-Mesh fixture matches enclosing the
whole model with object marquee selection; it does not select individual vertices.
Every run verifies the parameter deforms model positions and saves the parameter
identity, selection, vertex/edge counts, raw trace and background-process samples.
`--model` selects another local model; the first visible slider is used and audited.

The GPUI fallback builds independent straight edges directly and groups
consecutive marker quads into paint layers. Detailed canvas-overlay runs report
`overlay.canvas_prepare`, `overlay.metal_canvas` or `overlay.d3d11_canvas`, and
`overlay.gpui_canvas_fallback`. Use the `no_paint` case to measure a Modeling
viewport that still constructs the overlay and skips painting it. Keep viewport
dimensions and selection identical when comparing results, and verify newly
presented frames and actual mesh deformation.

`ZIPZI_BENCH_PARAMETER_INPUT=track|number|pad` selects the real Modeling
track, SlideNumberInput or linked two-axis pad (default `track`). `pad` links the
first two adjacent parameters in the isolated imported document before warmup;
its gesture changes both axes. Audits require a changed displayed mesh and,
for `number`/`pad`, an active drag and unchanged history; pad also requires two
changed displayed parameters. This switch requires the automatic parameter-only
workload. Keep the full Modeling presentation for comparisons against Timeline.
Use `ZIPZI_BENCH_INPUT_BURST=1` and `=4` to exercise single and burst delivery
for track and Pad. `parameter_target` records the input
sequence and axis count. `parameter_setter_begin/end` count and time the
guarded setter, and `parameter_frame_begin/end` include deferred setter and
preview preparation. Use the input trace ID to correlate applications with
their previews. Treat the callback as inclusive when totaling CPU time.
The Windows report includes outer input dispatch/effect-flush time, interval P99
and counts above 25 ms. Use these alongside interval P95 and input-to-associated
CPU platform return; the latter is not screen latency. See the
[shared parameter preview investigation](../../docs/archive/benchmarks/2026-10-30-windows-parameter-chain.md).
The `vertices` case skips fallback mesh edges as well as control lines on Windows.
Earlier Windows `vertices` traces that still included mesh edges are not a pure
vertex ablation. Preserve those raw results rather than relabeling them.

The Python launcher above uses macOS `caffeinate`/`ps`. On Windows, launch the
same production automatic driver with the isolated subprocess setup from the
Windows section and set `ZIPZI_BENCH_PARAMETERS=1`, selection/paint variables
and the reference switches as needed. `diagnose` in this report module accepts
completed Windows traces for CPU attribution; actual FPS still needs independent
PresentMon evidence. CPU time and process working set do not measure GPU time
or GPU memory.

Detailed runs capture overlay construction by caller, nested CPU stage inclusive
and self times, plus actual Metal command GPU timestamps on a separate diagnostics
worker. They report UI-thread wall time, not thread CPU time. Compare detailed
runs separately because timing and work counters add overhead. The driver retains
warmup/setup in raw traces but excludes them from measured stage distributions;
it preserves all request outcomes through the shared frame report. Background
compiler activity is recorded as `interfered`, and such runs require review or
fresh sampling before making performance claims.

Detailed traces also include independent `ui.*` scopes for the editor root,
native menu refresh, viewport, parameters, parameter rows, properties, and
document panels. Their duration is `fields.end_ns - at_ns`; nested scope
percentiles must not be added. Compare counts as well as durations to distinguish
repeated canvas construction from selection-dependent menu work.

Preview presentation joins use the request identity stored on the live Metal
resource, emitted as `compose_surface.fields.preview`. Zero denotes a non-preview
surface. Raw texture addresses are insufficient: an overlay may reuse a retired
preview's address. The reporter rejects ambiguous legacy captures; keep their
independent CPU timings, but repeat preview FPS/latency measurements with identity
tags.

## Properties native-window benchmark

Use the Mao source model, a Release build and an isolated configuration. The default
Mesh suite runs 11 representative cases with 30 measured inputs per case at a
target 120 Hz. Physics runs 12 cases with 40 measured inputs per case:

```sh
./tools/benchmarks/properties-benchmark.sh target/properties-run 30 120
./tools/benchmarks/physics-properties-benchmark.sh target/physics-properties-run 40 120
```

`ZIPZI_BENCH_MODEL` overrides the model. `ZIPZI_BENCH_PROPERTY_CASE` selects one
case from the checklist below, including an individual `physics_*` case.
`ZIPZI_BENCH_PROPERTY_SUITE` selects `mesh` (default), `physics`, or `mesh-full`.
The default Mesh cases are name, runtime_id, part, masks, opacity_text,
opacity_drag, color_blend, enabled, picker_open_close, picker_hex, and idle.
`mesh-full` retains all 33 historical Mesh/color cases for explicit detailed checks.
`ZIPZI_BENCH_WARMUP` overrides the scripts' defaults: 3 for Mesh and 5 for Physics.
The runner requires an unlocked Mac, a visible,
active native window, and real Metal. Avoid input and concurrent builds while it
runs. It chooses the visible mesh with the most vertices, restores committed
edits outside each measured phase, never saves the source, and quits at the end.

### Physics coverage

Physics selects the first imported group with input/output channels and a non-root
node through the real native group list. Cases cover group name, input weight
(text/continuous drag), output weight (text/drag), output scale, node radius,
node mobility (text/drag), normalization center, input reflection, and static idle.
Numbers use native keyboard/IME dispatch and Slide Number Input pointer events.
The driver verifies requested text values, actual candidate changes, no commits
during a drag, exactly one commit on release, and Undo restoration outside timing.
It never saves the model. Physics uses 5 warmup plus 40 measured inputs by
default; their sum must be at most 50 to preserve every Undo step. Imported Physics
UUIDs may differ per load; compare the same source file and group/channel indices.
Both version builds must use the identical benchmark files; changes to the driver alone are not product performance changes.

The trace declares `property_cases` explicitly. Historical traces without this
field retain the original single-case/33-case interpretation. Physics idle does
not invent model texture or presentation timings when no new preview is needed.

### Mesh checklist (full suite)

| Cases | Input path |
| --- | --- |
| `name`, `runtime_id` | GPUI text entry, replacement and Enter commit |
| `part` | Open searchable select, enter query, debounce, select; verify requested ID |
| `masks` | Search and add a different mesh, remove the first reference; verify added ID |
| `opacity_text`, `opacity_drag` | Text commit and uninterrupted Slide Number Input gesture |
| `multiply_hex`, `multiply_reset` | Inline HEX commit and restore-default suffix |
| `color_blend` | Cycle all 18 supported modes; verify each requested mode |
| `enabled` | Repeated checkbox changes |
| `picker_open_close` | Open the production popover and dismiss with Escape |
| `picker_tabs` | Switch RGB/HSV tabs |
| `picker_hex`, `picker_invalid_hex` | Live valid HEX preview and alternating invalid/valid drafts |
| `picker_hue`, `picker_sv` | Continuous color-wheel hue and SV-triangle drags |
| `picker_rgb_{0,1,2}_text`, `picker_hsv_{0,1,2}_text` | Edit every RGB and HSV numeric field |
| `picker_rgb_{0,1,2}_drag`, `picker_hsv_{0,1,2}_drag` | Scrub every RGB and HSV numeric field |
| `picker_done`, `picker_cancel` | Change color, confirm/cancel, reopen |
| `picker_swatches` | Hover original/current swatches, including tooltip dwell |
| `idle`, `picker_idle` | Blurred, static panel and open picker baselines |

Multiply Color is RGB; its picker has no Alpha control. Color-channel gestures
start from a non-grey color. Number scrubs use the existing Timeline number
probe's repeated 7-pixel movement pattern so quantized controls receive meaningful
changes. Continuous inputs never wait for a preview frame. Searchable selects
wait for their actual debounce. Popup lifecycle cases wait for their new UI.
Between repeated part, mask or blend selections, the driver allows a window
draw to retire the previous deferred popup before querying the next hitbox.
That window cycle falls outside the interaction scope and contributes to
the phase duration and input interval. Use the same driver on both sides.

Only observation and pointer-isolation hooks require `test-support`. The native
runner reads observed bounds, dispatches actual pointer/key/IME text events, and
does not call headless helpers that force frames after each input. Pointer
isolation follows the existing animation-number benchmark: native AppKit hover
cannot interrupt scripted drags. Normal application builds do not include these
observation hooks.

### Measurements and interpretation

The output contains `environment.txt`, build/application logs, `trace.jsonl`,
`requests.json`, and `summary.json`. Each case reports measured input count,
observed value changes, timer lateness, actual input intervals, UI draw counts,
window presentations, request outcomes, and p50/p95/p99/max durations.

The reporter reuses `frame-trace-report.py` for request, texture lifetime and
presentation correlation. Metrics include scene evaluation, resource preparation,
encoding, model-preview GPU, UI CPU draw, and window-composition GPU. It sums
nested native event-handler scopes per input separately from interaction wall
time, which includes intentional debounce and popup waits. GPU durations are
Metal timestamps, not CPU submission duration.

Tabs, invalid drafts, tooltips and idle can legitimately reuse a model texture.
Their UI and composition work is reported by phase; the reporter does not invent
input-to-presentation latency for those changes. Missing latency counts stay
visible. The phase includes 250 ms of trailing settle time; idle rates should
use the reported phase duration.

As in the existing UI benchmark, missing samples/end records, dropped trace
events, failed native presentations, GPU errors, edit errors and incomplete runs
are failures. Debug measurements cannot pass Release validation. Cases that edit
values must demonstrate a changed property or live color/number value. Expected
no-change operations retain their zero change count.

Compare CPU and GPU stages with the existing 8.33 ms reference budget and retain
over-budget counts. End-to-end latency can span multiple refresh intervals;
exceeding 8.33 ms does not itself establish a dropped frame. Input cadence is
measured rather than inferred from the requested 120 Hz. Review request outcomes
alongside successful samples. Report recurring spikes or missing coverage even
when integrity checks pass; the script's zero exit status establishes valid
measurement, not universal performance health.

```sh
uv run --locked python tools/benchmarks/properties-trace-report.py target/properties-run/trace.jsonl --output target/properties-run
uv run --locked python tools/test_tools.py -p 'test*trace_report.py'
```

## Property editing chain benchmark

This benchmark locates synchronous editing costs before changing SDK or editor
behavior. It uses the production `Editor` entry points, actual imported model
data, isolated edit candidates, and the CPU scene/evaluation path. It does not
measure GPUI layout, GPU work, native event delivery, FPS or input-to-photon
latency. Native Properties probes below check the ownership behavior separately.

### Run

```sh
uv run --locked python tools/benchmarks/property-chain-benchmark.py \
  models/local/mao/runtime/mao_pro.model3.json target/property-chain-unique \
  --reader-policy unique
uv run --locked python tools/benchmarks/property-chain-benchmark.py \
  models/local/mao/runtime/mao_pro.model3.json target/property-chain-retained \
  --reader-policy retained
```

Requires the local model and the SDK sources in this workspace; no sibling
checkout is needed. A saved
`.zipzi` archive can also be supplied. Missing resources are explicitly
reported as skips; a missing model, failed edit or incomplete run is an error.
Output directories must be new. Source model files are never saved or modified.

Defaults: three fresh processes per build, 10 warmup interactions and 60
measured interactions per case, with 12 updates per drag gesture. Each drag
alternates two distinct values. Half the gestures finish and undo, half cancel.
Thus each drag case has 720 measured updates per process and 30 finish/cancel
samples each. `--samples`, `--warmup`, `--updates`, `--rounds` and substring
`--filter` control the workload. Small smoke runs are useful for validation but
do not establish stable performance or tail latency.

The runner first builds and copies two Release binaries:

- Plain: no `bench-instrumentation` feature, so internal clocks and counters
  compile out. These timings determine the total editing cost.
- Instrumented: nested thread-local spans in editor/core/SDK. Records both
  inclusive and self time, and calls per operation. These timings attribute
  work and identify repetition. They are not substituted for plain totals.

All builds finish before measurement. Binary order alternates between rounds.
The runner rejects concurrent Cargo/rustc activity detected at run boundaries,
source changes, changed model files, incomplete coverage, duplicate samples,
unbalanced timing totals and mismatched build modes. Boundary checks cannot
exclude a short-lived unrelated workload between checks; keep the machine idle.
Thermal state, hardware, compiler version, relevant build environment, repository
revisions/diffs, source hashes, full source archive, model-subtree hashes and
binary hashes are retained. No model assets are copied into the report.

### Workload and timing boundaries

Mesh selection prefers editable ArtMesh215 when present; otherwise it chooses
the median-size mesh editable at the default parameter pose. Its vertex count
and actual Object/MeshKeyform scope are reported. The largest motion by track
count and largest expression by parameter count are selected. Model geometry,
parameter counts, motion track/key counts and import diagnostics are reported.
Model-specific results must not be generalized to all meshes or long clips.

| Workload | Timed operations |
| --- | --- |
| Property reads | Mesh, Motion and Expression inspector values |
| Commits | Mesh name/opacity/multiply, Parameter default, Motion/Expression fade, Physics node mobility |
| Property drags | Mesh opacity/multiply, Parameter default, Motion/Expression fade, Physics mobility |
| Timeline | Write an existing parameter key, with a retained previous Timeline projection |

`commit` covers `Editor::commit_properties`, including outer prevalidation,
history publication and synchronous post-edit invalidation. `after_commit`
consumes the panel index and CPU preview. Gesture `begin`, each `update`,
`preview`, `finish`/`cancel`, and `after_finish`/`after_cancel` are separate.
Combined totals sum paired phases of the **same input** before computing
percentiles; the report never adds independent P95s.

Import, texture decoding, viewport setup, baseline patch construction, assertions,
undo restoration, report allocation and I/O are outside the timed operations.
Ordinary preview evaluation and scene creation remain inside their stated
phases. Animation uses Editing mode, not physics simulation or Result playback;
Physics mobility here measures configuration authoring, not simulation speed.
The benchmark evaluates each update synchronously, without background-worker
coalescing. This is a cost decomposition, not an input-delivery simulation.

Every measured update must change its candidate value and leave history intact.
Mesh opacity/multiply are checked against actual evaluated drawables, accounting
for inherited appearance and stored-keyform scope. Resource/Parameter values
and Timeline projections are checked directly. Every commit/finish must publish
one history step; undo and cancellation must restore the original values.
CPU Modeling/Animation results must pass production acceptance checks. A frame
accepted here has not been GPU rendered or displayed by an OS window.

### Ownership controls

`unique` does not retain an extra `ObjectIndex` reader across the edit. The
document cache can still use `Arc::make_mut`, but usually owns its only strong
reference. `retained` holds the previous immutable index through the editing
and preview phases, forcing copy-on-write when a local update preserves that
old snapshot. This is a deliberate ownership control, not an assertion that
every UI input has an outstanding reader. The `editor.object_index_unique` and
`editor.object_index_cow_clone` stages distinguish actual execution.

Both modes keep normal production scene/animation state and undo snapshots.
Only the additional panel index reader changes. Timeline always retains the
previous projection, independently of this panel-index control.

The current index shares slot maps, dependency paths, bindings and draw groups.
Object and relation payloads use pages of 32 shared records. A retained reader
therefore causes a shallow copy of the page directory and touched pointer page,
then a copy of each changed record. Unchanged records retain their identity;
stored-keyform appearance edits can leave every base-object record shared.
`editor.object_index_cow_clone` now measures the small index-root copy, while
`editor.index_record_cow_clone` measures detached records. Older results predate
this storage layout and measured the full index clone in the former stage.

Inspector descriptors declare preview capability, write backend and projection
effects separately. Enabling a control's preview does not select scalar writes
or permit structural-cache reuse. Runtime evaluation invalidation remains a
core editing rule. Motion tracks and events are shared sequences: Fade patches
validate their descriptor fields, while Duration/FPS patches additionally check
track endpoints and event bounds. SDK publication still validates the complete
document; these changes reduce repeated candidate work within a gesture.

Check actual native ownership with the existing window harness:

```sh
ZIPZI_BENCH_CHAIN_STAGES=1 ZIPZI_BENCH_PROPERTY_CASE=opacity_drag \
  ZIPZI_BENCH_WARMUP=10 \
  ./tools/benchmarks/properties-benchmark.sh target/property-chain-native-opacity 60 120
```

The feature-enabled native harness records stage counts/times on the UI thread
for each existing `properties_tick`, then emits them outside the input timing
scope. Background worker spans are deliberately not captured. Events use stage
names such as `core.fork_candidate` and `editor.object_index_unique`, share the
tick's ID, and retain warmup association. Use this run to check which headless
ownership regime applies; native CPU and GPU latency continue to come from the
existing Properties report. Do not use instrumented native timings as an
uninstrumented before/after comparison.

### Read the report

`summary.md` lists the median of the three per-process medians, their range,
the median of per-process empirical P95s, and the paired probe/plain median
ratio. It also lists all stages' average calls, mean self time, self share of
phase wall time and inclusive time. `summary.json` retains each process's
statistics, call-count ranges, skips and metadata. Raw per-input values and
stages remain in `round-*-*.jsonl.gz`.

Self times partition the outer root span exactly. Inclusive parent/child times
overlap and must not be added. A low-level copy or validation span is often
nested inside a fork, SDK edit, or editor operation. Memory allocation/free
and scheduling pauses are included in the synchronous wall time; these are
not thread-CPU counters. No allocation-byte or RSS claim is made.

For example, compare `core.fork_candidate` calls before deciding to reuse
candidates, `core.checkpoint_clone` versus `core.checkpoint_swap_indexes` for
copy/index costs, `core.prepare_evaluation` versus `core.evaluate` for cold
preparation, and `core.validate_structure` versus `core.validate_motion` for
transaction validation. Compare index ownership stages before attributing
local-refresh cost solely to the changed object. Large uninstrumented residuals
require additional probes before drawing a refactor conclusion.

Probe overhead matters especially for microsecond reads and Physics patches.
Check repeated plain/probe ratios and run-to-run variation. P95s from 30 finish
samples describe those samples; they are not a robust rare-tail estimate.
Call-count assertions and value/history checks are generally more stable than
millisecond thresholds.

For supplemental macOS call stacks, use the saved plain binary after all timed
runs finish. These stack samples include assertions and untimed restoration, so
do not mix their timings or sample shares into the baseline statistics:

```sh
target/property-chain-unique/property-chain-plain \
  models/local/mao/runtime/mao_pro.model3.json 300 10 12 mesh_opacity_drag unique \
  > target/chain-stack-inputs.jsonl &
chain_profile_pid=$!
sleep 1
/usr/bin/sample "$chain_profile_pid" 5 1 -file target/chain-stacks.txt
wait "$chain_profile_pid"
```

### Refactor comparison

The runner preserves plain binaries and fingerprints. See the [refactor comparison](../../docs/archive/benchmarks/2026-10-21-property-chain-refactor.md) for historical before/after measurements across property policies and index snapshot changes.

## Runtime Editor pairs

R2 uses copied Release executables so compilation never overlaps measurements.
`tools/runtime/editor_benchmark_pairs.py` expects both `baseline-` and `candidate-`
prefixes for `property-chain` (the `property_chain_benchmark` example), `window`
(the `zipzi-editor` binary with `test-support`), `timeline` (`timeline_acceptance`)
and `interaction` (`runtime_interaction_acceptance`). Build each isolated source
version before timing and record source, binary and model hashes. When sharing a
Cargo target directory across source roots, clear the owned package artifacts
between version builds to avoid stale relative dep-info; retain copied binaries.
Each measured process receives a private temporary Runtime directory/profile and
no inherited owner fd, so a resident desktop host cannot intercept its startup.
The short temporary endpoint also avoids Unix socket limits in long output paths.
The first executable alternates by pair (AB, BA), and that order is part of the
resume identity, preventing systematic first/second-position bias.

```sh
python3 tools/runtime/editor_benchmark_pairs.py \
  --binaries target/runtime-r2 --output target/runtime-r2/paired \
  --model models/local/mao/runtime/mao_pro.model3.json \
  --warp 5101be9b-3d35-45a7-8764-b8d62616ada4 --pairs 10 \
  cpu properties color deformations animation timeline interaction
python3 tools/runtime/editor_benchmark_report.py target/runtime-r2/paired \
  --output target/runtime-r2/comparison.json --pairs 10
```

The runner defaults to five alternating fresh process pairs per scene; the R2
record uses ten (`--pairs 10`) and retains all ten pairs. CPU runs have 60
interactions, 10 warmups and 12 updates per gesture; native Properties runs its
Mesh opacity numeric drag and a separate RGB continuous color drag with 30 samples and 10 warmups; deformation uses 120 samples
and playback runs for 5 seconds. Timeline and dual viewport/background-client
probes use 60 measured samples. It checks existing reporter completeness gates,
records `/usr/bin/time -l`, and fingerprints executables/models for safe resume.
For deformation fixtures that need an explicit Mesh, pass `--mesh` with the
UUID shared by both runs. It selects the Mesh for both vertex workloads.
Additional native modes include `navigation` (canvas pan/zoom),
`parameter-track`, `parameter-number`, `parameter-pad` (linked two-axis pad),
`parameter-selected` (track dragging with all visible unlocked Meshes selected),
and `physics` (the 12-case inspector suite, with 5 warmups and 40 measured inputs).
Parameter modes use 10 warmups and 120 measured inputs, verify changed displayed
meshes and unchanged authored history, and retain their parameter/overlay audits.
The probe uses the first visible parameter. Prepare the same fixture with the
requested parameter and its group first in both runs, then pass `--parameter-id`
to require its UUID in every audit. For the pad, put its linked partner next.
`--physics-case` isolates one inspector case while retaining the same correctness
and Undo checks. Report failed checks separately from valid latency samples.
Physics comparisons retain the outer interaction wall time, including property
effects flushed after native event dispatch. Inspector edits may produce no
model preview, so their UI timings remain separate from correlated model
input-to-presentation timings.
It needs macOS, an unlocked native desktop, Metal and the local model. It does not
relax existing timing limits or accept incomplete native traces.

For a paired first-frame comparison, pass `first-frame` with the same Model3
path or native ZIP on both sides. Each process summary includes load-to-GPU and
load-to-presentation times, the viewport extent, and model draw calls. Compare
the median and range across processes because each launch contributes one first
frame. Use `editor_benchmark_report.py --modes properties deformations animation`
for interaction comparisons based on per-process P50/P95.

For R5 comparisons, `--read-batches` adds continuous CPU, independent Preview and
GPU observation cases to `interaction`. Copy the same interaction driver and its
`background.rs` module into both source versions before building. Each case warms
one batch, continues four-target batches during the pointer loop, and cancels and
joins its worker afterward. Reports retain raw input samples and background
completion/worker-step counts; startup work alone does not satisfy overlap.
Runtime admission and completion stay on the UI thread; workers execute Work
without touching RuntimeHost or retaining its locks.
These test-window timings end at a current Metal draw and exclude the compositor;
they do not replace real-window animation playback measurements.

The interaction driver alternates native pointer gestures between two Metal
surfaces, verifies actual panning and current displayed frames, then repeats while
a different Runtime client publishes another model on a worker. The R1 control
adapter runs identical SDK rename/commit work on a separately owned SDK session;
R2 uses the same Runtime as the visible views. It checks visible history remains
unchanged. These headless input-to-current-draw figures exclude OS input delivery,
screenshot readback and compositor presentation; real-window reporters retain
their separate correlated presentation boundary.

The report keeps each operation separate, including per-process P50/P95 values,
their medians and ranges. Allowed increases are the larger of P50 10% / P95 15%
and 0.2 ms CPU / 1 ms input-to-display. A case or timing boundary missing from one
side fails comparison. No pooled average can mask a slow case.

For Mao, the explicit Warp matches the audited editable target in the R0/native
baselines. The default largest Warp has a singular parent deformation and rejects
the gesture even in R1. Preserve a rejected trace separately; never report it as a
low-latency pass. Choose an audited editable target when using a different model.

### Windows shared texture presentation

Windows modeling viewports consume already-recorded worker results before
building their image and overlay. `ZIPZI_PREVIEW_LATCH=0` disables this for a
same-binary callback-only comparison; the default is enabled. `preview_latched`
marks results adopted during viewport rendering. This does not move rendering
onto the UI thread or wait for a result. Compare continuous-drag preview age,
new-preview intervals and UI time together, including coalesced input counts.
For the wall-clock wide-drag workload, `preview_interpolated_motion_gap_px`
estimates position lag by interpolating the intended pointer trajectory at each
observed CPU platform return. It uses logical pixels, excludes OS input delivery
and display scanout, and is not a physical cursor-to-screen measurement. The
delivered-input gap alone may be zero while motion continues between inputs.

Windows canvas overlays use the same ordered instance stream as Metal with
D3D11-native immutable surfaces. For a same-binary GPUI comparison set
`ZIPZI_TRACE_BATCH_MESH_EDGES=1`; leave it unset for the native shader path.
The switch retains full overlays and is recorded as
`diagnostics.native_canvas_overlay` (and the historical mesh keys).
`overlay_shader_surface.fields.pass=0` identifies the complete canvas surface;
it is independent of `paint_shared_surface`, which identifies the model preview.
Detailed traces should have no `overlay.gpui_canvas_fallback` on the native path.
`canvas_overlay_draw` reports instance counts, upload bytes, draw calls and cache
hits. Compare platform CPU submission as well as UI paint and
new-image intervals; lower primitive counts do not establish screen latency.

Windows previews now publish `shared_texture_submitted` and paint through
`paint_shared_surface`, without the former preview `readback`/`compose_image`
sequence. `windows-gpui-trace-report.py` joins both generations to CPU platform
returns. Historical metric keys containing `image` also cover shared surfaces.
A publish timestamp on the new path is an asynchronous submission boundary;
it no longer implies that model GPU execution has completed. Do not interpret
publish-to-paint or platform-return metrics as screen latency. Image atlas events
may still occur for unrelated UI icons and thumbnails.

### Native Function key authoring

On macOS, run from the repository root with an unlocked, active desktop. Use a
fresh output directory and an isolated runtime for each process. The probe opens
a disposable motion on the existing model and does not save it.

```sh
model=models/local/demon_slayer_2k/demon_slayer_2k.zipzi
base=target/function-$(date +%Y%m%d-%H%M%S)
for kind in property property_text property_drag row shortcut row_drag translate rotate scale mesh multi; do
    env -u ZIPZI_DEV_SESSION_DIR -u ZIPZI_RUNTIME_OWNER_FD \
        ZIPZI_RUNTIME_DIR="$(mktemp -d /tmp/zfn.XXXXXX)" ZIPZI_RUNTIME_PROFILE=benchmark \
        ZIPZI_BENCH_FUNCTION="$kind" ZIPZI_BENCH_WARMUP=2 \
        tools/benchmarks/window-benchmark.sh "$model" "$base/$kind" 10 120 || exit 1
done
```

The default bone is `c09_nezuko_Root`. The mesh is `02_body_base`. Override
`ZIPZI_BENCH_TARGET` with a visible object name or unique object ID when testing another rig.
Use `row` for the channel diamond and `shortcut` for K with that row focused.
Both seed a rotation key at zero. Each trial seeks to a fresh 1/30 s coordinate.
The probe checks the expected channel, playhead, absence of a remaining draft
and one history entry per action. Each drag has 18 moves. The sample count
specifies whole actions. The timer yields at least 1 ms between pointer moves.

Read `metrics.json` and `actions.csv` from `function-trace-report.py`.
Dispatch starts at click, text entry, K or pointer release and ends after
synchronous event processing. Presentation uses the first composition of the
matching published animation preview. A dispatch_window link indicates an
untagged request enqueued during dispatch for that exact animation time.
Move percentiles and delivered Hz exclude gaps between gestures. Always report
the number of moves correlated with visible previews. For stepped controls,
compare `requested` (moves that enqueued a matching preview) to `moves` (all
ticks) and `visible` (moves with a distinct presentation). `requested95`
uses the same first-equivalent-or-newer frame as `covered95`, restricted to
those requests. This retains superseded requests without charging unchanged
input steps for time spent waiting for the next value. Existing-key retiming
uses the separate `ZIPZI_BENCH_ANIMATION_DRAG=timeline_key` workload.

### Single-viewport latency experiment on macOS

The following switches are independent and off by default. Run with one
visible viewport, a fixed window size and a foreground window. Keep display
sync enabled and use a separate output directory for every run.

| Variable | Effect |
| --- | --- |
| `ZIPZI_DIRECT_PREVIEW=1` | Prepares a request on the UI thread for one non-isolated editing viewport with a timeline candidate. The evaluator can submit the evaluated scene directly to the preview worker. |
| `ZIPZI_DEFER_KEY_STYLING=1` | Allows a clean, focused Function Editor to dispatch an unmodified K before refreshing keyboard hover styles. Existing invalidations, pending key sequences and text input keep synchronous routing. |
| `ZIPZI_DRAG_LAYER=1` | Enables a temporary Metal surface for a captured Select-tool pose or modeling drag in one viewport. Available in the normal macOS editor and the native benchmark. |
| `ZIPZI_LAYER_PROBE=1` | Adds a benchmark-only CAMetalLayer above the canvas. The layer samples a matched preview and overlay after the normal UI acceptance checks. GPUI continues drawing the window behind it. |
| `ZIPZI_LAYER_INFLIGHT=1`, `2` or `3` | Caps submitted child-layer drawables awaiting presentation. Defaults to 3. The Metal drawable pool still contains up to 3 resources. |
| `ZIPZI_LAYER_CONTROL=solid` or `frozen` | Sends a color or a pre-existing model and handle packet directly from each Function move tick. A small marker in the GPUI canvas records the corresponding paint. These controls measure presentation overhead under load and cannot count as live edits. |

```sh
model="$PWD/models/local/demon_slayer_2k/demon_slayer_2k.zipzi"
ZIPZI_BENCH_FUNCTION=mesh tools/benchmarks/window-benchmark.sh "$model" target/base-mesh 10 120
ZIPZI_BENCH_FUNCTION=mesh ZIPZI_DIRECT_PREVIEW=1 ZIPZI_LAYER_PROBE=1 \
  tools/benchmarks/window-benchmark.sh "$model" target/layer-mesh 10 120
ZIPZI_BENCH_FUNCTION=rotate ZIPZI_DIRECT_PREVIEW=1 ZIPZI_LAYER_PROBE=1 \
  tools/benchmarks/window-benchmark.sh "$model" target/layer-rotate 10 120
ZIPZI_BENCH_FUNCTION=rotate ZIPZI_DIRECT_PREVIEW=1 ZIPZI_DRAG_LAYER=1 \
  tools/benchmarks/window-benchmark.sh "$model" target/drag-rotate 10 120
ZIPZI_BENCH_FUNCTION=shortcut ZIPZI_DEFER_KEY_STYLING=1 \
  tools/benchmarks/window-benchmark.sh "$model" target/focused-key 10 120
ZIPZI_BENCH_FUNCTION=mesh ZIPZI_LAYER_PROBE=1 ZIPZI_LAYER_CONTROL=solid \
  tools/benchmarks/window-benchmark.sh "$model" target/layer-control 10 120
```

GPUI metrics describe the base window even when another layer covers it.
For Function edits read `layer-metrics.json` and `layer-actions.csv`. The report
requires a real presented timestamp for every final edit and matches the
accepted and published textures. For Setup drags and presentation controls
read `layer-summary.json`. Compare `matched_markers` only for inputs observed
in both layers. A layer timeout or discarded drawable has no positive
presentation timestamp. Never infer a visible update from a GPU submission.

For absolute position gestures `covered95` measures the delay to the first
presented update at least as new as each input, using final release if needed.
`scheduled95` includes benchmark timer lateness. `interval95` describes gaps
between distinct move presentations within a gesture. Quote independent
presentation counts, coverage and release latency together. Numeric controls
can intentionally produce no change below the step threshold. For these
controls compare changed values separately from pointer samples.

The diagnostic layer uses a solid background and may cover floating controls,
labels and popups. It retains the regular window to exercise real event routing.
Do not use the probe for interactive work, visual acceptance or multiple
viewports. Disable it to restore the normal canvas.

### Interactive Metal drag trial

Run `ZIPZI_DRAG_LAYER=1 ZIPZI_DIRECT_PREVIEW=1 cargo run --locked --release -p zipzi-editor`
from a clean terminal on macOS to try the temporary surface in the editor.
Unset the variables and restart to disable it. The pinned benchmark probe
takes precedence if both are requested during a benchmark.

The temporary surface is attached for one capture. Every new capture uses
a fresh target so that queued drawables from the preceding drag cannot
reach it. The editor still paints the standard canvas underneath. Text input,
K, numeric scrubs and timeline drags continue through GPUI. Multiple visible
viewports, isolation, the checkerboard, brushes, dialogs and sheets are
excluded. Floating labels and toolbars can disappear during capture.

On a successful edit the child can present the committed preview while the
window catches up. The editor watches the matching texture in GPUI and
removes the child on the first UI frame after a positive drawable presentation
receipt. Cancellation, loss of focus or invalid geometry can retire the layer
early. A 180 ms deadline checked on UI frames bounds normal handoff waits.
The trial does not replace visual acceptance.

For Function `mesh`, `multi`, `translate`, `rotate` and `scale`, use
`drag-metrics.json` and `drag-actions.csv`. The report uses the first
presented layer drawable as the start of coverage and UI removal as the
end. It ignores late layer callbacks and hidden window frames. The first
visible final frame can be on either surface. If the window displayed the
committed texture behind the layer, count it at removal only when the
matching presentation receipt was observed. This is a visibility estimate.
Native layer tree changes can become visible after the CPU records them.
Missing captures, empty intervals, handoff timeouts and missing final
presentations fail the report.
The regular metrics still describe the underlying GPUI window only.
Use `tools/benchmarks/function-trace-report.py --drag-layer` with the run
directory to reprocess this mode. Setup reports are window-only unless
using the pinned probe with the separate layer report.

### Window pacing and Motion shortcut experiment

These controls are opt-in on macOS. Restart the editor after changing them.
Use the same binary and input rate when comparing configurations.

- `ZIPZI_COALESCE_WINDOW=1` works with `ZIPZI_DRAG_LAYER=1`. After the first
  confirmed presentation for that capture, ordinary window frames can be
  coalesced to approximately 30 Hz. The child layer still consumes the newest
  accepted preview. Required presentation, recovery, pending frame callbacks
  and active scene animations bypass this limit. Release and cancellation
  clear it before window handoff. Other dock panels can look less fluid.
- `ZIPZI_DRAG_IMMEDIATE=1` requests unsynchronized presentation on the
  temporary child layer only. This is a separate diagnostic. It can tear,
  and the operating system can still synchronize presentation.
- `ZIPZI_FAST_KEY=1` enables the deferred shortcut styling path. A successful
  plain K in a paused editable Motion can pair its matching key-up with the
  current focus route. The release still propagates through the dispatch
  tree. Intervening input, draw, invalidation, changed focus or text entry
  invalidates the pair. A single visible, non-isolated animation viewport
  can send the committed evaluation straight to the renderer. The UI
  still checks the result against the current document and viewport.
  Repeats and text input do not opt into the pair.
- `ZIPZI_DIRECT_COMMIT=1` also enables direct submission on successful
  Motion pose releases. When a direct commit is pending at prepaint, the
  viewport checks for a ready preview without waiting. This applies to
  fast K and eligible releases. A viewport binding or document version
  mismatch prevents reuse. Playback and isolated views keep their normal
  route.

For example, in the project root with the model variable set as above:

```sh
ZIPZI_BENCH_FUNCTION=mesh ZIPZI_DIRECT_PREVIEW=1 ZIPZI_DRAG_LAYER=1 \
ZIPZI_COALESCE_WINDOW=1 tools/benchmarks/window-benchmark.sh "$model" target/paced-mesh 6 120
ZIPZI_BENCH_FUNCTION=shortcut ZIPZI_FAST_KEY=1 \
  tools/benchmarks/window-benchmark.sh "$model" target/fast-key 6 120
```

For viewport drags compare `drag-metrics.json` across arms. `window_deferred`
counts pacing deferrals and `window_submitted` counts window compositions
submitted during action dispatch, including the moves of a drag. Multiple
deferrals may correspond to the same pending frame. For K use `metrics.json`.
`sync_draws` and `paired_releases` are counts across measured actions.
`key_call95` covers the editor's selection command. `keyed_row95` uses the
first presented CPU frame containing a keyed rotation row paint for the
fixture time. The one-channel Motion fixture makes this match unambiguous.
The metric remains empty when any action lacks that observation, including
possible retained paints. This is a row-level proxy. It cannot determine
pixel visibility through an occluding window. `present95` still measures
the corresponding committed viewport preview.

### Presentation phase and first composition

The projection and picking cache changes apply to ordinary editing. An
existing curve, bone or mesh key write can reuse the channel layout if
the track targets and membership are unchanged. Document identity and
canvas topology identity guard reuse of picking data. New poses still
compare positions before sharing per-mesh geometry.

Two opt-in macOS scheduling probes are available on restart.

- `ZIPZI_DISPLAY_PHASE=1` requires the interactive `ZIPZI_DRAG_LAYER=1`.
  With two outstanding drawables and a stable measured interval, the
  renderer can wait once for a newer pose in the same refresh interval.
  The budget is at most 3 ms and reserves 3 ms for encoding and GPU work.
  A replacement, release or callback can wake the renderer early. The
  `phase_window` and `phase_wake` events record budget and replacement.
  The wait is included in the input-to-presentation metrics.
- `ZIPZI_FIRST_COMPOSE=1` applies to direct Motion commits from
  `ZIPZI_FAST_KEY=1` or `ZIPZI_DIRECT_COMMIT=1`. The editor starts
  evaluation before runtime context synchronization and invalidates the
  viewport for the first composition. The viewport may consume a ready
  preview during rendering. The native menu can refresh after the first
  draw for a matching foreground commit, so menu state can lag briefly.
  Monitor `native_menus_begin` and `native_menus_end` for synchronous
  installation time, including platform work.

Compare each switch independently on the same executable and model.
Collect stack samples in separate runs because sampling affects timings.
