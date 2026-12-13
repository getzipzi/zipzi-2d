"""Run GPUI comparison windows and join CPU, Metal and presentation events by step."""

import argparse
import hashlib
import itertools
import json
import math
import os
import statistics
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path

CASES = ("slider", "scroll", "timeline", "refresh", "mesh")
ORDER = (
    ("base", "official", "fast"),
    ("official", "fast", "base"),
    ("fast", "base", "official"),
    ("fast", "official", "base"),
    ("base", "fast", "official"),
    ("official", "base", "fast"),
)


def stats(values):
    if not values:
        return {"n": 0}
    values = sorted(values)
    return {
        "n": len(values),
        **{f"p{q}": values[math.ceil(q * len(values) / 100) - 1] for q in (50, 95, 99)},
    }


def read_trace(path):
    records = defaultdict(lambda: defaultdict(list))
    config = None
    done = 0
    for line in path.read_text().splitlines():
        if line.startswith("CONFIG "):
            if config is not None:
                raise ValueError(f"Duplicate configuration in {path}")
            config, warmup, samples = line.rsplit(" ", 2)
            warmup, samples = int(warmup), int(samples)
            if warmup < 0 or samples < 2:
                raise ValueError(f"Invalid frame counts in {path}")
        elif line == "DONE":
            done += 1
        elif line.startswith(("CHECK ", "STEP ", "DRAW ", "GPU ", "SHOW ")):
            tag, step, *payload = line.split()
            records[int(step)][tag].append(payload)
    if (
        not config
        or done != 1
        or set(records) != set(range(1, (warmup + samples) * len(CASES) + 1))
    ):
        raise ValueError(f"Truncated or unexpected capture in {path}")
    summary = {}
    for ix, case in enumerate(CASES):
        vals = defaultdict(list)
        counts = Counter()
        for frame in range(warmup, warmup + samples):
            i = ix * (warmup + samples) + frame + 1
            rec = records[i]
            if len(rec["STEP"]) != 1 or len(rec["CHECK"]) != 1:
                raise ValueError(
                    f"Expected one state update and check for {i} in {path}"
                )
            ((name, index, expected, started),) = rec["STEP"]
            if name != case or int(index) != frame:
                raise ValueError(f"Unexpected case or sample for {i} in {path}")
            row, painted, top = map(int, rec["CHECK"][0])
            observed = {"slider": row, "scroll": top}.get(name, painted)
            if observed != int(expected):
                counts["state_mismatch"] += 1
                continue
            if len(rec["DRAW"]) != 1:
                counts["missing_or_duplicate_draw"] += 1
                continue
            draw, duration = map(float, rec["DRAW"][0])
            started = float(started)
            if not all(map(math.isfinite, (started, draw, duration))) or draw < started or duration <= 0:
                raise ValueError(f"Invalid clock order for {i} in {path}")
            vals["ui_ms"].append(duration * 1000)
            if len(rec["GPU"]) != 1 or len(rec["SHOW"]) != 1:
                counts["missing_or_duplicate_callbacks"] += 1
                continue
            begin, end, status = map(float, rec["GPU"][0])
            if status != 4 or not (0 < begin <= end < math.inf):
                counts["gpu_error"] += 1
                continue
            vals["gpu_ms"].append((end - begin) * 1000)
            presented = float(rec["SHOW"][0][0])
            if presented <= 0:
                counts["dropped"] += 1
                continue
            if not math.isfinite(presented) or presented < started:
                raise ValueError(f"Invalid presentation timestamp for {i} in {path}")
            if vals["shown"] and presented <= vals["shown"][-1]:
                raise ValueError(f"Non-increasing presentation time for {i} in {path}")
            vals["update_to_present_ms"].append((presented - started) * 1000)
            vals["shown"].append(presented)
        shown = vals.pop("shown", [])
        intervals = [1000 * (b - a) for a, b in itertools.pairwise(shown)]
        summary[case] = {
            "requested": samples,
            "presented": len(shown),
            "excluded": dict(counts),
            "fps": (len(shown) - 1) / (shown[-1] - shown[0])
            if len(shown) > 1
            else None,
            "interval_ms": stats(intervals),
            **{k: stats(v) for k, v in vals.items()},
        }
    return {"config": config, "warmup": warmup, "cases": summary}


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def run(args):
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("ZIPZI_", "GPUI_", "MTL_HUD_"))
    }
    paths = {s: args.binaries.resolve() / f"probe-{s}" for s in ORDER[0]}
    hashes = {s: digest(p) for s, p in paths.items()}
    args.output.mkdir(parents=True, exist_ok=False)
    runs = []
    for r, order in enumerate(ORDER[: args.rounds], 1):
        for side in order:
            p = paths[side]
            if digest(p) != hashes[side]:
                raise ValueError("Binaries changed during measurements")
            trace = args.output / f"{r}-{side}.log"
            print(trace.name, flush=True)
            with trace.open("w") as f:
                subprocess.run(
                    ["caffeinate", "-di", str(p), str(args.samples)],
                    env=env,
                    stdout=f,
                    stderr=subprocess.STDOUT,
                    check=True,
                    timeout=120,
                )
            result = read_trace(trace)
            print(
                {
                    k: (v["presented"], v["excluded"])
                    for k, v in result["cases"].items()
                },
                flush=True,
            )
            runs.append({"round": r, "side": side, "file": trace.name, **result})
            if len({v["config"] for v in runs}) != 1:
                raise ValueError("Viewport or DPI changed")
            (args.output / "runs.json").write_text(
                json.dumps({"sha256": hashes, "rounds": args.rounds, "runs": runs}, indent=2)
            )
            time.sleep(0.4)
    return runs


