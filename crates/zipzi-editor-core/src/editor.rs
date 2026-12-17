use crate::{Document, SceneSnapshot, ViewState};
use anyhow::Result;
use std::path::{Path, PathBuf};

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
    CreateParameter(crate::ParameterDraft),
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
    StartWeightIslandBinding,
    PruneBoneWeights {
        max_influences: Option<usize>,
        threshold: f32,
    },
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
    OpenParameterTimeline(String),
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

#[derive(Clone, Copy)]
pub(crate) struct CommandPolicy {
    pub effect: CommandEffect,
    pub requires_active_document: bool,
    pub available_in_animation: bool,
    pub preserves_manual_mesh: bool,
    pub preserves_idle_gesture: bool,
    pub clears_bone_chain: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandEffect {
    Authoring,
    Property {
        reusable_geometry: bool,
        display_color: bool,
    },
    Selection,
    Context,
    Visibility,
    Locks,
    AppearancePreview,
    PosePreview,
    ParameterPreview,
    Finish,
    Cancel,
    History,
    Tool,
}

impl EditorCommand {
    /// One policy for workspace admission, live-edit ownership and presentation.
    pub(crate) fn policy(&self) -> CommandPolicy {
        use self::EditorCommand::*;
        use crate::ObjectKind as K;
        use CommandEffect as E;

        const MODELING: CommandPolicy = CommandPolicy {
            effect: E::Authoring,
            requires_active_document: false,
            available_in_animation: false,
            preserves_manual_mesh: false,
            preserves_idle_gesture: false,
            clears_bone_chain: false,
        };
        const ACTIVE: CommandPolicy = CommandPolicy {
            requires_active_document: true,
            ..MODELING
        };
        const SHARED_ACTIVE: CommandPolicy = CommandPolicy {
            available_in_animation: true,
            ..ACTIVE
        };
        const MANUAL: CommandPolicy = CommandPolicy {
            preserves_manual_mesh: true,
            ..MODELING
        };
        const SHARED_MANUAL: CommandPolicy = CommandPolicy {
            available_in_animation: true,
            ..MANUAL
        };
        const TOOL: CommandPolicy = CommandPolicy {
            effect: E::Tool,
            ..MODELING
        };

        match self {
            CreateParameter(_)
            | CreateParameterChecked { .. }
            | UpdateParameter { .. }
            | DeleteParameter { .. }
            | CreateParameterGroup { .. }
            | UpdateParameterGroup { .. }
            | DeleteParameterGroup { .. }
            | EditRig { .. } => ACTIVE,
            SetBoneSetup { .. } | SetSetupSkins { .. } | ReplacePhysics { .. } => SHARED_ACTIVE,
            GenerateMeshGrid { .. } | ApplyMeshGeneration(_) => CommandPolicy {
                preserves_manual_mesh: true,
                ..ACTIVE
            },
            SetMeshConstraint { .. } => MANUAL,
            SetObjectsLocked { .. } => CommandPolicy {
                effect: E::Locks,
                ..SHARED_ACTIVE
            },
            SetObjectVisible { .. } | SetObjectsVisible { .. } => CommandPolicy {
                effect: E::Visibility,
                ..SHARED_ACTIVE
            },
            SetObjectProperties { object, patch } => CommandPolicy {
                effect: E::Property {
                    reusable_geometry: patch.mesh_presentation_only(object.kind)
                        || (matches!(object.kind, K::Mesh | K::Slot)
                            && patch.preserves_structure()
                            && patch.affects_draw_groups()),
                    display_color: patch.preview_write()
                        == Some(crate::property::PropertyWrite::DisplayColor),
                },
                available_in_animation: matches!(
                    object.kind,
                    K::Motion
                        | K::MotionGroup
                        | K::MotionRegistration
                        | K::Expression
                        | K::ExpressionEntry
                        | K::PhysicsGroup
                        | K::Physics
                        | K::Pose
                        | K::PoseGroup
                        | K::PoseEntry
                        | K::PoseLink
                ) || (object.kind == K::Document
                    && patch.is_motion_effect_mapping()),
                ..ACTIVE
            },
            SetObjectProperty { .. }
            | EditSelectedParameterKeyforms { .. }
            | ToggleWeightBinding
            | StartWeightIslandBinding
            | PruneBoneWeights { .. }
            | UpdateWeightBindings
            | AutoBoneWeights
            | AdjustDeformer { .. }
            | AdjustWarp { .. }
            | WarpShape { .. }
            | DeformerOriginal { .. } => MODELING,
            SelectCanvasObjects(_) => CommandPolicy {
                effect: E::Selection,
                ..ACTIVE
            },
            Select(_) | SelectObjects(_) | SelectObject(_) | OpenBinding(_) | Navigate(_)
            | NavigateBack => CommandPolicy {
                effect: E::Selection,
                ..MODELING
            },
            OpenParameterTimeline(_) | FocusParameter(_) | ToggleParameterLink { .. } => {
                CommandPolicy {
                    effect: E::Context,
                    ..MODELING
                }
            }
            SetPreviewParameter { .. } | SetPreviewParameters { .. } => CommandPolicy {
                effect: E::ParameterPreview,
                ..MODELING
            },
            PreviewKeyform { .. } => CommandPolicy {
                effect: E::PosePreview,
                ..MODELING
            },
            PreviewOpacity(_) | PreviewName(_) => CommandPolicy {
                effect: E::AppearancePreview,
                ..MODELING
            },
            FinishEdit => CommandPolicy {
                effect: E::Finish,
                ..SHARED_MANUAL
            },
            CancelEdit => CommandPolicy {
                effect: E::Cancel,
                ..SHARED_MANUAL
            },
            Undo | Redo => CommandPolicy {
                effect: E::History,
                ..SHARED_MANUAL
            },
            SetTool(_) => CommandPolicy {
                clears_bone_chain: true,
                ..TOOL
            },
            SetBoneWeightMode(_) => CommandPolicy {
                preserves_idle_gesture: true,
                ..TOOL
            },
            SetBrushSelectionSize(_)
            | SetBrushSelectionSettings(_)
            | SetBrushMode(_)
            | SetBoneBrushSettings(_)
            | SetWeightBone(_)
            | SetGlueBrushSettings(_)
            | SetGlueBrushMode(_) => TOOL,
            ToggleDeformers
            | ToggleAncestorDeformers
            | ToggleDeformerGrid
            | ToggleWarpWhole
            | ToggleOriginalPoints => CommandPolicy {
                effect: E::Tool,
                ..MANUAL
            },
        }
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
    /// Inspect the format marker used by existing JSON project importers.
    pub fn identify_json_import(path: PathBuf) -> Option<Self> {
        use serde::{Deserialize, de::IgnoredAny};
        use std::io::{BufRead, BufReader};
        #[derive(Deserialize)]
        struct Header {
            skeleton: Option<Skeleton>,
            bones: Option<Vec<IgnoredAny>>,
            #[serde(rename = "FileReferences")]
            references: Option<References>,
        }
        #[derive(Deserialize)]
        struct Skeleton {
            spine: Option<String>,
        }
        #[derive(Deserialize)]
        struct References {
            #[serde(rename = "Moc")]
            moc: Option<String>,
        }
        fn header(path: &Path) -> Option<Header> {
            if !path.is_file() {
                return None;
            }
            let mut reader = BufReader::new(std::fs::File::open(path).ok()?);
            if reader.fill_buf().ok()?.starts_with(&[0xef, 0xbb, 0xbf]) {
                reader.consume(3);
            }
            serde_json::from_reader(reader).ok()
        }
        if let Some(data) = header(&path) {
            let spine = data.bones.is_some()
                && data
                    .skeleton
                    .and_then(|s| s.spine)
                    .is_some_and(|v| !v.is_empty());
            let model3 = data
                .references
                .and_then(|r| r.moc)
                .is_some_and(|v| !v.is_empty());
            match (spine, model3) {
                (true, false) => return Some(Self::Spine(path)),
                (false, true) => return Some(Self::Model3(path)),
                (true, true) => return None,
                (false, false) => {}
            }
        }
        // Preserve Model3's import diagnostics for a missing or damaged named entry.
        path.file_name()?
            .to_ascii_lowercase()
            .to_string_lossy()
            .ends_with(".model3.json")
            .then_some(Self::Model3(path))
    }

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
