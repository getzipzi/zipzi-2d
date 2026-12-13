# zipzi-render-shaders

Edit [extended_blend.wgsl](src/extended_blend.wgsl) for the raw color and alpha
equations and [draw.wgsl](src/draw.wgsl) for tints, opacity, legacy blend
outputs and atlas coordinates. Keep these functions independent of
textures, bindings, draw constants and entry points. Those stay in
[zipzi.wgsl](src/zipzi.wgsl), [zipzi.metal](src/zipzi.metal) and
[model.hlsl](src/model.hlsl).

The `wgsl` feature uses the equations directly. The `msl` and `hlsl` features
enable Naga as a build dependency and generate source in Cargo's `OUT_DIR`.
The HLSL target is Shader Model 5.0. Each backend compiles its assembled source
using its existing pipeline. Native Metal preserves the full hue of nearly gray
colors by using the actual nonzero RGB span. D3D11 and wgpu retain their
minimum divisor of `1e-6`.

Check all three source variants on any host, then run the relevant GPU tests.
The reference comparison checks the blend matrix independently of the shared
implementation.

```sh
cargo check --locked -p zipzi-render-shaders --all-features
uv run --locked python tools/validation/compare_wgpu_blends.py
# macOS
cargo test --locked -p zipzi-render-metal --test metal_smoke
cargo test --locked -p zipzi-render-wgpu --test parity
# Windows
cargo test --locked -p zipzi-render-d3d11 --test parity
```
