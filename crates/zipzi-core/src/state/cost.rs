//! Per-step estimates from touched records/roots only. Shared block identities
//! are deduplicated for this step, never registered in a lifetime accounting ledger.
//! Unchanged blocks at both endpoints cost zero; estimates are a soft policy input.
use super::*;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    mem::size_of,
};
#[derive(Default)]
struct Footprint {
    owned: usize,
    shared: HashMap<usize, usize>,
}
impl Footprint {
    fn add(&mut self, bytes: usize) {
        self.owned = self.owned.saturating_add(bytes);
    }
    fn shared<T: Retained>(&mut self, id: usize, value: &T) {
        if self.shared.contains_key(&id) {
            return;
        }
        let mut nested = Footprint::default();
        value.retained(&mut nested);
        self.shared.insert(
            id,
            size_of::<T>()
                .saturating_add(2 * size_of::<usize>())
                .saturating_add(nested.owned),
        );
        for (id, bytes) in nested.shared {
            self.shared.entry(id).or_insert(bytes);
        }
    }
}
trait Retained {
    const HEAP_FREE: bool = false;
    fn retained(&self, cost: &mut Footprint);
}
impl<T: Retained> Retained for Arc<T> {
    fn retained(&self, cost: &mut Footprint) {
        cost.shared(Arc::as_ptr(self) as usize, self.as_ref());
    }
}
impl<T: Retained> Retained for crate::SharedVec<T> {
    fn retained(&self, cost: &mut Footprint) {
        cost.shared(&**self as *const Vec<T> as usize, &**self);
    }
}
impl Retained for CharacterInput {
    fn retained(&self, cost: &mut Footprint) {
        // Budget the borrowed Parameter projection even if it is first read
        // after the history entry is recorded. Estimation must not populate it.
        for value in self.strings() {
            cost.add(value.capacity());
            cost.add(value.len());
        }
    }
}
impl Retained for String {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(self.capacity());
    }
}
impl<T: Retained> Retained for Vec<T> {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(self.capacity().saturating_mul(size_of::<T>()));
        if !T::HEAP_FREE {
            for value in self {
                value.retained(cost);
            }
        }
    }
}
impl<K: Retained> Retained for crate::skeleton::SkeletalKeyTrack<K> {
    fn retained(&self, cost: &mut Footprint) {
        self.id.retained(cost);
        self.keys.retained(cost);
    }
}
impl<T: Retained> Retained for Option<T> {
    fn retained(&self, cost: &mut Footprint) {
        if let Some(value) = self {
            value.retained(cost);
        }
    }
}
impl<T: Retained> Retained for HashMap<String, T> {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(self.capacity().saturating_mul(size_of::<(String, T)>() + 1));
        for (key, value) in self {
            key.retained(cost);
            value.retained(cost);
        }
    }
}
impl<K: Retained, T: Retained> Retained for BTreeMap<K, T> {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(
            self.len()
                .saturating_mul(11 * size_of::<(K, T)>() + 12 * size_of::<usize>() + 64),
        );
        for (key, value) in self {
            key.retained(cost);
            value.retained(cost);
        }
    }
}
impl Retained for Value {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::String(v) => v.retained(cost),
            Self::Array(v) => v.retained(cost),
            Self::Object(v) => {
                cost.add(v.len().saturating_mul(
                    11 * size_of::<(String, Value)>() + 12 * size_of::<usize>() + 64,
                ));
                for (k, v) in v {
                    k.retained(cost);
                    v.retained(cost);
                }
            }
            _ => {}
        }
    }
}
macro_rules! no_extra {($($ty:ty),*$(,)?)=>{$(impl Retained for $ty{const HEAP_FREE:bool=true;fn retained(&self,_:&mut Footprint){}})*};}
no_extra!(
    crate::function::MixMode,
    usize,
    crate::skeleton::MeshVertexOffset,
    crate::skeleton::MeshInfluenceOffset,
    f32,
    f64,
    bool,
    i32,
    u32,
    u8,
    [u32; 3],
    [f64; 6],
    Vec2,
    crate::skeleton::ConstraintChannel,
    crate::skeleton::TransformMapping,
    OffscreenKeyform,
    MotionPoint,
    ObjectEditorState,
    CursorPreviewBinding,
    crate::WarpBezierNode,
    crate::MeshConstraint
);
macro_rules! fields {($($ty:ty=>[$($($field:ident).+),*$(,)?];)*)=>{$(impl Retained for $ty{fn retained(&self,cost:&mut Footprint){$(self.$($field).+.retained(cost);)*}})*};}
impl Retained for MotionMetadata {
    fn retained(&self, cost: &mut Footprint) {
        self.opaque_fields().retained(cost);
        if let Some(payload) = self.decoded_source_range_payload() {
            payload.retained(cost);
        }
    }
}
impl Retained for ConversionElement {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Axis(id) | Self::Sample(id) => id.retained(cost),
            Self::Keyform(ids) | Self::OffscreenMapping(ids) => ids.retained(cost),
            Self::Object | Self::Base | Self::ParameterRange | Self::OffscreenSlot(_) => {}
        }
    }
}
impl Retained for GridGuarantee {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::InterpolantPreserved { parameter_id, .. }
            | Self::DimensionRemoved { parameter_id, .. }
            | Self::SamplesRemoved { parameter_id, .. } => parameter_id.retained(cost),
            Self::BaseShape | Self::PreservedOnDomain | Self::ParameterPlacementChanged => {}
        }
    }
}
impl Retained for (ConversionAddress, f32) {
    fn retained(&self, cost: &mut Footprint) {
        self.0.retained(cost);
    }
}
impl SceneOutcome {
    /// Memory retained by a native job result, including its conversion report.
    pub fn retained_result_bytes(&self) -> usize {
        let mut cost = Footprint::default();
        cost.add(size_of::<Self>() + 2 * size_of::<usize>());
        self.retained(&mut cost);
        cost.owned
    }
}
fields! {

    SceneOutcome => [affected, copied_ids, effects, conversion];
    OrganizationEffects => [external_drawing_members];
    ConversionOutcome => [report];
    ConversionReport => [preserved, rewritten, generated, deleted, remapped, affected, domain,
        result_domain, reconstructed, grid_guarantee, reparent_guarantee, parameter_range, guarantee, losses];
    ConversionAddress => [owner, element];
    ConversionLocation => [parameter_id, parent_id];
    ConversionRemapping => [address, before, after];
    ConversionOwnerDomain => [owner, interval];
    ConversionDomain => [parameter_id];
    ConversionReconstruction => [destination, sources];
    ReparentGuarantee => [context];
    ReparentContext => [parameter_values, parameter_domain];
    ParameterRangeConversion => [parameter_id];

    crate::skeleton::BoneDisplay => [icon];
    crate::skeleton::SkinRecord => [skin,bones,constraints];
    crate::skeleton::BoneRecord => [bone,part_id,display];
    crate::skeleton::Skeleton => [bone_display,bones,slots,skins,default_skin_id,setup_skins,skin_required,skin_bones,constraints,skin_constraints];
    crate::skeleton::SkeletalRecords => [bones,slots,skins,skeletal_constraints,skin_settings];
    crate::skeleton::SkinSettings => [default_skin_id,setup_skins];
    crate::skeleton::ControlShape=>[vertex_ids,vertices,kind,skinning];
    crate::skeleton::RigConstraint=>[id,name,target,bones,kind,setup,globals];
    crate::skeleton::SequenceFrame => [asset,uvs,positions];
    crate::skeleton::AttachmentSequence => [frames];
    crate::skeleton::SkeletalChannels => [warps,source_deforms,physics_resets,scalars,attachments,draw_order,deforms,sequences];
    crate::skeleton::SkeletalMotion => [binding_name,channels];
    crate::skeleton::BoundChannel => [id,initial_key_id,target,curve];

    crate::skeleton::NumericCurve => [segments];
    crate::skeleton::AttachmentTrack => [id,slot,keys];
    crate::skeleton::AttachmentKey => [id,placeholder_id];
    crate::skeleton::SkeletalEventPayload => [string, audio];
    crate::skeleton::DrawOrderKey => [id, values, mesh_values];
    crate::skeleton::WarpKey => [id, offsets, bezier];
    crate::skeleton::DeformKey => [id, values, interpolation, vertex_offsets, influence_offsets];
    crate::skeleton::MeshSkinning => [reference, vertices];
    crate::skeleton::MeshSkinVertex => [influences];
    crate::skeleton::MeshSkinInfluence => [bind];
    crate::skeleton::SequenceKey => [id];
    crate::skeleton::PhysicsResetKey => [id];
    crate::skeleton::Bone => [id, runtime_id,name, parent_id, surface_anchor];
    crate::skeleton::SurfaceAnchor => [transform_id];
    crate::skeleton::Slot => [members, id, name, bone_id, placeholders, setup_placeholder_id];
    crate::skeleton::Placeholder => [id, name];
    crate::skeleton::Skin => [id, name, entries];
    crate::skeleton::SkinEntry => [slot_id, placeholder_id, target_id];
    crate::skeleton::WeightedVertex => [influences];
    crate::skeleton::BoneInfluence => [bone_id];
    MotionKey => [id];
    Part => [id, runtime_id, name, parent_id];
    Parameter => [id, runtime_id, name];
    CdiParameterGroup => [id, runtime_id, name, parent_id, extensions];
    CdiCombinedSet => [id, members];
    CdiNamespaceIds => [parameters, parts, groups];
    DisplayInfo => [
        parameters,
        parameter_groups,
        parts,
        combined_parameters,
        extensions,
        opaque_source_ids,
    ];
    ExpressionEntry => [id, target, extensions];
    pose_source::PoseSource => [binding,file_type,extensions,opaque_source_ids,opaque_source_content_hash,groups];
    pose_source::PoseCall => [call,name,definition,applications];
    crate::function::PoseGroupDef => [entries];
    crate::function::RigSolverDef => [solver];
    crate::function::RigBinding => [target,bones,setup,globals];
    constraint_source::ConstraintUse => [binding,name,definition,application];
    crate::function::PosePort => [id,extensions];
    crate::function::PhysicsRig => [inputs,nodes,normalization.extensions];
    crate::function::PhysicsPort => [id,extensions];
    crate::function::StageBinding => [owner,instance_id];
    expression_source::ExpressionSource => [binding,registration,calls,scene];
    expression_source::Registration => [name,file_type,extensions,opaque_source_ids,opaque_source_content_hash];
    expression_source::Contribution => [call,value,application,extensions];
    zipzi_contract::document::ExpressionAsset => [id,name,file_type,entries,extensions,opaque_source_ids,opaque_source_content_hash];
    ExpressionAsset => [
        id,
        name,
        file_type,
        entries,
        source_scene,
        extensions,
        opaque_source_ids,
        opaque_source_content_hash,
    ];
    MotionTrack => [id, target, initial, segments, extensions];
    MotionEvent => [id, value, extensions, skeletal];
    crate::function::Input => [id, name];
    crate::function::Curve => [input_id,output_id,initial,segments];
    TrackUse => [call,application,definition,key_aliases,extensions];
    MotionTracks => [uses];

    MotionSource => [
        id, function_id, time, name, track_order, tracks, event_stream, extensions, meta_extensions,
        opaque_source_ids, opaque_source_content_hash, skeletal_binding,
    ];
    MotionClipView => [
        id,
        name,
        track_order,
        execution_order,
        tracks,
        events,
        extensions,
        meta_extensions,
        opaque_source_ids,
        opaque_source_content_hash,
        skeletal,
    ];
    MotionRegistration => [id, clip_id, sound, extensions];
    MotionGroup => [id, name, entries];
    PoseGroup => [id, name, entries];
    PoseLink => [id, target];
    PoseEntry => [id, part, links, extensions];
    PoseAsset => [id, file_type, groups, extensions, opaque_source_ids, opaque_source_content_hash];
    physics_source::PhysicsSource => [binding,meta.extensions,meta.forces.extensions,meta.dictionary,extensions,opaque_source_ids,opaque_source_content_hash,groups];
    physics_source::PhysicsCall => [call,rig,owner,node_ids,drivers,applications,external_id,extensions];
    PhysicsAsset => [id, data, opaque_source_ids, opaque_source_content_hash];
    crate::document::PhysicsDefinition => [
        settings,
        extensions,
        meta.extensions,
        meta.forces.extensions,
        meta.dictionary,
    ];
    crate::physics::PhysicsDictionaryEntry => [id, name, extensions];
    crate::document::PhysicsSetting => [
        id,
        external_id,
        inputs,
        outputs,
        vertices,
        normalization.extensions,
        extensions,
    ];
    crate::document::PhysicsInput => [id, source, reference_extensions, extensions];
    crate::document::PhysicsOutput => [id, destination, reference_extensions, node_id, extensions];
    crate::document::PhysicsNode => [id, extensions];
    ModelParameterGroup => [id, name, parameters, extensions];
    ModelHitArea => [id, name, mesh, extensions];
    effect_source::ModelSettingsSource => [registration,effects];
    effect_source::Effect => [binding,applications];
    Model3Settings => [
        groups,
        layout,
        hit_areas,
        user_data,
        extensions,
        source_runtime_ids,
        source_content,
        motion_sync,
    ];
    BindingAxis => [id, samples, parameter_id, keys];
    MeshBinding => [id, mesh_id, axes, columns];
    RotationKeyform => [samples, keys];
    PartKeyform => [samples, keys];
    BoneKeyform => [samples, keys];
    SceneBinding => [id, axes, track];
    DrawOrderGroup => [owner, items];
    BlendShapeKeyTable => [samples, base_sample_id, id, parameter_id, keys];
    BlendShapeConstraint => [samples, id, parameter_id, keys, weights];
    DeltaMeshKeyform => [sample_id, positions];
    DeltaWarpKeyform => [sample_id, points];
    BlendShapeBinding => [id, target_id, key_table_id, constraint_ids, keyforms];
    GlueBinding => [axes, keyforms];
    GlueVertexPair => [id];
    Glue => [id, runtime_id, name, mesh_a_id, mesh_b_id, pairs, binding];
    Offscreen => [id, runtime_id, name, part_id, masks, part_keyform_indices, keyforms];
    crate::BindingSample => [id];
    crate::ConstraintSample => [id];
    GlueKeyform => [samples];
    DeltaRotationKeyform => [sample_id];
    DeltaPartKeyform => [sample_id];
    DeltaGlueKeyform => [sample_id];
    DeltaOffscreenKeyform => [sample_id];

 AssetRecord=>[id,name,content];
 interactive_source::CursorUse=>[application];
 interactive_source::InteractiveSource=>[preferences,breath,cursor];
 EditorState=>[objects,rotation_bone_lengths,rotation_bone_reference_scales,rotation_bone_angle_offsets,cursor_preview_bindings,breath_preview_parameters];
 HierarchyOrder=>[organization,deformation,skeleton,glues,mesh_bone_owners];
 Mesh=>[id,name,texture_asset_id,sequence,vertex_ids,base_positions,uvs,triangles,meshing,skinning,runtime_id,part_id,parent_id,masks];
 crate::MeshMeshing=>[boundary,constraints];
 Transform=>[id,runtime_id,name,part_id,parent_id,data,original_shape,warp_skinning];
 crate::WarpSkinning=>[setup,binding];
 crate::WarpTransform=>[points,bezier];
 crate::WarpBezier=>[nodes];
 crate::function::WarpShape=>[positions,bezier];
 crate::DeformerOriginal=>[capture_error,snapshot];
 crate::DeformerOriginalSnapshot=>[shape];
 WarpKeyform=>[samples,keys,positions,bezier];
 PackageAttachment=>[id,path,bytes];
 OwnedDocument=>[
     id, assets, parameters, parts, transforms, meshes, bindings, scene_bindings,
     blend_key_tables, blend_constraints, blend_bindings, glues, offscreens,
     skeletal, expressions, motions, draw_order_groups, display_info, hierarchy_order,
     editor_state, motion_groups, motion_roots, pose, physics, missing_attachments,
     model3_settings, package_attachments,
 ];
}

