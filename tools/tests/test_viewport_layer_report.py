import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


def script(name):
    path = Path(__file__).resolve().parents[1] / 'benchmarks' / f'{name}.py'
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


function = script('function-trace-report')
layer = script('viewport-layer-report')


def event(identifier, stage, ms, **fields):
    return dict(id=identifier, stage=stage, at_ns=ms * 1_000_000, fields=fields)


def gesture():
    events = [dict(samples=1, warmup=0), event(1, 'function_begin', 0, warmup=0, sample=0)]
    for i in range(1, 19):
        events.extend([event(i + 1, 'input_begin', i),
                       event(i + 1, 'benchmark_tick', i, timer_late_ns=1_000_000, warmup=0),
                       event(i + 1, 'input_end', i)])
    events += [event(1, 'function_release', 20), event(1, 'function_end', 21),
               event(1, 'function_verified', 22)]
    for preview, start, tick in [(30, 15, 16), (31, 20, 0)]:
        events.extend([event(preview, 'animation_enqueued', start, time_us=33333, input=tick),
                       event(preview, 'published', start + 1, texture=7),
                       event(preview, 'accepted', start + 2),
                       event(preview, 'layer_ready', start + 2, texture=7),
                       event(preview, 'layer_submitted', start + 3, overlay=1),
                       event(preview, 'layer_presented', start + 10),
                       event(100 + preview, 'compose_surface', start + 4, preview=preview, texture=7),
                       event(100 + preview, 'presented', start + 18)])
    return events + [event(1, 'benchmark_done', 40), dict(lost_events=0)]


