#!/usr/bin/env python3
"""Freeze a local Cubism/Spine corpus and exercise the production transfer paths."""

import argparse
from collections import Counter, defaultdict, deque
from concurrent.futures import ThreadPoolExecutor, as_completed
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
FORMATS = ("cubism-runtime", "cubism-authoring", "spine")
SPINE_VERSION = re.compile(rb"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][a-zA-Z0-9._-]+)?")


def positive(value):
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("must be positive")
    return number


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_json(path, payload):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(payload, stream, indent=2, ensure_ascii=False)
        stream.write("\n")


def spine_string(header, offset):
    length = 0
    for shift in range(0, 35, 7):
        byte = header[offset]
        offset += 1
        length |= (byte & 127) << shift
        if byte < 128:
            end = offset + max(length - 1, 0)
            if end <= len(header):
                return header[offset:end], end
            break
    raise ValueError("truncated Spine header string")


def spine_version(path):
    with path.open("rb") as stream:
        header = stream.read(512)
    for modern in (True, False):
        try:
            offset = 8 if modern else spine_string(header, 0)[1]
            value, _ = spine_string(header, offset)
            if SPINE_VERSION.fullmatch(value):
                version = value.decode("ascii")
                if (int(version.split(".")[0]) >= 4) == modern:
                    return version
        except (IndexError, ValueError):
            continue
    raise ValueError("unrecognized Spine header")


def inventory_entry(kind, root, source):
    if kind == "spine":
        version = spine_version(source)
        family = ".".join(version.split(".")[:2])
        payload = source
        features = []
        collection = root.name
        group = f"{collection}/{family}"
    else:
        references = json.loads(source.read_text(encoding="utf-8-sig"))["FileReferences"]
        payload = (source.parent / references["Moc"]).resolve(strict=True)
        if not payload.is_relative_to(source.parent.resolve()):
            raise ValueError("Moc reference outside model directory")
        with payload.open("rb") as stream:
            header = stream.read(5)
        if len(header) != 5 or header[:4] != b"MOC3":
            raise ValueError("unrecognized MOC3 header")
        version = str(header[4])
        features = [name for name in ("Motions", "Expressions", "Physics", "Pose") if references.get(name)]
        collection = root.name
        group = "/".join([version, *features])
    size = payload.stat().st_size
    size_band = "small" if size < 128 * 1024 else "large" if size >= 512 * 1024 else "medium"
    relative = source.relative_to(root)
    return {
        "kind": kind, "collection": collection, "relative_path": relative.as_posix(),
        "source": str(source), "payload": str(payload), "version": version,
        "features": features, "size_band": size_band, "payload_bytes": size, "group": group,
    }


def sample(kind, roots, count, seed):
    groups = defaultdict(lambda: defaultdict(list))
    excluded = Counter()
    seen = set()
    pattern = "*.skel" if kind == "spine" else "*.model3.json"
    for root in roots:
        for source in root.rglob(pattern):
            if not source.is_file() or source in seen:
                continue
            seen.add(source)
            try:
                entry = inventory_entry(kind, root, source)
            except (OSError, KeyError, TypeError, ValueError) as error:
                excluded[str(error) if type(error) is ValueError else type(error).__name__] += 1
                continue
            groups[entry["group"]][entry["size_band"]].append(entry)
    inventory = {name: sum(map(len, bands.values())) for name, bands in sorted(groups.items())}

    def rank(entry):
        name = f"{seed}/{entry['collection']}/{entry['relative_path']}"
        return hashlib.sha256(name.encode()).digest(), entry["source"]

    def interleave(queues):
        while queues:
            queue = queues.popleft()
            yield queue.popleft()
            if queue:
                queues.append(queue)

    queues = deque(
        deque(interleave(deque(deque(sorted(band, key=rank)) for _, band in sorted(bands.items()))))
        for _, bands in sorted(groups.items())
    )
    fingerprints = set()
    products = set()
    cases = []
    for entry in interleave(queues):
        source, payload = Path(entry["source"]), Path(entry["payload"])
        product = (entry["collection"], Path(entry["relative_path"]).parts[0])
        if kind == "cubism" and product in products:
            continue
        fingerprint = digest(payload)
        if fingerprint in fingerprints:
            continue
        fingerprints.add(fingerprint)
        products.add(product)
        entry["payload_sha256"] = fingerprint
        entry["source_sha256"] = digest(source) if source != payload else fingerprint
        entry["id"] = f"{kind}-{fingerprint[:24]}"
        cases.append(entry)
        if len(cases) == count:
            break
    if len(cases) != count:
        raise ValueError(f"{kind}: selected {len(cases)} unique models, requested {count}")
    return cases, {"classified": inventory, "excluded": dict(excluded), "files": len(seen)}