impl Retained for constraint_source::ConstraintSource {
    fn retained(&self, c: &mut Footprint) {
        match self {
            Self::Solver(v) => v.retained(c),
            Self::Host(v) => v.retained(c),
        }
    }
}
impl Retained for crate::skeleton::ConstraintKind {
    fn retained(&self, c: &mut Footprint) {
        if let Self::Transform { mappings, .. } = self {
            mappings.retained(c);
        }
    }
}
fields! {
    crate::function::FunctionGraph => [functions, instances];
    crate::function::Instance => [mix_modes, function_id, drivers, applications];
    function_data::FunctionData => [
        function_graph, catalog, character_instance, motion_instances, motion_properties,
        expressions, glues, offscreens
    ];
    function_data::Expression => [fields, source_instance];
    function_data::MotionProperties => [
        name, track_order, track_properties, skeletal_binding, extensions, meta_extensions,
        opaque_source_ids, opaque_source_content_hash
    ];
    function_data::TrackProperties => [key_aliases, extensions];
    function_data::StaticGlue => [id, runtime_id, name, mesh_a_id, mesh_b_id, pairs];
    function_data::StaticOffscreen => [id, runtime_id, name, masks];
}

impl OwnedDocument {
    /// Approximate storage of the decoded records, including shared payloads once.
    /// Native function data and stages live outside the scene until freeze.
    pub fn estimated_bytes(
        &self,
        functions: Option<&(FunctionData, crate::function::FunctionGraph)>,
    ) -> usize {
        let mut cost = Footprint::default();
        self.retained(&mut cost);
        if let Some((data, stages)) = functions {
            cost.add(size_of::<FunctionData>() + size_of::<crate::function::FunctionGraph>());
            data.retained(&mut cost);
            stages.retained(&mut cost);
        }
        cost.shared.values().fold(
            cost.owned.saturating_add(size_of::<Self>()),
            |total, bytes| total.saturating_add(*bytes),
        )
    }
}
impl<T: Retained> Retained for ReferenceEntry<T> {
    fn retained(&self, cost: &mut Footprint) {
        self.id.retained(cost);
        self.target.retained(cost);
    }
}
impl Retained for crate::SceneReference {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(self.capacity());
    }
}
impl Retained for crate::SpaceParentId {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Transform(id) | Self::Bone(id) => id.retained(cost),
        }
    }
}
impl Retained for crate::TransformId {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(self.capacity());
    }
}
impl Retained for crate::PartId {
    fn retained(&self, cost: &mut Footprint) {
        cost.add(self.capacity());
    }
}
impl Retained for AssetContent {
    fn retained(&self, cost: &mut Footprint) {
        if let Self::Unresolved { source } = self {
            source.retained(cost);
        }
    }
}
impl Retained for TransformData {
    fn retained(&self, cost: &mut Footprint) {
        if let Self::Warp(w) = self {
            w.retained(cost);
        }
    }
}
impl Retained for crate::DeformerOriginalShape {
    fn retained(&self, cost: &mut Footprint) {
        if let Self::Warp { warp, .. } = self {
            warp.retained(cost);
        }
    }
}
impl Retained for MotionSegment {
    fn retained(&self, cost: &mut Footprint) {
        self.end().retained(cost);
        if let crate::document::MotionCurve::Sampled { interior, .. } = &self.curve {
            interior.retained(cost);
        }
    }
}
impl Retained for SceneTrack {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Warp {
                target_id,
                keyforms,
            } => {
                target_id.retained(cost);
                keyforms.retained(cost);
            }
            Self::Rotation {
                target_id,
                keyforms,
            } => {
                target_id.retained(cost);
                keyforms.retained(cost);
            }
            Self::Part {
                target_id,
                keyforms,
            } => {
                target_id.retained(cost);
                keyforms.retained(cost);
            }
            Self::Bone {
                target_id,
                keyforms,
            } => {
                target_id.retained(cost);
                keyforms.retained(cost);
            }
        }
    }
}
impl Retained for DeltaKeyforms {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Mesh(v) => v.retained(cost),
            Self::Warp(v) => v.retained(cost),
            Self::Rotation(v) => v.retained(cost),
            Self::Part(v) => v.retained(cost),
            Self::Glue(v) => v.retained(cost),
            Self::Offscreen(v) => v.retained(cost),
        }
    }
}
impl Retained for CdiParameterEntry {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Resolved {
                parameter_id,
                group_id,
                extensions,
            } => {
                parameter_id.retained(cost);
                group_id.retained(cost);
                extensions.retained(cost);
            }
            Self::Unresolved {
                runtime_id,
                name,
                group_id,
                extensions,
            } => {
                runtime_id.retained(cost);
                name.retained(cost);
                group_id.retained(cost);
                extensions.retained(cost);
            }
        }
    }
}
impl Retained for CdiPartEntry {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Resolved {
                part_id,
                extensions,
            } => {
                part_id.retained(cost);
                extensions.retained(cost);
            }
            Self::Unresolved {
                runtime_id,
                name,
                extensions,
            } => {
                runtime_id.retained(cost);
                name.retained(cost);
                extensions.retained(cost);
            }
        }
    }
}
impl Retained for CdiParameterRef {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Unspecified => {}
            Self::Resolved { parameter_id } => {
                parameter_id.retained(cost);
            }
            Self::Unresolved { runtime_id } => {
                runtime_id.retained(cost);
            }
        }
    }
}
impl Retained for ExpressionTarget {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Unspecified => {}
            Self::Resolved { parameter_id } => {
                parameter_id.retained(cost);
            }
            Self::Unresolved { runtime_id } => {
                runtime_id.retained(cost);
            }
        }
    }
}
impl Retained for MeshSamples {
    fn retained(&self, cost: &mut Footprint) {
        self.positions.retained(cost);
        self.order.retained(cost);
        for v in &self.components {
            v.retained(cost)
        }
    }
}
impl Retained for MotionTrackTarget {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Unspecified => {}
            Self::Model { runtime_id } => {
                runtime_id.retained(cost);
            }
            Self::Unresolved {
                category,
                runtime_id,
            } => {
                category.retained(cost);
                runtime_id.retained(cost);
            }
            Self::Property { key } => {
                if let Some(id) = key.object() {
                    cost.add(id.len())
                }
            }
        }
    }
}
impl Retained for PosePartRef {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Unspecified => {}
            Self::Resolved { part_id } => {
                part_id.retained(cost);
            }
            Self::Unresolved { runtime_id } => {
                runtime_id.retained(cost);
            }
        }
    }
}
impl Retained for ModelTargetRef {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Unspecified => {}
            Self::Resolved { object_id } => {
                object_id.retained(cost);
            }
            Self::Unresolved { runtime_id } => {
                runtime_id.retained(cost);
            }
        }
    }
}
impl Retained for AttachmentRef {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Resolved { attachment_id } => {
                attachment_id.retained(cost);
            }
            Self::Unresolved { path } => {
                path.retained(cost);
            }
        }
    }
}
impl Retained for PhysicsTarget {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Unspecified => {}
            Self::Resolved { parameter_id } => {
                parameter_id.retained(cost);
            }
            Self::Unresolved { runtime_id } => {
                runtime_id.retained(cost);
            }
        }
    }
}
fn records<T: Retained, Cache: Default>(
    records: &Records<T, Cache>,
    ids: &[&str],
    cost: &mut Footprint,
) {
    for id in ids {
        if let Some(value) = records.shared_map().get(*id) {
            value.retained(cost);
        }
    }
    // COW directory metadata includes all copied keys, but never traverses unrelated payloads.
    cost.add(
        records
            .shared_map()
            .capacity()
            .saturating_mul(size_of::<(String, Arc<T>)>() + 1),
    );
    for id in records.shared_map().keys() {
        cost.add(id.capacity());
    }
}
pub(super) fn estimate(base: &Content, after: &Content, writes: &WriteSet) -> usize {
    if writes.is_empty() {
        return 0;
    }
    let mut before = Footprint::default();
    let mut next = Footprint::default();
    let mut by_domain: BTreeMap<RecordDomain, Vec<&str>> = BTreeMap::new();
    for write in &writes.records {
        by_domain.entry(write.domain).or_default().push(&write.id);
    }
    // An order-only edit has no record writes. Assets and parameters keep
    // their order flags separately in WriteSet.
    for domain in writes
        .orders
        .iter()
        .copied()
        .chain([RecordDomain::Asset, RecordDomain::Parameter])
    {
        if writes.order_changed(domain) {
            by_domain.entry(domain).or_default();
        }
    }

    for (domain, ids) in by_domain {
        macro_rules! charge_collection {
            ($field:ident) => {{
                if !ids.is_empty() {
                    records(&base.$field, &ids, &mut before);
                    records(&after.$field, &ids, &mut next);
                }
                if writes.order_changed(domain) {
                    base.$field.order_vec().retained(&mut before);
                    after.$field.order_vec().retained(&mut next);
                }
            }};
        }
        records::with_record_field!(domain, charge_collection);
    }

    for root in &writes.roots {
        macro_rules! charge_root {
            ($field:ident) => {{
                base.$field.retained(&mut before);
                after.$field.retained(&mut next);
            }};
        }
        match root {
            RootDomain::Functions => charge_root!(function_wiring),
            RootDomain::SkinSettings => charge_root!(skin_settings),
            RootDomain::DisplayInfo => charge_root!(display_info),
            RootDomain::HierarchyOrder => charge_root!(hierarchy_order),
            RootDomain::EditorState => charge_root!(editor_state),
            RootDomain::MotionGroups => charge_root!(motion_groups),
            RootDomain::MotionRoots => charge_root!(motion_roots),
            RootDomain::Pose => charge_root!(pose),
            RootDomain::Physics => charge_root!(physics),
            RootDomain::MissingAttachments => charge_root!(missing_attachments),
            RootDomain::Model3Settings => charge_root!(model3_settings),
            RootDomain::PackageAttachments => charge_root!(package_attachments),
            // The drawing-enabled flag is inline in Content.
            RootDomain::DrawOrderGroups => {}
        }
    }
    if !matches!((&base.program,&after.program),(Some(a),Some(b)) if Arc::ptr_eq(a,b)) {
        for (side, cost) in [(base, &mut before), (after, &mut next)] {
            if let Some(program) = &side.program {
                for curve in program.compiled_curves() {
                    cost.shared
                        .entry(Arc::as_ptr(curve) as usize)
                        .or_insert_with(|| {
                            size_of_val(curve.as_ref())
                                + 2 * size_of::<usize>()
                                + curve.retained_bytes()
                        });
                }
            }
        }
    }
    if !Arc::ptr_eq(&base.function_library, &after.function_library) {
        // The map is copied on a library change. Count its storage at both
        // endpoints, visiting payloads only for definitions that changed.
        for (side, other, cost) in [(base, after, &mut before), (after, base, &mut next)] {
            let library = &side.function_library;
            cost.add(size_of_val(library.as_ref()) + 2 * size_of::<usize>());
            cost.add(library.len().saturating_mul(
                size_of::<(String, Arc<crate::function::FunctionDef>)>() + 2 * size_of::<usize>(),
            ));
            for (id, def) in library.iter() {
                id.retained(cost);
                if !other
                    .function_library
                    .get(id)
                    .is_some_and(|old| Arc::ptr_eq(old, def))
                {
                    def.retained(cost);
                }
            }
        }
    }
    if !Arc::ptr_eq(&base.parameter_runtime_ids, &after.parameter_runtime_ids) {
        base.parameter_runtime_ids.retained(&mut before);
        after.parameter_runtime_ids.retained(&mut next);
    }
    let mut bytes = (2 * size_of::<Content>())
        .saturating_add(before.owned)
        .saturating_add(next.owned);
    for (id, cost) in &before.shared {
        if !next.shared.contains_key(id) {
            bytes = bytes.saturating_add(*cost);
        }
    }
    for (id, cost) in &next.shared {
        if !before.shared.contains_key(id) {
            bytes = bytes.saturating_add(*cost);
        }
    }
    for write in &writes.records {
        bytes = bytes
            .saturating_add(size_of::<RecordWrite>())
            .saturating_add(write.id.capacity());
    }
    bytes
}

