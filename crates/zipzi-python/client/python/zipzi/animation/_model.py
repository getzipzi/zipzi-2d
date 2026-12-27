"""Source-bound discovery. Collection construction finishes all pages before returning."""

from __future__ import annotations
from collections.abc import Callable, Generator, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass, field
from fnmatch import fnmatchcase
from functools import wraps
from inspect import signature
from math import isfinite
from struct import pack, unpack
from types import MappingProxyType
from typing import Any, Protocol
from .. import values as v
from .._errors import SdkFailure
from .._kernel import Session, WireMap, _run_steps


def steps[**P, T](
    method: Callable[P, Generator[Callable[[], Any], Any, T]],
) -> Callable[P, T]:
    @wraps(method)
    def run(*args: P.args, **kwargs: P.kwargs) -> T:
        return _run_steps(method(*args, **kwargs))

    # The public result of a resumable operation is the generator return value.
    sig = signature(method)
    annotation = sig.return_annotation
    if isinstance(annotation, str) and annotation.startswith("Steps["):
        setattr(run, "__signature__", sig.replace(return_annotation=annotation[6:-1]))
    return run


type Steps[T] = Generator[Callable[[], Any], Any, T]


def f32(value: float) -> float:
    if isinstance(value, bool) or not isinstance(value, (float, int)):
        raise TypeError("Expected a numeric coordinate or value")
    try:
        result = float(unpack("f", pack("f", value))[0])
    except OverflowError:
        raise ValueError("Value exceeds native precision") from None
    if not isfinite(result):
        raise ValueError("Expected a finite f32 value")
    return result


def seconds(frame: float, fps: float) -> float:
    return f32(f32(frame) / f32(fps))


def author_frame(time: float, fps: float) -> float:
    raw = f32(time) * f32(fps)
    nearest = round(raw)
    return nearest if seconds(nearest, fps) == f32(time) else raw


class Identified(Protocol):
    @property
    def id(self) -> str: ...


@dataclass(frozen=True)
class Items[T: Identified]:
    _items: tuple[T, ...]

    def __iter__(self) -> Iterator[T]:
        return iter(self._items)

    def __len__(self) -> int:
        return len(self._items)

    def _one(self, condition: str, matches: Iterable[T]) -> T:
        found = tuple(matches)
        if len(found) != 1:
            candidates = ", ".join(repr(x)[:240] for x in (found or self._items)[:5])
            raise LookupError(
                f"{condition}: {len(found)} matches. Candidates: {candidates}"
            )
        return found[0]

    def by_id(self, id: str) -> T:
        """Resolve one stable ID within this collection."""
        return self._one(f"id={id!r}", (x for x in self if x.id == id))


@dataclass(frozen=True)
class Ref:
    _model: Model = field(repr=False)
    id: str


@dataclass(frozen=True)
class Named(Ref):
    name: str


class Names[T: Named](Items[T]):
    def __getitem__(self, name: str) -> T:
        return self._one(f"name={name!r}", (x for x in self if x.name == name))

    def match(self, pattern: str) -> tuple[T, ...]:
        """Case-sensitive glob over display names in document order."""
        return tuple(x for x in self if fnmatchcase(x.name, pattern))


@dataclass(frozen=True)
class Parameter(Named):
    runtime_id: str
    minimum: float
    maximum: float
    default_value: float


class Parameters(Names[Parameter]):
    def by_runtime_id(self, id: str) -> Parameter:
        return self._one(f"runtime_id={id!r}", (x for x in self if x.runtime_id == id))


@dataclass(frozen=True)
class Bone(Named):
    parent_id: v.SpaceParentId | None
    setup: v.BoneLocal
    _records: tuple[v.Bone, ...] = field(repr=False)

    @property
    def parent(self) -> Bone | None:
        """Immediate Bone parent, or None in model or Warp UV space."""
        if isinstance(self.parent_id, v.SpaceParentIdBone):
            return _bones(self._model, self._records).by_id(self.parent_id.value)
        return None

    @property
    def children(self) -> tuple[Bone, ...]:
        return tuple(
            b for b in _bones(self._model, self._records)
            if b.parent_id == v.SpaceParentIdBone(value=self.id)
        )

    def descendants(self) -> tuple[Bone, ...]:
        return _bones(self._model, self._records)._tree(self.id)


