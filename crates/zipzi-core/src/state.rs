//! Immutable persistent model, isolated typed construction and net-write summaries.
// These queries read the candidate or the published content directly. Keep
// separate inherent methods so callers need no trait imports or conversions.
macro_rules! document_reads {
    ($($method:item)*) => {
        impl DocumentState { $($method)* }
        impl DocumentBuilder { $($method)* }
    };
}

mod authoring;
mod capabilities;
mod properties;
pub use properties::{PropertyDescriptor, PropertyHost};
mod character_input;
pub(crate) use character_input::CharacterInput;
mod collections;
mod inspection;
pub(crate) mod masks;
mod mesh_placement;
mod mesh_sequence;
pub use masks::MaskReference;
mod property;
pub use property::PropertyPatch;
mod document_edit;
pub use document_edit::DocumentOutcome;
mod constraint_source;
pub(crate) mod deletion;
mod drawing_groups;
mod rig_records;
mod topology;
pub use crate::model_validation::mesh_topology::{MeshTopologyTransfer, SkinExtension};
pub use deletion::DeletionOutcome;
pub use topology::MeshTransferSource;
mod references;
mod tracked;
pub use references::ReferenceOutcome;
mod scene_content;
pub use scene_content::SceneContentOutcome;
mod originals;
mod scene;
pub use scene::SceneOutcome;
mod evaluation;
use evaluation::StateReadCache;
mod clipboard;
mod organization;
pub use clipboard::{ObjectClipboard, PasteDestination, PasteOutcome};
pub use organization::OrganizationOutcome;
mod conversions;
pub use crate::model_validation::conversion::{
    ConversionControl, ConversionLimits, ConversionOutcome, ConversionWork,
};
mod cost;
pub(crate) use cost::{expression_entries_bytes, scene_payload};
mod attachments;
mod bone_subtrees;
mod bones;
mod hierarchy;
pub use hierarchy::HierarchyLayout;
mod domains;
mod effect_source;
mod interactive_source;
pub use effect_source::Effect;
mod expression_source;
mod expressions;
mod frame_payload;
pub mod function_data;
mod functions;
pub use function_data::FunctionData;
mod weight_sources;
pub use weight_sources::WeightFunction;
mod glue_functions;
mod mesh_functions;
pub use mesh_functions::MeshFunction;
mod shape_functions;
pub(crate) use functions::{FunctionPayload, FunctionRecord};
pub use shape_functions::{SceneFunction, ShapeFunction};
mod motion_curves;
pub use motion_curves::{MotionCurveUse, MotionCurves};
mod motion_source;
mod motion_timelines;
pub(crate) use motion_timelines::apply_timeline;
pub use motion_timelines::{MotionTimelines, SkeletalSource, TimelineUse};
mod motions;
pub use motion_source::MotionSource;
mod physics;
mod physics_source;
mod pose;
mod pose_source;
mod records;
mod resources;
mod validation;
mod writes;
pub use crate::model_validation::expression_projection::{
    DisabledExpressionEntry, ExpressionDisabledReason, ExpressionProjection,
};
pub use bones::skeletal_records_from_import;
pub use domains::OwnedDocument;

pub use crate::model_validation::SceneLockParents;
pub use writes::{EditorStateDiff, RecordChange, RecordDomain, RecordWrite, RootDomain, WriteSet};
pub use zipzi_contract::kernel::{AssetContent, AssetRecord, ContentId, ResourceKey};

use crate::document::*;
use crate::draw_order::DrawOrderGroup;
use crate::types::*;
use crate::{
    document::valid_uuid, document::validate_parameter_range, ModelSetup, Parameter, Status,
};
use records::Records;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

