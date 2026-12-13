"""Coverage for the GPUI native probe's state and presentation checks."""

import runpy
import tempfile
import unittest
from pathlib import Path

probe = runpy.run_path(
    Path(__file__).resolve().parents[1] / "benchmarks/gpui-standalone/measure.py"
)


class ProbeReport(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "trace.log"
        self.events = ["CONFIG window 2 1 2"]
        for case_index, case in enumerate(probe["CASES"]):
            for frame in range(3):
                i = 3 * case_index + frame + 1
                self.events.extend(
                    [
                        f"STEP {i} {case} {frame} {i} {i}.000",
                        f"DRAW {i} {i}.001 0.0005",
                        f"CHECK {i} {i} {i} {i}",
                        f"SHOW {i} {i}.020",
                        f"GPU {i} {i}.002 {i}.003 4",
                    ]
                )
        self.events.append("DONE")

    def read(self):
        self.path.write_text("\n".join(self.events))
        return probe["read_trace"](self.path)

    def comparison(self):
        return [{"round": 1, "side": side, **self.read()} for side in probe["ORDER"][0]]

    def test_correlate_by_step_and_filter_warmup(self):
        self.events.remove("SHOW 1 1.020")
        self.events.remove("GPU 2 2.002 2.003 4")
        self.events.insert(-1, "GPU 2 2.002 2.003 4")
        row = self.read()["cases"]["slider"]
        self.assertEqual(row["presented"], 2)
        self.assertEqual(row["ui_ms"]["p95"], 0.5)
        self.assertAlmostEqual(row["gpu_ms"]["p95"], 1.0)
        self.assertAlmostEqual(row["update_to_present_ms"]["p95"], 20.0)

    def test_drop_and_stale_state_fail_coverage(self):
        self.events[self.events.index("SHOW 2 2.020")] = "SHOW 2 0"
        self.events[self.events.index("CHECK 5 5 5 5")] = "CHECK 5 5 5 4"
        result = self.read()
        self.assertEqual(result["cases"]["slider"]["excluded"], {"dropped": 1})
        self.assertEqual(result["cases"]["scroll"]["excluded"], {"state_mismatch": 1})
        with self.assertRaisesRegex(ValueError, "incomplete workload"):
            probe["aggregate"](self.comparison())

    def test_ambiguous_callbacks_are_excluded(self):
        self.events.insert(-1, "GPU 3 3.002 3.003 4")
        self.assertEqual(
            self.read()["cases"]["slider"]["excluded"],
            {"missing_or_duplicate_callbacks": 1},
        )

    def test_truncated_trace_is_rejected(self):
        self.events.pop()
        with self.assertRaises(ValueError):
            self.read()

    def test_replay_requires_every_planned_variant_and_round(self):
        runs = self.comparison()
        self.assertEqual(probe["aggregate"](runs)["mesh"]["base"]["presented"], 2)
        for partial, rounds in ((runs[:-1], 1), (runs, 3), (runs[::-1], 1)):
            with self.assertRaisesRegex(ValueError, "comparison rounds"):
                probe["aggregate"](partial, rounds)

    def test_replay_rejects_inconsistent_workloads(self):
        runs = self.comparison()
        runs[-1]["cases"]["slider"]["requested"] += 1
        with self.assertRaisesRegex(ValueError, "Sample counts"):
            probe["aggregate"](runs)

    def test_invalid_presentation_times_are_rejected(self):
        index = self.events.index("SHOW 3 3.020")
        for invalid in ("nan", "inf", "2.020"):
            self.events[index] = f"SHOW 3 {invalid}"
            with self.assertRaises(ValueError):
                self.read()
