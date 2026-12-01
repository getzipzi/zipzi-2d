//! Typed commands for one isolated Draft batch. These values carry no handles,
//! model mutation, Session ownership or transport recovery behavior.
use crate::physics_document::PhysicsAsset;
use crate::{authoring::*, document::*, model::*};
use serde::{Deserialize, Serialize};
use zipzi_api_derive::ApiShape;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, zipzi_api_derive::ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PropertyPatch {
    Mesh {
        id: String,
        keyform: Option<(String, Vec<String>)>,
        appearance: Appearance,
        draw_order: Option<f32>,
    },
    Parameter {
        id: String,
        minimum: f32,
        maximum: f32,
        default_value: f32,
        decimal_places: i32,
    },
    Part {
        id: String,
        draw_order: f32,
    },
    Glue {
        id: String,
        intensity: f32,
    },
    Motion {
        id: String,
        duration: f32,
        fps: f32,
        fade_in: Option<f32>,
        fade_out: Option<f32>,
    },
    Expression {
        id: String,
        fade_in: Option<f32>,
        fade_out: Option<f32>,
    },
    Export {
        padding_pixels: f32,
        minimum_extent: f32,
    },
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
)]
pub struct MotionKeyRef {
    pub track_id: String,
    pub key_id: String,
}

#[derive(
    Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, zipzi_api_derive::ApiShape,
)]
pub struct MotionKeyMove {
    pub key: MotionKeyRef,
    /// Absolute seconds and raw channel value, calculated from the gesture origin.
    pub point: MotionPoint,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
)]
#[serde(rename_all = "snake_case")]
pub enum MotionInterpolation {
    /// Interpolate linearly between keys before optional frame stepping.
    Linear,
    /// Derive monotone smooth handles from adjacent automatic intervals.
    AutoSmooth,
    /// Interpolate using explicitly editable cubic controls.
    Bezier,
    /// Hold the interval's starting value.
    Stepped,
    /// Use the interval's endpoint value, including at the outgoing start key.
    InverseStepped,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
)]
#[serde(rename_all = "snake_case")]
pub enum MotionBezierHandle {
    Control1,
    Control2,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
)]
#[serde(rename_all = "snake_case")]
pub enum MotionRetimeFixedEnd {
    Earliest,
    Latest,
}

/// Key time order and Bezier roles use dedicated curve operations, never row sorting.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, zipzi_api_derive::ApiShape)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MotionCurveEdit {
    MoveKeys(Vec<MotionKeyMove>),
    /// Insert a stable key, splitting the base curve and inheriting its mode and
    /// frame count. Each new interval restarts stepping, so its rhythm can change.
    InsertKey {
        track: String,
        id: String,
        time: f32,
        value: Option<f32>,
    },
    /// Write one bone-local contribution. The supplied IDs are used when creating
    /// a track or key. A key already at this time keeps its identity.
    WriteBoneKey {
        bone: String,
        channel: crate::skeleton::BoneChannel,
        track_id: String,
        key_id: String,
        time: f32,
        /// Additive offset, or a multiplier on scale channels. None samples the current contribution.
        value: Option<f32>,
    },
    /// Write the XY contribution of a vertex in an ordinary Mesh. A key already
    /// at this time retains its identity and its offsets for other vertices.
    WriteMeshDeformKey {
        mesh: String,
        vertex_id: crate::model::VertexId,
        track_id: String,
        key_id: String,
        time: f32,
        offset: crate::model::Vec2,
    },
    /// Write a bone-local bind-point offset. Influence IDs are scoped to their vertex.
    WriteMeshInfluenceDeformKey {
        mesh: String,
        vertex_id: crate::model::VertexId,
        influence_id: u32,
        track_id: String,
        key_id: String,
        time: f32,
        offset: crate::model::Vec2,
    },
    DeleteKeys(Vec<MotionKeyRef>),
    Interpolation {
        keys: Vec<MotionKeyRef>,
        kind: MotionInterpolation,
    },
    /// Apply a shared easing preset to selected outgoing intervals, retaining frame stepping.
    EasingPreset {
        keys: Vec<MotionKeyRef>,
        preset: crate::motion_curve::MotionEasingPreset,
    },
    /// Set selected outgoing intervals' sample-and-hold; one frame normalizes to Off.
    FrameStep {
        keys: Vec<MotionKeyRef>,
        frame_step: crate::motion_curve::MotionFrameStep,
    },
    BezierHandle {
        end: MotionKeyRef,
        handle: MotionBezierHandle,
        point: MotionPoint,
    },
    /// Move a handle and align the adjacent opposite handle, retaining its
    /// length. Automatic intervals involved become explicit Beziers atomically.
    BezierHandleAligned {
        end: MotionKeyRef,
        handle: MotionBezierHandle,
        point: MotionPoint,
    },
    /// Restore selected outgoing Bezier controls to straight thirds and Custom.
    TidyHandles {
        keys: Vec<MotionKeyRef>,
    },
    ScaleTime {
        duration: f32,
    },
    /// Rescale explicitly selected keys and events around one end of their original span.
    RetimeSelection {
        keys: Vec<MotionKeyRef>,
        events: Vec<String>,
        fixed_end: MotionRetimeFixedEnd,
        /// Absolute clip-local seconds of the moved end.
        moving_time: f64,
    },
}

