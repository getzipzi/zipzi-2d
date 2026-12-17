# zipzi-render-wgpu

Cross-platform renderer for [ScenePlan](../zipzi-render/README.md). Supply the host's device, queue and views or create a `WgpuContext`. Use premultiplied source views or `upload_rgba8` for straight pixels. Synchronize model data, update the view and encode. Submit on the same queue before encoding the next frame with that renderer.

## Local GPU checks

```sh
cargo test --locked -p zipzi-render-wgpu --test gpu_smoke --test cache_contract --test parity
cargo run --locked -p zipzi-render-wgpu --example offscreen -- target/wgpu-minimal.png
```

The parity test compares GPU output with native Metal on macOS and needs a working GPU.

## Application routes on macOS

`wgpu-backend` selects wgpu for Editor model previews and observation. The Editor bridge presents a completed GPU texture on the native Metal surface. GPUI window rendering and interaction overlays remain on Metal. Windows has a separate optional DX12-to-D3D11 bridge.

```sh
cargo run --locked -p zipzi-editor --features wgpu-backend
cargo test --locked -p zipzi-observe --features wgpu-backend --test capture
```

[Editor render adapter and benchmark entry points](../zipzi-editor-render/README.md)
