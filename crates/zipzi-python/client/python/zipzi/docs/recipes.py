"""Python authoring recipes for Local and Connected sessions.

Open an existing document with open_or_attach. Build textured geometry with
create_scene or adapt a PSD layer with psd_layer_remesh (docs/guide.md).
For rig setup, skin switching and binding, see docs/rig.md and docs/skinning.md.
For image animation use inspect_sequences and docs/frame-animation.md.

For a bone animation, edit_bone_bezier changes one outgoing key interval in a
Draft. sample_clip_frames reads the solved pose on the authored frame grid.
render_clip delivers that clip as PNG frames or an MP4 (docs/animation.md).
sample_animation samples combined preview playback in seconds.

Run python -m zipzi.docs.recipes /absolute/path/new.zipzi to save a small
textured scene in a new Local project.
"""

from collections.abc import Callable, Generator, Mapping
from dataclasses import replace
from functools import partial
import json
import math
import os
from pathlib import Path
import sys
import time
from typing import Any, Literal
from unicodedata import normalize
from uuid import uuid4

import zipzi
from zipzi import results as r
from zipzi import values as v
from zipzi._kernel import _run_steps

from zipzi._kernel import _BLOB_CHUNK_BYTES as CHUNK
from zipzi._bulk import observation_packets as observation_packets, read_all as read_all


def _wait_steps[T](job: zipzi.Job[T], timeout: float | None = None) -> Generator[Callable[[], Any], Any, T]:
    deadline = None if timeout is None else time.monotonic() + timeout
    # Recovery of a poll can observe running work. Keep the original deadline.
    while not job._resolved:
        remaining = None if deadline is None else max(0., deadline - time.monotonic())
        yield partial(job.wait, timeout=remaining)
    return job.wait()  # The terminal result is cached on the Job.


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
                yield from _wait_steps(job, timeout)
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


def rectangle_grid_geometry(
    bounds: tuple[float, float, float, float],
    *,
    columns: int = 1,
    rows: int = 1,
) -> v.MeshGeometry:
    """Build a subdivided quad grid in Zipzi's native Y-down UV convention.

    bounds is (min_x, min_y, max_x, max_y) in authoring space. UVs follow Zipzi's
    Y-down convention: u=0 at min_x to u=1 at max_x, and v=1 at min_y (bottom) to
    v=0 at max_y (top).
    """
    x0, y0, x1, y1 = bounds
    if any(type(n) is not int or n < 1 for n in (columns, rows)):
        raise ValueError("columns and rows must be positive integers")
    if (columns + 1) * (rows + 1) > 65_536:
        raise ValueError("grid cannot exceed 65536 vertices")
    if not all(math.isfinite(val) for val in bounds) or x1 <= x0 or y1 <= y0:
        raise ValueError("bounds must be finite (min_x, min_y, max_x, max_y) with max > min")
    vertex_ids: list[int] = []
    positions: list[v.Vec2] = []
    uvs: list[v.Vec2] = []
    triangles: list[tuple[int, int, int]] = []
    stride = columns + 1
    for row in range(rows + 1):
        vf = row / rows
        y = y0 + vf * (y1 - y0)
        for col in range(columns + 1):
            uf = col / columns
            x = x0 + uf * (x1 - x0)
            vertex_ids.append(row * stride + col)
            positions.append(v.Vec2(x=x, y=y))
            uvs.append(v.Vec2(x=uf, y=1.0 - vf))
    for row in range(rows):
        for col in range(columns):
            a = row * stride + col
            b = a + 1
            c = a + stride + 1
            d = a + stride
            triangles.append((a, b, c))
            triangles.append((a, c, d))
    if columns == rows == 1:
        # CommandRectangleGrid expects corners in perimeter order, starting at bottom left.
        positions[2], positions[3] = positions[3], positions[2]
        uvs[2], uvs[3] = uvs[3], uvs[2]
        triangles = [(0, 1, 2), (0, 2, 3)]
    return v.MeshGeometry(
        vertex_ids=tuple(vertex_ids),
        positions=tuple(positions),
        uvs=tuple(uvs),
        triangles=tuple(triangles),
    )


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


