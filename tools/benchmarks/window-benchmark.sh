#!/bin/bash
# Run a real-window benchmark with an isolated app configuration.
set -euo pipefail
tools_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
. "$tools_dir/workspace/workspace.sh"
model=$(caller_path "${1:?usage: window-benchmark.sh MODEL [OUTPUT_DIR] [SAMPLES] [HZ]}")
output=$(caller_path "${2:-$repo_root/target/window-benchmark-$(date +%Y%m%d-%H%M%S)}")
samples="${3:-300}"
hz="${4:-120}"
profile="${ZIPZI_BENCH_PROFILE:-release}"
case "$profile" in
    release) cargo_profile=release ;;
    debug) cargo_profile=dev ;;
    *) echo "ZIPZI_BENCH_PROFILE must be release or debug" >&2; exit 2 ;;
esac
mkdir -p "$output"
output="$(cd "$output" && pwd)"
if [[ -e "$output/trace.jsonl" ]]; then
    echo "Refusing to overwrite $output/trace.jsonl" >&2
    exit 1
fi
python3 "$repo_root/tools/workspace/workspace_tools.py" provenance "$output/provenance.json" --model "$model"
if ioreg -n Root -d1 | rg '"IOConsoleLocked" = Yes' > /dev/null; then
    echo "Unlock the Mac before running the window benchmark." >&2
    exit 2
fi
# Builds without this feature silently use benchmark_disabled.rs.
features=benchmark
if [[ -n "${ZIPZI_BENCH_FUNCTION:-}" ]]; then
    features+=,test-support
    export ZIPZI_BENCH_ANIMATION=1 ZIPZI_BENCH_WARMUP="${ZIPZI_BENCH_WARMUP:-2}"
    samples="${3:-10}"
elif [[ "${ZIPZI_BENCH_PROPERTIES:-0}" == 1 ]]; then
    features+=,test-support
    if [[ "${ZIPZI_BENCH_CHAIN_STAGES:-0}" == 1 ]]; then
        features+=,bench-instrumentation
    fi
fi
cargo build --locked --message-format=json-render-diagnostics --profile "$cargo_profile" -p zipzi-editor --features "$features" > "$output/build.jsonl" 2> "$output/build.log"
{
    sw_vers
    sysctl hw.model machdep.cpu.brand_string hw.memsize
    system_profiler SPDisplaysDataType
} > "$output/environment.txt"
# GPU HUD changes the workload. No external input automation is used.
unset MTL_HUD_ENABLED ZIPZI_DEV_BACKGROUND ZIPZI_DEV_PID_FILE
export ZIPZI_CONFIG_DIR="$output/config"
export ZIPZI_FRAME_TRACE="$output/trace.jsonl"
export ZIPZI_WINDOW_BENCH=1 ZIPZI_BENCH_MODEL="$model"
export ZIPZI_BENCH_SAMPLES="$samples" ZIPZI_BENCH_HZ="$hz"
binary=$(python3 "$repo_root/tools/workspace/workspace_tools.py" executable "$output/build.jsonl")
caffeinate -d -i "$binary" > "$output/application.log" 2>&1
if [[ "${ZIPZI_BENCH_FIRST_FRAME:-0}" == 1 ]]; then
    python3 "$repo_root/tools/benchmarks/first-frame-trace-report.py" "$output/trace.jsonl" --output "$output/summary.json"
elif [[ "${ZIPZI_BENCH_PROPERTIES:-0}" == 1 ]]; then
    python3 "$repo_root/tools/benchmarks/properties-trace-report.py" "$output/trace.jsonl" --output "$output"
elif [[ -n "${ZIPZI_BENCH_FUNCTION:-}" ]]; then
    python3 "$repo_root/tools/benchmarks/function-trace-report.py" "$output"
elif [[ "${ZIPZI_BENCH_ANIMATION:-0}" == 1 ]]; then
    python3 "$repo_root/tools/benchmarks/animation-trace-report.py" "$output/trace.jsonl" > "$output/summary.json"
    cat "$output/summary.json"
else
    python3 "$repo_root/tools/benchmarks/frame-trace-report.py" "$output/trace.jsonl" --output "$output"
fi
if [[ "${ZIPZI_LAYER_PROBE:-0}" == 1 ]]; then
    if [[ -n "${ZIPZI_BENCH_FUNCTION:-}" && -z "${ZIPZI_LAYER_CONTROL:-}" ]]; then
        python3 "$repo_root/tools/benchmarks/function-trace-report.py" --layer "$output"
    else
        python3 "$repo_root/tools/benchmarks/viewport-layer-report.py" "$output"
    fi
elif [[ "${ZIPZI_DRAG_LAYER:-0}" == 1 && "${ZIPZI_BENCH_FUNCTION:-}" =~ ^(mesh|multi|rotate|translate|scale)$ ]]; then
    python3 "$repo_root/tools/benchmarks/function-trace-report.py" --drag-layer "$output"
fi