/// Operation-local scene input payload. Immutable unselected records are excluded.
pub(crate) fn scene_payload(
    model: &crate::model_validation::Model<'_>,
    ids: &std::collections::HashSet<String>,
) -> usize {
    let mut cost = Footprint::default();
    macro_rules! add {
        ($values:expr) => {
            for value in $values {
                cost.add(size_of_val(value));
                value.retained(&mut cost);
            }
        };
    }
    use std::mem::size_of_val;
    add!(model
        .content
        .character_inputs
        .values()
        .filter(|v| ids.contains(v.id()))
        .map(CharacterInput::parameter));
    add!(model.content.parts.values().filter(|v| ids.contains(&v.id)));
    add!(model
        .content
        .meshes
        .values()
        .filter(|v| ids.contains(&v.id)));
    add!(model
        .content
        .transforms
        .values()
        .filter(|v| ids.contains(&v.id)));
    add!(model
        .content
        .bindings
        .values()
        .filter(|v| ids.contains(&v.id) || ids.contains(&v.mesh_id)));
    add!(model
        .content
        .scene_bindings
        .values()
        .filter(|v| ids.contains(&v.id) || ids.contains(v.target_id())));
    add!(model
        .content
        .blend_bindings
        .values()
        .filter(|v| ids.contains(&v.id) || ids.contains(&v.target_id)));
    add!(model.content.glues.values().filter(|v| ids.contains(&v.id)
        || ids.contains(v.mesh_a_id.as_str())
        || ids.contains(v.mesh_b_id.as_str())));
    add!(model
        .content
        .offscreens
        .values()
        .filter(|v| ids.contains(&v.id) || ids.contains(&v.part_id)));
    cost.shared
        .values()
        .fold(cost.owned, |n, bytes| n.saturating_add(*bytes))
}

