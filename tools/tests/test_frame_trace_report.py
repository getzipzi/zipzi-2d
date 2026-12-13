"""Regression tests for timing attribution, not rendering implementation."""
import importlib.util
from pathlib import Path
import unittest
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools/benchmarks"))

spec = importlib.util.spec_from_file_location("report", (Path(__file__).resolve().parents[2] / "tools").joinpath("benchmarks/frame-trace-report.py"))
report = importlib.util.module_from_spec(spec)
spec.loader.exec_module(report)


def event(id, stage, ms, **fields):
    return {"type": "event", "id": id, "stage": stage, "at_ns": int(ms * 1e6), "fields": fields}


def capture(*events):
    return [{"type": "metadata", "schema": 1, "automatic": False, "debug_assertions": False},
            *events, {"type": "end", "lost_events": 0}]


def request(id, input, start, texture=123):
    return [event(input, "input_begin", start, parent=0),
            event(input, "input_end", start + 1),
            event(id, "scene_begin", start + .2, input=input),
            event(id, "scene_end", start + .3),
            event(id, "request", start + .4, revision=id, width=100, height=100),
            event(id, "published", start + 2, texture=texture),
            event(id, "accepted", start + 3)]


def composition(id, start, texture=123, present=None):
    rows = [event(id + 1, "ui_draw_begin", start - .2),
            event(id + 1, "ui_draw_end", start - .1),
            event(id, "compose_begin", start, cpu_frame=id + 1),
            event(id, "compose_surface", start + .1, texture=texture),
            event(id, "compose_submitted", start + .2)]
    if present is not None:
        rows.append(event(id, "presented", present))
    return rows


