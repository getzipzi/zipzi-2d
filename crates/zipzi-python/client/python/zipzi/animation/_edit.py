"""Compile scoped authoring intent to a single atomic Draft batch."""

from __future__ import annotations
from collections.abc import Mapping, Sequence
from dataclasses import dataclass, field, replace
from types import MappingProxyType
from uuid import uuid4

from .. import values as v
from .._errors import SdkFailure
from .._kernel import Draft, WireMap
from ._model import (
    Bone,
    Application,
    Track,
    Key,
    ClockKey,
    Timed,
    Mesh,
    Motion,
    Keys,
    author_frame,
    Definition,
    Model,
    Parameter,
    Placeholder,
    Ref,
    Slot,
    Steps,
    f32,
    seconds,
    steps,
)


def _id() -> str:
    return str(uuid4())


def _name(name: str) -> str:
    if not isinstance(name, str):
        raise TypeError("Expected a string name or port ID")
    if not name.strip():
        raise ValueError("Supply a nonempty name or port ID")
    return name


def _range(value: float, lo: float, hi: float) -> float:
    number = f32(value)
    if not lo <= value <= hi:
        raise ValueError(f"{value} outside [{lo}, {hi}]")
    return number


def _scalar(unit: v.Unit, value: float) -> float:
    if not isinstance(unit, v.Unit):
        raise TypeError("Supply a Unit")
    if unit == v.Unit.WEIGHT:
        return _range(value, 0, 1)
    if unit == v.Unit.SECONDS and value < 0:
        raise ValueError("Negative seconds")
    return f32(value)


def axis(lo: float, hi: float, *, default: float = 0) -> v.DomainControl:
    """Non-repeating Control axis with six decimal places."""
    if f32(lo) >= f32(hi):
        raise ValueError("Axis minimum must be below maximum")
    return v.DomainControl(
        value=v.ControlDomain(
            minimum=lo,
            maximum=hi,
            default_value=_range(default, lo, hi),
            decimal_places=6,
            repeat=False,
        )
    )


def _unit(domain: v.Domain) -> v.Unit:
    if isinstance(domain, v.DomainValue):
        return domain.unit
    if isinstance(domain, (v.DomainControl, v.DomainDegrees)):
        d = domain.value
        axis(d.minimum, d.maximum, default=d.default_value)
        return v.Unit.CONTROL if isinstance(domain, v.DomainControl) else v.Unit.DEGREES
    if isinstance(domain, v.DomainSeconds):
        if f32(domain.duration) <= 0 or f32(domain.fps) <= 0:
            raise ValueError("Expected positive axis duration and fps")
        return v.Unit.SECONDS
    if isinstance(domain, v.DomainWeight):
        return v.Unit.WEIGHT
    raise TypeError("Supply a Domain")


def _points[T](keys: Mapping[float, T]) -> list[tuple[float, T]]:
    if not isinstance(keys, Mapping):
        raise TypeError("Supply a frame mapping")
    if not keys:
        raise ValueError("Supply at least one key")
    if len({f32(t) for t in keys}) != len(keys):
        raise ValueError("Key coordinates coincide at native precision")
    return sorted(keys.items())


@dataclass(frozen=True)
class ParameterRef:
    _edit: Edit = field(repr=False)
    id: str
    name: str
    runtime_id: str
    minimum: float
    maximum: float
    default_value: float


@dataclass(frozen=True)
class TrackRef:
    motion_id: str
    id: str


@dataclass(frozen=True)
class ApplicationRef:
    instance_id: str
    id: str


@dataclass(frozen=True)
class Signal:
    """Unit-bearing source in exactly one graph. Arithmetic creates native nodes."""

    _graph: _Graph = field(repr=False)
    unit: v.Unit
    _source: v.FunctionValue

    def _binary(self, right: Signal | float, op: v.ScalarOp) -> Signal:
        if self.unit in (v.Unit.SECONDS, v.Unit.WEIGHT):
            raise ValueError(f"Cannot combine {self.unit}")
        multiply = isinstance(op, v.ScalarOpMultiply)
        if isinstance(right, Signal):
            b = self._graph._source(right, v.Unit.RATIO if multiply else self.unit)
        elif multiply:
            b = v.FunctionValueConstant(unit=v.Unit.RATIO, value=f32(right))
        else:
            raise TypeError("Addition and subtraction need a same-unit Signal")
        return self._graph._node(op, self.unit, a=self._source, b=b)

    def __add__(self, right: Signal) -> Signal:
        return self._binary(right, v.ScalarOpAdd(unit=self.unit))

    def __sub__(self, right: Signal) -> Signal:
        return self._binary(right, v.ScalarOpSubtract(unit=self.unit))

    def __mul__(self, right: Signal | float) -> Signal:
        return self._binary(right, v.ScalarOpMultiply(unit=self.unit))


@dataclass(frozen=True)
class Call:
    id: str
    _outputs: Mapping[str, Signal]

    def __getitem__(self, port: str) -> Signal:
        return self._outputs[port]


type Argument = Signal | v.FunctionValueConstant | ParameterRef | Parameter


