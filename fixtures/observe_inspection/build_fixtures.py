"""Build current Observe projects and compare them to the pinned v22 fixtures.

Run ./tools/dev-python fixtures/observe_inspection/build_fixtures.py from the
repository root. Output goes to target/python/scratch/observe-inspection.
The checked-in projects exercise the legacy decoder and must stay at v22.
"""

from __future__ import annotations

import argparse
from dataclasses import replace
import hashlib
import json
from pathlib import Path
import struct
import tempfile
import zlib

import zipzi
from zipzi import values as v

ROOT = Path(__file__).resolve().parent
OUTPUT = ROOT.parents[1] / "target/python/scratch/observe-inspection"
UUID = "10000000-0000-4000-8000-"


def ident(number: int) -> str:
    return UUID + f"{number:012x}"


def png_rgba(width: int, height: int, pixels: bytes) -> bytes:
    assert len(pixels) == width * height * 4

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (struct.pack(">I", len(data)) + kind + data +
                struct.pack(">I", zlib.crc32(kind + data) & 0xffffffff))

    scanlines = b"".join(
        b"\0" + pixels[y * width * 4:(y + 1) * width * 4]
        for y in range(height)
    )
    return (b"\x89PNG\r\n\x1a\n" +
            chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) +
            chunk(b"IDAT", zlib.compress(scanlines, level=9)) +
            chunk(b"IEND", b""))


def make_textures(directory: Path) -> dict[str, Path]:
    directory.mkdir(parents=True, exist_ok=True)
    rgba = bytearray()
    for y in range(16):
        for x in range(16):
            inside = 4 <= x < 12 and 4 <= y < 12
            rgba.extend((230, 30, 80, 255 if inside else 0))
    padding = directory / "transparent-padding.png"
    padding.write_bytes(png_rgba(16, 16, rgba))

    rgba = bytearray()
    for y in range(32):
        for x in range(32):
            rgba.extend((20, 110, 250, 255 if x == y else 0))
    line = directory / "thin-line.png"
    line.write_bytes(png_rgba(32, 32, rgba))

    rgba = bytearray()
    for y in range(32):
        for x in range(32):
            inside = (x - 15.5) ** 2 + (y - 15.5) ** 2 < 10 ** 2
            rgba.extend((255, 255, 255, 255 if inside else 0))
    mask = directory / "round-mask.png"
    mask.write_bytes(png_rgba(32, 32, rgba))
    return {"padding": padding, "line": line, "mask": mask}


def image(edit: zipzi.Draft, number: int, name: str, path: Path) -> None:
    edit.apply(
        v.CommandCreateAsset(id=ident(number), name=name),
        v.CommandReplaceImage(id=ident(number), input=v.ImageInputFile(path=str(path))),
    )


def points(*coordinates: tuple[float, float]) -> tuple[v.Vec2, ...]:
    return tuple(v.Vec2(x=x, y=y) for x, y in coordinates)


def rectangle(edit: zipzi.Draft, number: int, name: str, asset: int,
              low: tuple[float, float], high: tuple[float, float]) -> tuple[v.Vec2, ...]:
    x0, y0 = low
    x1, y1 = high
    positions = points(low, (x1, y0), high, (x0, y1))
    geometry = v.MeshGeometry(
        vertex_ids=(0, 1, 2, 3), positions=positions,
        # v22 stores bottom-left UVs. Match its decoded, top-left UVs.
        uvs=points((0., 1.), (1., 1.), (1., 0.), (0., 0.)),
        triangles=((0, 1, 2), (0, 2, 3)),
    )
    edit.apply(v.CommandCreateMesh(spec=v.MeshCreateSpec(
        name=name, geometry=geometry, id=ident(number), texture_asset_id=ident(asset),
    )))
    return positions


def part(number: int, name: str) -> v.CommandCreatePart:
    return v.CommandCreatePart(value=v.Part(
        id=ident(number), runtime_id=ident(number), name=name,
        parent_id="", enabled=True, draw_order=0.,
    ))


