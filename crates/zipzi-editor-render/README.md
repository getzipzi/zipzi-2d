# zipzi-editor-render

Adapts [Editor Core](../zipzi-editor-core/README.md) scene snapshots and viewport transforms to model previews and interaction overlays. [Shared render planning](../zipzi-render/README.md) and model pipelines live in the SDK render crates.

- **macOS.** [Metal scene adapter](src/metal.rs) and [overlays](src/overlay.rs). The optional `wgpu-backend` bridge publishes a completed preview to the Metal surface.
- **Windows.** [Native D3D11 preview](src/d3d11_preview.rs) and [overlays](src/overlay_windows.rs). The optional [DX12 bridge](src/wgpu_windows.rs) shares preview textures with D3D11.
- [Canvas overlay geometry](src/canvas_overlay.rs) and [bone icons](assets/bone-icons) are shared by the native backends.

## Build and test

```sh
cargo test --locked -p zipzi-editor-render --lib
```

| Route | Focused native check |
| --- | --- |
| macOS | `cargo test --locked -p zipzi-editor-render --test canvas_overlay_metal` |
| Windows | `cargo test --locked -p zipzi-editor-render --test windows_overlay` |
| Windows wgpu bridge | `cargo test --locked -p zipzi-editor-render --features wgpu-backend --test windows_shared_texture` |

[Viewport first-frame benchmark](../../tools/benchmarks/README.md#viewport-first-frame) · [Windows shared-texture benchmark](../../tools/benchmarks/README.md#windows-shared-texture-presentation) · [Component licensing](../../LICENSING.md)

## Borrowed animation frames

`AnimationSource::playback` pins an evaluated snapshot and its textures.
`WgpuSceneRenderer::submit_playback`, `MetalSceneRenderer::submit_playback`
and `D3d11Preview::record_playback` upload unfiltered results directly.
Use the full evaluation path for object selection, editing overlays and
inspection. The offscreen probe exercises both clocks, a backward seek and
pixel readback against the full Editor evaluation. Skeleton-only inputs
compare bone matrices. On macOS, the window probe alternates the same sources
on a CAMetalLayer, swaps submission paths, and checks texture cache eviction
after each round. Both probes run outside GPUI.

GPUI transport ticks call `AnimationEvaluator::evaluate_viewport`. For a
single unfiltered motion, the worker can retain a compact packet when the
canvas has no selection, pointer, visible controls or isolation and the
drawing order panel is closed. The render queue owns the packet and its
texture leases. Pausing requests complete canvas geometry even when the
sample time stays unchanged. The native backend remains the same.

```sh
env -u ZIPZI_DEV_SESSION_DIR cargo run --locked -p zipzi-editor-render --features wgpu-backend --example playback_frames -- fixtures/function/playback/hair-v53.zipzi
env -u ZIPZI_DEV_SESSION_DIR cargo run --locked -p zipzi-editor-render --example playback_window -- fixtures/function/playback/{hair,joy,strands}-v53.zipzi
```
