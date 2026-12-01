# Skinning and vertex weights

A mesh can follow one bone through its geometry parent. Use `MeshSkinning`
when several bones should contribute to a vertex. Each `BoneInfluence` stores a
bind point in one bone's local coordinates. At evaluation Zipzi transforms each
bind point by its bone, multiplies by its weight, and sums the results.
[BoneInfluence](reference/values-meshes.md#zipzi-values-boneinfluence) · [MeshSkinning](reference/values-meshes.md#zipzi-values-meshskinning)

Take the arm from [Bones, slots and skins](rig.md). In setup the upper arm is
at the origin and the forearm starts at `(10, 0)`; both have zero rotation and
unit scale. Suppose the long sleeve is a triangle with vertex IDs 10, 20 and 30
at model positions `(0, 0)`, `(10, 2)` and `(12, 0)`. Blend the elbow vertex
equally between the bones. Its bind point is `(10, 2)` in upper-arm space and
`(0, 2)` in forearm space. This keeps the vertex at `(10, 2)` in the setup pose.

The slot mapping attached the initially unbound sleeve to the upper arm. Clear
that geometry parent when applying weights. The upper arm has an identity setup
transform here, so the existing base positions are already in model space.
On a transformed parent, convert the geometry into model space before binding.
All influence bones must belong to the mesh's Part.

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
