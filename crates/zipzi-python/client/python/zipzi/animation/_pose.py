"""Stateless Clip samples and comparisons. Keep jobs alive through lost replies."""

from __future__ import annotations
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass, fields, is_dataclass, replace
from math import isfinite
import json
import sys
from types import MappingProxyType
from typing import Any, cast
from .. import values as v
from .._bulk import read_all, observation_packets
from .._errors import SdkFailure
from .._kernel import Job, Blob, WireMap
from .._value_codec import _freeze
from ._model import (
    Occurrence,
    Track,
    Motion,
    Bone,
    Parameter,
    Slot,
    Mesh,
    Ref,
    Steps,
    seconds,
    steps,
)


@dataclass(frozen=True)
class Stamp:
    source: v.QuerySource
    motion_id: str
    index: int
    frame: float
    selection: v.ClipSelection | None = None


@dataclass(frozen=True)
class Observation:
    stamp: Stamp
    packet: tuple[WireMap, bytes]


@dataclass(frozen=True)
class Difference:
    path: tuple[str | int, ...]
    left: Any
    right: Any
    left_stamp: Stamp
    right_stamp: Stamp


@dataclass(frozen=True)
class BonePose:
    local_before_constraints: v.BoneLocal
    world: Mapping[str, tuple[float, float]]
    tip: tuple[float, float]
    active: bool


@dataclass(frozen=True)
class SlotPose:
    placeholder_id: str | None
    member_id: str | None
    mesh_id: str | None


@dataclass(frozen=True)
class SequencePose:
    """Resolved state for one mesh, including unselected slot members.

    source is the playback mesh ID. frame is the zero-based index in this
    member's own table. image_asset_id identifies that image. setup is true
    when no playback write supplied an index. Check slots and drawables for visibility.
    """

    source: str
    frame: int
    image_asset_id: str
    setup: bool


@dataclass(frozen=True)
class Drawable:
    positions: tuple[tuple[float, float], ...]
    opacity: float


@dataclass(frozen=True)
class Frame:
    """Immutable solved pose. sequences maps mesh IDs to resolved frames.

    Compare sequences for frame and image changes. Older hosts can omit this
    field, in which case the mapping is empty and comparison is unavailable.
    """

    stamp: Stamp
    local_time: float
    loop_index: int
    bones: Mapping[str, BonePose]
    parameters: Mapping[str, float]
    slots: Mapping[str, SlotPose]
    sequences: Mapping[str, SequencePose]
    drawables: Mapping[str, Drawable]
    _collected: frozenset[str]

    def compare(
        self, other: Frame, *, fields: Sequence[str], atol: float = 1e-5
    ) -> Difference | None:
        """First difference by field order then stable ID, with absolute tolerance for floats."""
        if (
            not fields
            or isinstance(fields, str)
            or not set(fields) <= self._collected & other._collected
        ):
            raise ValueError("Choose nonempty fields collected in both frames")
        if not isfinite(atol) or atol < 0:
            raise ValueError("Expected nonnegative tolerance")
        for field in fields:
            diff = self._difference(
                other, (field,), getattr(self, field), getattr(other, field), atol
            )
            if diff:
                return diff
        return None

    def _difference(
        self, other: Frame, path: tuple[str | int, ...], a: Any, b: Any, tol: float
    ) -> Difference | None:
        if isinstance(a, Mapping):
            left, right = cast(WireMap, a), cast(WireMap, b)
            for id in sorted(left.keys() | right.keys()):
                if id not in left or id not in right:
                    return Difference(
                        (*path, id),
                        left.get(id),
                        right.get(id),
                        self.stamp,
                        other.stamp,
                    )
                if diff := self._difference(
                    other, (*path, id), left[id], right[id], tol
                ):
                    return diff
        elif is_dataclass(a):
            for f in fields(a):
                if diff := self._difference(
                    other, (*path, f.name), getattr(a, f.name), getattr(b, f.name), tol
                ):
                    return diff
        elif isinstance(a, tuple):
            for i, (x, y) in enumerate(zip(cast(tuple[Any, ...], a), b)):
                if diff := self._difference(other, (*path, i), x, y, tol):
                    return diff
            if len(cast(tuple[Any, ...], a)) != len(b):
                return Difference(
                    (*path, "length"),
                    len(cast(tuple[Any, ...], a)),
                    len(b),
                    self.stamp,
                    other.stamp,
                )
        elif abs(a - b) > tol if isinstance(a, float) else a != b:
            return Difference(path, a, b, self.stamp, other.stamp)
        return None


