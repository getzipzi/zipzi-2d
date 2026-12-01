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