def to_part(mesh: int, owner: int) -> v.CommandOrganization:
    return v.CommandOrganization(edit=v.OrganizationEditMove(
        ids=(ident(mesh),), destination=v.OrganizationCollectionPartMembers(part_id=ident(owner)),
    ))


def pixel_project(edit: zipzi.Draft, textures: dict[str, Path]) -> None:
    image(edit, 11, "padding", textures["padding"])
    image(edit, 12, "one pixel line", textures["line"])
    base = rectangle(edit, 21, "same name", 11, (20., 20.), (60., 60.))
    rectangle(edit, 22, "same name", 12, (62., 24.), (82., 44.))
    shifted = tuple(replace(point, x=point.x + 4.) for point in base)
    edit.apply(
        v.CommandCreateParameter(spec=v.ParameterCreateSpec(
            name="Shift", minimum=0., maximum=1., default_value=0., id=ident(31),
            runtime_id=ident(31), decimal_places=6,
        )),
        v.CommandCreateBinding(spec=v.MeshBindingCreateSpec(
            id=ident(41), mesh_id=ident(21),
            axes=(v.MeshBindingAxisSpec(parameter_id=ident(31), keys=(0., 1.)),),
            columns=v.MeshSamples(positions=(base, shifted), components=(None,) * 7),
        )),
    )


