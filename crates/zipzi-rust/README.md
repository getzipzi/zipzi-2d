# zipzi-rust

Experimental CPU playback for an immutable Zipzi document. A model owns the
resource leases. Clone a model or a compiled clip to share it and give each
character its own player. The caller provides a renderer.

## Try it

Run from the workspace root. The example evaluates one second without a window.
It selects the first motion if the ID is omitted and uses the live player for
features outside the compiled subset. An empty timeline shows the setup pose.

```sh
cargo run --locked --release -p zipzi-rust --example play -- /absolute/path/to/model.zipzi
cargo run --locked --release -p zipzi-rust --example play -- fixtures/spine_compat/dating/sequence.json
cargo test --locked --release -p zipzi-rust
```

## Playback from an SDK snapshot

An application using `zipzi-sdk` can share a published snapshot's document and
resource versions with a compiled player. Both handles come from the same
snapshot. The player keeps that version alive after the session changes.

```rust
let snapshot = session.snapshot();
let model = Model::new(snapshot.document().clone(), snapshot.resources().clone());
let clip = model.compile_rig(motion_id)?;
let mut actor = clip.player();
```

The [SDK example](examples/sdk_playback.rs) opens a project once and uses
the existing animation clock for a single motion with fades disabled.
Pass its local time to `actor.sample(position.local_time.min(clip.duration()))`
to hold the last pose during the authored loop tail. A host with a clock
already running can reuse its positions. The example reports unsupported
clips at setup and keeps one playback path for the whole run.

```sh
cargo run --locked --release -p zipzi-rust --example sdk_playback -- /path/to/model.zipzi
```

`zipzi-sdk` is a development dependency for this example and its tests.
The SDK and Editor keep their existing playback behavior.

## Playback

```rust
use std::path::Path;
use zipzi_rust::Model;

fn tick(path: &Path, workspace: &Path, id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let model = Model::open(path, workspace)?;
    let clip = model.compile_rig(id)?;
    let mut actor = clip.player();
    let frame = actor.advance_looping(1.0 / 60.0)?;
    for draw in frame.draws() {
        let asset_id = &model.document().asset_order()[draw.texture];
        // Submit positions, UVs, indices, sampling flags, blend and tint to a renderer.
        println!("{asset_id}  {} triangles", draw.indices.len() / 3);
    }
    Ok(())
}
```

Use absolute paths and keep the workspace available while a model is live.
Check `model.diagnostics()` for resource issues. For an existing snapshot use
`Model::new(document, resources)`. `Model::import_spine` takes a Spine JSON or
binary export with its atlas and images alongside it.

- **Compiled clip**. Compile once per motion ID. The player samples a single
  raw skeletal timeline with setup skins. `sample(t)` accepts local seconds
  including both endpoints. `advance(dt)` holds at the end and
  `advance_looping(dt)` wraps at the raw duration. The live player handles
  native fades and the extra held frame for authored loops. Negative deltas
  and non-finite times fail.
  Use `clip.events_between(previous, through)` for raw events in an interval
  `(previous, through]`. Pass `None` to include time zero. Split intervals
  spanning a loop at each wrap.
- **Live player**. Use `let mut actor = model.player();` then
  `actor.playback_mut().schedule_motion(id, 0.)?;` and `actor.advance(0.)?;`.
  Subsequent `advance(dt)` and `seek(t)` return a borrowed `DrawableFrame`
  including model opacity. Use the live clock for mixing, parameter inputs,
  native Functions, physics, expressions, warps, deforms, masks or clipping.
  `compile_rig` signals unsupported features with `UNSUPPORTED_RIG_CLIP`.
  Other errors should be reported to the caller.

Compiled clips share indexed curves, attachment and draw-order layouts,
prebound skeletons, mesh influences, UVs and indices. Each sample evaluates
the curves, FK, IK, transform and path constraints, tint, sequence frames and
skinning at the requested time. Only discrete layout changes require a new
binding. Compilation limits the product of layout count and combined
bone/slot/mesh count to two million. There is no sampled pose or vertex cache.
Player storage is reused, though some constraints still allocate temporary
arrays. `worlds()` exposes the latest solved bones. Consume each frame before
mutating its player again.

