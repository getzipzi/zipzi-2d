"""Summarize individual Function edits, excluding waits between gestures."""
import argparse
import collections
import csv
import json
import math
from pathlib import Path


def percentile(values, q=0.95):
    if not values:
        return None
    return round(sorted(values)[math.ceil(len(values) * q) - 1], 3)


def analyze(events):
    groups = collections.defaultdict(dict)
    for event in events:
        if 'stage' in event:
            groups[event['id']][event['stage']] = event
    if events[-1].get('lost_events') != 0 or not any('benchmark_done' in g for g in groups.values()):
        raise ValueError('capture incomplete or events lost')
    marks = [g for g in groups.values() if 'function_begin' in g]
    meta = events[0]
    if len(marks) != meta['samples'] + meta['warmup'] or not all('function_verified' in g for g in marks):
        raise ValueError('unverified gesture or missing sample')
    frames = {}
    for event in events:
        if event.get('stage') != 'compose_surface':
            continue
        preview = event['fields'].get('preview')
        composition = groups[event['id']]
        if not preview or 'presented' not in composition:
            continue
        published = groups[preview].get('published')
        if not published or published['fields']['texture'] != event['fields']['texture']:
            raise ValueError('mismatched preview surface')
        t = composition['presented']['at_ns']
        frames[preview] = min(t, frames.get(preview, t))

    rows, move_ui, move_latency, rates, commits = [], [], [], [], []
    for mark in marks:
        fields = mark['function_begin']['fields']
        if fields['warmup']:
            continue
        sample = fields['sample']
        start = mark['function_begin']['at_ns']
        end = mark['function_end']['at_ns']
        release = mark.get('function_release', mark['function_begin'])['at_ns']
        ticks = [g for g in groups.values() if 'benchmark_tick' in g
                 and start <= g['benchmark_tick']['at_ns'] <= end]
        drag = 'function_release' in mark
        if len(ticks) != (18 if drag else 1):
            raise ValueError(f'incomplete input sequence at {sample}')
        if drag:
            times = [g['input_begin']['at_ns'] for g in ticks]
            rates.append((len(times) - 1) * 1e9 / (max(times) - min(times)))
            move_ui.extend((g['input_end']['at_ns'] - g['input_begin']['at_ns']) / 1e6 for g in ticks)

        candidates, first = [], {}
        for request, presented in frames.items():
            enqueue = groups[request].get('animation_enqueued')
            if not enqueue or not start <= enqueue['at_ns'] <= end:
                continue
            if abs(enqueue['fields']['time_us'] - (sample + 1) * 1e6 / 30) > 2:
                continue
            inp = enqueue['fields']['input']
            origin = groups[inp].get('input_begin', {}).get('at_ns', 0)
            # Some SlideNumberInput callbacks enqueue synchronously without an input ID.
            if release <= enqueue['at_ns'] and (not inp or release <= origin <= end):
                candidates.append((presented, 'input' if inp else 'dispatch_window'))
            if not drag or not start <= origin <= end:
                continue
            while inp and 'benchmark_tick' not in groups[inp]:
                inp = groups[inp].get('input_begin', {}).get('fields', {}).get('parent', 0)
            if inp:
                first[inp] = min(first.get(inp, presented), presented)
        move_latency.extend((t - groups[i]['input_begin']['at_ns']) / 1e6 for i, t in first.items())
        latency, link = None, ''
        if candidates:
            stamp, link = min(candidates)
            latency = (stamp - release) / 1e6
            commits.append(latency)
        rows.append((sample, (end - release) / 1e6, len(ticks) if drag else 0, len(first), latency, link))
    if len(rows) != meta['samples']:
        raise ValueError('warmup count mismatch')
    dispatch = [row[1] for row in rows]
    return rows, dict(verified=len(rows), dispatch50=percentile(dispatch, .5),
                      dispatch95=percentile(dispatch), frames=len(commits),
                      present50=percentile(commits, .5), present95=percentile(commits),
                      moves=len(move_ui), visible=len(move_latency), move95=percentile(move_ui),
                      move_present95=percentile(move_latency), hz=percentile(rates, .5))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folders', type=Path, nargs='+')
    for folder in parser.parse_args().folders:
        with (folder / 'trace.jsonl').open() as source:
            rows, result = analyze([json.loads(line) for line in source if line.strip()])
        with (folder / 'actions.csv').open('w', newline='') as output:
            writer = csv.writer(output)
            writer.writerow(['sample', 'dispatch_ms', 'moves', 'presented_moves', 'commit_present_ms', 'link'])
            writer.writerows(rows)
        (folder / 'metrics.json').write_text(json.dumps(result, indent=2) + '\n')
        print(folder.name, result)