#[derive(Debug, Clone)]
struct Content {
    id: String,
    setup: ModelSetup,
    assets: Records<AssetRecord>,
    // Conservative fast path. Plain projects never scan other motions on a key edit.
    has_linked_curves: bool,
    function_wiring: Arc<function_data::FunctionWiring>,
    // Derived from this snapshot only. No mutable playback state is cached.
    program: Option<Arc<crate::function::FunctionProgram>>,
    function_library: Arc<BTreeMap<String, Arc<crate::function::FunctionDef>>>,
    character_inputs: Records<CharacterInput>,
    parts: Records<Part>,
    transforms: Records<Transform>,
    meshes: Records<Mesh>,
    bindings: Records<FunctionRecord<MeshBinding>>,
    scene_bindings: Records<FunctionRecord<SceneBinding>>,
    blend_key_tables: Records<FunctionRecord<BlendShapeKeyTable>>,
    blend_constraints: Records<FunctionRecord<BlendShapeConstraint>>,
    blend_bindings: Records<FunctionRecord<BlendShapeBinding>>,
    glues: Records<FunctionRecord<Glue>>,
    offscreens: Records<FunctionRecord<Offscreen>>,
    expressions: Records<FunctionRecord<ExpressionAsset>>,
    motions: Records<
        FunctionRecord<MotionClip>,
        Arc<std::sync::OnceLock<std::collections::HashSet<String>>>,
    >,
    bones: Records<crate::skeleton::BoneRecord, bones::BindWorldCache>,
    slots: Records<crate::skeleton::Slot, Arc<std::sync::OnceLock<HashMap<String, String>>>>,
    skins: Records<crate::skeleton::SkinRecord>,
    skeletal_constraints: Records<FunctionRecord<crate::skeleton::RigConstraint>>,
    skin_settings: Arc<crate::skeleton::SkinSettings>,
    rig_projection: Arc<std::sync::OnceLock<crate::skeleton::Skeleton>>,
    drawing_groups: Records<DrawOrderGroup>,
    drawing_enabled: bool,
    drawing_projection: Arc<std::sync::OnceLock<Option<Vec<DrawOrderGroup>>>>,
    display_info: Arc<DisplayInfo>,
    hierarchy_order: Arc<HierarchyOrder>,
    editor_state: Arc<FunctionRecord<EditorState>>,
    motion_groups: Arc<Vec<MotionGroup>>,
    motion_roots: Arc<Vec<MotionRegistration>>,
    pose: Arc<FunctionRecord<Option<Arc<PoseAsset>>>>,
    physics: Arc<FunctionRecord<Option<Arc<PhysicsAsset>>>>,
    missing_attachments: Arc<Vec<String>>,
    model3_settings: Arc<FunctionRecord<Model3Settings>>,
    package_attachments: Arc<Vec<PackageAttachment>>,
    // A recovery index travels with its content; readers never see a stale map.
    parameter_runtime_ids: Arc<HashMap<String, String>>,
}

/// Frozen persistent content. Clones only retain shared roots.
#[derive(Debug, Clone)]
pub struct DocumentState {
    read_cache: Arc<StateReadCache>,
    content_id: ContentId,
    frame_input_id: ContentId,
    evaluation_layout_id: ContentId,
    canvas_topology_id: ContentId,
    scene_lock_layout_id: ContentId,
    timeline_input_id: ContentId,
    content: Arc<Content>,
}

document_reads! {
    pub fn setup(&self) -> ModelSetup {
        self.content.setup
    }
    pub fn asset(&self, id: &str) -> Option<&AssetRecord> {
        self.content.assets.get(id)
    }
    pub fn asset_order(&self) -> &[String] {
        self.content.assets.order()
    }
    /// Borrow the SDK parameter projection for this input.
    pub fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.content
            .character_inputs
            .get(id)
            .map(CharacterInput::parameter)
    }
    pub fn parameter_order(&self) -> &[String] {
        self.content.character_inputs.order()
    }
}

impl DocumentState {
    pub fn new(id: impl Into<String>, setup: ModelSetup) -> Result<Self, Status> {
        let id = id.into();
        if !valid_uuid(&id) {
            return Err(Status::error(
                "INVALID_ID",
                "Document requires a canonical UUID",
            ));
        }
        if !setup.is_valid() {
            return Err(Status::error(
                "INVALID_MODEL_SETUP",
                "Invalid model dimensions or export settings",
            ));
        }
        let content_id = ContentId::new();
        Ok(Self {
            read_cache: Arc::default(),
            content_id,
            frame_input_id: content_id,
            evaluation_layout_id: content_id,
            canvas_topology_id: content_id,
            scene_lock_layout_id: content_id,
            timeline_input_id: content_id,
            content: Arc::new(Content {
                id,
                setup,
                assets: Records::default(),
                function_library: Default::default(),
                has_linked_curves: false,
                function_wiring: Default::default(),
                program: None,
                character_inputs: Records::default(),
                parameter_runtime_ids: Arc::default(),
                parts: Records::default(),
                transforms: Records::default(),
                meshes: Records::default(),
                bindings: Records::default(),
                scene_bindings: Records::default(),
                blend_key_tables: Records::default(),
                blend_constraints: Records::default(),
                blend_bindings: Records::default(),
                glues: Records::default(),
                offscreens: Records::default(),
                expressions: Records::default(),
                motions: Records::default(),
                bones: Records::default(),
                slots: Records::default(),
                skins: Records::default(),
                skeletal_constraints: Default::default(),
                skin_settings: Default::default(),
                rig_projection: Arc::default(),
                drawing_groups: Records::default(),
                drawing_enabled: false,
                drawing_projection: Arc::default(),
                display_info: Arc::default(),
                hierarchy_order: Arc::default(),
                editor_state: Arc::new(EditorState::default().into()),
                motion_groups: Arc::default(),
                motion_roots: Arc::default(),
                pose: Arc::new(None.into()),
                physics: Arc::new(None.into()),
                missing_attachments: Arc::default(),
                model3_settings: Arc::new(Model3Settings::default().into()),
                package_attachments: Arc::default(),
            }),
        })
    }