/// Only records and metadata that dependency deletion can rewrite are charged.
pub(super) fn deletion_payload(
    model: &crate::model_validation::Model<'_>,
    report: &DeletionReport,
) -> usize {
    let ids: std::collections::HashSet<_> = report
        .removed
        .iter()
        .map(|r| r.object.id.clone())
        .chain(report.rewritten.iter().map(|r| r.owner.id.clone()))
        .collect();
    let mut cost = Footprint::default();
    cost.add(scene_payload(model, &ids));
    macro_rules! add {
        ($values:expr) => {
            for value in $values {
                cost.add(std::mem::size_of_val(value));
                value.retained(&mut cost);
            }
        };
    }
    if let Some(rig) = model.content.rig {
        add!(rig.skins.iter().filter(|s| ids.contains(&s.id)));
        add!(rig.members().filter(|m| ids.contains(m.target_id())));
    }
    add!(model
        .content
        .blend_key_tables
        .values()
        .filter(|v| ids.contains(&v.id)));
    add!(model
        .content
        .blend_constraints
        .values()
        .filter(|v| ids.contains(&v.id)));
    let motion_keys: std::collections::HashSet<_> = report
        .requested
        .iter()
        .filter(|root| root.kind == DeletionKind::MotionKey)
        .map(|root| root.id.as_str())
        .collect();
    for clip in model.content.motions.values() {
        if ids.contains(&clip.id) {
            continue;
        }
        let rewrites_keys = |track: &MotionTrack| {
            !motion_keys.is_empty()
                && !ids.contains(&track.id)
                && track
                    .keys()
                    .any(|key| motion_keys.contains(key.id.as_str()))
        };
        if !clip
            .tracks
            .iter()
            .any(|track| ids.contains(&track.id) || rewrites_keys(track))
            && !clip.events.iter().any(|event| ids.contains(&event.id))
        {
            continue;
        }
        // Removing a track clones the clip's track list. Segment buffers
        // remain shared except when keys of a retained track are rewritten.
        cost.add(size_of::<MotionClipView>());
        clip.id.retained(&mut cost);
        clip.name.retained(&mut cost);
        clip.track_order.retained(&mut cost);
        clip.execution_order.retained(&mut cost);
        clip.events.retained(&mut cost);
        clip.extensions.retained(&mut cost);
        clip.meta_extensions.retained(&mut cost);
        clip.opaque_source_ids.retained(&mut cost);
        clip.opaque_source_content_hash.retained(&mut cost);
        cost.add(size_of::<Vec<MotionTrack>>() + 2 * size_of::<usize>());
        cost.add(
            clip.tracks
                .capacity()
                .saturating_mul(size_of::<MotionTrack>()),
        );
        for track in &clip.tracks {
            track.id.retained(&mut cost);
            track.target.retained(&mut cost);
            track.initial.retained(&mut cost);
            track.extensions.retained(&mut cost);
            if rewrites_keys(track) {
                track.segments.retained(&mut cost);
            }
        }
    }
    add!(model.content.expressions.values().filter(|v| {
        ids.contains(&v.id)
            || v.entries.iter().any(|e| ids.contains(&e.id))
            || report
                .removed
                .iter()
                .any(|r| r.object.owner_id.as_deref() == Some(&v.id))
    }));
    if let Some(pose) = model
        .pose()
        .filter(|v| v.entity_ids().any(|id| ids.contains(id)))
    {
        pose.retained(&mut cost);
    }
    if let Some(physics) = model
        .physics()
        .filter(|v| v.entity_ids().any(|id| ids.contains(id)))
    {
        physics.retained(&mut cost);
    }
    // These small ordered roots are reconstructed together by the business patch.
    model.display_info().retained(&mut cost);
    model.model3_settings().retained(&mut cost);
    model.editor_state().retained(&mut cost);
    model.content.motion_groups.retained(&mut cost);
    model.content.motion_roots.retained(&mut cost);
    model.content.package_attachments.retained(&mut cost);
    cost.shared
        .values()
        .fold(cost.owned, |n, b| n.saturating_add(*b))
}

