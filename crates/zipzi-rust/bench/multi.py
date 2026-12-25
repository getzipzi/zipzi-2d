"""CPU batches of independently animated actors. See README.md for methodology."""

import argparse
import json
import math
import os
import platform
import statistics
import subprocess
import tempfile
from pathlib import Path

from compare import CASES, HERE, ORDERS, OUT, ROOT, build, capture, verify

DRIVER = OUT / "multi"
MODES = ("rust", "commands", "xy", "direct")


def build_driver(spine):
    # Link only the standalone benchmark against C++. No FFI or Spine runtime
    # dependency enters the library. Use Cargo's actual artifact paths.
    build(spine)
    messages = capture(
        "cargo", "build", "--release", "--locked", "--features", "authoring", "--lib", "-p", "zipzi-rust",
        "--message-format=json-render-diagnostics",
    )
    paths = set()
    for line in messages.splitlines():
        artifact = json.loads(line)
        for file in artifact.get("filenames", []):
            if file.endswith((".rlib", ".dylib", ".so")):
                paths.add(Path(file).parent)
                if artifact["target"]["name"] == "zipzi_rust" and file.endswith(".rlib"):
                    runtime = file
    obj = OUT / "multi.o"
    cxx = os.environ.get("CXX", "c++")
    subprocess.run([
        cxx, "-std=c++11", "-O3", "-DNDEBUG", "-fno-exceptions", "-fno-rtti",
        "-I", spine / "spine-cpp/include", "-c", HERE / "multi.cpp", "-o", obj,
    ], check=True, cwd=ROOT)
    subprocess.run([
        "rustc", "--edition=2021", "-O", "-Cpanic=abort", HERE / "multi.rs",
        "--extern", "zipzi_rust=" + runtime,
        *(f"-Ldependency={p}" for p in sorted(paths)),
        f"-Clink-arg={obj}", f"-Clink-arg={OUT / 'build/libspine-cpp.a'}",
        "-Clink-arg=-lc++" if platform.system() == "Darwin" else "-Clink-arg=-lstdc++",
        "-o", DRIVER,
    ], check=True, cwd=ROOT)


def run_case(row, path, atlas, trial, frames, workspace):
    order = [MODES[i] for i in ORDERS[trial]] if atlas else ["rust"]
    data = capture(
        DRIVER, path, atlas or "-", row["motion"], str(row["actors"]), str(row["workers"]),
        str(frames), ",".join(order), workspace, str(trial / 4),
    )
    timings = {}
    for line in data.splitlines():
        mode, vertices, distance, samples = line.split(" ", 3)
        times = json.loads(samples)
        if len(times) != frames or int(vertices) == 0 or float(distance) > 0.05:
            raise ValueError(line)
        timings[mode] = {
            "vertices": int(vertices),
            "max_error": float(distance),
            "frame_ns": times,
        }
    if list(timings) != order:
        raise ValueError("incomplete run")
    row["trials"].append(timings)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--spine-root", type=Path, default=ROOT / "third_party/spine-runtimes")
    parser.add_argument("--native", type=Path, action="append", default=[])
    parser.add_argument("--counts", type=int, nargs="+", default=[1, 16, 64, 256, 1024])
    parser.add_argument("--threads", type=int, default=4)
    parser.add_argument("--frames", type=int, default=96)
    parser.add_argument("--output", type=Path, default=OUT / "multi.json")
    parser.add_argument("--no-build", action="store_true")
    args = parser.parse_args()
    if min([args.frames, args.threads, *args.counts]) < 1:
        parser.error("counts, frames and threads must be positive")
    spine = args.spine_root.resolve()
    if not args.no_build:
        build_driver(spine)
    result = {
        "platform": platform.platform(),
        "cpu": capture("sysctl", "-n", "machdep.cpu.brand_string")
        if platform.system() == "Darwin" else platform.processor(),
        "zipzi_rev": capture("git", "rev-parse", "HEAD"),
        "spine_rev": capture("git", "-C", spine, "rev-parse", "HEAD")
        if (spine / ".git").exists() else None,
        "rustc": capture("rustc", "--version"),
        "cxx": capture(os.environ.get("CXX", "c++"), "--version").splitlines()[0],
        "hz": 60, "warmup_frames": 12, "frames_per_trial": args.frames,
        "validation": [], "cases": [],
    }
    sources = []
    for model, motion in CASES:
        result["validation"].append(verify(spine, model, motion))
        name = model.rsplit("-", 1)[0]
        folder = spine / "examples" / name / "export"
        sources.append((folder / f"{model}.json", folder / f"{name}.atlas", motion))
    sources.extend((path.resolve(), None, "-") for path in args.native)
    print("Validated all paired clips", flush=True)
    tasks = []
    for path, atlas, motion in sources:
        for n in args.counts:
            for workers in sorted({1, min(args.threads, n)}):
                row = dict(model=path.name, motion=motion, actors=n, workers=workers, trials=[])
                result["cases"].append(row)
                tasks.append((row, path, atlas))

    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as workspace:
        for trial in range(4):
            for row, path, atlas in (tasks if trial % 2 == 0 else reversed(tasks)):
                print(trial + 1, path.name, row["actors"], row["workers"], flush=True)
                run_case(row, path, atlas, trial, args.frames, workspace)
            args.output.with_suffix(".partial.json").write_text(json.dumps(result))
    for row in result["cases"]:
        row["ms"] = {}
        for mode in row["trials"][0]:
            times = sorted(t / 1e6 for r in row["trials"] for t in r[mode]["frame_ns"])
            row["ms"][mode] = {
                "p50": statistics.median(times),
                "p95": times[math.ceil(0.95 * len(times)) - 1],
                "miss_60hz": sum(t > 1000 / 60 for t in times),
            }
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(args.output)


if __name__ == "__main__":
    main()