class _Graph:
    def __init__(self, edit: Edit, id: str):
        self._edit = edit
        self.id = id
        self._calls: set[str] = set()
        self._exports: dict[str, v.Unit] = {}

    def _open(self) -> None:
        if self._edit._closed or self._exports:
            raise ValueError(
                "Edit or definition closed. Start a new edit or definition"
            )

    def _source(self, s: Signal, unit: v.Unit) -> v.FunctionValue:
        self._open()
        if not isinstance(s, Signal):
            raise TypeError("Expected a Signal")
        if s._graph is not self:
            raise ValueError(
                "Signal belongs to another graph. Export and call it first"
            )
        if s.unit != unit:
            raise ValueError(f"Expected {unit}, got {s.unit}")
        return s._source

    def _out(self, id: str, unit: v.Unit, port: str = "value") -> Signal:
        return Signal(self, unit, v.FunctionValueOutput(call=id, output=port))

    def _node(self, op: v.ScalarOp, unit: v.Unit, **args: v.FunctionValue) -> Signal:
        self._open()
        id = _id()
        self._edit._graph.append(
            v.FunctionEditAddScalarOp(
                owner=self.id,
                id=id,
                function=_id(),
                operation=op,
                arguments=tuple(
                    v.FunctionArgument(port=k, value=x) for k, x in args.items()
                ),
            )
        )
        return self._out(id, unit)

    @steps
    def call(
        self,
        definition: FunctionBuilder | Definition,
        *,
        at: str,
        inputs: Mapping[str, Argument],
    ) -> Steps[Call]:
        """Bind all ports of a reusable scalar definition within this graph."""
        self._open()
        if _name(at) in self._calls:
            raise ValueError(f"Duplicate call {at}")
        if isinstance(definition, FunctionBuilder):
            if definition._edit is not self._edit or not definition._exports:
                raise ValueError("Export a definition from this Edit before calling it")
            units = {k: _unit(x) for k, x in definition._inputs.items()}
            outputs = definition._exports
        else:
            self._edit._check(definition, Definition)
            detail = yield definition.detail
            if (
                not definition.reusable
                or detail["session_outputs"]
                or len(detail["body"]["outputs"]) != len(detail["scalar_outputs"])
            ):
                raise ValueError("Choose a reusable pure scalar definition")
            units = {k: v.Unit(u) for k, u in detail["scalar_inputs"]}
            outputs = {k: v.Unit(u) for k, u in detail["scalar_outputs"]}
        if inputs.keys() != units.keys():
            raise ValueError(f"Bind exactly {tuple(units)} on {at}")
        args: list[v.FunctionArgument] = []
        for port, unit in units.items():
            arg = inputs[port]
            source: v.FunctionValue
            if isinstance(arg, Signal):
                source = self._source(arg, unit)
            elif isinstance(arg, v.FunctionValueConstant):
                if arg.unit != unit:
                    raise ValueError(f"{port} requires {unit}")
                _scalar(unit, arg.value)
                source = arg
            else:
                self._edit._parameter(arg)
                if self is not self._edit or unit != v.Unit.CONTROL:
                    raise ValueError("Parameters require a character Control port")
                source = v.FunctionValueInput(input=arg.id)
            args.append(v.FunctionArgument(port=port, value=source))
        self._edit._graph.append(
            v.FunctionEditAddCall(
                owner=self.id, id=at, function=definition.id, arguments=tuple(args)
            )
        )
        self._calls.add(at)
        return Call(
            at, MappingProxyType({k: self._out(at, u, k) for k, u in outputs.items()})
        )


class FunctionBuilder(_Graph):
    """A library definition. Export once to seal its public outputs."""

    def __init__(self, edit: Edit, name: str, inputs: Mapping[str, v.Domain]):
        super().__init__(edit, _id())
        self._inputs = dict(inputs)
        for d in inputs.values():
            _unit(d)
        edit._graph.append(
            v.FunctionEditCreateComposite(
                id=self.id,
                name=_name(name),
                inputs=tuple(
                    v.Input(id=_name(k), name=k, domain=d) for k, d in inputs.items()
                ),
            )
        )

    def input(self, port: str) -> Signal:
        self._open()
        return Signal(self, _unit(self._inputs[port]), v.FunctionValueInput(input=port))

    def curve(self, port: str, keys: Mapping[float, float], *, unit: v.Unit) -> Signal:
        """Map axis coordinates to linearly interpolated scalar values."""
        self._open()
        d = self._inputs[port]
        if isinstance(d, (v.DomainControl, v.DomainDegrees)):
            lo, hi = d.value.minimum, d.value.maximum
        elif isinstance(d, v.DomainSeconds):
            lo, hi = 0, d.duration
        elif isinstance(d, v.DomainWeight):
            lo, hi = 0, 1
        else:
            raise ValueError(f"Use an axis for {port}, not a pass-through value")
        id = _id()
        edits = [
            v.FunctionEditScalarKey(
                owner=self.id,
                call=id,
                axis=port,
                coordinate=_range(x, lo, hi),
                value=_scalar(unit, y),
                unit=unit,
            )
            for x, y in _points(keys)
        ]
        self._edit._graph.extend(edits)
        self._edit._graph.append(v.FunctionEditRemoveOutput(owner=self.id, id=id))
        return self._out(id, unit)

    def export(self, outputs: Mapping[str, Signal]) -> None:
        """Publish exactly these ports and seal the definition."""
        self._open()
        if not outputs:
            raise ValueError("Export at least one output")
        for port, s in outputs.items():
            _name(port)
            if not isinstance(s, Signal):
                raise TypeError("Export a Signal")
            self._source(s, s.unit)
        for port, s in outputs.items():
            source = s._source
            if isinstance(source, v.FunctionValueInput):
                source = self._node(
                    v.ScalarOpIdentity(unit=s.unit), s.unit, x=source
                )._source
            assert isinstance(source, v.FunctionValueOutput)
            self._edit._graph.append(
                v.FunctionEditExportOutput(
                    owner=self.id, id=port, call=source.call, output=source.output
                )
            )
        self._exports = {k: s.unit for k, s in outputs.items()}


@dataclass(frozen=True, kw_only=True)
class SequenceStep:
    """Image playback starting at one author frame. Use a zero-based index for
    HOLD or an offset in playback steps for the other six modes. fps is the
    image rate, independent of the motion FPS. Omit it for HOLD.
    """

    mode: v.SequenceMode
    index: int = 0
    fps: float | None = None

    def __post_init__(self) -> None:
        if not isinstance(self.mode, v.SequenceMode):
            raise TypeError("Expected a SequenceMode")
        if type(self.index) is not int or self.index < 0:
            raise ValueError("Expected a nonnegative integer index")
        if self.mode == v.SequenceMode.HOLD:
            if self.fps is not None:
                raise ValueError("Omit fps for HOLD")
        elif self.fps is None or f32(self.fps) <= 0 or seconds(1, self.fps) <= 0:
            raise ValueError("Expected positive playback fps")

    def _key(self, time: float) -> v.SequenceKey:
        return v.SequenceKey(
            time=time, mode=self.mode, index=self.index,
            delay=0 if self.fps is None else seconds(1, self.fps),
        )


def hold(index: int) -> SequenceStep:
    """Hold this zero-based image index until the next sequence key."""
    return SequenceStep(mode=v.SequenceMode.HOLD, index=index)


def loop(*, fps: float, index: int = 0) -> SequenceStep:
    """Cycle images at the given rate from a playback offset, within the motion."""
    return SequenceStep(mode=v.SequenceMode.LOOP, index=index, fps=fps)


def _reusable_motion(source: Motion) -> Steps[Definition]:
    root = yield lambda: source._model._root(source.id)
    functions = yield lambda: source._model.functions
    fn: Definition = functions.by_id(root["definition"])
    if not fn.reusable or set(root["drivers"]) != {"time"}:
        raise ValueError("Choose a reusable motion with a single clock")
    return fn


