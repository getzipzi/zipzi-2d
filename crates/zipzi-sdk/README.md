# zipzi-sdk

Rust authoring API built on immutable Core state and Project resource ownership.
The crate root now exports the new `AuthoringSession`, `Snapshot`, `Draft`,
`PreparedChange`, source identities, publication receipts and soft history types.
The old EditSession/checkpoint/field-handle API is no longer exported or executed.

## Native authoring workflow

`Snapshot::new` validates and pairs a `DocumentState` with its exact `ResourceView`.
`AuthoringSession::new` starts an unsaved document. `AuthoringSession::open` returns
an opened session and resource diagnostics. Project owns no live authoring state.

For a single synchronous batch, `AuthoringSession::edit(description, run)`
returns the command result and publication receipt. It uses the same Draft,
source checks and history as the explicit workflow.

For previews or deferred publication, call `begin_draft`, use `Draft::batch` with its expected `DraftSource`, then consume
it with `prepare` and `AuthoringSession::publish`. Commands cover parameters,
ordinary/BlendShape bindings and keyforms, range/grid conversions, scene and
organization edits, reparenting/grouping, dependency deletion, mesh topology and
manual/alpha mesh generation, Motion/Expression/Pose/Physics, references,
resources, attachments, document fields and EditorState. Motion curve commands
retain the existing interpolation, Bezier split/handle and time-scaling rules;
command failures abort the entire Draft.

`MotionCurveEdit::Share` replaces a continuous track's keys with a reference
to another track's definition. Targets, track IDs and fades stay local.
Check `snapshot.document().motion_curve_users(track)` before a shared edit.
To change only one track, send `MotionCurveEdit::MakeIndependent` followed
by the key edit in one call to `edit_motion_curves`. A single Undo restores
the link and the previous values. See the [save and undo test](tests/project_io.rs).

Editor modeling and scripts use the same Draft operations for sparse bone
weights, posed vertex displacements, Glue, texture padding and ordinary
parameter keyforms. `MeshBindingEdit::Auto` takes stable vertex IDs.
Automatic binding assigns each bone to the nearest island by the distance from
its segment to the triangle surfaces. An island with no assigned bone uses its
nearest bone, including ties. An explicit bind records local points for every
chosen bone so later painting can activate a zero weight in the binding pose.
`MeshBindingEdit::AutoIslands` takes stable vertex IDs and the bones to use for
that edit. Triangles belong to one island when they connect through shared
edges. A seed at a shared corner selects every incident island. A shared vertex
receives the average of its selected islands' results, while vertices exclusive
to unselected islands keep their bindings. An isolated vertex forms its own
island. `Prune` filters by an
optional list of bones, weight threshold and maximum number of influences,
then normalizes each selected vertex. A vertex must retain a positive eligible
influence. Packed or influence-addressed deform tracks keep their original
layout, with discarded influences set to zero.
`MeshPoseDisplacement` names the mesh, writable shape and model-space deltas.
The detached `adaptive_mesh` generator accepts an alpha image or existing
geometry. Publish its result through a Draft to put the mesh in history.
[Generator settings, stages and provenance](src/adaptive_mesh/README.md)

`MotionCurveEdit::PasteKeys` accepts captured key values, new destination IDs
and optional incoming segments. Draft queries compare Warp grids, animation
deletions and export diagnostics against the candidate's publication baseline.
[Cross-client operations and examples](../../docs/archive/plans/editor-sdk-authoring.md)

Motion intervals persist Linear/Auto Smooth/Bezier/Step/Inverse Step, optional
Bezier preset sources and independent Frame Step. Curve commands apply presets,
frame counts, independent or aligned handles, and tidy controls in one Draft.
Automatic-to-manual transitions materialize current compiled handles; applying
an incompatible preset converts restricted Beziers equivalently in that same
transaction. The command rejects a conversion when rounded control times cannot
preserve an unselected interval within numerical tolerance. Scaling or transferring
keys rejects collisions at stored time precision. Batch curve edits check both
ends of every selected interval, including intervals already at the requested
setting. Splits inherit mode and frame count and restart stepping. Deletion
inherits the left interval; common translations and time scaling retain valid
preset sources. Editing a handle or changing normalized shape clears the source.

Commands install affected records through Core Builder tracking. Typed patches
check expected values; domain operations enforce owner/child locks, preserve or
remap stable identities and remove orphan EditorState. Forward references may be
assembled in a batch, whose complete graph must validate before success.
Canonical axis/sample identities remain in the working Builder for later commands.
Glue weight editing accepts a sum up to `1e-6` above one to accommodate imported
single-precision rounding. Preflight preserves the source values. Requested
writes with a tiny excess are normalized while retaining their ratio; already
valid values and unrequested pairs remain exact. Negative, non-finite and
materially overflowing weights are rejected.
Absolute vertex positions can be calculated from Draft::baseline without
accumulating gesture deltas. Conversion admission bounds actual work independently
of history policy. Manual mesh transfer samples ordinary and BlendShape channels.

