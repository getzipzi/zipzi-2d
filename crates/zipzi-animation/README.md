# zipzi-animation

Deterministic CPU evaluation of motions, expressions, poses and physics.

- `MotionPreview` evaluates playback and returns owned frames. Concurrent reads of one preview serialize around its shared scratch storage.
- `MotionEditingPreview` samples a raw clip at clip-local time without motion fades, model physics or events. It can apply an explicit expression. Skeletal springs use each 60 Hz step's authored pose. Forward draws, loops and seeks reuse completed steps from a per-preview cache with a 4 MiB estimated budget. Longer clips retain more widely spaced checkpoints. Fractional display frames never feed back into playback.
- `motion_positions` and `canonical_motion_seek_time` expose playback coordinates for timeline seeking. `diagnostics::animation_issues` inspects unresolved references and identifies their owners.

```sh
cargo test --locked -p zipzi-animation
```

## Function mixing

Set the mix mode on the Function that produces a sample. The character
instance stores one setting per parameter axis. Each motion instance stores
its own setting on its time axis. Two motions can therefore drive the same
parameter with different modes. The target parameter's setting governs its
own outputs later in the frame.

The inspectors offer three modes. For a parameter value x, a sample s and
weight w, the continuous scalar rules are

| Mode | Result | Neutral input |
| --- | --- | --- |
| Override | x + (s − x) × w | Target default for a new key |
| Additive | x + s × w | 0 |
| Multiply | x × (1 − w + s × w) | 1 |

New ordinary parameter and motion outputs default to Override. Blend Shape
axes default to Additive. Existing applications without an explicit setting
retain their authored composition. Changing the mode leaves key values and
sampling types intact. A multi-axis shape table still interpolates once over
all its axes. A weight input only changes the strength of a contribution.

Playback applies active motions in order. Relative samples do not accumulate
between frames. A keyed return to setup counts as a write. An unwritten bone
channel, color component, constraint, attachment or deform keeps its earlier
contribution. Fades and stop times still control which motions are active.

Geometry retains its native units. Additive layers sum translations, angles
and vertex offsets, and compose scale factors by multiplication. Multiply
uses ratios for scale and keeps the usual crossfade on signed offsets.
Discrete selections retain their switching threshold.

Native projects preserve Function settings. A flat motion export that would
lose an Additive or Multiply setting returns `FUNCTION_EXPORT_UNSUPPORTED`.

## Shared playback

`playback::model_input` extracts logical tables from a frozen state. Both the SDK and the offline exporter use this entry point. Shared time, easing, skeletal offsets and mixing are in `zipzi-eval`. The full preview remains responsible for authoring observations.
