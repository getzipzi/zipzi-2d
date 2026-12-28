# zipzi-rust

Export a model once. All actors share its immutable geometry, texture
catalogue and motion plans. The default library loads the package on the CPU
without Core, Animation, Project, SDK, Editor or a graphics device.

## Export and run

Use a new output directory with an existing parent. Spine JSON and binary
exports need the matching atlas and images. Native projects retain document IDs.
Spine uses logical source names under the input stem or an explicit namespace.
Before baking, `zipzi-bake` prints import diagnostics to stderr with their
codes and resource IDs. Missing model3 motion or physics files produce
warnings and the export continues with the resources the importer loaded.
An export fails as a whole if an included motion cannot be compiled.
The command compares source counts with the decoded model for motions,
registrations, skins, meshes and textures. It reports unused source assets
separately. All mesh and sequence references count, even in inactive skins
and hidden masks. A missing required image fails the export and identifies
the mesh and texture. The same counts and exclusions are available in
`Package::report` alongside `source_textures`.

```sh
cargo run --locked --release -p zipzi-rust --features authoring --bin zipzi-bake -- /path/to/model.zipzi /tmp/hero
cargo run --locked --release -p zipzi-rust --no-default-features --example game -- /tmp/hero
```

Ship the directory containing `model.zzr` and the numbered PNGs. Version 2
uses top-left texture UVs with V increasing downward. Model coordinates
remain Y-up. Models with per-Bone track fades use an extended v2 schema.
They require a player that supports this signature. Models without such
overrides keep the original v2 encoding.

The binary holds logical records for the whole model. The loader checks the format and
schema, bounds decode costs and prepares the runtime tables. Re-export from
the editable source whenever the experimental schema changes. The exporter
validates a temporary directory before renaming it. For a hot update, load
a new directory and swap the complete model and resources together. Keep
the previous pair alive until its actors and pending GPU submissions retire.

Use `GameModel::load_with_limits` with `TextureLimits` to cap the longest
texture edge, total PNG bytes and total RGBA8 bytes before switching models.
Shared payloads count once. Include mipmaps and device overhead separately
when budgeting for the GPU.

## Interactive player on macOS

Run the [player example](examples/player/main.rs) with the package directory
produced by `zipzi-bake`. The optional `player` feature uses AppKit and Metal.
The default runtime stays CPU-only.

```sh
cargo run --locked --release -p zipzi-rust --features player --example player -- /tmp/hero
cargo run --locked --release -p zipzi-rust --features player --example player -- /tmp/hero idle --canvas 1920x1080
cargo run --locked --release -p zipzi-rust --features player --example player -- /tmp/hero idle --interpolate
```

The player starts with the first motion. Pass a motion ID or a unique name
to start with another clip. Choose a motion from the menu, press Space or
click Pause to toggle playback, and drag the slider to scrub. The preview
repeats each clip over its raw duration.

The camera fits the first nonempty frame of each motion and stays fixed
during playback. Use `--canvas WIDTHxHEIGHT` to frame a known canvas centered
on the model origin across all clips.

`--interpolate` keeps the simulation at 60 Hz and normally evaluates geometry
at 30 Hz. It adds one tick of display latency. Leave it off for exact sampling.

## Embed in a Rust game

```toml
[dependencies]
zipzi-rust = { path = "../zipzi/crates/zipzi-rust", default-features = false }
```

```rust
use std::path::Path;
use zipzi_rust::{GameModel, Status};

fn play(directory: &Path) -> Result<(), Status> {
    let (package, textures) = GameModel::load(directory)?;
    let model = package.model;
    let idle = model.motion_by_name("idle")?;
    let motion = model.motion_by_name("motion")?;
    let mut actors = [model.instance(), model.instance()];
    for pair in [[idle, motion], [motion, idle]] {
        for (actor, handle) in actors.iter_mut().zip(pair) {
            actor.select(handle)?;
            let frame = actor.advance_to(0.5)?;
            for draw in frame.draws() {
                let png = &textures[draw.texture];
                std::hint::black_box((png, draw.positions, draw.uvs, draw.indices));
            }
        }
    }
    Ok(())
}
```

