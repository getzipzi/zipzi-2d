"""Report the benchmark-only CAMetalLayer without mixing in GPUI base frames."""

import argparse
import collections
import csv
import json
import math
from pathlib import Path


def p95(samples):
    return round(sorted(samples)[math.ceil(len(samples) * .95) - 1], 3) if samples else None


def marker_times(groups, events):
    # One input can be painted repeatedly. Only count its first composed frame.
    frames = {}
    for group in groups.values():
        if 'compose_begin' not in group or 'presented' not in group:
            continue
        cpu = group['compose_begin']['fields']['cpu_frame']
        shown = group['presented']['at_ns']
        frames[cpu] = min(shown, frames.get(cpu, shown))
    shown = {}
    active = set()
    for event in events:
        stage = event.get('stage')
        if stage == 'ui_draw_begin':
            active.add(event['id'])
        elif stage == 'ui_draw_end':
            active.discard(event['id'])
        elif stage == 'window_control_paint':
            if len(active) != 1:
                raise ValueError('ambiguous window marker')
            cpu = next(iter(active))
            identifier = event['id']
            if cpu in frames:
                shown[identifier] = min(frames[cpu], shown.get(identifier, frames[cpu]))
    return shown


def analyze(path):
    events = [json.loads(line) for line in (path / 'trace.jsonl').read_text().splitlines()]
    groups = collections.defaultdict(dict)
    for event in events:
        if 'stage' in event:
            groups[event['id']][event['stage']] = event
    if events[-1].get('lost_events') != 0 or not any('benchmark_done' in g for g in groups.values()):
        raise ValueError('incomplete recording')
    config = [e['fields'] for e in events if e.get('stage') == 'viewport_layer_config']
    if len(config) != 1:
        raise ValueError('expected one native layer')
    controls = any('layer_control' in g for g in groups.values())
    rows = collections.defaultdict(list)
    if controls:
        for tick in groups.values():
            if 'benchmark_tick' not in tick or tick['benchmark_tick']['fields']['warmup']:
                continue
            if 'layer_control' not in tick:
                raise ValueError('control was not ready at input')
            rows['control'].append((tick, tick))
    elif (path / 'requests.csv').is_file():
        with (path / 'requests.csv').open() as source:
            for row in csv.DictReader(source):
                if row['warmup'] != '0' or not int(row['input_id']):
                    continue
                rows[row['mode']].append((groups[int(row['input_id'])], groups[int(row['request_id'])]))
    else:
        raise ValueError('use function-trace-report.py --layer for live Function edits')

    results = {}
    for mode, pairs in rows.items():
        shown, gpu, submitted, overlay = [], [], [], 0
        for origin, preview in pairs:
            if 'layer_presented' not in preview:
                continue
            if not controls:
                if 'accepted' not in preview or (preview['layer_ready']['fields']['texture'] !=
                                                  preview['published']['fields']['texture']):
                    raise ValueError('invalid layer source')
            presented = preview['layer_presented']['at_ns']
            start = origin['input_begin']['at_ns']
            if presented < start:
                raise ValueError('negative input latency')
            shown.append((presented - start) / 1e6)
            submitted.append((presented - preview['layer_submitted']['at_ns']) / 1e6)
            if 'layer_gpu_end' in preview:
                gpu.append((presented - preview['layer_gpu_end']['at_ns']) / 1e6)
            overlay += preview['layer_submitted']['fields']['overlay']
        if not shown:
            raise ValueError(f'{mode} has no real presentations')
        results[mode] = dict(requests=len(pairs), presented=len(shown), overlay=overlay,
                             present95=p95(shown), submit_to_present95=p95(submitted),
                             gpu_end_to_present95=p95(gpu))
    if not results:
        raise ValueError('no layer samples')
    if controls:
        times = marker_times(groups, events)
        comparable = [g for g, _ in rows['control'] if g['input_begin']['id'] in times
                      and 'layer_presented' in g]
        if comparable:
            results['matched_markers'] = dict(
                count=len(comparable),
                gpui95=p95([(times[g['input_begin']['id']] - g['input_begin']['at_ns']) / 1e6
                            for g in comparable]),
                layer95=p95([(g['layer_presented']['at_ns'] - g['input_begin']['at_ns']) / 1e6
                             for g in comparable]))
    return dict(limit=config[0]['limit'], modes=results,
                timeout=sum('layer_timeout' in g for g in groups.values()),
                discarded=sum('layer_discarded' in g for g in groups.values()))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folders', type=Path, nargs='+')
    for folder in parser.parse_args().folders:
        result = analyze(folder)
        (folder / 'layer-summary.json').write_text(json.dumps(result, indent=2) + '\n')
        print(folder, result)