pub(super) fn metadata_copy_bytes(doc: &DocumentState) -> usize {
    let mut cost = Footprint::default();
    doc.display_info().retained(&mut cost);
    doc.model3_settings().retained(&mut cost);
    cost.shared
        .values()
        .fold(cost.owned, |n, b| n.saturating_add(*b))
}

pub(super) fn simulation_copy_bytes(doc: &DocumentState, physics: bool) -> usize {
    let mut cost = Footprint::default();
    // Both replacement APIs validate and publish a single asset.
    if physics {
        doc.physics().retained(&mut cost);
    } else {
        doc.pose().retained(&mut cost);
    }
    cost.shared
        .values()
        .fold(cost.owned, |n, b| n.saturating_add(*b))
}

pub(super) fn library_copy_bytes(
    doc: &DocumentState,
    selected: &std::collections::HashSet<&str>,
) -> usize {
    let mut cost = Footprint::default();
    for id in selected {
        if let Some(clip) = doc.motion(id) {
            clip.retained(&mut cost);
        }
    }
    for group in doc.motion_groups() {
        if selected.contains(group.id.as_str()) {
            group.retained(&mut cost);
        } else {
            for entry in &group.entries {
                if selected.contains(entry.id.as_str()) {
                    entry.retained(&mut cost);
                }
            }
        }
    }
    for entry in doc.motion_roots() {
        if selected.contains(entry.id.as_str()) {
            entry.retained(&mut cost);
        }
    }
    for asset in doc.content.expressions.ordered() {
        if selected.contains(asset.id.as_str()) {
            asset.retained(&mut cost);
        } else {
            for entry in &asset.entries {
                if selected.contains(entry.id.as_str()) {
                    entry.retained(&mut cost);
                }
            }
        }
    }
    cost.shared
        .values()
        .fold(cost.owned, |n, b| n.saturating_add(*b))
}