    pub fn content_id(&self) -> ContentId {
        self.content_id
    }

    /// Identity of the inputs to static frame evaluation. Formal content and
    /// query sources continue to use their full, independent identities.
    pub fn frame_input_id(&self) -> ContentId {
        self.frame_input_id
    }
    /// Identity of the prepared evaluation, including the setup rig.
    pub fn evaluation_layout_id(&self) -> ContentId {
        self.evaluation_layout_id
    }
    /// Identity for canvas topology reuse across frame payload and bone setup edits.
    pub fn canvas_topology_id(&self) -> ContentId {
        self.canvas_topology_id
    }
    pub fn id(&self) -> &str {
        &self.content.id
    }
    /// The source declaration on the character function and its instance driver.
    pub fn character_input(
        &self,
        id: &str,
    ) -> Option<(&crate::function::Input, &crate::function::Driver)> {
        self.content
            .character_inputs
            .get(id)
            .map(CharacterInput::parts)
    }
    pub fn parameter_by_runtime_id(&self, id: &str) -> Option<&Parameter> {
        self.parameter(self.content.parameter_runtime_ids.get(id)?)
    }
    /// PartOpacity and Pose use the parameter with the part's runtime ID
    /// when present, or the virtual part channel otherwise.
    pub fn real_parameter_for_part(&self, part_id: &str) -> Option<&Parameter> {
        self.parameter_by_runtime_id(&self.part(part_id)?.runtime_id)
    }
    /// Effective interactive breath targets. An explicit empty list disables breathing.
    pub fn breath_preview_parameters(&self) -> &[String] {
        self.editor_state()
            .breath_preview_parameters
            .as_deref()
            .unwrap_or_else(|| {
                self.parameter_by_runtime_id("ParamBreath")
                    .map_or(&[], |parameter| std::slice::from_ref(&parameter.id))
            })
    }
    /// Whether the immutable asset records share the same backing map.
    pub fn shares_asset_records(&self, other: &Self) -> bool {
        self.content.assets.shares_values(&other.content.assets)
    }

    /// Resource requirements only; Core never acquires files, pixels or leases.
    pub fn image_resources(&self) -> impl Iterator<Item = (ResourceKey, u32, u32)> + '_ {
        self.asset_order()
            .iter()
            .filter_map(|id| match &self.asset(id)?.content {
                AssetContent::Image {
                    resource,
                    width,
                    height,
                } => Some((*resource, *width, *height)),
                _ => None,
            })
    }
    pub fn builder(&self) -> DocumentBuilder {
        DocumentBuilder::new(self.clone())
    }
}

/// Proof for the current candidate, always relative to the builder's base.
/// Ordinary writes discard it. Validated Physics patches and keyform
/// payload updates can retain it while preserving identities and evaluation layout.
#[derive(Debug, Clone, Default)]
enum CandidateValidation {
    #[default]
    NeedsValidation,
    Validated(EvaluationReuse),
}

#[derive(Debug, Clone)]
enum EvaluationReuse {
    Base,
    DrawOrder(crate::evaluation::PreparedEvaluation),
    RigSetup(crate::evaluation::PreparedEvaluation),
    Rebuild,
}

/// Exclusive candidate workspace. All writes are typed and automatically tracked.
/// A failed command poisons this workspace, so earlier candidate writes cannot
/// accidentally be frozen after a batch failure. SDK owns the Draft lifecycle.
#[derive(Debug, Clone)]
pub struct DocumentBuilder {
    base: DocumentState,
    content: Content,
    contribution_edits: BTreeMap<String, Option<crate::function::Curve>>,
    expression_calls: BTreeMap<String, BTreeMap<String, crate::function::ExpressionCall>>,
    touched_assets: BTreeSet<String>,
    touched_parameters: BTreeSet<String>,
    setup_touched: bool,
    touched: BTreeMap<RecordDomain, BTreeSet<String>>,
    roots_touched: BTreeSet<RootDomain>,
    scene_initializations: BTreeSet<String>,
    remapped_mesh_layouts: HashMap<String, Arc<Mesh>>,
    // Graph edits can change the ports before a later cell edit in the same draft.
    edited_mesh_sources: HashMap<String, Arc<MeshFunction>>,
    validation: CandidateValidation,
    failure: Option<Status>,
}

