# Authoring with Python

This guide and [executable recipes](recipes.py) ship with the installed client.
Requires CPython 3.14. Install `zipzi` for an Editor connection; install the
matching `zipzi-native` as well for Local execution.

New users: start with [installation and first run](getting-started.md), then
[ownership and lifetimes](lifecycle.md). This guide focuses on task workflows.

| What you want to do | Starting point |
| --- | --- |
| Discover animation on a character | [Inventory](#inventory-an-unfamiliar-project), [blink](animation.md#find-a-blink), [skin](rig.md#resolve-an-eye-slot) |
| Animate image changes | [Switch slot attachments](frame-animation.md) |
| Apply a curve or reference a timed action | [Functions and motion calls](functions.md) |
| Ease a turn without adding keys | [Parameter presets and smoothstep](functions.md#ease-a-parameter-track) |
| Compare snapshots or diagnose an inactive write | [Trace and repair](diagnostics.md) |
| Open an existing project in a background session | [Open or attach by path](#open-a-project-by-path-in-the-background) |
| Build or refine a PSD mesh | [Generate and preview topology](#generate-and-preview-a-psd-layer-mesh) |
| Create a bone chain, switch a skin or key an FK pose | [Bones, slots and skins](rig.md) |
| Bind artwork or adjust individual vertex weights | [Skinning and vertex weights](skinning.md) |
| Shape a bone curve, verify a subframe and deliver frames or a movie | [Runnable clip workflow](animation.md) |
| Identify a bone in an observation PNG and redraw its chain | [Pick a bone by pixel](#pick-a-bone-from-a-png-and-preview-its-chain) |
| Inspect the deformation driving a visible result | [Bone and weight diagnostics](#inspect-a-posed-mesh-and-its-driving-bones) |

## Inventory an unfamiliar project

Local or Connected, read-only. Start with an open Session. To load a file,
use [`session.open(path)`](getting-started.md#inspect-an-existing-project)
on a new Session or import [`open_or_attach` from zipzi.docs.recipes](#open-a-project-by-path-in-the-background).
To verify a save in your own scratch Session, reopen there. Opening the
same path in a second Session while the first owns it raises `PROJECT_BUSY`.

The inventory reads summaries before key data and keeps one source across
pages. A model with zero parameters
can still move through bones, slot attachments and mesh image sequences.

<!-- example: inventory -->
```python
from zipzi import values as v

model = session.model
summary = model.describe()
print(summary.counts, summary.capabilities)
for mesh in model.meshes:
    if mesh.sequence_frame_count:
        print(mesh.name, mesh.id, mesh.sequence_frame_count, mesh.sequence_source_id)
for bone in model.bones.tree():
    print(bone.name, bone.id, bone.parent_id)
for motion in summary.motions:
    print(motion.name, motion.id, motion.fps, motion.track_count)
    for track in motion.tracks:
        print(track.kind, track.target_id, track.channel, track.curve_target)
        if track.kind == v.MotionTrackKind.ATTACHMENT:
            slot = model.slots.by_id(track.target_id)
            print(slot.name, slot.options(), tuple(slot.placeholders))
    if "function_inspection" in summary.capabilities:
        print([(call.path, call.definition) for call in motion.calls])
```

Parameter, bone, constraint and slot color tracks all report
`v.MotionTrackKind.NUMERIC`. Inspect `track.channel` for a rig binding
and `track.curve_target` for a property binding.

Use `track.keys` to inspect key times and values. For the original intervals
and binding, call `track.data()` or `motion.track_data(motion.tracks)`.
The latter reads multiple direct tracks in request order. A numeric
`v.TrackData` has `content.initial`, `content.before_first` and
`content.segments`. Each segment carries the right endpoint, the outgoing
curve of the preceding key and its frame step. A Bézier segment retains
both controls in clip-local seconds and channel units. Key IDs are local
to each track, even for shared definitions.

At the command level, `v.QueryMotionTrackData` takes a clip ID, a tuple of
unique direct track IDs, an offset and a limit from 1 to 256. Start at zero
and use the returned `next_offset` until it is `None`. Each interval consumes
one position, as does each discrete key, single-key curve or allocated empty
track. Consecutive numeric pages share a boundary key. Pass the first
response's source on every subsequent request. Restart the read if the
published version or Draft sequence changes. The high-level methods handle
pagination and check the repeated boundary.

For a `v.MotionTrackKind.WARP` track, `track.target_id` identifies the deformer.
Each `key.record` in `track.keys` is a `v.WarpKey`. Read its row-major
`offsets` in local units and its optional `bezier` controller. For example,
`track.keys.at_frame(15).record` returns the lattice authored at frame 15
when that key exists.

Zero direct tracks can mean nested calls. Check their applications before
choosing a source. For ambiguous names use `model.bones.match("*")`, then
`model.bones.by_id(id)`. After STALE_SOURCE restart from a fresh model.
Never pass a publication's bone directly to a candidate. Keep `bone.id` and
use `candidate.bones.by_id(bone.id)` for `candidate.motions[name].at(0).sample`.
List `model.meshes` first and request `mesh.record()` only for geometry.

## Write direct tracks

`MotionBuilder.parameter`, `mesh_appearance`, `bone` and `slot_color` collect
whole numeric tracks in call order. A motion containing only these tracks
produces one `CommandCreateMotion` outcome, independent of the number of
keys. Parameter and mesh tracks start with Auto Smooth. Bone and Slot
tracks start linear. All numeric tracks use the same interval types.
The `before_first` policy controls contribution before the first key.
`BeforeFirst.INACTIVE` leaves lower layers untouched (bone, Slot and
constraint defaults). `BeforeFirst.EVALUATE` evaluates the first interval
(parameter and mesh defaults). Bone scale uses factors, other
bone channels use offsets and Slot colors use absolute values in [0, 1].
An attachment switch or draw-order change can add separate commands.

For an existing motion, read and replace just the tracks you want to
change. This example sets a bone rotation's first value to five degrees
and keeps its other keys, controls and IDs.

```python
from dataclasses import replace
from zipzi import values as v

model = session.model
motion = model.motions.by_id(motion_id)
track = motion.tracks.by_id(rotation_track_id)
data = track.data()
assert isinstance(data.content, v.TrackContentNumeric)
initial = replace(data.content.initial, value=5.0)
edit = model.edit()
edit.replace_tracks(motion, {track: replace(data.content, initial=initial)})
with session.draft("Adjust rotation") as draft:
    edit.apply(draft)
```

For a fitted curve, replace each segment's `curve` with
`v.MotionCurveBezier(control1=..., control2=...)`. The two `v.MotionPoint`
times use clip-local seconds. Keep the first-key policy, binding and endpoint
IDs. For a small change to an existing Bézier interval use
`edit.set_handles(track, end_key_id=key.id, controls=((10, 2), (20, 5)))`.
Here the pairs use **frames** and values. `edit.set_key` also accepts Slot
color and constraint keys. Resolve all inputs from the same model.

A new bone Bézier uses the same continuous cubic as a parameter curve.
Imported `MotionCurveUniformCubic` intervals retain both controls and evaluate
ten straight edges in parameter order. Editing an imported handle keeps that
rule. Changing the interval to `MotionCurveBezier` can change intermediate
poses. A shape-preserving split of a sampled curve keeps its actual points
as `MotionCurveSampled` intervals. Preserve these intervals when editing
another part of the track.

For a Spine-ready bone ease, apply `MotionCurveEditEasingPreset`. It writes
a `MotionCurveUniformCubic` with the preset's control points. The segment
uses ten straight edges, keeps no preset tag and can be exported directly.
This works with either value of `restricted_beziers`. Restricting a continuous
Bézier only locks its time handles. Strict Spine export still flags the interval.

To check a Cubism runtime package without writing files, use the same
published or draft source for the check and the export. The report includes
model and companion file issues. Use related IDs to find the owning clip or
binding when the issue refers to a nested object.

```python
with session.preflight_export(v.ExportFormat.RUNTIME, source=source) as job:
    report = job.wait()
for issue in report.issues:
    print(issue.stage, issue.code, issue.object_id, issue.related_ids, issue.message)
```

To sample continuous cubics on export, pass `bake=True` to both
`session.preflight_export(v.ExportFormat.SPINE, source=source, bake=True)`
and `session.export(path, v.ExportFormat.SPINE, source=source, bake=True)`
with the same frozen source. Both default to strict mode. Review the report
before exporting. Final-pose baking of unsupported rigs can flatten the
hierarchy and retain only the default skin. The source document stays intact.

`edit.edit_tracks(motion, *changes)` accepts `TrackChangeCreate`,
`TrackChangeReplaceContent`, `TrackChangeDelete` and `TrackChangePatch`.
Pass an existing key or interval edit to the patch. Put simultaneous
cross-track moves in one `MotionCurveEditMoveKeys`. Deletion removes the
direct application. Shared edits default to `TrackSharing.REJECT`. Choose
`LINKED` to affect all uses of a shared parameter curve or `INDEPENDENT`
to detach the selected use first. An instance path through another motion
must be edited at its source. A stale source requires fresh reads.

The low-level command is `v.CommandMotionTracks(clip=motion.id,
changes=tuple(changes), sharing=v.TrackSharing.REJECT)`. It takes at most
4,096 changes and one million work units per command. Work counts keys,
explicit sample points, nine samples per Bézier interval, referenced patch
keys and variable-size deformation or ordering entries. The transport
also limits control frames to 16 MiB. For an Edit containing one track
command, the client splits large requests between complete changes in
the same Draft. Oversized individual changes fail before submission.
An accepted failure discards the draft. Publish once for one undo step.
The result tuple counts submitted commands, including any split batches.

## Generate and preview a PSD layer mesh

Import the PSD with `session.import_project(path, v.ImportFormat.PSD)` and wait
for the Job. Ungrouped layers belong to the enabled `PSD` Part and can be
rigged there. Select the raster layer by its mesh ID. Each imported layer has a
dedicated image, which can be smaller than the PSD canvas. Duplicate layer names
are valid. The installed `psd_layer_remesh` recipe reads the selected mesh and
its image at one source, extracts every fourth RGBA byte, and calls
`runtime.generate_mesh` with the texture dimensions. The alpha rows run
top-down. Generated positions use image pixels from the bottom left.

List layers with `session.query(v.QueryMeshSummaries(offset=0, limit=128))`.
Each page's `value["records"]` includes the mesh address and metadata, including
`base_bounds` in the mesh's authoring space. Reuse the first page's source and
advance using `value["next_offset"]` until it is `None`. Fetch a particular mesh
with `QueryObjects` when you need its vertices or skinning.

This example previews two fills from the same published geometry. Each trial
runs in a disposable Draft. The remesh command maps normalized UVs through the
original triangles into the layer's authored positions. This accounts for
layer offsets and the model origin. Read the candidate or render it before
choosing the command to publish.

<!-- example: preview-layer-topology -->
```python
from zipzi import values as v
from zipzi.docs.recipes import psd_layer_remesh

source = session.source
query = v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),))
candidates = {}
previews = {}
for fill in ("graded_poisson", "simple_triangles"):
    command = psd_layer_remesh(session, mesh_id, source=source,
                               settings={"fill_algorithm": fill, "edge_spacing": 8, "interior_spacing": 12})
    with session.draft("Preview layer mesh", expected=source.value) as trial:
        trial.apply(command)
        previews[fill], = trial.query(query).records(v.Mesh)
        trial.cancel()
    candidates[fill] = command

with session.draft("Apply selected layer topology", expected=source.value) as draft:
    draft.apply(candidates[chosen_fill])
```

For a posed preview, apply the candidate and any trial binding in the same Draft.
Pass `source=v.QuerySourceDraft(value=trial.source)` to `session.samples` or
`session.observe`. A topology overlay with `wireframe=True, strain=True` shows
triangle stretch. Compare the silhouette and the width across a hair tip at
rest and after bending. A rigid blade can keep its original two triangles.

The recipe clips the generated contour to the source image. It assigns fresh
vertex IDs for a full rebuild. Native remeshing transfers base and keyform
positions by UV, preserves an exact old vertex match where supported, and seeds
weights and skeletal deform channels from the source triangles. Removing a vertex
referenced by a deform key or Glue endpoint rejects the Draft. To add triangles
to an already animated layer, call `psd_layer_remesh(..., stage="interior")`.
This keeps the source contour and all existing vertex IDs. New vertices sample
the authored surface, weights and offsets by UV. Check the bent pose before
publishing the candidate.

Use `preset="soft_alpha"` with `runtime.generate_mesh` or `psd_layer_remesh`
for mist and soft hair edges. It uses alpha threshold 2, wrap 20 and margin 6
in source pixels with the default mesh units. Wrap can close small holes or
bridge nearby islands. The allowed wrap range is 0 to 64.

For Spine export, pass `spine_compatible=True` to `psd_layer_remesh` or
`settings={"spine_compatible": True}` to `runtime.generate_mesh`. This fills
enclosed holes in the tracing mask and checks for one boundary per
edge-connected island. Separate islands are allowed. Transparent texels stay
transparent. The interior stage rejects existing holes because it preserves
the contour. Rebuild the outline before animating the layer. Check the
result with Spine preflight for other export restrictions.

For a new contour that extends beyond an existing one, pass
`extend_outline=True` to `psd_layer_remesh`. Outside the old outline,
positions extend from the nearest source triangle and skin weights are
sampled at its nearest edge. To apply an outpainted texture, use
`outpaint_psd_layer(session, draft, mesh_id, rgba, margins=(left, top, right, bottom), settings={})`
inside a Draft context. Keep the old image at pixel offset `(left, top)` in the
replacement. The recipe pads the existing UVs before replacing the pixels,
then extends the mesh. Rebuilding still requires preserving referenced vertices.

Full and interior remesh commands can preserve holes and disconnected islands.
For these surfaces the triangles encode every boundary in the saved mesh.
Manual outline editing still requires a single boundary.

`generate_mesh` accepts `edges`, `interior` and `full` stages. The edge layouts
are `single`, `double` and `triple`. Fill choices are `graded_poisson`,
`simple_triangles`, `adaptive_quadtree`, `triangle_fractal` and `contour_paving`.
Use `zipzi.describe("Runtime.generate_mesh")` for the signature and host
capability. [Executable layer recipe](recipes.py)

Mesh generation uses the `editor_mesh_generate_job` capability. The host runs
the job in the background while `runtime.generate_mesh()` waits for its result.

## Find an API without starting a host

Browse the [generated API reference](reference/index.md) for methods and
overloads, read-only response fields, and domain types with constructor defaults
and enum members. The reference is included in the installed package:

```python
from importlib.resources import files

print(files('zipzi').joinpath('docs/reference/index.md').read_text(encoding='utf-8'))
```

For focused interactive help:

```python
import zipzi

print(zipzi.describe().format())
print(zipzi.describe('Session.query').format())
print(zipzi.describe('values.Command').format())
print(zipzi.describe('values.CommandCreateParameter').format())
print(zipzi.describe('results.SaveReceipt').format())
```

`children` contains paths for further queries. Pass `next_offset` as `offset`
to continue an entry's children; the default page contains 32 paths. Use
`describe('values')` to browse all generated inputs and domain values, and
`describe('results')` for response shapes. `help(Type)` and `inspect.signature`
work too. No discovery call starts an Editor or imports the native adapter.

The value package is divided into domains such as `values.parameters`,
`values.meshes`, `values.rig`, `values.bindings`, `values.motion`, `values.physics`,
`values.commands` and `values.operations`. Browse one with
`describe('values.meshes')`. Existing `from zipzi import values as v` code works;
focused imports are also available:

```python
from zipzi.values.meshes import Mesh, MeshGeometry
from zipzi.values.motion import MotionClip
```

`v.Mesh` and `Mesh` are the same immutable type, with the same codec and defaults.

Generated constructors validate fields and own immutable nested values. Their
`repr` is a short preview; use `.to_wire()` to inspect complete content. Field
semantics come from the shared contract. Response mappings and tuples are also
immutable. `results` declares their read-only keys for IDEs and type checkers.

## Choose a host and document

`with zipzi.local() as runtime:` owns a native in-process host. Closing it releases
its documents without saving. `with zipzi.connect() as runtime:` connects to a
running Editor. `endpoint=Path(...)` selects a private endpoint explicitly;
`start=True, host=Path(...)` permits starting an Editor executable when needed.
The client and host must support wire major v5. Check `runtime.capabilities()`
and `runtime.limits()` before selecting optional services.

List documents before editing an existing one:

```python
with zipzi.connect() as runtime:
    for info in runtime.sessions.list():
        print(info['session'], info['path'], info['dirty'])
```

Attach an explicit ID from that output with `runtime.sessions.attach(session_id)`.
`runtime.sessions.list()` returns resident documents in hosting order.
Multiple windows, absent paths and duplicate names are possible; do not assume
the first document is the intended one. `runtime.sessions.create()` creates a new
unsaved document. `session.detach()` releases your attachment and retains the
document. `session.close()` closes it and checks unsaved changes and other
attachments. Discarding edits requires `discard_modified=True`.

### Open a project by path in the background

To open a `.zipzi` file headlessly without opening a window or stealing focus,
use the SDK rather than passing a project path to `zipzi-editor --no-window`:

- Cold start: `zipzi.connect(start=True)` launches `zipzi-editor --no-window`
  with no project path, so no window is created. Omit `host=` when
  `ZIPZI_EDITOR_HOST` is set or `Zipzi Editor.app` is installed in
  `/Applications` or `~/Applications` on macOS; otherwise pass
  `host=Path('/absolute/path/to/zipzi-editor')`. The launched Editor stays
  resident in the background after your client disconnects.
- Running Editor: creating a dedicated `Session` and calling `session.open(path)`
  loads the project in the Runtime without opening a visible tab or focusing the
  window. Never call `session.open(path)` on an attached user document unless you
  intend to replace that document and reset its undo history.

Use the `open_or_attach` recipe to reuse an already open Session (handling
symlink and case differences), load into a new background Session otherwise, and
clean up the temporary blank Session if opening fails. Hard links can have
separate resident documents and edits. The recipe prefers the exact host path.

```python
from pathlib import Path
import zipzi
from zipzi.docs.recipes import open_or_attach

path = Path('/absolute/path/project.zipzi')
with zipzi.connect(start=True) as runtime:
    session, created = open_or_attach(runtime, path)
    # Work with session and save any edits you want to keep.
    if created:
        session.close()
    else:
        session.detach()
```

The Runtime context releases its attachments on exit. If you share a long-lived
Runtime, the recipe borrows any attachment it already owns. Calling `detach()`
on that borrowed handle leaves the original caller's drafts and jobs active.
An explicit `close()` still requests closure of the resident document.
If a Connected reply is lost, `zipzi.recover_call(error)` resumes the recipe
and returns the same `(session, created)` result or raises the opening failure
after cleanup.

## Query typed values and follow pages

The following snippets assume an attached `session` and explicitly selected IDs.
The recipes provide complete functions and a runnable Local CLI.

```python
from zipzi import values as v

page = session.query(v.QueryCollection(
    kind=v.ObjectKind.PARAMETER, offset=0, limit=128,
))
for parameter in page.records(v.Parameter):
    print(parameter.id, parameter.name, parameter.minimum, parameter.maximum)
if page.value['next_offset'] is not None:
    following = session.query(v.QueryCollection(
        kind=v.ObjectKind.PARAMETER, offset=page.value['next_offset'], limit=128,
    ), source=page.source)
```

Continue until `next_offset` is `None`. The `list_parameters` recipe implements
the complete loop. Reuse the original source for all pages and dependent reads.
If another client publishes, `STALE_SOURCE` means discard collected pages and
start again; do not combine pages from different sources. Names may be duplicated:
select by stable ID after inspecting ownership and references.

`QueryObjects(addresses=(ObjectAddress(...), ...))` preserves requested order and
duplicates. Missing IDs fail the whole query with `MISSING_OBJECT`; at most 256
records may be requested. Collection page sizes are 1–256. Queries return full
records, which can include geometry; request a small page for large objects.
`QuerySummary()` returns identity and counts. `QueryCollectionCapabilities(...)`
returns current creation/move/reorder verdicts; availability does not reserve a
later operation.

`Snapshot.source` distinguishes formal and candidate content; `content` identifies
immutable content within the resident session/history. It is not a persistent
file hash: reopening or importing creates a new content identity even when the
authored values are equal. To verify a saved/reopened project, compare stable
object IDs, fields, geometry and pixels rather than comparing `content` with an
earlier save receipt. `snapshot.records(v.Mesh)` decodes a homogeneous selection into
generated Mesh values. For mixed kinds, inspect each `address` and decode its
`value` with the corresponding `Type.from_wire(...)`. Root references in some
canonical domain records use the empty string; unresolved imported references
are explicit variants and must not be treated as existing object IDs.

Texture UVs start at the top left. U increases to the right and V increases
downward. Model Y increases upward. For a full image of size `W × H`, the
model point `(x, y)` measured from the bottom left maps to `(x / W, 1 - y / H)`.
Use `((column + 0.5) / W, (row + 0.5) / H)` for a pixel center counted from
the top left. Keep model triangle indices unchanged when converting UVs.

Mesh creation takes `MeshCreateSpec.geometry` and a texture asset ID string.
A queried `Mesh` exposes `vertex_ids`, `base_positions`, `uvs` and `triangles`
directly; it has no `geometry` attribute. Its texture is a typed reference:

```python
mesh, = session.query(v.QueryObjects(addresses=(
    v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),
))).records(v.Mesh)
if isinstance(mesh.texture_asset_id, v.SceneReferenceResolved):
    print(mesh.texture_asset_id.object_id)
```

Compare these fields directly. `repr` is a bounded diagnostic preview, so do not
parse it to resolve references or compare complete geometry.

The native examples below assume the named controls, calls and IDs already
exist. Build an equivalent [small character](functions.md) first. Use
`session.model.functions[name].id` for a definition key.

### Pass a scalar without an axis

Check for `function_values` in `runtime.capabilities()`. Use a value port for
an intermediate quantity whose unit matters but which has no sampling range.

```python
gain = v.Input(id="gain", name="Gain", domain=v.DomainValue(unit=v.Unit.RATIO))
detail = session.query(v.QueryFunctionDefinition(definition=key)).value
for output, unit in detail["scalar_outputs"]:
    print(output, unit, detail["value_inputs"].get(output, ()))
```

`value_inputs` lists only the value ports required by each composite output.
Each declared axis is also required for every output. Pass all declared inputs
when sampling the definition directly. A nested inactive value affects just
the outputs that read it. Ratios, distances, angles and controls accept any
finite number. Weights must be between 0 and 1 inclusive. Seconds must be
nonnegative. A curve applies its own sampling bounds when it reads the value.

### Extract and reuse a function

Open the Smile fixture in a session to run this example. The draft moves just
the eye blend. Its two new inputs are a ratio and a weight. Use
`ExtractionScope.UPSTREAM` to include the upstream curve call as well.

```python
edit = v.FunctionEditExtractPure(
    owner="SmileResponse", definition="Soften", name="Soften", call="soft",
    calls=("eyeRatio",), scope=v.ExtractionScope.SELECTED)
with session.draft("Extract eye blend") as draft:
    draft.apply(v.CommandFunction(edits=(edit,)))
    sample = draft.query(v.QueryFunctionSamples(
        definition="Soften", inputs={"gain": 1.4, "strength": .5}, outputs=()))
    print(sample.value["result"]["value"]["value"])
```

Use FunctionEditAddCall to insert an occurrence. Use FunctionEditExportOutput
to expose a result on the enclosing definition. A separate FunctionEditApplyPreset
can copy selected target applications from the template or an explicit source
instance. Select by application ID. Omit the selection to use all eligible
presets. Multiple applications can share one exported value. An empty preset
list on a definition still allows calling it and wiring its outputs.

### Use a function in an expression

The expression owns the local call ID. Every activation gets its own elapsed
time and samples the parameters visible before the expression queue. Choose
existing entries and map each ID to an output of the shared definition. The
entry owns its blend mode. Multiply expects Ratio, Add and Overwrite expect
Control. The manager applies its fades after the call.

```python
call = v.ExpressionCall(id="face", function="SmileResponse", arguments={
    "smile": v.ExpressionInputParameter(parameter=smile_id),
    "strength": v.ExpressionInputConstant(unit=v.Unit.WEIGHT, value=.5),
}, outputs={eye_entry: "eyeRatio", cheek_entry: "cheek"})
with session.draft("Connect expression") as draft:
    draft.apply(v.CommandFunction(edits=(
        v.FunctionEditBindExpression(expression=expression_id, call=call),
    )))
```

Replace the complete mapping under the same call ID to change that use.
`ExpressionInputElapsed()` passes activation seconds without a duration
limit. `ExpressionInputCurve` samples a local keyed curve. Inspect
`QueryFunctionLocations` to distinguish two expressions sharing a definition.
`FunctionEditDisconnectExpression(entry=eye_entry)` restores one row to its
own constant or curve. A connected row cannot be flattened on exp3 export.

### Local rotation and explicit time

`FunctionEditApplyBone` takes a bone ID, a `BoneChannel`, a scalar output and a Weight.
X and Y use Distance. Rotation and shear use Degrees. Scale uses Ratio and
blends from 1, so a factor of 2 at half weight multiplies the incoming
scale by 1.5. A zero incoming scale stays zero. For rotation the last active
writer with positive weight wins. Set `PropertyAddressApplicationWeight`
on one application to change its influence independently. To disconnect
a single writer use `PropertyAddressState` with a `PropertyKeyBone` and application ID
and a `None` source. Sample `HeadTurn` in the turn fixture at x = 0.5 to get
amount = 0.5 and turn = 10°. The default 0.5 weight adds 5° to the 10° pose.

`ScalarOpPeriodic(preset=BreathDef(period=4., center=.5, amplitude=.25, phase=0.))`
has one Seconds port named `time` and one Control output named `value`.
Its clock is an explicit argument. Turning off interactive breathing has no
effect on this operation.

### Run a library function after IK

Check for `function_solver`. In the LookAt fixture, read the current
local Head rotation at the call's position in the rig's constraint order.
The library owns the math. Each step owns its input sources, output bones
and weights. Every bone in a step must belong to the same Part.

```python
from dataclasses import replace

query = v.QueryCollection(kind=v.ObjectKind.SKELETAL_CONSTRAINT, offset=0, limit=8)
ik, step, copy_eye = session.query(query).records(v.RigConstraint)
assert step.target == "LookAt"
assert step.kind.inputs["angle"] == v.SolverSourceLocalRotation(bone=ik.bones[0])

# Pin the call to a position after Head IK. The predecessor need not be adjacent.
pinned = replace(step, kind=replace(step.kind, after=ik.id))
with session.draft("Require Head IK") as draft:
    draft.apply(v.CommandRig(edit=v.RigEditPutConstraint(constraint=pinned)))
```

Set `after=None` to allow reordering via `RigEditMoveConstraint`. Use
`RigEditCreateConstraint` to insert a new step. The target is a catalog
definition ID. Pair each bone in `bones` with a `RotationOutput` in the
same position. Each active write adds output degrees times a weight in
[0, 1] to the incoming local angle. To read the actual inputs at that
position, sample with `function_target` set to the eye bone ID and inspect
`function_trace.rig.function_steps`. A missing input from an inactive
bone skips only the outputs that depend on it. The host performs no
motion playback or event dispatch inside the call.

### Connect a property

Check for `function_properties` in the runtime capabilities. For one host,
query `v.QueryFunctionProperties(parameter=axis_id, offset=0, limit=128)`
or `v.QueryFunctionProperties(motion=clip_id, offset=0, limit=128)`.
Each record includes the property key, unit, contribution, neutral value,
application IDs and any reason editing is unavailable. Use `resolved` for
the real parameter behind a Part opacity alias.

For Mesh, Bone and Warp, `absolute_application` identifies the ordinary or detached column.
`FunctionEditIsolateColumn(application=app_id)` keeps that ID and copies
the selected column's sampling layout. Use `FunctionEditRejoinColumn`
with `binding=destination_id` when its axes, sample positions, sampling rule and input mapping still match the group. A changed layout fails with `INCOMPATIBLE_COLUMN_LAYOUT`.
`FunctionEditDisconnectColumn` releases one absolute application while
keeping the shape domain and other readers. `FunctionEditSetColumnScalar`
takes a mapping from axis IDs to sample IDs. `FunctionEditSetShapeScalar`
uses the same coordinates plus a binding ID and property key to edit an
existing Part, Glue, Warp or Bone field. Neither value edit adds a sample.

Before changing a shared table, query `v.QueryFunctionTableReaders(binding=binding_id)`
for the whole layout or pass `output=port` for a single column. Use the
definition-local `port` from `QueryFunctionSources`. Show all returned targets
for confirmation and pass their application IDs as `applications` to
`FunctionEditEditSharedLayout` or `FunctionEditSetSharedScalar` in the same
draft. A changed reader set aborts the edit. An argument or weight consumer
requires editing the owning function.

### Share or separate Bone and Warp samples

Use `BindingGridEditCreateProperties` to select columns on one object. Add
each axis to that group. Here `bone_id` identifies an existing bone and
`axis_id` an unbound parameter whose range includes 0 and 1.

```python
from uuid import uuid4
from zipzi import values as v

binding = str(uuid4())
keys = tuple(v.PropertyKeyBone(bone=bone_id, channel=ch)
             for ch in (v.BoneChannel.X, v.BoneChannel.Y))
axis = v.BindingAxis(id=str(uuid4()), parameter_id=axis_id,
    samples=tuple(v.BindingSample(id=str(uuid4()), value=p) for p in (0., 1.)))
with session.draft('Sample the pivot') as draft:
    draft.apply(
        v.CommandBindingGrid(edit=v.BindingGridEditCreateProperties(id=binding, properties=keys)),
        v.CommandBindingGrid(edit=v.BindingGridEditEdit(owner=binding,
            operation=v.GridOperationAddAxis(axis=axis))))
    draft.apply(v.CommandFunction(edits=(v.FunctionEditSetShapeScalar(
        binding=binding, key=keys[0], samples={axis.id: axis.samples[1].id}, value=0.75),)))

def x_source():
    rows = session.query(v.QueryFunctionSources(
        object=bone_id, channel=v.ChannelBone(value=v.BoneChannel.X))).value
    return next(s for s in rows if s.get('binding') and s['target'] == bone_id)

application = x_source()['record']
with session.draft('Sample X independently') as draft:
    draft.apply(v.CommandFunction(edits=(v.FunctionEditIsolateColumn(application=application),)))
source = x_source()
address = v.ObjectAddress(kind=v.ObjectKind.SCENE_BINDING, id=source['binding'])
independent, = session.query(v.QueryObjects(addresses=(address,))).records(v.SceneBinding)
```

After splitting, use `independent.axes` for subsequent writes. The application
keeps its `record` ID. The binding, axes and samples have their own IDs.
`source['port']` identifies the local output. For a Warp, use
`PropertyKeyWarpPoints(deformer=warp_id)` and `PropertyKeyWarpAppearance`
to group the entire lattice with any appearance channels. Supply lattice
values through `CommandSceneKeyform` and `ShapeValueLattice`, including any
Bézier controls for that cell. Editing opacity leaves the lattice intact.

For a motion, `MotionCurveEditWriteWarpKey` takes local displacements in
row-major order. Omit offsets to sample the existing track at the new time.

Resolve the
address against the session or draft you intend to edit. For a manual Slider
identified by `slider`, inspect the unit, current output and disconnection
policy before creating a constant in seconds.

```python
address = v.PropertyAddressState(
    key=v.PropertyKeyConstraint(constraint=slider, channel=v.ConstraintChannel.TIME))
page = session.query(v.QueryFunctionConnections(address=address, offset=0, limit=16)).value
assert page["unit"] == "seconds" and page["disconnect"] == "setup"
source = v.FunctionValueConstant(unit=v.Unit.SECONDS, value=0.4)
steps = session.query(v.QueryFunctionSourcePlan(address=address, source=source)).value
assert steps[0]["operation"]["op"] == "constant"
with session.draft("Drive slider time") as draft:
    draft.apply(v.CommandFunction(edits=(
        v.FunctionEditSetProperty(address=address, source=source),
    )))
```

The preflight query creates no records. Query the draft after applying the
command for the actual generated identities. Passing `None` restores Setup for
a constraint, removes the selected parameter contribution or restores full
weight. A required argument needs a replacement unless its mapping can be
removed. Use `FunctionEditMapProperty` with explicit input and output intervals
to convert units. A rejected direct connection never inserts a mapping.

### Inspect a function and its uses

Check for `function_inspection` in `runtime.capabilities()`. Read the same
source on every page. Use `draft.query` while editing a candidate.

<!-- example: function-inventory -->
```python
from zipzi import values as v

model = session.model
for fn in model.functions:
    detail = fn.detail()
    print(fn.name, fn.id, detail["scalar_outputs"], detail["presets"])
    for location in fn.locations():
        root = session.query(v.QueryFunctionInstance(instance=location["instance"]),
                             source=model.source).value
        print(root["instance"], location["path"], root["drivers"], root["applications"])
```

Each definition appears once in the catalog. A library function may have
zero direct instances. Use `QueryFunctionInstance(instance=...)` for one root
and `QueryFunctionLocations` for all direct and nested occurrences. Pass a
nonempty occurrence path to `FunctionCallAddressPath` or an owning definition
and local call ID to `FunctionCallAddressLocal`. The `QueryFunctionCall` result
contains the call, ordered scopes, exports and a page of readers. Only an
instance path can identify a root application. Follow `next_offset` on the
catalog, locations, instances and reader pages until it is `None`.

`QueryFunctionSources(object=constraint_id, channel=v.ChannelConstraint(
value=v.ConstraintChannel.TIME))` restricts the first lookup to manual time.
Request `function_target=constraint_id` on an animation sample to see the
actual reads. Each `constraint_decisions` record identifies its source index
and the read in `rig` or `simulation`. The read records the setup, active
candidate, animated value, write boundary and final value. A track or a full
Slider replacement can override a valid candidate. Zero mix can prevent a
time read entirely. Missing samples are reported as `inactive`.

## Read, edit and verify

```python
selection = v.QueryObjects(addresses=(
    v.ObjectAddress(kind=v.ObjectKind.PARAMETER, id=parameter_id),
))
snapshot = session.query(selection)
assert isinstance(snapshot.source, v.QuerySourcePublished)
with session.draft('Rename parameter', expected=snapshot.source.value) as draft:
    draft.apply(v.CommandRename(target=selection.addresses[0], name='Head angle'))
    parameter, = draft.query(selection).records(v.Parameter)
    assert parameter.name == 'Head angle'
```

This publishes once and creates one undo step. Formal Session reads keep seeing
the resident publication while Draft queries see the candidate. Candidate
commands advance `draft.source.sequence`. A concurrent publication makes a Draft
stale: inspect the current document and rebuild the intended edit.

`draft.apply(*commands)` submits an atomic batch; an ordinary accepted command
failure ends the Draft. `draft.preview(*commands)` prepares a gesture proposal;
rejection retains the last valid candidate. Normal Draft context exit publishes,
exceptions cancel. `OutcomeUnknown` retains ownership for recovery instead.
`draft.apply_async(...)` makes the Draft busy: wait for its Job before further
commands or leaving the Draft context. Undo/Redo advance revision even when
restoring earlier content; old sources do not become valid again.

## Save, import and export

Editing and saving are separate. An explicit path is absolute on the host:

```python
from pathlib import Path

with session.save(Path('/absolute/path/model.zipzi')) as job:
    receipt = job.wait()
print(receipt['published'], receipt['durable'], receipt['warnings'])
```

`published` reports destination replacement. Check `durable` and `warnings`
for storage-sync issues even after publication. `session.save()` uses the current
project path. `fingerprint=` supplies an exact destination precondition.

`save(path)` without a fingerprint creates a new destination and returns
`PROJECT_EXISTS` if it already exists. After the first save, `session.save()`
updates that same tracked project using its known fingerprint. To replace a
different known destination intentionally, supply the fingerprint from its
earlier save receipt:

```python
fingerprint = v.ProjectFingerprint.from_wire(previous_receipt['fingerprint'])
with session.save(destination, fingerprint=fingerprint) as job:
    receipt = job.wait()
```

An open project path is owned by its resident Session. Opening the same file in
a second Session on that host returns `PROJECT_BUSY`. To verify a saved file,
reopen it in its existing Session, or close that owner before opening another.
Detaching retains the resident Session and its project ownership.

`session.open(path)` loads a native project. `session.import_project(path, format)`
imports PSD, Model3 or Spine into the session. Both operations return
Jobs and reset history on replacement. Save or explicitly resolve unsaved work
first. Choose `ImportFormat.SPINE` to keep imported slots, or
`ImportFormat.SPINE_MERGE_SINGLE_MESH_SLOTS` to merge eligible single-mesh slots.
Use `ExportFormat.RUNTIME` for a Cubism runtime package and
`ExportFormat.SPINE` for a Spine output directory.
Open the published `skeleton.json` using **Import Data** in Spine.
Read the job receipt for durability and conversion notices.

When you export a Model3 package with `ExportFormat.RUNTIME`, the encoder
writes each compatible Bone as a Cubism Rotation Deformer in the `.moc3`
file. Bone length does not affect this conversion. The encoder keeps
`base_angle` separate from each keyform’s local rotation and divides the
uniform scale by `scale_unit`.

For each Bone, use `inherit=v.Inherit.DIRECTION`, `part_visibility=True`
and a nonempty `runtime_id` unique across Bones and Warps. The setup pose
and every sampled pose must have equal X and Y scales and zero shear.
Run `session.preflight_export(v.ExportFormat.RUNTIME, source=source)`
to check the full model, including whether Cubism can represent the
sampling tables. Weighted skinning blocks this export.

PSD layers explicitly clamp texture sampling to their edges. MOC3 has no
per-mesh addressing field, so a direct runtime export of these layers reports
`TEXTURE_SAMPLING_NOT_REPRESENTABLE`. If the target player's sampling is
appropriate for the artwork, use the installed recipe with an absolute output
directory:

```python
from zipzi.docs.recipes import export_psd_with_model_sampling

result = export_psd_with_model_sampling(session, destination)
```

The recipe clears the clamp overrides in a temporary Draft, exports that
snapshot, then discards the Draft. The native project keeps its PSD settings
and undo history. Meshes explicitly set to repeat still require a separate
authoring decision. Check layer edges in the target player.

## Own jobs and bulk bytes

Use context managers for Jobs and Blobs. Each `append` or `read` transfers at most
1 MiB. Image uploads contain RGBA bytes, exactly `width * height * 4`; seal before
`draft.replace_image_blob`. The `create_scene` recipe demonstrates a complete
image and mesh edit. `read_all` handles multi-chunk readback.

`session.samples(v.SampleRequest(...))` returns a Job whose Blob contains UTF-8
JSON: source, content and ordered frames. `sample_animation` accepts clip IDs,
activation times and sample times in seconds. For activation scheduled at the origin,
pass `motions=((clip_id, 0.0),)`; the second value is its start time, not a weight.
Empty motions samples the rest pose. Sampling is
read-only and does not add undo history.

Animation sampling uses preview playback, with canonical 1/60-second update
ticks. An activation starts on its first eligible update; the clip's local time
can differ from the requested absolute time. For an activation scheduled at zero,
positive seeks start playback at the first tick (1/60 second); a sample at time
zero shows the initial key. Compare curve values using each frame's
`animation['motion_positions'][i]['local_time']`, not the requested time.
This preserves the Editor playback behavior.

For editing, `sample_clip_frames` seeks directly in the named clip. To compare
the numerical pose with a PNG, pass the same frame positions and source to
`session.observe`.

```python
from zipzi.docs.recipes import sample_clip_frames, read_all, observation_packets

source = session.source
frames = (8, 8.5, 9)
sample = sample_clip_frames(session, clip_id, frames, source=source,
                            bones=v.BoneSelection(ids=(wrist_id,)),
                            skin_weights=v.SampleSkinWeights(mesh_id=sword_id, vertex_ids=(grip_vertex_id,)))
for frame in sample["frames"]:
    print(frame["animation"]["time"], frame["slots"], frame["bones"], frame["skin_weights"])
pose = v.SampleInputClip(clip=clip_id, times=frames, unit=v.MotionTimeUnit.FRAMES)
with session.observe(pose, view, source=source) as job:
    job.wait()
    with job.blob() as blob:
        packets = observation_packets(read_all(blob))
```

Frames are zero-based. Fractional frames sample between keys. Use
`v.MotionTimeUnit.SECONDS` for seconds. A request accepts 1–64 positions from
zero through 600 seconds. A one-shot clip holds its final pose. A looping clip
holds its final pose through the last frame, and time equal to its loop period
samples the next cycle at zero. `animation.time` is the authored time sampled;
`animation.motion_positions[0]` includes the local cursor, period and cycle.
Each Slot row reports its placeholder, resolved member and mesh. A hide key
clears all three. An unmapped placeholder can be selected with no member.
The GPU header includes the same motion position.

### Parameter curves and preview playback

The `create_linear_motion` recipe shows all fields required for a real parameter
track and clip, including fades and extension maps:

```python
from zipzi.docs.recipes import create_linear_motion, sample_animation

clip_id = create_linear_motion(session, parameter_id)
report = sample_animation(session, (0., .25, .5, .75, 1.), motions=((clip_id, 0.),))
for frame in report['frames']:
    animation = frame['animation']
    print(animation['time'], animation['motion_positions'], animation['parameters'])
```

For this -20..20 linear sweep, the expected value is `-20 + 40 * local_time`.
Keep the authored parameter default unchanged when sampling a motion.

Presets map to the selected interval's time and value range on both parameter
and bone tracks. Frame Step is available on ordinary curves only. For a bone
translation, rotation, scale or shear channel, check Bézier admission before
editing an individual control.
[Bone curve example](animation.md#change-a-handle-and-measure-its-effect)

```python
clip, = session.query(v.QueryObjects(addresses=(
    v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip_id),
))).records(v.MotionClip)
key = v.MotionKeyRef(track_id=clip.tracks[0].id, key_id=clip.tracks[0].content.initial.id)
with session.draft("Cubic Out on threes") as draft:
    draft.apply(v.CommandMotionCurve(clip=clip_id, edit=v.MotionCurveEditEasingPreset(
        keys=(key,), preset=v.MotionEasingPreset.CUBIC_OUT)))
    draft.apply(v.CommandMotionCurve(clip=clip_id, edit=v.MotionCurveEditFrameStep(
        keys=(key,), frame_step=v.MotionFrameStepEveryFrames(frames=3))))
```

`MotionInterpolation.AUTO_SMOOTH` persists automatic smoothing; editing its
handles materializes Bezier controls. The 25 preset identities share the Editor's
fixed control table. Some are single-Bezier approximations of an analytic easing
function. Manual handle edits clear the preset source.

N must be a positive u32 integer. N=1 normalizes to Off and preserves continuous
subframe evaluation. For N≥2, each interval samples every N/FPS seconds starting
at its own key, including subframe origins, then holds the value. Inserting a key
restarts that interval's phase. Fades, blending and physics follow raw sampling;
events retain their timestamps. Sampling compares using clip-local time as above.

Native `.zipzi` save/open preserves modes, handles, presets and N. Runtime export
bakes Auto Smooth/Frame Step into motion3 Bezier/Step segments without editing
the source. The export receipt's `notices` and `export-report.json`'s
`motion_baking` contain the conversion summary. Oversized expansion is rejected
before publication. Reimported motion3 retains numeric playback, while exact
editing roundtrips use native files.

A host with `gpu_observation` supports `session.observe(input, view)`. Its Blob is
a sequence of packets: four-byte big-endian JSON-header length, that header,
then `png_bytes` bytes of PNG. The first header includes the shared texture report.
The `observe` and `observation_packets` recipes decode complete packets.
Each header reports `alpha_mode="premultiplied"`. Before compositing or
writing PSD layers, convert each packet with
`zipzi.inspection.straight_rgba(packet)` (requires `zipzi[inspection]`).
The result is a straight-alpha Pillow RGBA image.

### Inspect a posed mesh and its driving bones

To check which meshes a bone drives directly, start with `model.meshes`.
For each relevant `record = mesh.record()`, check rigid parenting with
`record.parent_id == v.SpaceParentIdBone(value=bone.id)`.
When `skinning` is present, inspect each vertex in `skinning.vertices`.
Sum `influence.bind.weight` over its `influences` matching
`influence.bind.bone_id == bone.id`. Count vertices with positive sums.
Descendants can move other vertices. For follow-through, compare the final
`motion.at(frames).sample(drawables=True)` positions against the starting
pose. A local rotation peak and the largest visible displacement can occur
on different frames.

Use the same source and input for both jobs. CPU samples expose the final joint
transforms and each selected stable vertex's authored influence records. GPU
observation paints the sum of that bone's influences on the evaluated triangle.
A rigidly parented mesh reports its parent bone separately.

```python
from zipzi import values as v
from zipzi.docs.recipes import observation_packets, read_all
import json

source = session.source
pose = v.SampleInputParameters(values=({},))
chain = v.BoneSelection(ids=(bone_id,), include_descendants=True)
request = v.SampleRequest(input=pose, bones=chain,
    skin_weights=v.SampleSkinWeights(mesh_id=mesh_id, vertex_ids=(vertex_id,), trace=True),
    queries=(v.SpatialQueryBoneConstraints(selection=chain),))
with session.samples(request, source=source) as job:
    job.wait()
    with job.blob() as blob:
        frame = json.loads(read_all(blob))["frames"][0]

view = v.ObservationView(width=256, height=256, roi=roi,
    bones=v.BoneOverlay(selection=chain),
    skin_weights=v.ObservationSkinWeights(mesh_id=mesh_id, bone_id=bone_id))
with session.observe(pose, view, source=source) as job:
    job.wait()
    with job.blob() as blob:
        header, png = observation_packets(read_all(blob))[0]
```

Skeletal, vertex and compositing diagnostics carry `diagnostics_version` in their frame.
Read `frame["skin_weights"]["vertices"]` for raw weights and stable influence IDs.
The optional `vertex_trace` records keyform samples and stage positions in vertex request
order. The PNG header reports the mesh's binding, original minimum and maximum
summed weights, positive vertex count, and visibility. A blue-to-red overlay
uses the fixed 0–1 scale. Numeric summaries retain values outside that scale.

### Pick a bone from a PNG and preview its chain

Start with a `session` containing a rig. Local and Connected use the same calls;
the session's host must support pickable bone overlays and advertise
`gpu_observation`. The base Python client can pick from a saved packet offline.
Rendering the overview and the chain preview uses the GPU host.

**Capture.** The following ROI and dimensions frame the setup pose of
`char000202`. For another rig, supply its model-space bounds or use
`zipzi.inspection.observe_framed` with `SpatialQueryBoneBounds`. Save the
complete Job blob for picking and the PNG for viewing. Run the example in a
working directory where you want the files.

```python
from pathlib import Path
from zipzi import values as v
from zipzi.docs.recipes import observation_packets, read_all

pose = v.SampleInputParameters(values=({},))
view = v.ObservationView(width=850, height=1230, roi=(-650, -649, 323, 759),
                         bones=v.BoneOverlay(pickable=True))
with session.observe(pose, view, source=session.source) as job:
    job.wait()
    with job.blob() as blob:
        payload = read_all(blob)
(packet,) = observation_packets(payload)
Path("rig.packet").write_bytes(payload)
Path("rig.png").write_bytes(packet[1])
```

**Pick.** Use the frame corresponding to the displayed PNG. The saved blob
contains the header alongside the image bytes. This example picks a skirt
joint in the 850 × 1230 overview. Coordinates start at the top left, with X
increasing right and Y down. For a resized preview, subtract the displayed
image's top-left offset (including any margins), then multiply each coordinate
by the original dimension divided by the displayed image dimension.

```python
from pathlib import Path
from zipzi.docs.recipes import observation_packets
from zipzi.inspection import pick_bones

packet = observation_packets(Path("rig.packet").read_bytes())[0]
hits = pick_bones(packet, 581, 725, radius_px=5)
for hit in hits:
    print(hit.name, hit.bone_id, hit.parent_id, hit.part, hit.distance_px)
```

At this joint the candidates include `Skirt_down_center8` and its parent
`Skirt_down_center7`. Handles take priority over intersecting shafts. The radius
adds tolerance around their hit geometry; a controller uses its enclosing disk.
A valid point with no nearby bone returns `()`. Out-of-bounds coordinates or a
packet captured without `pickable=True` raise `ValueError`.

**Preview.** Choose the intended candidate by name and parent when bones
overlap. Pass its ID to the same session to replay the packet's pose and view.

```python
from zipzi.inspection import preview_bone_chain

hit = next((h for h in hits if h.name == "Skirt_down_center8"), None)
if hit is not None:
    header, png = preview_bone_chain(session, packet, hit.bone_id)
    print(header["bones"]["options"]["selection"]["ids"])
    Path("chain.png").write_bytes(png)
```

The skirt preview contains bones 8, 9 and 10. Replay follows the sole child in
the packet's displayed bone selection and stops at a fork or leaf. To render a
whole subtree, use `BoneSelection(ids=(hit.bone_id,), include_descendants=True)`
in a fresh observation. Picking stays available after edits. If the published
revision or Draft sequence has changed, capture a fresh overview and pick again
before requesting a preview.

**Close-up.** The chain preview keeps the overview's framing so you can compare
it with the original. To inspect the same chain at a larger scale, frame its
selected roots and tips. This continues the example using the original pose.

```python
from dataclasses import replace
from zipzi.inspection import observe_framed

if hit is not None:
    chain = v.BoneSelection(ids=tuple(header["bones"]["options"]["selection"]["ids"]))
    detail = replace(view, width=512, height=512, padding_model=12,
                     bones=v.BoneOverlay(selection=chain, pickable=True))
    source = v.QuerySource.from_wire(header["source"])
    for _, closeup in observe_framed(session, pose, detail,
                                     v.SpatialQueryBoneBounds(selection=chain), source=source):
        if closeup is not None:
            Path("chain-closeup.png").write_bytes(closeup[1])
```

To pick again in the close-up, pass `closeup` and coordinates from that PNG to
`pick_bones`. Each frame and crop has its own pixel mapping.
[Picking API](reference/inspection.md#zipzi-inspection-pick_bones) · [Bone overlay options](reference/values-sampling.md#zipzi-values-boneoverlay)

### Observation examples

| Example | Input and result |
| --- | --- |
| 01 · Bone chain | `ObservationView.bones = BoneOverlay(selection=chain)` overlays the solved chain and joints. Tapered shafts, open pivots and authored controls stay visible in full-body views and grow as the ROI tightens, up to a screen-space limit. Set `color_by_chain=True` to distinguish uncolored branches. Chain colors follow the full rig across poses, ROI crops and selections. Explicit bone colors take priority. |
| 05 · Single-bone weights | `ObservationSkinWeights(mesh_id=mesh_id, bone_id=bone_id)` shows one bone’s influence on the evaluated mesh. |
| 09 · Isolated artwork | `ObservationDiagnostics(isolate=(v.ObjectTargetPart(value=part_id),))` selects color draws and preserves mask and Offscreen dependencies. |
| 26 · Whole-mesh weights | `ObservationSkinWeights(mesh_id=mesh_id)` mixes the editor’s bone colors at each vertex and interpolates across the evaluated triangles. The packet header identifies each color by bone ID. |
| 27 · Vertex weight pies | `zipzi.inspection.vertex_weight_pies` annotates an existing whole-mesh PNG with same-source vertex samples. Install `zipzi[inspection]` for this example. |

```python
from zipzi.inspection import vertex_weight_pies

surface = v.ObservationView(width=512, height=512, roi=roi,
    skin_weights=v.ObservationSkinWeights(mesh_id=mesh_id))
with session.observe(pose, surface, source=source) as job:
    job.wait()
    with job.blob() as blob:
        packet = observation_packets(read_all(blob))[0]  # example 26
request = v.SampleRequest(input=pose, skin_weights=v.SampleSkinWeights(
    mesh_id=mesh_id, vertex_ids=vertex_ids))
with session.samples(request, source=source) as job:
    job.wait()
    with job.blob() as blob:
        samples = json.loads(read_all(blob))
png = vertex_weight_pies(packet, samples)  # example 27 reuses the packet
```

Each pie starts at twelve o’clock. Positive binds to the same bone share one
clockwise sector, ordered by the surface header’s `skin_weights.palette`.
The weight range in a whole-mesh report summarizes the total weight per vertex.
Use the same pose sequence for both jobs. Pass additional sample payloads for meshes
with more than 4096 vertex IDs. A tighter ROI separates nearby vertex markers.

Use `SpatialQueryBoneConstraints` for active constraint channels and
`SampleSkinWeights(trace=True)` with mesh and vertex IDs for deformation stages
and contributing parameter values. Read Warp points in `frame["geometry"]["deformers"]`. Bone world origins, axes,
visibility and appearance are in `frame["geometry"]["bones"]`. The optional
parent reference has kind `bone` for local XY or `warp` for lattice UV.

Use `ObservationPixels(region=(x,y,x+1,y+1), threshold=1)` in the diagnostics
options to inspect a composited pixel. Coordinates start at the top left. The
report includes attribution status. `without_mesh=mesh_id` measures the RGBA
change from suppressing that color draw while preserving its mask role.

The `zipzi.inspection` module provides higher-level helpers over these jobs:
`observe_framed` selects a common or per-frame ROI; `compare_packets` reports
registered change counts and bounds, including optional visible regions;
`geometry_samples` and `compare_geometry` match authored vertex IDs and triangle
connectivity across poses and sources; and `scan_interval` takes a function
mapping a scalar to a single pose. Use `known` for authored keys, `budget` to
bound sampling, and `track_vertices` with `max_deviation` to flag a midpoint
that departs from linear motion.
[Inspection helper signatures](reference/inspection.md)

## Handle timeouts and lost responses

A `JobTimeout` leaves work running. Catch it **inside** the Job context to wait
again; leaving the context closes the Job and cancels unfinished work:

```python
with session.save() as job:
    try:
        receipt = job.wait(timeout=1)
    except zipzi.JobTimeout:
        receipt = job.wait()
```

`OutcomeUnknown` means the mutation may have happened. Recover the original call
and preserve the returned result:

```python
draft = session.draft('Rename')
try:
    outcomes = draft.apply(command)
except zipzi.OutcomeUnknown as error:
    outcomes = zipzi.recover_call(error)
# The recovered apply has updated this same Draft's source.
draft.publish()
```

Recovery can itself lose a response: recover the new `OutcomeUnknown` before
continuing. Keep the Runtime, Draft and Job owners alive until resolution.
Never replay a mutation under a fresh request ID. Recovering a lost context-exit
publication does not resume the Python `with` block; explicitly inspect the
recovered outcome and release resources when finished.

For event readers, `session.subscribe()` returns a starting cursor. Keep a cursor
per reader; use `session.events(cursor)` and advance to the final event's version.
`EVENT_GAP` requires a new subscription and fresh state inspection.

## Mesh padding and binary reads

Pass mesh padding through `runtime.generate_mesh(width, height, alpha=alpha,
settings={"outer_margin": 2.0})`. The outer margin controls the outward contour
offset. `edge_width` separately controls the edge band.

Use `len(blob)` for its byte count and `blob.read()` for the whole payload.
`blob.read(offset)` returns the remaining bytes. `blob.read(offset, length)`
stops at EOF and returns empty bytes at or beyond EOF. Reads larger than
1 MiB are split into recoverable transfers. For bounded memory, iterate over
`range(0, len(blob), chunk_size)` and call `blob.read(offset, chunk_size)`.