`GameModel::from_bytes` accepts the model alone if the host manages resources.
Bind using `textures()` in catalogue order. Check dimensions and SHA-256 before
publishing a replacement. Handles belong to one prepared model generation.
Resolve stable IDs again on reload. Use `model.motion_issues(handle)?` to
inspect virtual parameters, part opacity and effect bindings in track order.
A borrowed frame lasts until the actor is
mutated. Copy or upload dynamic buffers before advancing it again.

- `sample(t)` samples local seconds without events or integration.
  `sample_editing(t)` replays skeletal physics from setup.
- `sample_playback(t)` samples the cycle without dispatching events. During
  the loop tail, skeletal channels hold and scalar curves can interpolate
  back to their first key.
  `advance_looping(dt)` loops over the raw duration.
- `Instance::advance_to(t)` plays the selected clip on the absolute grid.
  `seek(t)` suppresses historical event delivery. Use `snapshot` and
  `restore` within one generation, or `fork` for independent actor state.
- `Activation::new(handle)` inherits the motion's authored mix mode. Set
  `mode` on the activation to override it. `Activation::immediate(handle)`
  disables all fades, including track-specific spans. A zero registration
  fade alone still allows a track to specify its own fade.
- `model.timeline()` schedules activations. Starts replace other motions in
  the same lane. Separate lanes mix in activation order. `advance(dt)` starts
  due motions on the current update. `advance_to(t)` and `seek(t)` use a
  60 Hz grid and isolate the fractional display sample. Events include
  activation and cycle IDs. The scheduled preview excludes initial time-zero
  events. The raw selected-clip event stream includes that initial boundary.
  `Timeline::frame_events()` reads the last display step, including after
  a seek or restore. Use `events()` for newly crossed effects. Cancelling
  `advance_to_with_progress` leaves both streams and the previous frame intact.
- `motion_ports(layer)` borrows numeric Function results from the last
  published frame of an instance or timeline. Each call path has its own
  entry, in evaluation order. Inactive values are `None`. The iterator
  excludes unused branches and does not step the clock or deliver events.
- Call `advance_hidden_to(t)` for culled actors. Their physics and events
  advance without building geometry. Check `has_current_frame()` before
  reading matrices, parameters or geometry. Call `advance_to(t)` when
  visibility returns, even at the same timestamp.

### Interpolated display and precomputed clips

For a live actor call `timeline.advance_interpolated_tick(tick)` with consecutive
absolute 60 Hz tick numbers. Draw the returned view. After the first tick,
the picture trails events and physics by 1/60 s. For example, ticks 0 through
4 present samples 0, 0, 1, 2 and 3. The player starts at tick 1. Jumps, restores
and ordinary advances restart the pair. `timeline.frame()` stays at the latest
fully evaluated endpoint. Use `advance_to` for exact hit testing and fast input.

The player blends positions, opacity and colors, including hidden mask sources.
It can evaluate both frames on one tick at startup, at motion boundaries, or
when draw order, images, clipping or compositing prevent interpolation. It
also reconstructs a held parameter step or pulse when its midpoint error
exceeds 5% of that parameter's range. Other rapid changes can still be
smoothed out. Measure peak time as well as average cost.

For a short motion with known inputs, cache one pass in memory. This example
uses the player's raw clip duration and immediate activation.

```rust
use zipzi_rust::{Activation, CompiledModel, MotionHandle, RetainedFrame, Status};

fn precompute(model: &CompiledModel, motion: MotionHandle) -> Result<Vec<RetainedFrame>, Status> {
    let count = (f64::from(model.plan(motion)?.duration()) * 60.).ceil() as u64;
    let mut timeline = model.timeline();
    timeline.schedule(0., Activation::immediate(motion))?;
    (1..=count)
        .map(|tick| Ok(timeline.advance_to(tick as f64 / 60.)?.retain()))
        .collect()
}
```

Pass `frames[i].view()` to the renderer with the same texture catalogue.
Budget eight bytes per vertex per frame plus draw and mask data. The packets
capture the resulting physics and pose for that pass. They omit event delivery
and simulation state. Repeating the same pass can introduce a seam if the
final pose differs from the initial pose. Recompute for new inputs, expressions
or blends. `zipzi-bake` exports the model and motion plans. The frame cache
lives in the host and does not change the package format.

## Tools and checks