/// Stable address. Nested objects are identified by their stable child ID.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct ObjectAddress {
    pub kind: ObjectKind,
    pub id: String,
}

/// Captured image input; decoding/admission uses the host ResourceStore.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ImageInput {
    Rgba {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
    File {
        path: std::path::PathBuf,
    },
}

/// Commands run atomically in one Draft batch. Source checking is on the batch,
/// so positional selectors cannot be replayed against a different query source.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Rename {
        target: ObjectAddress,
        name: String,
    },
    CreateParameter {
        spec: ParameterCreateSpec,
    },
    PutParameter {
        value: Parameter,
    },
    PatchParameter {
        id: String,
        patch: ParameterPatch,
    },
    CreatePart {
        value: Part,
    },
    /// Add a bone to the Part's skeleton, creating it for the first root.
    CreateBone {
        /// Part that owns the new bone and its parent, if any.
        part_id: PartId,
        /// New bone ID, hierarchy and setup pose.
        bone: crate::skeleton::Bone,
    },
    /// Replace a bone's setup and optionally its viewport appearance.
    PutBone {
        /// Existing bone with its updated setup properties. Use a reparent command to change its parent.
        bone: crate::skeleton::Bone,
        /// Replacement viewport settings. Omit to keep the current appearance.
        display: Option<crate::skeleton::BoneDisplay>,
    },
    CreateMesh {
        spec: MeshCreateSpec,
    },
    /// Create geometry directly in a Part, Bone or Slot. Positions use the target's
    /// geometry space. A Slot adds a switchable candidate without replacing its setup.
    CreateMeshUnder {
        under: ObjectAddress,
        spec: MeshCreateSpec,
        /// Optional mapping Skin for a Slot; omission uses the document default.
        #[serde(default)]
        skin: Option<String>,
    },
    PutMesh {
        value: Mesh,
    },
    /// Set per-vertex weights on a model-space mesh or remove an existing binding.
    /// A bound mesh has no geometry parent and belongs to the same Part as its influence bones.
    /// A mesh in a slot keeps its membership and skin mappings.
    SetMeshSkinning {
        /// Stable mesh ID.
        mesh: String,
        /// Complete per-vertex binding. Omit to remove the mesh’s skinning.
        binding: Option<crate::skeleton::MeshSkinning>,
    },
    CreateAsset {
        id: String,
        name: String,
    },
    ReplaceImage {
        id: String,
        input: ImageInput,
    },
    DuplicateAsset {
        source: String,
        id: String,
        name: String,
    },
    DeleteAsset {
        id: String,
        replacement: Option<crate::scene_reference::SceneReference>,
    },
    ClearImage {
        id: String,
    },
    ReorderAssets {
        order: Vec<String>,
    },
    VertexPositions {
        mesh: String,
        updates: Vec<(u32, Vec2)>,
    },
    CreateBinding {
        spec: MeshBindingCreateSpec,
    },
    PutBinding {
        value: MeshBinding,
    },
    MeshKeyform {
        binding: String,
        value: MeshKeyformSpec,
    },
    CreateSceneBinding {
        value: SceneBinding,
    },
    PutSceneBinding {
        value: SceneBinding,
    },
    SceneKeyform {
        binding: String,
        value: SceneKeyform,
    },
    BindingGrid {
        edit: BindingGridEdit,
    },
    BlendShape {
        edit: BlendAuthoringEdit,
    },
    PutBlendBinding {
        value: BlendShapeBinding,
    },
    ParameterRange {
        edit: ParameterRangeEdit,
    },
    ManualMesh {
        mesh: String,
        operation: ManualMeshOperation,
    },
    Remesh {
        mesh: String,
        geometry: MeshGeometry,
    },
    RemeshTextureUvs {
        mesh: String,
        geometry: MeshGeometry,
        texture_uvs: Vec<Vec2>,
    },
    RectangleGrid {
        mesh: String,
        columns: usize,
        rows: usize,
    },
    Organization {
        edit: OrganizationEdit,
    },
    DisplayInfo {
        value: DisplayInfo,
    },
    Scene {
        edit: SceneEdit,
    },
    GroupDeformer {
        create: SceneEdit,
        sources: Vec<String>,
    },
    SceneContent {
        edit: SceneContentEdit,
    },
    PatchSceneContent {
        owner: String,
        target: SceneContentTarget,
        expected: SceneContentValue,
        value: SceneContentValue,
    },
    Delete {
        request: DeletionRequest,
    },
    Reference {
        edit: ReferenceEdit,
    },
    ModelSettings {
        value: Model3Settings,
    },
    CreateMotion {
        value: MotionClip,
    },
    PutMotion {
        value: MotionClip,
    },
    Motion {
        edit: MotionEdit,
    },
    MotionCurve {
        clip: String,
        edit: MotionCurveEdit,
    },
    CreateExpression {
        value: ExpressionAsset,
    },
    PutExpression {
        value: ExpressionAsset,
    },
    Expression {
        edit: ExpressionEdit,
    },
    PutPose {
        value: Option<PoseAsset>,
    },
    Pose {
        edit: PoseEdit,
    },
    PutPhysics {
        value: Option<PhysicsAsset>,
    },
    Physics {
        edit: crate::physics_document::PhysicsEdit,
    },
    PatchPhysics {
        patch: crate::physics_document::PhysicsPatch,
    },
    Attachment {
        edit: AttachmentEdit,
    },
    EditorState {
        value: EditorState,
    },
    Document {
        edit: DocumentAuthoringEdit,
    },
    Property {
        patch: PropertyPatch,
    },
    /// Edit one skeletal authoring record or its setup selection.
    Rig {
        /// Slot, skin, control or skeletal constraint edit to apply.
        edit: crate::authoring::RigEdit,
    },
    /// Move siblings before or after an anchor in one palette. Same-kind moves keep other kinds in their slots.
    ReorderSiblings {
        projection: crate::document::HierarchyProjection,
        ids: Vec<String>,
        anchor: String,
        after: bool,
    },
    /// Change a bone's parent in the same Part, preserving its bind and setup world transforms.
    ReparentBone {
        /// Bone whose parent changes.
        id: String,
        /// New parent bone ID in the same Part. Omit to make the bone a root.
        parent: Option<String>,
    },
    /// Duplicate a chain under its current parent, returning the copied root ID. Copies bone records and skin activation.
    DuplicateBoneSubtree {
        /// Root of the bone chain to copy.
        id: String,
    },
    /// Move a bone chain and its dependent geometry to a Part, preserving setup pose. A missing parent makes the chain a root.
    MoveBoneSubtree {
        /// Root of the chain to move.
        id: String,
        /// Destination Part.
        part_id: PartId,
        /// New parent in the destination Part. Omit to make the chain a root.
        parent: Option<String>,
    },
    /// Remove one bone and promote its immediate children. Remaining references to the removed bone block the edit.
    DissolveBone {
        /// Bone to remove from the hierarchy.
        id: String,
    },
}

/// Allocated identity returned by creation; all writes remain in the same Draft.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct CommandOutcome {
    pub created: Option<String>,
}
