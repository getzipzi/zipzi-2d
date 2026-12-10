"""Validate a delivered Spine ZIP with the runtime and Editor image lookup rules."""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import posixpath
import subprocess
import tempfile
from zipfile import ZipFile

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]


def relative(name: str, *, reference: bool = False) -> PurePosixPath:
    path = PurePosixPath(name)
    if path.is_absolute() or (not reference and ".." in path.parts) or "\\" in name or ":" in name:
        raise ValueError(f"Invalid package path {name!r}")
    return path


def editor_images(data: dict):
    directory = relative((data.get("skeleton") or {}).get("images") or "", reference=True)
    for skin in data.get("skins", []):
        for entries in skin.get("attachments", {}).values():
            for key, attachment in entries.items():
                if attachment.get("type", "region") not in ("region", "mesh", "linkedmesh"):
                    continue
                path = attachment.get("path", attachment.get("name", key))
                seq = attachment.get("sequence")
                if seq:
                    for i in range(seq["count"]):
                        frame = i + seq.get("start", 1)
                        yield directory / relative(f"{path}{frame:0{seq.get('digits', 0)}d}.png", reference=True)
                else:
                    yield directory / relative(path + ".png", reference=True)


def import_with_editor(editor: str, version: str, skeleton: Path, work: Path) -> dict:
    try:
        help_text = subprocess.run([editor, "--help"], capture_output=True, text=True, timeout=30, check=True)
        banner = help_text.stdout + "\n" + help_text.stderr
        if any(line.startswith("Spine Launcher") and "Trial" in line for line in banner.splitlines()):
            raise ValueError("Spine Trial does not support batch project import")
        project = work / "reopened.spine"
        subprocess.run([editor, "--update", version, "-i", str(skeleton), "-o", str(project),
                        "--import", "skeleton"], cwd=work, capture_output=True, text=True, timeout=300, check=True)
        if not project.is_file() or project.stat().st_size == 0:
            raise ValueError("Editor did not save the imported project")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        return {"status": "failed", "message": str(error)}
    return {"status": "passed"}


def check(package: Path, editor: str | None = None, runtime42: Path | None = None) -> dict:
    with package.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    with tempfile.TemporaryDirectory(prefix="zipzi-spine-package-") as temp:
        work = Path(temp)
        dest = work / "package"
        with ZipFile(package) as archive:
            names = set()
            for info in archive.infolist():
                name = relative(info.filename).as_posix()
                if not info.is_dir():
                    if name in names:
                        raise ValueError(f"Duplicate package member {name!r}")
                    names.add(name)
            skeletons = [name for name in names if PurePosixPath(name).name == "skeleton.json"]
            if len(skeletons) != 1:
                raise ValueError("Expected one skeleton.json")
            archive.extractall(dest)
        skeleton = dest / skeletons[0]
        base = PurePosixPath(skeletons[0]).parent
        data = json.loads(skeleton.read_text(encoding="utf-8"))
        result: dict[str, object] = {"package": str(package), "sha256": digest}

        def decoded(path: str):
            name = relative(posixpath.normpath(base / relative(path, reference=True))).as_posix()
            if name not in names:
                raise ValueError(f"Missing {name}")
            with Image.open(dest / name) as image:
                image.load()

        try:
            for path in sorted(set(editor_images(data))):
                decoded(path.as_posix())
            result["editor_images"] = {"status": "passed"}
        except (OSError, ValueError, KeyError) as error:
            result["editor_images"] = {"status": "failed", "message": str(error)}

        try:
            command = ["node", str(ROOT / "tools/validation/probes/spine_package.mjs"), str(skeleton), str(work)]
            if runtime42:
                command.append(str(runtime42.resolve()))
            probe = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
            if probe.returncode:
                raise ValueError(probe.stderr.strip())
            runtime = json.loads(probe.stdout)
            for page in runtime["pages"]:
                decoded(page)
            result["runtime"] = {"status": "passed", **runtime}
        except (OSError, ValueError) as error:
            result["runtime"] = {"status": "failed", "message": str(error)}

        result["editor_import"] = (import_with_editor(editor, data["skeleton"]["spine"], skeleton, work)
                                   if editor else {"status": "not_run"})
        return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("--editor", default=os.environ.get("ZIPZI_SPINE_EDITOR"))
    parser.add_argument("--runtime-42", type=Path, help="Official Spine 4.2 spine-core.mjs for legacy exports")
    args = parser.parse_args()
    report = check(args.package, args.editor, args.runtime_42)
    print(json.dumps(report, ensure_ascii=False, indent=2))
    raise SystemExit(any(report[k]["status"] == "failed" for k in ("runtime", "editor_images", "editor_import")))