class TraceReportTest(unittest.TestCase):
    def test_animation_drag_requires_a_fresh_presentation(self):
        records = capture(
            event(1, "input_begin", 0, parent=0),
            event(1, "benchmark_tick", 0, mode=9, sample=0, warmup=0, timer_late_ns=0),
            event(10, "animation_enqueued", 0.5, request=1, input=1, time_us=0),
            event(1, "input_end", 1),
            event(10, "enqueued", 2),
            event(10, "published", 3, texture=123),
            event(10, "accepted", 4),
            *composition(20, 5, present=10),
            event(99, "benchmark_done", 20),
        )
        records[0].update(automatic=True, workloads=[9], samples=1, warmup=0)
        _, summary = report.analyze(records)
        self.assertFalse(summary["issues"])
        mode = summary["modes"]["animation_drag"]
        self.assertEqual(mode["metrics_ms"]["input_to_present_ms"]["p95"], 10)
        _, missing = report.analyze([e for e in records if e.get("stage") != "presented"])
        self.assertTrue(any("no correlated presentation" in issue for issue in missing["issues"]))

    def test_preview_latched_during_its_composing_draw_has_no_ui_wait(self):
        compose = composition(100, 4, present=10)
        next(e for e in compose if e["stage"] == "ui_draw_begin")["at_ns"] = 2_500_000
        records = capture(*request(10, 1, 0), *compose, event(10, "preview_latched", 2.9))
        rows, summary = report.analyze(records)
        self.assertEqual(rows[0]["ui_wait_ms"], 0)
        self.assertEqual(rows[0]["input_to_present_ms"], 10)
        self.assertFalse(summary["issues"])

        late_latch = [e if e.get("stage") != "preview_latched"
                      else event(10, "preview_latched", 4.5) for e in records]
        _, summary = report.analyze(late_latch)
        self.assertTrue(any("negative ui_wait_ms" in x for x in summary["issues"]))

    def test_windows_image_paint_does_not_invent_presentation_or_fps(self):
        raw = capture(*request(10, 1, 0), event(10, 'compose_image', 4, image=99))
        raw[0].update(platform='windows', automatic=True, samples=1, workloads=[1])
        raw.insert(1, event(1, 'benchmark_tick', 0, mode=1, sample=0, warmup=0, timer_late_ns=0))
        raw.insert(-1, event(20, 'benchmark_done', 10))
        next(e for e in raw if e.get('stage') == 'published')['fields'] = {}
        rows, summary = report.analyze(raw)
        self.assertEqual(rows[0]['outcome'], 'painted_unconfirmed')
        self.assertIsNone(summary['modes']['pan']['window_present_fps'])
        self.assertIsNone(summary['modes']['pan']['new_preview_present_fps'])
        self.assertNotIn('input_to_present_ms', rows[0])
        self.assertTrue(any('no correlated presentation' in issue for issue in summary['issues']))

    def test_overlay_reusing_preview_address_is_not_a_model_frame(self):
        first = composition(100, 4, present=10)
        next(e for e in first if e['stage'] == 'compose_surface')['fields']['preview'] = 0
        second = composition(200, 24, present=32)
        next(e for e in second if e['stage'] == 'compose_surface')['fields']['preview'] = 20
        rows, summary = report.analyze(capture(*request(10, 1, 0), *first,
                                             *request(20, 2, 20), *second))
        self.assertEqual(rows[0]['outcome'], 'accepted_not_composed')
        self.assertNotIn('input_to_present_ms', rows[0])
        self.assertEqual(rows[1]['input_to_present_ms'], 12)
        self.assertEqual(summary['surface_identity'], 'preview_id')
        self.assertFalse(summary['issues'])

    def test_tagged_multi_preview_composition_uses_each_identity(self):
        compose = composition(100, 14, texture=456, present=20)
        next(e for e in compose if e['stage'] == 'compose_surface')['fields']['preview'] = 20
        compose += [event(100, 'compose_surface', 14.1, texture=123, preview=10),
                    event(100, 'compose_surface', 14.1, texture=123, preview=0)]
        rows, summary = report.analyze(capture(*request(10, 1, 0, texture=123),
                                             *request(20, 2, 10, texture=456), *compose))
        self.assertEqual([r['input_to_present_ms'] for r in rows], [20, 10])
        self.assertFalse(summary['issues'])

    def test_invalid_preview_identity_and_ambiguous_legacy_are_reported(self):
        compose = composition(100, 4, present=10)
        next(e for e in compose if e['stage'] == 'compose_surface')['fields']['preview'] = 99
        _, summary = report.analyze(capture(*request(10, 1, 0), *compose))
        self.assertTrue(any('invalid preview surface identity' in s for s in summary['issues']))
        compose = composition(100, 14, texture=456, present=20)
        compose += [event(100, 'compose_surface', 14.1, texture=123)]
        _, summary = report.analyze(capture(*request(10, 1, 0, texture=123),
                                           *request(20, 2, 10, texture=456), *compose))
        self.assertTrue(any('ambiguous legacy' in s for s in summary['issues']))

    def test_completed_frame_replaced_before_ui_delivery_has_a_terminal_outcome(self):
        records = [e for e in request(10, 1, 0) if e.get("stage") not in ("published", "accepted")]
        rows, summary = report.analyze(capture(*records,
            event(10, "preview_complete", 4, status=4),
            event(10, "delivery_coalesced", 5, replaced_by=11)))
        self.assertFalse(summary["issues"])
        self.assertEqual(rows[0]["outcome"], "delivery_coalesced")
        self.assertNotIn("input_to_present_ms", rows[0])

    def test_out_of_order_callbacks_and_repeated_composition(self):
        raw = capture(*request(10, 1, 0), *composition(100, 4, present=10),
                      *composition(200, 15, present=20))
        raw[1:-1] = reversed(raw[1:-1])
        rows, summary = report.analyze(raw)
        self.assertEqual(rows[0]["input_to_present_ms"], 10)
        self.assertEqual(rows[0]["composition_id"], 100)
        self.assertFalse(summary["issues"])

    def test_input_window_and_new_preview_rates_use_their_own_timestamps(self):
        raw = capture(
            *request(10, 1, 0), *request(20, 2, 20, texture=456),
            event(1, "benchmark_tick", 0, mode=1, sample=0, warmup=0, timer_late_ns=0),
            event(2, "benchmark_tick", 20, mode=1, sample=1, warmup=0, timer_late_ns=0),
            *composition(100, 3.5, present=5), *composition(200, 11, present=15),
            *composition(300, 24, texture=456, present=30),
        )
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        pan = summary["modes"]["pan"]
        self.assertEqual(pan["actual_input_hz"], 50)
        self.assertEqual(pan["window_present_fps"], 100)
        self.assertEqual(pan["new_preview_present_fps"], 40)
        self.assertEqual(pan["new_preview_present_interval_ms"]["p95"], 25)

    def test_repeated_composition_does_not_reset_visible_input_age(self):
        raw = capture(
            *request(10, 1, 0), *request(20, 2, 155, texture=456),
            event(1, "benchmark_tick", 0, mode=1, sample=0, warmup=0, timer_late_ns=0),
            event(2, "benchmark_tick", 155, mode=1, sample=1, warmup=0, timer_late_ns=0),
            event(3, "benchmark_tick", 170, mode=1, sample=2, warmup=0, timer_late_ns=0),
            event(4, "view_frame_dispatch", 162, offset_us=3125),
            event(5, "view_frame_drain", 122),
            event(6, "view_frame_drain", 172),
            *composition(100, 4, present=5), *composition(200, 140, present=150),
            *composition(300, 159, texture=456, present=160),
        )
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        pan = summary["modes"]["pan"]
        self.assertEqual(pan["visible_input_age_ms"],
                         {"count": 20, "p50": 14, "p95": 158, "p99": 159, "max": 159})
        self.assertEqual(pan["view_frame_dispatch_ms"]["p95"], 3.125)
        self.assertEqual(pan["view_frame_drain_count"], 1)

    def test_recycled_pointer_never_relabels_old_frame(self):
        rows, _ = report.analyze(capture(*request(10, 1, 0), *composition(100, 4, present=10),
                                        *request(20, 2, 20), *composition(200, 24, present=32)))
        self.assertEqual([r["input_to_present_ms"] for r in rows], [10, 12])

    def test_coalesced_rejected_and_no_request_remain_in_denominator(self):
        raw = capture(*request(10, 1, 0), event(10, "coalesced", 4),
                      *request(20, 2, 10), event(20, "rejected", 14),
                      event(3, "input_begin", 20, parent=0),
                      event(3, "benchmark_tick", 20, mode=1, sample=0, warmup=0, timer_late_ns=0))
        rows, _ = report.analyze(raw)
        self.assertEqual({r["outcome"] for r in rows}, {"coalesced", "rejected", "no_request"})
        self.assertTrue(all("input_to_present_ms" not in r for r in rows))

    def test_nested_input_retains_benchmark_and_warmup(self):
        raw = capture(event(7, "input_begin", 0, parent=0),
                      event(7, "benchmark_tick", 0, mode=2, sample=0, warmup=1, timer_late_ns=100),
                      *request(10, 1, 1), *composition(100, 5, present=12))
        next(e for e in raw if e.get("id") == 1 and e.get("stage") == "input_begin")["fields"]["parent"] = 7
        rows, summary = report.analyze(raw)
        self.assertEqual(rows[0]["mode"], "zoom")
        self.assertEqual(rows[0]["warmup"], 1)
        self.assertEqual(summary["modes"]["zoom"]["rows"], 0)

    def test_gpu_completion_does_not_imply_presentation(self):
        rows, _ = report.analyze(capture(*request(10, 1, 0), *composition(100, 4),
                                        event(100, "compose_complete", 6, status=4)))
        self.assertEqual(rows[0]["outcome"], "submitted_not_presented")
        self.assertNotIn("input_to_present_ms", rows[0])

    def test_loss_truncation_gpu_failure_and_clock_errors_are_reported(self):
        raw = capture(*request(10, 1, 10), *composition(100, 14, present=9),
                      event(100, "compose_complete", 16, status=5))
        raw[-1]["lost_events"] = 1
        _, summary = report.analyze(raw)
        self.assertTrue(any("lost" in s for s in summary["issues"]))
        self.assertTrue(any("negative" in s for s in summary["issues"]))
        self.assertTrue(any("GPU failure" in s for s in summary["issues"]))
        _, summary = report.analyze(raw[:-1])
        self.assertTrue(any("truncated" in s for s in summary["issues"]))

    def test_wait_overlap_uses_union_and_exact_wait_boundary(self):
        self.assertEqual(report.merge_intervals([(2, 8), (1, 3), (5, 6), (10, 12)]), [(1, 8), (10, 12)])
        self.assertEqual(report.overlap_ms(2, 11, [(1, 8), (10, 12)]), 7 / 1e6)
        raw = capture(*request(10, 1, 0), event(10, "ui_received", 4),
                      *composition(100, 4, present=10),
                      event(100, "drawable_wait_begin", 4.5), event(100, "drawable_acquired", 5),
                      event(200, "compose_begin", 1.5), event(200, "drawable_wait_begin", 2.5),
                      event(200, "drawable_acquired", 3.5))
        rows, summary = report.analyze(raw)
        self.assertEqual(rows[0]["delivery_drawable_overlap_ms"], 1)
        self.assertEqual(rows[0]["drawable_wait_ms"], .5)
        self.assertEqual(summary["modes"]["manual"]["delivery_drawable_overlap_fraction"], .5)

    def test_parameter_only_capture_requires_only_the_slider_workload(self):
        raw = capture(*request(10, 1, 0),
                      event(1, "benchmark_tick", 0, mode=4, sample=0, warmup=0, timer_late_ns=0),
                      *composition(100, 4, present=10), event(200, "benchmark_done", 20))
        raw[0].update(automatic=True, parameters_only=True, samples=1)
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        self.assertEqual(summary["modes"]["parameter_slider"]["outcomes"], {"presented": 1})

    def deformation_capture(self, modes=(5, 6, 7, 8)):
        events = []
        for mode in modes:
            for sample, warmup in [(0, 1), (1, 0)]:
                id = mode * 1000 + sample * 100
                start = mode * 100 + sample * 20
                events.extend(request(id + 10, id, start, texture=id))
                events.append(event(id, "benchmark_tick", start, mode=mode,
                                    sample=sample, warmup=warmup, timer_late_ns=0))
                events.extend(composition(id + 20, start + 4, texture=id, present=start + 10))
        raw = capture(*events, event(99999, "benchmark_done", 1000))
        raw[0].update(automatic=True, workloads=[5, 6, 7, 8], samples=1, warmup=1)
        return raw

    def test_deformation_workloads_are_separate_and_exclude_warmup(self):
        rows, summary = report.analyze(self.deformation_capture())
        self.assertFalse(summary["issues"])
        self.assertEqual(len(rows), 8)
        self.assertEqual(set(summary["modes"]),
                         {"mesh_single_vertex", "mesh_multi_vertex", "warp_deformer", "rotation_deformer"})
        for mode in summary["modes"].values():
            self.assertEqual(mode["outcomes"], {"presented": 1})

    def test_missing_deformation_workload_is_not_a_success(self):
        _, summary = report.analyze(self.deformation_capture(modes=(5, 6, 7)))
        self.assertIn("one or more workloads are missing", summary["issues"])

    def test_bone_workloads_require_a_verified_commit_and_undo(self):
        raw = self.deformation_capture(modes=(11, 12, 13))
        raw[0]["workloads"] = [11, 12, 13]
        # Keep completion after the synthetic workloads and release checks.
        next(e for e in raw if e.get("stage") == "benchmark_done")["at_ns"] = int(1500e6)
        for mode in raw[0]["workloads"]:
            release = mode * 1000 + 300
            start = mode * 100 + 40
            raw[-1:-1] = [event(release, "benchmark_release", start, mode=mode),
                          event(release, "input_end", start + 2),
                          event(release, "benchmark_settled", start + 7, mode=mode),
                          event(release, "bone_drag_verified", start + 8, mode=mode,
                                changed_drawables=9)]
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        for mode in summary["modes"].values():
            self.assertEqual(mode["outcomes"], {"presented": 1})
            self.assertEqual(mode["release"], {"dispatch_ms": 2, "current_preview_ms": 7,
                                               "changed_drawables": 9})
        incomplete = [e for e in raw if not (e.get("stage") == "bone_drag_verified"
                                              and e["fields"]["mode"] == 12)]
        _, summary = report.analyze(incomplete)
        self.assertIn("bone_rotate: missing or duplicate verified release", summary["issues"])

    def test_mesh_transforms_require_verified_geometry_edits(self):
        raw = self.deformation_capture(modes=(5, 14, 15, 16))
        raw[0]["workloads"] = [5, 14, 15, 16]
        raw[0]["mesh_drag"] = {"transforms": True}
        next(e for e in raw if e.get("stage") == "benchmark_done")["at_ns"] = int(2000e6)
        for mode, vertices in ((5, 1), (14, 42), (15, 42), (16, 42)):
            release = mode * 1000 + 300
            start = mode * 100 + 40
            raw[-1:-1] = [event(release, "benchmark_release", start, mode=mode),
                          event(release, "input_end", start + 2),
                          event(release, "benchmark_settled", start + 7, mode=mode),
                          event(release, "mesh_drag_verified", start + 8, mode=mode,
                                changed_vertices=vertices)]
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        self.assertEqual(summary["modes"]["mesh_single_vertex"]["release"]["changed_vertices"], 1)
        self.assertEqual(summary["modes"]["mesh_scale"]["release"]["changed_vertices"], 42)
        self.assertEqual(summary["modes"]["mesh_rotate"]["release"]["current_preview_ms"], 7)
        self.assertEqual(summary["modes"]["mesh_move"]["release"]["dispatch_ms"], 2)
        missing = [e for e in raw if not (e.get("stage") == "mesh_drag_verified"
                                          and e["fields"]["mode"] == 14)]
        _, summary = report.analyze(missing)
        self.assertIn("mesh_scale: missing or duplicate verified release", summary["issues"])

    def test_animation_bone_workloads_correlate_through_animation_enqueued(self):
        events = []
        for mode in (17, 18, 19):
            for sample, warmup in [(0, 1), (1, 0)]:
                id = mode * 1000 + sample * 100
                start = mode * 100 + sample * 20
                events.extend([
                    event(id, "input_begin", start, parent=0),
                    event(id, "benchmark_tick", start, mode=mode,
                          sample=sample, warmup=warmup, timer_late_ns=0),
                    event(id + 10, "animation_enqueued", start + 0.5, request=sample + 1, input=id, time_us=0),
                    event(id, "input_end", start + 1.0),
                    event(id + 10, "animation_evaluate_begin", start + 1.2),
                    event(id + 10, "animation_evaluate_end", start + 2.2, success=1),
                    event(id + 10, "enqueued", start + 2.5),
                    event(id + 10, "published", start + 4.0, texture=id),
                    event(id + 10, "accepted", start + 4.5),
                    *composition(id + 20, start + 5.0, texture=id, present=start + 10.0),
                ])
            release = mode * 1000 + 300
            start = mode * 100 + 50
            events.extend([
                event(release, "benchmark_release", start, mode=mode),
                event(release, "input_end", start + 2),
                event(release, "benchmark_settled", start + 7, mode=mode),
                event(release, "bone_drag_verified", start + 8, mode=mode, changed_drawables=12),
            ])
        raw = capture(*events, event(99999, "benchmark_done", 3000))
        raw[0].update(automatic=True, workloads=[17, 18, 19], samples=1, warmup=1)
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        self.assertEqual(set(summary["modes"]),
                         {"animation_bone_translate", "animation_bone_rotate", "animation_bone_scale_x"})
        for mode in summary["modes"].values():
            self.assertEqual(mode["outcomes"], {"presented": 1})
            self.assertEqual(mode["metrics_ms"]["animation_edit_dispatch_ms"]["p50"], 0.5)
            self.assertEqual(mode["metrics_ms"]["animation_eval_ms"]["p50"], 1.0)
            self.assertEqual(mode["metrics_ms"]["input_to_present_ms"]["p50"], 10.0)
            self.assertEqual(mode["release"], {"dispatch_ms": 2, "current_preview_ms": 7, "changed_drawables": 12})

    def test_modeling_bone_parameter_modes_report_keyform_and_slider_workloads(self):
        events = []
        for mode in (20, 21, 22):
            for sample, warmup in [(0, 1), (1, 0)]:
                id = mode * 1000 + sample * 100
                start = mode * 100 + sample * 20
                events.extend([
                    event(id, "benchmark_tick", start, mode=mode,
                          sample=sample, warmup=warmup, timer_late_ns=0),
                    *request(id + 10, id, start, texture=id),
                    *composition(id + 20, start + 5.0, texture=id, present=start + 10.0),
                ])
            release = mode * 1000 + 300
            start = mode * 100 + 50
            events.extend([
                event(release, "benchmark_release", start, mode=mode),
                event(release, "input_end", start + 2),
                event(release, "benchmark_settled", start + 7, mode=mode),
                event(release, "bone_drag_verified", start + 8, mode=mode, changed_drawables=256),
            ])
        for sample, warmup in [(0, 1), (1, 0)]:
            id = 23000 + sample * 100
            start = 2300 + sample * 20
            events.extend([
                event(id, "benchmark_tick", start, mode=23,
                      sample=sample, warmup=warmup, timer_late_ns=0),
                *request(id + 10, id, start, texture=id),
                *composition(id + 20, start + 5.0, texture=id, present=start + 10.0),
            ])
        raw = capture(*events, event(99999, "benchmark_done", 3500))
        raw[0].update(automatic=True, workloads=[20, 21, 22, 23], samples=1, warmup=1)
        _, summary = report.analyze(raw)
        self.assertFalse(summary["issues"])
        self.assertEqual(
            set(summary["modes"]),
            {"bone_keyform_translate", "bone_keyform_rotate",
             "bone_keyform_scale_x", "bone_parameter_slider"},
        )
        for name in ("bone_keyform_translate", "bone_keyform_rotate", "bone_keyform_scale_x"):
            self.assertEqual(summary["modes"][name]["release"]["changed_drawables"], 256)

    def test_quantiles_keep_outliers(self):
        self.assertEqual(report.quantiles([1] * 99 + [40])["max"], 40)
        self.assertEqual(report.quantiles([1] * 99 + [40])["p99"], 1)
        self.assertEqual(report.quantiles([]), {"count": 0})


if __name__ == "__main__":
    unittest.main()