@dataclass(frozen=True)
class Read:
    parameter_id: str
    value: float
    source: str
    record_id: str | None


@dataclass(frozen=True)
class Contribution:
    instance_id: str
    path: tuple[str, ...]
    record_id: str
    kind: str
    target_id: str | None
    reads: tuple[Read, ...]
    local_time: float | None
    before: float | None
    value: float | None
    weight: float | None
    after: float | None
    reason: str | None
    discrete: WireMap | None


@dataclass(frozen=True)
class Trace:
    """Ordered writes and participation from this exact solve, including the final world pose."""

    stamp: Stamp
    target: Bone | Parameter | Slot | Mesh
    contributions: tuple[Contribution, ...]
    result: BonePose | float | SlotPose | SequencePose
    record: WireMap


def _bone(b: WireMap) -> BonePose:
    return BonePose(
        v.BoneLocal.from_wire(b["local_before_constraints"]),
        MappingProxyType({k: (xy[0], xy[1]) for k, xy in b["world"].items()}),
        (b["tip"][0], b["tip"][1]),
        b["active"],
    )


def _trace(stamp: Stamp, target: Bone | Parameter | Slot | Mesh, row: WireMap) -> Trace:
    raw = row["function_trace"]
    animation = row["animation"]
    params = animation["parameters"]
    records: list[Contribution] = []
    observed: set[int] = set()

    def append(i: int, c: WireMap) -> None:
        s = raw["sources"][i]
        kind = s["kind"]
        state = raw["participation"][i]
        reads: list[Read] = []
        if c:
            for read in raw["clip_reads"][len(records)]:
                writer = (
                    records[int(read["writer"])] if read["writer"] is not None else None
                )
                reads.append(
                    Read(
                        read["parameter"],
                        read["value"],
                        writer.kind if writer else "default",
                        writer.record_id if writer else None,
                    )
                )
        local_time = (
            raw.get("clip_times", {}).get(s["record"], animation["time"])
            if kind == "motion" and c
            else None
        )
        discrete = raw.get("discrete", {}).get(str(len(records))) if c else None
        if discrete:
            local_time = discrete["seconds"]
        item = Contribution(
            s["instance"] or s["owner"],
            tuple(s["path"]),
            s["record"],
            kind,
            s["target"],
            tuple(reads),
            local_time,
            c.get("before"),
            c.get("value"),
            c.get("weight"),
            c.get("after"),
            None if state == "applied" else state,
            _freeze(discrete) if discrete else None,
        )
        records.append(item)

    for c in raw["contributions"]:
        observed.add(c["source"])
        append(c["source"], c)
    for i in range(len(raw["sources"])):
        if i not in observed:
            append(i, {})
    result: BonePose | float | SlotPose | SequencePose
    if isinstance(target, Bone):
        result = _bone(row["bones"][0])
    elif isinstance(target, Slot):
        slot = next(s for s in row["slots"] if s["slot_id"] == target.id)
        result = SlotPose(slot["placeholder_id"], slot["member_id"], slot["mesh_id"])
    elif isinstance(target, Mesh):
        result = SequencePose(**row["sequences"][target.id])
    else:
        result = float(params[target.id])
    return Trace(stamp, target, tuple(records), result, _freeze(raw))