def catalog(args):
    roots = {"cubism": args.cubism_root, "spine": args.spine_root}
    cases = []
    inventory = {}
    for kind, paths in roots.items():
        paths = [path.expanduser().resolve(strict=True) for path in paths]
        selected, inventory[kind] = sample(kind, paths, args.count, args.seed)
        cases.extend(selected)
    args.manifest.parent.mkdir(parents=True, exist_ok=True)
    write_json(args.manifest, {"schema": 1, "seed": args.seed, "inventory": inventory, "cases": cases})
    for kind, counts in inventory.items():
        print(f"{kind}: {counts['files']} files, {args.count} selected", flush=True)


def run_cycle(args, format_name, source, destination):
    command = [args.driver, format_name, source, destination]
    if args.allow_loss and format_name == "cubism-authoring":
        command.append("--allow-loss")
    try:
        result = subprocess.run(command, capture_output=True, encoding="utf-8", errors="replace",
                                timeout=args.timeout)
    except subprocess.TimeoutExpired as error:
        stdout = (error.stdout or b"").decode("utf-8", errors="replace")
        return parse_events(stdout) + [{"stage": "process", "ok": False, "code": "TIMEOUT"}]
    events = parse_events(result.stdout)
    if result.returncode and not any(event.get("ok") is False for event in events):
        events.append({"stage": "process", "ok": False, "code": "PROCESS_EXIT",
                       "returncode": result.returncode, "stderr": result.stderr[-4000:]})
    if not any(event["stage"] == "publish" and event.get("ok") for event in events):
        if not any(event.get("ok") is False for event in events):
            events.append({"stage": "process", "ok": False, "code": "NO_PUBLISH_RESULT"})
    return events


def parse_events(stdout):
    events = []
    for line in stdout.splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict) and "stage" in event:
            events.append(event)
    return events


def core_setup(probe, moc, timeout):
    process = subprocess.run([probe, moc, "--setup"], capture_output=True, text=True, timeout=timeout)
    if process.returncode:
        raise ValueError(f"Core exit {process.returncode}: {process.stderr[-2000:]}")
    record = next((line for line in process.stdout.splitlines() if line.startswith('{"core_version"')), None)
    if record is None:
        raise ValueError("Missing Core sample")
    report = json.loads(record)
    drawables, = report["samples"]
    if not drawables or len({item["runtime_id"] for item in drawables}) != len(drawables):
        raise ValueError("Expected nonempty setup with unique drawable IDs")
    ppu = report["pixels_per_unit"]
    if not math.isfinite(ppu) or ppu <= 0:
        raise ValueError("Invalid Core pixels per unit")
    ids = [item["runtime_id"] for item in drawables]
    for item in drawables:
        indices = item["mask_indices"]
        if any(index < 0 or index >= len(ids) for index in indices):
            raise ValueError("Invalid drawable mask index in Core sample")
        item["mask_ids"] = tuple(sorted(ids[index] for index in indices))
        if any(len(item[color]) != 4 for color in ("multiply_color", "screen_color")):
            raise ValueError("Invalid drawable tint in Core sample")
        item["positions"] = [(ppu * x, ppu * y) for x, y in item["positions"]]
        scalars = [item["opacity"], *item["multiply_color"], *item["screen_color"]]
        if not all(map(math.isfinite, scalars)) or not all(
            math.isfinite(value) for point in item["positions"] for value in point
        ):
            raise ValueError("Non-finite Core sample")
    return report["core_version"], report["offscreen_count"], drawables