class ViewportLayerReport(unittest.TestCase):
    def test_child_layer_and_window_are_separate_and_all_moves_count(self):
        events = gesture()
        base = function.analyze(events)[1]
        stats = function.analyze(events, layer=True)[1]
        self.assertEqual(base['present95'], 18)
        self.assertEqual(stats['present95'], 10)
        self.assertEqual(stats['visible'], 1)
        self.assertEqual(stats['move_present95'], 10)
        self.assertEqual(stats['covered95'], 24)
        self.assertEqual(stats['scheduled95'], 25)

    def test_quantized_scrub_counts_superseded_requests_and_skips_unchanged_ticks(self):
        events = gesture()
        events.insert(-1, event(29, 'animation_enqueued', 6, input=7, time_us=33333))
        stats = function.analyze(events, layer=True)[1]
        self.assertEqual(stats['moves'], 18)
        self.assertEqual(stats['requested'], 2)
        self.assertEqual(stats['visible'], 1)
        self.assertEqual(stats['requested95'], 19)
        self.assertEqual(stats['covered95'], 24)
        self.assertEqual(stats['move_present95'], 10)

    def test_never_substitutes_window_for_missing_final_frame(self):
        events = [e for e in gesture() if (e.get('id'), e.get('stage')) != (31, 'layer_presented')]
        with self.assertRaisesRegex(ValueError, 'missing final'):
            function.analyze(events, layer=True)

    def test_rejects_stale_texture_and_synthetic_control(self):
        events = gesture()
        ready = next(e for e in events if e.get('stage') == 'layer_ready')
        ready['fields']['texture'] = 8
        with self.assertRaisesRegex(ValueError, 'texture'):
            function.analyze(events, layer=True)
        events.insert(-1, event(30, 'layer_control', 1))
        with self.assertRaisesRegex(ValueError, 'control'):
            function.analyze(events, layer=True)

    def test_keyed_feedback_requires_the_matching_presented_cpu_frame(self):
        events = [dict(samples=1, warmup=0), event(1, 'function_begin', 0, warmup=0, sample=0),
                  event(2, 'benchmark_tick', 0), event(3, 'key_selection_begin', 1),
                  event(3, 'key_selection_end', 4), event(4, 'key_release_route_reused', 5),
                  event(1, 'function_end', 6), event(5, 'ui_draw_begin', 7),
                  event(6, 'keyed_row_paint', 8, time_us=33333), event(5, 'ui_draw_end', 9),
                  event(7, 'compose_begin', 10, cpu_frame=5), event(7, 'presented', 17),
                  event(1, 'function_verified', 19), event(1, 'benchmark_done', 20), dict(lost_events=0)]
        stats = function.analyze(events)[1]
        self.assertEqual(stats['keyed_row95'], 17)
        self.assertEqual(stats['key_call95'], 3)
        self.assertEqual(stats['paired_releases'], 1)
        self.assertEqual(stats['sync_draws'], 0)
        events[8]['fields']['time_us'] = 66667
        self.assertIsNone(function.analyze(events)[1]['keyed_row95'])
        events[8]['fields']['time_us'] = 33333
        events[10]['fields']['cpu_frame'] = 12
        self.assertIsNone(function.analyze(events)[1]['keyed_row95'])

    def test_control_uses_its_input_clock(self):
        events = [event(100, 'viewport_layer_config', 0, limit=3),
                  event(1, 'input_begin', 1), event(1, 'benchmark_tick', 1, warmup=0),
                  event(1, 'layer_control', 1), event(1, 'layer_submitted', 3, overlay=0),
                  event(3, 'ui_draw_begin', 4), event(1, 'window_control_paint', 6),
                  event(3, 'ui_draw_end', 7), event(4, 'compose_begin', 8, cpu_frame=3),
                  event(1, 'layer_presented', 18), event(4, 'presented', 26),
                  event(2, 'benchmark_done', 30),
                  dict(lost_events=0)]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            (path / 'trace.jsonl').write_text('\n'.join(map(json.dumps, events)))
            result = layer.analyze(path)['modes']
            self.assertEqual(result['control']['present95'], 17)
            self.assertEqual(result['matched_markers'], dict(count=1, gpui95=25, layer95=17))

    def test_drag_layer_counts_only_attached_moves_and_window_commit(self):
        events = gesture()
        events[1:1] = [event(201, 'drag_layer_begin', 1), event(202, 'drag_layer_end', 20)]
        for e in events:
            if e.get('id') == 30 and e['stage'] == 'layer_presented':
                e['at_ns'] = 19_000_000
        stats = function.analyze(events, drag_layer=True)[1]
        self.assertEqual(stats['move_present95'], 4)
        self.assertEqual(stats['present95'], 18)
        self.assertEqual(stats['visible'], 1)

    def test_handoff_can_outlive_dispatch(self):
        events = [e for e in gesture() if (e.get('id'), e.get('stage')) != (31, 'layer_presented')]
        next(e for e in events if e.get('stage') == 'function_verified')['at_ns'] = 45_000_000
        events[1:1] = [event(201, 'drag_layer_begin', 1), event(31, 'drag_commit_texture', 22),
                       event(31, 'drag_window_ready', 39), event(202, 'drag_layer_end', 40)]
        stats = function.analyze(events, drag_layer=True)[1]
        self.assertEqual(stats['present95'], 20)
        self.assertEqual(stats['move_present95'], 10)
        events.pop(3)
        with self.assertRaisesRegex(ValueError, 'missing final'):
            function.analyze(events, drag_layer=True)
        # Even if the child presented the final frame, the window must have
        # sampled that texture before the handoff.
        events.insert(-1, event(31, 'layer_presented', 30))
        events.insert(-1, event(30, 'drag_window_ready', 39))
        with self.assertRaisesRegex(ValueError, 'window receipt'):
            function.analyze(events, drag_layer=True)

    def test_timeout_is_not_a_successful_handoff(self):
        events = gesture()
        events[1:1] = [event(201, 'drag_layer_begin', 1), event(203, 'drag_handoff_timeout', 19),
                       event(202, 'drag_layer_end', 20)]
        with self.assertRaisesRegex(ValueError, 'timed out'):
            function.analyze(events, drag_layer=True)

    def test_detached_drawable_is_not_a_visible_edit(self):
        events = gesture()
        events[1:1] = [event(201, 'drag_layer_begin', 1), event(202, 'drag_layer_end', 24)]
        with self.assertRaisesRegex(ValueError, 'no live frame'):
            function.analyze(events, drag_layer=True)
        events.pop(2)
        with self.assertRaisesRegex(ValueError, 'unfinished'):
            function.analyze(events, drag_layer=True)