def _bones(model: Model, records: tuple[v.Bone, ...]) -> Bones:
    return Bones(
        tuple(Bone(model, b.id, b.name, b.parent_id, b.setup, records) for b in records)
    )


class Bones(Names[Bone]):
    def _tree(self, parent: str | None) -> tuple[Bone, ...]:
        children: dict[str | None, list[Bone]] = {}
        for b in self:
            parent_id = b.parent_id.value if isinstance(b.parent_id, v.SpaceParentIdBone) else None
            children.setdefault(parent_id, []).append(b)
        stack = list(reversed(children.get(parent, [])))
        result: list[Bone] = []
        while stack:
            b = stack.pop()
            result.append(b)
            stack.extend(reversed(children.get(b.id, [])))
        return tuple(result)

    def tree(self) -> tuple[Bone, ...]:
        return self._tree(None)


@dataclass(frozen=True)
class Placeholder(Named):
    slot_id: str


@dataclass(frozen=True)
class Skin(Named):
    entries: tuple[v.SkinEntry, ...]


@dataclass(frozen=True)
class SlotOptions:
    setup_placeholder_id: str | None
    members: tuple[v.SlotMember, ...]
    mappings: Mapping[str, tuple[v.SkinEntry, ...]]


@dataclass(frozen=True)
class Slot(Named):
    bone_id: str
    _record: v.Slot = field(repr=False)

    @property
    def placeholders(self) -> Names[Placeholder]:
        return Names(
            tuple(
                Placeholder(self._model, p.id, p.name, self.id)
                for p in self._record.placeholders
            )
        )

    @steps
    def options(self) -> Steps[SlotOptions]:
        """Resolve this slot's setup and candidate mappings across skins."""
        skins: Names[Skin] = yield lambda: self._model.skins
        return SlotOptions(
            self._record.setup_placeholder_id,
            self._record.members,
            MappingProxyType(
                {
                    s.id: tuple(e for e in s.entries if e.slot_id == self.id)
                    for s in skins
                }
            ),
        )


@dataclass(frozen=True)
class Mesh(Named):
    summary: WireMap

    @property
    def sequence_frame_count(self) -> int | None:
        """Image count without loading geometry. Zero means static, None means unknown on this host."""
        return self.summary.get("sequence_frame_count")

    @property
    def sequence_source_id(self) -> str:
        """Playback address for this mesh, shared by linked members even across skins."""
        return self.summary.get("timeline_source") or self.id

    @steps
    def record(self) -> Steps[v.Mesh]:
        """Fetch geometry for this mesh only."""
        page = yield lambda: self._model._query(
            v.QueryObjects(
                addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=self.id),)
            )
        )
        return v.Mesh.from_wire(page["records"][0]["value"])


@dataclass(frozen=True)
class Definition(Named):
    reusable: bool
    instance_count: int

    def detail(self) -> WireMap:
        """Read body, scalar units, session requirements and library presets."""
        return self._model._query(v.QueryFunctionDefinition(definition=self.id))

    def locations(self) -> tuple[WireMap, ...]:
        return self._model._pages(v.QueryFunctionLocations, definition=self.id)


@dataclass(frozen=True)
class Application(Ref):
    instance_id: str
    record: WireMap

    @property
    def target(self) -> WireMap:
        return self.record["target"]

    @property
    def sequence_mesh_id(self) -> str | None:
        """Timeline source mesh ID for a sequence output, otherwise None."""
        key = self.target.get("key", {})
        if key.get("kind") == "selection" and key["member"]["kind"] == "sequence":
            return key["member"]["mesh"]
        return None

    def _supported(self) -> bool:
        channel = self.target.get("channel", {})
        weight = self.record.get("weight")
        return (
            channel != "events"
            and "physics_reset" not in channel
            and (weight is None or (not isinstance(weight, str) and "value" in weight))
        )


