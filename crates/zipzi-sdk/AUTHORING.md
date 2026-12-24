# Authoring contracts

`Snapshot` pairs a frozen Core model with the immutable image versions it
references. Use `AuthoringSession::read_snapshot` to capture the published version,
or `Draft::read_snapshot` to read a candidate at its current sequence.

A typed `Command` uses an `ObjectAddress` for an authored object. Positions
selected by a query belong to that query's full source. A successful batch
validates the complete candidate and advances its sequence. A command failure
ends the Draft. Specialized previews prepare an isolated result and install it
only on success.

Prepare and publish the same candidate. Publication checks its base Version and
adds a single history step for its net writes. Undo and Redo restore previous
snapshots and advance the publication revision. When two Drafts share a base,
the first publication advances the Version and the second becomes stale.

Domain rules still govern identities, ownership and order. Copies allocate
identities for owned content and keep shared references. Topology changes
transfer dependent shapes using the domain policies. Owner/child locks and
dependency checks apply to commands and typed patches.

See the [SDK workflow](README.md) for project I/O and runnable examples, and
the [implementation plan](../../docs/archive/plans/authoring-architecture.md) for
model validation, conversion, publication and resource ownership details.

## Batching curve edits

Group adjacent `MotionCurveEdit::WriteBoneKey` commands for the same clip,
then set interpolation and submit consecutive `BezierHandle` edits together.
The runtime preserves command order and returns one outcome per command.
Skeletal handle edits share validation within each run. See the
[Python example](../zipzi-python/client/python/zipzi/docs/animation.md#batch-curve-edits).

## Slot setup and drawing order

Use `RigEdit::CreateSlot` with all named placeholders and an optional
`setup_placeholder_id`. Use `RigEdit::single_slot` for one selected choice
named after the slot. `RigEdit::MoveDrawing` positions an independent mesh
or slot relative to another member of its setup drawing group. New PSD
layers leave nine integer priorities between consecutive raster layers.

## Frame animation

Use Slot attachments to switch between meshes. Map the candidates through skin
placeholders and use `MotionCurveEdit::WriteSlotAttachment` to select a placeholder
or hide the slot. Imported image sequences remain available for playback. Their
frames, keys and Character mappings are read-only. Scaling the entire motion
would move sequence keys, so retime only the editable tracks in that motion.
