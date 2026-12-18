# The parameter moves but the picture stays still

Local or Connected, read-only. Continue from [the shared turn](functions.md#one-control-and-a-head).
Clip sampling uses the editing baseline and author frames. Playback
(`SampleInputAnimation`) uses seconds, scheduled activation, fades and optional
physics. Match `motion_positions.local_time` and loop index before comparing.
`QueryFunctionSources` shows possible writers. The trace records executed writes.

<!-- example: explain-turn -->
```python
model = session.model
motion = model.motions.by_id(shot.id)
pose = motion.at(28)
head = model.bones.by_id(head_id)
caps = model.describe().capabilities
full, = pose.sample(bones=[head])
if "clip_selection_v1" in caps:
    solo = pose.only(motion.tracks.by_id(turn.id))
    still, = solo.sample(bones=[head])
    assert still.bones[head.id].local_before_constraints.rotation == 0
    print(full.compare(still, fields=("bones", "slots")))
    if "clip_trace_v1" in caps:
        trace, = solo.explain(head)
        for write in trace.contributions:
            print(write.path, write.reads, write.weight, write.after, write.reason)
        assert any(w.reason == "zero_weight" for w in trace.contributions)
```

Turn reaches 1. Amount is excluded and its default 0 produces zero weight.
Include both tracks to recover 6.4 degrees. Check later writes, bone activation,
constraints, slot membership and skin when a local change is invisible.
Without the relevant capability the selected or traced read raises
`UNSUPPORTED_OPERATION`. Keep using full samples. Request a PNG via
`pose.observe(view)` only with `gpu_observation` and compare matching viewports
using `zipzi.inspection.compare_packets`.

## Change a saved key

Continue after the shared turn, before Pair. This exercise owns the scratch
Session. It saves to a new path, reopens, tries a change, cancels, then
publishes and saves a second file. Never reopen a borrowed Editor document
for this check. Pass an empty directory as `folder` (a pathlib Path).

<!-- example: saved-key -->
```python
original = folder / "listen.zipzi"
with session.save(original) as job:
    job.wait()
with session.open(original) as job:
    job.wait()
model = session.model
motion = model.motions.by_id(shot.id)
key = motion.tracks.by_id(strength.id).keys.at_frame(0)
before = motion.at(range(91)).sample(bones=None)
for publish in (False, True):
    edit = model.edit()
    edit.set_key(key, value=0.4)
    with session.draft("Half", expected=model.version) as d:
        edit.apply(d)
        after = d.model.motions.by_id(shot.id).at(range(91)).sample(bones=None)
        assert abs(after[28].bones[head_id].local_before_constraints.rotation - 3.2) < 1e-5
        assert all(x.compare(y, fields=("slots",)) is None for x, y in zip(before, after, strict=True))
        if not publish:
            d.cancel()

changed = folder / "half.zipzi"
with session.save(changed) as job:
    job.wait()
with session.open(changed) as job:
    job.wait()
motion = session.model.motions.by_id(shot.id)
assert abs(motion.tracks.by_id(strength.id).keys.by_id(key.id).value - 0.4) < 1e-6
```

Shared parameter curves require explicit `make_independent=True`. A shared
parent or clock requires a graph-level decision. Keep IDs, refresh references
after every publication and fetch a fresh `draft.model` after any native
commands. Compare original motion records separately from bones, slots and
visible drawables. Parameter metadata can grow while pixels stay identical.

## Sequence problems

Start with [a two-image trial](frame-animation.md#inspect-and-edit-an-existing-sequence).
Read `frame.sequences[mesh.id]` for the final index and image asset. A mesh
can have a sequence state while hidden. Check `frame.slots[slot.id].mesh_id`
for a slot member and request `sample(drawables=True)` for visible geometry.
For linked members check `state.source` and the member's own frame count.

Use `pose.explain(mesh)` with `clip_trace_v1`. Inspect `c.reason` and, for
executed writes, `c.discrete["key"]`, `c.discrete["seconds"]` and
`c.discrete["overridden"]`. Before its first key a track supplies no index.
Character can override setup, Motion can override Character and a matching
Slider can override Motion. Muting a track leaves other layers active.
Use `recipes.sample_parameters` to isolate Character from the player.

| Symptom or error | Check |
| --- | --- |
| UNSUPPORTED_OPERATION | Check `mesh_sequences_v1` for image tracks, `clip_selection_v1` for filtering and `clip_trace_v1` for tracing. Older full samples may omit sequences. |
| MESH_SEQUENCE_REQUIRES_EDIT | Keep the table unchanged in PutMesh. Use `edit.sequence` or CommandEditMeshSequence. |
| MISSING_MESH_SEQUENCE | Verify the target and its shared timeline source both have tables before writing keys. |
| INVALID_SEQUENCE_KEY | Check the Hold index against the source count and use positive seconds per image for playback. |
| SEQUENCE_SETUP_IN_USE or SEQUENCE_FRAME_IN_USE | Retain the old frame or redirect its old index to a valid new index. |
| SEQUENCE_IN_USE or SEQUENCE_SOURCE_IN_USE | Remove readers or detach linked tables before clearing the source. |
| SHARED_SEQUENCE_CONFLICT | Inspect all targets of the shared key before reordering frames. Separate conflicting readers first. |
| OBJECT_LOCKED | Check the mesh, slot, track and affected keys before retrying in a new Draft. |

## The host rejected a request

- **RESOURCE_LIMIT**. Use mesh summaries, request individual geometry only
  when needed and split oversized writes explicitly. Pose batches at most 64
  positions, preserving order. A stale source invalidates the entire read.
- **INVALID_SAMPLE_INPUT**. Check Clip capabilities, motion-local track IDs,
  non-overlapping call paths and independently routable outputs.
- **Lost reply**. Keep the Draft and Runtime alive. Resolve
  `zipzi.recover_call(error)` for OutcomeUnknown before doing more work.
  After a confirmed rejection inspect `draft.state`. An executed failure can
  end the Draft. [Recovery rules](lifecycle.md)
