"""Compare fixed-corpus exports in the official Cubism Core, including hidden vertices.

The ignored model3_native_and_moc3_roundtrip test writes the new files and
parameter inputs under ZIPZI_BONE_CORE_INPUT. By default compare against the
source MOCs. With --previous compare the same samples to prior Zipzi exports.
"""
import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path

from validate_official_core import ROOT, run

MANIFEST = ROOT / "crates/zipzi-moc3/tests/bone_reference/sources.sha256"
DISCRETE = (
    "visible", "draw_order", "render_order", "double_sided", "inverted_mask",
    "blend_mode", "mask_indices", "texture_slot", "indices",
)


def evaluate(probe, model, inputs):
    data = str(len(inputs)) + "\n" + "\n".join(inputs) + "\n"
    output = run([probe, model], text_input=data)
    result = json.loads(next(s for s in output.splitlines() if s.startswith('{"core_version"')))
    if len(result["samples"]) != len(inputs):
        raise ValueError(f"{model} returned the wrong number of samples")
    return result


def largest(delta, worst, *where):
    if not math.isfinite(delta):
        raise ValueError(f"Non-finite difference at {where}")
    return (delta, *where) if delta > worst[0] else worst


def compare(probe, reference, folder):
    rows = (folder / "inputs.txt").read_text().splitlines()
    count = int(rows.pop(0))
    if count != 36 or len(rows) != count:
        raise ValueError(f"Incomplete inputs in {folder}")
    position = color = (0.0,)
    differences = Counter()
    vertices = 0
    # Bound the two JSON responses even for the largest models.
    for start in range(0, count, 6):
        inputs = rows[start:start + 6]
        a = evaluate(probe, reference, inputs)
        b = evaluate(probe, folder / "model.moc3", inputs)
        for field in ("pixels_per_unit", "offscreen_count", "part_offscreen_indices", "offscreen_samples"):
            if a.get(field) != b.get(field):
                differences[field] += 1
        frames = zip(a["samples"], b["samples"], strict=True)
        for i, (source, actual) in enumerate(frames, start):
            for x, y in zip(source, actual, strict=True):
                name = x["runtime_id"]
                if name != y["runtime_id"]:
                    raise ValueError(f"Drawable order changed at {name}")
                for field in DISCRETE:
                    if x[field] != y[field]:
                        differences[field] += 1
                for field in ("multiply_color", "screen_color", "opacity"):
                    if field == "opacity":
                        delta = abs(x[field] - y[field])
                    else:
                        delta = max(abs(u - v) for u, v in zip(x[field], y[field], strict=True))
                    color = largest(delta, color, i, name, field)
                pairs = zip(x["positions"], y["positions"], strict=True)
                for index, (u, v) in enumerate(pairs):
                    delta = math.dist(u, v) * a["pixels_per_unit"]
                    position = largest(delta, position, i, name, index, x["visible"])
                    vertices += 1
    return {
        "core": hex(a["core_version"]), "frames": count, "vertices": vertices,
        "position": position, "appearance": color, "discrete": dict(differences),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probe", type=Path)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("--previous", type=Path)
    args = parser.parse_args()
    changed = []
    for line in MANIFEST.read_text().splitlines():
        digest, name = line.split("  ", 1)
        source = ROOT / name
        if hashlib.sha256(source.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Source changed: {name}")
        reference = args.previous / digest / "model.moc3" if args.previous else source
        result = compare(args.probe.resolve(), reference, args.inputs / digest)
        print(json.dumps({"source": name, **result}, ensure_ascii=False), flush=True)
        # A source/export comparison measures the existing file conversion.
        # A previous/current export comparison gates changes to those results.
        if result["position"][0] > 0.01 or result["appearance"][0] > 1e-6 or result["discrete"]:
            changed.append(name)
    if args.previous and changed:
        raise SystemExit(f"Export regressions: {changed}")


if __name__ == "__main__":
    main()