def compare_core_setup(reference, candidate, drift):
    _, left_offscreens, left = reference
    _, right_offscreens, right = candidate
    by_id = {item["runtime_id"]: item for item in right}

    def order(items):
        return [item["runtime_id"] for item in sorted(items, key=lambda item: item["render_order"])]

    changes = Counter()
    if set(by_id) != {item["runtime_id"] for item in left}:
        changes["drawable_ids"] += 1
    if order(left) != order(right):
        changes["render_order"] += 1
    if left_offscreens != right_offscreens:
        changes["offscreen_count"] += 1
    distances = []
    worst = None
    worst_color = {"error": 0.0}
    worst_hidden_tint = {"error": 0.0}
    for original in left:
        name = original["runtime_id"]
        exported = by_id.get(name)
        if exported is None:
            continue
        for key in ("visible", "double_sided", "inverted_mask", "mask_ids", "blend_mode", "indices"):
            if original[key] != exported[key]:
                changes[key] += 1
        # Framework shaders consume RGB tint and the drawable's separate opacity.
        visible = any(item["visible"] and item["opacity"] > 0 for item in (original, exported))
        for key in ("multiply_color", "screen_color", "opacity"):
            a, b = original[key], exported[key]
            error = abs(a - b) if key == "opacity" else max(abs(x - y) for x, y in zip(a[:3], b[:3]))
            if key != "opacity" and not visible:
                if error > worst_hidden_tint["error"]:
                    worst_hidden_tint = {"drawable": name, "field": key, "error": error}
            elif error > worst_color["error"]:
                worst_color = {"drawable": name, "field": key, "error": error}
        if len(original["positions"]) != len(exported["positions"]):
            changes["vertex_count"] += 1
            continue
        for index, (a, b) in enumerate(zip(original["positions"], exported["positions"], strict=True)):
            error = math.dist(a, b)
            distances.append(error)
            if worst is None or error > worst["px"]:
                worst = {"drawable": name, "vertex": index, "px": error}
    distances.sort()
    p99 = distances[math.ceil(0.99 * len(distances)) - 1] if distances else None
    max_limit, p99_limit, color_limit = (0.05, 0.01, 0.001) if drift else (0.5, 0.1, 1 / 255)
    return {
        "ok": bool(worst and not changes and worst["px"] <= max_limit
                   and p99 <= p99_limit and worst_color["error"] <= color_limit),
        "compared_vertices": len(distances), "p99_px": p99, "worst": worst,
        "worst_color_or_opacity": worst_color, "worst_hidden_tint": worst_hidden_tint,
        "discrete_changes": dict(changes),
    }


def measure_core(args, case, entries):
    frames = []
    comparisons = {}
    for index, moc in enumerate([Path(case["payload"]), *(entry.with_name("model.moc3") for entry in entries)]):
        try:
            frames.append(core_setup(args.cubism_core, moc, args.timeout))
        except (OSError, KeyError, TypeError, ValueError, subprocess.TimeoutExpired) as error:
            return {"status": "load_failed", "ok": False, "generation": index,
                    "error": str(error), "comparisons": comparisons}
        if index:
            comparisons[f"0->{index}"] = compare_core_setup(frames[0], frames[index], False)
        if index > 1:
            comparisons[f"{index - 1}->{index}"] = compare_core_setup(frames[index - 1], frames[index], True)
        if index > 2:
            comparisons[f"1->{index}"] = compare_core_setup(frames[1], frames[index], True)
    if not comparisons:
        status = "not_compared"
    elif not all(test["ok"] for test in comparisons.values()):
        status = "comparison_failed"
    elif len(entries) < args.rounds:
        status = "incomplete"
    else:
        status = "ok"
    return {"ok": status == "ok", "status": status,
            "core_version": frames[0][0], "comparisons": comparisons}


def exercise(args, case):
    source = Path(case["source"])
    result = {"id": case["id"], "kind": case["kind"], "source": str(source), "cycles": []}
    if any(digest(Path(case[key])) != case[f"{key}_sha256"] for key in ("source", "payload")):
        result["input_error"] = "INPUT_CHANGED"
        return result
    format_name = "spine" if case["kind"] == "spine" else args.cubism_format

    def cycles(directory):
        current = source
        entries = []
        for number in range(1, args.rounds + 1):
            events = run_cycle(args, format_name, current, directory / f"cycle-{number}")
            result["cycles"].append(events)
            if any(event.get("ok") is False for event in events):
                break
            publication = next(event for event in events if event["stage"] == "publish")
            current = Path(publication["entry"])
            entries.append(current)
        if args.cubism_core and format_name == "cubism-runtime":
            result["core_setup"] = measure_core(args, case, entries)

    if args.keep_artifacts:
        directory = args.output / case["id"]
        directory.mkdir()
        cycles(directory)
    else:
        with tempfile.TemporaryDirectory(prefix=case["id"] + "-", dir=args.output) as directory:
            cycles(Path(directory))
    return result


