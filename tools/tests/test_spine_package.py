import io
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from zipfile import ZipFile

from PIL import Image

from validation.check_spine_package import ROOT, check, editor_images


class SpinePackage(unittest.TestCase):
    def test_editor_image_sequence_uses_attachment_path_start_and_padding(self):
        data = {"skeleton": {"images": "../images"},
                "skins": [{"attachments": {"body": {
                    "sprite": {"path": "Blink/frame", "sequence": {"count": 2, "start": 3, "digits": 2}},
                    "pin": {"type": "point"}}}}]}
        self.assertEqual([p.as_posix() for p in editor_images(data)],
                         ["../images/Blink/frame03.png", "../images/Blink/frame04.png"])
        null_images = {"skeleton": {"images": None},
                       "skins": [{"attachments": {"body": {"tile": {"width": 2, "height": 2}}}}]}
        self.assertEqual([p.as_posix() for p in editor_images(null_images)], ["tile.png"])

    def test_runtime_page_and_editor_image_are_checked_independently(self):
        node = shutil.which("node")
        if not node or not (ROOT / "third_party/spine-runtimes/spine-ts/spine-core/src/index.ts").is_file():
            self.skipTest("Requires Node 24+ and the official Spine TypeScript runtime")
        if int(subprocess.check_output([node, "-p", "process.versions.node.split('.')[0]"])) < 24:
            self.skipTest("Requires Node 24+")
        data = {"skeleton": {"spine": "4.3.26", "images": "images/"},
                "bones": [{"name": "root"}],
                "slots": [{"name": "body", "bone": "root", "attachment": "tile"}],
                "skins": [{"name": "default", "attachments": {"body": {"tile": {"width": 2, "height": 2}}}}]}
        pixels = io.BytesIO()
        Image.new("RGBA", (2, 2), "white").save(pixels, "PNG")
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "actor.zip"
            with ZipFile(path, "w") as archive:
                archive.writestr("actor/skeleton.json", json.dumps(data))
                archive.writestr("actor/skeleton.atlas", "page.png\nsize: 2,2\ntile\nbounds: 0,0,2,2\n")
                archive.writestr("actor/page.png", pixels.getvalue())
            missing = check(path)
            self.assertEqual(missing["runtime"]["status"], "passed", missing)
            self.assertEqual(missing["editor_images"]["status"], "failed", missing)
            with ZipFile(path, "a") as archive:
                archive.writestr("actor/images/tile.png", pixels.getvalue())
            complete = check(path)
            self.assertEqual(complete["editor_images"]["status"], "passed", complete)
            self.assertEqual(complete["runtime"]["status"], "passed", complete)

    def test_runtime_probe_evaluates_named_skins_without_default_skin(self):
        node = shutil.which("node")
        if not node or not (ROOT / "third_party/spine-runtimes/spine-ts/spine-core/src/index.ts").is_file():
            self.skipTest("Requires Node 24+ and the official Spine TypeScript runtime")
        if int(subprocess.check_output([node, "-p", "process.versions.node.split('.')[0]"])) < 24:
            self.skipTest("Requires Node 24+")
        pixels = io.BytesIO()
        Image.new("RGBA", (2, 2), "white").save(pixels, "PNG")
        atlas = "images/tile.png\nsize: 2,2\ntile\nbounds: 0,0,2,2\n"
        valid = {
            "skeleton": {"spine": "4.3.26", "images": "images/"},
            "bones": [{"name": "root"}],
            "slots": [{"name": "body", "bone": "root", "attachment": "tile"}],
            "skins": [{"name": "pair", "attachments": {"body": {"tile": {
                "type": "mesh", "path": "tile",
                "uvs": [0, 0, 1, 0, 0, 1], "triangles": [0, 1, 2],
                "vertices": [1, 0, 0, 0, 1, 1, 0, 1, 0, 1, 1, 0, 0, 1, 1],
            }}}}],
        }
        broken = {
            **valid,
            "skins": [{"name": "pair", "attachments": {"body": {"tile": {
                "type": "mesh", "path": "tile",
                "uvs": [0, 0, 1, 0, 0, 1], "triangles": [0, 1, 2],
                "vertices": [1, 99, 0, 0, 1, 1, 0, 1, 0, 1, 1, 0, 0, 1, 1],
            }}}}],
        }
        with tempfile.TemporaryDirectory() as directory:
            for name, payload, expected in (("valid.zip", valid, "passed"), ("broken.zip", broken, "failed")):
                path = Path(directory) / name
                with ZipFile(path, "w") as archive:
                    archive.writestr("actor/skeleton.json", json.dumps(payload))
                    archive.writestr("actor/skeleton.atlas", atlas)
                    archive.writestr("actor/images/tile.png", pixels.getvalue())
                report = check(path)
                self.assertEqual(report["runtime"]["status"], expected, report)
                if expected == "passed":
                    self.assertEqual(report["runtime"]["skins"], ["pair"])
