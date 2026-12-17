"""Compile scoped authoring intent to a single atomic Draft batch."""

from __future__ import annotations
from collections.abc import Mapping
from dataclasses import dataclass, field, replace
from types import MappingProxyType
from uuid import uuid4

from .. import values as v
from .._errors import SdkFailure
from .._kernel import Draft, WireMap
from ._model import (
    Bone,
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
        self._tracks.append(
            v.MotionTrack(
                id=id,
                target=v.MotionTrackTargetParameter(parameter_id=parameter.id),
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

    def _commands(self) -> list[v.Command]:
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


class Edit(_Graph):
    """Record intent against a Model. Only apply writes to a Draft."""

    def __init__(self, model: Model):
        super().__init__(self, "character")
        self._model = model
        self._closed = False
        self._parameters: dict[str, v.ParameterCreateSpec] = {}
        self._graph: list[v.FunctionEdit] = []
        self._definitions: list[FunctionBuilder] = []
        self._motions: dict[str, MotionBuilder] = {}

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

    def rotate(
        self, bone: Bone, signal: Signal, *, weight: Signal | float = 1.0
    ) -> ApplicationRef:
        """Apply a Degrees offset to the incoming local bone pose."""
        self._check(bone, Bone)
        src = self._output(signal, v.Unit.DEGREES)
        id = _id()
        self._graph.append(
            v.FunctionEditApplyRotation(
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
        if self._graph:
            required = {"function_values_v5", "function_inspection_v5"}
            if any(isinstance(e, v.FunctionEditApplyRotation) for e in self._graph):
                required.add("function_rotation_v5")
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
        if self._graph:
            commands.append(v.CommandFunction(edits=tuple(self._graph)))
        if self._motions:
            motions = yield lambda: m.motions
            if names := set(self._motions).intersection(x.name for x in motions):
                raise ValueError(f"Motion names in use: {names}")
            for motion in self._motions.values():
                commands.extend(motion._commands())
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
