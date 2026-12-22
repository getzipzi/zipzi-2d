# zipzi-sdk

Rust authoring API for immutable Zipzi documents. `Snapshot` pairs Core state with Project resources. `AuthoringSession` owns the published snapshot, history and saved baseline. A `Draft` isolates edits until publication.

## Native authoring workflow

Use `AuthoringSession::edit` for a synchronous batch. For previews or background work, create a Draft against the exact snapshot version, inspect its candidate, then publish it. Publication checks source identities. Undo and Redo restore existing snapshots. Saving uses a captured snapshot and a separate publication receipt.

[Authoring API, ownership and project I/O](AUTHORING.md) · [Runtime host](../zipzi-runtime/README.md) · [Adaptive mesh generation](src/adaptive_mesh/README.md)

The [frame animation example](examples/frame_animation.rs) builds a two-image
loop in memory and checks the resolved texture at four sample times. See
[mesh sequences](AUTHORING.md#mesh-sequences) for editing and playback rules.

```sh
cargo run --locked -p zipzi-sdk --example frame_animation
cargo run --locked -p zipzi-sdk --example native_authoring -- INPUT.zipzi NEW_OUTPUT.zipzi
./tools/test-sdk.sh fast
cargo test --locked -p zipzi-sdk --doc
```

## Shared playback

`Snapshot::compile_playback()` lazily prepares a shared model on the CPU. Snapshot clones share the result, including a preparation error. A new candidate owns its own cache. Keep the snapshot for its paired resources. Resolve motion handles again after recompiling.
