#!/usr/bin/env python3
"""Correlated animation CPU/Metal timings, outcomes and mailbox high watermarks.

GPU end is completed render work; accepted means the UI adopted a texture.
Native compose/present events measure first presentation of each texture.
Headless traces have no presentation events. None measures input-to-photon latency.
"""
import collections
import importlib.util
import json
import math
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location("frame_report", Path(__file__).with_name("frame-trace-report.py"))
frame = importlib.util.module_from_spec(spec)
spec.loader.exec_module(frame)

PAIRS = {
    "cpu_mailbox_ms": ("animation_enqueued", "animation_evaluate_begin"),
    "evaluate_ms": ("animation_evaluate_begin", "animation_evaluate_end"),
    "render_mailbox_ms": ("enqueued", "worker_begin"),
    "render_submit_ms": ("worker_begin", "preview_submitted"),
    "gpu_ms": ("preview_gpu_start", "preview_gpu_end"),
    "accept_to_compose_ms": ("accepted", "compose_begin"),
    "ui_draw_ms": ("ui_draw_begin", "ui_draw_end"),
    "drawable_wait_ms": ("drawable_wait_begin", "drawable_acquired"),
    "compose_gpu_ms": ("compose_gpu_start", "compose_gpu_end"),
    "gpu_to_present_ms": ("compose_gpu_end", "presented"),
    "enqueue_to_accept_ms": ("animation_enqueued", "accepted"),
    "enqueue_to_present_ms": ("animation_enqueued", "presented"),
}


def summarize(values):
    values = sorted(values)
    return {"n": len(values), **{key: values[min(len(values)-1, math.ceil(q*len(values))-1)]
        for key, q in [("p50", .5), ("p95", .95), ("p99", .99), ("max", 1)]}} if values else {"n": 0}


def timeline_navigation(events, groups):
    """Scroll and zoom draw the UI without submitting animation textures."""
    ticks = [e for e in events if e["stage"] == "timeline_tick"]
    if not ticks:
        return None
    checks = [e["fields"] for e in events if e["stage"] == "timeline_checked"]
    kind = ticks[0]["fields"]["kind"]
    if len(checks) != 1 or checks[0]["kind"] != kind or not checks[0]["changed_samples"]:
        raise ValueError("unchecked Timeline input")
    measured = [groups[e["id"]] for e in ticks
                if not groups[e["id"]].get("benchmark_tick", {}).get("fields", {}).get("warmup")]
    if not measured or len(measured) != checks[0]["samples"] or any(
        e["fields"]["kind"] != kind for e in ticks
    ) or any("input_end" not in g for g in measured):
        raise ValueError("incomplete Timeline input")
    begin = measured[0]["timeline_tick"]["at_ns"]
    ends = [e["at_ns"] for e in events if e["stage"] == "animation_workload"
            and e["fields"]["model"] == kind and e["fields"]["phase"] == 0 and e["at_ns"] >= begin]
    if len(ends) != 1 or ends[0] < measured[-1]["input_end"]["at_ns"]:
        raise ValueError("incomplete Timeline phase")
    result = dict(checks[0], warmup=len(ticks)-len(measured))
    result["dispatch_ms"] = summarize([
        (g["input_end"]["at_ns"] - g["timeline_tick"]["at_ns"]) / 1e6 for g in measured
    ])
    for metric, start, stop in (
        ("ui_draw_ms", "ui_draw_begin", "ui_draw_end"),
        ("compose_gpu_ms", "compose_gpu_start", "compose_gpu_end"),
    ):
        # GPU timestamps can arrive after the phase. Attribute the work
        # to the frame's CPU submission, not to callback arrival time.
        marker = "compose_begin" if metric == "compose_gpu_ms" else start
        result[metric] = summarize([
            (g[stop]["at_ns"] - g[start]["at_ns"]) / 1e6 for g in groups.values()
            if start in g and stop in g and marker in g and begin <= g[marker]["at_ns"] <= ends[0]
        ])
    return result


