#!/usr/bin/env python3
"""Join async frame boundaries by ID and texture lifetime; keep all request outcomes.

No third-party dependencies. Input begins at GPUI dispatch (or the synthetic SDK
opacity command). presentedTime is a compositor timestamp, not input-to-photon.
"""
import argparse
import bisect
import collections
import csv
import json
import math
from pathlib import Path

BONE_MODES = {11: "bone_translate", 12: "bone_rotate", 13: "bone_scale_x"}
BONE_PARAM_MODES = {20: "bone_keyform_translate", 21: "bone_keyform_rotate",
                    22: "bone_keyform_scale_x"}
ANIMATION_BONE_MODES = {17: "animation_bone_translate", 18: "animation_bone_rotate",
                        19: "animation_bone_scale_x"}
MESH_MODES = {5: "mesh_single_vertex", 6: "mesh_multi_vertex",
              14: "mesh_scale", 15: "mesh_rotate", 16: "mesh_move"}
MODES = {1: "pan", 2: "zoom", 3: "opacity", 4: "parameter_slider",
         7: "warp_deformer", 8: "rotation_deformer", 9: "animation_drag",
         23: "bone_parameter_slider",
         **MESH_MODES, **BONE_MODES, **BONE_PARAM_MODES, **ANIMATION_BONE_MODES}
# Each metric is a difference on ONE correlated request, never a sum of percentiles.
PAIRS = {
    "input_handler_ms": ("input_begin", "input_end"),
    "edit_dispatch_ms": ("input_begin", "scene_begin"),
    "animation_edit_dispatch_ms": ("input_begin", "animation_enqueued"),
    "animation_mailbox_ms": ("animation_enqueued", "animation_evaluate_begin"),
    "animation_eval_ms": ("animation_evaluate_begin", "animation_evaluate_end"),
    "animation_handoff_ms": ("animation_evaluate_end", "enqueued"),
    "scene_ms": ("scene_begin", "scene_end"),
    "mailbox_ms": ("enqueued", "worker_begin"),
    "textures_ms": ("worker_begin", "textures_ready"),
    "sync_ms": ("textures_ready", "model_synced"),
    "encode_ms": ("encode_begin", "preview_commit_begin"),
    "preview_submit_ms": ("worker_begin", "preview_submitted"),
    "preview_queue_ms": ("preview_commit_begin", "preview_gpu_start"),
    "preview_gpu_ms": ("preview_gpu_start", "preview_gpu_end"),
    "preview_wait_return_ms": ("preview_gpu_end", "preview_complete"),
    "delivery_ms": ("published", "ui_received"),
    "ui_wait_ms": ("accepted", "ui_draw_begin"),
    "ui_draw_ms": ("ui_draw_begin", "ui_draw_end"),
    "drawable_wait_ms": ("compose_begin", "drawable_acquired"),
    "compose_encode_ms": ("drawable_acquired", "compose_commit_begin"),
    "compose_queue_ms": ("compose_commit_begin", "compose_gpu_start"),
    "offscreen_gpu_ms": ("offscreen_gpu_start", "offscreen_gpu_end"),
    "offscreen_queue_ms": ("offscreen_commit_begin", "offscreen_gpu_start"),
    "compose_gpu_ms": ("compose_gpu_start", "compose_gpu_end"),
    "compose_scheduled_callback_ms": ("compose_commit_begin", "compose_scheduled"),
    "submit_to_present_ms": ("compose_submitted", "presented"),
    "gpu_end_to_present_ms": ("compose_gpu_end", "presented"),
    "input_to_submit_ms": ("input_begin", "compose_submitted"),
    "input_to_present_ms": ("input_begin", "presented"),
}


def quantiles(values):
    values = sorted(values)
    if not values:
        return {"count": 0}
    return {"count": len(values), **{
        f"p{p}": values[math.ceil(len(values) * p / 100) - 1] for p in (50, 95, 99)
    }, "max": values[-1]}


def merge_intervals(intervals):
    """Union intervals before overlap accounting, including nested windows."""
    merged = []
    for start, end in sorted(intervals):
        if end < start:
            continue
        if merged and start <= merged[-1][1]:
            merged[-1] = (merged[-1][0], max(end, merged[-1][1]))
        else:
            merged.append((start, end))
    return merged