def aggregate(runs, rounds=None):
    # Older captures predate the declared round count.
    if rounds is None:
        rounds = len(runs) // len(ORDER[0])
    expected = [(i, side) for i, order in enumerate(ORDER[:rounds], 1) for side in order]
    if rounds not in (1, 3, 6) or [(r["round"], r["side"]) for r in runs] != expected:
        raise ValueError("Incomplete or unexpected comparison rounds")
    if len({(r["config"], r["warmup"]) for r in runs}) != 1:
        raise ValueError("Viewport, DPI or warmup changed between runs")
    if len({r["cases"][case]["requested"] for r in runs for case in CASES}) != 1:
        raise ValueError("Sample counts changed between runs")
    result = {}
    for case in CASES:
        result[case] = {}
        for side in ORDER[0]:
            group = [r["cases"][case] for r in runs if r["side"] == side]
            counts = sum((Counter(g["excluded"]) for g in group), Counter())
            if (
                any(g["presented"] < 0.95 * g["requested"] for g in group)
                or counts["gpu_error"]
                or counts["state_mismatch"]
            ):
                raise ValueError(f"Inspect incomplete workload {side} {case}: {counts}")

            def summarize(x):
                return {"median": statistics.median(x), "min": min(x), "max": max(x)}

            result[case][side] = {
                "presented": sum(g["presented"] for g in group),
                "requested": sum(g["requested"] for g in group),
                "excluded": dict(counts),
                "fps": summarize([g["fps"] for g in group]),
                **{
                    f"{metric}_{q}": summarize([g[metric][q] for g in group])
                    for metric in (
                        "ui_ms",
                        "gpu_ms",
                        "update_to_present_ms",
                        "interval_ms",
                    )
                    for q in ("p50", "p95")
                },
            }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--binaries", type=Path, default=Path("target/rust100/release"))
    parser.add_argument("--samples", type=int, default=120)
    parser.add_argument("--rounds", type=int, choices=(1, 3, 6), default=3)
    parser.add_argument("--analyze", action="store_true")
    args = parser.parse_args()
    if args.analyze:
        saved = json.loads((args.output / "runs.json").read_text())
        summary = aggregate(saved["runs"], saved.get("rounds"))
    else:
        if args.samples < 2:
            parser.error("--samples must be at least 2 to measure frame intervals")
        summary = aggregate(run(args), args.rounds)
    (args.output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    for case, sides in summary.items():
        for side, row in sides.items():
            print(
                case,
                side,
                *(
                    f"{row[m]['median']:.3f}"
                    for m in (
                        "ui_ms_p95",
                        "gpu_ms_p95",
                        "update_to_present_ms_p95",
                        "fps",
                    )
                ),
            )
