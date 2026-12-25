# Frame animation with slot attachments

Use a separate mesh for each drawing. Assign the meshes to placeholders in
one slot and map them in the active skin. Each drawing keeps its geometry,
texture coordinates and weights. See [rig editing](rig.md).

## Drive a blink with a parameter

For a slot named Eyes with closed, half and open placeholders, map the
EyeOpen parameter to the three states. A step holds its value until the next key.

```python
model = session.model
slot = model.slots["Eyes"]
edit = model.edit()
edit.attachment(slot, model.parameters["EyeOpen"], {
    0.0: slot.placeholders["closed"],
    0.5: slot.placeholders["half"],
    1.0: slot.placeholders["open"],
})
with session.draft() as draft:
    edit.apply(draft)
```

For timed switches use `MotionBuilder.attachment` with author frames.
A value of `None` hides the slot. Sample the motion and check
`frame.slots[slot.id].mesh_id` to verify the resolved drawing.

## Inspect an imported sequence

Existing native projects and Spine imports can contain mesh image sequences.
Read `mesh.sequence_frame_count` and `key.sequence` to inspect the imported
track. Playback keys use seconds. Read `frame.sequences[mesh.id]` for the
resolved image and frame index. A hidden mesh can still have a frame index.
See [animation inspection](animation.md) for visibility and sampling.