def overlap_ms(start, end, intervals):
    return sum(max(0, min(end, b) - max(start, a)) for a, b in intervals) / 1e6


def index_capture(records):
    metadata = [r for r in records if r.get("type") == "metadata"]
    ends = [r for r in records if r.get("type") == "end"]
    issues = []
    if len(metadata) != 1 or metadata[0].get("schema") != 1:
        raise ValueError("expected exactly one schema-1 metadata record")
    metadata = metadata[0]
    if len(ends) != 1:
        issues.append("missing or duplicate end record: capture may be truncated")
    if any(r.get("lost_events", 0) for r in ends):
        issues.append("trace writer lost events; timing coverage is incomplete")
    groups = collections.defaultdict(dict)
    events = sorted((r for r in records if r.get("type") == "event"), key=lambda r: r["at_ns"])
    for event in events:
        # compose_surface can occur more than once; joined separately below.
        groups[event["id"]].setdefault(event["stage"], event)
    if metadata.get("automatic") and not any("benchmark_done" in g for g in groups.values()):
        issues.append("automatic benchmark did not complete")
    if any("benchmark_failed" in g for g in groups.values()):
        issues.append("benchmark failed (see application log)")
    if metadata.get("debug_assertions"):
        issues.append("debug build: do not use these numbers for release acceptance")
    for event in events:
        if event["stage"] in ("preview_complete", "compose_complete", "offscreen_complete") and event["fields"].get("status") != 4:
            issues.append(f"GPU failure on {event['stage']} ID {event['id']}")

    return metadata, events, groups, issues


def benchmark_ancestor(groups, input_id):
    seen = set()
    while input_id and input_id not in seen:
        seen.add(input_id)
        group = groups.get(input_id, {})
        if "benchmark_tick" in group:
            return input_id, group["benchmark_tick"]["fields"]
        input_id = group.get("input_begin", {}).get("fields", {}).get("parent", 0)
    return 0, {}


def correlate_surfaces(events, groups, metadata, issues):
    # New captures carry identity on the live Metal resource. Address history
    # alone cannot distinguish a preview from an overlay reusing its address.
    # The compose scene owns the immutable texture until encoding is complete.
    # Events are ordered by time, so a legacy surface can only refer to the
    # most recent publication of that texture seen so far.
    latest_preview = {}
    compositions = collections.defaultdict(set)
    tagged_surfaces = surface_count = 0
    for event in events:
        if event["stage"] == "published":
            if "texture" not in event["fields"]:
                # The Windows image bridge publishes CPU pixels, not a Metal
                # texture. Keep its rows, but do not invent a surface identity.
                if metadata.get("platform") != "windows":
                    issues.append(f"published frame {event['id']} has no texture identity")
                continue
            latest_preview[event["fields"]["texture"]] = event["id"]
        elif event["stage"] == "compose_surface":
            surface_count += 1
            if "preview" in event["fields"]:
                tagged_surfaces += 1
                request_id = event["fields"]["preview"]
                if request_id:
                    publication = groups.get(request_id, {}).get("published")
                    if (publication is None or publication["at_ns"] > event["at_ns"]
                            or publication["fields"].get("texture") != event["fields"]["texture"]):
                        issues.append(f"invalid preview surface identity {request_id}")
                    else:
                        compositions[request_id].add(event["id"])
                continue
            request_id = latest_preview.get(event["fields"]["texture"])
            if request_id is not None:
                compositions[request_id].add(event["id"])

    surface_identity = "preview_id" if tagged_surfaces else "legacy_pointer"
    if tagged_surfaces and tagged_surfaces != surface_count:
        issues.append("mixed preview identity and legacy pointer surfaces")
    if not tagged_surfaces:
        legacy_matches = collections.Counter(c for ids in compositions.values() for c in ids)
        if any(count > 1 for count in legacy_matches.values()):
            issues.append("ambiguous legacy texture pointers: non-preview surfaces may reuse preview addresses")

    return compositions, surface_identity


