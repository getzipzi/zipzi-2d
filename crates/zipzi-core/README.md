# zipzi-core

Core data model for Zipzi 2D, including documents, geometry, deformers, parameter bindings, and scene evaluation.

`DocumentState` is the immutable model. `OwnedDocument` accepts owned decoding
inputs; `DocumentBuilder` performs isolated typed writes, normalizes identities,
validates the complete graph and freezes a new state. Core owns no Session,
transaction, saved baseline, checkpoint or publication state. The old mutable
`Document` and its plan executors have been removed.

Character controls are persisted in memory as ordered, individually shared
[input and driver pairs](src/state/character_input.rs). The input ID remains
the parameter ID used by bindings, motions, groups and undo history.
`DocumentState::character_input` borrows the source pair. Frame evaluation
uses `EvaluationModel::control_domain` directly. Existing SDK consumers can
borrow a lazily cached `Parameter` projection. Native saves collect the input
and driver separately into the character definition and its instance.

[Motion sources](src/state/motion_source.rs) keep a seconds input, a clock
driver and instance fades. `motion_order()` and all registrations address the
same stable instance IDs. The animation host owns individual activations.
Multiple registrations can override fades independently for one instance.
[Continuous tracks](src/state/motion_curves.rs) bind a curve to a channel.
The curve owns the original keys and interpolation data. Changing a fade
retains the shared curve block, and preview compiles from the definitions.
[Timelines](src/state/motion_timelines.rs) preserve typed skeletal curves,
discrete keys, sparse deforms and event payloads. The runtime owns event
cursors per activation. An [expression source](src/state/expression_source.rs)
uses a private instance outside the motion library.

[FunctionData](src/state/function_data.rs) collects persistent definitions and
instances for transport. Builders edit the typed records in each snapshot.
Each shared curve has one definition and a local mapping of key IDs per call.
`motion_curve_users` lists affected track IDs in execution order. An orphaned
definition stays in the library. `FunctionData::function_references` includes
calls from dormant composites, and `remove_unreferenced_function` rejects
removal while any calls or instances remain.

[FunctionProgram](src/function/program.rs) validates nested calls and resolves
one occurrence at a time. It exposes the requested output paths and their
local arguments. The caller owns blending, constraints, physics and events.
[Function edits](src/state/function_data/edit.rs) preserve ordinary source
ownership and publish dependent changes in a single Draft.

[BlendShape sources](src/state/weight_sources.rs) hold the sampling domains,
weight constraints and typed delta rows. Each delta call connects to one table
and an ordered list of constraints through local call IDs. Frame preparation
groups applications by target and interns identical weight inputs. Frame
evaluation borrows delta rows without copying vertex buffers.

[Glue functions](src/state/glue_functions.rs) store the optional intensity
grid separately from the static endpoints, pairs and base strength. A Glue
without a binding is distinct from a binding waiting for its first active axis.

[Mesh functions](src/state/mesh_functions.rs) keep the target vertex order
alongside the control grid. A change of vertex identities updates the grid and
its write set even if the vertex count and numeric poses stay the same.

[Shape functions](src/state/shape_functions.rs) own ordinary Part, Warp,
Rotation and Bone samples and mapped Offscreen appearance. Each published
binding keeps its axes and sample IDs in a local definition, its parameter
connections in a character call and its scene target in an application.
Evaluation prepares the interpolation layout from axis samples and call
arguments alone. The renderer borrows the source rows directly. The [record
adapter](src/state/functions.rs) normalizes draft inputs before publishing
only changed sources. Existing authoring and external format adapters can borrow a cached
view with numeric coordinates derived in canonical grid order.

Directories, records, orders and metadata roots share independently. Geometry and
binding payloads share at record granularity; animation curves and attachment
buffers retain their existing sharing. Failed writes prevent freezing; net-zero
writes retain ContentId. Natural touched-record tracking produces WriteSet and
its fixed conservative history-step estimate. That estimate is not a conversion
admission limit. Images store ResourceKey and dimensions, or an explicit empty or
unresolved value; Core does not own image files.

Builder commands cover parameters, ordinary/BlendShape bindings, sampling and
range/grid conversions, scene and organization edits, mesh topology, reparenting,
grouping, dependency deletion, Motion, Expression, Pose, Physics, references,
attachments and EditorState. Typed field patches retain expected values without
address registries. Read-only domain algorithms live in `model_validation`;
Builder installs their affected records through the same tracking. Domain locks,
identity remapping and orphan metadata cleanup apply to these commands.
Conversion limits bound sample combinations and actual temporary/output payloads,
independently of retained history.

Evaluation, reference/export projections and preview caches consume frozen state.
Rotation bone display baselines capture the default evaluated inherited scale,
including ordinary/BlendShape bindings and hidden ancestors. Imported numeric
axes are normalized before initialization. Existing display preferences remain
stable through later edits and reopening.

The unit and integration tests exercise Builder validation, snapshot isolation,
parameter and keyform evaluation, Glue and Offscreen behavior, and warmed
evaluation storage.

Candidate validation explicitly distinguishes pending work, a valid candidate
requiring new evaluation layout, and a valid candidate sharing the base layout.
Updating the positions or appearance of an existing mesh keyform in an already
validated candidate checks that form's payload and preserves the validation proof.
Coordinates still resolve against the admitted sample grid; draw-order changes
and intervening ordinary writes require full binding admission. Repeated vertex
drags therefore avoid normalizing and validating the entire binding on each move.
The payload differential tests force full normalization/graph validation as an
independent oracle, then compare records and evaluated frames through cold/warm
caches and snapshot restoration. Run the focused gate with
`cargo test --locked -p zipzi-core --lib state::frame_payload::tests`.

Mesh position and bind-coordinate edits can retain the prepared skinning table.
It holds bone slots, weights and the order used by packed deform channels.
Evaluation reads the bind coordinates from each snapshot. Edits to vertex or
influence order, IDs, bones or weights require normal admission.

Setup-pose and length edits on existing bones reuse the admitted rig layout
when they are the only changes in a candidate. They recompute and validate bind
and constrained setup matrices and reuse the base scene projection, mesh
topology, draw groups and parameter selection grids. The canvas can retain
its picking topology across these poses. A rename changes the canvas topology
identity so the selection index picks up the new label.
Edits that change the hierarchy, rig inputs or other document records keep the
ordinary validation path.

Label/default-value edits validate only their local payload and reuse evaluation
layout. Whole-graph admission reuses ordinary binding validation only while the
binding collection and its parameter domains, target shape and Offscreen mapping
dependencies remain unchanged. This avoids cloning admitted keyforms during
unrelated edits; dependency changes still trigger validation.

```sh
cargo test --locked -p zipzi-core
cargo check --locked -p zipzi-core --all-targets
```

`image::decode_png_bounded` checks encoded bytes, expected header dimensions and
conservative decoder/conversion workspace before allocating output. Its decoder
bounds chunk storage, skips text/ICC decompression and validates checksums through
the image end. `png_decode_workspace_bytes` is the shared preparation upper bound;
`rgba_png_capacity` is the shared observation output capacity. Focused tests:
`cargo test --locked -p zipzi-core --lib image::`.
