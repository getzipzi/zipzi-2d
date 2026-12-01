use crate::{Document, SceneSnapshot, ViewState};
use anyhow::Result;
use std::path::PathBuf;

/// UI-independent editing intent. Model changes always go through Document and the SDK.
pub enum EditorCommand {
    EditRig {
        edit: zipzi_sdk::RigEdit,
        expected_revision: u64,
    },
    SetBoneSetup {
        bone: zipzi_core::skeleton::Bone,
        expected_revision: u64,
    },
    SetSetupSkins {
        skins: Vec<String>,
        expected_revision: u64,
    },
    ReplacePhysics {
        asset: zipzi_core::document::PhysicsAsset,
        expected_revision: u64,
    },
    CreateParameter(crate::NewParameter),
    CreateParameterChecked {
        draft: crate::ParameterDraft,
        expected_version: u64,
    },
    UpdateParameter {
        id: String,
        draft: crate::ParameterDraft,
        expected_version: u64,
    },
    DeleteParameter {
        id: String,
        expected_version: u64,
    },
    CreateParameterGroup {
        draft: crate::ParameterGroupDraft,
        expected_version: u64,
    },
    UpdateParameterGroup {
        id: String,
        draft: crate::ParameterGroupDraft,
        expected_version: u64,
    },
    DeleteParameterGroup {
        id: String,
        expected_version: u64,
    },
    SelectObjects(Vec<crate::ObjectRef>),
    SelectCanvasObjects(Vec<crate::ObjectRef>),
    SetObjectsLocked {
        objects: Vec<crate::ObjectRef>,
        locked: bool,
    },
    SetTool(crate::ToolId),
    SetBrushSelectionSize(f32),
    SetBrushSelectionSettings(crate::BrushSelectionSettings),
    SetBrushMode(crate::BrushMode),
    SetBoneBrushSettings(crate::BrushSelectionSettings),
    SetWeightBone(String),
    ToggleWeightBinding,
    UpdateWeightBindings,
    AutoBoneWeights,
    SetBoneWeightMode(crate::BoneWeightMode),
    SetGlueBrushSettings(crate::BrushSelectionSettings),
    SetGlueBrushMode(crate::GlueBrushMode),
    GenerateMeshGrid {
        object: crate::ObjectRef,
        options: crate::MeshGridOptions,
        expected_revision: u64,
    },
    ApplyMeshGeneration(std::sync::Arc<crate::MeshGenerationPreview>),
    SetMeshConstraint {
        target: crate::ManualMeshTarget,
        endpoints: [zipzi_core::VertexId; 2],
        constrained: bool,
    },
    ToggleDeformers,
    ToggleAncestorDeformers,
    ToggleDeformerGrid,
    ToggleWarpWhole,
    DeformerOriginal {
        target: crate::DeformerOriginalTarget,
        action: zipzi_core::DeformerOriginalAction,
    },
    ToggleOriginalPoints,
    AdjustDeformer {
        object: crate::ObjectRef,
        adjustment: crate::DeformerAdjustment,
    },
    AdjustWarp {
        target: crate::WarpTransformTarget,
        adjustment: crate::DeformerAdjustment,
    },
    WarpShape {
        target: crate::WarpTransformTarget,
        action: zipzi_core::WarpShapeAction,
    },
    SetObjectProperty {
        object: crate::ObjectRef,
        field: String,
        value: serde_json::Value,
    },
    SetObjectProperties {
        object: crate::ObjectRef,
        patch: crate::PropertyPatch,
    },
    Select(String),
    SelectObject(crate::ObjectRef),
    FocusParameter(String),
    OpenBinding(crate::ObjectRef),
    Navigate(crate::ObjectRef),
    NavigateBack,
    PreviewKeyform {
        binding: crate::ObjectRef,
        point: usize,
    },
    PreviewName(String),
    PreviewOpacity(f32),
    SetPreviewParameter {
        parameter_id: String,
        value: f32,
    },
    SetPreviewParameters {
        values: Vec<(String, f32)>,
    },
    EditSelectedParameterKeyforms {
        parameter_id: String,
        action: crate::ParameterKeyformAction,
    },
    ToggleParameterLink {
        parameter_id: String,
    },
    SetObjectVisible {
        object: crate::ObjectRef,
        visible: bool,
    },
    SetObjectsVisible {
        objects: Vec<crate::ObjectRef>,
        visible: bool,
    },
    FinishEdit,
    CancelEdit,
    Undo,
    Redo,
}

impl EditorCommand {
    pub(crate) fn preserves_manual_mesh(&self) -> bool {
        matches!(
            self,
            Self::GenerateMeshGrid { .. }
                | Self::ApplyMeshGeneration(_)
                | Self::SetMeshConstraint { .. }
                | Self::ToggleDeformers
                | Self::ToggleAncestorDeformers
                | Self::ToggleDeformerGrid
                | Self::ToggleWarpWhole
                | Self::ToggleOriginalPoints
                | Self::FinishEdit
                | Self::CancelEdit
                | Self::Undo
                | Self::Redo
        )
    }
}

/// File paths are supplied by the host; loading can run on its background executor.
pub enum LoadRequest {
    Open(PathBuf),
    Model3(PathBuf),
    Spine(PathBuf),
    Psd(PathBuf),
    Cubism(PathBuf),
}

impl LoadRequest {
    pub fn load(self) -> Result<(Document, Vec<String>)> {
        match self {
            Self::Open(path) => Ok((Document::open(&path)?, Vec::new())),
            Self::Model3(path) => Document::import_model3(&path),
            Self::Spine(path) => Document::import_spine(&path),
            Self::Psd(source) => Document::import_psd(&source),
            Self::Cubism(source) => Document::import_cubism(&source),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDisposition {
    Busy,
    NeedsConfirmation,
    Ready,
}

/// CPU-only preview request, independent of the host's GPU target and worker.
pub struct EditorPreview {
    pub revision: u64,
    pub scene: SceneSnapshot,
    pub view: ViewState,
    pub canvas: Option<crate::CanvasFrame>,
}
