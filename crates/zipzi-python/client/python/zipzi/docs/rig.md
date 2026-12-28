# Bones, slots and skins

A bone supplies a coordinate system. A child can inherit from a Bone or Warp
in another Part. Use `SpaceParentIdBone` or `SpaceParentIdWarp` for the parent.
`CommandReparentBone` keeps the current Part. A native chain retains its bind
and setup transforms. For a sampled chain or Warp parent, pass the edited
`parameter_values` to preserve geometry at that pose. Omitted parameters use
their defaults. A conflicting local motion track stops the operation and
identifies the affected channel, clip and track.

A bone below a Warp supports local editing and direct motion. Its sampled
`capabilities` identify the nearest Warp and explain why it cannot serve as a
skin influence or solver input. A slot on an eligible bone lists candidate meshes
and controls. To select a member, Zipzi looks up the slot's current placeholder
in the active skins. Two skins can map the same placeholder to different meshes.
To find an existing bone ID by clicking its joint or shaft in a PNG, see
[pixel picking and chain preview](guide.md#pick-a-bone-from-a-png-and-preview-its-chain).

## Create a pivot

Use a zero-length Bone to rotate children around a point. The tip coincides
with the origin and the local axes still rotate. This example places a pivot
at (25, 50) in model space.

```python
from uuid import uuid4
from zipzi import values as v

pivot = str(uuid4())
with session.draft("Create a pivot") as draft:
    draft.apply(v.CommandScene(edit=v.SceneEditCreate(
        id=pivot, name="Pivot",
        object=v.SceneCreateBone(origin=v.PreciseVec2(x=25, y=50)))))
```

Both `SceneCreateBone` and `v.Bone` default to zero length. When using
`CommandCreateBone`, omit `length` or pass `length=0` for a pivot. For a
segment, set the length on `v.Bone` or use `CommandCreateBoneSegment` when
you know both endpoints.

To group existing objects, pass a `SceneEditCreate` with `SceneCreateBone()`
or `SceneCreateWarp()` to `CommandGroupDeformer` and list the object IDs in
`sources`. Omitting the Bone origin centers the pivot on the selection.

To keep children when removing their parent, use `DeletionTargetRemoveBone`
for a Bone or `DeletionTargetRemoveDeformer` for a Warp. To delete the entire
subtree, use `DeletionTargetBoneSubtree` or `DeletionTargetDeformer`, respectively.

## Capture and restore a shape

Use `SceneContentEditDeformerOriginal` with the Bone or Warp ID and the
current parameter values in `context`. `OriginalShapeTargetBase` edits setup.
For a sampled shape, pass `OriginalShapeTargetOrdinary(samples=...)`. Map each
geometry binding ID to its own tuple of sample IDs in axis order. For example,
if X and Y use separate tables and Y has two axes, pass
`{x_binding: (x_key,), y_binding: (row_key, column_key)}`. Include the
lattice binding for a Warp. Omit groups that only affect appearance.

`DeformerOriginalActionUpdate` records that geometry in canvas coordinates.
`DeformerOriginalActionRestore(allow_resize=False)` writes to the selected
samples and uses setup for unsampled fields. Appearance and other samples stay
unchanged. A stale address, missing geometry group, active displacement or
incompatible shared scale aborts the edit.

## Resolve an eye slot

Use the [switch inventory](animation.md#find-a-blink) on either host. A
placeholder belongs to one slot. Its name can differ from the mesh name.
`slot.options().mappings[skin.id]` gives the entries for that skin, including
an empty tuple for a skin without entries here. Match each entry's
`placeholder_id` and inspect its `target_id` in the slot members.
Sample again after changing setup skins in a Draft. The same placeholder
may now resolve to another mesh.

In `frame.slots[slot.id]`, a missing placeholder means hidden. A selected
placeholder with no member is unresolved. A member without a mesh can be a
control. Check each eye separately and write the original slot's placeholder
or explicit `None`. A placeholder from another slot raises ValueError.

## Build a sleeve slot

This example gives an arm two sleeves. Start with a session, the ID of an
existing Part (`part_id`), and the IDs of two meshes in that Part
(`short_mesh` and `long_mesh`). Start with unbound meshes in model space, each
available to join the sleeve slot.

<!-- example: sleeve-rig -->
```python
from dataclasses import replace
from uuid import uuid4
from zipzi import values as v
from zipzi.values import rig

upper_arm, forearm, slot, sleeve = (str(uuid4()) for _ in range(4))
short_skin, long_skin = (str(uuid4()) for _ in range(2))
rest = rig.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
part = v.PartId(value=part_id)

with session.draft("Rig the sleeves") as draft:
    draft.apply(
        v.CommandCreateBone(part_id=part, bone=rig.Bone(
            id=upper_arm, name="Upper arm", length=10, inherit=rig.Inherit.NORMAL, setup=rest)),
        v.CommandCreateBone(part_id=part, bone=rig.Bone(
            id=forearm, parent_id=v.SpaceParentIdBone(value=upper_arm), name="Forearm", length=10,
            inherit=rig.Inherit.NORMAL, setup=replace(rest, x=10))),
        v.CommandRig(edit=rig.RigEditCreateSlot(
            id=slot, bone=upper_arm, name="Sleeve",
            placeholders=(rig.Placeholder(id=sleeve, name="Sleeve"),),
            setup_placeholder_id=sleeve)),
    )
    for skin, name, mesh in ((short_skin, "Short", short_mesh), (long_skin, "Long", long_mesh)):
        draft.apply(
            v.CommandRig(edit=rig.RigEditCreateSkin(id=skin, name=name)),
            v.CommandRig(edit=rig.RigEditSetSkinMapping(
                skin=skin, slot=slot, placeholder=sleeve,
                target=rig.SkinMappingTargetMesh(value=mesh))),
        )
    draft.apply(v.CommandRig(edit=rig.RigEditSetDefaultSkin(skin=short_skin)))
```

The slot starts on the `sleeve` placeholder. With the short skin as the fallback,
select the long skin in setup to display the other mesh. Later skins in the
setup list take priority when several map the same placeholder. An empty list
returns this example to the short sleeve.

Set `enable_mesh=True` on `RigEditSetSkinMapping` when the target is a
hidden PSD layer meant to appear when the Slot selects it. This enables the
mesh in the same Draft as the mapping.

<!-- example: switch-sleeve -->
```python
with session.draft("Switch to the long sleeve") as draft:
    draft.apply(v.CommandRig(edit=rig.RigEditSetSetupSkins(skins=(long_skin,))))
```

A skin can also activate bones and constraints marked `skin_required`. Set
those IDs with `RigEditSetSkinActivation`. A path constraint targets a slot
and follows its selected path control, so switching a skin can change the path.
[SkinRecord](reference/values-rig.md#zipzi-values-skinrecord) · [RigConstraint](reference/values-rig.md#zipzi-values-rigconstraint)

To bend either sleeve at the elbow, give that mesh vertex weights.
[Skinning and vertex weights](skinning.md) · [Rig value reference](reference/values-rig.md)

Use `CommandPutBone(bone=updated_bone)` to replace setup values and
`CommandDissolveBone(id=bone_id)` to promote a bone's children when removing
it. General deletion takes a `DeletionRequest` through
`CommandDelete(request=...)`.

## Key an FK pose at a clip frame

This example turns the forearm 25 degrees in model space, then places the wrist
at an absolute model point and aims its positive X axis at 40 degrees. The
command samples the clip, solves the parent first and writes the native channels
in a single Draft. Reversing the target list produces the same pose.

<!-- example: key-arm-pose -->
```python
from zipzi import values as v

turn = v.BonePoseTarget(bone=forearm, space=v.BonePoseSpace.WORLD,
                        mode=v.BonePoseMode.OFFSET, rotation=25)
place = v.BonePoseTarget(bone=wrist, space=v.BonePoseSpace.WORLD,
                         mode=v.BonePoseMode.SET, x=12, y=7, rotation=40)
with session.draft("Key the arm pose") as draft:
    draft.apply(v.CommandWriteBonePose(clip=clip_id, frame=12, targets=(place, turn)))
```

Frames start at zero, accept fractions and end at the authored duration times
fps. The solver uses the clip's parameter tracks and existing bone keys at that
frame. Its input and targets are FK transforms before constraints. IK, paths
and physics can move the displayed result afterward. For a Warp child the
command follows the sampled lattice, including its motion displacements.
If the lattice folds, a world-space inverse can fail and the entire edit rolls
back. Use `PARENT` to key the desired UV coordinates directly.

| Space | Axes and origin |
| --- | --- |
| `WORLD` | Model origin and axes, independent of the camera. |
| `PARENT` | Updated parent coordinates. A direct Warp child uses U and V for position and the tangent at that point for orientation. A root uses model coordinates. |
| `LOCAL` with `SET` | Parameter-driven bone frame before its own motion contribution, under the updated parent. Zero position and angle reproduce that reference origin and X direction. |
| `LOCAL` with `OFFSET` | Current animated origin and axes, under the updated parent. A positive X displacement follows the bone's X axis. |

Position units include the selected frame's scale. Angles are measured in that
frame from positive X towards positive Y, including reflections. An omitted
coordinate retains its sampled value in that frame. World and Local position
edits key both native translations because their axes can mix. Parent position
edits key just the named coordinates. A rotation-only edit leaves both position
tracks untouched. Same-time edits retain their track and key IDs.

Spatial angles choose the nearest equivalent native rotation. Use
`MotionCurveEditWriteBoneKey` for an explicit multi-turn channel value.
A collapsed basis that prevents inversion returns `SINGULAR_BONE_SPACE`.
[Pose targets](reference/values-motion.md#zipzi-values-boneposetarget)

To change how the bone travels between two keys, edit the outgoing channel
interval in a Draft. You can sample the resulting world-space pose at a
fractional frame before publishing. [Edit and verify a bone curve](animation.md#change-a-handle-and-measure-its-effect)

## Read and edit Slot animation

Attachment keys choose placeholders. A mesh can also change images while
the placeholder stays fixed. Check [mesh sequences](frame-animation.md)
and the selected skin before assuming a blink is missing.

Discover clips with `QueryMotionSummaries` and tracks with `QueryMotionTracks`.
These return metadata even for motions whose complete `MotionClip` exceeds a
control response. A summary includes edit duration, fps, the loop period in
seconds when looping, and the number of tracks and events. The following reads
one Slot from a known clip, including switches on either end of the interval.

```python
source = session.source
summary, = session.query(v.QueryMotionSummaries(clip=clip_id, offset=0, limit=1),
                         source=source).records(v.MotionSummary)
offset = 0
while True:
    page = session.query(v.QueryMotionTracks(clip=clip_id, kind=v.MotionTrackKind.ATTACHMENT,
                                             offset=offset, limit=64), source=source)
    track = next((t for t in page.records(v.MotionTrackSummary) if t.target_id == slot_id), None)
    offset = page.value["next_offset"]
    if track is not None or offset is None:
        break
if track is not None:
    page = session.query(v.QueryMotionKeys(clip=clip_id, track=track.id, start=8 / summary.fps,
                                           end=9 / summary.fps, offset=0, limit=64), source=source)
    for key in page.records(v.AttachmentKey):
        print(key.id, key.time, key.placeholder_id)
```

Track pages follow stored order within the selected clip. Key pages follow stored
time order and include all authored keys at equal timestamps. Offsets count
filtered rows. Continue until `next_offset` is `None`. Each page takes 1–256
records and shares the normal response byte limit. If a page exceeds the limit,
reduce the page size. A single oversized key still exceeds the limit. Pass the
original Published or Draft source on every page. After a stale-source error,
restart the read at the new source.

`QueryObjects` and `QueryCollection` retain complete motion and ordinary curve
payloads. For skeletal tracks they return `MotionTrackSummary`. Both generic and
scoped key reads return `MotionKey` for ordinary and scalar curves, and the
native key type for timed tracks, such as `AttachmentKey` or `DeformKey`.

```python
with session.draft("Change expression") as draft:
    draft.apply(v.CommandMotionCurve(clip=clip_id, edit=v.MotionCurveEditWriteSlotAttachment(
        slot=slot_id, time=8 / summary.fps, placeholder_id=blink_placeholder)))
```

One Slot selects one placeholder at a time. Map open and closed eyes to two
placeholders in the same Slot and skin for an exclusive switch. Use separate
Slots for drawings that must overlap. Pass `placeholder_id=None` to hide a
Slot. To restore the preceding key or setup selection, use
`MotionCurveEditDeleteKeys` with its track and key IDs. To change the switch
time while preserving identity, use `MotionCurveEditMoveKeys` with the same
IDs, the new clip-local time and a point value of zero.

## Create hidden alternatives and place them between layers

Register all choices when creating the slot. Omitting `setup_placeholder_id`
leaves the slot empty in setup. To start visible, supply one of the choice IDs.
Skin mappings can reference any of the choices in the same Draft batch.

```python
from zipzi import values as v

draft.apply(
    v.CommandRig(edit=v.RigEditCreateSlot(
        id=slot, bone=upper_arm, name="Folded arms",
        placeholders=(v.Placeholder(id=left, name="Left on top"),
                      v.Placeholder(id=right, name="Right on top")),
        setup_placeholder_id=None)),
    v.CommandRig(edit=v.RigEditMoveDrawing(id=slot, anchor=torso_mesh, after=True)),
)
```

New PSD imports assign raster priorities 0, 10, 20 and so on. Existing projects
keep their saved values. `RigEditMoveDrawing` accepts slots and independent
meshes in the same drawing group. Use the slot ID for an attached mesh.
`after=True` places the item above the anchor, `False` below it. The operation
uses the next integer priority, shifting occupied priorities only until a gap.
It edits setup values. Animated draw orders can override them. A nested Part
blocking the move must be repositioned separately.

## Constraint channels

Use `setup={v.ConstraintChannel.BEND_POSITIVE: 1.0}` or
`setup={"bend_positive": 1.0}` on `RigConstraint`. Python exposes snake_case
names and converts them to the serialized channel names on the wire.
