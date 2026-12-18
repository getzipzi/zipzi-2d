# zipzi-animation

Deterministic CPU evaluation of motions, expressions, poses and physics.

- `MotionPreview` evaluates playback and returns owned frames. Concurrent reads of one preview serialize around its shared scratch storage.
- `MotionEditingPreview` samples a raw clip at clip-local time without motion fades, model physics or events. It can apply an explicit expression. Skeletal springs use each 60 Hz step's authored pose. Forward draws, loops and seeks reuse completed steps from a per-preview cache with a 4 MiB estimated budget. Longer clips retain more widely spaced checkpoints. Fractional display frames never feed back into playback.
- `motion_positions` and `canonical_motion_seek_time` expose playback coordinates for timeline seeking. `diagnostics::animation_issues` inspects unresolved references and identifies their owners.

```sh
cargo test --locked -p zipzi-animation
```