Enable `authoring` for `Model::open`, `Model::import_spine`, `Model::compile`
and `Model::bake`. `Model::player` drives the full authoring preview.
The SDK example uses `Snapshot::compile_playback` directly. Repeated reads
of a snapshot reuse its plan. Drafts reuse bone, slot and skin bindings when
the skeleton and ordered mesh identities are unchanged. Replacing a mesh's
vertex positions invalidates its geometry. Hold the snapshot
while reading its resource versions. The comparison probe verifies geometry
and material fields against the source evaluation.

```sh
cargo build --locked --release -p zipzi-rust --features authoring --example inventory --example paths --example compare
uv run --locked python crates/zipzi-rust/bench/inventory.py --output target/playback-audit
target/release/examples/paths /path/to/model.zipzi -
uv run --locked python crates/zipzi-rust/bench/paired.py --spine-root "$SPINE_ROOT" --base /path/to/baseline/compare --candidate target/release/examples/compare --output target/playback-pairs.json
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

1. The Rust probe reloads the model package and checks every frame against Zipzi MotionPreview,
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

- `rust` samples a selected motion at the current loop time.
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

## Control and rendering boundaries

Use `set_parameter`, `set_bone`, `set_expression`, `set_effects` and
`set_attachment` on the actor for local sampling. On a timeline, supply a
timestamp with each change so a backward seek can replay the same inputs.
Use `schedule_parameter_input(at, id, value)` for a clamped baseline write
before motion mixing, matching the preview. `release_parameter_input(at, id)`
restores the authored default and allows automatic blinking to resume.
`set_parameter` applies a persistent override after motion mixing until
the host releases it with `None`.
Use `set_skins` for an explicit ordered stack, including an empty stack.
`setup_skins` restores the authored selection. Inspect the individual result
slots after `advance_batch`. Split disjoint slices across the host's workers
and consume the frames in the original order.

`draws()` carries color geometry. `dependencies()` includes hidden alpha
sources. `offscreens()` describes groups. A host must respect these masks,
parent groups and blend boundaries. Spine geometry has already been clipped.
`FrameBuffers::append` copies to a contiguous host buffer and rebases the
indices. For an asynchronous consumer, `RenderFrameView::retain()` copies
dynamic geometry and pins the model. The resulting `RetainedFrame::view()`
remains valid across updates and after the actor drops. Keep texture leases
alive until submission. For wgpu, call `WgpuRenderer::sync_playback` before reusing the actor.
A submitted GPU command owns its buffers. A new model generation invalidates
the stream bindings even if the texture names are unchanged.

The supported function subset includes numeric curves, scalar grids, scalar
operators and nested calls. Ordered rotation constraints read the incoming
pose before writing any offset. Linked expressions read the same parameter
snapshot before the expression manager mixes their contributions. Unsupported
targets return an error. The full authoring preview provides inspection and traces.

## Reproducible probes

`model_cost` varies the catalogue from zero to 100 motions and animates up
to 1,024 actors. It checks heap growth, release and warmed-up switching.
`inventory.py` defaults to the distributable fixtures. Add `--spine-root`
or `--local` for optional inputs. The probe preserves the 61 historical
digests and separately visits discrete keys, resets and events in reverse
order, including adjacent representable times within the clip. Build the
same example with `--features sdk` to check a frozen snapshot by source
motion ID as well as the reloaded package. Scheduled checks compare parameters,
model opacity and frame events even when there are no visible meshes. Mixed
motions also compare world transforms outside the historical digest.
For motions with preview events, a separate hidden timeline checks each
60 Hz update through release or two wraps against the authored event times.
The report counts verified host deliveries in `deliveries`. This includes a
one-second end key on tick 61 when the scheduled activation starts on tick 1.
Compare like-for-like runs using
`--baseline target/previous/inventory.jsonl`. New reports match motions by stable
package ID. Only legacy reports use name and occurrence. Comparisons preserve
the texture order used for hashing in `frame_resources` alongside the actual
import order in `resources`. When upgrading from older reports, start with a
fresh scan without `--baseline` to avoid inheriting an unknown slot order.
Keep local reports private.
`paired.py` reports each P50/P95 ratio and flags candidates for a reversed run.

Run `cargo run --locked --release -p zipzi-rust --features sdk --example sdk_cost`
to alternate cold compilation with recompilation after editing the first key.
The probe checks a second read of the same snapshot, reuse of unaffected
blocks and a 600-step two-layer seek against forward playback.

The example ABI in [host.h](hosts/host.h) is experimental. It uses positive
owner-thread handles and negative status codes. Error text has static lifetime.
Drop each model, actor and buffer once. Copy the output before advancing an
actor. Reacquire a WASM array view whenever linear memory grows. These macOS
commands use a temporary directory and the checked-in weighted example.

```sh
cargo run --locked --release -p zipzi-rust --features authoring --example model_cost
tmp=$(mktemp -d)
cp fixtures/playback/weighted.json "$tmp/weighted.json"
cp fixtures/spine_compat/dating/dating.atlas "$tmp/weighted.atlas"
cp fixtures/spine_compat/dating/tile.png "$tmp/"
cargo run --locked --release -p zipzi-rust --features authoring --bin zipzi-bake -- "$tmp/weighted.json" "$tmp/hero"
cargo build --locked --release -p zipzi-rust --no-default-features --example host --example game
target/release/examples/game "$tmp/hero"
clang -Wall -Werror crates/zipzi-rust/hosts/smoke.c target/release/examples/libhost.dylib -o "$tmp/smoke"
"$tmp/smoke" "$tmp/hero/model.zzr" >"$tmp/reference.xy"
cargo build --locked --release -p zipzi-rust --no-default-features --target wasm32-unknown-unknown --example host
wasm-bindgen --target web --out-dir "$tmp/js" target/wasm32-unknown-unknown/release/examples/host.wasm
node crates/zipzi-rust/hosts/smoke.mjs "$tmp/js/host_bg.wasm" "$tmp/hero/model.zzr" "$tmp/reference.xy"
```

Use the wasm-bindgen CLI version matching Cargo.lock. A build with
`--target aarch64-apple-ios` or `--target aarch64-apple-ios-sim` checks
linking for that target. Device tests require a separate embedding host.

### Mixed-model crowd

Continue with the temporary directory above. The probe alternates lanes,
changes motions and compares event delivery and common visible frames
between full-rate and staggered quarter-rate updates. It measures CPU time
including worker communication. Checks and model loading are outside the
timed loop. The probe also verifies that a failed update leaves a retained
frame usable and the previous generation retires after its last lease.
The `retirement` example repeats parallel loading, publication,
first display and release 100 times. It reports requested heap bytes on the
CPU and checks weak references after every replacement.

`visibility` schedules 40 activations on two lanes and compares a full-rate
instance to a copy that only draws every 24th tick. It checks delivered events
on all 600 ticks and compares bone transforms, vertices and draws on return.
With a `skin-base` skin it also alternates that skin and the default. The
model index follows argument order. Each row reports the same total event
count for the run. Timings and allocation totals cover only the steps in
that row, including the first step and excluding scheduling and validation.

```sh
cp fixtures/spine_compat/reach-4.2.json "$tmp/reach.json"
cp fixtures/spine_compat/dating/dating.atlas "$tmp/reach.atlas"
target/release/zipzi-bake "$tmp/reach.json" "$tmp/reach"
for name in hair joy strands; do
  target/release/zipzi-bake "fixtures/function/playback/$name-v53.zipzi" "$tmp/$name"
