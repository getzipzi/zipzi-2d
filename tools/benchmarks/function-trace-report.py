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


def drag_windows(events, groups):
    """Only count a drawable while its own capture is still attached."""
    windows = []
    start = None
    for event in events:
        if event.get('stage') == 'drag_handoff_timeout':
            raise ValueError('drag handoff timed out')
        if event.get('stage') == 'drag_layer_begin':
            if start is not None:
                raise ValueError('overlapping drag layers')
            start = event['at_ns']
        elif event.get('stage') == 'drag_layer_end':
            if start is None or event['at_ns'] <= start:
                raise ValueError('invalid drag layer interval')
            windows.append((start, event['at_ns']))
            start = None
    if start is not None or not windows:
        raise ValueError('missing or unfinished drag layer')
    visible = {}
    active = []
    for start, end in windows:
        first = end
        for rid, group in groups.items():
            if 'layer_presented' not in group or 'layer_ready' not in group:
                continue
            ready = group['layer_ready']['at_ns']
            shown = group['layer_presented']['at_ns']
            if start <= ready <= shown < end:
                visible[rid] = shown
                first = min(first, shown)
        if first == end:
            raise ValueError('no live frame before drag layer was removed')
        active.append((first, end))
    return visible, active


def row_presentations(events, groups):
    """Join a keyed rotation row to a presented composition of its actual CPU frame."""
    composed = {}
    for group in groups.values():
        if 'compose_begin' in group and 'presented' in group:
            frame = group['compose_begin']['fields']['cpu_frame']
            t = group['presented']['at_ns']
            composed[frame] = min(t, composed.get(frame, t))
    active, paints = set(), []
    for event in events:
        stage = event.get('stage')
        if stage == 'ui_draw_begin':
            active.add(event['id'])
        elif stage == 'ui_draw_end':
            active.discard(event['id'])
        elif stage == 'keyed_row_paint' and len(active) == 1:
            frame = next(iter(active))
            stamp = composed.get(frame)
            if stamp is not None and stamp >= event['at_ns']:
                paints.append((event['fields']['time_us'], event['at_ns'], stamp))
    return paints