pub(crate) fn expression_entries_bytes(entries: &Vec<ExpressionEntry>) -> usize {
    let mut cost = Footprint::default();
    entries.retained(&mut cost);
    cost.shared
        .values()
        .fold(cost.owned, |n, b| n.saturating_add(*b))
}

impl Retained for crate::skeleton::SlotMember {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Mesh {
                mesh_id,
                name,
                timeline_source,
                ..
            } => {
                mesh_id.retained(cost);
                name.retained(cost);
                timeline_source.retained(cost);
            }
            Self::Control { id, name, shape } => {
                id.retained(cost);
                name.retained(cost);
                shape.retained(cost);
            }
        }
    }
}
impl Retained for crate::skeleton::ControlKind {
    fn retained(&self, c: &mut Footprint) {
        if let Self::Path { lengths, .. } = self {
            lengths.retained(c);
        }
    }
}

// Frozen functions own the source payload and may later materialize one
// read-only domain view. Account for that view without forcing its creation.
impl<T> Retained for FunctionRecord<T>
where
    T: FunctionPayload + Retained,
    T::Source: Retained,
{
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Domain(record) => record.retained(cost),
            Self::Published { source, .. } => {
                source.retained(cost);
                let mut projection = Footprint::default();
                source.as_ref().retained(&mut projection);
                cost.add(size_of::<T>());
                cost.add(projection.owned);
            }
        }
    }
}

