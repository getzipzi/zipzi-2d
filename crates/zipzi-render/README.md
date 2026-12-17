# zipzi-render

Backend-independent scene validation, geometry layout, masks, offscreen groups, color plans and texture utilities.

`ScenePlan` resolves draw order and references. `ColorPlan` resolves batches, render targets and destination snapshots. Metal and wgpu reuse admitted geometry through `RetainedScene`. D3D11 records complete geometry for command-list replay.

- [Shared shader sources](../zipzi-render-shaders/README.md)
- [Metal](../zipzi-render-metal/README.md) · [D3D11](../zipzi-render-d3d11/README.md) · [wgpu](../zipzi-render-wgpu/README.md)

```sh
cargo test --locked -p zipzi-render --lib texture::
cargo test --locked -p zipzi-render --test scene_contract
```
