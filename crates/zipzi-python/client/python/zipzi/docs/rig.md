# Bones, slots and skins

A bone supplies a coordinate system. A slot on that bone lists candidate meshes
and controls. To select a member, Zipzi looks up the slot's current placeholder
in the active skins. Two skins can map the same placeholder to different meshes.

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
            id=forearm, parent_id=upper_arm, name="Forearm", length=10,
            inherit=rig.Inherit.NORMAL, setup=replace(rest, x=10))),
        v.CommandRig(edit=rig.RigEditCreateSlot(
            id=slot, bone=upper_arm, name="Sleeve", placeholder=sleeve)),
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

## Read and edit Slot animation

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