class Presets(Items[Application]):
    def for_sequence(self, mesh: Mesh) -> Application:
        """Select the unique playback output for a mesh or its linked timeline source."""
        source = mesh.sequence_source_id
        return self._one(
            f"sequence={source}",
            (a for a in self if a._model == mesh._model and a.sequence_mesh_id == source),
        )

    def for_parameter(self, parameter: Parameter) -> Application:
        return self._one(
            f"parameter={parameter.id}",
            (
                a
                for a in self
                if a._model == parameter._model
                and a.target.get("key") == {"kind": "parameter", "parameter": parameter.id}
            ),
        )

    def for_bone(self, bone: Bone, channel: v.BoneChannel) -> Application:
        def matches(a: Application) -> bool:
            return a._model == bone._model and a.target.get("key") == {
                "kind": "bone", "bone": bone.id, "channel": channel.value
            }

        return self._one(f"bone={bone.id}, channel={channel}", filter(matches, self))


@dataclass(frozen=True)
class Occurrence(Ref):
    motion: Motion = field(repr=False)
    path: tuple[str, ...]
    definition: str
    _parent: WireMap = field(repr=False)
    _call: WireMap = field(repr=False)

    @property
    @steps
    def clock(self) -> Steps[Clock]:
        """Resolve an explicit local time curve and both authored frame rates."""
        arg = self._call["arguments"].get("time")
        if not arg or isinstance(arg, str) or "call_id" not in arg:
            raise ValueError(f"No keyed clock at {self.path}")
        driver = next(x for x in self._parent["calls"] if x["id"] == arg["call_id"])
        definition = driver["function_id"]
        detail = yield lambda: self._model._detail(definition)
        source = yield lambda: self._model._detail(self.definition)
        body = detail["body"]
        if (
            body["kind"] != "curve"
            or body["signature"]["output"] != "seconds"
            or driver["arguments"] != {body["input_id"]: "time"}
        ):
            raise ValueError(f"Not a direct clock at {self.path}")
        domain = next(
            x["domain"] for x in source["body"]["inputs"] if x["id"] == "time"
        )
        fps = body["signature"]["domain"]["fps"]
        records = (body["initial"], *(s["end"] for s in body["segments"]))
        keys = tuple(
            ClockKey(
                self._model,
                r["id"],
                f32(r["time"]),
                author_frame(r["time"], fps),
                self,
                definition,
                author_frame(r["value"], domain["fps"]),
                domain["fps"],
                domain["duration"],
            )
            for r in records
        )
        return Clock(definition, Keys(keys, fps))


class Calls(Items[Occurrence]):
    def by_path(self, path: tuple[str, ...]) -> Occurrence:
        return self._one(f"path={path!r}", (x for x in self if x.path == path))


@dataclass(frozen=True)
class Timed(Ref):
    time: float
    frame: float


@dataclass(frozen=True)
class ClockKey(Timed):
    occurrence: Occurrence
    definition: str
    source_frame: float
    _fps: float
    _duration: float


@dataclass(frozen=True)
class Clock:
    id: str
    keys: Keys[ClockKey]


@dataclass(frozen=True)
class Key(Timed):
    """A direct key. Use sequence for image tracks, placeholder_id for slots and value for curves."""

    track: Track
    record: v.MotionKey | v.AttachmentKey | v.SequenceKey | v.DrawOrderKey | v.PhysicsResetKey | v.WarpKey | v.DeformKey

    @property
    def sequence(self) -> v.SequenceKey:
        """Read mode, index and delay in seconds. Raises ValueError on other tracks."""
        if not isinstance(self.record, v.SequenceKey):
            raise ValueError("Choose a sequence key")
        return self.record

    @property
    def value(self) -> float:
        """Scalar or curve value. Use key.sequence for a sequence track."""
        if not isinstance(self.record, v.MotionKey):
            raise ValueError("Choose a scalar or curve key")
        return self.record.value

    @property
    def placeholder_id(self) -> str | None:
        """Slot placeholder or explicit hide. Use key.sequence for a sequence track."""
        if not isinstance(self.record, v.AttachmentKey):
            raise ValueError("Choose an attachment key")
        return self.record.placeholder_id