def request_rows(groups, compositions, issues):
    drawable_waits = merge_intervals(
        (g.get("drawable_wait_begin", g["compose_begin"])["at_ns"], g["drawable_acquired"]["at_ns"])
        for g in groups.values() if "compose_begin" in g and "drawable_acquired" in g
    )
    compose_intervals = merge_intervals(
        (g[start]["at_ns"], g[end]["at_ns"])
        for g in groups.values()
        for start, end in [("compose_gpu_start", "compose_gpu_end"), ("offscreen_gpu_start", "offscreen_gpu_end")]
        if start in g and end in g
    )

    rows, used_ticks = [], set()
    for request_id, group in groups.items():
        if "request" in group:
            input_id = group["scene_begin"]["fields"].get("input", 0)
            req_fields = group["request"]["fields"]
        elif "animation_enqueued" in group:
            input_id = group["animation_enqueued"]["fields"].get("input", 0)
            req_fields = {"revision": group["animation_enqueued"]["fields"].get("request", 0)}
        else:
            continue
        tick_id, tick = benchmark_ancestor(groups, input_id)
        if tick_id:
            used_ticks.add(tick_id)
        row = {"request_id": request_id, "input_id": input_id, "tick_id": tick_id,
               "mode": MODES.get(tick.get("mode"), "manual"), "sample": tick.get("sample", ""),
               "warmup": tick.get("warmup", 0), **req_fields}
        if tick:
            row["timer_late_ms"] = tick["timer_late_ns"] / 1e6
        times = {name: e["at_ns"] for name, e in group.items()}
        for stage in ("input_begin", "input_end"):
            event = groups.get(input_id, {}).get(stage)
            if event is not None:
                times[stage] = event["at_ns"]
        candidates = [groups[c] for c in compositions.get(request_id, ())]
        presented = [c for c in candidates if "presented" in c]
        submitted = [c for c in candidates if "compose_submitted" in c]
        if presented:
            compose = min(presented, key=lambda c: c["presented"]["at_ns"])
            row["outcome"] = "presented"
        elif submitted:
            compose = min(submitted, key=lambda c: c["compose_submitted"]["at_ns"])
            row["outcome"] = "submitted_not_presented"
        else:
            compose = None
            row["outcome"] = next((s for s in ("delivery_coalesced", "animation_coalesced", "animation_cancelled", "animation_rejected_cpu", "coalesced", "cancelled", "rejected", "render_error", "send_error") if s in group),
                                  "painted_unconfirmed" if "compose_image" in group or "paint_shared_surface" in group else
                                  "accepted_not_composed" if "accepted" in group else "incomplete")
        if compose:
            times.update({name: e["at_ns"] for name, e in compose.items()})
            cpu_id = compose["compose_begin"]["fields"].get("cpu_frame", 0)
            times.update({name: e["at_ns"] for name, e in groups.get(cpu_id, {}).items()})
            row["composition_id"] = compose["compose_begin"]["id"]
        if "published" in group:
            row.update({k: v for k, v in group["published"]["fields"].items() if k != "texture"})
        for name, (start, end) in PAIRS.items():
            if name == "drawable_wait_ms" and "drawable_wait_begin" in times:
                start = "drawable_wait_begin"
            if start in times and end in times:
                value = (times[end] - times[start]) / 1e6
                if (name == "ui_wait_ms" and value < 0
                        and times[end] <= times.get("preview_latched", -1)
                        <= times[start] <= times.get("ui_draw_end", -1)):
                    # The composing draw was already in progress at adoption.
                    value = 0.0
                if value < 0:
                    issues.append(f"negative {name} for request {request_id}; check clock/correlation")
                row[name] = value
        if "published" in times and "ui_received" in times:
            row["delivery_drawable_overlap_ms"] = overlap_ms(times["published"], times["ui_received"], drawable_waits)
        if "preview_commit_begin" in times and "preview_gpu_start" in times:
            row["preview_queue_compose_overlap_ms"] = overlap_ms(times["preview_commit_begin"], times["preview_gpu_start"], compose_intervals)
        if "presented" in times:
            row["presented_ns"] = times["presented"]
        rows.append(row)
    # No-op, ignored, or dropped-before-request benchmark inputs remain visible.
    for tick_id, group in groups.items():
        if "benchmark_tick" in group and tick_id not in used_ticks:
            tick = group["benchmark_tick"]["fields"]
            rows.append({"request_id": "", "input_id": tick_id, "tick_id": tick_id,
                         "mode": MODES[tick["mode"]], "sample": tick["sample"],
                         "warmup": tick["warmup"], "outcome": "no_request",
                         "timer_late_ms": tick["timer_late_ns"] / 1e6})
    return rows


