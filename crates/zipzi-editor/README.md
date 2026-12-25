# zipzi-editor

GPUI desktop editor for modeling and animation. [Editor Core](../zipzi-editor-core/README.md) owns interaction and document views. [Editor Render](../zipzi-editor-render/README.md) draws the scene. The app hosts resident Runtime sessions for the [Python SDK](../zipzi-python/README.md).

## Develop and test

Use the [workspace prerequisites](../../AGENTS.md). macOS requires Xcode Command Line Tools and a Metal-capable GPU. Windows requires MSVC Build Tools, the Windows SDK and a usable GPU. Preview rendering uses Metal on macOS and D3D11 on Windows. Build with `--features wgpu-backend` to compare the wgpu route.

```sh
uv run --locked python tools/dev.py editor run
uv run --locked python tools/dev.py test editor ui function_editor
```

The launcher also supports `reload`, `stop` and `watch` (with `watchexec`). For direct Editor Cargo tests, clear `ZIPZI_DEV_SESSION_DIR`. See [test gates](../../tools/README.md#test-coverage), [UI performance](../../docs/references/ui-performance.md) and [distribution](../../tools/README.md#local-distribution-artifacts).

## Local model acceptance

Optional licensed models belong under [models/local](../../models/README.md). Missing assets are reported as skips. Use `ZIPZI_ANIMATION_REQUIRE_ASSET=1` or `ZIPZI_TIMELINE_REQUIRE_ASSET=1` to require the relevant assets. Native Metal screenshots require macOS.

```sh
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=timeline cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot
```

See [available screenshot scenes](acceptance/screenshots.rs). Output defaults to `target/headless-screenshots/` and can be overridden with `ZIPZI_SCREENSHOT_DIR`.

## Function Editor

[Workbench workflows](WORKFLOWS.md#function-editor) cover editing motions and parameters, wiring reusable functions and tracing a frame.

## Animation interval curves

[Interval editing](WORKFLOWS.md#animation-interval-curves) covers presets, Bezier handles and Frame Step.

## Application host

- [Modeling, Mesh Edit and Glue workflows](WORKFLOWS.md#modeling)
- Open a project with `cargo run --locked -p zipzi-editor -- project.zipzi`. Launch without a window with `--no-window`. Use `--sdk-info --json` for protocol and matching SDK packages or `--sdk-docs` for offline help.
- A resident host can keep sessions open after the last window closes. **Close Project** resolves unsaved changes and releases its session. [Python connection guide](../zipzi-python/client/python/zipzi/docs/getting-started.md)
- [Desktop updates and installed upgrade checks](../../docs/references/desktop-updates.md)

## Mesh generation controls

Spacing is in source pixels and scales with the longer texture dimension. At 2048 × 1024, the defaults are 500 px edge spacing, 130 px interior spacing, 6 px outer margin and 16 px edge width. [Control defaults](src/ui/mesh_generation_controls.rs) · [Adaptive mesh reference](../zipzi-sdk/src/adaptive_mesh/README.md)

## Source map

- [Panels](src/panels) and [viewport interaction](src/viewports)
- [UI controls](src/ui) and [headless tests](headless_tests)
- [Component licensing](../../LICENSING.md)
