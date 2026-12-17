# zipzi-render-shaders

Shared [blend equations](src/extended_blend.wgsl) and [draw math](src/draw.wgsl) for the [WGSL](src/zipzi.wgsl), [Metal](src/zipzi.metal) and [HLSL](src/model.hlsl) backends. Keep bindings and entry points in the backend sources. Cargo uses Naga to generate source for the `msl` and `hlsl` features.

```sh
cargo check --locked -p zipzi-render-shaders --all-features
uv run --locked python tools/validation/compare_wgpu_blends.py
```

See the [backend test commands](../zipzi-render/README.md) for native GPU coverage.
