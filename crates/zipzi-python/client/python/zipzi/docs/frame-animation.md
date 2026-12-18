# Animate a mesh with an image sequence

A sequence changes the image on one mesh. An [attachment key](rig.md#read-and-edit-slot-animation)
selects a slot placeholder, which can switch the entire mesh or hide it. A
[rendered PNG sequence](animation.md#preview-and-deliver-the-same-revision)
is an export of the whole scene.

Run the Python blocks in order in one script. They use CPU sampling and a
new, unsaved project. Install the matching `zipzi-native` for Local or use
`zipzi.connect()` in the last block with a compatible host. No input files,
GPU, bones or slots are needed. For an existing project start with the
[read-only inventory](animation.md#find-a-blink).

## Create a 12 FPS loop

The bundled scene provides a red triangle and an Angle parameter. Add a blue
image and two motions in one Draft. The colors stand in for open and closed
eyes. Replace the two IDs with image assets from your own project to use your
artwork. For larger uploads see [images and bulk data](guide.md).

<!-- example: create-sequence -->
```python
from uuid import uuid4
import zipzi
from zipzi import animation as a, values as v
from zipzi.docs import recipes


def create_sequence(session):
    caps = session.runtime.capabilities()
    if "mesh_sequences_v1" not in caps:
        raise RuntimeError("Use a host with mesh_sequences_v1")
    angle, mesh_id, red = recipes.create_scene(session)
    blue = str(uuid4())
    with session.draft("Flash and blink") as draft:
        draft.apply(
            v.CommandCreateAsset(id=blue, name="Blue"),
            v.CommandReplaceImage(
                id=blue,
                input=v.ImageInputRgba(width=1, height=1, bytes=(0, 0, 255, 255)),
            ),
        )
        model = draft.model
        mesh = model.meshes.by_id(mesh_id)
        edit = model.edit()
        edit.sequence(mesh, images=[red, blue], setup=0)
        flash = edit.motion("Flash", fps=30, end_frame=30)
        flash.sequence(mesh, {0: a.loop(fps=12)})
        blink = edit.motion("Blink", fps=30, end_frame=12)
        blink.sequence(mesh, {0: a.hold(0), 6: a.hold(1), 12: a.hold(0)})
        edit.apply(draft)
        pose = draft.model.motions.by_id(flash.id).at([0, 2.5, 5, 7.5])
        states = [f.sequences[mesh_id] for f in pose.sample()]
        assert [s.image_asset_id for s in states] == [red, blue, red, blue]
        print("Flash", [s.frame for s in states])
    return mesh_id, angle
```

The first print is `Flash [0, 1, 0, 1]`. The clip runs at 30 author frames
per second. Each image lasts 1/12 second, or 2.5 author frames. A loop key
cycles images until the next key or the end of the motion. The builder makes
a one-shot motion, so set `end_frame` long enough to cover the desired cycles.
For eight images at 12 FPS, sample author frames 0, 2.5, 17.5 and 20 at 30 FPS
to check indices 0, 1, 7 and 0.

Use `a.SequenceStep(mode=v.SequenceMode.PINGPONG, fps=12, index=0)` to bounce.
[SequenceMode](reference/values-motion.md#zipzi-values-sequencemode) also has
ONCE and reverse variants. HOLD uses an exact zero-based image index.
Playback modes use an offset in steps, so reverse playback at offset zero
starts at the last image. The equivalent native write for Flash is
`v.MotionCurveEditWriteSequenceKey(mesh=mesh_id, key=v.SequenceKey(time=0, mode=v.SequenceMode.LOOP, index=0, delay=1/12))`
inside `v.CommandMotionCurve`. Native time and delay are in seconds.

## Inspect and edit an existing sequence

On an existing model, `recipes.inspect_sequences(model)` returns direct
`(motion, track, mesh)` triples. Use `mesh.record().sequence` for the ordered
table and `track.keys` for the playback instructions. Check `motion.calls`
and `model.applications` for reused outputs.

Run this trial after creation. It changes a single image choice without moving a
vertex. A difference at author frame 6 is expected. Cancelling preserves the
original blink. Only edit a direct unshared key through this helper.

<!-- example: inspect-sequence -->
```python
def inspect_sequence(session, mesh_id):
    model = session.model
    mesh = model.meshes.by_id(mesh_id)
    assert mesh.sequence_frame_count == 2
    blink = model.motions["Blink"]
    (track,) = blink.tracks.filter(kind=v.MotionTrackKind.SEQUENCE)
    key = track.keys.at_frame(6)
    assert key.sequence.index == 1
    pose = blink.at(6)
    caps = session.runtime.capabilities()
    if "clip_selection_v1" in caps:
        (solo,) = pose.only(track).sample()
        (muted,) = pose.exclude(track).sample()
        assert solo.sequences[mesh_id].frame == 1
        assert muted.sequences[mesh_id].setup
    if "clip_trace_v1" in caps:
        (trace,) = pose.explain(mesh)
        assert any(c.discrete and c.discrete["key"] == key.id for c in trace.contributions)

    edit = model.edit()
    edit.set_sequence_key(key, index=0)
    with session.draft("Try a different eye", expected=model.version) as draft:
        edit.apply(draft)
        trial = draft.model.motions.by_id(blink.id)
        change = recipes.compare_motion(blink, trial, (0, 6, 12))
        assert change is not None and change.path[:2] == ("sequences", mesh_id)
        assert trial.tracks.by_id(track.id).keys.at_frame(6).id == key.id
        draft.cancel()
```

To change mode and speed together use `edit.set_sequence_key(key, step=a.loop(fps=8))`.
For nested reuse pass `blink.presets.for_sequence(mesh)` to
[`call.apply_presets`](functions.md#retime-one-occurrence). A linked member
uses its source's timeline. A key written through it affects other readers.
Its displayed frame is clamped to its own table. With a static source it can
show its own setup image but cannot accept playback keys.

## Reorder images safely

This trial reverses the table. Hold keys and setup follow retained frames.
Loop offsets stay unchanged, so check the loop again. Existing indices always
refer to the original table, even when two frames use the same asset.

<!-- example: reorder-sequence -->
```python
def reorder_sequence(session, mesh_id):
    model = session.model
    mesh = model.meshes.by_id(mesh_id)
    (before,) = model.motions["Blink"].at(6).sample()
    edit = model.edit()
    edit.sequence(mesh, images=[v.MeshSequenceFrameExisting(index=i) for i in (1, 0)])
    with session.draft("Reverse images", expected=model.version) as draft:
        edit.apply(draft)
        (after,) = draft.model.motions["Blink"].at(6).sample()
        assert after.sequences[mesh_id].frame == 0
        assert after.sequences[mesh_id].image_asset_id == before.sequences[mesh_id].image_asset_id
        draft.cancel()
```

Asset IDs create new frames using base UVs. Use `MeshSequenceFrameImage`
for custom UVs or rigid positions in vertex order. Use
`MeshSequenceFrameExisting(index=i, replacement=...)` to replace a retained frame.
To keep only old frame 1 and redirect references to removed frame 0, pass
`images=[v.MeshSequenceFrameExisting(index=1)], redirects={0: 0}`.
Clear with `images=[]` after removing all readers. For locks and reference
conflicts see [diagnostics](diagnostics.md#sequence-problems).

## Drive a blink with a parameter

Run after the two cancelled trials. Map Angle values 0 and 1 to Blink frames
0 and 6. This publishes a Character application, samples it without launching
a player, then disconnects and undoes the disconnection. It needs
`function_values_v5` and `function_inspection_v5`.

<!-- example: drive-sequence -->
```python
def drive_blink(session, mesh_id, angle):
    model = session.model
    edit = model.edit()
    binding = edit.drive_sequence(
        model.motions["Blink"], model.meshes.by_id(mesh_id), at="eye",
        parameter=model.parameters.by_id(angle), frames={0: 0, 1: 6},
    )
    with session.draft("Connect the eye", expected=model.version) as draft:
        edit.apply(draft)

    def read_eye():
        report = recipes.sample_parameters(session, ({angle: 0}, {angle: 1}))
        return [row["sequences"][mesh_id]["frame"] for row in report["frames"]]

    assert read_eye() == [0, 1]
    model = session.model
    edit = model.edit()
    edit.disconnect_sequence(model.applications.by_id(binding.id))
    with session.draft("Disconnect the eye", expected=model.version) as draft:
        edit.apply(draft)
    assert read_eye() == [0, 0]
    session.undo()
    assert read_eye() == [0, 1]
```

Choose a reusable source motion with a single time input. The connection
exports only the selected sequence.
Disconnecting keeps the call. Inspect other readers before editing a shared
definition. For a native graph use `FunctionEditScalarKey` with seconds,
`FunctionEditAddCall` with a time argument and `FunctionEditApplyPreset`
with the selected preset ID. `FunctionEditRemoveDiscrete` takes the application ID.

## Run the examples

The script owns this empty session and discards it after the checks.

<!-- example: run-sequence -->
```python
def run(runtime):
    session = runtime.sessions.create()
    try:
        mesh_id, angle = create_sequence(session)
        inspect_sequence(session, mesh_id)
        reorder_sequence(session, mesh_id)
        drive_blink(session, mesh_id, angle)
    finally:
        session.close(discard_modified=True)


if __name__ == "__main__":
    with zipzi.local() as runtime:
        run(runtime)
```

For delivery follow [preview and render](animation.md#preview-and-deliver-the-same-revision)
with the same source and motion ID. Use native project save for editable sequences.
Check format preflight before exporting to external authoring formats.