def hierarchy_project(edit: zipzi.Draft, textures: dict[str, Path]) -> None:
    image(edit, 13, "line", textures["line"])
    rectangle(edit, 23, "warped mesh", 13, (0., 0.), (1., 1.))
    left, right = (20 - 37) / 7.5, (60 - 37) / 7.5
    bottom, top = (62 - 60) / 7.5, (62 - 20) / 7.5
    lattice = points((left, top), (right, top), (left + .2, top * .45), (right - .2, top * .45))
    edit.apply(
        part(51, "head"),
        v.CommandCreateBone(part_id=v.PartId(value=ident(51)), bone=v.Bone(
            id=ident(61), runtime_id=ident(61), name="rotate", length=0.,
            inherit=v.Inherit.DIRECTION, part_visibility=True,
            setup=v.BoneLocal(x=37., y=62., rotation=25., scale_x=1., scale_y=1.,
                              shear_x=0., shear_y=0.),
        )),
        v.CommandScene(edit=v.SceneEditCreate(
            id=ident(62), name="compressed warp", part_id=ident(51), parent_id=ident(61),
            object=v.SceneCreateWarp(bounds=(left, bottom, right, top)),
        )),
        v.CommandSceneContent(edit=v.SceneContentEditResizeWarp(
            transform_id=ident(62), rows=1, columns=1, quad=True,
        )),
        v.CommandSceneContent(edit=v.SceneContentEditWarpPoints(
            transform_id=ident(62), clear_bezier=True,
            updates=tuple(v.WarpPointPatch(row=i // 2, column=i % 2, point=point)
                          for i, point in enumerate(lattice)),
        )),
        v.CommandScene(edit=v.SceneEditReparent(edit=v.ReparentEdit(
            sources=(ident(23),), parent_id=ident(62),
            strategy=v.ReparentStrategy.KEEP_LOCAL_DATA, tolerance=.001,
        ))),
        to_part(23, 51),
    )


def composition_project(edit: zipzi.Draft, textures: dict[str, Path]) -> None:
    image(edit, 14, "padding", textures["padding"])
    image(edit, 15, "mask", textures["mask"])
    edit.apply(part(52, "offscreen group"))
    for number, name, asset, low, high in (
        (24, "rear", 14, (20., 20.), (80., 80.)),
        (25, "mask source", 15, (25., 25.), (75., 75.)),
        (26, "masked target", 14, (30., 30.), (70., 70.)),
        (27, "front cover", 14, (40., 40.), (65., 65.)),
    ):
        rectangle(edit, number, name, asset, low, high)
    edit.apply(
        to_part(26, 52),
        v.CommandScene(edit=v.SceneEditCreate(
            id=ident(71), name="half-opacity layer", part_id=ident(52),
            object=v.SceneCreateOffscreen(),
        )),
        v.CommandSceneContent(edit=v.SceneContentEditInsertOffscreenKeyform(
            offscreen_id=ident(71), value=v.OffscreenKeyform(opacity=.5),
        )),
        v.CommandScene(edit=v.SceneEditPatch(
            id=ident(26), expected=v.SceneFieldValueMasks(value=()),
            value=v.SceneFieldValueMasks(value=(ident(25),)),
        )),
    )


PROJECTS = {
    "pixel-binding": (1, pixel_project),
    "rotated-warp": (2, hierarchy_project),
    "masked-offscreen": (3, composition_project),
}


def inspect(runtime: zipzi.Runtime, path: Path) -> list[dict]:
    session = runtime.sessions.create()
    with session.open(path) as job:
        receipt = job.wait()
        if receipt["kind"] != "opened" or receipt["diagnostics"]:
            raise RuntimeError(f"Invalid project {path}: {receipt}")
    if path.stem == "rotated-warp":
        address = v.ObjectAddress(kind=v.ObjectKind.BONE, id=ident(61))
        record = session.query(v.QueryObjects(addresses=(address,))).value["records"][0]
        bone = v.Bone.from_wire(record["value"]["bone"])
        if (bone.length, bone.inherit, bone.setup.x, bone.setup.y, bone.setup.rotation) != (
            0., v.Inherit.DIRECTION, 37., 62., 25.,
        ):
            raise RuntimeError(f"Unexpected pivot in {path}")
    values = tuple({ident(31): x} for x in (0., .5, 1.)) if path.stem == "pixel-binding" else ({},)
    with session.samples(v.SampleRequest(input=v.SampleInputParameters(values=values))) as job:
        job.wait()
        with job.blob() as blob:
            frames = json.loads(blob.read(0, blob.length))["frames"]
    session.close()
    if len(frames) != len(values):
        raise RuntimeError(f"Missing samples for {path}")
    return [frame["geometry"] for frame in frames]


def generate(output: Path, replace_projects: bool) -> None:
    historical = json.loads((ROOT / "manifest.json").read_text(encoding="utf-8"))
    for relative, expected in historical["files"].items():
        path = (ROOT / relative).resolve()
        if not path.is_relative_to(ROOT) or hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise RuntimeError(f"Fixture checksum mismatch: {relative}")

    projects = output / "projects"
    projects.mkdir(parents=True, exist_ok=True)
    if not replace_projects and any((projects / f"{name}.zipzi").exists() for name in PROJECTS):
        raise FileExistsError(f"Pass --replace to rebuild the scratch projects in {projects}")
    textures = make_textures(output / "textures")
    setup = replace(v.OperationCreateSession().setup, source_canvas=v.Canvas(
        width=100., height=100., origin=v.Vec2(x=37., y=62.), pixels_per_unit=7.5, flag=1,
    ))
    with zipzi.local() as runtime:
        for name, (number, build) in PROJECTS.items():
            baseline = inspect(runtime, ROOT / "projects" / f"{name}.zipzi")
            session = runtime.sessions.create(document_id=ident(number), setup=setup)
            with session.draft(name) as edit:
                build(edit, textures)
            path = projects / f"{name}.zipzi"
            if replace_projects:
                path.unlink(missing_ok=True)
            with session.save(path) as job:
                receipt = job.wait()
                if not receipt["published"] or not receipt["durable"] or receipt["warnings"]:
                    raise RuntimeError(f"Failed saving {path}: {receipt}")
            session.close()
            if inspect(runtime, path) != baseline:
                raise RuntimeError(f"Geometry differs from the released project: {name}")
            print(f"{name}: {len(baseline)} matching samples")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--replace", action="store_true", help="replace the three scratch projects")
    mode.add_argument("--verify", action="store_true", help="compare in a temporary directory")
    options = parser.parse_args()
    if options.verify:
        with tempfile.TemporaryDirectory() as directory:
            generate(Path(directory).resolve(), False)
    else:
        generate(OUTPUT, options.replace)
        print(f"Current-format copies: {OUTPUT}")


if __name__ == "__main__":
    main()
