"""Executable v4 workflows, usable with either Local or Connected Sessions.

Run: python -m zipzi.docs.recipes /absolute/path/new.zipzi
Import individual functions to work with an explicitly selected Editor session.
The CLI creates a new Local document and saves a parameter plus a textured mesh.
"""

from collections.abc import Callable, Generator, Mapping
from dataclasses import replace
from functools import partial
import json
import math
import os
from pathlib import Path
import struct
import sys
import time
from typing import Any, Literal
from unicodedata import normalize
from uuid import uuid4

import zipzi
from zipzi import results as r
from zipzi import values as v
from zipzi._kernel import _run_steps

CHUNK = 1 << 20


class _BorrowedSession(zipzi.Session):
    def detach(self) -> None:
        """The caller who attached this Runtime to the session owns its lifetime."""


def _same_directory_entry(path: Path, target: Path) -> bool:
    if not path.parent.samefile(target.parent):
        return False
    if path.name == target.name:
        return True
    # On a case- or normalization-insensitive volume, alternate spellings of
    # one directory entry resolve to the same hard link. Distinct entries on
    # a sensitive volume may share both an inode and a folded spelling.
    def spelling(name: str) -> str:
        return normalize("NFD", name.casefold())

    key = spelling(target.name)
    return spelling(path.name) == key and sum(
        spelling(name) == key for name in os.listdir(target.parent)
    ) == 1


def _matching_session(rows: tuple[r.SessionOverview, ...], target: Path) -> r.SessionOverview | None:
    paths = [(row, Path(row["path"])) for row in rows if row["path"] is not None]
    matches = [row for row, path in paths if str(path) == str(target)]
    if not matches:
        try:
            target_stat = target.stat()
        except FileNotFoundError:
            return None
        # The host opens hard links as separate documents. Only a single-link
        # file can be matched by identity alone (e.g. a case or volume alias).
        for row, path in paths:
            try:
                if os.path.samestat(path.stat(), target_stat) and (
                    target_stat.st_nlink == 1
                    or _same_directory_entry(path, target)
                ):
                    matches.append(row)
            except OSError:
                continue
    if len(matches) > 1:
        raise ValueError(f"Multiple resident sessions match {target}; attach by session ID")
    return matches[0] if matches else None


def _find_open_session(runtime: zipzi.Runtime, target: Path) -> Generator[
    Callable[[], Any], Any, zipzi.Session | None
]:
    rows = yield runtime.sessions.list
    match = _matching_session(rows, target)
    if match is None:
        return None
    session: zipzi.Session = _BorrowedSession(runtime, match["session"])
    try:
        try:
            info = yield session.info
        except zipzi.SdkFailure as error:
            if error.code != "NOT_OWNER":
                raise
            session = yield partial(runtime.sessions.attach, match["session"])
            info = yield session.info
    except zipzi.SdkFailure as error:
        if error.code == "SESSION_NOT_FOUND":
            return None
        raise
    if info["path"] == match["path"]:
        return session
    # Another client replaced the document between listing and attaching.
    yield session.detach
    return None


def open_or_attach(
    runtime: zipzi.Runtime,
    path: Path,
    *,
    timeout: float = 30.0,
) -> tuple[zipzi.Session, bool]:
    """Attach an already open Session for path, or open it in a new background Session.

    Returns (session, created). If this Runtime already owns the attachment,
    the returned Session borrows it and detach() leaves the owner's drafts and
    jobs active. Recover a lost reply with zipzi.recover_call(error) to finish
    opening or cleaning up the temporary session.
    """
    if not path.is_absolute():
        raise ValueError("Project path must be absolute on the host")
    if not math.isfinite(timeout) or timeout < 0:
        raise ValueError("Invalid timeout")
    target = path.resolve()

    def steps() -> Generator[Callable[[], Any], Any, tuple[zipzi.Session, bool]]:
        attached = yield from _find_open_session(runtime, target)
        if attached is not None:
            return attached, False
        session: zipzi.Session = yield runtime.sessions.create
        try:
            job = yield partial(session.open, target)
            try:
                deadline = time.monotonic() + timeout
                while not job._resolved:
                    yield partial(job.wait, timeout=max(0., deadline - time.monotonic()))
            finally:
                if not isinstance(sys.exception(), GeneratorExit):
                    yield job.close
        except GeneratorExit:
            raise
        except BaseException as error:
            yield partial(session.close, discard_modified=True)
            if isinstance(error, zipzi.SdkFailure) and error.code == "PROJECT_BUSY":
                attached = yield from _find_open_session(runtime, target)
                if attached is not None:
                    return attached, False
            raise
        return session, True

    return _run_steps(steps())


