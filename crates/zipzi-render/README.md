# zipzi-render

Backend-independent rendering support for frame validation, scene organization, and render planning.

Frame validation builds ID lookup tables once per submission for mask availability,
render-plan membership and offscreen parent checks. Immutable mesh topology can be
reused while its allocation identity and vertex count match; dynamic values and
reference validity are still checked on every submitted frame.

`ScenePlan::update` resolves mesh and mask IDs and the draw order within each
target. For each view, build `ColorPlan` from that scene and its matching frame.
The layout budget and the pass list use the same texture slot lifetimes. Finish
the previous pass before reusing a slot. If a pass requests both a clear and a
destination snapshot, clear first. Only its first draw samples that snapshot.

Pass `ColorLayout::bytes_with_output()` to `mask_jobs::MaskJobs::fit` to budget
the remaining mask storage. Hidden meshes can still supply mask geometry.
Metal and wgpu share matching sampling grids and can cache versioned inputs
across ordered submissions. D3D11 keeps separate slots for different requested
scales and records each command list independently. Each backend owns its GPU
resources and submission order.

Resolve each visible item with `ColorPass::draw_params` before binding its GPU
resources. Meshes with an explicit raw blend code (including zero) read a
destination snapshot. For groups only nonzero codes require a snapshot.
`DrawParams::mask_source` uses raw coverage with the same repeat and culling
rules as the source mesh. Backends pack the resulting values into their own
shader layouts. Metal projects pixel coordinates in the shader, while wgpu and
D3D11 use the shared clip-space rows on the CPU.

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
