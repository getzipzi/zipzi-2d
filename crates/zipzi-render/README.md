# zipzi-render

Backend-independent scene validation, geometry layout, masks, offscreen groups, color plans and texture utilities.

`ScenePlan` resolves draw order and references. `ColorPlan` resolves batches, render targets and destination snapshots. Metal and wgpu reuse admitted geometry through `RetainedScene`. D3D11 records complete geometry for command-list replay.

- [Shared shader sources](../zipzi-render-shaders/README.md)
- [Metal](../zipzi-render-metal/README.md) · [D3D11](../zipzi-render-d3d11/README.md) · [wgpu](../zipzi-render-wgpu/README.md)

```sh
cargo test --locked -p zipzi-render --lib texture::
cargo test --locked -p zipzi-render --test scene_contract
```

## Shared playback

Shared polygon clipping and render geometry validation live in `zipzi-eval`. The normal dependency graph uses the frame and material types from `zipzi-contract`. Core remains a development dependency for scene tests.

`ScenePlan::update_playback` accepts borrowed geometry including hidden mask
sources. Metal and wgpu use `sync_playback`. D3D11 uses `record_playback`.
These entry points upload actor data before returning. Retained material and
texture state remain valid when the actor advances. The shared mask fixture
in `test_support` checks nested offscreens and both mask polarities.
