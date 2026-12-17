//! Function-native document. The ZIP container, resources and publication path
//! remain shared. This decoder has no dependency on legacy track/binding layouts.
use super::{DecodedState, FUNCTION_DOCUMENT_VERSION};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use zipzi_core::{
    document::{
        DisplayInfo, EditorState, HierarchyOrder, Model3Settings, MotionGroup, MotionRegistration,
        PackageAttachment, PhysicsAsset, PoseAsset,
    },
    draw_order::DrawOrderGroup,
    function::FunctionGraph,
    skeleton::SkeletalRecords,
    state::{
        function_data::{Expression, MotionProperties, StaticGlue, StaticOffscreen},
        DocumentState, FunctionData, OwnedDocument,
    },
    ImageAsset, Mesh, ModelSetup, Part, Status, Transform,
};

mod stages;

#[derive(Serialize, Deserialize)]
struct Project<D = Document> {
    #[serde(flatten, skip_serializing)]
    extra: BTreeMap<String, serde::de::IgnoredAny>,
    format: String,
    format_version: u64,
    document: D,
}

#[derive(Serialize, Deserialize)]
struct Document<
    E = Expression,
    P = Arc<PoseAsset>,
    H = Arc<PhysicsAsset>,
    S = SkeletalRecords,
    M = Model3Settings,
    I = EditorState,
> {
    #[serde(flatten, skip_serializing)]
    extra: BTreeMap<String, serde::de::IgnoredAny>,
    id: String,
    setup: ModelSetup,
    assets: Vec<ImageAsset>,
    scene: Scene<S>,
    function_graph: FunctionGraph,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    function_catalog: Option<zipzi_core::state::function_data::FunctionCatalog>,
    character_instance: String,
    motion_instances: Vec<String>,
    motion_properties: BTreeMap<String, MotionProperties>,
    expressions: Vec<E>,
    motion_groups: Vec<MotionGroup>,
    motion_roots: Vec<MotionRegistration>,
    pose: Option<P>,
    physics: Option<H>,
    display_info: DisplayInfo,
    hierarchy_order: HierarchyOrder,
    editor_state: I,
    missing_attachments: Vec<String>,
    model3_settings: M,
    package_attachments: Vec<PackageAttachment>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scene<S = SkeletalRecords> {
    parts: Vec<Part>,
    transforms: Vec<Transform>,
    meshes: Vec<Mesh>,
    skeletal: S,
    draw_order_groups: Option<Vec<DrawOrderGroup>>,
    glues: Vec<StaticGlue>,
    offscreens: Vec<StaticOffscreen>,
}

fn invalid(error: serde_json::Error) -> Status {
    Status::error("INVALID_PROJECT", error.to_string())
}

pub(crate) fn encode(state: &DocumentState, assets: Vec<ImageAsset>) -> Result<Vec<u8>, Status> {
    let mut data = state.function_data()?;
    let parts: Vec<_> = state
        .part_order()
        .iter()
        .map(|id| state.part(id).unwrap().clone())
        .collect();
    let transforms: Vec<_> = state
        .transform_order()
        .iter()
        .map(|id| state.transform(id).unwrap().clone())
        .collect();
    let meshes: Vec<_> = state
        .mesh_order()
        .iter()
        .map(|id| state.mesh(id).unwrap().clone())
        .collect();
    data.validate_scene(&meshes, &parts, &transforms, state.rig())?;
    let mut skeletal = state.skeletal_records();
    zipzi_core::function::bind_slider_calls(
        &mut data.function_graph,
        &skeletal.skeletal_constraints,
    )?;
    for c in &mut skeletal.skeletal_constraints {
        if matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Slider { .. }) {
            c.target = zipzi_core::function::slider_instance(&c.id);
        }
    }
    let scene = Scene {
        meshes,
        parts,
        transforms,
        skeletal,
        draw_order_groups: state.draw_order_groups().clone(),
        glues: data.glues,
        offscreens: data.offscreens,
    };
    let document = Document {
        extra: Default::default(),
        id: state.id().into(),
        setup: state.setup(),
        assets,
        scene,
        function_graph: data.function_graph,
        function_catalog: Some(data.catalog),
        character_instance: data.character_instance,
        motion_instances: data.motion_instances,
        motion_properties: data.motion_properties,
        expressions: data.expressions,
        motion_groups: state.motion_groups().clone(),
        motion_roots: state.motion_roots().clone(),
        pose: state.pose().clone(),
        physics: state.physics().clone(),
        display_info: state.display_info().clone(),
        hierarchy_order: state.hierarchy_order().clone(),
        editor_state: state.editor_state().clone(),
        missing_attachments: state.missing_attachments().clone(),
        model3_settings: state.model3_settings().clone(),
        package_attachments: state.package_attachments().clone(),
    };
    serialize(
        stages::encode(document, state)?,
        super::CURRENT_DOCUMENT_VERSION,
    )
}