class MotionBuilder:
    """One non-looping motion. Author frame zero through end_frame inclusive."""

    def __init__(self, edit: Edit, name: str, fps: float, end: float):
        self._edit = edit
        self.id = _id()
        self.name = _name(name)
        self.fps = f32(fps)
        self.end_frame = end
        if self.fps <= 0 or f32(end) <= 0 or seconds(end, fps) <= 0:
            raise ValueError("Expected positive fps and end_frame")
        self._calls: dict[str, MotionCall] = {}
        self._tracks: list[v.MotionTrack] = []
        self._extra: list[v.Command] = []
        self._targets: set[tuple[str, ...]] = set()

    def _times[T](self, keys: Mapping[float, T]) -> list[tuple[float, T]]:
        self._edit._open()
        rows = [(seconds(f, self.fps), y) for f, y in _points(keys)]
        if min(keys) < 0 or max(keys) > self.end_frame:
            raise ValueError(f"Keys outside {self.name} [0, {self.end_frame}]")
        if len({t for t, _ in rows}) != len(rows):
            raise ValueError("Key times coincide at native precision")
        return rows

    def _reserve(self, *targets: tuple[str, ...]) -> None:
        if len(set(targets)) != len(targets) or self._targets.intersection(targets):
            raise ValueError(f"Duplicate motion target in {self.name}: {targets}")
        self._targets.update(targets)

    def parameter(
        self, parameter: Parameter | ParameterRef, keys: Mapping[float, float]
    ) -> TrackRef:
        """Write smooth parameter keys in the declared parameter range."""
        self._edit._parameter(parameter)
        first, *rest = [
            v.MotionKey(
                id=_id(), time=t, value=_range(y, parameter.minimum, parameter.maximum)
            )
            for t, y in self._times(keys)
        ]
        id = _id()
        self._reserve(("parameter", parameter.id))
        return self._curve_track(id, v.MotionTrackTargetProperty(key=v.PropertyKeyParameter(parameter=parameter.id)), first, rest)

    def mesh_appearance(
        self, mesh: Mesh, channel: v.MeshAppearanceChannel, keys: Mapping[float, float]
    ) -> TrackRef:
        """Write signed local offsets at motion frames. Zero preserves the pose."""
        self._edit._check(mesh, Mesh)
        if not isinstance(channel, v.MeshAppearanceChannel):
            raise TypeError("Expected a mesh appearance channel")
        first, *rest = [
            v.MotionKey(id=_id(), time=t, value=f32(y)) for t, y in self._times(keys)
        ]
        self._reserve(("mesh_appearance", mesh.id, channel.value))
        self._edit._uses_mesh_properties = True
        return self._curve_track(
            _id(), v.MotionTrackTargetProperty(key=v.PropertyKeyMeshAppearance(mesh=mesh.id, channel=channel)), first, rest
        )

    def _curve_track(
        self, id: str, target: v.MotionTrackTarget, first: v.MotionKey, rest: list[v.MotionKey]
    ) -> TrackRef:
        self._tracks.append(
            v.MotionTrack(
                id=id,
                target=target,
                initial=first,
                segments=tuple(
                    v.MotionSegment(
                        end=k,
                        curve=v.MotionCurveAutoSmooth(),
                        frame_step=v.MotionFrameStepOff(),
                    )
                    for k in rest
                ),
                fade_in=0,
                fade_out=0,
                extensions={},
            )
        )
        return TrackRef(self.id, id)

    def slot_color(
        self, slot: Slot, channel: v.SlotColorChannel, keys: Mapping[float, float]
    ) -> TrackRef:
        """Key one slot color component without replacing other components."""
        self._edit._check(slot, Slot)
        if not isinstance(channel, v.SlotColorChannel):
            raise TypeError("Expected a slot color channel")
        track = _id()
        commands = [
            v.CommandMotionCurve(
                clip=self.id,
                edit=v.MotionCurveEditWriteSlotColorKey(
                    slot=slot.id, channel=channel, track_id=track,
                    key_id=_id(), time=t, value=_range(y, 0, 1),
                ),
            )
            for t, y in self._times(keys)
        ]
        self._reserve(("slot_color", slot.id, channel.value))
        self._extra.extend(commands)
        return TrackRef(self.id, track)

    def bone(
        self, bone: Bone, channel: v.BoneChannel, keys: Mapping[float, float]
    ) -> TrackRef:
        """Write local offsets (degrees for rotation and shear) or scale multipliers."""
        self._edit._check(bone, Bone)
        if not isinstance(channel, v.BoneChannel):
            raise TypeError("Expected a BoneChannel")
        id = _id()
        commands = [
            v.CommandMotionCurve(
                clip=self.id,
                edit=v.MotionCurveEditWriteBoneKey(
                    bone=bone.id,
                    channel=channel,
                    track_id=id,
                    key_id=_id(),
                    time=t,
                    value=f32(y),
                ),
            )
            for t, y in self._times(keys)
        ]
        self._reserve(("bone", bone.id, channel.value))
        self._extra.extend(commands)
        return TrackRef(self.id, id)

    def sequence(self, mesh: Mesh, keys: Mapping[float, SequenceStep]) -> TrackRef:
        """Write hold or playback steps by author frame. Linked members share a track."""
        self._edit._check(mesh, Mesh)
        track = _id()
        commands: list[v.Command] = []
        for time, step in self._times(keys):
            if not isinstance(step, SequenceStep):
                raise TypeError("Expected a SequenceStep, e.g. hold(0) or loop(fps=12)")
            commands.append(v.CommandMotionCurve(
                clip=self.id,
                edit=v.MotionCurveEditWriteSequenceKey(
                    mesh=mesh.id, track_id=track, key=step._key(time)
                ),
            ))
        self._reserve(("sequence", mesh.sequence_source_id))
        self._extra.extend(commands)
        self._edit._uses_sequences = True
        return TrackRef(self.id, track)

    def draw_order(self, member: Mesh | Slot, keys: Mapping[float, int | None]) -> None:
        """Set one member at each frame. None clears it while preserving the others."""
        self._edit._check(member, Mesh if isinstance(member, Mesh) else Slot)
        commands = [
            v.CommandMotionCurve(
                clip=self.id,
                edit=v.MotionCurveEditWriteDrawOrder(member=member.id, time=t, value=value),
            )
            for t, value in self._times(keys)
        ]
        self._reserve(("order", member.id))
        self._extra.extend(commands)
        self._edit._uses_steps = True

    def attachment(
        self, slot: Slot, keys: Mapping[float, Placeholder | None]
    ) -> TrackRef:
        """Hold a slot placeholder or explicit hidden selection from each key."""
        self._edit._check(slot, Slot)
        id = _id()
        commands = [
            v.CommandMotionCurve(
                clip=self.id,
                edit=v.MotionCurveEditWriteSlotAttachment(
                    slot=slot.id,
                    placeholder_id=self._edit._placeholder(slot.id, p),
                    track_id=id,
                    key_id=_id(),
                    time=t,
                ),
            )
            for t, p in self._times(keys)
        ]
        self._reserve(("slot", slot.id))
        self._extra.extend(commands)
        return TrackRef(self.id, id)

    @steps
    def copy_attachment(
        self, track: Track, *, source_frames: tuple[float, float], at: float
    ) -> Steps[TrackRef]:
        """Copy the held state at start and changes through end, preserving elapsed seconds."""
        self._edit._check(track, Track)
        if track.kind != v.MotionTrackKind.ATTACHMENT or track.target_id is None:
            raise ValueError("Choose a direct attachment track")
        start, end = source_frames
        fps = track.motion.fps
        lo, hi = seconds(start, fps), seconds(end, fps)
        f32(at)

        def destination(frame: float) -> float:
            offset = frame - start
            return at + (offset if self.fps == fps else offset * self.fps / fps)

        destination_end = destination(end)
        if (
            not 0 <= start <= end
            or hi > f32(track.motion.duration)
            or at < 0
            or destination_end > self.end_frame
        ):
            raise ValueError("Copy interval exceeds source or destination")
        slots = yield lambda: self._edit._model.slots
        slot: Slot = slots.by_id(track.target_id)
        keys: Keys[Key] = yield lambda: track.keys
        points: dict[float, str | None] = {at: slot._record.setup_placeholder_id}
        previous = None
        for k in keys:
            if k.time > hi:
                break
            if k.time >= lo and k.time == previous:
                raise ValueError(f"Ambiguous attachment at {k.frame}")
            previous = k.time
            # A native f32 key at the boundary may round past it in author frames.
            if k.time <= lo:
                frame = at
            elif k.time == hi:
                frame = destination_end
            else:
                frame = destination(k.frame)
            if k.time > lo and frame in points:
                raise ValueError("Copied frames coincide")
            points[frame] = k.placeholder_id
        return self.attachment(
            slot,
            {
                f: None if id is None else slot.placeholders.by_id(id)
                for f, id in points.items()
            },
        )

    @steps
    def call(
        self, source: Motion, *, at: str, frames: Mapping[float, float]
    ) -> Steps[MotionCall]:
        """Reference an existing motion through a linear parent-to-source frame clock."""
        self._edit._check(source, Motion)
        if _name(at) in self._calls:
            raise ValueError(f"Duplicate motion call {at}")
        times = self._times(frames)
        if min(frames) != 0 or max(frames) != self.end_frame:
            raise ValueError("Cover both parent endpoints")
        mapped = [
            (
                x,
                seconds(
                    _range(y, 0, author_frame(source.duration, source.fps)), source.fps
                ),
            )
            for x, y in times
        ]
        fn = yield from _reusable_motion(source)
        presets = yield lambda: source.presets
        call = MotionCall(self, source, at, fn.id, mapped, tuple(presets))
        self._calls[at] = call
        return call

    def _commands(self) -> list[v.Command]:
        if any(not c._configured for c in self._calls.values()):
            raise ValueError("Apply presets once per motion call")
        return [
            v.CommandCreateMotion(
                value=v.MotionClip(
                    id=self.id,
                    name=self.name,
                    fps=self.fps,
                    duration=seconds(self.end_frame, self.fps),
                    looping=False,
                    restricted_beziers=False,
                    fade_in=0,
                    fade_out=0,
                    tracks=tuple(self._tracks),
                    track_order=(),
                    events=(),
                    extensions={},
                    meta_extensions={},
                )
            ),
            *self._extra,
        ]


