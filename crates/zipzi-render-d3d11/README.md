# zipzi-render-d3d11

Native Windows renderer for [ScenePlan](../zipzi-render/README.md). Records each frame on a private deferred context. Editor hosts execute the command list on the device's immediate context before sampling the output. Standalone observation uses `D3d11Context` for submission and readback.

Each command list uploads its own complete vertex data with `WRITE_DISCARD`, so it can be submitted independently.

```sh
cargo test --locked -p zipzi-render-d3d11 --test parity
cargo test --locked -p zipzi-observe --test capture
```
