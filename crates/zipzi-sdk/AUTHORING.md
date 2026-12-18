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

## Mesh sequences

Use a mesh sequence to change the image on one mesh. Use a slot attachment
track to select a placeholder or hide the slot. The [runnable example](examples/frame_animation.rs)
creates an independent mesh, adds two images and verifies a 12 FPS loop.

1. Register the images and create the mesh. Call `Commands::edit_mesh_sequence`
   with a `MeshSequenceEdit` and ordered `MeshSequenceFrame::Image` entries.
   Omitted UVs use the mesh's base UVs. Setup selects a zero-based frame
   when no playback key contributes.
2. Create the motion and call `Commands::edit_motion_curve` with
   `MotionCurveEdit::WriteSequenceKey`. Native `SequenceKey::time` and
   `delay` are in seconds. Use `Hold` with an image index and zero delay,
   or a playback mode with a step offset and a positive delay. At 12 FPS
   each image lasts 1/12 second, or 2.5 author frames on a 30 FPS motion.
3. Sample the clip with `MotionEditingPreview`. Check both the index in
   `pose.sequences` and the visible drawable's `texture_asset_id`. Linked
   members read the source timeline and clamp the index to their own tables.
   A static source allows setup images only.

For reordering, `MeshSequenceFrame::Existing` refers to the original table.
Setup and Hold references follow retained frames. Use `MeshSequenceRedirect`
to map removed indices to new destinations. Playback offsets stay unchanged.
Disconnect readers before removing the table with an empty frame list.

The [Python walkthrough](../zipzi-python/client/python/zipzi/docs/frame-animation.md)
also covers isolating a track, tracing its key and driving a sequence with
a parameter through the Runtime.