def fps(times):
    return (len(times) - 1) * 1e9 / (times[-1] - times[0]) if len(times) > 1 else None


def interval_ms(times):
    return quantiles((b - a) / 1e6 for a, b in zip(times, times[1:]))


def overlap_fraction(rows, overlap, duration):
    total = sum(row.get(duration, 0) for row in rows)
    return sum(row.get(overlap, 0) for row in rows) / total if total else None


def visible_input_age_ms(rows, groups, ticks):
    """Sample the age of the last presented input even when the image is reused."""
    if not ticks:
        return
    shown = sorted((row["presented_ns"], groups[row["input_id"]]["input_begin"]["at_ns"])
                   for row in rows if "input_to_present_ms" in row)
    if not shown:
        return
    # Ignore the startup transient. Bound sampling cost for long captures.
    start, stop = ticks[0] + 150_000_000, ticks[-1]
    step = max(1_000_000, math.ceil((stop - start) / 100_000))
    latest = -1
    for now in range(start, stop, step):
        while latest + 1 < len(shown) and shown[latest + 1][0] <= now:
            latest += 1
        if latest >= 0:
            yield (now - shown[latest][1]) / 1e6


def summarize_modes(rows, groups, events, metadata, budget_ms, issues):
    measured_by_mode = collections.defaultdict(list)
    for row in rows:
        selected = measured_by_mode[row["mode"]]
        if not row["warmup"]:
            selected.append(row)
    presentations = sorted({event["at_ns"] for event in events if event["stage"] == "presented"})
    dispatches = [event for event in events if event["stage"] == "view_frame_dispatch"]
    drains = [event["at_ns"] for event in events if event["stage"] == "view_frame_drain"]
    modes = {}
    for mode, selected in sorted(measured_by_mode.items()):
        latencies = [r["input_to_present_ms"] for r in selected if "input_to_present_ms" in r]
        timestamps = sorted({r["presented_ns"] for r in selected if "presented_ns" in r})
        ticks = {r["tick_id"] for r in selected if r["tick_id"]}
        tick_times = sorted(groups[t]["benchmark_tick"]["at_ns"] for t in ticks)
        if tick_times:
            start = bisect.bisect_left(presentations, tick_times[0])
            stop = bisect.bisect_right(presentations, tick_times[-1])
            window_timestamps = presentations[start:stop]
        else:
            window_timestamps = []
        modes[mode] = {
            "rows": len(selected), "inputs": len(ticks),
            "actual_input_hz": fps(tick_times),
            "window_present_fps": fps(window_timestamps),
            "new_preview_present_fps": fps(timestamps),
            "window_present_interval_ms": interval_ms(window_timestamps),
            "outcomes": dict(collections.Counter(r["outcome"] for r in selected)),
            "metrics_ms": {name: quantiles([r[name] for r in selected if name in r])
                           for name in (*PAIRS, "timer_late_ms", "delivery_drawable_overlap_ms", "preview_queue_compose_overlap_ms")},
            "delivery_drawable_overlap_fraction": overlap_fraction(
                selected, "delivery_drawable_overlap_ms", "delivery_ms"
            ),
            "preview_queue_compose_overlap_fraction": overlap_fraction(
                selected, "preview_queue_compose_overlap_ms", "preview_queue_ms"
            ),
            "actual_input_interval_ms": interval_ms(tick_times),
            "input_to_present_over_budget": sum(t > budget_ms for t in latencies),
            "new_preview_present_interval_ms": interval_ms(timestamps),
            "visible_input_age_ms": quantiles(visible_input_age_ms(selected, groups, tick_times)),
            "view_frame_dispatch_ms": quantiles(
                e["fields"]["offset_us"] / 1000 for e in dispatches
                if tick_times and tick_times[0] <= e["at_ns"] <= tick_times[-1]
            ),
            "view_frame_drain_count": sum(
                1 for t in drains if tick_times and tick_times[0] <= t <= tick_times[-1]
            ),
        }
        if metadata.get("automatic") and mode != "manual":
            if len(ticks) != metadata["samples"]:
                issues.append(f"{mode}: expected {metadata['samples']} measured inputs, got {len(ticks)}")
            if not latencies:
                issues.append(f"{mode}: no correlated presentation timestamps")
    return modes