def report(records):
    events = sorted((r for r in records if r.get("type") == "event"), key=lambda r: r["at_ns"])
    end = [r for r in records if r.get("type") == "end"]
    if not end or end[-1]["lost_events"]:
        raise ValueError("incomplete trace or dropped events")
    if any(e["stage"] == "benchmark_failed" for e in events):
        raise ValueError("native benchmark failed (see application.log)")
    for event in events:
        if event["stage"] in ("preview_complete", "compose_complete", "offscreen_complete") and event["fields"].get("status") != 4:
            raise ValueError("GPU command failed")
    metadata = next((r for r in records if r.get("type") == "metadata"), {})
    groups = collections.defaultdict(dict)
    phases = {}
    phase = (-1, 0)
    pending_cpu, pending_render = set(), set()
    max_cpu = max_render = 0
    for event in events:
        key, stage = event["id"], event["stage"]
        groups[key][stage] = event
        if stage == "animation_workload":
            phase = (event["fields"]["model"], event["fields"]["phase"])
        if stage == "animation_enqueued":
            phases[key] = phase
            pending_cpu.add(key)
            max_cpu = max(max_cpu, len(pending_cpu))
        if stage in ("animation_dequeued", "animation_coalesced", "animation_cancelled"):
            pending_cpu.discard(key)
        if stage == "enqueued" and key in phases:
            pending_render.add(key)
            max_render = max(max_render, len(pending_render))
        if stage in ("dequeued", "coalesced", "cancelled"):
            pending_render.discard(key)
    issues = []
    compositions, identity = frame.correlate_surfaces(events, groups, metadata, issues)
    if issues:
        raise ValueError(", ".join(issues))
    navigation = timeline_navigation(events, groups)
    playback = collections.defaultdict(list)
    outcomes = collections.Counter()
    cache = 0
    for key, phase in phases.items():
        g = groups[key]
        outcome = next((s for s in ("accepted", "delivery_coalesced", "animation_cancelled", "animation_coalesced", "animation_rejected_cpu", "rejected", "coalesced", "render_error") if s in g), "incomplete")
        outcomes[outcome] += 1
        if "animation_cache" in g:
            fields = g["animation_cache"]["fields"]
            if fields["bytes"] > fields["budget"]:
                raise ValueError("cache exceeded budget")
            cache = max(cache, fields["bytes"])
        presented = [groups[c] for c in compositions[key] if "presented" in groups[c]]
        if presented:
            first = min(presented, key=lambda c: c["presented"]["at_ns"])
            for stage in ("compose_begin", "drawable_wait_begin", "drawable_acquired",
                          "compose_gpu_start", "compose_gpu_end", "presented"):
                if stage in first:
                    g[stage] = first[stage]
            cpu_frame = first.get("compose_begin", {}).get("fields", {}).get("cpu_frame")
            for stage in ("ui_draw_begin", "ui_draw_end"):
                if stage in groups.get(cpu_frame, {}):
                    g[stage] = groups[cpu_frame][stage]
        if phase[1] == 1:
            playback[phase[0]].append(g)
    result = {"profile": "debug" if metadata.get("debug_assertions") else "release", "lost_events": 0, "cpu_pending_high_water": max_cpu,
              "render_pending_high_water": max_render, "max_checkpoint_bytes": cache,
              "outcomes_all_phases": dict(outcomes), "playback": {}}
    result["surface_identity"] = identity
    if navigation:
        result["timeline"] = navigation
    for model, groups in playback.items():
        values = {}
        for name, (start, finish) in PAIRS.items():
            values[name] = summarize([(g[finish]["at_ns"]-g[start]["at_ns"])/1e6
                                     for g in groups if start in g and finish in g])
        for name, start, finish in (("evaluate", "animation_evaluate_begin", "animation_cpu"),
                                    ("render", "worker_begin", "render_cpu")):
            samples = [g for g in groups if start in g and finish in g]
            values[f"{name}_cpu_ms"] = summarize([g[finish]["fields"]["cpu_ns"]/1e6 for g in samples])
            # Wall minus thread CPU includes blocking and descheduling. It is
            # evidence of time off CPU, not proof of which scheduler caused it.
            values[f"{name}_non_cpu_ms"] = summarize([max(0, g[finish]["at_ns"] -
                g[start]["at_ns"] - g[finish]["fields"]["cpu_ns"])/1e6 for g in samples])
        accepted = sorted(g["accepted"]["at_ns"] for g in groups if "accepted" in g)
        values["accepted_interval_ms"] = summarize([(b-a)/1e6 for a, b in zip(accepted, accepted[1:])])
        presented_frames = [g for g in groups if "presented" in g]
        presented = sorted({g["presented"]["at_ns"] for g in presented_frames})
        values["presented_textures"] = len(presented_frames)
        values["presented_interval_ms"] = summarize([(b-a)/1e6 for a,b in zip(presented,presented[1:])])
        intervals = [b-a for a, b in zip(presented, presented[1:])]
        # The median observed cadence is descriptive; this is not a claim
        # about the display's advertised refresh rate or hardware scanout.
        nominal = sorted(intervals)[len(intervals)//2] if intervals else 0
        values["long_present_intervals"] = [dict(
            after_ns=a, interval_ms=(b-a)/1e6,
            request_ids=[g["animation_enqueued"]["id"] for g in presented_frames
                         if g["presented"]["at_ns"] == b],
        ) for a, b in zip(presented, presented[1:]) if b-a > nominal*1.5]
        values["presented"] = len(presented)
        values["presented_hz"] = (len(presented)-1)*1e9/(presented[-1]-presented[0]) if len(presented)>1 else None
        values["requests"] = len(groups)
        values["accepted"] = len(accepted)
        values["accepted_hz"] = (len(accepted)-1)*1e9/(accepted[-1]-accepted[0]) if len(accepted)>1 else 0
        result["playback"][str(model)] = values
    return result


if __name__ == "__main__":
    with open(sys.argv[1]) as source:
        print(json.dumps(report([json.loads(line) for line in source]), indent=2))