def run(args):
    manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
    if manifest.get("schema") != 1:
        raise ValueError("Unsupported corpus manifest schema")
    cases = [case for case in manifest["cases"] if args.kind == "both" or args.kind == case["kind"]]
    if args.case:
        requested = set(args.case)
        cases = [case for case in cases if case["id"] in requested]
        missing = requested - {case["id"] for case in cases}
        if missing:
            raise ValueError(f"Case IDs absent from the selected corpus: {', '.join(sorted(missing))}")
    if args.allow_loss and args.cubism_format != "cubism-authoring":
        raise ValueError("--allow-loss applies to Cubism authoring exports")
    if args.limit_per_kind:
        by_kind = defaultdict(list)
        for case in cases:
            by_kind[case["kind"]].append(case)
        cases = [case for subset in by_kind.values() for case in subset[:args.limit_per_kind]]
    if not cases or len({case["id"] for case in cases}) != len(cases):
        raise ValueError("Expected a nonempty corpus with unique case IDs")
    args.driver = args.driver.resolve(strict=True)
    if args.cubism_core:
        if args.cubism_format != "cubism-runtime" or args.kind == "spine":
            raise ValueError("The Core probe applies to runtime Cubism packages")
        args.cubism_core = args.cubism_core.resolve(strict=True)
    args.output = args.output.resolve()
    args.output.mkdir(parents=True)
    write_json(args.output / "run.json", {
        "manifest_sha256": digest(args.manifest), "driver_sha256": digest(args.driver),
        "runner_sha256": digest(Path(__file__)),
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "rounds": args.rounds, "cubism_format": args.cubism_format, "allow_loss": args.allow_loss,
        "timeout": args.timeout, "jobs": args.jobs, "selected": dict(Counter(c["kind"] for c in cases)),
        "cubism_core_sha256": digest(args.cubism_core) if args.cubism_core else None,
    })
    tallies = defaultdict(Counter)
    for kind in {case["kind"] for case in cases}:
        tallies[kind].update({"completed": 0, "end_to_end_ok": 0})
    if args.cubism_core and any(case["kind"] == "cubism" for case in cases):
        for status in ("ok", "not_compared", "load_failed", "comparison_failed", "incomplete"):
            tallies["cubism"][f"core_setup_{status}"] = 0
    with (args.output / "cases.jsonl").open("x", encoding="utf-8") as report:
        with ThreadPoolExecutor(max_workers=args.jobs) as executor:
            pending = {executor.submit(exercise, args, case): case for case in cases}
            for future in as_completed(pending):
                case = pending[future]
                try:
                    result = future.result()
                except (OSError, ValueError) as error:
                    result = {"id": case["id"], "kind": case["kind"], "source": case["source"],
                              "input_error": str(error), "cycles": []}
                report.write(json.dumps(result, ensure_ascii=False) + "\n")
                report.flush()
                tally = tallies[case["kind"]]
                tally["cases"] += 1
                if "input_error" in result:
                    tally["input_errors"] += 1
                if "core_setup" in result:
                    tally[f"core_setup_{result['core_setup']['status']}"] += 1
                elif args.cubism_core and case["kind"] == "cubism":
                    tally["core_setup_not_compared"] += 1
                for index, events in enumerate(result["cycles"], start=1):
                    for event in events:
                        if "ok" in event:
                            tally[f"cycle_{index}_{event['stage']}_{'ok' if event['ok'] else 'failed'}"] += 1
                if len(result["cycles"]) == args.rounds and all(
                    event.get("ok") is not False for event in result["cycles"][-1]
                ):
                    tally["completed"] += 1
                    if "core_setup" not in result or result["core_setup"]["ok"]:
                        tally["end_to_end_ok"] += 1
    write_json(args.output / "summary.json", tallies)
    print(json.dumps(tallies, indent=2), flush=True)
    return int(sum(tally["end_to_end_ok"] for tally in tallies.values()) != len(cases))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    cli = parser.add_subparsers(dest="command", required=True)
    freeze = cli.add_parser("catalog")
    freeze.add_argument("--cubism-root", type=Path, action="append", required=True)
    freeze.add_argument("--spine-root", type=Path, action="append", required=True)
    freeze.add_argument("--count", type=positive, default=120, help="models per format")
    freeze.add_argument("--seed", default="transfer-corpus-v1")
    freeze.add_argument("--manifest", type=Path, required=True)
    batch = cli.add_parser("run")
    batch.add_argument("--manifest", type=Path, required=True)
    batch.add_argument("--output", type=Path, required=True)
    batch.add_argument("--driver", type=Path, default=ROOT / "target/debug/examples/transfer_corpus_case")
    batch.add_argument("--kind", choices=("both", "cubism", "spine"), default="both")
    batch.add_argument("--cubism-format", choices=FORMATS[:2], default=FORMATS[0])
    batch.add_argument("--allow-loss", action="store_true")
    batch.add_argument("--rounds", type=positive, default=3)
    batch.add_argument("--jobs", type=positive, default=2)
    batch.add_argument("--timeout", type=positive, default=180, help="seconds per import and export")
    subset = batch.add_mutually_exclusive_group()
    subset.add_argument("--limit-per-kind", type=positive, help="pilot size for each selected format")
    subset.add_argument("--case", action="append", help="repeat to select case IDs from the manifest")
    batch.add_argument("--keep-artifacts", action="store_true")
    batch.add_argument("--cubism-core", type=Path, help="official Core probe for default-pose comparisons")
    args = parser.parse_args()
    if args.command == "catalog":
        catalog(args)
        return 0
    return run(args)


if __name__ == "__main__":
    raise SystemExit(main())
