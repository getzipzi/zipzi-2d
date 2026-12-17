# zipzi-render-metal

Native macOS renderer for [ScenePlan](../zipzi-render/README.md). Upload straight RGBA via `upload_rgba8`, or populate the texture catalog with premultiplied textures. Synchronize the model, update the view, encode, then commit. Use the same Metal queue for a renderer's lifetime to order mask reads and writes.

```sh
cargo test --locked -p zipzi-render-metal --test metal_smoke
cargo test --locked -p zipzi-observe --test capture
```

[Rendering benchmarks](../../tools/README.md#benchmarks-and-research-tools)
