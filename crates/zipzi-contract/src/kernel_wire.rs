//! Wire-major 4 requests use exact immutable query and candidate sources.
use crate::{authoring::ObjectKind, kernel::*, kernel_commands::*, model::ModelSetup};
use serde::{Deserialize, Serialize};
use zipzi_api_derive::ApiShape;

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct EditorContext {
    pub version: Version,
    pub view_id: String,
    pub selected_ids: Vec<String>,
    pub workspace: String,
    pub editing_context: String,
    pub active_tool: String,
    pub pending_interaction: bool,
}

/// Source file format accepted by `Session.import_project`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    /// Live2D Cubism runtime `.model3.json` package.
    Model3,
    /// Layered Adobe Photoshop `.psd` artwork with clipped layer textures.
    Psd,
    /// PSD artwork with editable bitmap-mask meshes and original layer pixels.
    PsdEditableMasks,
    /// Spine JSON or binary skeleton, preserving imported slots.
    Spine,
    /// Spine data with losslessly mergeable single-mesh slots folded into bone children.
    SpineMergeSingleMeshSlots,
}

/// Stable collection selector, interpreted only within its accompanying QuerySource.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(
    tag = "domain",
    content = "target",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum CollectionTarget {
    Organization(crate::document::OrganizationCollection),
    Scene(crate::document::SceneCollection),
    References(crate::document::ReferenceCollection),
    Pose(crate::document::PoseCollection),
    Physics(crate::authoring::PhysicsCollection),
    Motion(crate::document::MotionContainer),
    MotionGroups,
    Clips,
    Expressions,
    ExpressionEntries { expression_id: String },
    Resources,
    Attachments,
}

/// Curve interval operation checked by `QueryMotionIntervals`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, ApiShape)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MotionIntervalAction {
    /// Check whether the selected outgoing intervals accept changing interpolation mode.
    Interpolation {
        /// Target interpolation mode to check.
        kind: MotionInterpolation,
    },
    /// Check whether the selected outgoing intervals accept an easing preset on ordinary or bone curves.
    EasingPreset {
        /// Easing preset to check.
        preset: crate::motion_curve::MotionEasingPreset,
    },
    /// Check whether the selected outgoing intervals accept frame stepping (ordinary curves only).
    FrameStep {
        /// Frame-step cadence to check.
        frame_step: crate::motion_curve::MotionFrameStep,
    },
}

/// Position inside a half-open loop in clip-local seconds.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize, ApiShape)]
pub struct AnimationRangeProgress {
    pub cycle: u64,
    pub local: f32,
}

/// A call is local to a definition. A path identifies an occurrence in one root.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FunctionCallAddress {
    Local { owner: String, call: String },
    Path { instance: String, path: Vec<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "query", rename_all = "snake_case", deny_unknown_fields)]