fields! {
    function_data::FunctionWiring => [roots,catalog,mix_modes];
    function_data::RootWiring => [projected,calls,outputs,applications];
    function_data::FunctionTemplate => [name,output_names,applications];
    crate::function::Composite => [inputs, calls, outputs];
    crate::function::Export => [id, call_id, output_id];
    crate::function::Call => [id, function_id, arguments, weights];
    crate::function::WeightLinks => [table, constraints];
    crate::function::SampleWeights => [input_id, output_id, samples, base_sample_id];
    crate::function::WeightConstraint => [input_id, output_id, samples];
    crate::function::DeltaGrid => [output_id, rows];
    crate::function::Application => [id, output_id, target, weight];

    glue_functions::GlueSource => [id, runtime_id, name, mesh_a_id, mesh_b_id, pairs, function];
    MeshFunction => [call,application,definition,ports];
    crate::function::SampleTable => [axes,outputs];
    crate::function::ScalarCell => [samples];
    crate::function::GridAxis => [id, samples];
    crate::function::MappedAppearance => [output_id, part_keyform_indices, keyforms];
    shape_functions::OffscreenSource => [function, runtime_id, name, masks];
}

impl Retained for crate::function::Driver {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Cursor { .. } | Self::KeyedValue => {}
            Self::LocalRotation { bone } | Self::SolverParameter { parameter: bone } => {
                bone.retained(cost)
            }
            Self::MotionEffect { group } => group.retained(cost),
            Self::PoseControl { part, parameter } => {
                part.retained(cost);
                parameter.retained(cost);
            }
            Self::PhysicsInput {
                source,
                reference_extensions,
            } => {
                source.retained(cost);
                reference_extensions.retained(cost);
            }
            Self::Control { runtime_id, .. } => runtime_id.retained(cost),
            Self::Clock { .. } => {}
        }
    }
}
impl Retained for crate::function::Argument {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Input(id) => id.retained(cost),
            Self::Output { call_id, output_id } => {
                call_id.retained(cost);
                output_id.retained(cost);
            }
            Self::Constant { .. } => {}
        }
    }
}

impl Retained for expression_source::ContributionValue {
    fn retained(&self, cost: &mut Footprint) {
        if let Self::Animated(c) = self {
            c.retained(cost);
        }
    }
}