`Frame::positions()` is a contiguous model-space XY stream, Y up.
`Frame::draws()` yields visible meshes back to front with positions, UVs,
local indices and materials. Mesh and texture numbers index `mesh_order()`
and `asset_order()`. Static slices are borrowed. There is no GPU upload,
batch merging or rasterization in this package.

## Reproduce the CPU comparison

Use an external Spine 4.3 checkout with its example exports, CMake and a
C++11 compiler. Tested on macOS with spine-runtimes at
`b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c`. The benchmark driver builds
against that checkout separately. The Rust library has no spine-cpp dependency.

```sh
uv run --locked python crates/zipzi-rust/bench/compare.py --spine-root /path/to/spine-runtimes
```

The seven cases in `bench/compare.py` are a fixed shared subset of the
example exports. They cover 340 distinct time steps at 60 Hz. The first
second is truncated before the end of short non-looping motions. Loading,
compilation, the initial pose and validation are outside timing.

1. The Rust probe checks each compiled frame against Zipzi MotionPreview,
   including order, texture, UVs, indices, material and vertex positions.
   The harness matches Spine positions one to one as unordered points
   (tolerance 0.05 model units). It also requires both Spine vertex sets
   to agree exactly. This does not check Spine pixel or texture equality.
2. `spine_cpp` advances AnimationState, solves the skeleton and calls
   SkeletonRenderer, including CPU clipping and batching. `spine_xy`
   performs the same animation and skeleton updates, then writes only
   region and mesh XY through the public attachment APIs, skipping clipping
   and material output. `zipzi_rust` produces the compiled frame described
   above. `motion_preview` uses Zipzi's full preview and owned drawables.
3. For each workload the harness runs eight trials with balanced order.
   Each trial discards 12 warmup segments and measures 100 segments by
   default. Time per frame is segment time divided by its frame count.
   Results use the median of trial medians. The reported p95 within each
   trial is for segment averages. Speedups are baseline time divided by
   compiled time. Aggregate speedups are medians across cases.

Per-trial measurements are in `target/zipzi-rust-bench/results.json`.
Use `--output FILE` to redirect them or `--no-build` to reuse both probes.

## CPU multi-instance comparison

```sh
uv run --locked python crates/zipzi-rust/bench/multi.py --spine-root /path/to/spine-runtimes
```

Run from the workspace root with the same toolchain as the comparison above.
The script builds a standalone Rust timing driver and links a small C++ bridge
to the external static library. None of this bridge is linked into zipzi-rust.
Use `--native /absolute/path/model.zipzi` for extra Rust-only cases using the
first motion. The defaults are `--counts 1 16 64 256 1024 --threads 4 --frames 96`.
Results, including individual frame times in ns, go to
`target/zipzi-rust-bench/multi.json`. Use `--no-build` to reuse built probes.

Each batch shares one model and motion. Actors have independent clocks,
poses and output storage. Phases are evenly distributed around the loop and
shift by a quarter of one interval between trials. Each frame advances all
actors by 1/60 s. The same driver runs a serial loop or partitions actors
evenly among persistent workers, including the calling thread. Parallel
timings include both frame barriers. The OS assigns CPU cores.

- `rust` samples a raw RigClip at the current loop time.
- `direct` calls Animation::apply directly and outputs XY only, skipping events.
- `xy` uses AnimationState and outputs XY only.
- `commands` uses AnimationState and one SkeletonRenderer per actor, retaining
  all command chains, including CPU clipping and batching.

After 12 warmup frames, each of four balanced trials times individual whole
batches. P50 and nearest-rank P95 pool all measured frames. Loading, actor and
thread creation, validation, GPU work and display are excluded. The driver
first runs the paired single-clip validation. After each timed trial it checks
each Rust actor's clock and bone matrices against a fresh sequential reference
and compares every Spine actor's final XY set one-to-one with Rust. The XY
paths skip clipping, so use the fixed paired clips. Native cases only check
Rust playback. This benchmark measures throughput for one motion at a time.