def create_mesh_under(session: zipzi.Session, under: v.ObjectAddress, name: str,
                      geometry: v.MeshGeometry) -> str:
    """Create a Mesh under a Part, Bone or Slot and return its published identity.

    Read session.query(v.QueryMeshPlacement(mesh=mesh_id)).value to inspect the
    resulting Part, space parent and Slot. Positions are local to the new parent.
    """
    with session.draft("Create mesh") as draft:
        result, = draft.apply(v.CommandCreateMeshUnder(
            under=under, spec=v.MeshCreateSpec(name=name, geometry=geometry),
        ))
        mesh = result["created"]
        assert isinstance(mesh, str)
    return mesh


def read_all(blob: zipzi.Blob) -> bytes:
    """Read owned bulk data without exceeding the per-call transfer bound."""
    chunks: list[bytes] = []
    offset = 0
    while offset < blob.length:
        chunk = blob.read(offset, min(CHUNK, blob.length - offset))
        if not chunk:
            raise ValueError("Unexpected end of Blob")
        chunks.append(chunk)
        offset += len(chunk)
    return b"".join(chunks)


def export_psd_with_model_sampling(session: zipzi.Session, destination: Path) -> Mapping[str, Any]:
    """Export PSD cutouts using the Cubism player's texture addressing at layer edges."""
    version = session.version
    source = v.QuerySourcePublished(value=version)
    with session.draft("Use model sampling for PSD export", expected=version) as draft:
        offset = 0
        while True:
            page = session.query(v.QueryCollection(kind=v.ObjectKind.MESH, offset=offset, limit=16),
                                 source=source)
            edits = [v.CommandPutMesh(value=replace(mesh, texture_repeat=None))
                     for mesh in page.records(v.Mesh) if mesh.texture_repeat is False]
            if edits:
                draft.apply(*edits)
            next_offset = page.value["next_offset"]
            if next_offset is None:
                break
            offset = next_offset

        with session.export(destination, v.ExportFormat.RUNTIME, source=v.QuerySourceDraft(value=draft.source)) as job:
            result = job.wait()
        draft.cancel()
    return result


def psd_layer_remesh(
    session: zipzi.Session, mesh_id: str, *, source: v.QuerySource, settings: Mapping[str, object],
    stage: Literal["edges", "interior", "full"] = "full",
) -> v.CommandRemesh:
    """Build a remesh candidate for a PSD layer with its own texture.

    Read the mesh and pixels at one source. The remesh command samples its UVs
    against the source triangles to recover authored positions and dependencies.
    The interior stage retains all existing vertex IDs, including animated or
    Glue endpoints. Preview or apply the result to a Draft based on the same source.
    """
    address = v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id)
    mesh, = session.query(v.QueryObjects(addresses=(address,)), source=source).records(v.Mesh)
    if not isinstance(mesh.texture_asset_id, v.SceneReferenceResolved):
        raise ValueError("The PSD layer needs a resolved texture")
    with session.image_blob(mesh.texture_asset_id.object_id, source=source) as pixels:
        width, height = pixels.info["width"], pixels.info["height"]
        alpha = b"" if stage == "interior" else read_all(pixels)[3::4]
    if stage == "interior":
        contour = v.MeshGeometry(
            vertex_ids=mesh.vertex_ids, triangles=mesh.triangles, meshing=mesh.meshing, uvs=mesh.uvs,
            positions=tuple(v.Vec2(x=uv.x * width, y=uv.y * height) for uv in mesh.uvs),
        )
        filled = session.runtime.generate_mesh(width, height, stage=stage, geometry=contour, settings=settings)
        return v.CommandRemesh(mesh=mesh_id, geometry=filled)
    geometry = session.runtime.generate_mesh(
        width, height, alpha=alpha, stage=stage, settings={**settings, "clip_to_image": True}
    )
    # Generated IDs start at zero in the detached geometry. Allocate a fresh
    # range for this full replacement, including boundary and constraint IDs.
    start = max(mesh.vertex_ids, default=-1) + 1

    def ids(vertices: tuple[int, ...]) -> tuple[int, ...]:
        return tuple(start + i for i in vertices)

    meshing = geometry.meshing
    if meshing is not None:
        meshing = replace(
            meshing,
            boundary=ids(meshing.boundary),
            constraints=tuple(replace(edge, endpoints=ids(edge.endpoints)) for edge in meshing.constraints),
        )
    fresh = replace(
        geometry, vertex_ids=ids(geometry.vertex_ids),
        triangles=tuple(ids(face) for face in geometry.triangles), meshing=meshing,
    )
    return v.CommandRemesh(mesh=mesh_id, geometry=fresh)