/// Successful preparation, not publication. SDK pairs the model with resources.
#[derive(Debug)]
pub struct FrozenDocument {
    pub state: DocumentState,
    pub writes: WriteSet,
}

/// Net writes for an immutable preview. Retain both endpoints so commit can
/// account for shared storage without validating or compiling the graph again.
#[derive(Debug)]
pub struct PreviewWrites {
    base: Arc<Content>,
    candidate: Arc<Content>,
    writes: WriteSet,
}

impl PreviewWrites {
    pub fn into_writes(mut self) -> WriteSet {
        self.writes.estimated_bytes = cost::estimate(&self.base, &self.candidate, &self.writes);
        self.writes
    }
}

impl WriteSet {
    fn only_motion_replacement(&self) -> bool {
        !self.setup
            && !self.assets_order
            && !self.parameters_order
            && self.roots.is_empty()
            && self.orders.is_empty()
            && matches!(self.records(), [w] if w.domain == RecordDomain::Motion && w.change == RecordChange::Replaced)
    }
}

enum FreezeMode<'a> {
    Load,
    Preview(Option<&'a PreviewWrites>),
    Edit,
}

impl DocumentBuilder {
    fn new(base: DocumentState) -> Self {
        Self {
            content: (*base.content).clone(),
            base,
            contribution_edits: BTreeMap::new(),
            expression_calls: BTreeMap::new(),
            touched_assets: BTreeSet::new(),
            touched_parameters: BTreeSet::new(),
            setup_touched: false,
            touched: BTreeMap::new(),
            roots_touched: BTreeSet::new(),
            scene_initializations: BTreeSet::new(),
            remapped_mesh_layouts: HashMap::new(),
            edited_mesh_sources: HashMap::new(),
            validation: CandidateValidation::NeedsValidation,
            failure: None,
        }
    }

    pub(super) fn is_unmodified(&self) -> bool {
        !self.setup_touched
            && self.touched_assets.is_empty()
            && self.touched_parameters.is_empty()
            && self.touched.is_empty()
            && self.roots_touched.is_empty()
            && self.scene_initializations.is_empty()
    }

