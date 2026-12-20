# zipzi-rust

CPU skeletal animation playback for games. Export each motion once, then load
it without a Zipzi project, SDK session, renderer or editor. The default build
uses the skeletal math in `zipzi-eval`, shared data types in `zipzi-contract`
and the compile-time `zipzi-api-derive` macros. It has no dependency on
`zipzi-core`, `zipzi-project`, `zipzi-animation` or `zipzi-sdk`.

## Export a motion offline

Run from the workspace root. Give the exporter a new directory in an existing
parent. Select the motion by ID or unique name. Omit it for the first motion.
Spine JSON and binary exports require their matching atlas and images.

```sh
cargo run --locked --release -p zipzi-rust --features authoring --bin zipzi-bake -- /path/to/model.zipzi /tmp/hero-idle idle
cargo run --locked --release -p zipzi-rust --example game -- /tmp/hero-idle/clip.zzr
```

Ship `clip.zzr` and its numbered PNG files. The binary holds curves, skeleton,
mesh bindings, material data, discrete layouts and events. A version and schema
signature guard the format. Keep the exporter and player in sync and rebuild
clips when the schema changes. Keep the original project as the editable source.

## Embed in a Rust game

Add the path dependency to the game's Cargo.toml. Build the exporter in a
separate invocation so Cargo keeps authoring features out of the game.

```toml
[dependencies]
zipzi-rust = { path = "../zipzi/crates/zipzi-rust", default-features = false }
```

Load a clip once and create one player per character. The [headless game
example](examples/game.rs) runs two characters for 120 frames.

```rust
use zipzi_rust::{RigClip, Status};

fn play(bytes: &[u8]) -> Result<(), Status> {
    let clip = RigClip::from_bytes(bytes)?;
    let mut actor = clip.player();
    for tick in 0..120 {
        let frame = actor.sample_playback(tick as f64 / 60.)?;
        for draw in frame.draws() {
            // Submit draw.positions, draw.uvs, draw.indices and draw state here.
            let texture = format!("{}.png", draw.texture);
            println!("{texture}  {} triangles", draw.indices.len() / 3);
        }
    }
    Ok(())
}
```

- Load textures once. `draw.texture` selects the numbered PNG and indexes
  `clip.texture_ids()`. `draw.mesh` indexes `clip.mesh_ids()`. Draws run back to
  front with local triangle indices, tint, blend mode and sampling flags.
  Positions are model-space XY with Y up. The host handles texture upload,
  batching and rendering. Consume the borrowed frame before mutating the
  player. `actor.worlds()` exposes the latest transforms in `clip.bones()` order.
- `sample_playback(elapsed)` takes absolute seconds from the game clock.
  It follows the motion's loop flag and period, including the authored hold
  at the end. Non-looping motions hold the final pose. `sample(t)` accepts
  local seconds in `[0, duration]`. `advance(dt)` stops at the end and
  `advance_looping(dt)` wraps at the raw duration. Times must be finite and
  nonnegative.
- Read raw events with `clip.events_between(previous, through)` for the
  interval `(previous, through]`. Pass `None` to include time zero and split
  intervals at each wrap. Sampling does not dispatch events automatically.
- Cloning a clip shares static data. Each player owns its clock, pose and
  reusable vertex buffers. Sampling solves FK, IK, transform and path
  constraints, tint, sequences and skinning at the requested time. Path
  constraints can allocate temporary arrays. No per-frame vertex cache is
  stored.

## Supported content and optional tools

The standalone player supports one skeletal motion per clip with setup skins.
Use separate players for independent characters. Mixing, fades, parameter
inputs, Functions, physics, expressions, warps, deforms, masks and polygon
clipping are outside this playback subset. Unsupported rig features fail
export with `UNSUPPORTED_RIG_CLIP`. The compiler limits the product of layout
count and combined bone, slot and mesh count to two million.

Enable `authoring` only in tools that open projects or import Spine.
`Model::open` needs absolute paths and a workspace for live resource leases.
Check `model.diagnostics()` for resource issues. `model.player()` uses full
live preview. `model.compile_rig(id)` returns an independent clip.
`clip.to_bytes()` serializes the clip. Keep the model separately if you need
its document or textures. The former `RigClip::model()` accessor is removed.

Enable `sdk` for the [snapshot example](examples/sdk_playback.rs). It also
enables `authoring`. An SDK host can reuse the existing animation clock for
a single motion with fades disabled. The SDK and Editor retain their
existing playback behavior.

```rust
let snapshot = session.snapshot();
let model = Model::new(snapshot.document().clone(), snapshot.resources().clone());
let clip = model.compile_rig(motion_id)?;
let mut actor = clip.player();
let frame = actor.sample(position.local_time.min(clip.duration()))?;
```

```sh
cargo run --locked --release -p zipzi-rust --features authoring --example play -- /path/to/model.zipzi
cargo run --locked --release -p zipzi-rust --features sdk --example sdk_playback -- /path/to/model.zipzi
cargo tree --locked -p zipzi-rust --no-default-features
cargo test --locked --release -p zipzi-rust --no-default-features --all-targets
cargo test --locked --release -p zipzi-rust --all-features --all-targets
```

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

1. The Rust probe reloads the binary clip and checks every frame against Zipzi MotionPreview,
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
