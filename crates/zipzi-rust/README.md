# zipzi-rust

Experimental playback for an immutable Zipzi document. CPU playback is the default. A model owns the
resource leases. Clone a model or a compiled clip to share it and give each
character its own player. An opt-in wgpu experiment includes an offscreen renderer.

## Try it

Run from the workspace root. The example evaluates one second without a window.
It selects the first motion if the ID is omitted and uses the live player for
features outside the compiled subset. An empty timeline shows the setup pose.

```sh
cargo run --locked --release -p zipzi-rust --example play -- /absolute/path/to/model.zipzi
cargo run --locked --release -p zipzi-rust --example play -- fixtures/spine_compat/dating/sequence.json
cargo test --locked --release -p zipzi-rust
```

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
and `asset_order()`. Static slices are borrowed. The CPU player leaves drawing to the host.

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

## GPU experiment

The `gpu` feature adds wgpu 29 and a batch for one compiled skeletal clip.
Curves, constraints, draw order and attachment selection run on the CPU. Each
actor can sample a different time. The batch retains immutable bind vertices
and all influences, including meshes with more than four weights per vertex.
Unparented points use an extra identity matrix.

| `gpu::Skinning` | Dynamic geometry upload per actor | Renderer input |
|---|---|---|
| `Cpu` | 8 bytes per vertex slot | XY buffer filled by the CPU player |
| `Compute` | 24 bytes per bone including identity | XY buffer filled by one compute dispatch per batch |
| `Vertex` | Same matrix palette | Vertex shader applies the weights while drawing |

Use `gpu::Batch::new(device, &clip, capacity)` once and call
`batch.encode(queue, encoder, &times, mode)` with a nonempty slice of clip-local
times. Use the same device and queue throughout. Submit the frame before
reusing this batch. Discard the frame if encoding fails. Each invocation
writes to queue staging memory. CPU and compute output is GPU resident at
`batch.positions()`. Its vertex stride spans all reachable attachments and
distinct sequence geometries. The compute dispatch also processes hidden
slots. Draw only parts listed by `batch.draws(actor)`. Each part's position
range starts relative to `actor * batch.stride()`. The vertex path skips the
intermediate write. Import `gpu::VERTEX_WGSL` into your vertex shader, bind
`batch.vertex_buffers()` as read-only storage at group 0 bindings 0 to 2 and
set `bones_per_actor` to `batch.bone_stride()`. See
[the grid renderer](examples/gpu/grid.rs) for a working integration.
`batch.readback` is a blocking diagnostic for CPU and compute modes only.

### Test and benchmark

Run on a real GPU with compute and vertex storage support. These commands
cover the bundled fixture, a native project and the shared Spine exports.

```sh
cargo test --release --locked -p zipzi-rust --features gpu
cargo run --release --locked -p zipzi-rust --features gpu --example gpu -- fixtures/spine_compat/dating/sequence.json - 1,16
cargo run --release --locked -p zipzi-rust --features gpu --example gpu -- /path/to/model.zipzi - 4,64,256 target/grid.png
uv run --locked python crates/zipzi-rust/bench/gpu.py --spine-root /path/to/spine-runtimes --native /path/to/model.zipzi
```

Arguments are the file, motion name or ID (`-` selects the first), comma-separated
actor counts, and an optional **new** PNG path. The PNG uses vertex skinning
for the first actor count. Timings go to stdout as JSON. The Python harness
runs three repetitions by default, rotates the actor counts and summarizes
the median of all segment averages in `target/zipzi-rust-bench/gpu.json`.

The experiment compares three paths in zipzi-rust. The Spine examples provide
input assets only. All paths render the same textured 1280 × 720 grid on the
GPU. The example renders double-sided triangles with premultiplied normal,
additive, multiply and screen blending. It splits successive actors at any
draw-list change. Matching actors share one instanced draw per layer. Tile
clipping keeps actors disjoint. The grid does not model overlapping characters,
editor effects or an application compositor.

- Validation compares visible compute vertices against independent CPU samples
  over the first second plus endpoints and two subframes. The distance limit
  is 0.001 model units plus 0.00001 times distance from the origin.
- Both GPU methods are compared against the CPU-skinned grid for one image per
  actor count. The check rejects empty output or more than 1% of covered
  pixels plus two pixels differing by over three levels in any RGBA8 channel.
  This tests the skinning paths with a common renderer.
- Each method warms up for eight frames. Twelve trials cycle through all six
  execution orders twice. A trial submits eight frames, waits for GPU completion
  and divides elapsed wall time by eight. This measures throughput. The
  `submit_us` field omits the final wait and can include queue backpressure.
  Geometry byte counts exclude material updates. Loading, pipeline creation,
  readback, validation, PNG encoding and display presentation are excluded.
