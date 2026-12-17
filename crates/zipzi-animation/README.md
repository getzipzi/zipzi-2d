# zipzi-animation

Deterministic CPU evaluation of motions, expressions, poses and physics.

- `MotionPreview` evaluates playback and returns owned frames. Concurrent reads of one preview serialize around its shared scratch storage.
- `MotionEditingPreview` samples a raw clip at clip-local time, with no motion fades, expressions, physics or events.
- `motion_positions` and `canonical_motion_seek_time` expose playback coordinates for timeline seeking. `diagnostics::animation_issues` inspects unresolved references and identifies their owners.

```sh
cargo test --locked -p zipzi-animation
```
