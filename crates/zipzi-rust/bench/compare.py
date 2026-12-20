"""Validate first, then time four release probes in balanced order."""

import argparse
import bisect
import json
import math
import os
import platform
import statistics
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
OUT = TARGET / "zipzi-rust-bench"
CASES = (
    ("spineboy-pro", "run"),
    ("spineboy-ess", "run"),
    ("alien-pro", "run"),
    ("raptor-pro", "walk"),
    ("tank-pro", "drive"),
    ("dragon-ess", "flying"),
    ("windmill-ess", "animation"),
)
APPS = ("spine_cpp", "zipzi_rust", "motion_preview", "spine_xy")
# Each app occupies each timing slot twice. Balance the immediate predecessors.
ORDERS = [(0, 1, 3, 2), (1, 2, 0, 3), (2, 3, 1, 0), (3, 0, 2, 1)]
EPSILON = 0.05


def capture(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def build(spine):
    def run(*args):
        subprocess.run(args, cwd=ROOT, check=True)

    lib = spine / "spine-cpp"
    run("cargo", "build", "--locked", "--release", "--features", "authoring", "-p", "zipzi-rust", "--example", "compare")
    run("cmake", "-S", lib, "-B", OUT / "build", "-DCMAKE_BUILD_TYPE=Release")
    run("cmake", "--build", OUT / "build", "--target", "spine-cpp", "-j", "4")
    run(
        os.environ.get("CXX", "c++"), "-O3", "-DNDEBUG", "-std=c++11",
        "-fno-rtti", "-fno-exceptions", "-I", lib / "include", HERE / "spine.cpp",
        OUT / "build/libspine-cpp.a", "-o", OUT / "official",
    )


def probe(spine, model, motion, app, count):
    name = model.rsplit("-", 1)[0]
    folder = spine / "examples" / name / "export"
    exe = OUT / "official" if app.startswith("spine_") else TARGET / "release/examples/compare"
    extra = {"motion_preview": ["preview"], "spine_xy": ["xy"]}.get(app, [])
    return capture(exe, folder / f"{model}.json", folder / f"{name}.atlas", motion, str(count), *extra)


def points(row):
    xy = list(map(float, row.split()))
    if not xy or len(xy) % 2 or not all(map(math.isfinite, xy)):
        raise ValueError("invalid vertex stream")
    return sorted(zip(xy[::2], xy[1::2]))


def distance(a, b):
    # Spine can merge and reorder geometry. Consume matches one-to-one,
    # including duplicated vertices. This checks positions only.
    ref, test = points(a), points(b)
    if len(ref) != len(test):
        raise ValueError(f"vertex count {len(ref)} vs {len(test)}")
    worst = 0
    for x, y in ref:
        lo = bisect.bisect_left(test, (x - EPSILON, -math.inf))
        hi = bisect.bisect_right(test, (x + EPSILON, math.inf))
        d, idx = min(
            ((math.dist((x, y), test[i]), i) for i in range(lo, hi)),
            default=(math.inf, 0),
        )
        if d > EPSILON:
            raise ValueError(f"unmatched vertex {(x, y)}")
        test.pop(idx)
        worst = max(worst, d)
    return len(ref), worst


def verify(spine, model, motion):
    left, right = [probe(spine, model, motion, app, 0).splitlines() for app in APPS[:2]]
    xy = probe(spine, model, motion, "spine_xy", 0).splitlines()
    if len(xy) != len(left) or xy[0] != left[0]:
        raise ValueError(f"{model} XY timeline differs")
    n, duration, bones = left[0].split()
    m, seconds, _ = right[0].split()
    if (
        n != m
        or len(left) != len(right)
        or len(left) != int(n) + 1
        or abs(float(duration) - float(seconds)) > 1e-4
    ):
        raise ValueError(f"{model} timing mismatch {left[0]} vs {right[0]}")
    counts, errors = [], []
    for i, (a, b) in enumerate(zip(left[1:], right[1:]), 1):
        try:
            count, error = distance(a, b)
            if points(a) != points(xy[i]):
                raise ValueError("Spine clipping changed the output geometry")
        except ValueError as exc:
            raise ValueError(f"{model} frame {i}: {exc}") from exc
        counts.append(count)
        errors.append(error)
    return dict(
        model=model,
        motion=motion,
        bones=int(bones),
        frames=int(n),
        vertices=[min(counts), max(counts)],
        max_distance=max(errors),
        trials=[],
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--spine-root", type=Path, default=ROOT / "third_party/spine-runtimes")
    parser.add_argument("--output", type=Path, default=OUT / "results.json")
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--count", type=int, default=100, help="segments per timed trial")
    args = parser.parse_args()
    spine = args.spine_root.resolve()
    if args.count < 1 or not (spine / "spine-cpp").is_dir():
        parser.error("supply a spine-runtimes checkout and a positive count")
    if not args.no_build:
        build(spine)
    result = {
        "platform": platform.platform(),
        "cpu": capture("sysctl", "-n", "machdep.cpu.brand_string")
        if platform.system() == "Darwin" else platform.processor(),
        "zipzi_rev": capture("git", "rev-parse", "HEAD") if (ROOT / ".git").exists() else None,
        "rustc": capture("rustc", "--version"),
        "cxx": capture(os.environ.get("CXX", "c++"), "--version").splitlines()[0],
        "spine_rev": capture("git", "-C", spine, "rev-parse", "HEAD")
        if (spine / ".git").exists() else None,
        "hz": 60,
        "tolerance": EPSILON,
        "warmup": 12,
        "segments_per_trial": args.count,
        "cases": [],
    }
    rows = result["cases"]
    for case in CASES:
        row = verify(spine, *case)
        print("verified", row["model"], row["frames"], row["max_distance"], flush=True)
        rows.append(row)
    for i, indices in enumerate(ORDERS + ORDERS[::-1]):
        order = [APPS[j] for j in indices]
        print("trial", i + 1, *order, flush=True)
        for row in (rows if i % 2 == 0 else reversed(rows)):
            trial = {}
            for app in order:
                n, p50, p95 = probe(spine, row["model"], row["motion"], app, args.count).split()
                if int(n) != row["frames"]:
                    raise ValueError("timing and validation lengths differ")
                trial[app] = dict(p50_ns=float(p50), p95_ns=float(p95))
            row["trials"].append(trial)
    for row in rows:
        us = {
            app: statistics.median(t[app]["p50_ns"] for t in row["trials"]) / 1000
            for app in APPS
        }
        row["median_us"] = us
        row["speedup_vs_spine"] = us["spine_cpp"] / us["zipzi_rust"]
        row["speedup_vs_xy"] = us["spine_xy"] / us["zipzi_rust"]
        row["speedup_vs_preview"] = us["motion_preview"] / us["zipzi_rust"]
        print(row["model"], *(f"{a}={v:.3f}us" for a, v in us.items()))
    for key in ("speedup_vs_spine", "speedup_vs_xy", "speedup_vs_preview"):
        result["median_" + key] = statistics.median(row[key] for row in rows)
        print(key, result["median_" + key])
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