def verify_workloads(metadata, groups, modes, issues):
    workload_ids = metadata.get("workloads")
    if workload_ids is None:  # Historical schema-1 captures predate explicit workloads.
        workload_ids = [4] if metadata.get("parameters_only") else [1, 2, 3]
    if not workload_ids or any(i not in MODES for i in workload_ids):
        issues.append("invalid workload list in metadata")
    expected_modes = {MODES[i] for i in workload_ids if i in MODES}
    if metadata.get("automatic") and not expected_modes.issubset(modes):
        issues.append("one or more workloads are missing")
    for mode_id in workload_ids:
        if mode_id in BONE_MODES or mode_id in BONE_PARAM_MODES or mode_id in ANIMATION_BONE_MODES:
            verified_stage, change_field = "bone_drag_verified", "changed_drawables"
        elif mode_id in MESH_MODES and (metadata.get("mesh_drag") or {}).get("transforms"):
            verified_stage, change_field = "mesh_drag_verified", "changed_vertices"
        else:
            continue
        mode = MODES[mode_id]
        if mode not in modes:
            continue
        releases = [g for g in groups.values() if g.get("benchmark_release", {}).get("fields", {}).get("mode") == mode_id]
        required = ("input_end", "benchmark_settled", verified_stage)
        if len(releases) != 1 or not all(stage in releases[0] for stage in required):
            issues.append(f"{mode}: missing or duplicate verified release")
            continue
        release = releases[0]
        start, end, settled, verified = (release[stage]["at_ns"] for stage in ("benchmark_release", *required))
        changed = release[verified_stage]["fields"].get(change_field, 0)
        if not start <= end <= settled <= verified or changed <= 0:
            issues.append(f"{mode}: invalid release timings or unchanged geometry")
            continue
        modes[mode]["release"] = {
            "dispatch_ms": (end - start) / 1e6,
            "current_preview_ms": (settled - start) / 1e6,
            change_field: changed,
        }


def analyze(records, budget_ms=1000 / 120):
    metadata, events, groups, issues = index_capture(records)
    compositions, surface_identity = correlate_surfaces(events, groups, metadata, issues)
    rows = request_rows(groups, compositions, issues)
    modes = summarize_modes(rows, groups, events, metadata, budget_ms, issues)
    verify_workloads(metadata, groups, modes, issues)
    window_frames = collections.Counter(
        "presented" if "presented" in group else "dropped" if "present_dropped" in group else "unconfirmed"
        for group in groups.values() if "compose_begin" in group
    )
    summary = {"metadata": metadata, "budget_ms": budget_ms, "issues": issues,
               "surface_identity": surface_identity,
               "window_frames_including_startup": dict(window_frames), "modes": modes}
    return rows, summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--budget-ms", type=float, default=1000 / 120)
    args = parser.parse_args()
    records, parse_issues = [], []
    for index, line in enumerate(args.trace.read_text().splitlines(), 1):
        if not line.strip():
            continue
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError:
            parse_issues.append(f"invalid/truncated JSON at line {index}")
    rows, summary = analyze(records, args.budget_ms)
    summary["issues"].extend(parse_issues)
    args.output.mkdir(parents=True, exist_ok=True)
    fields = list(dict.fromkeys(key for row in rows for key in row))
    with (args.output / "requests.csv").open("w", newline="") as out:
        writer = csv.DictWriter(out, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)
    (args.output / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n")
    for mode, data in summary["modes"].items():
        print(f"{mode}: {data['outcomes']}")
        rates = {label: round(data[key], 2) for label, key in (
            ("input_hz", "actual_input_hz"), ("window_fps", "window_present_fps"),
            ("new_preview_fps", "new_preview_present_fps"),
        ) if data[key] is not None}
        if rates and mode != "manual":
            print(f"  rates: {rates}")
        for metric in ("input_handler_ms", "animation_edit_dispatch_ms", "animation_eval_ms", "scene_ms", "mailbox_ms", "preview_gpu_ms", "ui_draw_ms", "input_to_submit_ms", "input_to_present_ms"):
            if data["metrics_ms"][metric]["count"]:
                print(f"  {metric}: {data['metrics_ms'][metric]}")
        if "release" in data:
            print(f"  release: {data['release']}")
    for issue in summary["issues"]:
        print(f"INCOMPLETE: {issue}")
    return bool(summary["issues"])


if __name__ == "__main__":
    raise SystemExit(main())
