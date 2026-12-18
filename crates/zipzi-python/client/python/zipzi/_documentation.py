"""Bounded offline help derived from the installed public Python objects."""

from dataclasses import dataclass
from collections.abc import Mapping
from enum import Enum
import inspect
import sys
from types import ModuleType
from typing import Any, TypeAliasType, cast, is_typeddict


# The reference renderer reads this literal without importing the installed client.
_TASKS = {
    "Session.model": ("guide.md", "Inventory motions before keys. Refresh after publication."),
    "Draft.model": ("diagnostics.md", "Resolve IDs again after each Draft write."),
    "animation.Model": ("guide.md", "Start with describe(), then motions and slots. Restart stale reads."),
    "animation.Motion": ("animation.md", "Check tracks and calls. Pass author frames to at()."),
    "animation.Track": ("animation.md", "Read keys by ID. Native time is in seconds."),
    "animation.Key": ("diagnostics.md", "Save the motion, track and key IDs before reopening."),
    "animation.Key.sequence": ("frame-animation.md", "Read the playback mode, index and delay in seconds."),
    "animation.SequencePose": ("frame-animation.md", "Check slots and drawables separately for visibility."),
    "animation.SequenceStep": ("frame-animation.md", "Pass playback FPS or choose hold(index)."),
    "animation.hold": ("frame-animation.md", "Use a zero-based frame index."),
    "animation.loop": ("frame-animation.md", "Set the clip duration to cover the desired cycles."),
    "animation.Mesh": ("frame-animation.md", "Check sequence_frame_count before fetching geometry."),
    "animation.Edit.sequence": ("frame-animation.md", "Use existing indices to preserve Hold references."),
    "animation.Edit.set_sequence_key": ("frame-animation.md", "Update an existing unshared playback key."),
    "animation.Edit.drive_sequence": ("frame-animation.md", "Choose one preset by mesh and map parameter values to author frames."),
    "animation.Edit.disconnect_sequence": ("frame-animation.md", "Find the application by ID on the current model."),
    "animation.Presets.for_sequence": ("frame-animation.md", "Linked meshes share the source track."),
    "animation.MotionBuilder.sequence": ("frame-animation.md", "Key by author frame. Use mesh_sequences_v1."),
    "values.CommandEditMeshSequence": ("frame-animation.md", "Use mesh_sequences_v1 for frame table edits."),
    "values.MeshSequenceEdit": ("frame-animation.md", "Redirect removed frame references explicitly."),
    "values.MotionCurveEditWriteSequenceKey": ("frame-animation.md", "Use clip-local seconds for key times."),
    "values.SequenceKey": ("frame-animation.md", "Native time and delay are seconds."),
    "values.SequenceMode": ("frame-animation.md", "Reverse modes count from the last image."),
    "animation.Slot": ("rig.md", "Resolve placeholders per slot, then inspect sampled members."),
    "animation.Definition": ("functions.md", "Read detail() for units and locations() for shared paths."),
    "animation.Edit": ("functions.md", "Bind within one source and apply once to a ready Draft."),
    "animation.Edit.set_key": ("diagnostics.md", "Check curve sharing before moving an existing key."),
    "animation.FunctionBuilder": ("functions.md", "Export explicit ports. A value port cannot be sampled as an axis."),
    "animation.MotionBuilder": ("animation.md", "Author frames include the endpoint. Avoid repeated targets."),
    "animation.MotionBuilder.parameter": ("functions.md", "Ease a parameter track with a preset or Bézier handles after edit.apply(draft)."),
    "animation.MotionBuilder.call": ("functions.md", "Cover both clock endpoints and choose presets once."),
    "animation.Pose": ("diagnostics.md", "Check clip_selection_v1 and clip_trace_v1 before isolating a write."),
    "animation.Frame": ("diagnostics.md", "Compare collected fields by stable ID with an absolute tolerance."),
    "values.QueryMotionSummaries": ("guide.md", "Follow next_offset, then QueryMotionTracks."),
    "values.QueryMotionTracks": ("animation.md", "QueryMotionKeys reads direct keys. Inspect nested calls separately."),
    "values.QueryFunctionCatalog": ("functions.md", "Page definitions, then query locations at the same source."),
    "values.SampleInputClip": ("diagnostics.md", "Use seconds or author frames on the editing baseline."),
    "values.ClipSelection": ("diagnostics.md", "Choose tracks or independent call subtrees once."),
    "values.ParameterCreateSpec": ("functions.md", "Use unique explicit runtime IDs for animation controls."),
}

@dataclass(frozen=True)
class _Field:
    annotation: Any


