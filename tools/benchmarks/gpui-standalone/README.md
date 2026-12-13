# GPUI standalone comparison on macOS

The probe runs identical widget and canvas workloads in three display-paced
macOS windows, one at a time. It preserves the comparison used for the GPUI
migration, including the Editor's pre-migration patches.

| Variant | GPUI Kit | Backend |
| --- | --- | --- |
| `base` | 0.7.3 | Zipzi's patched Fast 0.1.7 from commit `c04566d0` |
| `official` | 0.13.0 | Official GPUI 0.3.0 |
| `fast` | 0.13.0 | Upstream Fast 0.1.22 |

Each probe has its own workspace, lock and source copies for timing hooks.
The Editor's current manifests and vendored sources remain unchanged. The
`fast` variant excludes the Editor's later rendering patches.

## Run

Start from the Zipzi repository root with Rust 1.100.1 or newer on PATH, a Metal-capable
Mac and an unlocked desktop. Keep the display, scale and pointer position fixed.
The Git checkout must contain `c04566d06e5273b06a1740ca70fb926521fcad5d`.
Preparation extracts that revision's vendor tree and dependency pins into
`target/gpui-eval/baseline`. Use a fresh output directory for each preparation
and measurement. Pass `--output PATH` to prepare elsewhere and adjust the
manifest paths below. For a dependency replay, add `--locks /path/to/locks`
to the preparation command, with a `Cargo.lock` in each variant's subdirectory.

```sh
unset ZIPZI_DEV_SESSION_DIR ZIPZI_RUNTIME_OWNER_FD MTL_HUD_ENABLED
probe=tools/benchmarks/gpui-standalone
kit="$PWD/target/kit-for-gpui"
git clone --no-checkout https://github.com/longbridge/gpui-kit "$kit"
git -C "$kit" checkout --detach e4017e99e9bf629be9122f70dd29906b9c702b71
uv run --locked python "$probe/prepare.py" "$kit"
for variant in official base fast; do
  cargo build --locked --release --target-dir "$PWD/target/rust100" \
    --manifest-path "target/gpui-eval/$variant/Cargo.toml" || exit 1
done
uv run --locked python "$probe/measure.py" target/gpui-results --rounds 3 --samples 120
```

Stop other builds before measuring. To recompute medians from the recorded runs
use `uv run --locked python "$probe/measure.py" target/gpui-results --analyze`.
The process order rotates so each build runs first, second and third. Use
`--rounds 6` to include all permutations. Each process warms up each workload
for 30 frames. The five workloads run in the same order in every process.

| Workload | Update per frame | Verification |
| --- | --- | --- |
| slider | Change one visible Kit slider among 512 virtualized rows | Rendered row reads the new value |
| scroll | Move the same list by two rows | Actual scroll offset divided by row height |
| timeline | Move the playhead over 20 tracks and 640 key marks | Canvas paint observes the requested step |
| refresh | Move the playhead and call `Window::refresh` | Canvas paint observes the requested step |
| mesh | Build and paint 3,840 independent strokes through `PathBuilder` | Canvas paint observes the requested step |

## Interpretation

The native window uses 1280 × 680 logical pixels. Timing taps in copied GPUI
sources measure the elapsed CPU-side draw call (excluding the final arena
clear), GPU command execution and the drawable's compositor timestamp.
Update-to-present starts at the programmatic change inside an animation callback.
This excludes OS input delivery, the Zipzi preview worker, model evaluation and
shared-texture composition. Mesh exercises the common GPUI path API. Zipzi
normally draws native overlays in its own renderer.

The probe logs state checks and Metal callback IDs. Review `runs.json` for
missing, duplicate, dropped or mismatched steps. Per-run quantiles use nearest
rank. `summary.json` records the median, minimum and maximum across runs.
Incomplete rounds, inconsistent settings, a state mismatch, a GPU error or
fewer than 95% confirmed presentations in any workload stop aggregation.
Timing deltas below display granularity need CPU and GPU
context. Use the Editor's own window benchmark with the same model on both
builds before drawing conclusions about end-to-end input latency.