def _target(a: Application) -> tuple[str, ...]:
    target = a.target
    key = target.get("key", {})
    kind = key.get("kind")
    if kind == "parameter":
        return ("parameter", key["parameter"])
    if kind in ("bone", "mesh_appearance", "slot_color"):
        field = {"bone": "bone", "mesh_appearance": "mesh", "slot_color": "slot"}[kind]
        return (kind, key[field], key["channel"])
    if kind == "selection":
        member = key["member"]
        if member["kind"] == "attachment":
            return ("slot", member["slot"])
        if member["kind"] == "sequence":
            return ("sequence", member["mesh"])
        return ("order", member.get("mesh", member.get("slot")))
    return ("native", repr(target))


class MotionCall:
    """One motion occurrence. Explicitly choose its target applications once."""

    def __init__(
        self,
        shot: MotionBuilder,
        source: Motion,
        id: str,
        definition: str,
        times: list[tuple[float, float]],
        presets: tuple[Application, ...],
    ):
        self._shot = shot
        self._source = source
        self.id = id
        self._definition = definition
        self._times = times
        self._presets = presets
        self._configured = False

    def apply_presets(self, *presets: Application) -> tuple[ApplicationRef, ...]:
        """Copy routing in argument order, keeping the source calculation live."""
        shot = self._shot
        shot._edit._open()
        if self._configured or not presets:
            raise ValueError("Choose at least one preset, once")
        for p in presets:
            shot._edit._check(p, Application)
            if p not in self._presets:
                raise ValueError(f"Invalid source preset {p.id}")
        shot._reserve(*map(_target, presets))
        if any(p.sequence_mesh_id is not None for p in presets):
            shot._edit._uses_sequences = True
        owner = "motion/" + shot.id
        curve = _id()
        shot._extra.append(
            v.CommandFunction(
                edits=(
                    v.FunctionEditAddCall(
                        owner=owner,
                        id=self.id,
                        function=self._definition,
                        arguments=(
                            v.FunctionArgument(
                                port="time", value=v.FunctionValueInput(input="time")
                            ),
                        ),
                    ),
                    v.FunctionEditApplyPreset(
                        owner=owner,
                        call=self.id,
                        source_instance=self._source.id,
                        presets=tuple(a.id for a in presets),
                    ),
                    *(
                        v.FunctionEditArgumentKey(
                            owner=owner,
                            call=self.id,
                            port="time",
                            axis="time",
                            curve=curve,
                            create=i == 0,
                            coordinate=x,
                            value=y,
                        )
                        for i, (x, y) in enumerate(self._times)
                    ),
                )
            )
        )
        self._configured = True
        return tuple(ApplicationRef(shot.id, f"{self.id}/{p.id}") for p in presets)