pub enum Query {
    CollectionCapabilities {
        target: CollectionTarget,
    },
    Summary,
    /// Page mesh metadata in document order without serializing geometry or skinning.
    /// Each value contains id, name, part_id, texture_asset_id, draw_order, enabled,
    /// and optional base_bounds [min_x, min_y, max_x, max_y] in mesh authoring space.
    /// Includes sequence_frame_count (zero for static meshes)
    /// and timeline_source (linked source mesh ID, null for an independent timeline).
    MeshSummaries {
        offset: usize,
        limit: usize,
    },
    /// Page callable definitions in stable ID order. Each entry includes its
    /// name, definition ID, direct instance count and reusability. Limit 1–256.
    FunctionCatalog {
        offset: usize,
        limit: usize,
    },
    /// Read a definition, ports, labels, session requirements and application presets.
    FunctionDefinition {
        definition: String,
    },
    /// Page direct instances of a definition in ID order. Limit 1–256.
    FunctionInstances {
        definition: String,
        offset: usize,
        limit: usize,
    },
    /// Read one root's definition ID, drivers, ordered applications and stage binding.
    FunctionInstance {
        instance: String,
    },
    /// Page direct and nested occurrences in root ID and local call order. Limit 1–256.
    FunctionLocations {
        definition: String,
        offset: usize,
        limit: usize,
    },
    /// Read a call, its enclosing scopes and exports. Page its readers in authoring order.
    FunctionCall {
        address: FunctionCallAddress,
        offset: usize,
        limit: usize,
    },
    /// Resolve a property and page compatible sources, mappings and rejection reasons.
    /// Each page accepts 1 to 32 records.
    FunctionConnections {
        address: crate::function::PropertyAddress,
        offset: usize,
        limit: usize,
    },
    /// Check a property edit on a disposable candidate and list the concrete changes.
    FunctionSourcePlan {
        address: crate::function::PropertyAddress,
        source: Option<crate::function::FunctionValue>,
    },
    /// Sample a composite without playback or events. Supply every declared
    /// input in native units. An empty outputs list requests all outputs.
    /// Each result includes the leaf ID, call path, arguments and typed value.
    FunctionSamples {
        definition: String,
        inputs: crate::evaluation::PreviewValues,
        outputs: Vec<String>,
    },
    /// Apply the character's ordered contributions, without running physics or playback.
    /// Omitted inputs use their declared defaults. Read parameters, contributions and
    /// any explicitly requested character outputs at the resulting coordinates.
    FunctionControls {
        inputs: crate::evaluation::PreviewValues,
        outputs: Vec<String>,
    },
    /// Read the complete list of Character applications for a table edit.
    /// Omit output for a layout change. Otherwise supply a definition-local port.
    FunctionTableReaders {
        binding: String,
        output: Option<String>,
    },
    /// Page property capabilities for exactly one parameter axis or motion.
    FunctionProperties {
        parameter: Option<String>,
        motion: Option<String>,
        offset: usize,
        limit: usize,
    },
    /// List potential writers and their upstream inputs for an object, binding,
    /// group or source row. Does not sample curves or advance playback.
    FunctionSources {
        object: String,
        /// Restrict the first lookup to a scalar property, preserving upstream dependencies.
        channel: Option<crate::skeleton::Channel>,
    },
    /// Page lightweight MotionSummary records in document order, optionally for one clip ID.
    MotionSummaries {
        clip: Option<String>,
        offset: usize,
        limit: usize,
    },
    /// Page MotionTrackSummary records of one clip in storage order, optionally filtered by kind.
    MotionTracks {
        clip: String,
        kind: Option<crate::authoring::reports::MotionTrackKind>,
        offset: usize,
        limit: usize,
    },
    /// Read complete bindings and key payloads of direct tracks in request order.
    /// Offset and limit count intervals for numeric tracks and keys otherwise.
    /// Empty tracks and single-key curves occupy one unit. Consecutive numeric
    /// pages repeat the boundary key. Pin the same source throughout.
    MotionTrackData {
        clip: String,
        tracks: Vec<String>,
        offset: usize,
        limit: usize,
    },
    /// Page authored keys of one track in time order. Both optional bounds are inclusive
    /// clip-local seconds. Offset counts only matching keys. Reuse the original source.
    MotionKeys {
        clip: String,
        track: String,
        start: Option<f32>,
        end: Option<f32>,
        offset: usize,
        limit: usize,
    },
    /// Read a Mesh's Part, typed space parent and optional Slot without its geometry.
    MeshPlacement {
        mesh: String,
    },
    /// Read the resolved texture ID and the next unused ID above the mesh's vertex IDs.
    MeshRemeshSource {
        mesh: String,
    },
    /// Validate the runtime_id field against other parameters and unresolved CDI entries.
    ParameterRuntimeId {
        runtime_id: String,
        except: Option<String>,
    },
    /// Resolve the writable BlendShape sample in a parameter pose. Null
    /// selects the base/ordinary shape. Ambiguous or weak poses carry a stable error.
    BlendEditTarget {
        target: String,
        binding: Option<String>,
        parameter: Option<String>,
        #[serde(default)]
        parameter_values: crate::evaluation::PreviewValues,
    },
    /// Read the authored deform base and sampled offset at clip-local seconds.
    /// Weighted vertices use a stable per-vertex influence ID and bone-local offsets.
    MeshDeformSample {
        clip: String,
        mesh: String,
        vertex_id: u32,
        influence_id: Option<u32>,
        time: f32,
    },
    /// Enumerate crossed events with full loops represented once plus their repeat count.
    MotionRangeEvents {
        clip: String,
        start: f32,
        end: f32,
        from: AnimationRangeProgress,
        to: AnimationRangeProgress,
        include_start: bool,
    },
    /// Compare parameter-sensitive export errors by resource ID and code against the Draft baseline.
    ParameterExportDiagnostics,
    /// Compare Warp lattice shapes and optional Bezier controllers at fixed probes.
    WarpGridMetrics {
        warp: String,
        bezier: bool,
    },
    /// Explain interval and clip-wide admission for a batch of outgoing motion keys.
    MotionIntervals {
        clip: String,
        keys: Vec<MotionKeyRef>,
        action: MotionIntervalAction,
    },
    /// Page through parameter influence paths in stable traversal order.
    ParameterInfluences {
        parameter: String,
        offset: usize,
        limit: usize,
    },
    /// Descendants, referenced geometry and motions affected by changing a bone parent.
    BoneReparentDependencies {
        bone: String,
    },
    /// Compare library resources against the baseline of this exact candidate.
    AnimationDeletionImpact {
        source: String,
    },
    /// Inspect static availability issues by stable object identity, in document order.
    AnimationDiagnostics {
        offset: usize,
        limit: usize,
    },
    /// Read the ordered sibling IDs for a row in the selected hierarchy.
    HierarchySiblings {
        projection: crate::document::HierarchyProjection,
        id: String,
    },
    /// Plan referenced texture dimensions and RGBA storage against the current host limit without rendering.
    ObservationTextures {
        #[serde(default)]
        policy: crate::observation::ObservationTexturePolicy,
    },
    /// Document-level settings and organization, without geometry or image bytes.
    Metadata,
    Objects {
        addresses: Vec<ObjectAddress>,
    },
    Collection {
        kind: ObjectKind,
        offset: usize,
        limit: usize,
    },
}

