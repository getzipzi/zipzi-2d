# Current references

These guides describe behavior and verification practices that still apply to
the current Editor and developer tools. Consult the relevant guide when changing that area.

| Reference | Purpose | Implementation |
| --- | --- | --- |
| [编辑器快捷键清单](editor-shortcuts.md) | 默认键、局部按键、骨骼手势和可配置命令 | [命令表](../../crates/zipzi-editor-core/src/commands/catalog.rs)与[输入路由](../../crates/zipzi-editor/src/input_routing.rs) |
| [UI performance](ui-performance.md) | Selecting focused checks for redraws, caching, lists and rendering | Headless UI work-count tests and native benchmark harnesses |
| [dev-python (internal)](dev-python.md) | Developer/agent experiments against current SDK source | `tools/dev-python` |

The [benchmark guide](../../tools/benchmarks/README.md) owns runnable workloads,
timing boundaries and report interpretation. The [Editor README](../../crates/zipzi-editor/README.md)
owns setup and native acceptance; the [tool guide](../../tools/README.md#test-coverage)
owns test modes and CI coverage.

Keep current contracts and reusable guidance here. Put operational instructions
next to their owning crate or tool. Completed plans, one-off investigations and
measured results belong in [`docs/archive/`](../archive/), with their historical
scope and limitations preserved. A guide is current when it still describes the
implementation and has usable verification instructions; its age alone is not
an archival criterion.