    fn write<T>(
        &mut self,
        command: impl FnOnce(&mut Self) -> Result<T, Status>,
    ) -> Result<T, Status> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        self.validation = CandidateValidation::NeedsValidation;
        let result = command(self);
        if let Err(failure) = &result {
            self.failure = Some(failure.clone());
        }
        result
    }

    fn check_new_id(&self, id: &str) -> Result<(), Status> {
        if !valid_uuid(id) {
            return Err(Status::error("INVALID_ID", id));
        }
        if self.content.contains_top_id(id) {
            return Err(Status::error("DUPLICATE_ID", id));
        }
        Ok(())
    }

    pub fn set_setup(&mut self, setup: ModelSetup) -> Result<(), Status> {
        self.write(|this| {
            if !setup.is_valid() {
                return Err(Status::error("INVALID_MODEL_SETUP", "Invalid model setup"));
            }
            this.setup_touched = true;
            this.content.setup = setup;
            Ok(())
        })
    }

    pub fn create_asset(&mut self, asset: AssetRecord) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&asset.id)?;
            validate_asset(&asset)?;
            this.touched_assets.insert(asset.id.clone());
            this.content.assets.insert(asset.id.clone(), asset);
            Ok(())
        })
    }

    pub fn replace_asset(&mut self, asset: AssetRecord) -> Result<(), Status> {
        self.write(|this| {
            if this.asset(&asset.id).is_none() {
                return Err(Status::error("MISSING_ASSET", &asset.id));
            }
            validate_asset(&asset)?;
            this.touched_assets.insert(asset.id.clone());
            this.content.assets.insert(asset.id.clone(), asset);
            Ok(())
        })
    }

    pub fn remove_asset(&mut self, id: &str) -> Result<(), Status> {
        self.write(|this| {
            if this.asset(id).is_none() {
                return Err(Status::error("MISSING_ASSET", id));
            }
            this.touched_assets.insert(id.into());
            this.content.assets.remove(id);
            Ok(())
        })
    }

    fn validate_parameter(&self, parameter: &Parameter) -> Result<(), Status> {
        if !valid_uuid(&parameter.id) || parameter.runtime_id.is_empty() {
            return Err(Status::error("INVALID_ID", &parameter.id));
        }
        if self
            .content
            .parameter_runtime_ids
            .get(&parameter.runtime_id)
            .is_some_and(|id| id != &parameter.id)
        {
            return Err(Status::error("DUPLICATE_RUNTIME_ID", &parameter.runtime_id));
        }
        validate_parameter_range(
            parameter.minimum,
            parameter.maximum,
            parameter.default_value,
        )
        .map_err(|error| Status::error("INVALID_PARAMETER", error.to_string()))?;
        if !(0..=9).contains(&parameter.decimal_places) {
            return Err(Status::error(
                "INVALID_PARAMETER",
                "decimal_places must be 0..9",
            ));
        }
        Ok(())
    }

    fn put_parameter(&mut self, parameter: Parameter) {
        let old = self.content.character_inputs.get(&parameter.id);
        if old.is_none_or(|old| old.runtime_id() != parameter.runtime_id) {
            let index = Arc::make_mut(&mut self.content.parameter_runtime_ids);
            if let Some(old) = old {
                index.remove(old.runtime_id());
            }
            index.insert(parameter.runtime_id.clone(), parameter.id.clone());
        }
        self.touched_parameters.insert(parameter.id.clone());
        self.content
            .character_inputs
            .insert(parameter.id.clone(), parameter.into());
    }

    pub fn create_parameter(&mut self, mut parameter: Parameter) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&parameter.id)?;
            if parameter.runtime_id.is_empty() {
                parameter.runtime_id = parameter.id.clone();
            }
            this.validate_parameter(&parameter)?;
            this.put_parameter(parameter);
            Ok(())
        })
    }

    pub fn replace_parameter(&mut self, parameter: Parameter) -> Result<(), Status> {
        self.write(|this| {
            if this.content.character_inputs.get(&parameter.id).is_none() {
                return Err(Status::error("MISSING_PARAMETER", &parameter.id));
            }
            this.validate_parameter(&parameter)?;
            this.put_parameter(parameter);
            Ok(())
        })
    }

    pub fn remove_parameter(&mut self, id: &str) -> Result<(), Status> {
        self.write(|this| {
            let old = this
                .content
                .character_inputs
                .get(id)
                .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?;
            Arc::make_mut(&mut this.content.parameter_runtime_ids).remove(old.runtime_id());
            this.touched_parameters.insert(id.into());
            this.content.character_inputs.remove(id);
            this.write_function_mix(PropertyHost::Parameter(id), None);
            Ok(())
        })
    }

    /// Net writes compare only touched records; validation checks the whole graph.
    /// No transaction, saved baseline or legacy Document is needed to freeze.
    pub fn freeze(self) -> Result<FrozenDocument, Status> {
        self.freeze_inner(FreezeMode::Edit)
    }

    fn freeze_inner(mut self, mode: FreezeMode<'_>) -> Result<FrozenDocument, Status> {
        #[cfg(feature = "bench-instrumentation")]
        crate::benchmark::count("core.freeze_candidate", 1);
        self.validate_candidate()?;
        let mut writes = WriteSet::default();
        if self.setup_touched && self.base.content.setup != self.content.setup {
            writes.setup = true;
        }
        writes.assets_order = self.content.assets.finish(
            &self.base.content.assets,
            std::mem::take(&mut self.touched_assets),
            RecordDomain::Asset,
            &mut writes.records,
        );
        writes.parameters_order = self.content.character_inputs.finish(
            &self.base.content.character_inputs,
            std::mem::take(&mut self.touched_parameters),
            RecordDomain::Parameter,
            &mut writes.records,
        );
        self.publish_mesh_functions()?;
        self.prepare_contribution_curves()?;
        self.finish_domains(&mut writes);
        self.content.publish_functions(&writes, &self.base);
        self.content.sync_function_inputs(&self.base, &mut writes)?;
        self.content.retain_unbound(&self.base, &writes);
        if !Arc::ptr_eq(
            &self.content.parameter_runtime_ids,
            &self.base.content.parameter_runtime_ids,
        ) && self.content.parameter_runtime_ids == self.base.content.parameter_runtime_ids
        {
            self.content.parameter_runtime_ids = self.base.content.parameter_runtime_ids.clone();
        }
        if !matches!(mode, FreezeMode::Preview(_)) {
            writes.estimated_bytes = cost::estimate(&self.base.content, &self.content, &writes);
        }
        // A validated setup edit changes local transforms, not solver definitions,
        // ports or bone membership. Frame-only mesh edits likewise preserve the
        // graph and its target layouts. Mixed batches still take the full path.
        let unchanged_functions = !writes.records.is_empty()
            && writes.roots.is_empty()
            && writes.orders.is_empty()
            && !writes.setup
            && !writes.assets_order
            && !writes.parameters_order
            && writes.records.iter().all(|w| {
                w.change == RecordChange::Replaced
                    && matches!(
                        (&self.validation, w.domain),
                        (
                            CandidateValidation::Validated(EvaluationReuse::RigSetup(_)),
                            RecordDomain::Bone
                        ) | (
                            CandidateValidation::Validated(EvaluationReuse::Base),
                            RecordDomain::Mesh
                        )
                    )
            });
        // Sliders and function steps hold immutable programs. Even a scoped timeline edit
        // can change a target directly or through another composite.
        let ordered_program_changed = !unchanged_functions
            && self
                .content
                .skeletal_constraints
                .shared_map()
                .values()
                .any(|c| {
                    if matches!(c.kind, crate::skeleton::ConstraintKind::Function { .. }) {
                        return writes.root_changed(RootDomain::Functions)
                            || writes.orders.contains(&RecordDomain::SkeletalConstraint)
                            || writes.records.iter().any(|w| {
                                matches!(
                                    w.domain,
                                    RecordDomain::Bone
                                        | RecordDomain::SkeletalConstraint
                                        | RecordDomain::Parameter
                                        | RecordDomain::Motion
                                        | RecordDomain::Skin
                                )
                            });
                    }
                    matches!(c.kind, crate::skeleton::ConstraintKind::Slider { .. })
                        && (writes.root_changed(RootDomain::Functions)
                            || writes.records.iter().any(|w| {
                                w.domain == RecordDomain::SkeletalConstraint
                                    || (w.domain == RecordDomain::Motion
                                        && (w.id == c.target
                                            || self
                                                .content
                                                .function_wiring
                                                .roots
                                                .contains_key(&c.target)))
                            }))
                });
        let scoped_motion = matches!(
            self.validation,
            CandidateValidation::Validated(EvaluationReuse::Base)
        ) && writes.only_motion_replacement();
        if ordered_program_changed {
            self.validation = CandidateValidation::Validated(EvaluationReuse::Rebuild);
        }
        let frame_changed = ordered_program_changed || self.frame_inputs_changed(&writes);
        writes.animation_inputs_changed = frame_changed || self.animation_inputs_changed(&writes);
        if writes.is_empty() {
            return Ok(FrozenDocument {
                state: self.base,
                writes,
            });
        }
        let mut state = {
            let content_id = ContentId::new();
            let scene_lock_layout_changed = self.scene_lock_layout_changed(&writes);
            let shared_layout_canvas = matches!(
                self.validation,
                CandidateValidation::Validated(
                    EvaluationReuse::Base | EvaluationReuse::DrawOrder(_)
                )
            ) && !self.canvas_labels_changed(&writes);
            let (share_layout, share_canvas, read_cache) = match self.validation {
                CandidateValidation::Validated(EvaluationReuse::Base) => {
                    (true, shared_layout_canvas, self.base.read_cache.clone())
                }
                CandidateValidation::Validated(EvaluationReuse::DrawOrder(prepared)) => (
                    true,
                    shared_layout_canvas,
                    Arc::new(self.base.read_cache.with_prepared_evaluation(prepared)),
                ),
                CandidateValidation::Validated(EvaluationReuse::RigSetup(prepared)) => (
                    false,
                    true,
                    Arc::new(self.base.read_cache.with_prepared_evaluation(prepared)),
                ),
                CandidateValidation::Validated(EvaluationReuse::Rebuild) => {
                    (false, false, Arc::default())
                }
                CandidateValidation::NeedsValidation => unreachable!("candidate was validated"),
            };
            DocumentState {
                scene_lock_layout_id: if scene_lock_layout_changed {
                    content_id
                } else {
                    self.base.scene_lock_layout_id
                },
                canvas_topology_id: if share_canvas {
                    self.base.canvas_topology_id
                } else {
                    content_id
                },
                read_cache,
                content_id,
                timeline_input_id: if writes.timeline_inputs_changed() {
                    content_id
                } else {
                    self.base.timeline_input_id
                },
                frame_input_id: if frame_changed {
                    content_id
                } else {
                    self.base.frame_input_id
                },
                evaluation_layout_id: if share_layout {
                    self.base.evaluation_layout_id
                } else {
                    content_id
                },
                content: Arc::new(self.content),
            }
        };
        if unchanged_functions {
            return Ok(FrozenDocument { state, writes });
        }
        // The first sample can introduce a track. Subsequent samples may use
        // that admitted graph, but all edits and net writes still use the
        // original gesture baseline. Never take a hint from another document.
        let private_edit = scoped_motion && {
            let hint = match mode {
                FreezeMode::Preview(Some(p))
                    if Arc::ptr_eq(&p.base, &self.base.content)
                        && p.writes.only_motion_replacement()
                        && p.writes.records() == writes.records() =>
                {
                    Some(&p.candidate)
                }
                _ => None,
            };
            let id = &writes.records()[0].id;
            state.update_private_timelines(&self.base.content, id)
                || hint.is_some_and(|content| state.update_private_timelines(content, id))
        };
        if !private_edit
            && (writes.root_changed(RootDomain::Functions) || !writes.records().is_empty())
        {
            state.check_deleted_callees(&self.base, &writes)?;
            if state.update_numeric_motion(&self.base, &writes).is_none() {
                state.prepare_functions()?;
            }
            // A motion key can feed a character call without changing the
            // wiring itself. Compare the compiled branches after numeric edits.
            if !frame_changed
                && writes
                    .records
                    .iter()
                    .any(|r| r.domain == RecordDomain::Motion)
                && !self.base.same_character_outputs(&state)
            {
                state.frame_input_id = state.content_id;
                writes.animation_inputs_changed = true;
            }
            // Loading restores the locks together with the graph. Edits and
            // their previews must respect locks at both endpoints.
            if !matches!(mode, FreezeMode::Load) {
                state.check_mesh_writes(&self.base, &writes, &self.edited_mesh_sources)?;
                state.check_function_writes(&self.base)?;
            }
        }
        if !private_edit {
            state.check_stage_names()?;
            state.check_expression_calls(&self.base, matches!(mode, FreezeMode::Load))?;
        }
        if ordered_program_changed {
            if scoped_motion && state.same_solver_definitions(&self.base) {
                state.read_cache = self.base.read_cache.clone();
                state.evaluation_layout_id = self.base.evaluation_layout_id;
                state.canvas_topology_id = self.base.canvas_topology_id;
            } else {
                state.prepared_rig().map_err(Clone::clone)?;
            }
        }
        Ok(FrozenDocument { state, writes })
    }

    // The canvas selection index also stores names, which the evaluator does not use.
    fn canvas_labels_changed(&self, writes: &WriteSet) -> bool {
        fn label<'a>(content: &'a Content, record: &RecordWrite) -> Option<&'a str> {
            let id = &record.id;
            Some(match record.domain {
                RecordDomain::Mesh => &content.meshes.get(id)?.name,
                RecordDomain::Part => &content.parts.get(id)?.name,
                RecordDomain::Transform => &content.transforms.get(id)?.name,
                RecordDomain::Offscreen => &content.offscreens.get(id)?.name,
                RecordDomain::Glue => &content.glues.get(id)?.name,
                RecordDomain::Bone => &content.bones.get(id)?.bone.name,
                _ => return None,
            })
        }
        writes
            .records()
            .iter()
            .any(|record| label(&self.base.content, record) != label(&self.content, record))
    }

    fn frame_inputs_changed(&self, writes: &WriteSet) -> bool {
        use RecordDomain::{Asset, Expression, Motion};
        writes.assets_order
            || writes.parameters_order
            || writes
                .orders
                .iter()
                .any(|domain| !matches!(domain, Expression | Motion))
            || writes.root_changed(RootDomain::Functions)
            || writes.root_changed(RootDomain::SkinSettings)
            || writes.root_changed(RootDomain::DrawOrderGroups)
            || writes.records.iter().any(|record| match record.domain {
                Expression => false,
                Motion => {
                    self.base
                        .motion(&record.id)
                        .and_then(|clip| clip.skeletal.as_ref())
                        != self
                            .motion(&record.id)
                            .and_then(|clip| clip.skeletal.as_ref())
                }
                RecordDomain::Bone => !self.bone_presentation_only(&record.id),
                Asset => {
                    self.base.asset(&record.id).map(|asset| &asset.content)
                        != self
                            .content
                            .assets
                            .get(&record.id)
                            .map(|asset| &asset.content)
                }
                _ => true,
            })
    }

    fn animation_inputs_changed(&self, writes: &WriteSet) -> bool {
        if writes.root_changed(RootDomain::Physics)
            || writes.root_changed(RootDomain::Pose)
            || (writes.root_changed(RootDomain::EditorState)
                && (self.content.editor_state.breath_preview_parameters
                    != self.base.editor_state().breath_preview_parameters
                    || self.content.editor_state.breath_preset
                        != self.base.editor_state().breath_preset
                    || self.content.editor_state.blink_timing
                        != self.base.editor_state().blink_timing))
            || (writes.root_changed(RootDomain::Model3Settings)
                && crate::document::MOTION_EFFECT_GROUPS.iter().any(|name| {
                    self.content
                        .model3_settings
                        .parameter_group_named(name)
                        .map(|group| &group.parameters)
                        != self
                            .base
                            .content
                            .model3_settings
                            .parameter_group_named(name)
                            .map(|group| &group.parameters)
                }))
            || writes.records.iter().any(|record| {
                matches!(
                    record.domain,
                    RecordDomain::Motion | RecordDomain::Expression
                ) && record.change != RecordChange::Created
            })
        {
            return true;
        }
        if !writes.root_changed(RootDomain::MotionGroups)
            && !writes.root_changed(RootDomain::MotionRoots)
        {
            return false;
        }
        fn registrations(content: &Content) -> impl Iterator<Item = &MotionRegistration> {
            content.motion_roots.iter().chain(
                content
                    .motion_groups
                    .iter()
                    .flat_map(|group| &group.entries),
            )
        }
        let current: HashMap<_, _> = registrations(&self.content)
            .map(|entry| (entry.id.as_str(), entry))
            .collect();
        registrations(&self.base.content).any(|old| {
            current.get(old.id.as_str()).is_some_and(|new| {
                old.clip_id != new.clip_id
                    || old.fade_in != new.fade_in
                    || old.fade_out != new.fade_out
                    || old.sound != new.sound
            })
        })
    }

    /// Normalize in place and validate a completed batch, retaining generated
    /// identities for subsequent commands and queries. Failure ends the builder.
    pub fn validate_candidate(&mut self) -> Result<(), Status> {
        if matches!(self.validation, CandidateValidation::Validated(_)) {
            return Ok(());
        }
        self.write(|this| {
            let mut reuse = if this.validate_metadata_payload()?
                || this.validate_motion_payload()?
                || this.validate_frame_payload()?
            {
                EvaluationReuse::Base
            } else if let Some(prepared) = this.prepare_mesh_draw_order_payload()? {
                EvaluationReuse::DrawOrder(prepared)
            } else if let Some(prepared) = this.prepare_rig_setup_payload()? {
                EvaluationReuse::RigSetup(prepared)
            } else {
                this.normalize_touched()?;
                this.validate_attachment_layouts()?;
                this.content.validate(&this.base.content)?;
                EvaluationReuse::Rebuild
            };
            if this.finish_scene_initializations()? {
                this.content.validate(&this.base.content)?;
                reuse = EvaluationReuse::Rebuild;
            }
            this.validation = CandidateValidation::Validated(reuse);
            Ok(())
        })
    }

    /// Keep the net writes paired with the preview until it is replaced or published.
    pub fn preview_with_writes(
        &self,
        previous: Option<&PreviewWrites>,
    ) -> Result<(DocumentState, PreviewWrites), Status> {
        let FrozenDocument { state, writes } =
            self.clone().freeze_inner(FreezeMode::Preview(previous))?;
        let pending = PreviewWrites {
            base: self.base.content.clone(),
            candidate: state.content.clone(),
            writes,
        };
        Ok((state, pending))
    }

    /// Validate a read-only candidate without consuming the working builder.
    /// Shared roots remain immutable; only touched normalization records detach.
    pub fn preview(&self) -> Result<DocumentState, Status> {
        Ok(self.clone().freeze_inner(FreezeMode::Preview(None))?.state)
    }
}

