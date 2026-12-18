# Python SDK capabilities

Local and Connected use the same generated v4 operations. Check host support
with `runtime.capabilities()` and admission limits with `runtime.limits()`.
The installed package includes the typed `zipzi.values` module, a guide and
executable recipes. `zipzi.describe(path)` provides paginated offline help;
`Snapshot.records(Type)` decodes object payloads into domain values. Query and
save response shapes are available in `zipzi.results`. [Setup and usage](README.md)

| Capability | Public entry | Behavior |
| --- | --- | --- |
| Local and Connected hosts | `zipzi.local()`, `zipzi.connect()` | Local loads the optional native adapter. Connected attaches to a private endpoint and can start an Editor host. |
| Session lifecycle | `runtime.sessions.create/list/attach`, `session.info/detach/close` | Attached clients share a resident document and history. Detach retains the Session. Closing checks unsaved work and active owners. |
| Desktop and generation services | `session.editor_context()`, `session.show_window()`, `runtime.generate_mesh()` | Editor context is versioned. Both Local and Connected support detached mesh generation for a subsequent Draft (`editor_mesh_generate_job`). |
| Authoring | `session.draft()`, `draft.apply/apply_async/preview/publish/cancel` | Generated commands cover meshes, bindings, scene and organization, resources, references, deletion, and animation. A rejected gesture preview retains its last valid candidate. An accepted failing batch ends the Draft. |
| Queries and history | `session.query()`, `draft.query()`, `session.undo/redo` | Object reads use stable IDs. Collection offsets belong to an exact source. Each changed publication contributes one history step. |
| Events | `session.subscribe()`, `session.events(cursor)` | Each reader keeps its own Version cursor and resubscribes after an event gap. |
| Images and bulk transfer | `runtime.blob()`, `draft.replace_image_blob()`, `session.image_blob()`, `job.blob()` | Explicit owned handles transfer data in bounded binary chunks. |
| Projects | `session.open/import_project/save/export` | Open and save native projects. Import PSD, Model3, Cubism or Spine. Export Cubism runtime packages, Cubism authoring files or Spine packages. |
| Bone motion curves | `QueryMotionIntervals`, `CommandMotionCurve` | Check a bone interval's Bézier support and edit its controls in clip-local seconds and channel units. [Edit and sample a curve](client/python/zipzi/docs/animation.md#change-a-handle-and-measure-its-effect) |
| Animation rendering | `session.plan_render/preview_render/render_frames/render_movie` | Inspect a frozen source with `render_plan_v1`. GPU preview requires `render_preview_v1`. PNG sequences require `render_frames_v1` and MP4 requires `render_movie_v1` plus support for the selected settings. [Render a clip](client/python/zipzi/docs/animation.md#preview-and-deliver-the-same-revision) |
| Sampling and spatial queries | `session.samples()`, `SampleInputParameters`, `SampleInputAnimation`, `SampleInputClip` | Modeling and playback recipes can request spatial queries and mesh quality on frozen sources. Results include source identity. |
| Function values | `function_values` | [Pass scalars without axes](client/python/zipzi/docs/guide.md#pass-a-scalar-without-an-axis) and inspect sparse dependencies per output. |
| Expression calls | `function_expressions` | [Bind entries to shared functions](client/python/zipzi/docs/guide.md#use-a-function-in-an-expression) |
| Sparse parameter selections and member order | `parameter_steps` | [Animation authoring](client/python/zipzi/docs/reference/animation.md) |
| Slot color components before motion | `function_slot_color` | [Animation authoring](client/python/zipzi/docs/reference/animation.md) |
| Local mesh appearance and parameter deformation | `mesh_property_keys` | [Author mesh properties](client/python/zipzi/docs/reference/animation.md) |
| Weighted bone channels and periodic | `function_bone_channels` | [Use local offsets and explicit time](client/python/zipzi/docs/guide.md#local-rotation-and-explicit-time) |
| Function properties | `function_properties` | [Inspect, preflight or replace a property source](client/python/zipzi/docs/guide.md#connect-a-property) |
| Shared table readers | `function_table_readers` | [Review affected applications](client/python/zipzi/docs/guide.md#connect-a-property) before editing a column or layout. |
| Ordered solver calls | `function_solver` | [Read the current pose during the solve](client/python/zipzi/docs/guide.md#run-a-library-function-after-ik) and write local rotation offsets. |
| Function inspection | `function_inspection` | [Inspect definitions, instances, call paths and solver reads](client/python/zipzi/docs/guide.md#inspect-a-function-and-its-uses) on a Draft or publication. |
| Pose and vertex diagnostics | `session.samples()` | Sample evaluated bones, hits, constraints, per-vertex weights and deformation stages against a frozen source. |
| Inspection helpers | `zipzi.inspection` | Frame fixed or moving targets, compare registered images and stable geometry, annotate vertices with weight pies and scan replay or parameter intervals with a sample budget. Pick bones offline from a saved observation packet and replay a selected chain on its source. [Pixel picking example](client/python/zipzi/docs/guide.md#pick-a-bone-from-a-png-and-preview-its-chain) |
| GPU observation | `session.observe()`, `ObservationView` | A GPU-capable host returns PNG packets and a texture report. Views support texture policy, topology and bone overlays, single-bone and whole-mesh weight surfaces, isolated targets, pixel attribution and quality metrics. |
| Recovery | `zipzi.recover_call(error)`, `Job.wait()` | Recover a lost response with its original request ID. A wait timeout leaves the Job owned. |

## Shared Editor authoring

Hosts advertising `mesh_binding_edits` support explicit binding, automatic weighting,
rebinding in the current pose and per-vertex bone weight edits. A selection uses
stable vertex IDs. Local and Connected also advertise `editor_sdk_authoring` for
posed displacement, Glue matching and painting, texture padding, parameter
keyforms, bone creation, captured key paste and the related analysis queries.
Query the current Draft to compare its candidate with its own publication baseline.

Hosts advertising `mesh_island_weights_v1` assign candidate bones by connected
mesh island during automatic weighting. Pass `MeshBindingEditAutoIslands` a vertex
ID from each target island and the bones to use there. Use `MeshBindingEditPrune`
to normalize weights on selected vertices or the entire mesh, optionally setting
a weight threshold, an influence count limit or an allowed bone list.

Hosts advertising `batch_mesh_binding` support `CommandBindMeshes`. Bind a list
of existing mesh IDs to a rigid parent or to candidate weight bones at one
parameter-defined pose. [Bind a sword and a hair strand](client/python/zipzi/docs/skinning.md#bind-existing-meshes-at-a-reference-pose)

Hosts advertising `fk_pose_keys` support `CommandWriteBonePose` at integer or
fractional clip frames, with World, Parent and Local targets and one history step.
[Key an FK pose](client/python/zipzi/docs/rig.md#key-an-fk-pose-at-a-clip-frame)

`Runtime.generate_mesh` exposes the stage, edge layout and fill algorithm in
offline help. The PSD workflow previews candidates in the original mesh's
coordinates and publishes the selected geometry in a Draft.
[Preview and apply a PSD layer mesh](client/python/zipzi/docs/guide.md#generate-and-preview-a-psd-layer-mesh)

Hosts advertising `motion_track_queries` provide paged clip summaries, track routing
and time-ranged key records. `slot_attachment_keys` supports local selection and
deletion in a Draft. `clip_samples` exposes clip-local frame and second sampling
on CPU and on hosts advertising `gpu_observation`. [Slot animation](client/python/zipzi/docs/rig.md#read-and-edit-slot-animation)

`mesh_sequences_v1` covers mesh frame tables, playback key writes, Character
sequence routing and removal, mesh summary counts and linked sources, and
sampled sequence states. Check it before native sequence commands. Older
hosts can advertise clip sampling, filtering and tracing without sequence support.
[Author and inspect image sequences](client/python/zipzi/docs/frame-animation.md)

`clip_selection_v1` filters direct parameter, bone, slot and supported sequence tracks or independent
call occurrences in Clip samples and observations. `clip_trace_v1` records
executed writes, clock coordinates and parameter reads in Clip samples.
Full samples omit selection and remain available without either capability.

## Manual UV mesh editing

Submit `CommandManualMesh` on a Draft using the exact source returned by that
Draft. Use `draft.preview()` for repeated gesture positions, followed by
`draft.publish()`. The host retains stable vertex identities and transfers base
positions, ordinary bindings and BlendShape deltas together. It validates Glue
endpoints, and reports `GLUE_VERTEX_REFERENCED` when a vertex still belongs to
a pair.

## Validation

```sh
./tools/test-sdk.sh python
./tools/test-sdk.sh python --recovery
./tools/test-sdk.sh python --discovery
./tools/test-sdk.sh python --observation
./tools/test-sdk.sh python-connected --editor-host /absolute/path/to/zipzi-editor
```

The Editor host gate includes detached mesh generation and Draft publication.
GPU observation requires a usable GPU.
