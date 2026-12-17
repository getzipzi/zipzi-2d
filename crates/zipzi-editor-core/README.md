# zipzi-editor-core

UI-independent Editor coordination. It owns document views, selection, editing tools, previews and workspace state. `SceneSnapshot` and viewport transforms feed [Editor Render](../zipzi-editor-render/README.md).

## Runtime ownership

[Runtime](../zipzi-runtime/README.md) retains sessions and history. An Editor document holds a session key and view state. A `DocumentView` reads from one immutable snapshot. Gestures capture a Draft source and can become stale after another publication. Detaching a window retains the session, and explicit close releases it.

Background load and save workers return completions to Runtime before updating views. Reopening a window attaches the resident sessions.

## Source map

- [Workspace and lifecycle](src/workspace) · [Document authoring](src/document)
- [Property editing](src/property) · [Timeline](src/timeline) · [Viewport](src/viewport)
- [Gesture and cancellation reference](../../docs/archive/references/viewport-interactions.md)

## Test

```sh
./tools/test-editor.sh fast
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test authoring_kernel
```

Use `--test acceptance` for native import/export and local-model cases. [Asset flags](../zipzi-editor/README.md#local-model-acceptance) · [Component licensing](../../LICENSING.md)
