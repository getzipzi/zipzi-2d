# zipzi-render

Backend-independent rendering support for frame validation, scene organization, and render planning.

Frame validation builds ID lookup tables once per submission for mask availability,
render-plan membership and offscreen parent checks. Immutable mesh topology can be
reused while its allocation identity and vertex count match; dynamic values and
reference validity are still checked on every submitted frame.

`ScenePlan::update` resolves mesh and mask IDs and the draw order within each
target. Metal and wgpu use `RetainedScene` to keep a validated model and view.
They compare geometry streams with `geometry::Changes` and upload only changed
streams via `geometry::upload_slabs`. D3D11 records complete geometry for replay.

For each view, build `ColorPlan` from that scene and its matching frame.
`ColorPlan::batches` resolves target slots, clears and destination snapshots.
Finish each batch before reusing its slots. Honor `clear_before_copy` before
taking the snapshot and `clear_on_load` when beginning the render pass.
Only the first draw in a batch can sample its snapshot.

Pass `ColorLayout::bytes_with_output()` to `mask_jobs::MaskJobs::fit` to budget
the remaining mask storage. Hidden meshes can still supply mask geometry.
Metal and wgpu use `MaskCache::resolve` to reuse versioned coverage across
ordered submissions. Each cache belongs to one queue. A changed atlas is
rebuilt in full. When packing exceeds the budget, standalone textures can
still be reused individually. D3D11 keeps separate slots for different
requested scales and records each command list independently.

`ColorBatch::draws` yields the source, optional destination and parameters for
each visible item in order. Meshes with an explicit raw blend code (including
zero) read a destination snapshot. For groups only nonzero codes require a snapshot.
`DrawParams::mask_source` uses raw coverage with the same repeat and culling
rules as the source mesh. Backends pack the resulting values into their own
shader layouts. Shared [shader equations](../zipzi-render-shaders/README.md)
are translated at build time. Metal projects pixel coordinates in the shader,
while wgpu and D3D11 use the shared clip-space rows on the CPU.

`texture::area_average_rgba8` directly downsamples straight RGBA8 with alpha-weighted
RGB and area-averaged alpha. The controlled variant checks cancellation before
allocation and during source scanlines. Unchanged dimensions preserve all source
bytes. `straight_rgba_mipmaps` uses the same filter recursively; thumbnails must
filter directly from the source rather than from an intermediate mip level.
Filter and mipmap versions are explicit constants.

Mipmap halving uses exact integer 2×2 filtering for even dimensions and reuses
fractional axis footprints for odd dimensions. Both paths preserve the general
filter's bytes, including alpha-weighted RGB and rounding at very low alpha.
`premultiply_rgba8_in_place` converts owned upload buffers without another copy;
authored pixels and mip generation inputs must remain straight RGBA.

Focused CPU checks:

```sh
cargo test --locked -p zipzi-render --lib texture::
cargo test --locked -p zipzi-render --test scene_contract
```

Run `cargo bench --locked -p zipzi-render --bench render_benchmark` to measure
cold scene updates, color planning and mask budgeting together. The benchmark
reports these timings under `zipzi-scene-color-mask-plan`.

The GPU parity suites share fixtures and pixel tolerances through the
`test-support` dev feature. Both exercise the mesh blend matrix, nested groups
and a 40-mask workload. The macOS suite also checks mask redraws and snapshot
counts. The Windows suite checks command replay after renderer teardown.

```sh
# macOS
cargo test --locked -p zipzi-render-wgpu --test parity
# Windows
cargo test --locked -p zipzi-render-d3d11 --test parity
```