def _psd_layer_source(
    session: zipzi.Session, mesh_id: str, source: v.QuerySource,
) -> Generator[Callable[[], Any], Any, tuple[str, int | None]]:
    page: zipzi.Snapshot[r.MeshRemeshSource] = yield partial(
        session.query, v.QueryMeshRemeshSource(mesh=mesh_id), source=source,
    )
    asset_id = page.value["asset_id"]
    if asset_id is None:
        raise ValueError("The PSD layer needs a resolved texture")
    return asset_id, page.value["next_vertex_id"]


def psd_layer_remesh(
    session: zipzi.Session, mesh_id: str, *, source: v.QuerySource, settings: Mapping[str, object],
    stage: Literal["edges", "interior", "full"] = "full",
    extend_outline: bool = False,
    preset: Literal["soft_alpha"] | None = None,
    spine_compatible: bool = False,
) -> v.CommandRemesh:
    """Build a remesh candidate for a PSD layer with its own texture.

    Read the mesh and pixels at one source. The remesh command samples its UVs
    against the source triangles to recover authored positions and dependencies.
    The interior stage retains all existing vertex IDs, including animated or
    Glue endpoints. Set extend_outline=True to extrapolate beyond the previous
    UV boundary. With spine_compatible=True, edges and full cover enclosed
    alpha holes without modifying the texture. Separate islands are allowed.
    Interior preserves the existing contours and rejects holes in this mode.
    Preview or apply the result to a Draft based on the same source.
    """
    if spine_compatible:
        settings = {**settings, "spine_compatible": True}

    def steps() -> Generator[Callable[[], Any], Any, v.CommandRemesh]:
        asset_id, start = yield from _psd_layer_source(session, mesh_id, source)
        pixels: zipzi.Blob = yield partial(session.image_blob, asset_id, source=source)
        try:
            width, height = pixels.info["width"], pixels.info["height"]
            alpha = b"" if stage == "interior" else (yield partial(read_all, pixels))[3::4]
        finally:
            if not isinstance(sys.exception(), GeneratorExit):
                yield pixels.close
        if stage == "interior":
            address = v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id)
            page = yield partial(session.query, v.QueryObjects(addresses=(address,)), source=source)
            mesh, = page.records(v.Mesh)
            contour = v.MeshGeometry(
                vertex_ids=mesh.vertex_ids, triangles=mesh.triangles, meshing=mesh.meshing, uvs=mesh.uvs,
                positions=tuple(v.Vec2(x=uv.x * width, y=(1.0 - uv.y) * height) for uv in mesh.uvs),
            )
            filled = yield partial(session.runtime.generate_mesh, width, height, stage=stage,
                                   geometry=contour, settings=settings)
            return v.CommandRemesh(mesh=mesh_id, geometry=filled)
        geometry = yield partial(
            session.runtime.generate_mesh, width, height, alpha=alpha, stage=stage, preset=preset,
            settings={**settings, "clip_to_image": True},
        )
        return _fresh_remesh(mesh_id, start, geometry, extend_outline)

    return _run_steps(steps())


def _fresh_remesh(
    mesh_id: str, start: int | None, geometry: v.MeshGeometry, extend_outline: bool,
) -> v.CommandRemesh:
    if start is None or start + max(geometry.vertex_ids, default=0) > 0xFFFF_FFFF:
        raise ValueError("Vertex ID space exhausted")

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
    return v.CommandRemesh(mesh=mesh_id, geometry=fresh, extend_outline=extend_outline)


