# Vendored GPUI dependencies

This directory contains the GPUI sources and local patches used by the Editor.
Keep upstream license files, package metadata and patch provenance when updating
these dependencies.

## Dependencies

| Dependency | Source and local use |
| --- | --- |
| GPUI Kit 0.13.0 | [longbridge/gpui-kit](https://github.com/longbridge/gpui-kit), pinned to `e4017e99e9bf629be9122f70dd29906b9c702b71`. `gpui-component` is patched locally; base, assets and macros use the same Git revision. |
| GPUI Fast 0.1.22 | The crates.io `gpui-fast`, `gpui-fast-macos`, `gpui-fast-apple`, `gpui-fast-windows` and `gpui-fast-d3d11` packages are patched locally. |
| Metal 0.33 | crates.io dependency used by the macOS renderer. |
| Zipzi SDK | Workspace crates under [`crates/`](../crates), built from the same checkout. |

The root [Cargo.toml](../Cargo.toml) selects the local patches and enables GPUI
Kit's `gpui-fast` feature. The workspace shares [Cargo.lock](../Cargo.lock); use
`--locked` for builds and tests. Path dependencies are not pinned to a source
revision by the lockfile. No sibling GPUI checkout is required.
The editor build uses Rust 1.100.0 for Fast’s `std::mem::DropGuard` API.

The Fast crates retain their published `Cargo.toml.orig` and Apache-2.0 licenses.
The vendored Kit component retains its upstream manifest and license. Its
reduced workspace manifest provides inherited dependencies and lints. The
upstream README and files needed by relative test paths are also retained.

## Local patches

Each `*-zipzi.patch` is relative to the matching unmodified package at the
repository root. The patches are independent. The component patch starts
from the Kit root Cargo.toml, README.md, LICENSE-APACHE, LICENSE-DOCS.md,
crates/component, crates/base/src/dock/mod.rs, the arrow-up and search icons,
examples/fixtures/test.md and themes/aurora.json at the
pinned commit. Keep the complete `gpui-fast-apple/src/fast/release_gpui`
directory because the shader binding generator reads it.

| Patch | Changes |
| --- | --- |
| [Core](gpui-fast-zipzi.patch) | Shared surfaces, frame tracing, retained view boundaries, before-draw observation, cursor and relative motion, test fixtures |
| [Apple](gpui-fast-apple-zipzi.patch) | Shared Metal device and queue, premultiplied RGBA/BGRA composition, GPU timestamps and presentation feedback |
| [macOS](gpui-fast-macos-zipzi.patch) | Window Metal context, optional canvas frame pacing, relative pointer input, cursor artwork and file dialogs |
| [Windows](gpui-fast-windows-zipzi.patch) | Window device access, cursor ownership, relative motion and dialogs |
| [D3D11](gpui-fast-d3d11-zipzi.patch) | Shared texture shader, ready/consumed fences, batch bindings and offscreen test support |
| [Kit](gpui-kit-zipzi.patch) | Reduced workspace, disabled readout semantics, conditional button styles, menu styling, resizable panels and tooltip access |

The Editor enables Kit's Fast feature explicitly and disables its default
backend. Its runtime uses asynchronous window creation. Menu actions queue
behind an in-flight open. The synchronous fixture API is gated on test support
and mounts the same Root while allowing borrowed test builders.

Kit's managed tooltips check the pointer during prepaint only when the
trigger's bounds change. Reading it on every prepaint makes Fast invalidate
the entire cached panel on unrelated pointer moves, including slider drags.
Hover and dismissal still use the trigger's actual hitbox.

## Optional macOS canvas pacing

`GPUI_METAL_FRAME_PACING=1` enables an experiment on the view display link.
Only the Modeling viewport emits `PacedMetalTexture`. Animation and overlay
textures alone cannot opt a window in. The two variants share one shader.
After two 15–18 ms intervals and an eligible Metal draw, a cancellable timer
defers the next callback by at most 3.5 ms plus scheduling jitter. The
requested delay shrinks as callback cost rises. A missing or stale timer,
a gap in the cadence or a frame without an eligible surface restores immediate
dispatch. The timer holds a weak window reference. Hiding, closing and early
key draws invalidate its ticket.

The renderer compares Metal presentation times to the callback time on the
same host clock. Two consecutive observations later than 2.5 nominal 60 Hz
intervals (including dropped presentations) let the queue drain for one
tick. GPUI retains its pending wake, so the next tick draws immediately.
Another drain requires 30 eligible callbacks. If an eligible texture repeats
twice in eight draws, the next 60 callbacks use immediate dispatch. The
address is a scheduling hint only. Reuse may conservatively disable pacing,
but never rejects an image or changes preview attribution. No preview requests are
discarded by this policy. The shared CVDisplayLink path is unchanged.
The option is off by default because the trade-off between queueing and
input latency varies with the display and workload.

## Native custom cursors

`CustomCursor` validates immutable premultiplied RGBA representations, logical
size, hotspot and a standard fallback. `CustomCursor::from_svg` rasterizes SVG
masters at 1x through 4x. Register once with `App::register_custom_cursor` and
reuse the returned `CursorStyle` with existing hitbox and active-drag APIs.
IDs are process-local; serialized IDs cannot restore artwork in a later run.
Unsupported platforms return the fallback at registration.

macOS owns multi-representation `NSCursor` objects in a platform/window-shared
cache and updates the requesting view's cursor rects. Windows owns custom
`HCURSOR` handles separately from shared system handles, caches up to 16 physical
sizes per resource, and retains selected handles through cache eviction. Its
window-local setter updates stationary/captured pointers immediately when that
window owns display responsibility, preserving native menus and non-client areas.
Window-local backends receive updates outside hover as well, so native capture
can keep its cursor after crossing a window boundary. Legacy platform-wide
setters are still restricted to the hovered window. `test-support` exposes
`Window::requested_cursor_style` for checking painted hitbox/global precedence.
`WM_DPICHANGED` selects the new size and hotspot. The hand SVGs are original
artwork added for this repository; macOS continues to use its system hands.

The workspace's
`zipzi-editor/tests/custom_cursors.rs` covers resource validation, identity,
fallback and fractional DPI. `native_cursors` is a main-thread native registration
smoke test. Interactive acceptance remains tracked in
[the cursor plan](../docs/plans/editor-tool-cursors.md).

## Canvas paths and retention

Fast bins monotone contours at the device scale. The old vertex buffer scaling
patch has no equivalent buffer to reuse. The fallback canvas uses nonzero
winding with consistent triangle orientation. It splits overlapping mesh
strokes into separate draws to preserve translucent source-over blending.
The native canvas remains the default.

List layout and accessibility prepaint use upstream implementations. Keep
the editor's `gpui_prepaint_rollback`, `mesh_properties`, `view_cache` and
`native_render` regressions when updating. The retained subtree patch stores
the cache boundary for reuse, deferred drawing and splice reconstruction.

## Metal surface contract

Native surfaces use premultiplied RGBA/BGRA textures with `ShaderRead` usage on
the window's `SharedMetalContext.device`. Submit producer work to
`SharedMetalContext.queue` before handing the texture to GPUI; sharing a device
does not synchronize separate queues. The Editor publishes immutable frames,
and GPUI retains texture handles while they are displayed.

The patch adds `SurfaceSource::MetalTexture` and changes `PaintSurface` fields;
code constructing or matching these types must account for the new interface.

## Updating and testing

When upgrading, replace the Fast crates and retained Kit files with the new
upstream versions, review each patch against its new baseline, and regenerate
those still needed. Update the root dependency pins, the reduced Kit workspace
and lockfile. Preserve the upstream notices and validate the reconstructed file
set, not just patch applicability.

From the repository root, check the recorded patches without modifying files:

```sh
for patch in vendor/*.patch; do
  git apply --reverse --check "$patch" && printf "OK: %s\n" "$patch"
done
```

To verify completeness, unpack all five crates and the Kit files listed
above in a scratch checkout, apply the patches there and compare the entire
file set and contents with the vendored directories.

Use focused Editor tests while iterating. Direct Editor Cargo tests must clear
`ZIPZI_DEV_SESSION_DIR`:

```sh
./tools/test-editor.sh ui headless_tests::compact_popups
./tools/test-editor.sh ui headless_tests::tooltips
./tools/test-editor.sh ui headless_tests::view_cache
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor \
  --features test-support --test native_render
```

Native rendering tests require macOS and Metal. See
[test coverage](../tools/README.md#test-coverage) for broader Editor gates,
screenshots and prerequisites, and [distribution checks](../tools/README.md#local-distribution-artifacts)
for app builds.

## Windows shared GPU surfaces

The Windows host exposes the current D3D11 device. The separate D3D11
renderer samples premultiplied surfaces with clip bounds and opacity,
waits for the producer fence and signals the consumer fence after unbinding.
Both Fast and graphics debugger paths use the same surface pipeline.
The build script compiles the extra HLSL entries with FXC on Windows.
A cross-platform Rust check only verifies types. Run the shared-texture and
overlay tests on Windows to verify shader compilation and GPU behavior.

```sh
cargo test --locked -p zipzi-editor-render --test windows_shared_texture --test windows_overlay
```
