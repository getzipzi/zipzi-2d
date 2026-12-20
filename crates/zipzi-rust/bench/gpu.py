"""Compare three zipzi-rust skinning paths using one offscreen grid renderer."""

import argparse
import json
import statistics
import subprocess
from pathlib import Path

from compare import CASES, ROOT, TARGET, capture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--spine-root", type=Path, help="include the seven shared Spine exports")
    parser.add_argument("--native", type=Path, action="append", default=[], help="use first motion")
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--output", type=Path, default=TARGET / "zipzi-rust-bench/gpu.json")
    args = parser.parse_args()
    cases = []
    if args.spine_root:
        for model, motion in CASES:
            folder = args.spine_root / "examples" / model.rsplit("-", 1)[0] / "export"
            cases.append((folder / f"{model}.json", motion))
    cases.extend((path, "-") for path in args.native)
    if not cases or args.repeat < 1:
        parser.error("supply --spine-root or --native and a positive repeat count")

    subprocess.run(
        ["cargo", "build", "--release", "--locked", "-p", "zipzi-rust",
         "--features", "gpu", "--example", "gpu"],
        cwd=ROOT, check=True,
    )
    result = {
        "revision": capture("git", "rev-parse", "HEAD"),
        "rustc": capture("rustc", "--version"),
        "repeat": args.repeat,
        "runs": [],
        "summary": [],
    }
    exe = TARGET / "release/examples/gpu"
    counts = [1, 16, 64, 256]
    for i in range(args.repeat):
        runs = []
        for path, motion in cases:
            order = counts[i % 4:] + counts[:i % 4]
            print(f"{i + 1}/{args.repeat} {path.name}", flush=True)
            data = capture(exe, path.resolve(), motion, ",".join(map(str, order)))
            runs.append(json.loads(data))
        result["runs"].append(runs)

    for index, (path, _) in enumerate(cases):
        for count in counts:
            samples = [
                next(c for c in run[index]["cases"] if c["actors"] == count)
                for run in result["runs"]
            ]
            us = {
                mode: statistics.median(t for c in samples for t in c[mode]["trials_us"])
                for mode in ("cpu", "compute", "vertex")
            }
            result["summary"].append({
                "model": path.name,
                "actors": count,
                "median_us": us,
                "compute_speedup": us["cpu"] / us["compute"],
                "vertex_speedup": us["cpu"] / us["vertex"],
                "position_bytes": samples[0]["cpu"]["geometry_bytes"],
                "pose_bytes": samples[0]["vertex"]["geometry_bytes"],
            })
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(args.output)


if __name__ == "__main__":
    main()