done
for probe in crowd retirement visibility; do
  cargo run --locked --release -p zipzi-rust --no-default-features --example "$probe" -- "$tmp/reach" "$tmp/hero" "$tmp/hair" "$tmp/joy" "$tmp/strands"
done
```

## Discovering a model

Bake a native project, Spine export or `.model3.json` into a new directory.
Version 2 adds the optional source canvas, ordered motion groups, expression
registrations and hit areas. Re-bake experimental version 1 packages before switching
directories. Keep the old package with its original runtime.

Read `parameters()`, `parts()`, `expressions()`, `motion_groups()`,
`registrations()`, `slots()`, `skins()` and `meshes()` in model order.
Each entry in `expression_registrations()` has its own ID for binding.
Its `asset` indexes `expressions()`. Repeated model3 declarations share one
asset and its fade settings. Registrations follow the imported asset ID
through renames, including reuse of the old name by another asset.
Native projects saved without declaration
provenance can only expose the assets they retained. Use
`model.bind(ObjectKind::Parameter, Lookup::RuntimeId("ParamEyeLOpen"))`
and `actor.set_bound_parameter(eye, Some(0.5))`. A binding belongs to
one generation. A mismatch within one namespace reports STALE_HANDLE.
A different namespace reports FOREIGN_HANDLE. Name lookup rejects empty
and ambiguous strings. Runtime IDs are available for parameters, parts
and meshes. Other kinds have IDs and names.

`hit_areas()` preserves missing and explicitly empty lists separately.
Inspect `hit_issues()` or `Package::report.hit_issues` for unresolved,
unspecified and dangling targets. The optional canvas is source metadata
in pixels. Model geometry stays Y-up. To display setup with no motion,
use `actor.sample_layers(&[])`.

## Playback identity

Use the serial returned by `schedule` with `playback`, `pause` or `cancel`.
Set `Activation::looping` to Inherit, Once or Loop and `speed` to a finite
positive multiplier. A loop holds the final frame for one authored frame.
Speed scales the local clock and fades. Pausing freezes that activation.
Other layers, shared physics and the interactive clock keep running.

Read `lifecycle()` and `events()` after a successful advance. Each stream
uses step order and then layer activation order. Lifecycle reports start,
first interruption, completed cycles and retirement in that order for each
layer, followed by pre-start cancellations in command order. A seam still
belongs to the old cycle. The next sample beyond it reports completion
and includes the next cycle's zero key. Once clips complete at the last
sample, including zero-duration clips. An interruption identifies its
replacement, lane stop or explicit cancellation. The final sample precedes
retirement. Nested calls contribute to the pose without a second event
stream. Seek, restore and repeated display do not dispatch historical effects.

## Querying a pose

`actor.pose()` or `timeline.pose()` copies an independent read-only sample
after a successful display update. A hidden timeline returns None. World
matrices and socket axes are in model space. Apply the host transform once.
The selected skin stack, resolved slot members, current parameters and
part channels belong to that same sample.

`hits_at` and `hits_along` include boundary contacts and return every
overlap, in slot order followed by registration order. The first group uses
active, deformed Spine polygons. The second uses pre-clip mesh bounds,
including enabled transparent targets. Use `contains_exact` to test mesh
triangles. Disabled meshes, unresolved references, empty attachments and
zero-area shapes produce no hits. Pixel alpha and masks are outside these
geometry tests. Draw bounds use visible draws. Hit bounds cover only hit
shapes. Neither implies a source canvas.

Run `cargo run --locked -p zipzi-rust --example pose -- PACKAGE reach 0.6 0.6 0.2 0.6`
to inspect events and poses with an immediate activation on the 60 Hz grid.

## Queueing and mixing

- `queue_after(id, overlap, next)` inherits the predecessor's lane. The
  first update reaching its next period boundary minus overlap starts the
  successor. Overlap uses predecessor-local seconds. Pausing the predecessor
  delays the handoff. Pausing a waiting successor freezes it at its first
  sample until resumed. Replacing or cancelling a predecessor also cancels
  its waiting successor. Absolute commands scheduled in advance run before
  relative starts at the same step. Commands added after a handoff has
  been displayed run after that handoff, even at the same timestamp.
- Set `range` to a start and end in source seconds. An explicit range has
  no loop tail. Keys at its start use the scheduled zero-key rule. Set
  `set_transition(from, to, Some(seconds))` before scheduling a successor
  to replace the pair's fade spans. Each fade uses its own playback clock.
  Immediate activations disable fades. By default a fading layer keeps
  delivering keys through its last sample. A smaller `event_threshold`
  suppresses keys on updates beyond that fade fraction. Discrete writes
  require a positive weight at least `attachment_threshold` (default 0.5).
- `switch_expression` accepts an expression binding or None for release.
  Choose Immediate or Fade. The latter uses authored spans with a one-second
  default. A crossfade mixes the layers in proportion to their current
  weights and applies their combined weight, capped at one, to the current
  pose. `set_expression` remains an explicit weight. `set_part_opacity`
  applies a local override after pose automation. Release with None.
  Motion mixing and eye/lip effects precede persistent parameter overrides,
  then expressions, breath, character controls, parameter physics and pose.
  Bone writes precede the ordered skeletal constraints and springs.