def analyze(events, *, layer=False, drag_layer=False):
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
    if layer and drag_layer:
        raise ValueError('select one presentation path')
    visible, occluded = drag_windows(events, groups) if drag_layer else ({}, [])
    frames = {}
    receipts = set()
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
        reveal = next((end for start, end in occluded if start <= t < end), None)
        if reveal is not None:
            # The window may have presented the final texture behind the child.
            # Only its own receipt can establish that it was ready at removal.
            receipt = groups[preview].get('drag_window_ready')
            watch = groups[preview].get('drag_commit_texture')
            if not receipt or not watch or not watch['at_ns'] <= t <= receipt['at_ns'] <= reveal:
                continue
            receipts.add(preview)
            t = reveal
        frames[preview] = min(t, frames.get(preview, t))

    if layer or drag_layer:
        # A pinned probe covers the entire benchmark. During a drag either
        # surface can be the first to show the final frame.
        if layer:
            frames = {}
        for rid, group in groups.items():
            if 'layer_presented' not in group:
                continue
            if 'layer_control' in group:
                raise ValueError('a presentation control cannot be scored as an edit')
            if not {'published', 'accepted', 'layer_ready', 'layer_submitted'} <= group.keys():
                raise ValueError(f'incomplete layer submission for preview {rid}')
            if group['published']['fields']['texture'] != group['layer_ready']['fields']['texture']:
                raise ValueError(f'layer and published texture differ for preview {rid}')
            if drag_layer and rid not in visible:
                continue
            t = group['layer_presented']['at_ns']
            frames[rid] = min(t, frames.get(rid, t))
        if not frames:
            raise ValueError('no presented layer frames')

    paints = row_presentations(events, groups)
    key_rows, key_times, key_draws = [], [], []
    paired = deferred = submissions = 0
    coverage, scheduled, gaps = [], [], []
    requested_moves, requested_latency = 0, []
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
        verified = mark['function_verified']['at_ns']
        dispatch = [e for e in events if start <= e.get('at_ns', -1) <= end]
        deferred += sum(e['stage'] == 'covered_window_deferred' for e in dispatch)
        submissions += sum(e['stage'] == 'compose_submitted' for e in dispatch)
        for event in dispatch:
            if event['stage'] != 'key_selection_begin':
                continue
            finished = groups[event['id']]['key_selection_end']['at_ns']
            key_times.append((finished - event['at_ns']) / 1e6)
            key_draws.append(sum(e['stage'] == 'ui_draw_begin' for e in dispatch))
            paired += sum(e['stage'] == 'key_release_route_reused' for e in dispatch)
            shown = [stamp for time_us, paint, stamp in paints
                     if abs(time_us - (sample + 1) * 1e6 / 30) <= 2
                     and finished <= paint <= stamp <= verified]
            if shown:
                key_rows.append((min(shown) - start) / 1e6)
        if drag_layer and (not drag or not any(start <= first < last <= verified
                                                for first, last in occluded)):
            raise ValueError('gesture has no matching live layer')
        if drag_layer:
            watched = {rid for rid, group in groups.items() if 'drag_commit_texture' in group
                       and release <= group['drag_commit_texture']['at_ns'] <= verified}
            if watched and watched.isdisjoint(receipts):
                raise ValueError('missing final window receipt for the committed texture')
        if len(ticks) != (18 if drag else 1):
            raise ValueError(f'incomplete input sequence at {sample}')
        if drag:
            times = [g['input_begin']['at_ns'] for g in ticks]
            rates.append((len(times) - 1) * 1e9 / (max(times) - min(times)))
            move_ui.extend((g['input_end']['at_ns'] - g['input_begin']['at_ns']) / 1e6 for g in ticks)

        candidates, first, requested = [], {}, set()
        for request, group in list(groups.items()):
            enqueue = group.get('animation_enqueued')
            if not enqueue or not start <= enqueue['at_ns'] <= end:
                continue
            if abs(enqueue['fields']['time_us'] - (sample + 1) * 1e6 / 30) > 2:
                continue
            presented = frames.get(request)
            inp = enqueue['fields']['input']
            origin = groups[inp].get('input_begin', {}).get('at_ns', 0)
            # Some SlideNumberInput callbacks enqueue synchronously without an input ID.
            if presented is not None and release <= enqueue['at_ns'] and (not inp or release <= origin <= end):
                candidates.append((presented, 'input' if inp else 'dispatch_window'))
            if not drag or not start <= origin <= end:
                continue
            while inp and 'benchmark_tick' not in groups[inp]:
                inp = groups[inp].get('input_begin', {}).get('fields', {}).get('parent', 0)
            if inp:
                requested.add(inp)
                if presented is not None:
                    first[inp] = min(first.get(inp, presented), presented)
        requested_moves += len(requested)
        move_latency.extend((t - groups[i]['input_begin']['at_ns']) / 1e6 for i, t in first.items())
        latency, link = None, ''
        if candidates:
            stamp, link = min(candidates)
            latency = (stamp - release) / 1e6
            commits.append(latency)
            if drag:
                # Absolute position gestures only. Compute the first presented
                # revision at least as recent as each input, including release.
                fresh = stamp
                for tick in sorted(ticks, key=lambda g: g['input_begin']['at_ns'], reverse=True):
                    begin = tick['input_begin']
                    fresh = min(fresh, first.get(begin['id'], fresh))
                    elapsed = fresh - begin['at_ns']
                    coverage.append(elapsed / 1e6)
                    # Quantized controls can consume several moves per step.
                    # Include superseded requests even without a unique frame.
                    if begin['id'] in requested:
                        requested_latency.append(elapsed / 1e6)
                    scheduled.append((elapsed + tick['benchmark_tick']['fields']['timer_late_ns']) / 1e6)
                seen = sorted(set(first.values()))
                gaps.extend((right - left) / 1e6 for left, right in zip(seen, seen[1:]))
        rows.append((sample, (end - release) / 1e6, len(ticks) if drag else 0, len(first), latency, link))
    if len(rows) != meta['samples']:
        raise ValueError('warmup count mismatch')
    dispatch = [row[1] for row in rows]
    if (layer or drag_layer) and len(commits) != len(rows):
        raise ValueError('missing final presentation on the selected path')
    complete = len(coverage) == len(move_ui)
    return rows, dict(window_deferred=deferred, window_submitted=submissions,
                      shortcut_count=len(key_times), paired_releases=paired,
                      sync_draws=sum(key_draws), key_call95=percentile(key_times),
                      keyed_rows=len(key_rows),
                      keyed_row95=percentile(key_rows) if len(key_rows) == len(key_times) else None,
                      covered95=percentile(coverage) if complete else None,
                      requested=requested_moves,
                      requested95=percentile(requested_latency) if len(requested_latency) == requested_moves else None,
                      scheduled95=percentile(scheduled) if complete else None,
                      interval95=percentile(gaps) if complete else None, verified=len(rows), dispatch50=percentile(dispatch, .5),
                      dispatch95=percentile(dispatch), frames=len(commits),
                      present50=percentile(commits, .5), present95=percentile(commits),
                      moves=len(move_ui), visible=len(move_latency), move95=percentile(move_ui),
                      move_present95=percentile(move_latency), hz=percentile(rates, .5))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folders', type=Path, nargs='+')
    parser.add_argument('--layer', action='store_true', help='report only the independent Metal layer')
    parser.add_argument('--drag-layer', action='store_true',
                        help='count visible frames through drag layer removal')
    args = parser.parse_args()
    prefix = 'layer-' if args.layer else 'drag-' if args.drag_layer else ''
    for folder in args.folders:
        with (folder / 'trace.jsonl').open() as source:
            rows, result = analyze([json.loads(line) for line in source if line.strip()], layer=args.layer, drag_layer=args.drag_layer)
        with (folder / f'{prefix}actions.csv').open('w', newline='') as output:
            writer = csv.writer(output)
            writer.writerow(['sample', 'dispatch_ms', 'moves', 'presented_moves', 'commit_present_ms', 'link'])
            writer.writerows(rows)
        (folder / f'{prefix}metrics.json').write_text(json.dumps(result, indent=2) + '\n')
        print(folder.name, result)