fn serialize<D: Serialize>(document: D, version: u64) -> Result<Vec<u8>, Status> {
    let mut bytes = serde_json::to_vec(&Project {
        extra: Default::default(),
        format: "zipzi-project".into(),
        format_version: version,
        document,
    })
    .map_err(invalid)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The common header parser checked syntax, duplicate keys, format and version.
pub(super) fn decode(text: &str) -> Result<DecodedState, Status> {
    let root = serde_json::from_str::<Project>(text).map_err(invalid)?;
    admit(root, None)
}

pub(super) fn decode_staged(text: &str) -> Result<DecodedState, Status> {
    let root = serde_json::from_str::<Project<stages::Staged>>(text).map_err(invalid)?;
    let (document, stages) = stages::decode(root.document)?;
    admit(
        Project {
            extra: root.extra,
            format: root.format,
            format_version: root.format_version,
            document,
        },
        Some(stages),
    )
}

fn admit(root: Project, stages: Option<FunctionGraph>) -> Result<DecodedState, Status> {
    let mut doc = root.document;
    if root.format_version < super::CONSTRAINT_INPUT_DOCUMENT_VERSION
        && doc
            .function_graph
            .instances
            .get(&doc.character_instance)
            .is_some_and(|actor| {
                actor
                    .applications
                    .iter()
                    .any(|a| zipzi_core::function::constraint_input(a).is_some())
            })
    {
        return Err(Status::error(
            "PROJECT_VERSION_REQUIRED",
            "Character constraint inputs require v60",
        ));
    }
    if root.format_version < super::DELTA_MIX_DOCUMENT_VERSION
        && doc.function_graph.functions.values().any(|def| match def {
            zipzi_core::function::FunctionDef::Composite(body) => body.calls.iter().any(|c| {
                c.weights
                    .as_ref()
                    .is_some_and(|links| links.mix != zipzi_core::BlendConstraintMix::Minimum)
            }),
            _ => false,
        })
    {
        return Err(Status::error(
            "PROJECT_VERSION_REQUIRED",
            "Multiplying delta constraints requires v59",
        ));
    }
    if root.format_version < super::GRID_DOCUMENT_VERSION
        && doc
            .function_graph
            .functions
            .values()
            .any(|def| matches!(def, zipzi_core::function::FunctionDef::ScalarGrid(_)))
    {
        return Err(Status::error(
            "PROJECT_VERSION_REQUIRED",
            "Scalar grids require v58",
        ));
    }
    if root.format_version >= super::CONTROL_DOCUMENT_VERSION {
        zipzi_core::function::restore_slider_calls(
            &mut doc.function_graph,
            &doc.motion_instances,
            &mut doc.scene.skeletal.skeletal_constraints,
        )?;
    }
    if root.format_version >= super::CALLABLE_DOCUMENT_VERSION && doc.function_catalog.is_none() {
        return Err(Status::error("INVALID_PROJECT", "Missing function catalog"));
    }
    if root.format_version < super::CONTROL_DOCUMENT_VERSION
        && doc.function_graph.instances.iter().any(|(id, instance)| {
            instance.applications.iter().any(|a| {
                a.control.is_some()
                    || (id == &doc.character_instance
                        && matches!(a.target, zipzi_core::function::Target::Control { .. }))
            })
        })
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Character applications require v55",
        ));
    }
    if root.format_version == FUNCTION_DOCUMENT_VERSION
        && (doc.function_graph.needs_typed_arguments() || doc.function_catalog.is_some())
    {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Typed arguments in document v53",
        ));
    }
    if doc.extra.keys().any(|field| {
        matches!(
            field.as_str(),
            "parameters"
                | "bindings"
                | "scene_bindings"
                | "blend_bindings"
                | "blend_key_tables"
                | "blend_constraints"
                | "offscreens"
                | "glues"
                | "motions"
                | "animation_assets"
                | "rig"
                | "attachments"
                | "meshes"
                | "parts"
                | "transforms"
        )
    }) {
        return Err(Status::error(
            "INVALID_PROJECT",
            "Legacy records are not allowed in a Function document",
        ));
    }
    if !root.extra.is_empty() || !doc.extra.is_empty() {
        return Err(Status::error(
            "UNSUPPORTED_VERSION",
            "Unrecognized project fields",
        ));
    }
    let functions = FunctionData {
        function_graph: doc.function_graph,
        catalog: doc.function_catalog.unwrap_or_default(),
        character_instance: doc.character_instance,
        motion_instances: doc.motion_instances,
        motion_properties: doc.motion_properties,
        expressions: doc.expressions,
        glues: doc.scene.glues,
        offscreens: doc.scene.offscreens,
    };
    let model = OwnedDocument {
        id: doc.id,
        setup: doc.setup,
        assets: super::state_decode::asset_records(&doc.assets)?,
        parts: doc.scene.parts,
        transforms: doc.scene.transforms,
        meshes: doc.scene.meshes,
        skeletal: doc.scene.skeletal,
        draw_order_groups: doc.scene.draw_order_groups,
        motion_groups: doc.motion_groups,
        motion_roots: doc.motion_roots,
        pose: doc.pose,
        physics: doc.physics,
        display_info: doc.display_info,
        hierarchy_order: doc.hierarchy_order,
        editor_state: doc.editor_state,
        missing_attachments: doc.missing_attachments,
        model3_settings: doc.model3_settings,
        package_attachments: doc.package_attachments,
        ..Default::default()
    };
    Ok(DecodedState {
        stages,
        model,
        images: doc.assets,
        migration: None,
        functions: Some(functions),
        version: root.format_version,
    })
}