impl Retained for crate::function::FunctionDef {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::RigSolver(config) => config.retained(cost),
            Self::PoseGroup(group) => group.retained(cost),
            Self::PhysicsRig(rig) => rig.retained(cost),
            Self::ScalarOp(_) | Self::AutoEyeBlink(_) | Self::Mapping(_) | Self::Constant(_) => {}
            Self::Composite(v) => v.retained(cost),
            Self::Curve(v) => v.retained(cost),
            Self::Timeline(v) => v.retained(cost),
            Self::Table(v) => v.retained(cost),
            Self::Steps(track) => {
                cost.add(track.keys.capacity() * std::mem::size_of::<crate::function::StepKey>());
                for k in &track.keys {
                    k.id.retained(cost);
                    if let crate::function::StepValue::Attachment {
                        placeholder_id: Some(id),
                    } = &k.value
                    {
                        id.retained(cost)
                    }
                }
            }

            Self::PartGrid(v) => v.retained(cost),
            Self::GlueGrid(v) => v.retained(cost),
            Self::WarpGrid(v) => v.retained(cost),
            Self::RotationGrid(v) => v.retained(cost),
            Self::BoneGrid(v) => v.retained(cost),
            Self::MappedAppearance(v) => v.retained(cost),
            Self::SampleWeights(v) => v.retained(cost),
            Self::WeightConstraint(v) => v.retained(cost),
            Self::Delta(v) => v.retained(cost),
        }
    }
}

impl Retained for crate::function::Timeline {
    fn retained(&self, cost: &mut Footprint) {
        use crate::function::Timeline::*;
        match self {
            Attachment(keys) => keys.retained(cost),
            DrawOrder(keys) => keys.retained(cost),
            PhysicsReset(keys) => keys.retained(cost),
            Sequence(keys) => keys.retained(cost),
            Warp(keys) => keys.retained(cost),
            MeshDeform(keys) | SourceDeform(keys) => keys.retained(cost),
            Events(keys) => keys.retained(cost),
        }
    }
}
impl Retained for crate::function::Target {
    fn retained(&self, cost: &mut Footprint) {
        use crate::function::Target;
        match self {
            Target::Timeline { channel } => {
                use crate::function::TimelineTarget::*;
                match channel {
                    DrawOrder | Events => (),
                    PhysicsReset { constraint } => constraint.retained(cost),
                    SourceDeform { attachment } => attachment.retained(cost),
                }
            }
            Target::Cursor { parameter } | Target::Breath { parameter } => parameter.retained(cost),
            Target::EffectMember { member } => member.retained(cost),
            Target::Rig { binding } => binding.retained(cost),
            Target::Pose { part } | Target::PoseLink { part } => part.retained(cost),
            Target::Physics { mapping } => mapping.retained(cost),
            Target::Expression { parameter, .. } => parameter.retained(cost),
            Target::Unspecified => {}
            Target::Unresolved {
                category,
                runtime_id,
            } => {
                category.retained(cost);
                runtime_id.retained(cost);
            }
            Target::ModelEffect { runtime_id } => runtime_id.retained(cost),
            Target::Delta { target_id, .. } => target_id.retained(cost),
            Target::Property { key, .. } => {
                if let Some(id) = key.object() {
                    cost.add(id.len());
                }
            }
            Target::MeshDomain { mesh_id } => mesh_id.retained(cost),
            Target::Glue { glue_id } => glue_id.retained(cost),
            Target::Warp { transform_id } | Target::Rotation { transform_id } => {
                transform_id.retained(cost)
            }
            Target::Bone { bone_id } => bone_id.retained(cost),
            Target::Part { part_id } => part_id.retained(cost),
            Target::Offscreen {
                offscreen_id,
                part_id,
            } => {
                offscreen_id.retained(cost);
                part_id.retained(cost);
            }
        }
    }
}

impl<K: Retained> Retained for crate::function::OrdinaryGrid<K> {
    fn retained(&self, cost: &mut Footprint) {
        self.output_id.retained(cost);
        self.table.retained(cost);
    }
}

impl<R: Retained> Retained for crate::function::Grid<R> {
    fn retained(&self, cost: &mut Footprint) {
        self.axes.retained(cost);
        self.rows.retained(cost);
    }
}

impl Retained for SceneFunction {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Part(f) => f.retained(cost),
            Self::Rotation(f) => f.retained(cost),
            Self::Warp(f) => f.retained(cost),
            Self::Bone(f) => f.retained(cost),
        }
    }
}

impl<F: Retained> Retained for WeightFunction<F> {
    fn retained(&self, cost: &mut Footprint) {
        self.definition.retained(cost);
        self.call.retained(cost);
    }
}
impl Retained for crate::function::MeshPorts {
    fn retained(&self, cost: &mut Footprint) {
        self.0.retained(cost);
    }
}
impl<F: Retained> Retained for ShapeFunction<F> {
    fn retained(&self, cost: &mut Footprint) {
        self.call.retained(cost);
        self.application.retained(cost);
        self.definition.retained(cost);
    }
}

impl Retained for crate::function::Column {
    fn retained(&self, cost: &mut Footprint) {
        match self {
            Self::Coordinate { values } => values.retained(cost),
            Self::Reflection { values } => values.retained(cost),
            Self::WarpPoints { values, .. } => values.retained(cost),
            Self::Scalar { values, .. } => values.retained(cost),
            Self::OptionalOrder { values } => values.retained(cost),
            Self::Positions { vertex_ids, values } => {
                vertex_ids.retained(cost);
                values.retained(cost);
            }
            Self::VertexOffsets { values } => values.retained(cost),
        }
    }
}