@dataclass(frozen=True)
class Keys[T: Timed](Items[T]):
    _fps: float

    def at_frame(self, frame: float) -> T:
        time = seconds(frame, self._fps)
        return self._one(f"frame={frame}", (x for x in self if x.time == time))

    def between(self, start: float, end: float) -> Keys[T]:
        lo, hi = seconds(start, self._fps), seconds(end, self._fps)
        if start > end:
            raise ValueError("Reversed frame range")
        return Keys(tuple(x for x in self if lo <= x.time <= hi), self._fps)


_KINDS = {
    v.MotionTrackKind.NUMERIC: v.MotionKey,
    v.MotionTrackKind.ATTACHMENT: v.AttachmentKey,
    v.MotionTrackKind.DRAW_ORDER: v.DrawOrderKey,
    v.MotionTrackKind.PHYSICS_RESET: v.PhysicsResetKey,
    v.MotionTrackKind.SEQUENCE: v.SequenceKey,
    v.MotionTrackKind.WARP: v.WarpKey,
    v.MotionTrackKind.MESH_DEFORM: v.DeformKey,
    v.MotionTrackKind.SOURCE_DEFORM: v.DeformKey,
}


@dataclass(frozen=True)
class Track(Ref):
    motion: Motion = field(repr=False)
    kind: v.MotionTrackKind
    target_id: str | None
    curve_target: v.MotionTrackTarget | None
    channel: v.Channel | None
    key_count: int

    @steps
    def data(self) -> Steps[v.TrackData]:
        """Read the complete binding and original key intervals at this source."""
        records = yield lambda: self.motion.track_data((self,))
        return records[0]

    @property
    @steps
    def keys(self) -> Steps[Keys[Key]]:
        rows = yield lambda: self._model._pages(
            v.QueryMotionKeys, clip=self.motion.id, track=self.id
        )
        fps = self.motion.fps
        records = (_KINDS[self.kind].from_wire(row["value"]) for row in rows)
        return Keys(
            tuple(
                Key(self._model, k.id, f32(k.time), author_frame(k.time, fps), self, k)
                for k in records
            ),
            fps,
        )


def _assemble_tracks(
    tracks: tuple[Track, ...], rows: tuple[WireMap, ...]
) -> tuple[v.TrackData, ...]:
    result = []
    index = 0
    for track in tracks:
        if index == len(rows) or rows[index]["value"]["id"] != track.id:
            raise SdkFailure("INVALID_RESPONSE", "Missing motion track")
        first = rows[index]["value"]
        content = first["content"]
        numeric = content["kind"] == "numeric"
        field = "segments" if numeric else "keys"
        items = list(content[field])
        index += 1
        while index < len(rows) and rows[index]["value"]["id"] == track.id:
            part = rows[index]["value"]["content"]
            if part["kind"] != content["kind"] or (
                numeric and (
                    part["before_first"] != content["before_first"]
                    or not items or part["initial"] != items[-1]["end"]
                )
            ):
                raise SdkFailure("INVALID_RESPONSE", "Discontinuous motion track")
            items.extend(part[field])
            index += 1
        if len(items) + int(numeric) != track.key_count:
            raise SdkFailure("INVALID_RESPONSE", "Incomplete motion track")
        result.append(v.TrackData.from_wire(
            {**first, "content": {**content, field: tuple(items)}}
        ))
    if index != len(rows):
        raise SdkFailure("INVALID_RESPONSE", "Unexpected motion track")
    return tuple(result)


class Tracks(Items[Track]):
    def filter(self, *, kind: v.MotionTrackKind) -> Tracks:
        return Tracks(tuple(t for t in self if t.kind == kind))