def _members(target: Any) -> Mapping[str, Any]:
    if isinstance(target, type):
        members = {
            name: member
            for base in reversed(target.__mro__)
            for name, member in vars(base).items()
        }
        # Expose typed instance namespaces without constructing a Runtime.
        module = vars(sys.modules[target.__module__])
        for name, annotation in inspect.get_annotations(target).items():
            member = (
                module.get(annotation) if isinstance(annotation, str) else annotation
            )
            if name not in members:
                members[name] = (
                    member if isinstance(member, type) else _Field(annotation)
                )
        return members
    if isinstance(target, ModuleType):
        return vars(target)
    return {}


@dataclass(frozen=True)
class ApiDescription:
    """One help entry and a page of child paths; format() performs no host IO."""

    path: str
    signature: str
    documentation: str
    children: tuple[str, ...]
    next_offset: int | None

    def format(self) -> str:
        """Render this entry without expanding children or referenced types."""
        lines = [self.path + self.signature, "", self.documentation]
        if self.children:
            lines += ["", "Children:", *self.children]
        if self.next_offset is not None:
            lines += [
                "",
                f"More children: describe({self.path!r}, offset={self.next_offset})",
            ]
        return "\n".join(lines)


def describe(
    path: str = "zipzi", *, offset: int = 0, limit: int = 32
) -> ApiDescription:
    """Read installed help without a host, native backend or network.

    Paths include Session.query, Snapshot.records, results.SaveReceipt and
    values.CommandCreateParameter. Enumerate values or a union's subclasses
    using children; next_offset continues the same entry. Each page has at most
    64 children. Ordinary help(object) and inspect.signature(object) also work.
    """
    import zipzi

    if not isinstance(path, str):
        raise TypeError("Expected a public API path")
    if (
        type(offset) is not int
        or offset < 0
        or type(limit) is not int
        or not 1 <= limit <= 64
    ):
        raise ValueError("Expected offset >= 0 and limit in 1..64")
    parts = path.split(".")
    if parts[0] != "zipzi":
        parts.insert(0, "zipzi")
    target: Any = zipzi
    visited = ["zipzi"]
    for part in parts[1:]:
        if not part or part.startswith("_"):
            raise KeyError(
                f"Unknown public API path {path!r}; use describe({'.'.join(visited)!r}).format() to list public children."
            )
        namespace = _members(target)
        allowed: Any = namespace.get("__all__")
        if part not in namespace or (allowed is not None and part not in allowed):
            raise KeyError(
                f"Unknown public API path {path!r}; use describe({'.'.join(visited)!r}).format() to list public children."
            )
        target = namespace[part]
        visited.append(part)
    canonical = ".".join(parts)
    namespace = _members(target)
    if isinstance(target, ModuleType):
        names = list(namespace.get("__all__", ()))
    elif isinstance(target, type) and issubclass(target, Enum):
        names = list(target.__members__)
    elif is_typeddict(cast(Any, target)):
        # Responses are immutable mappings, so dict mutation methods are not API entries.
        names = []
    elif isinstance(target, type):
        names = [
            name
            for name, member in namespace.items()
            if not name.startswith("_")
            and (
                callable(member) or isinstance(member, (property, classmethod, _Field))
            )
        ]
        # Sum types expose concrete constructors without a parallel API catalog.
        names += [
            name
            for name in zipzi.values.__all__
            if isinstance(child := vars(zipzi.values)[name], type)
            and target in child.__bases__
        ]
    else:
        names = []
    children = sorted(
        {
            (
                "zipzi.values." + name
                if name not in namespace
                else canonical + "." + name
            )
            for name in names
        }
    )
    target = cast(Any, target)
    try:
        signature = str(inspect.signature(target)) if callable(target) else ""
    except (TypeError, ValueError):
        signature = ""
    # A classmethod descriptor is resolved only after lookup in an allowed namespace.
    if isinstance(target, classmethod):
        target = cast(Any, target).__func__
        signature = str(inspect.signature(target))
    documentation = (
        inspect.getdoc(target) or "See the installed guide and related value types."
    )
    if isinstance(target, Enum):
        documentation = f"Value: {target.value!r}\n\n" + documentation
    elif isinstance(target, TypeAliasType):
        documentation = f"{target.__name__} = {target.__value__}"
    elif isinstance(target, _Field):
        documentation = f"Instance attribute. Type: {target.annotation}"
    if isinstance(target, type) and "__annotations__" in namespace:
        annotations = inspect.get_annotations(target)
        if annotations:
            documentation += "\n\nField types:\n" + "\n".join(
                f"{name}: {annotation}"
                for name, annotation in annotations.items()
                if not name.startswith("_")
            )
    public = canonical.removeprefix("zipzi.")
    task = _TASKS.get(public) or _TASKS.get(public.rpartition(".")[0])
    if task:
        page, hint = task
        documentation += f"\n\n{hint} See docs/{page}."
    end = offset + limit
    return ApiDescription(
        canonical,
        signature,
        documentation,
        tuple(children[offset:end]),
        end if end < len(children) else None,
    )