/// Source-independent value of a Summary query. The Runtime adds source and content identity.
#[derive(Debug, Clone, Serialize)]
pub struct DocumentSummary<'a> {
    pub id: &'a str,
    pub setup: crate::model::ModelSetup,
    pub meshes: usize,
    pub parameters: usize,
    pub assets: usize,
}

/// Success value shape for every v5 query. The generator checks coverage against Query.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case", tag = "shape", content = "name")]
pub enum QueryResultType {
    Named(&'static str),
    Null,
    Strings,
    Record,
    OptionalRecord,
    Records,
}

pub const QUERY_RESULTS: &[(&str, QueryResultType)] = {
    use QueryResultType::*;
    &[
        ("CollectionCapabilities", Named("CollectionCapabilities")),
        ("Summary", Named("Summary")),
        ("MeshSummaries", Named("Collection")),
        ("FunctionCatalog", Record),
        ("FunctionDefinition", Record),
        ("FunctionInstances", Record),
        ("FunctionInstance", Record),
        ("FunctionLocations", Record),
        ("FunctionCall", Record),
        ("FunctionConnections", Record),
        ("FunctionSourcePlan", Record),
        ("FunctionSamples", Record),
        ("FunctionControls", Record),
        ("FunctionTableReaders", Records),
        ("FunctionProperties", Record),
        ("FunctionSources", Records),
        ("MotionSummaries", Named("Collection")),
        ("MotionTracks", Named("Collection")),
        ("MotionKeys", Named("Collection")),
        ("MotionTrackData", Named("Collection")),
        ("MeshPlacement", Named("MeshPlacement")),
        ("MeshRemeshSource", Named("MeshRemeshSource")),
        ("ParameterRuntimeId", Null),
        ("BlendEditTarget", OptionalRecord),
        ("MeshDeformSample", Record),
        ("MotionRangeEvents", Record),
        ("ParameterExportDiagnostics", Records),
        ("WarpGridMetrics", Record),
        ("MotionIntervals", Record),
        ("ParameterInfluences", Record),
        ("BoneReparentDependencies", Record),
        ("AnimationDeletionImpact", Record),
        ("AnimationDiagnostics", Named("AnimationDiagnostics")),
        ("HierarchySiblings", Strings),
        ("ObservationTextures", Record),
        ("Metadata", Named("Metadata")),
        ("Objects", Named("Objects")),
        ("Collection", Named("Collection")),
    ]
};

#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Sample {
        source: QuerySource,
        input: crate::kernel_tasks::SampleRequest,
    },
    Observe {
        source: QuerySource,
        input: crate::kernel_tasks::SampleInput,
        view: crate::observation::ObservationView,
    },
    /// Plan a frozen clip or playback render using this host's capabilities.
    PlanRender {
        source: QuerySource,
        scene: crate::render_export::RenderScene,
        render: crate::render_export::RenderSettings,
        output: crate::render_export::RenderOutput,
    },
    /// Return one PNG generated from the same frozen camera and frame grid as export.
    PreviewRender {
        source: QuerySource,
        scene: crate::render_export::RenderScene,
        render: crate::render_export::RenderSettings,
        output: crate::render_export::RenderOutput,
        frame: u32,
        view: crate::render_export::RenderPreviewView,
    },
    /// Render and publish to a destination on the host.
    RenderAnimation {
        source: QuerySource,
        scene: crate::render_export::RenderScene,
        render: crate::render_export::RenderSettings,
        output: crate::render_export::RenderOutput,
        destination: std::path::PathBuf,
        #[serde(default)]
        overwrite: bool,
    },
    /// Diagnose a frozen source without publishing files.
    PreflightExport {
        source: QuerySource,
        format: crate::kernel_tasks::ExportFormat,
        /// Bake unsupported animation and rig features for Spine export.
        #[serde(default)]
        bake: bool,
    },
    Export {
        source: QuerySource,
        path: std::path::PathBuf,
        format: crate::kernel_tasks::ExportFormat,
        /// Bake unsupported animation and rig features for Spine export.
        #[serde(default)]
        bake: bool,
    },
    CreateBlob {
        length: usize,
    },
    AppendBlobBinary {
        blob: BlobId,
        offset: usize,
        length: usize,
        payload_sha256: String,
    },
    SealBlob {
        blob: BlobId,
    },
    ReadBlobBinary {
        blob: BlobId,
        offset: usize,
        length: usize,
    },
    ReleaseBlob {
        blob: BlobId,
    },
    ReplaceImageBlob {
        expected: DraftSource,
        id: String,
        blob: BlobId,
        width: u32,
        height: u32,
    },
    ReadImageBlob {
        source: QuerySource,
        id: String,
    },
    ReadJobBlob {
        job: JobId,
    },
    EditorContext {
        expected: Version,
    },
    RuntimeCapabilities,
    RuntimeLimits,
    ListSessions,
    CreateSession {
        document_id: Option<String>,
        #[serde(default)]
        setup: ModelSetup,
    },
    AttachSession {
        session: SessionKey,
    },
    DetachSession {
        session: SessionKey,
    },
    SessionInfo {
        session: SessionKey,
    },
    CloseSession {
        session: SessionKey,
        discard_modified: bool,
    },
    BeginDraft {
        expected: Version,
    },
    Batch {
        expected: DraftSource,
        commands: Vec<Command>,
    },
    Preview {
        expected: DraftSource,
        commands: Vec<Command>,
    },
    BatchJob {
        expected: DraftSource,
        commands: Vec<Command>,
    },
    Publish {
        expected: DraftSource,
        description: String,
    },
    PublishJob {
        expected: DraftSource,
        description: String,
    },
    CancelDraft {
        draft: DraftId,
    },
    Query {
        source: QuerySource,
        input: Query,
    },
    Undo {
        expected: Version,
    },
    Redo {
        expected: Version,
    },
    Open {
        expected: Version,
        path: std::path::PathBuf,
    },
    Import {
        expected: Version,
        path: std::path::PathBuf,
        format: ImportFormat,
    },
    Save {
        expected: Version,
    },
    SaveAs {
        expected: Version,
        path: std::path::PathBuf,
        fingerprint: Option<crate::authoring::ProjectFingerprint>,
    },
    Job {
        job: JobId,
    },
    CancelJob {
        job: JobId,
    },
    ReleaseJob {
        job: JobId,
    },
    Subscribe {
        session: SessionKey,
    },
    Events {
        cursor: Version,
    },
    ReleaseClient,
    RequestStatus {
        request_id: u64,
    },
    /// Start detached mesh generation owned by this client, even without an open session.
    EditorMeshGenerateJob {
        input: serde_json::Value,
    },
    OpenProjects {
        paths: Vec<std::path::PathBuf>,
    },
    ShowWindow {
        session: Option<SessionKey>,
    },
    /// Save a staged Function project at a new path without modifying the original.
    SaveUpgradeCopy {
        expected: Version,
        path: std::path::PathBuf,
    },
}