def outpaint_psd_layer(
    session: zipzi.Session, draft: zipzi.Draft, mesh_id: str, rgba: bytes, *,
    margins: tuple[int, int, int, int], settings: Mapping[str, object],
) -> None:
    """Pad a dedicated texture, install top-down RGBA, and extend mesh binding in one Draft.

    Margins are left, top, right, bottom, in pixels. Place the original image
    at (left, top) inside the replacement to preserve its model coordinates.
    Recover a lost reply with zipzi.recover_call inside the owning Draft to
    finish the recipe. If replacement fails after remeshing, the Draft ends.
    """
    if draft.session.runtime is not session.runtime or draft.session.id != session.id:
        raise ValueError("Use the session that owns the Draft")
    if len(margins) != 4 or any(margin < 0 for margin in margins) or not any(margins):
        raise ValueError("Provide four nonnegative margins with at least one positive margin")

    def steps() -> Generator[Callable[[], Any], Any, None]:
        source = v.QuerySourceDraft(value=draft.source)
        asset_id, start = yield from _psd_layer_source(session, mesh_id, source)
        left, top, right, bottom = margins
        original: zipzi.Blob = yield partial(session.image_blob, asset_id, source=source)
        try:
            width = original.info["width"] + left + right
            height = original.info["height"] + top + bottom
        finally:
            if not isinstance(sys.exception(), GeneratorExit):
                yield original.close
        if len(rgba) != width * height * 4:
            raise ValueError(f"Expected {width} × {height} RGBA pixels after padding")
        geometry = yield partial(session.runtime.generate_mesh, width, height, alpha=rgba[3::4],
                                 settings={**settings, "clip_to_image": True})
        remesh = _fresh_remesh(mesh_id, start, geometry, True)
        upload: zipzi.Blob = yield partial(session.runtime.blob, len(rgba))
        try:
            for offset in range(0, len(rgba), CHUNK):
                yield partial(upload.append, offset, rgba[offset:offset + CHUNK])
            yield upload.seal
            if draft.source != source.value:
                raise ValueError("The Draft changed while preparing the outpaint")
            yield partial(draft.apply, v.CommandPadMeshTexture(mesh=mesh_id, margins=margins), remesh)
            try:
                yield partial(draft.replace_image_blob, asset_id, upload, width=width, height=height)
            except Exception:
                # A rejected replacement can leave the padded candidate ready.
                yield draft.cancel
                raise
        finally:
            if not isinstance(sys.exception(), GeneratorExit):
                yield upload.close

    _run_steps(steps())


def world_delta_to_local(
    delta: tuple[float, float], parent_world: Mapping[str, Any] | None,
) -> tuple[float, float]:
    """Convert a model-space displacement to the sampled parent's local axes.

    Pass a sampled parent's world record, or None for model-space parentage.
    The affine inverse accounts for rotation, scale, shear and reflection.
    """
    if parent_world is None:
        return delta
    dx, dy = delta
    a, c = parent_world["x_axis"]
    b, d = parent_world["y_axis"]
    determinant = a * d - b * c
    if not math.isfinite(determinant) or determinant == 0:
        raise ValueError("The sampled parent axes are singular")
    return (d * dx - b * dy) / determinant, (a * dy - c * dx) / determinant