@dataclass(frozen=True)
class Motion(Named):
    duration: float
    fps: float
    looping: bool
    loop_period: float | None
    track_count: int
    event_count: int

    def at(self, frames: float | Sequence[float]) -> Pose:
        """Pin ordered authored positions, including subframes and repeats."""
        return Pose(
            self, (frames,) if isinstance(frames, (float, int)) else tuple(frames)
        )

    @property
    @steps
    def tracks(self) -> Steps[Tracks]:
        rows = yield lambda: self._model._pages(v.QueryMotionTracks, clip=self.id)
        records = (v.MotionTrackSummary.from_wire(row["value"]) for row in rows)
        return Tracks(
            tuple(
                Track(
                    self._model,
                    t.id,
                    self,
                    t.kind,
                    t.target_id,
                    t.curve_target,
                    t.channel,
                    t.key_count,
                )
                for t in records
            )
        )

    @steps
    def track_data(self, tracks: Iterable[Track]) -> Steps[tuple[v.TrackData, ...]]:
        """Read direct tracks in request order, including bindings and raw intervals.

        Each track must belong to this motion and source. Numeric pages share
        one boundary key, which appears only once in the assembled result.
        """
        selected = tuple(tracks)
        if any(t.motion != self for t in selected):
            raise ValueError("Choose tracks of this motion at the same source")
        ids = tuple(t.id for t in selected)
        if len(set(ids)) != len(ids):
            raise ValueError("Duplicate track")
        if not ids:
            return ()
        rows = yield lambda: self._model._pages(
            v.QueryMotionTrackData, clip=self.id, tracks=ids, limit=256
        )
        return _assemble_tracks(selected, rows)

    @property
    def applications(self) -> Items[Application]:
        return self._model._applications(self.id)

    @property
    @steps
    def presets(self) -> Steps[Presets]:
        apps: Items[Application] = yield lambda: self.applications
        return Presets(tuple(a for a in apps if a._supported()))

    @property
    @steps
    def calls(self) -> Steps[Calls]:
        root = yield lambda: self._model._root(self.id)
        catalog: Names[Definition] = yield lambda: self._model.functions
        ids = {d.id for d in catalog}
        pending: list[tuple[tuple[str, ...], str]] = [((), root["definition"])]
        bodies: dict[str, WireMap] = {}
        result: list[Occurrence] = []
        while pending:
            path, id = pending.pop()
            if id not in bodies:
                detail = yield lambda: self._model._detail(id)
                bodies[id] = detail["body"]
            body = bodies[id]
            for c in body["calls"]:
                if c["function_id"] in ids:
                    nested = (*path, c["id"])
                    result.append(
                        Occurrence(
                            self._model,
                            c["id"],
                            self,
                            nested,
                            c["function_id"],
                            body,
                            c,
                        )
                    )
                    pending.append((nested, c["function_id"]))
        return Calls(tuple(result))


@dataclass(frozen=True)
class ModelSummary:
    counts: Mapping[v.ObjectKind, int]
    motions: tuple[Motion, ...]
    capabilities: tuple[str, ...]