class Edit(_Graph):
    """Record intent against a Model. Only apply writes to a Draft."""

    def __init__(self, model: Model):
        super().__init__(self, "character")
        self._model = model
        self._closed = False
        self._changes: list[v.Command] = []
        self._moves: dict[tuple[str, str, str], float] = {}
        self._split: set[tuple[str, str]] = set()
        self._weights: set[str] = set()
        self._parameters: dict[str, v.ParameterCreateSpec] = {}
        self._graph: list[v.FunctionEdit] = []
        self._definitions: list[FunctionBuilder] = []
        self._motions: dict[str, MotionBuilder] = {}
        self._tables: dict[str, v.CommandEditMeshSequence] = {}
        self._uses_sequences = False
        self._uses_steps = False
        self._uses_mesh_properties = False

    def _check(self, ref: Ref, kind: type[Ref]) -> None:
        self._open()
        if not isinstance(ref, kind):
            raise TypeError(f"Expected {kind.__name__}")
        if ref._model != self._model:
            raise ValueError(f"Resolve {ref.id} from this Edit's Model")

    def _parameter(self, p: ParameterRef | Parameter) -> None:
        self._open()
        if isinstance(p, ParameterRef):
            if p._edit is not self:
                raise ValueError("Use a parameter created by this Edit")
        else:
            self._check(p, Parameter)

    def _placeholder(self, id: str, p: Placeholder | None) -> str | None:
        if p is None:
            return None
        self._check(p, Placeholder)
        if p.slot_id != id:
            raise ValueError(f"Select a placeholder from slot {id}")
        return p.id

    def create_parameters(
        self, *specs: v.ParameterCreateSpec
    ) -> Mapping[str, ParameterRef]:
        """Allocate stable IDs. Return references indexed by explicit runtime ID."""
        self._open()
        if not specs:
            raise ValueError("Supply one or more ParameterCreateSpec records")
        result: dict[str, ParameterRef] = {}
        ids = {p.id for p in self._parameters.values()}
        for spec in specs:
            if not isinstance(spec, v.ParameterCreateSpec):
                raise TypeError("Expected ParameterCreateSpec")
            key = spec.runtime_id
            id = spec.id if spec.id is not None else _id()
            if (
                not key
                or not key.strip()
                or key in self._parameters
                or key in result
                or _name(id) in ids
            ):
                raise ValueError("Provide a unique runtime ID and parameter ID")
            axis(spec.minimum, spec.maximum, default=spec.default_value)
            result[key] = ParameterRef(
                self,
                id,
                _name(spec.name),
                key,
                spec.minimum,
                spec.maximum,
                spec.default_value,
            )
            ids.add(id)
        self._parameters.update(
            {
                key: replace(spec, id=result[key].id)
                for key, spec in zip(result, specs, strict=True)
            }
        )
        return MappingProxyType(result)

    def sequence(
        self,
        mesh: Mesh,
        *,
        images: Sequence[str | v.MeshSequenceFrame],
        setup: int | None = None,
        redirects: Mapping[int, int] | None = None,
    ) -> None:
        """Set the ordered image asset IDs for a mesh before any key writes.

        Use MeshSequenceFrameExisting to retain previous frame identities.
        redirects maps removed indices to new indices for setup and Hold keys.
        An empty list removes an unused table. Stage one table per mesh per Edit.
        """
        self._check(mesh, Mesh)
        if mesh.id in self._tables:
            raise ValueError(f"Duplicate sequence table for {mesh.id}")
        if isinstance(images, (str, bytes)) or not isinstance(images, Sequence):
            raise TypeError("Supply an ordered sequence of image assets or frames")
        frames = tuple(
            v.MeshSequenceFrameImage(asset=_name(x)) if isinstance(x, str) else x
            for x in images
        )
        if setup is not None and not 0 <= setup < len(frames):
            raise ValueError("Setup must select a frame in the new table")
        self._tables[mesh.id] = v.CommandEditMeshSequence(
            mesh=mesh.id,
            edit=v.MeshSequenceEdit(
                frames=frames, setup=setup,
                redirects=tuple(
                    v.MeshSequenceRedirect(previous=i, destination=j)
                    for i, j in (redirects or {}).items()
                ),
            ),
        )
        self._uses_sequences = True

    def define(self, name: str, *, inputs: Mapping[str, v.Domain]) -> FunctionBuilder:
        self._open()
        fn = FunctionBuilder(self, name, inputs)
        self._definitions.append(fn)
        return fn

    def motion(self, name: str, *, fps: float, end_frame: float) -> MotionBuilder:
        self._open()
        if name in self._motions:
            raise ValueError(f"Duplicate motion {name}")
        motion = MotionBuilder(self, name, fps, end_frame)
        self._motions[name] = motion
        return motion

    def _weight(self, w: Signal | float) -> v.FunctionValue:
        if isinstance(w, Signal):
            return self._source(w, v.Unit.WEIGHT)
        return v.FunctionValueConstant(unit=v.Unit.WEIGHT, value=_range(w, 0, 1))

    def _output(self, s: Signal, u: v.Unit) -> v.FunctionValueOutput:
        source = self._source(s, u)
        if not isinstance(source, v.FunctionValueOutput):
            raise ValueError("Bind a character output")
        return source

    def _step_track(
        self, axis: Parameter | ParameterRef, target: v.StepTarget,
        keys: Mapping[float, v.StepValue],
    ) -> ApplicationRef:
        self._parameter(axis)
        id = _id()
        edits = [
            v.FunctionEditSetStep(
                id=id, property=target, axis=axis.id,
                coordinate=_range(x, axis.minimum, axis.maximum), value=value,
            )
            for x, value in _points(keys)
        ]
        self._graph.extend(edits)
        self._uses_steps = True
        return ApplicationRef(self.id, id)

    def attachment(
        self, slot: Slot, axis: Parameter | ParameterRef,
        keys: Mapping[float, Placeholder | None],
    ) -> ApplicationRef:
        """Hold placeholders on a parameter axis. None explicitly hides the slot."""
        self._check(slot, Slot)
        return self._step_track(axis, v.StepTargetAttachment(slot=slot.id), {
            x: v.StepValueAttachment(placeholder_id=self._placeholder(slot.id, p))
            for x, p in keys.items()
        })

    def sequence_frames(
        self, mesh: Mesh, axis: Parameter | ParameterRef, keys: Mapping[float, int]
    ) -> ApplicationRef:
        """Select zero-based frames directly on the shared sequence source."""
        self._check(mesh, Mesh)
        return self._step_track(axis, v.StepTargetSequence(mesh=mesh.sequence_source_id), {
            x: v.StepValueSequence(frame=i) for x, i in keys.items()
        })

    def draw_order(
        self, member: Mesh | Slot, axis: Parameter | ParameterRef, keys: Mapping[float, int]
    ) -> ApplicationRef:
        """Set stepped drawing priorities for one slot or independent mesh."""
        self._check(member, Mesh if isinstance(member, Mesh) else Slot)
        return self._step_track(axis, (
            v.StepTargetSlotOrder(slot=member.id) if isinstance(member, Slot)
            else v.StepTargetMeshOrder(mesh=member.id)
        ), {x: v.StepValueOrder(value=n) for x, n in keys.items()})

    def drive_slot_color(
        self, slot: Slot, channel: v.SlotColorChannel, signal: Signal | None
    ) -> None:
        """Set one slot component before motion. None restores its setup value."""
        self._check(slot, Slot)
        if not isinstance(channel, v.SlotColorChannel):
            raise TypeError("Expected a slot color channel")
        source = self._output(signal, v.Unit.WEIGHT) if signal is not None else None
        self._graph.append(v.FunctionEditSetSlotColor(
            slot=slot.id, channel=channel,
            source=v.FunctionOutput(call=source.call, output=source.output) if source else None,
        ))

    def drive_mesh_appearance(
        self, mesh: Mesh, channel: v.MeshAppearanceChannel, signal: Signal
    ) -> ApplicationRef:
        """Apply one signed Ratio before blend shapes and inherited appearance."""
        self._check(mesh, Mesh)
        if not isinstance(channel, v.MeshAppearanceChannel):
            raise TypeError("Expected a mesh appearance channel")
        src = self._output(signal, v.Unit.RATIO)
        id = _id()
        self._uses_mesh_properties = True
        self._graph.append(v.FunctionEditApplyMeshAppearance(
            id=id, mesh=mesh.id, channel=channel, call=src.call, output=src.output
        ))
        return ApplicationRef(self.id, id)

    def deform(
        self, mesh: Mesh, axis: Parameter | ParameterRef,
        keys: Mapping[float, Mapping[int, v.Vec2]]
    ) -> ApplicationRef:
        """Create sparse mesh-local offsets keyed by parameter coordinate and vertex ID."""
        self._check(mesh, Mesh)
        self._parameter(axis)
        rows = _points(keys)
        id, axis_id = _id(), _id()
        samples = tuple(
            v.BindingSample(id=_id(), value=_range(x, axis.minimum, axis.maximum))
            for x, _ in rows
        )
        edits: list[v.FunctionEdit] = [v.FunctionEditAddDeformGrid(
            id=id, mesh=mesh.id, axes=(v.BindingAxis(
                id=axis_id, parameter_id=axis.id, samples=samples
            ),)
        )]
        for sample, (_, offsets) in zip(samples, rows, strict=True):
            edits.append(v.FunctionEditSetDeformCell(
                id=id, samples={axis_id: sample.id},
                offsets=tuple(v.MeshVertexOffset(vertex_id=k, offset=o) for k, o in offsets.items())
            ))
        self._uses_mesh_properties = True
        self._graph.extend(edits)
        return ApplicationRef(self.id, id)

    def drive_bone(
        self, bone: Bone, channel: v.BoneChannel, signal: Signal, *, weight: Signal | float = 1.0
    ) -> ApplicationRef:
        """Apply an offset or scale factor to one component of the local pose."""
        self._check(bone, Bone)
        if not isinstance(channel, v.BoneChannel):
            raise TypeError("Expected a bone channel")
        if channel in (v.BoneChannel.X, v.BoneChannel.Y):
            unit = v.Unit.DISTANCE
        elif channel in (v.BoneChannel.SCALE_X, v.BoneChannel.SCALE_Y):
            unit = v.Unit.RATIO
        else:
            unit = v.Unit.DEGREES
        src = self._output(signal, unit)
        id = _id()
        self._graph.append(
            v.FunctionEditApplyBone(
                channel=channel,
                id=id,
                bone=bone.id,
                call=src.call,
                output=src.output,
                weight=self._weight(weight),
            )
        )
        return ApplicationRef(self.id, id)

    def drive(
        self,
        parameter: Parameter | ParameterRef,
        signal: Signal,
        *,
        blend: v.ExpressionBlend,
        weight: Signal | float = 1.0,
    ) -> ApplicationRef:
        """Apply Control for ADD/OVERWRITE or Ratio for MULTIPLY."""
        self._parameter(parameter)
        if not isinstance(blend, v.ExpressionBlend):
            raise TypeError("Expected ExpressionBlend")
        src = self._output(
            signal,
            v.Unit.RATIO if blend == v.ExpressionBlend.MULTIPLY else v.Unit.CONTROL,
        )
        id = _id()
        self._graph.append(
            v.FunctionEditApplyControl(
                id=id,
                parameter=parameter.id,
                call=src.call,
                output=src.output,
                blend=blend,
                weight=self._weight(weight),
            )
        )
        return ApplicationRef(self.id, id)

    @steps
    def drive_sequence(
        self,
        motion: Motion,
        mesh: Mesh,
        *,
        at: str,
        parameter: Parameter | ParameterRef,
        frames: Mapping[float, float],
    ) -> Steps[ApplicationRef]:
        """Map parameter coordinates to author frames of one existing sequence.

        Creates a Character call named at and routes only the chosen preset.
        No player is required. Motion and Slider writes may override it.
        """
        self._check(motion, Motion)
        self._check(mesh, Mesh)
        self._parameter(parameter)
        if _name(at) in self._calls:
            raise ValueError(f"Duplicate call {at}")
        presets = yield lambda: motion.presets
        preset = presets.for_sequence(mesh)
        fn = yield from _reusable_motion(motion)
        clock = _id()
        end = author_frame(motion.duration, motion.fps)
        points = [
            v.FunctionEditScalarKey(
                owner=self.id, call=clock, axis=parameter.id, unit=v.Unit.SECONDS,
                coordinate=_range(x, parameter.minimum, parameter.maximum),
                value=seconds(_range(y, 0, end), motion.fps),
            )
            for x, y in _points(frames)
        ]
        call = v.FunctionEditAddCall(
            owner=self.id, id=at, function=fn.id,
            arguments=(v.FunctionArgument(
                port="time", value=v.FunctionValueOutput(call=clock, output="value")
            ),),
        )
        route = v.FunctionEditApplyPreset(
            owner=self.id, call=at, source_instance=motion.id, presets=(preset.id,)
        )
        self._graph.extend((*points, call, route))
        self._calls.add(at)
        self._uses_sequences = True
        return ApplicationRef(self.id, f"{at}/{preset.id}")

    def disconnect_sequence(self, application: Application) -> None:
        """Remove one Character sequence application, retaining its call and motion."""
        self._check(application, Application)
        if application.instance_id != self.id or application.sequence_mesh_id is None:
            raise ValueError("Choose a Character sequence application")
        self._graph.append(v.FunctionEditRemoveDiscrete(id=application.id))
        self._uses_sequences = True

    def set_weight(self, application: Application, weight: Signal | float) -> None:
        """Change only this existing character application's weight."""
        self._check(application, Application)
        if (
            application.instance_id != "character"
            or "weight" not in application.record
            or application.id in self._weights
        ):
            raise ValueError("Choose one unmodified, weighted character application")
        self._graph.append(
            v.FunctionEditSetProperty(
                address=v.PropertyAddressApplicationWeight(application=application.id),
                source=self._weight(weight),
            )
        )
        self._weights.add(application.id)

    @steps
    def _local(self, m: Motion) -> Steps[WireMap]:
        root = yield lambda: self._model._root(m.id)
        uses = yield lambda: self._model._pages(
            v.QueryFunctionLocations, definition=root["definition"]
        )
        if len(uses) != 1 or uses[0]["instance"] != m.id or uses[0]["path"]:
            raise ValueError(f"Motion definition has other readers: {uses}")
        detail = yield lambda: self._model._detail(root["definition"])
        return detail["body"]

    @steps
    def _direct(self, key: Key, independent: bool) -> Steps[bool]:
        t = key.track
        self._check(t, Track)
        self._check(t.motion, Motion)
        tracks = yield lambda: t.motion.tracks
        if tracks.by_id(t.id) != t:
            raise ValueError(f"Resolve track {t.id} from the captured motion")
        body = yield lambda: self._local(t.motion)
        call = next((c for c in body["calls"] if c["id"] == t.id), None)
        if not call:
            raise ValueError(f"Cannot identify local track {t.id}")
        uses = yield lambda: self._model._pages(
            v.QueryFunctionLocations, definition=call["function_id"]
        )
        readers = yield lambda: self._model._pages(
            v.QueryFunctionCall,
            address=v.FunctionCallAddressPath(instance=t.motion.id, path=(t.id,)),
        )
        if (
            len(readers) != 1
            or readers[0].get("application") != t.id
            or readers[0]["kind"] != "application"
        ):
            raise ValueError(f"Cannot isolate track {t.id}. Inspect readers {readers}")
        if not uses or (len(uses) > 1 and not independent):
            raise ValueError(
                f"Shared or unknown track. Inspect paths {uses} or split a parameter track"
            )
        return len(uses) > 1

    def _move[T: Timed](
        self, key: T, keys: Keys[T], m: Motion, owner: str, frame: float | None
    ) -> float:
        identity = (m.id, owner, key.id)
        if identity in self._moves or not any(other == key for other in keys):
            raise ValueError(f"Invalid or repeated key {identity}")
        t = (
            key.time
            if frame is None
            else seconds(_range(frame, 0, author_frame(m.duration, m.fps)), m.fps)
        )
        for other in keys:
            if other.id == key.id:
                continue
            for at in (
                other.time,
                self._moves.get((m.id, owner, other.id), other.time),
            ):
                if (other.time - key.time) * (at - t) <= 0:
                    raise ValueError(f"Key would cross or coincide with {other.id}")
        self._moves[identity] = t
        return t

    @steps
    def set_key(
        self,
        key: Key,
        *,
        value: float,
        frame: float | None = None,
        make_independent: bool = False,
    ) -> Steps[None]:
        """Move one existing bone or parameter key. Opt in to splitting a shared parameter curve."""
        self._check(key, Key)
        t = key.track
        if isinstance(t.curve_target, v.MotionTrackTargetProperty) and isinstance(t.curve_target.key, v.PropertyKeyParameter):
            parameters = yield lambda: self._model.parameters
            p = parameters.by_id(t.curve_target.key.parameter)
            value = _range(value, p.minimum, p.maximum)
        elif not isinstance(t.channel, v.ChannelBone) or make_independent:
            raise ValueError(
                "Choose a parameter or bone key. Only parameter curves can split"
            )
        else:
            value = f32(value)
        split = yield lambda: self._direct(
            key, make_independent or (t.motion.id, t.id) in self._split
        )
        keys = yield lambda: t.keys
        time = self._move(key, keys, t.motion, t.id, frame)
        if split and (t.motion.id, t.id) not in self._split:
            self._changes.append(
                v.CommandMotionCurve(
                    clip=t.motion.id, edit=v.MotionCurveEditMakeIndependent(track=t.id)
                )
            )
            self._split.add((t.motion.id, t.id))
        self._changes.append(
            v.CommandMotionCurve(
                clip=t.motion.id,
                edit=v.MotionCurveEditMoveKeys(
                    value=(
                        v.MotionKeyMove(
                            key=v.MotionKeyRef(track_id=t.id, key_id=key.id),
                            point=v.MotionPoint(time=time, value=value),
                        ),
                    )
                ),
            )
        )

    @steps
    def set_sequence_key(
        self, key: Key, *, index: int | None = None, step: SequenceStep | None = None
    ) -> Steps[None]:
        """Update one unshared key in place. Supply index to preserve timing and mode,
        or step to replace playback settings. Indices refer to the staged frame table.
        """
        self._check(key, Key)
        track = key.track
        if track.kind != v.MotionTrackKind.SEQUENCE or track.target_id is None:
            raise ValueError("Choose a sequence key")
        if (index is None) == (step is None):
            raise ValueError("Choose exactly one of index or step")
        if step is not None:
            if not isinstance(step, SequenceStep):
                raise TypeError("Expected a SequenceStep")
            value = replace(step._key(key.time), id=key.id)
        else:
            assert index is not None
            value = replace(key.sequence, index=index)
        yield lambda: self._direct(key, False)
        keys = yield lambda: track.keys
        self._move(key, keys, track.motion, track.id, None)
        self._changes.append(v.CommandMotionCurve(
            clip=track.motion.id,
            edit=v.MotionCurveEditWriteSequenceKey(
                mesh=track.target_id, track_id=track.id, key=value
            ),
        ))
        self._uses_sequences = True

    @steps
    def set_attachment(self, key: Key, placeholder: Placeholder | None) -> Steps[None]:
        """Replace an existing unique switch without inserting a new key."""
        self._check(key, Key)
        t = key.track
        if t.kind != v.MotionTrackKind.ATTACHMENT or t.target_id is None:
            raise ValueError("Choose an attachment key")
        id = self._placeholder(t.target_id, placeholder)
        yield lambda: self._direct(key, False)
        keys = yield lambda: t.keys
        self._move(key, keys, t.motion, t.id, None)
        self._changes.append(
            v.CommandMotionCurve(
                clip=t.motion.id,
                edit=v.MotionCurveEditWriteSlotAttachment(
                    slot=t.target_id,
                    placeholder_id=id,
                    time=key.time,
                    track_id=t.id,
                    key_id=key.id,
                ),
            )
        )

    @steps
    def set_clock_key(
        self, key: ClockKey, *, source_frame: float, frame: float | None = None
    ) -> Steps[None]:
        """Retime one unshared call. Horizontal frames belong to its parent."""
        self._check(key, ClockKey)
        c = key.occurrence
        body = yield lambda: self._local(c.motion)
        if len(c.path) != 1:
            raise ValueError(f"Nested clock belongs to another definition: {c.path}")
        driver = c._call["arguments"]["time"]["call_id"]
        uses = yield lambda: self._model._pages(
            v.QueryFunctionLocations, definition=key.definition
        )
        readers = yield lambda: self._model._pages(
            v.QueryFunctionCall,
            address=v.FunctionCallAddressPath(instance=c.motion.id, path=(driver,)),
        )
        if (
            len(uses) != 1
            or len(readers) != 1
            or readers[0].get("kind") != "argument"
            or readers[0].get("call") != c.id
            or readers[0].get("port") != "time"
            or any(o["call_id"] == driver for o in body["outputs"])
        ):
            raise ValueError(f"Shared clock: {uses}, readers {readers}")
        value = seconds(
            _range(source_frame, 0, author_frame(key._duration, key._fps)), key._fps
        )
        occurrences = yield lambda: c.motion.calls
        if occurrences.by_path(c.path) != c:
            raise ValueError(f"Resolve call {c.path} again")
        clock = yield lambda: c.clock
        t = self._move(key, clock.keys, c.motion, key.definition, frame)
        self._graph.append(
            v.FunctionEditMoveKey(
                definition=key.definition, key=key.id, coordinate=t, value=value
            )
        )

    @steps
    def apply(self, draft: Draft) -> Steps[tuple[WireMap, ...]]:
        """Check dependencies and submit one atomic batch. Recover lost replies with recover_call."""
        self._open()
        m = self._model
        if not isinstance(draft, Draft):
            raise TypeError("Expected a Draft")
        if draft.session is not m._session:
            raise ValueError("Use a Draft in the same Session")
        draft._ready()
        expected = draft.source
        if (
            expected != m.source.value
            if isinstance(m.source, v.QuerySourceDraft)
            else expected.base != m.version or expected.sequence != 0
        ):
            raise SdkFailure("STALE_SOURCE", "Rebuild this Edit from draft.model")
        if any(not d._exports for d in self._definitions):
            raise ValueError("Export each definition before applying")
        caps = yield m._session.runtime.capabilities
        if self._uses_steps and "parameter_steps" not in caps:
            raise SdkFailure("UNSUPPORTED_OPERATION", "parameter_steps")
        if self._uses_mesh_properties and "mesh_property_keys" not in caps:
            raise SdkFailure("UNSUPPORTED_OPERATION", "mesh_property_keys")
        if self._uses_sequences and "mesh_sequences_v1" not in caps:
            raise SdkFailure("UNSUPPORTED_OPERATION", "mesh_sequences_v1")
        if self._graph or any(m._calls for m in self._motions.values()):
            required = {"function_values", "function_inspection"}
            if any(isinstance(e, v.FunctionEditApplyBone) for e in self._graph):
                required.add("function_bone_channels")
            if any(isinstance(e, v.FunctionEditSetSlotColor) for e in self._graph):
                required.add("function_slot_color")
            if self._weights:
                required.add("function_properties")
            if missing := required.difference(caps):
                raise SdkFailure("UNSUPPORTED_OPERATION", str(sorted(missing)))
        if self._calls:
            root = yield lambda: m._root("character")
            detail = yield lambda: m._detail(root["definition"])
            if used := self._calls.intersection(
                c["id"] for c in detail["body"]["calls"]
            ):
                raise ValueError(f"Character call IDs in use: {used}")
        if self._parameters:
            parameters = yield lambda: m.parameters
            ids = {s.id for s in self._parameters.values()}
            for p in parameters:
                if p.id in ids or p.runtime_id in self._parameters:
                    raise ValueError(f"Parameter already exists: {p.runtime_id}")
        commands: list[v.Command] = [
            v.CommandCreateParameter(spec=s) for s in self._parameters.values()
        ]
        commands.extend(self._tables.values())
        if self._graph:
            commands.append(v.CommandFunction(edits=tuple(self._graph)))
        if self._motions:
            motions = yield lambda: m.motions
            if names := set(self._motions).intersection(x.name for x in motions):
                raise ValueError(f"Motion names in use: {names}")
            for motion in self._motions.values():
                commands.extend(motion._commands())
        commands.extend(self._changes)
        if (
            any(
                isinstance(cmd, v.CommandMotionCurve)
                and isinstance(cmd.edit, v.MotionCurveEditWriteSlotAttachment)
                for cmd in commands
            )
            and "slot_attachment_keys" not in caps
        ):
            raise SdkFailure("UNSUPPORTED_OPERATION", "slot_attachment_keys")
        if not commands:
            raise ValueError("Nothing to apply")
        if draft.source != expected:
            raise SdkFailure("STALE_SOURCE", "Draft changed during validation")
        self._closed = True
        try:
            return (yield lambda: draft.apply(*commands))
        except SdkFailure:
            self._closed = False
            raise
