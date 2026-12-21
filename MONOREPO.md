# Repository structure

The root Cargo workspace owns workspace crates in two package domains.
`Cargo.toml` defines membership; [`tools/workspace/package-domains.json`](tools/workspace/package-domains.json)
assigns test domains. Validate both with `uv run --locked python tools/workspace/cargo_domain.py --check`
after adding or removing a member. All owned crates live directly under `crates/`.

## Crate responsibilities

| Crate | Responsibility |
| --- | --- |
| `zipzi-contract` | Shared authoring contract metadata and value types |
| [`zipzi-eval`](crates/zipzi-eval/README.md) | Shared model preparation, animation clocks, skeletal evaluation, clipping and borrowed draw output |
| `zipzi-core` | Immutable authoring state/builders, model rules, deformation and evaluation |
| `zipzi-live2d` | Live2D motion, expression, pose and physics formats |
| `zipzi-animation` | Animation evaluation |
| `zipzi-project` | Project persistence, resources and package publication |
| `zipzi-project-preview` | Bounded embedded-image reader and C ABI for native Shell previews |
| `zipzi-moc3` | MOC3 import/export and safety validation |
| `zipzi-psd` | PSD import |
| `zipzi-spine` | Spine JSON, binary skeleton and atlas import |
| `zipzi-moc3-psd` | MOC3-to-PSD export |
| `zipzi-render` | Backend-independent render planning |
| [`zipzi-render-shaders`](crates/zipzi-render-shaders/README.md) | Shared blend math and platform shader sources |
| `zipzi-render-wgpu` | WGPU rendering |
| `zipzi-render-metal` | Native Metal rendering |
| `zipzi-render-d3d11` | Native Direct3D 11 rendering |
| `zipzi-sdk` | Snapshot/Draft authoring, sole publication, soft history and project context |
| [`zipzi-runtime`](crates/zipzi-runtime/README.md) | UI-independent hosted sessions, operations, jobs and events |
| [`zipzi-rust`](crates/zipzi-rust/README.md) | Standalone CPU game playback and optional offline whole-model exporter |
| `zipzi-observe` | Immutable inspection and GPU capture |
| `zipzi-observe-backend` | Optional observation GPU platform dependency selection |
| [`zipzi-python`](crates/zipzi-python/README.md) | Independent typed Python client and optional Runtime-native adapter |
| `cubism-matrix-zipzi` | SDK comparison benchmark runner |
| [`zipzi-editor-core`](crates/zipzi-editor-core/README.md) | UI-independent Editor state and SDK coordination |
| [`zipzi-editor-render`](crates/zipzi-editor-render/README.md) | Editor scene and overlay adapters |
| [`zipzi-editor`](crates/zipzi-editor/README.md) | GPUI application, panels and native integration |

The Editor consumes the SDK through workspace dependencies. `zipzi-editor-core` has no
GPUI dependency. `zipzi-editor-render` consumes its scene snapshots and the SDK's GPU
renderers. `zipzi-editor` connects both to the UI. SDK crates must not depend on
Editor crates. The three Editor crates and their assets are GPL-3.0-only; SDK
crates are MIT. Shared directories do not imply a shared license:
[component licensing](LICENSING.md) remains authoritative.

## SDK and language boundaries

`zipzi-python` builds a pure Python client and an optional native adapter as
separate distributions. Both backends enter the shared Runtime. Model
invariants and evaluation rules belong in the Rust core/format crates;
Drafts, snapshot history and publication belong in `zipzi-sdk`; resource I/O
and publication belong in `zipzi-project`. PyO3 converts values, errors and
results. Python provides user-facing types, context managers, batch workflows
and reports. New modeling rules belong in Rust even when Python is their only
current caller; model-specific experiments remain in experiment tooling.

`zipzi-contract` owns shared model/authoring/runtime value definitions, shape and
binary metadata, and typed operation declarations. Its `authoring-schema` binary
exports Python projections without compiling execution packages. Core, SDK and
Runtime consume the same types; their algorithms and resource leases stay in
the implementation crates. The dependency/freshness checks live in
`tools/tests/test_python_codegen.py`.

Contract defines the source identities, typed commands and v4 operations. Core
validates and freezes Builder writes. Project returns immutable model and resource
values and publishes files. SDK owns the Snapshot, isolated Drafts, snapshot
history and SavedMarker. Runtime keeps SDK Sessions resident and gives workers
sourced snapshots, isolated Drafts or prepared I/O. Editor, Observe and the two
Python backends consume these interfaces directly. The
[authoring implementation plan](docs/archive/plans/authoring-architecture.md) records
remaining regression migrations and the gates actually run.

`zipzi-observe` captures immutable session snapshots and validates image
resources through `zipzi-project`. Render backends share scene planning and CPU
geometry through `zipzi-render`. Observation uses native Metal on macOS, native D3D11
on Windows, and wgpu elsewhere.

## Supporting directories

| Directory | Contents and ownership |
| --- | --- |
| `tools/` | Five daily entrypoints plus [functional tool groups](tools/README.md#directory-ownership) |
| `tools/tests/` | Tooling regression tests; see [test layout](tools/tests/README.md) |
| `fixtures/` | Shared test inputs and render references; see [fixture guide](fixtures/README.md) |
| `crates/<crate>/tests/` | Crate-owned integration/acceptance tests; Python package tests stay with their crate |
| `crates/zipzi-editor/assets/` | App icons, UI icons and locale resources |
| `docs/references/` | Topic references |
| `docs/plans/`, `docs/archive/` | Plans and historical design/measurement records; not current setup instructions |
| `models/` | Model inventory; private model files belong in ignored `local/` |
| `benchmarks/cubism-matrix/` | Independent official Cubism/Purism comparison project |
| `vendor/` | Pinned GPUI patches with their own licenses and excluded workspaces |
| `third_party/` | Local SDKs/assets plus the tracked `purism-core` submodule |
| `target/` | Disposable build artifacts, test environments, reports and app bundles |

## Shared infrastructure

The root `Cargo.lock` pins owned workspace builds. The default Cargo members are
`zipzi-core`, `zipzi-project` and `zipzi-sdk`; plain `cargo test` is not a whole
repository gate. Use the SDK and Editor [test entrypoints](tools/README.md#test-coverage)
to keep platform requirements and package selection explicit. Vendor workspaces
and the Purism submodule have their own build/test lifecycles.

Root `pyproject.toml` and `uv.lock` pin development Python dependencies. Use
`uv add --group dev <package>` and commit both files when adding one. The
Runtime-backed Python SDK has its native build configuration under
`crates/zipzi-python` and pure client configuration under its `client/` directory.

CI runs SDK and Editor consumer validation on every push and pull request.
Tooling tests are automatically discovered from `tools/tests/test_*.py`; native tests,
licensed fixtures and GPU checks retain explicit gates. See the
[tool guide](tools/README.md), [CI coverage](tools/README.md#test-coverage),
[dependency record](vendor/README.md#dependencies) and
[distribution guide](tools/README.md#local-distribution-artifacts).
