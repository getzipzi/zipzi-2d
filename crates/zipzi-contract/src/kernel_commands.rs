//! Typed commands for one isolated Draft batch. These values carry no handles,
//! model mutation, Session ownership or transport recovery behavior.
use crate::physics_document::PhysicsAsset;
use crate::{authoring::*, document::*, model::*};
use serde::{Deserialize, Serialize};
use zipzi_api_derive::ApiShape;

/// Model-space displacements applied to a single writable shape. IDs address mesh vertices.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct MeshPoseDisplacement {
    pub mesh: String,
    pub target: ShapeTarget,
    pub updates: Vec<(VertexId, Vec2)>,
}

/// Create one bone from two model-space endpoints in the supplied parameter pose.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct BoneSegmentSpec {
    /// Stable document ID to assign to the new bone.
    pub id: String,
    /// Display name of the new bone.
    pub name: String,
    /// Bone or Warp parent, or None for model space.
    pub parent: Option<SpaceParentId>,
    /// Start and tip of the segment, in model-space (x, y) coordinates.
    pub endpoints: [[f64; 2]; 2],
    /// Reference pose for the endpoints and parameter domain to preserve when attaching meshes.
    pub context: ReparentContext,
    /// IDs of rigid meshes to attach to the new bone. An empty list creates only the bone.
    pub meshes: Vec<String>,
}

/// Ordinary parameter samples to add or remove on each explicit target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum ParameterKeyformAction {
    AddCurrent,
    DeleteCurrent,
    AddEndpoints,
    AddEndpointsAndMidpoint,
    DeleteAll,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum GlueBrushMode {
    #[default]
    Ratio,
    FollowB,
    A,
    B,
    Reattach,
    Release,
}

/// Mesh-wide Bind and Update use the supplied modeling pose, before Glue.
/// Auto solves over the entire mesh and writes only the requested stable IDs.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshBindingEdit {
    Bind {
        bones: Vec<String>,
    },
    /// Generate Gaussian weights along a parent-to-child bone chain.
    BindChain {
        bones: Vec<String>,
        /// Standard deviation in model units.
        sigma: f32,
        /// Optional distance from the first joint over which to anchor the root.
        #[serde(default)]
        root_anchor_radius: f32,
    },
    /// Interpolate source weights in the shared modeling pose.
    TransferWeights {
        source_mesh: String,
        /// Target vertex IDs. Omit to transfer all overlapping vertices.
        vertices: Option<Vec<VertexId>>,
    },
    /// Compute weights using bones nearest to each connected island. Selection
    /// limits which vertices are written, without changing the solve.
    Auto {
        vertices: Option<Vec<VertexId>>,
    },
    /// Recompute edge-connected triangle islands using the supplied bones. A seed
    /// selects every island containing that vertex. Shared vertices average the
    /// selected islands' results. An unbound mesh needs every island selected.
    AutoIslands {
        seeds: Vec<VertexId>,
        bones: Vec<String>,
    },
    /// Keep the strongest eligible bone weights and normalize their sum. On an
    /// animated influence layout, discarded influences retain their IDs at zero.
    Prune {
        /// Omit to clean the whole mesh.
        vertices: Option<Vec<VertexId>>,
        /// Maximum positive influences per vertex, at least one.
        max_influences: Option<usize>,
        /// Drop influences below this fraction, retaining the strongest eligible influence.
        #[serde(default)]
        threshold: f32,
        /// Omit to consider all bones. Each vertex must have a positive eligible weight.
        restrict_to_bones: Option<Vec<String>>,
    },
    Update,
}

/// Bind existing meshes to bones across Parts without changing their Part ownership.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshBindTarget {
    /// Attach rigid geometry to this bone while preserving its reference pose.
    Rigid { bone: String },
    /// Generate initial weights on unweighted meshes. On weighted meshes, add
    /// missing bind points and retain existing weights and influence IDs.
    Weighted { bones: Vec<String> },
    /// Bind with Gaussian weights along an ordered, continuous bone chain.
    WeightedChain {
        bones: Vec<String>,
        /// Standard deviation in model units.
        sigma: f32,
        /// Distance from the root joint over which to blend from full root weight.
        #[serde(default)]
        root_anchor_radius: f32,
    },
}

/// Axes used for pre-constraint FK pose targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum BonePoseSpace {
    /// Model units and counterclockwise angles from model +X.
    World,
    /// Coordinates in the updated parent. Warp parents use UV and the local tangent angle. Roots use model axes.
    Parent,
    /// Set uses the parameter-driven bone frame before its motion contribution.
    /// Offset uses the bone's current animated axes. Both use the updated parent.
    Local,
}