@dataclass(frozen=True)
class Model:
    """Read a single published version or exact Draft sequence. Refresh after writes."""

    _session: Session = field(repr=False)
    source: v.QuerySource

    def edit(self) -> Edit:
        """Begin recording changes at this exact source."""
        return Edit(self)

    @property
    def version(self) -> v.Version:
        if isinstance(self.source, v.QuerySourceDraft):
            return self.source.value.base
        assert isinstance(self.source, v.QuerySourcePublished)
        return self.source.value

    @steps
    def _query(self, query: v.Query) -> Steps[WireMap]:
        snapshot = yield lambda: self._session.query(query, source=self.source)
        if snapshot.source != self.source:
            raise SdkFailure("STALE_SOURCE", "Query returned another source")
        return snapshot.value

    @steps
    def _pages(self, query: Any, *, limit: int = 32, **filters: Any) -> Steps[tuple[WireMap, ...]]:
        offset: int | None = 0
        rows: list[WireMap] = []
        while offset is not None:
            try:
                page = yield lambda: self._query(
                    query(offset=offset, limit=limit, **filters)
                )
            except SdkFailure as error:
                if error.code != "RESOURCE_LIMIT" or error.args != (
                    "Response exceeds its result bound",
                ):
                    raise
                if limit == 1:
                    raise SdkFailure(
                        error.code,
                        f"{query.__name__} {filters} at offset {offset} exceeds response bound. Use QueryMeshSummaries or QueryMotionSummaries.",
                        **error.details,
                    ) from error
                limit //= 2
                continue
            rows.extend(page["records"])
            offset = page["next_offset"]
        return tuple(rows)

    @steps
    def describe(self) -> Steps[ModelSummary]:
        """Count objects without fetching geometry, tracks or keys."""
        r = yield lambda: self._query(v.QuerySummary())
        motions = yield lambda: self.motions
        caps = yield self._session.runtime.capabilities
        return ModelSummary(
            MappingProxyType(
                {
                    v.ObjectKind.PARAMETER: r["parameters"],
                    v.ObjectKind.MESH: r["meshes"],
                    v.ObjectKind.ASSET: r["assets"],
                    v.ObjectKind.MOTION: len(motions),
                }
            ),
            tuple(motions),
            tuple(caps),
        )

    @property
    @steps
    def bones(self) -> Steps[Bones]:
        rows = yield lambda: self._pages(v.QueryCollection, kind=v.ObjectKind.BONE)
        return _bones(
            self, tuple(v.BoneRecord.from_wire(x["value"]).bone for x in rows)
        )

    @property
    @steps
    def parameters(self) -> Steps[Parameters]:
        rows = yield lambda: self._pages(v.QueryCollection, kind=v.ObjectKind.PARAMETER)
        return Parameters(
            tuple(
                Parameter(
                    self,
                    p.id,
                    p.name,
                    p.runtime_id,
                    p.minimum,
                    p.maximum,
                    p.default_value,
                )
                for p in (v.Parameter.from_wire(x["value"]) for x in rows)
            )
        )

    @property
    @steps
    def slots(self) -> Steps[Names[Slot]]:
        rows = yield lambda: self._pages(v.QueryCollection, kind=v.ObjectKind.SLOT)
        return Names(
            tuple(
                Slot(self, s.id, s.name, s.bone_id, s)
                for s in (v.Slot.from_wire(x["value"]) for x in rows)
            )
        )

    @property
    @steps
    def skins(self) -> Steps[Names[Skin]]:
        rows = yield lambda: self._pages(v.QueryCollection, kind=v.ObjectKind.SKIN)
        return Names(
            tuple(
                Skin(self, s.id, s.name, s.entries)
                for s in (v.SkinRecord.from_wire(x["value"]).skin for x in rows)
            )
        )

    @property
    @steps
    def meshes(self) -> Steps[Names[Mesh]]:
        rows = yield lambda: self._pages(v.QueryMeshSummaries)
        return Names(
            tuple(
                Mesh(self, x["value"]["id"], x["value"]["name"], x["value"])
                for x in rows
            )
        )

    @property
    @steps
    def motions(self) -> Steps[Names[Motion]]:
        rows = yield lambda: self._pages(v.QueryMotionSummaries)
        return Names(
            tuple(
                Motion(
                    self,
                    m.id,
                    m.name,
                    m.duration,
                    m.fps,
                    m.looping,
                    m.loop_period,
                    m.track_count,
                    m.event_count,
                )
                for m in (v.MotionSummary.from_wire(x["value"]) for x in rows)
            )
        )

    @property
    @steps
    def functions(self) -> Steps[Names[Definition]]:
        rows = yield lambda: self._pages(v.QueryFunctionCatalog)
        return Names(
            tuple(
                Definition(
                    self, x["definition"], x["name"], x["reusable"], x["instance_count"]
                )
                for x in rows
            )
        )

    def _root(self, id: str) -> WireMap:
        return self._query(v.QueryFunctionInstance(instance=id))

    def _detail(self, id: str) -> WireMap:
        return self._query(v.QueryFunctionDefinition(definition=id))

    @steps
    def _applications(self, id: str) -> Steps[Items[Application]]:
        root = yield lambda: self._root(id)
        return Items(
            tuple(Application(self, a["id"], id, a) for a in root["applications"])
        )

    @property
    def applications(self) -> Items[Application]:
        return self._applications("character")


from ._edit import Edit
from ._pose import Pose