def create_scene(session: zipzi.Session) -> tuple[str, str, str]:
    """Create one parameter and a textured triangle in one undo step; return IDs."""
    parameter, mesh, asset = (str(uuid4()) for _ in range(3))
    points = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
    geometry = v.MeshGeometry(
        vertex_ids=(0, 1, 2),
        positions=points,
        uvs=points,
        triangles=((0, 1, 2),),
    )
    with session.runtime.blob(4) as upload:
        upload.append(0, bytes((255, 0, 0, 255)))  # one red RGBA pixel
        upload.seal()
        with session.draft("Create Angle and triangle") as draft:
            draft.apply(
                v.CommandCreateParameter(
                    spec=v.ParameterCreateSpec(
                        id=parameter,
                        name="Angle",
                        minimum=-30,
                        maximum=30,
                        default_value=0,
                    )
                ),
                v.CommandCreateAsset(id=asset, name="Red pixel"),
                v.CommandCreateMesh(
                    spec=v.MeshCreateSpec(
                        id=mesh,
                        name="Triangle",
                        geometry=geometry,
                        texture_asset_id=asset,
                    )
                ),
            )
            draft.replace_image_blob(asset, upload, width=1, height=1)
    return parameter, mesh, asset


def list_parameters(
    session: zipzi.Session, *, page_size: int = 128
) -> tuple[v.Parameter, ...]:
    """Read every page at one exact source; STALE_SOURCE requires a fresh read."""
    source = session.source
    offset = 0
    parameters: list[v.Parameter] = []
    while True:
        page = session.query(
            v.QueryCollection(
                kind=v.ObjectKind.PARAMETER, offset=offset, limit=page_size
            ),
            source=source,
        )
        parameters.extend(page.records(v.Parameter))
        next_offset = page.value["next_offset"]
        if next_offset is None:
            return tuple(parameters)
        offset = next_offset


def rename_parameter(
    session: zipzi.Session, parameter_id: str, name: str
) -> v.Parameter:
    """Read, rename and verify an explicit ID; refuse concurrent publication."""
    selection = v.QueryObjects(
        addresses=(v.ObjectAddress(kind=v.ObjectKind.PARAMETER, id=parameter_id),)
    )
    before = session.query(selection)
    source = before.source
    assert isinstance(source, v.QuerySourcePublished)
    with session.draft("Rename parameter", expected=source.value) as draft:
        draft.apply(v.CommandRename(target=selection.addresses[0], name=name))
        (parameter,) = draft.query(selection).records(v.Parameter)
        assert parameter.name == name
        receipt = draft.publish()
    published = v.QuerySourcePublished(value=v.Version.from_wire(receipt["version"]))
    (parameter,) = session.query(selection, source=published).records(v.Parameter)
    return parameter