/// Set an absolute pose target or offset the pose sampled at this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum BonePoseMode {
    Set,
    Offset,
}

/// Select the position coordinates and X-axis orientation to key for one bone.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct BonePoseTarget {
    pub bone: String,
    pub space: BonePoseSpace,
    pub mode: BonePoseMode,
    /// X coordinate or displacement in the selected space. Omit to retain that coordinate.
    pub x: Option<f64>,
    /// Y coordinate or displacement in the selected space. Omit to retain that coordinate.
    pub y: Option<f64>,
    /// Orientation or angular offset in degrees. Chooses the nearest equivalent
    /// native rotation to the sampled pose, with a negative turn for a half-turn tie.
    pub rotation: Option<f64>,
}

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

/// Stable reference to one authored key on a track within a motion clip.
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
    /// Stable ID of the owning track within the clip.
    pub track_id: String,
    /// Stable ID of the authored key on that track.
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

/// Selects which cubic Bezier control point to edit on an interval.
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
    /// First control point, outgoing from the interval's start key.
    Control1,
    /// Second control point, incoming to the interval's end key.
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

/// One captured key and its optional incoming interval from the preceding
/// captured key. Supply a fresh destination ID for each paste.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(deny_unknown_fields)]
pub struct MotionPasteKey {
    pub id: String,
    pub point: MotionPoint,
    pub incoming: Option<MotionSegment>,
}
/// How a content edit reaches other direct applications of the same curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum TrackSharing {
    Reject,
    Linked,
    Independent,
}

