"""Route generated value families to readable domain modules.

Only source organization belongs here. Fields, defaults, variants and codecs
continue to come from the compiled Rust contract.
"""

# Keep the old domain imports available when moving a published value family.
# Union variants follow their base type in both domains.
RELOCATIONS = {
    name: (previous, current)
    for (previous, current), names in {
        ("scene", "rig"): (
            "AttachmentSequence", "Bone", "BoneDisplay", "BoneLocal", "BoneRecord",
            "ControlKind", "ControlShape", "Inherit", "Placeholder", "RigConstraint",
            "RigEdit", "Skin", "SkinEntry", "SkinMappingTarget", "SkinRecord", "Slot",
            "SlotMember", "TransformMapping", "TransformProperty",
        ),
        ("common", "rig"): (
            "ConstraintKind", "PathRotation", "PathSpacing", "ScaleYMode", "SequenceFrame",
        ),
        ("motion", "rig"): ("ConstraintChannel",),
        ("physics", "rig"): ("PhysicsConfig",),
        ("scene", "meshes"): ("WeightedVertex",),
    }.items()
    for name in names
}

# Exceptions precede family prefixes: a MeshBinding belongs with bindings,
# while a BlendMode is shared by scene and animation values.
SPECIAL = {
    "GlueBrushMode": "meshes",
    "AnimationIssue": "motion",
    "AnimationIssueCode": "motion",
    "AnimationIssueScope": "motion",
    "AnimationRangeEvents": "motion",
    "AnimationRangeProgress": "motion",
    "Appearance": "common",
    "BlendMode": "common",
    "QuerySource": "common",
    "ParameterActivation": "sampling",
    "ProjectFingerprint": "operations",
    "ImportFormat": "operations",
    "ExportFormat": "operations",
    "CollectionTarget": "operations",
    "SceneBinding": "bindings",
    "SceneKeyform": "bindings",
    "ShapeSamples": "bindings",
    "ShapeValue": "bindings",
    "Column": "bindings",
    "MeshVertexOffset": "motion",
    "MeshInfluenceOffset": "motion",
    "BoneOverlay": "sampling",
    "BoneSelection": "sampling",
    "BoneInfluence": "meshes",
    "Attachment": "scene",
    "SceneTrack": "bindings",
    "SceneReference": "scene",
    "SpaceParentId": "scene",
    "ShapeTarget": "bindings",
    "OriginalShapeTarget": "bindings",
    "ConstraintSample": "blend_shapes",
    "ConversionDomain": "bindings",
    "AxisReduction": "bindings",
    "PartKeyform": "bindings",
    "PartKeyformSlot": "bindings",
    "OffscreenKeyform": "bindings",
    "OffscreenDeletePolicy": "deletion",
    "OrganizationDeletePolicy": "deletion",
    "VertexDeletePolicy": "deletion",
    "VertexContentPatch": "scene_content",
    "PropertyPatch": "scene_edit",
    "ModelSetup": "scene",
    "DocumentAuthoringEdit": "scene_edit",
    "DocumentValue": "scene_edit",
    "PackageAttachment": "resources",
    "SceneContentEdit": "scene_content",
    "SceneContentTarget": "scene_content",
    "SceneContentValue": "scene_content",
    "SceneCopyScope": "scene_content",
    "OffscreenMappingPatch": "scene_content",
    "HierarchyProjection": "organization",
    "Channel": "motion",
    "TrackBinding": "motion",
    "TrackContent": "motion",
    "TrackSharing": "motion",
    "TrackChange": "motion",
    "TrackData": "motion",
    "BeforeFirst": "motion",
    "NumericCurve": "motion",
    "Contribution": "motion",
    "AttachmentKey": "motion",
    "AttachmentTrack": "motion",
    "PhysicsResetKey": "motion",
}

FAMILIES = (
    ("Command", "commands"),
    ("ExportPreflight", "operations"),
    ("Operation", "operations"),
    ("Query", "operations"),
    ("Parameter", "parameters"),
    ("MeshBinding", "bindings"),
    ("MeshCell", "bindings"),
    ("MeshSamples", "bindings"),
    ("MeshConstraint", "bindings"),
    ("Binding", "bindings"),
    ("Blend", "blend_shapes"),
    ("Delta", "blend_shapes"),
    ("Grid", "bindings"),
    ("Mesh", "meshes"),
    ("Manual", "meshes"),
    ("NewMeshVertex", "meshes"),
    ("Vertex", "meshes"),
    ("GlueVertexPair", "meshes"),
    ("Motion", "motion"),
    ("BonePose", "motion"),
    ("Skeletal", "motion"),
    ("Scalar", "motion"),
    ("DrawOrderKey", "motion"),
    ("DeformKey", "motion"),
    ("SequenceKey", "motion"),
    ("SequenceMode", "motion"),
    ("BoneChannel", "motion"),
    ("ConstraintChannel", "motion"),
    ("Expression", "expressions"),
    ("Physics", "physics"),
    ("Pose", "pose"),
    ("Deletion", "deletion"),
    ("Organization", "organization"),
    ("Reparent", "organization"),
    ("Asset", "resources"),
    ("Attachment", "resources"),
    ("ImageInput", "resources"),
    ("Reference", "references"),
    ("Cdi", "references"),
    ("DisplayInfo", "references"),
    ("Model", "references"),
    ("Sample", "sampling"),
    ("SpatialQuery", "sampling"),
    ("Observation", "sampling"),
    ("Render", "sampling"),
    ("Topology", "sampling"),
    ("Scene", "scene_edit"),
    ("Warp", "scene"),
    ("RotationOutput", "rig"),
    ("Part", "scene"),
    ("Transform", "scene"),
    ("RigEdit", "rig"),
    ("Bone", "rig"),
    ("Canvas", "scene"),
    ("ExportSettings", "scene"),
    ("EditorState", "scene"),
    ("CursorPreview", "scene"),
    ("ObjectEditorState", "scene"),
    ("DeformerOriginal", "scene"),
)


def module_for(name):
    if name in RELOCATIONS:
        return RELOCATIONS[name][1]
    if name in SPECIAL:
        return SPECIAL[name]
    for prefix, module in FAMILIES:
        if name.startswith(prefix):
            return module
    return "common"
