"""Check that corpus selection and Core deltas cannot inflate pass counts."""

from copy import deepcopy
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from validation import transfer_corpus as corpus


class CorpusTests(unittest.TestCase):
    def test_catalog_uses_distinct_model_payloads_and_is_reproducible(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name, payload in (("a", b"A"), ("b", b"A"), ("c", b"B")):
                model = root / name
                model.mkdir()
                (model / "model.moc3").write_bytes(b"MOC3\x03" + payload)
                (model / "model.model3.json").write_text(
                    json.dumps({"FileReferences": {"Moc": "model.moc3"}}), encoding="utf-8"
                )
            cases, inventory = corpus.sample("cubism", [root], 2, "test")
            self.assertEqual(inventory["files"], 3)
            self.assertEqual(len({case["payload_sha256"] for case in cases}), 2)
            self.assertEqual(corpus.sample("cubism", [root], 2, "test")[0], cases)
            with self.assertRaisesRegex(ValueError, "selected 2 unique models"):
                corpus.sample("cubism", [root], 3, "test")

    def test_core_first_conversion_and_drift_apply_different_thresholds(self):
        mesh = {
            "runtime_id": "Mesh", "render_order": 0, "positions": [(0, 0), (1, 0), (0, 1)],
            "visible": True, "double_sided": True, "inverted_mask": False, "mask_ids": (),
            "blend_mode": 0, "indices": [0, 1, 2], "opacity": 1,
            "multiply_color": [1, 1, 1, 1], "screen_color": [0, 0, 0, 1],
        }
        exported = deepcopy(mesh)
        exported["screen_color"][3] = 0
        exported["positions"][1] = (1.08, 0)
        reference = (1, 0, [mesh])
        output = (1, 0, [exported])
        self.assertTrue(corpus.compare_core_setup(reference, output, drift=False)["ok"])
        drift = corpus.compare_core_setup(reference, output, drift=True)
        self.assertFalse(drift["ok"])
        self.assertEqual(drift["worst"]["vertex"], 1)
        self.assertAlmostEqual(drift["worst"]["px"], 0.08)
        exported["screen_color"][0] = 0.1
        color = corpus.compare_core_setup(reference, output, drift=False)
        self.assertFalse(color["ok"])
        self.assertEqual(color["worst_color_or_opacity"]["field"], "screen_color")

        mesh["opacity"] = exported["opacity"] = 0
        hidden = corpus.compare_core_setup(reference, output, drift=False)
        self.assertTrue(hidden["ok"])
        self.assertEqual(hidden["worst_hidden_tint"]["error"], 0.1)
        exported["opacity"] = 1
        self.assertFalse(corpus.compare_core_setup(reference, output, drift=False)["ok"])

    def test_core_separates_missing_outputs_load_errors_and_numeric_failures(self):
        args = SimpleNamespace(cubism_core=None, timeout=5, rounds=2)
        case = {"payload": "source.moc3"}
        entry = Path("published/model.model3.json")
        with patch.object(corpus, "core_setup", return_value=(1, 0, [])) as probe, \
             patch.object(corpus, "compare_core_setup", return_value={"ok": True}) as compare:
            self.assertEqual(corpus.measure_core(args, case, [])["status"], "not_compared")
            self.assertEqual(corpus.measure_core(args, case, [entry])["status"], "incomplete")
            self.assertEqual(corpus.measure_core(args, case, [entry, entry])["status"], "ok")
            compare.return_value = {"ok": False}
            self.assertEqual(corpus.measure_core(args, case, [entry])["status"], "comparison_failed")
            probe.side_effect = ValueError("Core failed")
            self.assertEqual(corpus.measure_core(args, case, [])["status"], "load_failed")
