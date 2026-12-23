//! UI-independent editor coordination, SDK-backed document editing and CPU-only previews.
pub use zipzi_sdk::adaptive_mesh;
mod animation;
pub mod canvas_style;
pub mod constraint_audition;
pub mod constraint_paths;
mod physics;
pub use physics::*;
mod animation_resources;
pub mod controller;
mod parameter_input;
pub use parameter_input::{ControllerGesture, ParameterBatch};
mod parameter_layout;
pub use parameter_layout::{ParameterLayout, ParameterRow};
mod timeline;
pub use animation_resources::*;
pub use timeline::*;
mod document;
pub use document::HostedExport;
mod draw_order;
mod transfer;
pub use animation::*;
pub use draw_order::{DrawOrderNudge, DrawingPriority};
pub use transfer::*;
mod editing_context;
mod inspection;
pub mod property;
pub use inspection::*;
pub use property::{
    PropertyEditToken, PropertyKey, PropertyPatch, PropertyScope, PropertySpec, PropertyType,
    PropertyValue, PropertyValues, property_spec, property_specs,
};
mod deformer_original;
mod editor;
mod selection_transform;
mod warp_frame;
pub use deformer_original::{DeformerOriginalInfo, DeformerOriginalTarget};
pub use warp_frame::{WarpFrame, WarpFrameAction, WarpFrameInfo};
mod objects;
mod scene;
mod session;
pub use editing_context::EditingContext;
mod thumbnail;
mod tree;
pub use objects::*;
pub use thumbnail::{MESH_THUMBNAIL_SIZE, MeshTextureRegion};
mod layout;
mod workspace;
pub use layout::{LayoutId, LayoutTemplate};

pub use document::{
    AnimationDeletionPlan, AnimationLibraryPlan, AnimationRemoval, AuthoringAction,
    AuthoringCollectionCapabilities, AuthoringPlanningError, AuthoringSessionReason,
    BoneReparentImpact, BoneReparentPlan, BusinessAction, BusinessDestination, BusinessPlan,
    CollectionTarget, ConstraintSelectionError, Document, DocumentChange, DocumentEffect,
    DocumentView, EditPreview, ExpressionAuthoringCapabilities, ExpressionEntryEditToken,
    FieldCapture, FunctionCurveEdit, FunctionKeySource, FunctionTarget, IkControlPosition, Layer,
    ManualMeshTarget, MeshGenerationOptions, MeshGenerationPreview, MeshGenerationSource,
    MeshGridOptions, MeshSettings, MotionCopyKind, MotionCopyPlan, ObjectAuthoringCapabilities,
    ObjectPastePlan, ObjectState, ObjectStateIndex, OperationResult, OrdinaryBindingAction,
    OrdinaryBindingCapture, OrdinaryBindingPlan, OrganizationAuthoringCapabilities, PaletteMove,
    PaletteMoveDestination, PaletteMovePlan, PaletteMovePlanningError, PalettePosition,
    PalettePreservation, PaletteProjection, PaletteReparentCapture, PaletteReparentPlan,
    ParameterDraft, ParameterExportDiagnostic, ParameterGridPoint, ParameterGroupDraft,
    ParameterGroupOption, ParameterGroupValue, ParameterKey, ParameterKeyformAction,
    ParameterManagementError, ParameterValidationError, ParameterValue, ParameterVisual,
    PathSketch, PathSketchError, PhysicsAuthoringCapabilities, PhysicsChannelAction,
    PoseAuthoringCapabilities, ReferenceAuthoringCapabilities, ResourceAuthoringCapabilities,
    SamplePlan, SamplingAction, SamplingChange, SamplingPlan, SamplingTarget,
    SceneAuthoringCapabilities, SceneContentAuthoringCapabilities, SceneObjectCreationPlan,
    SceneObjectType, SkeletalConstraintPlan, TextureInfo, TreeDeletionCancellation,
    TreeDeletionCompletion, TreeDeletionPlan, TreeDeletionTask, WarpGridPreviewMetrics,
    unique_name,
};
pub use document::{OrganizationDestination, ParameterDestination, ReorderPosition};
pub use editor::{CloseDisposition, EditorCommand, EditorPreview, LoadRequest};
pub use scene::{MAX_ZOOM, MIN_ZOOM, SceneSnapshot, SceneTexture, ViewState};
pub use tree::{HierarchyKind, TreeNode, TreeNodeKind};

use session::DocumentSession;
pub use workspace::{
    DocumentId, DocumentSummary, EditingContextToken, EditingLifecycle, Editor, LoadCompletion,
    LoadProgress, LoadStage, LoadTask, OperationId, ParameterPreviewInput, ProjectIoError,
    ProjectIoOutcome, SaveCompletion, SaveTask,
};

mod panels;
pub use panels::*;
mod function_assets;
pub use function_assets::*;

mod commands;
mod keyboard;
pub mod platform_paths;
mod recent_files;
mod settings;
pub use commands::*;
pub use keyboard::*;
pub use recent_files::*;
pub use settings::*;

mod tools;
mod viewport;
pub use tools::*;
pub use viewport::*;

mod picking;
pub use picking::*;
mod canvas_topology;
pub use canvas_topology::{CanvasObject, CanvasObjectIndex};
mod control_edit;
mod deformer;
mod mesh_edit;
pub use deformer::*;

mod warp_bezier;

mod mesh_generation_scene;

mod hosted_document;
pub use hosted_document::HostedDocument;

mod runtime_host;
pub use runtime_host::RuntimeHost;

pub use zipzi_runtime::JobInfo as RuntimeJobInfo;

pub use zipzi_project::archive::{ProjectSaveProgress, ProjectSaveStage, ProjectSaveState};

#[cfg(test)]
#[path = "../tests/support/sdk.rs"]
mod test_sdk;
