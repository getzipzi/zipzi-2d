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