fn validate_asset(asset: &AssetRecord) -> Result<(), Status> {
    let valid = match &asset.content {
        AssetContent::Empty => true,
        AssetContent::Unresolved { source } => !source.is_empty() && !source.contains('\0'),
        AssetContent::Image { width, height, .. } => *width > 0 && *height > 0,
    };
    if !valid {
        return Err(Status::error("INVALID_ASSET", &asset.id));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod domain_tests;

pub use crate::model_validation::physics_projection::{
    DisabledPhysicsChannel, ExecutablePhysics, PhysicsDisabledReason, PhysicsGroupSlots,
    PhysicsProjection, PhysicsSlotMap,
};
pub use crate::model_validation::pose_projection::{
    DisabledPoseItem, PoseDisabledReason, PoseProjection,
};
impl DocumentState {
    pub fn pose_projection(&self) -> Result<Option<PoseProjection>, Status> {
        self.content.model().pose_projection()
    }
    pub fn physics_projection(&self) -> Result<Option<PhysicsProjection>, Status> {
        self.content.model().physics_projection()
    }
    pub fn motion_projection(&self, id: &str) -> Result<MotionProjection, Status> {
        self.content.model().motion_projection(id)
    }
    pub fn motion_track_disabled_reason(
        &self,
        target: &MotionTrackTarget,
    ) -> Option<MotionDisabledReason> {
        self.content.model().motion_track_disabled_reason(target)
    }
}

pub use crate::model_validation::physics_projection::PhysicsTargetProjection;

#[cfg(test)]
mod bone_display_tests;
#[cfg(test)]
mod motion_validation_tests;
