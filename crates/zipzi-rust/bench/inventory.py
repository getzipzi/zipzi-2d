"""Scan distributable fixtures and optional Spine and local corpora, without editing inputs."""
import argparse
from collections import Counter
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile

from compare import ROOT, TARGET, capture


def inputs(temp, spine, local):
    fixtures = ROOT / "fixtures"
    dating = fixtures / "spine_compat/dating"
    # The replay manifest drives SDK tests. Only skeleton fixtures need an atlas.
    playback = fixtures / "playback"
    skeletons = sorted(p for p in playback.glob("*.json") if p.name != "replay.json")
    for src in [fixtures / "spine_compat/reach-4.2.json", *skeletons]:
        folder = temp / src.stem
        folder.mkdir()
        shutil.copy(dating / "dating.atlas", folder / f"{src.stem}.atlas")
        shutil.copy(dating / "tile.png", folder)
        yield "fixtures", src.relative_to(fixtures), Path(shutil.copy(src, folder))
    for src in [dating / "sequence.json", *sorted((fixtures / "function/playback").glob("*.zipzi"))]:
        yield "fixtures", src.relative_to(fixtures), src
    if spine:
        for index, src in enumerate(sorted(spine.glob("examples/*/export/*.json"))):
            folder = temp / str(index)
            folder.mkdir()
            atlas = src.parent / f"{src.parent.parent.name}.atlas"
            if atlas.exists():
                shutil.copy(atlas, folder / f"{src.stem}.atlas")
                for img in src.parent.glob("*.png"):
                    if "pma" not in img.name:
                        shutil.copy(img, folder)
            else:
                shutil.copytree(src.parent.parent / "images", folder / "images")
            yield "examples", src.relative_to(spine), Path(shutil.copy(src, folder))
    if local:
        for src in sorted(local.glob("spine-evaluation/*/*.4.3.json")):
            yield "local", src.relative_to(local), src
        for src in sorted(local.rglob("*.zipzi")):
            yield "native", src.relative_to(local), src


def frame_resources(row):
    # A comparison run hashes texture slots in the baseline's order. Keep
    # this order across generations while retaining the actual import order.
    return row.get("frame_resources", row.get("resources", []))


def check_model(previous, row, regressions, parity):
    key = (row["group"], row["name"])
    catalog = frame_resources(previous)
    if catalog and sorted(catalog) == sorted(row.get("resources", [])):
        row["frame_resources"] = catalog
    if previous["hash"] != row["hash"]:
        parity["changed_source"] += 1
        if previous["class"] in {"partial", "all"}:
            regressions.append((*key, "changed source, comparison unavailable"))
        return
    if previous["class"] not in {"partial", "all"}:
        return
    if row["class"] != "all":
        regressions.append((*key, "whole model unavailable"))
        return
    if sorted(row["resources"]) != sorted(previous["resources"]):
        regressions.append((*key, "resource content changed"))
    # Legacy reports predate stable IDs. Only those use name and occurrence.
    field = "id" if all(m.get("id") for m in previous["motions"]) else "name"
    current = {}
    for motion in row["motions"]:
        current.setdefault(motion.get(field), []).append(motion)
    for old in previous["motions"]:
        name = old[field]
        motion = current[name].pop(0) if current.get(name) else None
        if not motion or motion["duration"] != old["duration"]:
            regressions.append((*key, name, "missing or changed motion"))
            continue
        before, after = old["report"], motion["report"]
        if before["stage"] not in {"ok", "empty"}:
            continue
        if before["stage"] != after["stage"] or before["draws"] != after["draws"]:
            regressions.append((*key, name, "draw coverage changed"))
        elif before["frames"] == after["frames"]:
            parity["identical_frames"] += 1
        else:
            parity["different_digest"] += 1
            regressions.append((*key, name, "frame digest changed"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--spine-root", type=Path)
    parser.add_argument("--local", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--probe", type=Path, default=TARGET / "release/examples/inventory")
    parser.add_argument("--baseline", type=Path, help="Earlier inventory.jsonl to check for regressions")
    args = parser.parse_args()
    reference = {}
    if args.baseline:
        for line in args.baseline.read_text().splitlines():
            row = json.loads(line)
            reference[row["group"], row["name"]] = row
    regressions = []
    parity = Counter()
    counts = Counter()
    stages = Counter()
    args.output.mkdir(exist_ok=True, parents=True)
    info = dict(system=platform.platform(), rust=capture("rustc", "-V"), commit=capture("git", "rev-parse", "HEAD"),
                probe=sha256(args.probe.read_bytes()).hexdigest(), spine=bool(args.spine_root), local=bool(args.local))
    (args.output / "environment.json").write_text(json.dumps(info, indent=2))
    with tempfile.TemporaryDirectory() as tmp, (args.output / "inventory.jsonl").open("w") as out:
        sources = list(inputs(Path(tmp), args.spine_root, args.local))
        env = os.environ.copy()
        if reference:
            table = Path(tmp) / "texture-order.json"
            table.write_text(json.dumps([
                frame_resources(reference.get((group, str(name)), {}))
                for group, name, _ in sources
            ]))
            env["ZIPZI_BENCH_CATALOGS"] = str(table)
        process = subprocess.Popen(
            [args.probe, *(p for _, _, p in sources)],
            stdout=subprocess.PIPE, text=True, env=env,
        )
        with process:
            for (group, name, path), line in zip(sources, process.stdout, strict=True):
                row = json.loads(line)
                row.update(group=group, name=str(name), hash=sha256(path.read_bytes()).hexdigest())
                previous = reference.pop((group, str(name)), None)
                if previous:
                    check_model(previous, row, regressions, parity)
                counts[group, row["class"]] += 1
                stages.update((group, m["report"]["stage"]) for m in row.get("motions", []))
                print(json.dumps(row, ensure_ascii=False), file=out, flush=True)
        if process.returncode:
            raise SystemExit(process.returncode)
    print(counts)
    print(stages)
    if args.baseline:
        print(parity)
        for key, previous in reference.items():
            if previous["class"] in {"partial", "all"}:
                regressions.append((*key, "missing model"))
        result = dict(summary=parity, regressions=regressions)
        (args.output / "comparison.json").write_text(json.dumps(result, indent=2))
        if regressions:
            raise SystemExit(f"{len(regressions)} regressions, see comparison.json")
    differences = sum(count for (_, stage), count in stages.items() if stage == "difference")
    if differences:
        raise SystemExit(f"{differences} playback differences, see inventory.jsonl")


if __name__ == "__main__":
    main()