/// Ordered changes within one clip. Replace only the content, preserving
/// the binding, local track ID, ports, sampling and call metadata.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TrackChange {
    Create {
        track: TrackData,
    },
    ReplaceContent {
        track: String,
        content: TrackContent,
    },
    Delete {
        track: String,
    },
    /// Use clip-local key references, including simultaneous cross-track moves.
    Patch {
        edit: MotionCurveEdit,
    },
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
    /// Move authored keys to new clip-local times and channel values while preserving key order.
    MoveKeys(Vec<MotionKeyMove>),
    /// Paste captured scalar keys at an offset in seconds. Internal intervals
    /// follow the captured data. New boundaries are linear. A fresh track ID
    /// creates a parameter track, an existing track must match the target.
    PasteKeys {
        track: String,
        target: MotionTrackTarget,
        time_offset: f64,
        keys: Vec<MotionPasteKey>,
    },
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
    /// Change one slot or independent mesh in the shared order key.
    /// New keys copy the preceding record. None clears just this priority.
    WriteDrawOrder {
        member: String,
        time: f32,
        value: Option<i32>,
    },
    /// Select a Slot placeholder at clip-local seconds. None writes a hide key.
    /// An existing key at this time keeps its ID. Omitted IDs are allocated on creation.
    WriteSlotAttachment {
        slot: String,
        placeholder_id: Option<String>,
        time: f32,
        track_id: Option<String>,
        key_id: Option<String>,
    },
    /// Insert or update one absolute Slot color or dark-tint channel at clip-local seconds.
    WriteSlotColorKey {
        slot: String,
        channel: crate::skeleton::SlotColorChannel,
        track_id: String,
        key_id: String,
        time: f32,
        /// Value in 0..=1. Omit to sample the existing curve or setup value.
        value: Option<f32>,
    },
    /// Insert or replace a Warp control lattice in local displacement units.
    /// Omitting offsets samples the previous motion at this time.
    WriteWarpKey {
        deformer: String,
        track_id: String,
        key_id: String,
        time: f32,
        offsets: Option<Vec<crate::model::Vec2>>,
        bezier: Option<crate::warp_bezier::WarpBezier>,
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
    /// Delete authored keys by track and key identity.
    DeleteKeys(Vec<MotionKeyRef>),
    /// Set interpolation mode on outgoing intervals addressed by their start keys.
    /// Bone tracks support Linear, Stepped and Bezier where admitted by QueryMotionIntervals.
    Interpolation {
        /// Start keys whose outgoing intervals are updated.
        keys: Vec<MotionKeyRef>,
        /// Target interpolation mode for the selected intervals.
        kind: MotionInterpolation,
    },
    /// Apply a shared easing preset to selected outgoing intervals. Ordinary curves
    /// retain their preset and frame stepping. Bone curves store the mapped controls
    /// as Spine-compatible UniformCubic segments, without a preset tag.
    EasingPreset {
        /// Start keys whose outgoing intervals receive the preset.
        keys: Vec<MotionKeyRef>,
        /// Named easing curve preset mapped to each interval's time and value span.
        preset: crate::motion_curve::MotionEasingPreset,
    },
    /// Set selected outgoing intervals' sample-and-hold; one frame normalizes to Off.
    FrameStep {
        /// Start keys whose outgoing intervals are updated.
        keys: Vec<MotionKeyRef>,
        /// Sample-and-hold cadence on the clip's FPS grid.
        frame_step: crate::motion_curve::MotionFrameStep,
    },
    /// Move one Bezier control point on an interval addressed by its end key.
    /// Convert the interval to Bezier first (for example in the same Draft batch).
    BezierHandle {
        /// End key of the interval (matching MotionIntervalRow.end, not the start key).
        end: MotionKeyRef,
        /// Which of the two Bezier handles (`Control1` or `Control2`) to move.
        handle: MotionBezierHandle,
        /// New control coordinates in clip-local seconds and channel units.
        point: MotionPoint,
    },
    /// Move a handle and align the adjacent opposite handle, retaining its
    /// length. Automatic intervals involved become explicit Beziers atomically.
    BezierHandleAligned {
        /// End key of the interval whose handle is moved.
        end: MotionKeyRef,
        /// Which of the two Bezier handles (`Control1` or `Control2`) to move.
        handle: MotionBezierHandle,
        /// New control coordinates in clip-local seconds and channel units.
        point: MotionPoint,
    },
    /// Restore selected outgoing Bezier controls to straight thirds and Custom.
    TidyHandles {
        /// Start keys whose outgoing Bezier controls are reset to straight thirds.
        keys: Vec<MotionKeyRef>,
    },
    /// Proportionally rescale all keys, handles and events in the clip to a new duration.
    ScaleTime {
        /// New positive clip duration in seconds.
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
    /// Insert or update one absolute skeletal constraint channel at clip-local time.
    WriteConstraintKey {
        constraint: String,
        channel: crate::skeleton::ConstraintChannel,
        track_id: String,
        key_id: String,
        time: f32,
        /// Omit to sample the existing curve or its setup value.
        value: Option<f32>,
    },
    /// Insert a physical solver reset at clip-local time, reusing an existing reset at that time.
    InsertPhysicsReset {
        constraint: String,
        track_id: String,
        key_id: String,
        time: f32,
    },
    /// Replace the selected continuous track's keys with a reference to a
    /// source track. Editing either call updates every use of the definition.
    Share {
        /// Receiving track in the selected clip. Its target and fades stay local.
        track: String,
        /// Stable ID of a continuous source track in this project.
        source_track: String,
    },
    /// Isolate a continuous track before editing it in the same draft.
    MakeIndependent {
        /// Track to detach. Existing local keys keep their timeline identities.
        track: String,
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
    /// Add a bone to the model skeleton.
    CreateBone {
        /// Optional Part owner, independent of the geometry parent.
        part_id: Option<PartId>,
        /// New bone ID, hierarchy and setup pose.
        bone: crate::skeleton::Bone,
    },
    /// Create the segment and preserve the parameter domain of each attached rigid mesh in one Draft.
    CreateBoneSegment {
        part_id: PartId,
        spec: BoneSegmentSpec,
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
    /// Replace mesh properties while preserving imported frame data.
    PutMesh {
        value: Mesh,
    },
    /// Partially update a mesh's scalar and metadata fields (such as enabled, draw_order,
    /// part_id, appearance or masks) without querying or rewriting its geometry or skinning.
    PatchMesh {
        id: String,
        patch: MeshPatch,
    },
    /// Set per-vertex Mesh weights or replace/remove weights on an already bound Warp.
    /// A weighted mesh accepts a deformer with a frozen reference and can use bones in any Part.
    /// A mesh in a slot keeps its membership and skin mappings.
    SetMeshSkinning {
        /// Stable mesh ID.
        mesh: String,
        /// Expected [rows, columns] for Warp point writes. Omit for Mesh targets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warp_grid: Option<[u32; 2]>,
        /// Complete per-vertex binding. Omit to remove the mesh’s skinning.
        binding: Option<crate::skeleton::MeshSkinning>,
    },
    /// Atomically update ordinary parameter keyforms on Mesh, Warp, Bone, Part
    /// or Glue targets. For a Bone or Warp with multiple tables, identify the
    /// scene binding to edit. Removing an axis resamples at the given value.
    EditParameterKeyforms {
        targets: Vec<String>,
        parameter: String,
        value: f32,
        action: ParameterKeyformAction,
    },
    /// Match selected stable vertex IDs in the displayed modeling pose.
    /// A single explicit pair can span a gap. Multiple pairs must coincide uniquely.
    BindMatchedGlueVertices {
        target: Option<String>,
        mesh_a: String,
        mesh_b: String,
        vertices_a: Vec<VertexId>,
        vertices_b: Vec<VertexId>,
        #[serde(default)]
        parameter_values: crate::evaluation::PreviewValues,
    },
    /// Apply one dab to each named Glue pair. Each influence is in [0,1].
    PaintGlueWeights {
        glue: String,
        mode: GlueBrushMode,
        reverse: bool,
        influences: Vec<(String, f32)>,
    },
    /// Bind existing meshes together at one pre-Glue modeling pose. Keeps Slot
    /// membership, skin mappings and draw order. All meshes use stable IDs.
    BindMeshes {
        meshes: Vec<String>,
        target: MeshBindTarget,
        /// Frozen native parameter values. Omitted parameters use their document defaults.
        parameter_values: crate::evaluation::PreviewValues,
    },
    /// Key FK targets parent-first at a zero-based, optionally fractional clip
    /// frame. The frame must lie within the authored duration. Solves before constraints.
    WriteBonePose {
        clip: String,
        frame: f32,
        targets: Vec<BonePoseTarget>,
    },
    /// Bind, automatically weight or update bind points at a parameter-defined pose. The mesh field accepts a Mesh or Warp ID.
    EditMeshBinding {
        mesh: String,
        /// Expected [rows, columns] for Warp point writes. Omit for Mesh targets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warp_grid: Option<[u32; 2]>,
        edit: MeshBindingEdit,
        #[serde(default)]
        parameter_values: crate::evaluation::PreviewValues,
    },
    /// Absolute per-vertex weights for one bone. Warp point IDs start at 1 in row-major order. First use of a bone prepares
    /// zero-weight bind points in the setup pose on the rest of the mesh.
    AdjustMeshWeights {
        mesh: String,
        /// Expected [rows, columns] for Warp point writes. Omit for Mesh targets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warp_grid: Option<[u32; 2]>,
        bone: String,
        updates: Vec<(VertexId, f32)>,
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
    /// Invert the displayed parameter pose, solving selected Glue endpoints jointly across meshes.
    DisplaceMeshPose {
        targets: Vec<MeshPoseDisplacement>,
        parameter_values: crate::evaluation::PreviewValues,
    },
    VertexPositions {
        mesh: String,
        updates: Vec<(u32, Vec2)>,
    },
    CreateBinding {
        spec: MeshBindingCreateSpec,
    },
    MeshCell {
        binding: String,
        value: MeshCellEdit,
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
        /// Extend authored positions, keyforms and skinning outside the old UV outline.
        #[serde(default)]
        extend_outline: bool,
    },
    /// Extend the mesh's dedicated source texture with transparent pixels and remap its UVs.
    /// Margins are in pixels, ordered left, top, right, bottom.
    PadMeshTexture {
        mesh: String,
        margins: [u32; 4],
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
    /// Group selected objects under a new Warp or a zero-length Bone.
    GroupDeformer {
        /// SceneEditCreate with SceneCreateBone or SceneCreateWarp.
        create: SceneEdit,
        /// IDs of the objects to place under the new parent.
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
    /// Apply dependent function and call edits atomically, in declared units.
    Function {
        /// Ordered changes to the same candidate, validated as one graph.
        edits: Vec<crate::function::FunctionEdit>,
    },
    /// Edit direct tracks atomically. Deleting a track removes only its application.
    MotionTracks {
        clip: String,
        changes: Vec<TrackChange>,
        sharing: TrackSharing,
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
    /// Preserve a bone’s Part and its edited geometry, or the bind and setup transforms of a native chain.
    ReparentBone {
        /// Bone whose parent changes.
        id: String,
        /// New Bone or Warp parent in any Part. Omit to make the bone a root.
        parent: Option<SpaceParentId>,
        /// Frozen parameter values for mixed and sampled chains. Missing values use the model defaults.
        #[serde(default)]
        parameter_values: crate::evaluation::PreviewValues,
    },
    /// Duplicate a chain under its current parent, returning the copied root ID. Copies bones, connecting Warps, property tables and skin activation.
    DuplicateBoneSubtree {
        /// Root of the bone chain to copy.
        id: String,
    },
    /// Move a bone subtree, its Slot attachments and exclusively local geometry to a Part. Shared meshes keep their Part.
    MoveBoneSubtree {
        /// Root of the chain to move.
        id: String,
        /// Destination Part.
        part_id: PartId,
        /// New Bone or Warp parent in any Part. Omit to make the chain a root.
        parent: Option<SpaceParentId>,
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