@dataclass(frozen=True)
class Pose:
    """Ordered read of one raw clip. No playback fades, events or physics replay."""

    _motion: Motion
    _frames: tuple[float, ...]
    _selection: v.ClipSelection | None = None
    _sequence_filter: bool = False

    def only(self, *items: Track | Occurrence) -> Pose:
        """Keep just the listed direct tracks or call paths. Empty means editing baseline."""
        return self._select(v.ClipSelectionMode.ONLY, items)

    def exclude(self, *items: Track | Occurrence) -> Pose:
        """Remove the listed writes from the full clip without changing the document."""
        return self._select(v.ClipSelectionMode.EXCLUDE, items)

    def _select(
        self, mode: v.ClipSelectionMode, items: tuple[Track | Occurrence, ...]
    ) -> Pose:
        if self._selection is not None:
            raise ValueError("Derive each selection from the original Pose")
        selected: list[v.ClipSelectionItem] = []
        paths: list[tuple[str, ...]] = []
        for item in items:
            if not isinstance(item, (Track, Occurrence)):
                raise TypeError("Select a direct track or motion call")
            if item.motion != self._motion or item._model != self._motion._model:
                raise ValueError("Choose tracks and calls from this motion and source")
            if isinstance(item, Track):
                if not (
                    isinstance(item.channel, v.ChannelBone)
                    or (isinstance(item.curve_target, v.MotionTrackTargetProperty)
                        and isinstance(item.curve_target.key, v.PropertyKeyParameter))
                    or item.kind in (v.MotionTrackKind.ATTACHMENT, v.MotionTrackKind.SEQUENCE)
                ):
                    raise ValueError(f"Unsupported track {item.id}")
                selected.append(v.ClipSelectionItemTrack(track=item.id))
            else:
                paths.append(item.path)
                selected.append(
                    v.ClipSelectionItemCall(instance=self._motion.id, path=item.path)
                )
        paths.sort()
        if len(
            {(type(x), x.id if isinstance(x, Track) else x.path) for x in items}
        ) != len(items) or any(b[: len(a)] == a for a, b in zip(paths, paths[1:])):
            raise ValueError("Select each track or call subtree only once")
        return replace(
            self,
            _selection=v.ClipSelection(mode=mode, items=tuple(selected)),
            _sequence_filter=any(
                isinstance(x, Track) and x.kind == v.MotionTrackKind.SEQUENCE
                for x in items
            ),
        )

    @steps
    def explain(self, target: Parameter | Bone | Slot | Mesh) -> Steps[tuple[Trace, ...]]:
        """Trace a parameter, rotation, slot choice or sequence alongside the solved pose."""
        if not isinstance(target, (Parameter, Bone, Slot, Mesh)):
            raise TypeError("Trace a Bone, Parameter, Slot or sequence Mesh")
        if target._model != self._motion._model:
            raise ValueError("Resolve target from the same Model")
        bones = (target.id,) if isinstance(target, Bone) else ()
        return (
            yield from self._collect(
                bones, None, lambda stamp, row: _trace(stamp, target, row), target.id,
                sequence_trace=isinstance(target, Mesh),
            )
        )

    def __post_init__(self) -> None:
        if not self._frames or any(
            seconds(t, self._motion.fps) > 600 or t < 0 for t in self._frames
        ):
            raise ValueError(
                "Supply positions between 0 and 600 seconds in author frames"
            )

    def _ids[T: Ref](
        self, refs: Sequence[T] | None, kind: type[T]
    ) -> tuple[str, ...] | None:
        if refs is None:
            return None
        for item in refs:
            if not isinstance(item, kind):
                raise TypeError(f"Expected {kind.__name__}")
            if item._model != self._motion._model:
                raise ValueError(f"Resolve {item.id} from this Model")
        return tuple(item.id for item in refs)

    @steps
    def _batch(
        self,
        times: tuple[float, ...],
        bones: tuple[str, ...] | None,
        view: v.ObservationView | None,
        target: str | None,
    ) -> Steps[tuple[Any, ...]]:
        model = self._motion._model
        source = model.source
        session = model._session
        pose = v.SampleInputClip(
            clip=self._motion.id,
            selection=self._selection,
            times=times,
            unit=v.MotionTimeUnit.FRAMES,
        )
        job: Job[WireMap]
        if view is None:
            request = v.SampleRequest(
                input=pose, function_target=target, bones=v.BoneSelection(ids=bones)
            )
            job = yield lambda: session.samples(request, source=source)
        else:
            job = yield lambda: session.observe(pose, view, source=source)
        try:
            while not job._resolved:
                yield job.wait
            blob: Blob = yield job.blob
            try:
                payload = yield lambda: read_all(blob)
            finally:
                if not isinstance(sys.exception(), GeneratorExit):
                    yield blob.close
        finally:
            if not isinstance(sys.exception(), GeneratorExit):
                yield job.close
        if view is None:
            result = json.loads(payload)
            rows = tuple(result["frames"])
            sources = [result["source"]]
        else:
            rows = observation_packets(payload)
            sources = [header["source"] for header, _ in rows]
        if any(s != source.to_wire() for s in sources) or len(rows) != len(times):
            raise ValueError("Clip result source or frame count mismatch")
        return rows

    def _collect[T](
        self,
        bones: tuple[str, ...] | None,
        view: v.ObservationView | None,
        convert: Callable[[Stamp, Any], T],
        target: str | None = None,
        *,
        sequence_trace: bool = False,
    ) -> Steps[tuple[T, ...]]:
        model = self._motion._model
        required = [
            cap
            for cap, arg in (
                ("gpu_observation", view),
                ("clip_selection_v1", self._selection),
                ("clip_trace_v1", target),
            )
            if arg is not None
        ]
        if sequence_trace or self._sequence_filter:
            required.append("mesh_sequences_v1")
        if required:
            caps = yield model._session.runtime.capabilities
            for cap in required:
                if cap not in caps:
                    raise SdkFailure("UNSUPPORTED_OPERATION", cap)
        result: list[T] = []
        limit = 64
        while len(result) < len(self._frames):
            times = self._frames[len(result) : len(result) + limit]
            try:
                rows = yield lambda: self._batch(times, bones, view, target)
            except SdkFailure as e:
                if (
                    e.code != "RESULT_LIMIT"
                    or "exceeds" not in str(e)
                    or len(times) == 1
                ):
                    raise
                limit = max(1, len(times) // 2)
                continue
            for t, row in zip(times, rows, strict=True):
                result.append(
                    convert(
                        Stamp(
                            model.source,
                            self._motion.id,
                            len(result),
                            t,
                            self._selection,
                        ),
                        row,
                    )
                )
        return tuple(result)

    @steps
    def observe(self, view: v.ObservationView) -> Steps[tuple[Observation, ...]]:
        """Capture matching PNG packets. Requires gpu_observation."""
        if not isinstance(view, v.ObservationView):
            raise TypeError("Expected an ObservationView")
        return (yield from self._collect((), view, Observation))

    @steps
    def sample(
        self,
        *,
        bones: Sequence[Bone] | None = (),
        parameters: Sequence[Parameter] | None = None,
        slots: Sequence[Slot] | None = None,
        drawables: bool = False,
    ) -> Steps[tuple[Frame, ...]]:
        """Read numeric frames in request order. None selects all, an empty sequence selects none."""
        bs = self._ids(bones, Bone)
        ps = self._ids(parameters, Parameter)
        ss = self._ids(slots, Slot)
        collected = frozenset(
            k
            for k, x in (
                ("bones", bs),
                ("parameters", ps),
                ("slots", ss),
                ("drawables", drawables),
            )
            if x is None or x
        )

        def frame(stamp: Stamp, row: WireMap) -> Frame:
            animation = row["animation"]
            pos = animation["motion_positions"][0]
            return Frame(
                stamp,
                pos["local_time"],
                pos["loop_index"],
                MappingProxyType(
                    {b["bone_id"]: _bone(b) for b in row.get("bones", ())}
                ),
                MappingProxyType(
                    {
                        id: float(value)
                        for id, value in animation["parameters"].items()
                        if ps is None or id in ps
                    }
                ),
                MappingProxyType(
                    {
                        s["slot_id"]: SlotPose(
                            s["placeholder_id"], s["member_id"], s["mesh_id"]
                        )
                        for s in row["slots"]
                        if ss is None or s["slot_id"] in ss
                    }
                ),
                MappingProxyType(
                    {
                        id: SequencePose(**data)
                        for id, data in row.get("sequences", {}).items()
                    }
                ),
                MappingProxyType(
                    {
                        d["id"]: Drawable(
                            tuple(
                                (float(p["x"]), float(p["y"])) for p in d["positions"]
                            ),
                            float(d["opacity"]),
                        )
                        for d in row["geometry"]["drawables"]
                        if drawables and d["renderable"] and d["opacity"] > 0
                    }
                ),
                collected | {"sequences"} if "sequences" in row else collected,
            )

        return (yield from self._collect(bs, None, frame))