def create_scene(session: zipzi.Session) -> tuple[str, str, str]:
    """Create one parameter and a textured triangle in one undo step; return IDs."""
    parameter, mesh, asset = (str(uuid4()) for _ in range(3))
    points = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
    geometry = v.MeshGeometry(
        vertex_ids=(0, 1, 2),
        positions=points,
        uvs=tuple(v.Vec2(x=p.x, y=1.0 - p.y) for p in points),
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


def inspect_switches(model: zipzi.animation.Model) -> tuple[tuple[str, str, str, float, zipzi.animation.SlotPose], ...]:
    """List direct slot switches. Check inspect_sequences separately for image changes."""
    rows: list[tuple[str, str, str, float, zipzi.animation.SlotPose]] = []
    slots = model.slots
    for motion in model.describe().motions:
        for track in motion.tracks.filter(kind=v.MotionTrackKind.ATTACHMENT):
            if track.target_id is None:
                raise ValueError(f"Missing slot for attachment track {track.id}")
            slot = slots.by_id(track.target_id)
            times = tuple(k.frame for k in track.keys)
            if times:
                for frame in motion.at(times).sample(slots=[slot], parameters=()):
                    rows.append((motion.id, track.id, slot.id, frame.stamp.frame, frame.slots[slot.id]))
    return tuple(rows)


def inspect_sequences(
    model: zipzi.animation.Model,
) -> tuple[tuple[zipzi.animation.Motion, zipzi.animation.Track, zipzi.animation.Mesh], ...]:
    """Find direct image tracks and their source meshes without fetching geometry.

    Inspect motion.calls and model.applications separately for reused outputs.
    """
    meshes = model.meshes
    rows: list[tuple[zipzi.animation.Motion, zipzi.animation.Track, zipzi.animation.Mesh]] = []
    for motion in model.motions:
        for track in motion.tracks.filter(kind=v.MotionTrackKind.SEQUENCE):
            if track.target_id is None:
                raise ValueError(f"Missing mesh for sequence track {track.id}")
            rows.append((motion, track, meshes.by_id(track.target_id)))
    return tuple(rows)


def compare_motion(before: zipzi.animation.Motion, after: zipzi.animation.Motion,
                   frames: tuple[float, ...]) -> zipzi.animation.Difference | None:
    """Compare pose data including sequence states on hosts that return them.

    Includes unselected sequence members. Compare rendered pixels separately
    for UV edits or changes to image content under the same asset ID.
    """
    left = before.at(frames).sample(bones=None, drawables=True)
    right = after.at(frames).sample(bones=None, drawables=True)
    for a, b in zip(left, right, strict=True):
        fields = ["bones", "slots", "drawables"]
        if a.sequences or b.sequences:
            fields.append("sequences")
        if difference := a.compare(b, fields=fields):
            return difference
    return None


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
    track = v.TrackData(
        id=track_id,
        binding=v.TrackBindingProperty(
            key=v.PropertyKeyParameter(parameter=parameter_id),
            contribution=v.Contribution.ABSOLUTE,
        ),
        content=v.TrackContentNumeric(
            before_first=v.BeforeFirst.EVALUATE,
            initial=v.MotionKey(id=first_key, time=0, value=-20),
            segments=(
                v.MotionSegment(end=v.MotionKey(id=last_key, time=1, value=20),
                                curve=v.MotionCurveLinear(), frame_step=v.MotionFrameStepOff()),
            ),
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


def edit_bone_bezier(
    draft: zipzi.Draft, clip_id: str, bone_id: str, channel: v.BoneChannel, *,
    start_time: float, handle: v.MotionBezierHandle, point: v.MotionPoint,
) -> None:
    """Set one control on the interval starting at an authored key in clip-local seconds.

    point.value is the channel contribution in bone-local units. The Draft owns
    the edit. An unsupported interval leaves the Draft ready. If the host
    rejects the control point while applying the batch, the Draft ends.
    Check draft.state before continuing after a failure.
    """
    def steps() -> Generator[Callable[[], Any], Any, None]:
        source = v.QuerySourceDraft(value=draft.source)
        query = partial(draft.session.query, source=source)
        wanted_channel = v.ChannelBone(value=channel)
        track_ids: list[str] = []
        offset = 0
        while True:
            tracks = v.QueryMotionTracks(clip=clip_id, kind=v.MotionTrackKind.NUMERIC, offset=offset, limit=64)
            page: zipzi.Snapshot[r.Collection] = yield partial(query, tracks)
            track_ids.extend(
                track.id for track in page.records(v.MotionTrackSummary)
                if track.target_id == bone_id and track.channel == wanted_channel
            )
            next_offset = page.value["next_offset"]
            if next_offset is None:
                break
            offset = next_offset
        if len(track_ids) != 1:
            raise ValueError(f"Expected one {channel.value} track for bone {bone_id}, found {len(track_ids)}")
        track, = track_ids
        key_query = v.QueryMotionKeys(clip=clip_id, track=track, start=start_time, end=start_time, offset=0, limit=2)
        page = yield partial(query, key_query)
        keys = page.records(v.MotionKey)
        if len(keys) != 1:
            raise ValueError(f"Expected one authored key at {start_time} seconds on track {track}")
        start = v.MotionKeyRef(track_id=track, key_id=keys[0].id)
        kind = v.MotionInterpolation.BEZIER
        action = v.MotionIntervalActionInterpolation(kind=kind)
        result = yield partial(query, v.QueryMotionIntervals(clip=clip_id, keys=(start,), action=action))
        report = v.MotionIntervalReport.from_wire(result.value)
        interval, = report.intervals
        error = report.batch_error or interval.error
        if error is not None:
            raise zipzi.SdkFailure(error.code, error.message)
        if interval.end is None:
            raise ValueError("The selected key has no outgoing interval")
        if source.value != draft.source:
            raise ValueError("The Draft changed while locating the interval")
        end = v.MotionKeyRef(track_id=track, key_id=interval.end)
        interpolation = v.MotionCurveEditInterpolation(keys=(start,), kind=kind)
        control = v.MotionCurveEditBezierHandle(end=end, handle=handle, point=point)
        yield partial(draft.apply, v.CommandMotionCurve(clip=clip_id, edit=interpolation),
                      v.CommandMotionCurve(clip=clip_id, edit=control))

    _run_steps(steps())


def _sample(session: zipzi.Session, request: v.SampleRequest, source: v.QuerySource | None) -> Mapping[str, Any]:
    def steps() -> Generator[Callable[[], Any], Any, Mapping[str, Any]]:
        selected = source
        if selected is None:
            info = yield session.info
            selected = v.QuerySourcePublished(value=v.Version.from_wire(info["version"]))
        job: zipzi.Job[Mapping[str, Any]] = yield partial(session.samples, request, source=selected)
        try:
            yield from _wait_steps(job, timeout=30)
            blob: zipzi.Blob = yield job.blob
            try:
                payload = yield partial(read_all, blob)
            finally:
                if not isinstance(sys.exception(), GeneratorExit):
                    yield blob.close
        finally:
            if not isinstance(sys.exception(), GeneratorExit):
                yield job.close
        result = json.loads(payload)
        if result["source"] != selected.to_wire():
            raise ValueError("Sample result belongs to a different source")
        return result

    return _run_steps(steps())


def sample_parameters(
    session: zipzi.Session, values: tuple[Mapping[str, float], ...], *,
    source: v.QuerySource | None = None,
) -> Mapping[str, Any]:
    """Solve Character inputs by parameter ID without starting a motion player."""
    request = v.SampleRequest(input=v.SampleInputParameters(values=values))
    return _sample(session, request, source)


def sample_clip_frames(
    session: zipzi.Session, clip_id: str, frames: tuple[float, ...], *,
    bones: v.BoneSelection | None = None, skin_weights: v.SampleSkinWeights | None = None,
    source: v.QuerySource | None = None,
) -> Mapping[str, Any]:
    """Seek directly to authored frames, including subframes, and read the selected pose data."""
    pose = v.SampleInputClip(clip=clip_id, times=frames, unit=v.MotionTimeUnit.FRAMES)
    return _sample(session, v.SampleRequest(input=pose, bones=bones, skin_weights=skin_weights), source)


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
    request = v.SampleRequest(
        input=v.SampleInputAnimation(times=times, motions=motions)
    )
    return _sample(session, request, None)


def render_clip(
    session: zipzi.Session, clip_id: str, destination: Path, settings: v.RenderSettings,
    output: v.RenderOutputFrames | v.RenderOutputMovie, *, source: v.QuerySource, overwrite: bool = False,
    timeout: float | None = None,
) -> v.RenderReceipt:
    """Plan and publish a clip at a frozen source. timeout bounds each Job wait in seconds.

    On timeout the recipe closes its Job, requesting cancellation of unfinished
    work. Cleanup can take additional time. A completed publication persists.
    """
    if not destination.is_absolute():
        raise ValueError("Render destination must be absolute on the host")
    if timeout is not None and (not math.isfinite(timeout) or timeout < 0):
        raise ValueError("Invalid timeout")
    scene = v.RenderSceneClip(clip=clip_id)

    def finish[T](job: zipzi.Job[T]) -> Generator[Callable[[], Any], Any, T]:
        try:
            return (yield from _wait_steps(job, timeout))
        finally:
            if not isinstance(sys.exception(), GeneratorExit):
                yield job.close

    def steps() -> Generator[Callable[[], Any], Any, v.RenderReceipt]:
        planning: zipzi.Job[v.RenderPlan] = yield partial(session.plan_render, scene, settings, output, source=source)
        plan = yield from finish(planning)
        if not plan.supported:
            issues = ", ".join(f"{issue.code} ({issue.message})" for issue in plan.issues if issue.blocking)
            raise ValueError(f"Unsupported render plan: {issues}")
        job: zipzi.Job[v.RenderReceipt]
        if isinstance(output, v.RenderOutputMovie):
            job = yield partial(session.render_movie, destination, scene, settings, output,
                                source=source, overwrite=overwrite)
        else:
            job = yield partial(session.render_frames, destination, scene, settings, output,
                                source=source, overwrite=overwrite)
        return (yield from finish(job))

    return _run_steps(steps())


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
