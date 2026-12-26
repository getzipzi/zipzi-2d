from collections import Counter
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

BENCH = Path(__file__).resolve().parents[2] / "crates/zipzi-rust/bench"
with patch.object(sys, "path", [str(BENCH), *sys.path]), patch.dict(sys.modules):
    import inventory


def report(order, ids):
    motions = [
        {"id": key, "name": "same", "duration": 1,
         "report": {"stage": "ok", "draws": 1, "frames": [key]}}
        for key in ids
    ]
    return {"group": "fixtures", "name": "test", "hash": "fixed", "class": "all",
            "resources": order, "motions": motions}


class PlaybackInventoryTests(unittest.TestCase):
    def test_playback_skeletons_exclude_the_sdk_replay_manifest(self):
        with TemporaryDirectory() as temp:
            fixtures = {name for _, name, _ in inventory.inputs(Path(temp), None, None)}
        self.assertIn(Path("playback/weighted.json"), fixtures)
        self.assertIn(Path("playback/spatial.json"), fixtures)
        self.assertNotIn(Path("playback/replay.json"), fixtures)

    def test_comparison_preserves_the_original_slot_order_across_three_imports(self):
        first = report(["a", "b", "a"], ["x", "y"])
        second = report(["b", "a", "a"], ["y", "x"])
        third = report(["a", "a", "b"], ["x", "y"])
        for baseline, candidate in [(first, second), (second, third)]:
            errors, counts = [], Counter()
            inventory.check_model(baseline, candidate, errors, counts)
            self.assertEqual(errors, [])
            self.assertEqual(counts["identical_frames"], 2)
            self.assertEqual(inventory.frame_resources(candidate), first["resources"])
        self.assertEqual(second["resources"], ["b", "a", "a"])

    def test_same_name_and_frames_cannot_hide_a_missing_id_or_changed_texture(self):
        first = report(["a"], ["x"])
        second = report(["b"], ["x"])
        second["motions"][0]["id"] = "other"
        errors = []
        inventory.check_model(first, second, errors, Counter())
        self.assertEqual([e[-1] for e in errors], ["resource content changed", "missing or changed motion"])
        self.assertEqual(inventory.frame_resources(second), ["b"])