def create_linear_motion(session: zipzi.Session, parameter_id: str) -> str:
    """Create a one-second -20..20 parameter sweep; return its clip ID.

    parameter_id must be an existing parameter whose range includes -20..20.
    Clip and track fades are zero so the curve is visible without blending.
    """
    clip_id, track_id, first_key, last_key = (str(uuid4()) for _ in range(4))
    track = v.MotionTrack(
        id=track_id,
        target=v.MotionTrackTargetParameter(parameter_id=parameter_id),
        initial=v.MotionKey(id=first_key, time=0, value=-20),
        segments=(
            v.MotionSegment(end=v.MotionKey(id=last_key, time=1, value=20),
                            curve=v.MotionCurveLinear(), frame_step=v.MotionFrameStepOff()),
        ),
        fade_in=0,
        fade_out=0,
        extensions={},
    )
    clip = v.MotionClip(
        id=clip_id,
        name="Angle sweep",
        duration=1,
        fps=30,
        looping=False,
        restricted_beziers=False,
        fade_in=0,
        fade_out=0,
        track_order=(),
        tracks=(track,),
        events=(),
        extensions={},
        meta_extensions={},
    )
    with session.draft("Create parameter motion") as draft:
        draft.apply(v.CommandCreateMotion(value=clip))
    return clip_id


def sample_animation(
    session: zipzi.Session,
    times: tuple[float, ...],
    *,
    motions: tuple[tuple[str, float], ...] = (),
) -> Mapping[str, Any]:
    """Sample at seconds; motions contains (clip ID, activation time in seconds).

    To schedule activation at the timeline origin, pass ((clip_id, 0.0),).
    Empty motions samples the rest pose. Preview playback activates on a
    canonical update tick; use animation.motion_positions[].local_time when
    comparing the sampled value with a clip curve.
    """
    source = session.source
    request = v.SampleRequest(
        input=v.SampleInputAnimation(times=times, motions=motions)
    )
    with session.samples(request, source=source) as job:
        job.wait(timeout=30)
        with job.blob() as blob:
            result = json.loads(read_all(blob))
    assert result["source"] == source.to_wire()
    return result


def observation_packets(payload: bytes) -> tuple[tuple[Mapping[str, Any], bytes], ...]:
    """Decode observation headers and PNGs; reject incomplete or trailing packets."""
    packets: list[tuple[Mapping[str, Any], bytes]] = []
    offset = 0
    while offset < len(payload):
        if len(payload) - offset < 4:
            raise ValueError("Incomplete observation header length")
        (header_length,) = struct.unpack_from(">I", payload, offset)
        offset += 4
        end = offset + header_length
        if end > len(payload):
            raise ValueError("Incomplete observation header")
        header = json.loads(payload[offset:end])
        size = header["png_bytes"]
        if type(size) is not int or size < 0 or end + size > len(payload):
            raise ValueError("Invalid observation PNG length")
        packets.append((header, payload[end : end + size]))
        offset = end + size
    return tuple(packets)


def observe(session: zipzi.Session) -> tuple[tuple[Mapping[str, Any], bytes], ...]:
    """Render a 64-pixel view and return complete headers and PNG bytes."""
    if "gpu_observation" not in session.runtime.capabilities():
        raise ValueError("This host does not provide GPU observation")
    view = v.ObservationView(width=64, height=64, roi=(-1.0, -1.0, 2.0, 2.0))
    with session.observe(v.SampleInputParameters(values=({},)), view) as job:
        job.wait(timeout=30)
        with job.blob() as blob:
            return observation_packets(read_all(blob))


def create_project(destination: Path) -> None:
    """Create, verify and save a Local scene; print durability warnings."""
    with zipzi.local() as runtime:
        session = runtime.sessions.create()
        parameter, mesh, asset = create_scene(session)
        assert list_parameters(session)[0].id == parameter
        with session.image_blob(asset) as pixels:
            assert read_all(pixels) == bytes((255, 0, 0, 255))
        with session.save(destination) as job:
            receipt = job.wait()
        if not receipt["published"]:
            raise RuntimeError("Project destination was not published")
        print(
            receipt["path"],
            "durable:",
            receipt["durable"],
            "warnings:",
            receipt["warnings"],
        )
        print("parameter:", parameter, "mesh:", mesh)


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "destination", type=Path, help="Path for the new native project"
    )
    args = parser.parse_args()
    create_project(args.destination.absolute())
