# Skinning and vertex weights

A mesh can follow one bone through its geometry parent. Use `MeshSkinning`
when several bones should contribute to a vertex. Each `BoneInfluence` stores a
bind point in one bone's local coordinates. At evaluation Zipzi transforms each
bind point by its bone, multiplies by its weight, and sums the results.
[BoneInfluence](reference/values-meshes.md#zipzi-values-boneinfluence) · [MeshSkinning](reference/values-meshes.md#zipzi-values-meshskinning)

## Bind existing meshes at a reference pose

Use stable mesh and bone IDs. Rigid bindings and weighted influences can span
Parts. Each mesh keeps its Part and drawing order. Pass a native parameter map
for the modeling pose, using `{}` for document defaults. The host captures
geometry before Glue. A clip frame or a running physics simulation cannot be
supplied as this reference. The rigid conversion preserves this pose to the
host's reparent tolerance. It rejects weighted geometry or a change of space
that would invalidate authored Slot deforms or sequence positions.

Adding weights preserves the current Bone or Warp parent. The host freezes the
parent frame in `MeshSkinning.reference`. Each frame, the skinned point returns
to that local space before the current parent transforms it. If an influence
also drives the parent, both contributions affect the result. Bones below a
Warp can be rigid parents. Choose influence bones with `capabilities.skinning`
enabled in the sampled pose.

The following binds a sword blade and hilt to the wrist and binds a hair mesh
to two bones. Both changes publish together. A failure on any target ends the
Draft and rolls back its earlier edits.

<!-- example: bind-sword-and-hair -->
```python
from zipzi import values as v

with session.draft("Bind sword and hair") as draft:
    draft.apply(
        v.CommandBindMeshes(meshes=(blade, hilt), target=v.MeshBindTargetRigid(bone=wrist),
                            parameter_values=reference),
        v.CommandBindMeshes(meshes=(hair,), target=v.MeshBindTargetWeighted(bones=(root, tip)),
                            parameter_values=reference),
    )
```

The first weighted bind calculates bone-local points and initial weights from the
posed vertices and candidate bone segments. Repeating a weighted bind on an
already weighted mesh adds missing bind points and preserves painted weights.

Use `MeshBindTargetWeightedChain(bones=(root, mid, tip), sigma=12.0,
root_anchor_radius=6.0)` for a strand or ribbon. List consecutive bones from
parent to child. Weights vary with projected arc length along the chain.
`sigma` controls the blend width in model units. The optional anchor blends
from full root weight within the given radius of the first joint. Applying
this mode to an existing binding recalculates the weights.

To synchronize overlapping artwork across or within Parts, pass
`MeshBindingEditTransferWeights(source_mesh=base_mesh, vertices=vertex_ids)`
as the edit in `CommandEditMeshBinding(mesh=overlay, edit=..., parameter_values=reference)`.
At each selected target vertex, the command samples the source triangle's weights
and bone-local bind points in the shared modeling pose. With those parameter
values, the target vertex follows that point on the source triangle as the bones
move. An explicit vertex selection requires every selected vertex to overlap.
Omit `vertices` to update all overlapping vertices and preserve the bindings
outside that area. A previously unweighted target needs source coverage for
every vertex.

Use the stable vertex IDs returned by `QueryObjects` to inspect or adjust them.
Here `root_vertex` and `tip_vertex` are the endpoints of the hair mesh.

<!-- example: inspect-and-pin-hair -->
```python
import json
from zipzi.docs.recipes import read_all

pose = v.SampleInputParameters(values=(reference,))
weights = v.SampleSkinWeights(mesh_id=hair, vertex_ids=(root_vertex, tip_vertex))
with session.samples(v.SampleRequest(input=pose, skin_weights=weights)) as job:
    job.wait()
    with job.blob() as blob:
        vertices = json.loads(read_all(blob))["frames"][0]["skin_weights"]["vertices"]
with session.draft("Pin the ends of the hair strand") as draft:
    draft.apply(v.CommandAdjustMeshWeights(mesh=hair, bone=tip,
                                          updates=((root_vertex, 0.0), (tip_vertex, 1.0))))
```

Request `ObservationView(..., skin_weights=v.ObservationSkinWeights(mesh_id=hair,
bone_id=tip))` to see the resulting gradient on the posed hair. Geometry binding
keeps the existing Slot, placeholder mappings and draw order. To choose alternative
artwork, set `RigEditSetSkinMapping` explicitly. Use `RigEditSetSlotDrawOrder`
for the Slot's draw order. These commands can share the binding Draft.
[Slot and skin example](rig.md) · [Batch binding](reference/values-commands.md#zipzi-values-commandbindmeshes)

Lowering a fully weighted bone on a vertex with one other bound bone gives
that bone the remaining weight. If there is no other bound bone, or several
zero-weight bones could receive the remainder, the command reports
`WEIGHT_REMAINDER_UNASSIGNED` and leaves the batch unapplied. Set a positive weight
on the intended receiving bone to start the transition.

## Author individual bind points

Take the arm from [Bones, slots and skins](rig.md). In setup the upper arm is
at the origin and the forearm starts at `(10, 0)`; both have zero rotation and
unit scale. Suppose the long sleeve is a triangle with vertex IDs 10, 20 and 30
at model positions `(0, 0)`, `(10, 2)` and `(12, 0)`. Blend the elbow vertex
equally between the bones. Its bind point is `(10, 2)` in upper-arm space and
`(0, 2)` in forearm space. This keeps the vertex at `(10, 2)` in the setup pose.

The slot mapping attached the sleeve to the upper arm. This example clears
that parent explicitly because the weights already account for the entire arm
motion. The arm has an identity setup transform, so the base positions are
already in model space. To keep an existing parent, use the binding command
above or supply the six components of its reference frame.
The Slot and its mesh share a Part. Influence bones can come from any Part.

<!-- example: weight-sleeve -->
```python
from dataclasses import replace
from zipzi import values as v
from zipzi.values import meshes

def influence(identity, bone, x, y, weight):
    return meshes.MeshSkinInfluence(id=identity, bind=meshes.BoneInfluence(
        bone_id=bone, local=v.Vec2(x=x, y=y), weight=weight))

binding = meshes.MeshSkinning(vertices=(
    meshes.MeshSkinVertex(vertex_id=10, influences=(influence(0, upper_arm, 0, 0, 1),)),
    meshes.MeshSkinVertex(vertex_id=20, influences=(
        influence(0, upper_arm, 10, 2, 0.5), influence(1, forearm, 0, 2, 0.5))),
    meshes.MeshSkinVertex(vertex_id=30, influences=(influence(0, forearm, 2, 0, 1),)),
))
with session.draft("Weight the long sleeve") as draft:
    address = v.ObjectAddress(kind=v.ObjectKind.MESH, id=long_mesh)
    mesh, = draft.query(v.QueryObjects(addresses=(address,))).records(v.Mesh)
    draft.apply(
        v.CommandPutMesh(value=replace(mesh, parent_id=None)),
        v.CommandSetMeshSkinning(mesh=long_mesh, binding=binding),
    )
```

Supply one entry for every geometry vertex using its stable ID. Each vertex
needs at least one influence. Weights must be finite and nonnegative. Keep
influence IDs unique within a vertex and stable across edits so deformation
keys continue to address the same contribution. Setting `binding=None` removes
the mesh's weights. Slot membership and skin mappings still select the sleeve.
[CommandSetMeshSkinning](reference/values-commands.md#zipzi-values-commandsetmeshskinning)

Control shapes can use the same `MeshSkinning` on `ControlShape.skinning`.
When creating or replacing a control you can also pass `weights` as a sequence
of `WeightedVertex` values and leave `shape.skinning` empty. That form assigns
influence IDs from zero in list order for each vertex.
[WeightedVertex](reference/values-meshes.md#zipzi-values-weightedvertex) · [ControlShape](reference/values-rig.md#zipzi-values-controlshape)
