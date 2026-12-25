"""Pair prebuilt compare probes on identical inputs. No build work during timing."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import platform
from statistics import median
from compare import CASES, capture


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--spine-root", type=Path, required=True)
    p.add_argument("--base", type=Path, required=True)
    p.add_argument("--candidate", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--pairs", type=int, default=5)
    p.add_argument("--count", type=int, default=100)
    p.add_argument("--reverse", action="store_true")
    args = p.parse_args()
    if min(args.pairs, args.count) < 1:
        p.error("pairs and count must be positive")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    probes = [args.base.resolve(), args.candidate.resolve()]
    metadata = dict(platform=platform.platform(), rust=capture("rustc", "-V"), count=args.count, reverse=args.reverse,
                    probes=[sha256(f.read_bytes()).hexdigest() for f in probes], cases=[])
    for model, motion in CASES:
        name = model.rsplit("-", 1)[0]
        path = args.spine_root.resolve() / "examples" / name / "export" / f"{model}.json"
        inputs = [path, path.with_name(f"{name}.atlas"), motion]
        reference, actual = [capture(probe, *inputs, "0") for probe in probes]
        if reference != actual:
            raise ValueError(f"{model}: playback changed")
        case = dict(model=model, motion=motion, source=sha256(path.read_bytes()).hexdigest(), trials=[])
        metadata["cases"].append(case)
        for i in range(args.pairs):
            trials = [None, None]
            for j in ((1, 0) if (i + args.reverse) % 2 else (0, 1)):
                frames, p50, p95 = capture(probes[j], *inputs, str(args.count)).split()
                if int(frames) != len(reference.splitlines()) - 1:
                    raise ValueError("frame count changed")
                trials[j] = [float(p50), float(p95)]
            case["trials"].append(trials)
        case["ratio"] = [median(b[k] / a[k] for a, b in case["trials"]) for k in range(2)]
        case["retest"] = case["ratio"][0] > 1.05 or case["ratio"][1] > 1.10
        print(model, *case["ratio"], "retest" if case["retest"] else "ok", flush=True)
        args.output.write_text(json.dumps(metadata, indent=2))


if __name__ == "__main__":
    main()
