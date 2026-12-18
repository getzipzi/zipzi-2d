# Scalar function projects

All three fixtures use document v53. Open them with the current build.

## Smile

[smile-v53.zipzi](smile-v53.zipzi) extends the [Joy project](../playback/joy-v53.zipzi)
with one new Cheek parameter and a dual-output SmileResponse call. The eye
application keeps its ID and position. With Joy at 1, EyeOpen at 0.5 and
strength at 0.5, both EyeOpen and Cheek resolve to 0.4 before physics.

SHA-256 is `e4c3d5847d69812b3c230a766c2677040fff251af8f4bd2a164fcb451d3fdf98`.
The fixture is frozen. Compare graph IDs, resources, keys and samples on
round-trip. Regeneration can assign different archive metadata or object IDs.

## Round-trip check

Build [function_roundtrip](../../../crates/zipzi-sdk/examples/function_roundtrip.rs)
and use new paths. Each operation reopens its output and compares graph and
host data. All steps read and write v53.

```sh
work=$(mktemp -d)
cargo build --locked -p zipzi-sdk --example function_roundtrip
tool=target/debug/examples/function_roundtrip
"$tool" fixtures/function/playback/joy-v53.zipzi "$work/smile.zipzi" smile
"$tool" "$work/smile.zipzi" "$work/edited.zipzi" edit-narrow
"$tool" "$work/edited.zipzi" "$work/dynamic.zipzi" dynamic
```

The example uses an EyeOpen base value of 1. At Joy 1 the expected values
are 0.8, 0.7 and 0.4. Both outputs keep the same caller. The
[SDK tests](../../../crates/zipzi-sdk/tests/function_properties.rs) also exercise the
unmodified curve, the original particle trajectory, signature edits,
dormant callers and Undo.

## Scalar grid

[grid-v53.zipzi](grid-v53.zipzi) adds AngleX and AngleY to the smile fixture.
The first axis varies fastest. The four weights are 0, 0.2, 0.6 and 0.8.
At the center the weight is 0.4. With Joy and EyeOpen both at 1 the
resulting values are EyeOpen 0.92 and Cheek 0.4.

SHA-256 is `d6f1f8d05d44bc975ef92294001215c398f1de81b9b575fdafe5eaa3625baa00`.
Use the example's `grid` operation with the smile fixture and a fresh path
to recreate the graph. Run `edit-narrow` on that copy, then `center` on
a second copy. The latter inserts both center samples, changes the center
weight to 0.75 and retains all four original corners. The eye results in
sequence are 0.92, 0.88 and 0.775. Reopen each copy before proceeding.

## Manual Slider

[slider-v53.zipzi](slider-v53.zipzi) uses the nested lid motions from
the SDK test `constraint_input_slider_reads_seconds_below_tracks_and_disconnects_without_baking`.
The parameter Slider phase drives a local Seconds curve from 0 to 1.
At 0.5 the Slider samples the nested translate-X track at 0.5 seconds,
giving X = 15. A Time track at 0.75 seconds wins and gives X = 17.5.
Disconnecting reveals the setup time of zero and gives X = 10.

SHA-256 is `e8b7915e2a02277a9dbff19c5ed94006f02d010e2d0e9bdcd02b48a4c8044215`.