Frozen queries expose domain projections, reference/deletion analysis, binding
samples and evaluation. Query source is carried by SourcedSnapshot. Animation and
format libraries consume frozen state; Runtime owns host orchestration.

Multiple Drafts may coexist. Ordinary command failure, an ignored command error,
an invalid final graph or a panic ends that Draft. Preparing or publishing consumes
the attempt. The exact Session/generation/publication source must still match;
there is no automatic replay or rebase. Worker values can be sent across threads
without moving the Session. Notifications are queued after formal installation.

`read_snapshot` preserves whether a query observed published or candidate content.
Each Draft sequence caches its immutable snapshot, including the snapshot shown
by a PreparedPreview; publication uses that same content identity. Cloned
snapshots and their image versions remain valid after Session closure.

`reorder_siblings` places selected sibling IDs before or after an anchor in the Part,
Deformer or Bone Tree. Moving rows of the anchor's kind preserves the positions of
other kinds. Target a different kind to change the mixed order. The runtime query
`HierarchySiblings` returns the displayed order, including the queried row.

`duplicate_bone_subtree` returns the copied root ID and copies the chain's setup,
appearance and skin activation. Existing geometry, animation and constraint targets
keep their IDs. `move_bone_subtree` accepts a destination Part and optional parent
bone. Slot meshes, weighted meshes, Bone Tree mesh owners and bone-parented geometry
follow the chain. A mesh shared with bones remaining in the old Part blocks the move.
`dissolve_bone` promotes direct children to the former parent and preserves their
setup pose. Other references to the removed bone use native deletion checks and
report the blocking object. Reparenting preserves bind and setup poses. Animation
at other times can change under the new parent.

## History and project I/O

`session.project().map(|p| p.document_version())` gives the source version.
`session.save_document_version()` reports the target version, currently 53.
`session.upgrade_pending()` can be true on a clean document. Successful
publication updates that state. A failed or cancelled save keeps the original
format and fingerprint for retry.

Undo/Redo restore snapshots and always advance the publication revision. A stale
query cannot become valid again after Undo restores an older ContentId. No-op and
failed edits preserve redo. History has an independent `max_steps` limit and a
soft `target_bytes` goal. An oversized latest step remains undoable; Undo/Redo do
not reject or trim on bytes. `max_steps: 0` explicitly disables retained history.

`save` uses the current project path and fingerprint. `save_as` publishes to a new
path or requires an explicit existing-target fingerprint. It changes destination
metadata without rewriting content, resources or historical paths. `SavedMarker`
contains only the saved ContentId. Undo to that node becomes clean; manually
recreating identical values in a new node may remain dirty.

Synchronous saves use the same split protocol as workers: `prepare_save` /
`prepare_save_as` captures a Snapshot and an exclusive permit, `PreparedSave::write`
performs value-only I/O, and `complete_save` installs the published metadata.
Session remains readable while the permit blocks publication, replacement,
Undo/Redo and other saves. Runtime also blocks Draft writes during project work.
Failed, unentered or panicking work releases its permit. A successful file write
must be completed even after cancellation or client disconnection; dropping that
completion deliberately leaves publication blocked. Wrong-session completion is
rejected without consuming the receipt. File publication failure preserves the
old marker and destination; late cancellation and directory-sync warnings still
install the actual published marker. No validation/history admission follows a
matching save completion.

`PreparedProject::load` is a value-only load result with its original Version;
`publish_loaded` rejects stale results before replacing generation, history,
project context and saved marker. Failed loads preserve the current document.

Run a complete native load/edit/history/save-as workflow with:

```sh
cargo run --locked -p zipzi-sdk --example native_authoring -- INPUT.zipzi NEW_OUTPUT.zipzi
./tools/test-sdk.sh fast
cargo test --locked -p zipzi-sdk --doc
```

## Migration boundary

Stage three domain migration is complete. Core's old mutable Document and
checkpoint/transaction/planner machinery, SDK full-document diff inference and
Project live-document ownership have been removed. Format adapters consume
DocumentState and owned ResourceView values directly.

The fast gate covers SDK library and authoring integration tests. Alpha mesh
algorithms also have a standalone `cargo test --locked -p zipzi-sdk --test alpha_mesh`
gate. Remaining old integration targets and examples are migration inputs for
host migration and final cleanup; these gates do not imply their full coverage.

Observe, Runtime domain/wire handlers, Editor and Python Local/Connected now use
this API directly. Workspace production builds are covered separately from the
legacy aggregate regression targets, which still need stage-five cleanup and
migration in the [architecture plan](../../docs/archive/plans/authoring-architecture.md).
