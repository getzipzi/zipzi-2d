# zipzi-observe

Captures frozen SDK snapshots and renders explicit camera views for Runtime jobs. Requests carry an exact Published or Draft source. Animation captures also verify the source bound to the preview.

- [Planning](src/planning.rs) admits texture and result budgets before acquisition.
- [Preparation](src/preparation.rs) shares validated image resources across a batch.
- [GPU rendering](src/gpu.rs) reuses a device, renderer and cache for explicit ROI views. `zipzi-observe-backend` selects the platform GPU backend.

See [observation workflows](../zipzi-python/client/python/zipzi/docs/guide.md#observation-examples) for the public API.

```sh
cargo test --locked -p zipzi-observe --no-default-features --lib
cargo test --locked -p zipzi-observe --test capture
```

The capture gate requires a usable GPU. Add `--features wgpu-backend` for comparison with native rendering.
