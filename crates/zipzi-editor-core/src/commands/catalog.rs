use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandId {
    #[serde(rename = "workspace.modeling")]
    ModelingWorkspace,
    #[serde(rename = "workspace.animation")]
    AnimationWorkspace,
    #[serde(rename = "animation.play-pause")]
    PlayPause,
    #[serde(rename = "animation.rewind")]
    RewindAnimation,
    #[serde(rename = "animation.clear-expression")]
    ClearExpression,
    #[serde(rename = "animation.reset")]
    ResetAnimation,
    #[serde(rename = "panel.animation-timeline")]
    AnimationTimeline,
    #[serde(rename = "timeline.delete")]
    TimelineDelete,
    #[serde(rename = "timeline.copy")]
    TimelineCopy,
    #[serde(rename = "timeline.paste")]
    TimelinePaste,
    #[serde(rename = "timeline.previous-frame")]
    TimelinePreviousFrame,
    #[serde(rename = "timeline.next-frame")]
    TimelineNextFrame,
    #[serde(rename = "timeline.previous-key")]
    TimelinePreviousKey,
    #[serde(rename = "timeline.next-key")]
    TimelineNextKey,
    #[serde(rename = "timeline.start")]
    TimelineStart,
    #[serde(rename = "timeline.end")]
    TimelineEnd,
    #[serde(rename = "file.new")]
    New,
    #[serde(rename = "file.open")]
    Open,
    #[serde(rename = "file.import-model3")]
    ImportModel3,
    #[serde(rename = "file.import-psd")]
    ImportPsd,
    #[serde(rename = "file.import-spine", alias = "ImportSpine")]
    ImportSpine,
    #[serde(rename = "file.import-cubism")]
    ImportCubism,
    #[serde(rename = "file.export-runtime")]
    ExportRuntime,
    #[serde(rename = "file.export-cubism")]
    ExportCubism,
    #[serde(rename = "file.export-spine", alias = "ExportSpine")]
    ExportSpine,
    #[serde(rename = "file.export-psd")]
    ExportPsd,
    #[serde(rename = "file.save")]
    Save,
    #[serde(rename = "file.save-as")]
    SaveAs,
    #[serde(rename = "document.close")]
    Close,
    #[serde(rename = "workspace.settings")]
    Settings,
    #[serde(rename = "workspace.quit")]
    Quit,
    #[serde(rename = "document.previous")]
    Previous,
    #[serde(rename = "document.next")]
    Next,
    #[serde(rename = "edit.undo")]
    Undo,
    #[serde(rename = "edit.redo")]
    Redo,
    #[serde(rename = "edit.delete-object")]
    DeleteObject,
    #[serde(rename = "edit.deselect")]
    Deselect,
    #[serde(rename = "edit.select-all")]
    SelectAll,
    #[serde(rename = "palette.move-to")]
    PaletteMoveTo,
    #[serde(rename = "palette.move-up")]
    PaletteMoveUp,
    #[serde(rename = "palette.move-down")]
    PaletteMoveDown,
    #[serde(rename = "scene.create-part")]
    CreatePart,
    #[serde(rename = "physics-group.create")]
    CreatePhysicsGroup,
    #[serde(rename = "pose-group.create")]
    CreatePoseGroup,
    #[serde(rename = "pose-entry.create")]
    CreatePoseEntry,
    #[serde(rename = "pose-link.create")]
    CreatePoseLink,
    #[serde(rename = "motion.create")]
    CreateMotion,
    #[serde(rename = "motion-group.create")]
    CreateMotionGroup,
    #[serde(rename = "expression.create")]
    CreateExpression,
    #[serde(rename = "expression-entry.create")]
    CreateExpressionEntry,
    #[serde(rename = "scene.create-mesh")]
    CreateMesh,
    #[serde(rename = "scene.create-warp")]
    CreateWarp,
    #[serde(rename = "scene.create-rotation")]
    CreateRotation,
    #[serde(rename = "scene.create-bone")]
    CreateBone,
    #[serde(rename = "scene.create-slot")]
    CreateSlot,
    #[serde(rename = "scene.create-skin")]
    CreateSkin,
    #[serde(rename = "scene.create-placeholder")]
    CreatePlaceholder,
    #[serde(rename = "scene.create-offscreen")]
    CreateOffscreen,
    #[serde(rename = "skeleton.create-mesh")]
    CreateBoneTreeMesh,
    #[serde(rename = "deformation.create-mesh")]
    CreateDeformationMesh,
    #[serde(rename = "deformation.create-warp")]
    CreateDeformationWarp,
    #[serde(rename = "deformation.create-rotation")]
    CreateDeformationRotation,
    #[serde(rename = "parameter.create")]
    CreateParameter,
    #[serde(rename = "parameter.edit")]
    EditParameter,
    #[serde(rename = "parameter.delete")]
    DeleteParameter,
    #[serde(rename = "parameter-group.create")]
    CreateParameterGroup,
    #[serde(rename = "parameter-group.edit")]
    EditParameterGroup,
    #[serde(rename = "parameter-group.delete")]
    DeleteParameterGroup,
    #[serde(rename = "property.commit")]
    CommitProperty,
    #[serde(rename = "property.cancel")]
    CancelProperty,
    #[serde(rename = "draw-order.increase")]
    IncreaseDrawOrder,
    #[serde(rename = "draw-order.decrease")]
    DecreaseDrawOrder,
    #[serde(rename = "draw-order.increase-large")]
    IncreaseDrawOrderLarge,
    #[serde(rename = "draw-order.decrease-large")]
    DecreaseDrawOrderLarge,
    #[serde(rename = "view.zoom-in")]
    ZoomIn,
    #[serde(rename = "view.zoom-out")]
    ZoomOut,
    #[serde(rename = "view.reset")]
    ResetView,
    #[serde(rename = "view.fit")]
    FitView,
    #[serde(rename = "view.isolate-selection")]
    ToggleViewportIsolation,
    #[serde(rename = "tool.select")]
    SelectTool,
    #[serde(rename = "tool.lasso")]
    LassoTool,
    #[serde(rename = "tool.brush-select")]
    BrushSelectTool,
    #[serde(rename = "tool.draw-bone-chain")]
    DrawBoneChain,
    #[serde(rename = "tool.hand")]
    HandTool,
    #[serde(rename = "tool.bone-weights")]
    BoneWeightsTool,
    #[serde(rename = "tool.glue")]
    GlueTool,
    #[serde(rename = "tool.glue-stitch")]
    GlueStitch,
    #[serde(rename = "tool.glue-edit-stitches")]
    GlueEditStitches,
    #[serde(rename = "tool.glue-finish")]
    GlueFinish,
    #[serde(rename = "tool.glue-weights")]
    GlueWeights,
    #[serde(rename = "tool.glue-insert-point")]
    GlueInsertPoint,
    #[serde(rename = "tool.glue-bind")]
    GlueBind,
    #[serde(rename = "tool.glue-unbind")]
    GlueUnbind,
    #[serde(rename = "tool.generate-mesh")]
    GenerateMesh,
    #[serde(rename = "tool.manual-mesh")]
    ManualMesh,
    #[serde(rename = "tool.manual-select")]
    ManualSelect,
    #[serde(rename = "tool.manual-lasso")]
    ManualLasso,
    #[serde(rename = "tool.manual-create")]
    ManualCreate,
    #[serde(rename = "tool.manual-delete")]
    ManualDelete,
    #[serde(rename = "tool.manual-reconnect")]
    ManualReconnect,
    #[serde(rename = "tool.manual-remove-selection")]
    ManualRemoveSelection,
    #[serde(rename = "tool.manual-source-view")]
    ManualSourceView,
    #[serde(rename = "tool.manual-pad-source")]
    ManualPadSource,
    #[serde(rename = "view.deformers")]
    ToggleDeformers,
    #[serde(rename = "view.bones")]
    ToggleBones,
    #[serde(rename = "view.ancestor-deformers")]
    ToggleAncestorDeformers,
    #[serde(rename = "tool.cancel")]
    CancelGesture,
    #[serde(rename = "panel.parts-tree", alias = "panel.layers")]
    PartsTree,
    #[serde(rename = "panel.bone-tree")]
    BoneTree,
    #[serde(rename = "panel.deformers")]
    Deformers,
    #[serde(rename = "panel.parameters")]
    Parameters,
    #[serde(rename = "panel.draw-order")]
    DrawOrder,
    #[serde(rename = "panel.relations")]
    Relations,
    #[serde(rename = "panel.keyforms")]
    Keyforms,
    #[serde(rename = "panel.blend-shapes")]
    BlendShapes,
    #[serde(rename = "panel.skins")]
    Skins,
    #[serde(rename = "panel.constraints")]
    Constraints,
    #[serde(rename = "panel.glue")]
    Glue,
    #[serde(rename = "panel.motions")]
    Motions,
    #[serde(rename = "panel.expressions")]
    Expressions,
    #[serde(rename = "panel.physics")]
    Physics,
    #[serde(rename = "panel.pose")]
    Pose,
    #[serde(rename = "panel.resources")]
    Resources,
    #[serde(rename = "panel.properties")]
    Properties,
    #[serde(rename = "layout.reset")]
    ResetLayout,
    #[serde(rename = "layout.apply-live2d")]
    ApplyLive2dLayout,
    #[serde(rename = "layout.apply-spine")]
    ApplySpineLayout,
    #[serde(rename = "shortcuts.reset")]
    ResetShortcuts,
    #[serde(rename = "shortcuts.show")]
    ShowShortcuts,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandScope {
    Window,
    Document,
    Viewport,
    Timeline,
    Property,
    Palette,
    Objects,
}
impl CommandScope {
    pub fn overlaps(self, other: Self) -> bool {
        use CommandScope::*;
        self == other
            || matches!(
                (self, other),
                (Window, _)
                    | (_, Window)
                    | (Document, Viewport | Timeline | Palette | Objects)
                    | (Viewport | Timeline | Palette | Objects, Document)
                    | (Objects, Viewport | Palette)
                    | (Viewport | Palette, Objects)
            )
    }
}

#[derive(Clone, Copy)]
pub struct CommandSpec {
    pub id: CommandId,
    pub label: &'static str,
    pub scope: CommandScope,
    pub repeat: bool,
    pub keys: &'static [&'static str],
}
macro_rules! specs { ($(($id:ident,$label:literal,$scope:ident,$repeat:literal,[$($key:literal),*])),* $(,)?) => {
    pub const COMMANDS: &[CommandSpec] = &[$(CommandSpec { id: CommandId::$id, label:$label, scope:CommandScope::$scope, repeat:$repeat, keys:&[$($key),*] }),*];
}; }
specs![
    (ModelingWorkspace, "workspace.modeling", Window, false, []),
    (AnimationWorkspace, "workspace.animation", Window, false, []),
    (
        PlayPause,
        "workspace.play_pause",
        Document,
        false,
        ["space"]
    ),
    (RewindAnimation, "workspace.rewind", Document, false, []),
    (
        ClearExpression,
        "workspace.clear_expression",
        Document,
        false,
        []
    ),
    (
        ResetAnimation,
        "workspace.reset_preview",
        Document,
        false,
        []
    ),
    (AnimationTimeline, "timeline.title", Window, false, []),
    (
        TimelineDelete,
        "timeline.delete",
        Timeline,
        false,
        ["backspace", "delete"]
    ),
    (
        TimelineCopy,
        "timeline.copy",
        Timeline,
        false,
        ["secondary-c"]
    ),
    (
        TimelinePaste,
        "timeline.paste",
        Timeline,
        false,
        ["secondary-v"]
    ),
    (
        TimelinePreviousFrame,
        "timeline.previous_frame",
        Timeline,
        true,
        ["left"]
    ),
    (
        TimelineNextFrame,
        "timeline.next_frame",
        Timeline,
        true,
        ["right"]
    ),
    (
        TimelinePreviousKey,
        "timeline.previous_key",
        Timeline,
        true,
        ["secondary-left"]
    ),
    (
        TimelineNextKey,
        "timeline.next_key",
        Timeline,
        true,
        ["secondary-right"]
    ),
    (
        TimelineStart,
        "timeline.jump_start",
        Timeline,
        false,
        ["shift-left"]
    ),
    (
        TimelineEnd,
        "timeline.jump_end",
        Timeline,
        false,
        ["shift-right"]
    ),
    (New, "menu.new", Window, false, ["secondary-n"]),
    (Open, "menu.open", Window, false, ["secondary-o"]),
    (ImportModel3, "menu.import_model3", Window, false, []),
    (Settings, "settings.title", Window, false, []),
    (ImportSpine, "menu.import_spine", Window, false, []),
    (ImportPsd, "menu.import_psd", Window, false, []),
    (ImportCubism, "menu.import_cubism", Window, false, []),
    (ExportRuntime, "menu.export_runtime", Document, false, []),
    (ExportSpine, "menu.export_spine", Document, false, []),
    (ExportCubism, "menu.export_cubism", Document, false, []),
    (ExportPsd, "menu.export_psd", Document, false, []),
    (Save, "menu.save", Window, false, ["secondary-s"]),
    (SaveAs, "menu.save_as", Window, false, ["secondary-shift-s"]),
    (Close, "menu.close_document", Window, false, ["secondary-w"]),
    (Quit, "app.quit", Window, false, ["secondary-q"]),
    (
        Previous,
        "menu.previous_document",
        Window,
        false,
        ["ctrl-shift-tab"]
    ),
    (Next, "menu.next_document", Window, false, ["ctrl-tab"]),
    (Undo, "menu.undo", Document, false, ["secondary-z"]),
    (Redo, "menu.redo", Document, false, ["secondary-shift-z"]),
    (
        DeleteObject,
        "authoring.delete_object",
        Objects,
        false,
        ["backspace", "delete"]
    ),
    (Deselect, "menu.deselect", Document, false, ["secondary-d"]),
    (
        SelectAll,
        "menu.select_all",
        Viewport,
        false,
        ["secondary-a"]
    ),
    (
        PaletteMoveUp,
        "authoring.move_up",
        Palette,
        true,
        ["alt-up"]
    ),
    (
        PaletteMoveDown,
        "authoring.move_down",
        Palette,
        true,
        ["alt-down"]
    ),
    (PaletteMoveTo, "authoring.move_to", Palette, false, []),
    (CreatePart, "authoring.new_part", Document, false, []),
    (CreatePhysicsGroup, "physics.add_group", Document, false, []),
    (
        CreatePoseGroup,
        "authoring.new_pose_group",
        Document,
        false,
        []
    ),
    (
        CreatePoseEntry,
        "authoring.new_pose_entry",
        Document,
        false,
        []
    ),
    (
        CreatePoseLink,
        "authoring.new_pose_link",
        Document,
        false,
        []
    ),
    (CreateMotion, "timeline.new_motion", Document, false, []),
    (
        CreateMotionGroup,
        "authoring.new_motion_group",
        Document,
        false,
        []
    ),
    (
        CreateExpression,
        "authoring.new_expression",
        Document,
        false,
        []
    ),
    (
        CreateExpressionEntry,
        "authoring.new_expression_entry",
        Document,
        false,
        []
    ),
    (CreateMesh, "authoring.new_mesh", Document, false, []),
    (CreateWarp, "authoring.new_warp", Document, false, []),
    (
        CreateRotation,
        "authoring.new_rotation",
        Document,
        false,
        []
    ),
    (CreateBone, "authoring.new_bone", Document, false, []),
    (CreateSlot, "authoring.new_slot", Document, false, []),
    (CreateSkin, "authoring.new_skin", Document, false, []),
    (
        CreatePlaceholder,
        "authoring.new_placeholder",
        Document,
        false,
        []
    ),
    (
        CreateOffscreen,
        "authoring.new_offscreen",
        Document,
        false,
        []
    ),
    (
        CreateBoneTreeMesh,
        "authoring.new_bone_tree_mesh",
        Document,
        false,
        []
    ),
    (
        CreateDeformationMesh,
        "authoring.new_deformation_mesh",
        Document,
        false,
        []
    ),
    (
        CreateDeformationWarp,
        "authoring.new_deformation_warp",
        Document,
        false,
        []
    ),
    (
        CreateDeformationRotation,
        "authoring.new_deformation_rotation",
        Document,
        false,
        []
    ),
    (CreateParameter, "parameter.new", Document, false, []),
    (EditParameter, "parameter.edit", Document, false, []),
    (DeleteParameter, "parameter.delete", Document, false, []),
    (
        CreateParameterGroup,
        "parameter.new_group",
        Document,
        false,
        []
    ),
    (
        EditParameterGroup,
        "parameter.edit_group",
        Document,
        false,
        []
    ),
    (
        DeleteParameterGroup,
        "parameter.delete_group",
        Document,
        false,
        []
    ),
    (
        CommitProperty,
        "menu.commit_property",
        Property,
        false,
        ["enter"]
    ),
    (
        CancelProperty,
        "menu.cancel_property",
        Property,
        false,
        ["escape"]
    ),
    (
        ZoomIn,
        "menu.zoom_in",
        Viewport,
        true,
        ["secondary-=", "secondary-+"]
    ),
    (
        IncreaseDrawOrder,
        "menu.increase_draw_order",
        Objects,
        true,
        ["="]
    ),
    (
        DecreaseDrawOrder,
        "menu.decrease_draw_order",
        Objects,
        true,
        ["-"]
    ),
    (
        IncreaseDrawOrderLarge,
        "menu.increase_draw_order_large",
        Objects,
        true,
        ["shift-="]
    ),
    (
        DecreaseDrawOrderLarge,
        "menu.decrease_draw_order_large",
        Objects,
        true,
        ["shift--"]
    ),
    (ZoomOut, "menu.zoom_out", Viewport, true, ["secondary--"]),
    (
        ResetView,
        "menu.reset_view",
        Viewport,
        false,
        ["secondary-0"]
    ),
    (FitView, "menu.fit_view", Viewport, false, []),
    (
        ToggleViewportIsolation,
        "dock.isolate_selection",
        Viewport,
        false,
        ["/"]
    ),
    (SelectTool, "editor.tool_select", Viewport, false, ["v"]),
    (LassoTool, "editor.tool_lasso", Viewport, false, ["l"]),
    (
        BrushSelectTool,
        "editor.tool_brush_select",
        Viewport,
        false,
        ["b"]
    ),
    (DrawBoneChain, "editor.draw_bone_chain", Viewport, false, []),
    (
        GenerateMesh,
        "editor.tool_generate_mesh",
        Viewport,
        false,
        ["shift-m"]
    ),
    (ManualMesh, "editor.tool_manual_mesh", Viewport, false, []),
    (ManualLasso, "editor.tool_manual_lasso", Viewport, false, []),
    (
        ManualPadSource,
        "editor.tool_manual_pad_source",
        Viewport,
        false,
        []
    ),
    (
        ManualSelect,
        "editor.tool_manual_select",
        Viewport,
        false,
        []
    ),
    (
        ManualCreate,
        "editor.tool_manual_create",
        Viewport,
        false,
        []
    ),
    (
        ManualDelete,
        "editor.tool_manual_delete",
        Viewport,
        false,
        []
    ),
    (
        ManualReconnect,
        "editor.tool_manual_reconnect",
        Viewport,
        false,
        []
    ),
    (
        ManualRemoveSelection,
        "editor.tool_manual_remove_selection",
        Viewport,
        false,
        []
    ),
    (
        ManualSourceView,
        "editor.tool_manual_source_view",
        Viewport,
        false,
        []
    ),
    (
        BoneWeightsTool,
        "editor.tool_bone_weights",
        Viewport,
        false,
        []
    ),
    (GlueTool, "editor.tool_glue", Viewport, false, ["g"]),
    (GlueStitch, "editor.glue_stitch", Viewport, false, []),
    (
        GlueEditStitches,
        "editor.glue_edit_points",
        Viewport,
        false,
        []
    ),
    (GlueFinish, "editor.glue_done", Viewport, false, []),
    (GlueWeights, "editor.glue_weights_tab", Viewport, false, []),
    (
        GlueInsertPoint,
        "editor.glue_insert_point",
        Viewport,
        false,
        []
    ),
    (GlueBind, "editor.glue_bind", Viewport, false, []),
    (GlueUnbind, "editor.glue_unbind", Viewport, false, []),
    (HandTool, "editor.tool_hand", Viewport, false, ["h"]),
    (
        ToggleDeformers,
        "editor.show_deformers",
        Viewport,
        false,
        []
    ),
    (
        ToggleBones,
        "editor.show_bone_controls",
        Viewport,
        false,
        []
    ),
    (
        ToggleAncestorDeformers,
        "editor.show_ancestor_deformers",
        Viewport,
        false,
        []
    ),
    (
        CancelGesture,
        "menu.cancel_gesture",
        Viewport,
        false,
        ["escape"]
    ),
    (PartsTree, "editor.part_tree", Window, false, []),
    (BoneTree, "editor.bone_tree", Window, false, []),
    (Deformers, "editor.deformer_tree", Window, false, []),
    (Parameters, "editor.parameters", Window, false, []),
    (Properties, "editor.properties", Window, false, []),
    (DrawOrder, "editor.draw_order", Window, false, []),
    (Relations, "editor.relations", Window, false, []),
    (Keyforms, "editor.keyforms", Window, false, []),
    (BlendShapes, "editor.blend_shapes", Window, false, []),
    (Skins, "skeletal.skins", Window, false, []),
    (Constraints, "skeletal.constraints", Window, false, []),
    (Glue, "editor.glue", Window, false, []),
    (Motions, "editor.motions", Window, false, []),
    (Expressions, "editor.expressions", Window, false, []),
    (Physics, "editor.physics", Window, false, []),
    (Pose, "editor.pose", Window, false, []),
    (Resources, "editor.resources", Window, false, []),
    (ResetLayout, "menu.reset_layout", Window, false, []),
    (
        ApplyLive2dLayout,
        "menu.apply_live2d_layout",
        Window,
        false,
        []
    ),
    (
        ApplySpineLayout,
        "menu.apply_spine_layout",
        Window,
        false,
        []
    ),
    (ResetShortcuts, "menu.reset_shortcuts", Window, false, []),
    (ShowShortcuts, "menu.shortcuts", Window, false, []),
];
impl CommandId {
    pub fn draw_order_step(self) -> Option<i32> {
        Some(match self {
            Self::IncreaseDrawOrder => 10,
            Self::DecreaseDrawOrder => -10,
            Self::IncreaseDrawOrderLarge => 100,
            Self::DecreaseDrawOrderLarge => -100,
            _ => return None,
        })
    }
    pub fn scene_creation_type(self) -> Option<crate::SceneObjectType> {
        use crate::SceneObjectType as T;
        Some(match self {
            Self::CreatePart => T::Part,
            Self::CreateMesh | Self::CreateDeformationMesh | Self::CreateBoneTreeMesh => T::Mesh,
            Self::CreateWarp | Self::CreateDeformationWarp => T::Warp,
            Self::CreateRotation | Self::CreateDeformationRotation => T::Rotation,
            Self::CreateBone => T::Bone,
            Self::CreateSlot => T::Slot,
            Self::CreateSkin => T::Skin,
            Self::CreatePlaceholder => T::Placeholder,
            Self::CreateOffscreen => T::Offscreen,
            _ => return None,
        })
    }
    pub fn scene_creation_projection(self) -> Option<crate::PaletteProjection> {
        self.scene_creation_type()?;
        Some(
            if matches!(
                self,
                Self::CreateDeformationMesh
                    | Self::CreateDeformationWarp
                    | Self::CreateDeformationRotation
            ) {
                crate::PaletteProjection::Deformation
            } else if matches!(
                self,
                Self::CreateBone
                    | Self::CreateSlot
                    | Self::CreatePlaceholder
                    | Self::CreateBoneTreeMesh
            ) {
                crate::PaletteProjection::Skeleton
            } else {
                crate::PaletteProjection::Organization
            },
        )
    }
    pub fn spec(self) -> &'static CommandSpec {
        COMMANDS.iter().find(|s| s.id == self).unwrap()
    }
}
