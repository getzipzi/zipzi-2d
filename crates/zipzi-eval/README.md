# zipzi-eval

This crate owns CPU evaluation. The [authoring adapter](../zipzi-animation/src/playback.rs)
and [package decoder](../zipzi-rust/src/wire.rs) each produce a logical
`ModelInput`. Both call [the same preparation code](src/model/prepare.rs).
Keep project I/O, document sessions, device objects and binary schemas at
the caller. See the [game example](../zipzi-rust/README.md) for a consumer.

## Ownership and invalidation

- Clone a `CompiledModel` to share its immutable tables. Handles belong to one
  generation. Re-resolve stable IDs after preparing a replacement, even when
  the replacement shares every geometric buffer.
- [PreparedSkeleton](src/model/topology.rs) binds the bone tree, constraint
  IDs, slots, skins, mesh membership and weighted vertices before motion
  binding. Full preview and SDK compilation can share these tables in either
  request order. Mesh skinning also requires the same bind source and vertex
  order. A decoded package builds its own tables from the logical input.
- `prepare_reusing` checks the namespace, skeleton and ordered mesh IDs before
  reusing the bone tree, slot bindings and skins. Mesh identity matters because
  a slot member can hold an index into the mesh table. Changes to bind positions
  invalidate geometry. Reordering the meshes invalidates slot bindings too.
- For quad Warps the compiled scene shares cell indices and bilinear fractions
  for unskinned mesh base positions. Shape samples, position offsets and image
  position overrides bypass this map. Each display buffer can also cache a
  child Warp's local coordinates while its parent moves. Resampling the child
  clears that map. Both paths read the current parent lattice on every remap.
  The quad kernel interpolates two XY points at a time and writes unskinned
  child lattices directly into their final XY buffer. Pairs crossing the
  domain boundary and odd trailing points use scalar mapping. Keep its
  fused operation order when changing the vectorized path.
- [ScalarPlan](src/model/scalars.rs) compiles skeletal curves to indexed
  tracks. A prepared skeleton caches one source per motion ID and confirms
  source identity before reuse. The track ordinal lets the full preview
  select and trace writes. Actors can read the same curves without the cache.
- A motion plan binds its targets once. Discrete layouts use the setup skins.
  Runtime skin and attachment overrides select another layout on the instance.
  Scalar function reads are matched by call path, operation and operands.
- Keep one writer per `Instance` or `Timeline`. For independent histories use
  `fork`. An absolute seek replays the scheduled inputs. A fractional tail is
  for display only. Only `events()` represents new deliveries.
- Consume a [frame](src/model/output.rs) before mutating the actor. Queue a
  `RetainedFrame` plus the matching texture leases for asynchronous rendering.
  A hidden actor retains its last display until the next visible sample.

## Focused checks

Run from the repository root.

```sh
cargo test --locked -p zipzi-eval --lib
cargo test --locked -p zipzi-rust --no-default-features --test game
cargo test --locked -p zipzi-rust --all-features --test playback
cargo run --locked --release -p zipzi-rust --features sdk --example sdk_cost
```

The [verification guide](../../docs/archive/plans/shared-playback-kernel/verification.md)
also covers full preview, render backends and the standalone hosts.
