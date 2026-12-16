use super::*;

/// Owned decoding/construction input. It is never a published or mutable state.
/// Collection order is the vector order; freeze validates the complete graph.
#[derive(Debug, Default)]
pub struct OwnedDocument {
    pub id: String,
    pub setup: ModelSetup,
    pub assets: Vec<AssetRecord>,
    pub parameters: Vec<Parameter>,
    pub parts: Vec<Part>,
    pub transforms: Vec<Transform>,
    pub meshes: Vec<Mesh>,
    pub bindings: Vec<MeshBinding>,
    pub scene_bindings: Vec<SceneBinding>,
    pub blend_key_tables: Vec<BlendShapeKeyTable>,
    pub blend_constraints: Vec<BlendShapeConstraint>,
    pub blend_bindings: Vec<BlendShapeBinding>,
    pub glues: Vec<Glue>,
    pub offscreens: Vec<Offscreen>,
    pub expressions: Vec<ExpressionAsset>,
    pub motions: Vec<MotionClip>,
    pub skeletal: crate::skeleton::SkeletalRecords,
    pub draw_order_groups: Option<Vec<DrawOrderGroup>>,
    pub display_info: DisplayInfo,
    pub hierarchy_order: HierarchyOrder,
    pub editor_state: EditorState,
    pub motion_groups: Vec<MotionGroup>,
    pub motion_roots: Vec<MotionRegistration>,
    pub pose: Option<Arc<PoseAsset>>,
    pub physics: Option<Arc<PhysicsAsset>>,
    pub missing_attachments: Vec<String>,
    pub model3_settings: Model3Settings,
    pub package_attachments: Vec<PackageAttachment>,
}
impl DocumentState {
    pub fn from_owned(input: OwnedDocument) -> Result<Self, Status> {
        Self::build(input, None, false)
    }

    pub fn from_function_data(scene: OwnedDocument, data: FunctionData) -> Result<Self, Status> {
        Self::build(scene, Some(data), false)
    }

    pub fn from_callable_functions(
        scene: OwnedDocument,
        data: FunctionData,
    ) -> Result<Self, Status> {
        Self::build(scene, Some(data), true)
    }

    fn build(
        mut input: OwnedDocument,
        functions: Option<FunctionData>,
        callable: bool,
    ) -> Result<Self, Status> {
        let mut builder = Self::empty(std::mem::take(&mut input.id), input.setup)?.builder();
        let spare = if let Some(data) = functions {
            Arc::make_mut(&mut builder.content.function_wiring).enabled = callable;
            builder.admit_skeletal_records(std::mem::take(&mut input.skeletal))?;
            Some(data.install(&mut builder, &input)?)
        } else {
            None
        };
        for value in input.assets {
            builder.create_asset(value)?;
        }
        for value in input.parameters {
            builder.create_parameter(value)?;
        }
        for value in input.parts {
            builder.create_part(value)?;
        }
        for value in input.transforms {
            builder.create_transform(value)?;
        }
        for value in input.meshes {
            builder.create_mesh(value)?;
        }
        for value in input.bindings {
            builder.create_binding(value)?;
        }
        for value in input.scene_bindings {
            builder.create_scene_binding(value)?;
        }
        for value in input.blend_key_tables {
            builder.create_blend_key_table(value)?;
        }
        for value in input.blend_constraints {
            builder.create_blend_constraint(value)?;
        }
        for value in input.blend_bindings {
            builder.create_blend_binding(value)?;
        }
        for value in input.glues {
            builder.create_glue(value)?;
        }
        for value in input.offscreens {
            builder.create_offscreen(value)?;
        }
        for value in input.expressions {
            builder.create_expression(value)?;
        }
        for value in input.motions {
            builder.create_motion(value)?;
        }
        builder.set_draw_order_groups(input.draw_order_groups)?;
        builder.set_display_info(input.display_info)?;
        builder.set_hierarchy_order(input.hierarchy_order)?;
        builder.set_editor_state(input.editor_state)?;
        builder.set_motion_groups(input.motion_groups)?;
        builder.set_motion_roots(input.motion_roots)?;
        if spare.is_none() {
            builder.admit_skeletal_records(input.skeletal)?;
        }
        builder.set_pose(input.pose)?;
        builder.set_physics(input.physics)?;
        builder.set_missing_attachments(input.missing_attachments)?;
        builder.set_model3_settings(input.model3_settings)?;
        builder.set_package_attachments(input.package_attachments)?;
        // The library must be present while validating the first frozen graph.
        if let Some(definitions) = spare {
            builder.content.function_library = Arc::new(
                definitions
                    .into_iter()
                    .map(|(id, def)| (id, Arc::new(def)))
                    .collect(),
            );
            builder.roots_touched.insert(RootDomain::Functions);
        }
        let state = builder.freeze()?.state;
        Ok(state.callable_copy())
    }
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.content.parts.get(id)
    }
    pub fn part_order(&self) -> &[String] {
        self.content.parts.order()
    }
    pub fn transform(&self, id: &str) -> Option<&Transform> {
        self.content.transforms.get(id)
    }
    pub fn transform_order(&self) -> &[String] {
        self.content.transforms.order()
    }
    pub fn mesh(&self, id: &str) -> Option<&Mesh> {
        self.content.meshes.get(id)
    }
    pub fn mesh_order(&self) -> &[String] {
        self.content.meshes.order()
    }
    pub fn binding(&self, id: &str) -> Option<&MeshBinding> {
        self.content.bindings.get(id).map(std::ops::Deref::deref)
    }
    pub fn binding_order(&self) -> &[String] {
        self.content.bindings.order()
    }
    pub fn scene_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.content
            .scene_bindings
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn scene_binding_order(&self) -> &[String] {
        self.content.scene_bindings.order()
    }
    pub fn blend_key_table(&self, id: &str) -> Option<&BlendShapeKeyTable> {
        self.content
            .blend_key_tables
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn blend_key_table_order(&self) -> &[String] {
        self.content.blend_key_tables.order()
    }
    pub fn blend_constraint(&self, id: &str) -> Option<&BlendShapeConstraint> {
        self.content
            .blend_constraints
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn blend_constraint_order(&self) -> &[String] {
        self.content.blend_constraints.order()
    }
    pub fn blend_binding(&self, id: &str) -> Option<&BlendShapeBinding> {
        self.content
            .blend_bindings
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn blend_binding_order(&self) -> &[String] {
        self.content.blend_bindings.order()
    }
    pub fn glue(&self, id: &str) -> Option<&Glue> {
        self.content.glues.get(id).map(std::ops::Deref::deref)
    }
    pub fn glue_order(&self) -> &[String] {
        self.content.glues.order()
    }
    pub fn offscreen(&self, id: &str) -> Option<&Offscreen> {
        self.content.offscreens.get(id).map(std::ops::Deref::deref)
    }
    pub fn offscreen_order(&self) -> &[String] {
        self.content.offscreens.order()
    }
    pub fn expression(&self, id: &str) -> Option<&ExpressionAsset> {
        self.content.expressions.get(id).map(std::ops::Deref::deref)
    }
    pub fn expression_order(&self) -> &[String] {
        self.content.expressions.order()
    }
    pub fn motion(&self, id: &str) -> Option<&MotionClip> {
        self.content.motions.get(id).map(std::ops::Deref::deref)
    }
    pub fn motion_handle(&self, id: &str) -> Option<Arc<MotionClip>> {
        Some(self.content.motions.get(id)?.view().clone())
    }

    /// Identity of the shared document inputs used to project one motion's timeline.
    /// The caller compares the selected clip separately.
    pub fn timeline_input_id(&self) -> super::ContentId {
        self.timeline_input_id
    }
    pub fn motion_order(&self) -> &[String] {
        self.content.motions.order()
    }
    pub fn rig(&self) -> Option<&crate::skeleton::Skeleton> {
        self.content.rig()
    }
    pub fn draw_order_groups(&self) -> &Option<Vec<DrawOrderGroup>> {
        self.content.draw_order_groups()
    }
    pub fn display_info(&self) -> &DisplayInfo {
        &self.content.display_info
    }
    pub fn hierarchy_order(&self) -> &HierarchyOrder {
        &self.content.hierarchy_order
    }
    pub fn editor_state(&self) -> &EditorState {
        &self.content.editor_state
    }
    pub fn editor_state_handle(&self) -> Arc<EditorState> {
        self.content.editor_state.view().clone()
    }
    pub fn motion_groups(&self) -> &Vec<MotionGroup> {
        &self.content.motion_groups
    }
    pub fn motion_roots(&self) -> &Vec<MotionRegistration> {
        &self.content.motion_roots
    }
    pub fn pose(&self) -> &Option<Arc<PoseAsset>> {
        &self.content.pose
    }
    pub fn physics(&self) -> &Option<Arc<PhysicsAsset>> {
        &self.content.physics
    }
    pub fn missing_attachments(&self) -> &Vec<String> {
        &self.content.missing_attachments
    }
    pub fn model3_settings(&self) -> &Model3Settings {
        &self.content.model3_settings
    }
    pub fn package_attachments(&self) -> &Vec<PackageAttachment> {
        &self.content.package_attachments
    }
}
impl Content {
    pub(super) fn contains_top_id(&self, id: &str) -> bool {
        self.id == id
            || self.assets.get(id).is_some()
            || self.character_inputs.get(id).is_some()
            || self.parts.get(id).is_some()
            || self.transforms.get(id).is_some()
            || self.bones.get(id).is_some()
            || self.slots.get(id).is_some()
            || self.slots.ordered().any(|slot| {
                slot.placeholders.iter().any(|p| p.id == id)
                    || slot
                        .members
                        .iter()
                        .any(|m| m.control().is_some() && m.target_id() == id)
            })
            || self.skeletal_constraints.get(id).is_some()
            || self.skins.get(id).is_some()
            || self.meshes.get(id).is_some()
            || self.bindings.get(id).is_some()
            || self.scene_bindings.get(id).is_some()
            || self.blend_key_tables.get(id).is_some()
            || self.blend_constraints.get(id).is_some()
            || self.blend_bindings.get(id).is_some()
            || self.glues.get(id).is_some()
            || self.offscreens.get(id).is_some()
            || self.expressions.get(id).is_some()
            || self.motions.get(id).is_some()
    }
}
impl DocumentBuilder {
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.content.parts.get(id)
    }
    pub fn part_order(&self) -> &[String] {
        self.content.parts.order()
    }

    pub fn transform(&self, id: &str) -> Option<&Transform> {
        self.content.transforms.get(id)
    }
    pub fn transform_order(&self) -> &[String] {
        self.content.transforms.order()
    }

    pub fn mesh(&self, id: &str) -> Option<&Mesh> {
        self.content.meshes.get(id)
    }
    pub fn mesh_order(&self) -> &[String] {
        self.content.meshes.order()
    }

    pub fn binding(&self, id: &str) -> Option<&MeshBinding> {
        self.content.bindings.get(id).map(std::ops::Deref::deref)
    }
    pub fn binding_order(&self) -> &[String] {
        self.content.bindings.order()
    }

    pub fn scene_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.content
            .scene_bindings
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn scene_binding_order(&self) -> &[String] {
        self.content.scene_bindings.order()
    }

    pub fn blend_key_table(&self, id: &str) -> Option<&BlendShapeKeyTable> {
        self.content
            .blend_key_tables
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn blend_key_table_order(&self) -> &[String] {
        self.content.blend_key_tables.order()
    }

    pub fn blend_constraint(&self, id: &str) -> Option<&BlendShapeConstraint> {
        self.content
            .blend_constraints
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn blend_constraint_order(&self) -> &[String] {
        self.content.blend_constraints.order()
    }

    pub fn blend_binding(&self, id: &str) -> Option<&BlendShapeBinding> {
        self.content
            .blend_bindings
            .get(id)
            .map(std::ops::Deref::deref)
    }
    pub fn blend_binding_order(&self) -> &[String] {
        self.content.blend_bindings.order()
    }

    pub fn glue(&self, id: &str) -> Option<&Glue> {
        self.content.glues.get(id).map(std::ops::Deref::deref)
    }
    pub fn glue_order(&self) -> &[String] {
        self.content.glues.order()
    }

    pub fn offscreen(&self, id: &str) -> Option<&Offscreen> {
        self.content.offscreens.get(id).map(std::ops::Deref::deref)
    }
    pub fn offscreen_order(&self) -> &[String] {
        self.content.offscreens.order()
    }

    pub fn expression(&self, id: &str) -> Option<&ExpressionAsset> {
        self.content.expressions.get(id).map(std::ops::Deref::deref)
    }
    pub fn expression_order(&self) -> &[String] {
        self.content.expressions.order()
    }

    pub fn motion(&self, id: &str) -> Option<&MotionClip> {
        self.content.motions.get(id).map(std::ops::Deref::deref)
    }
    pub fn motion_order(&self) -> &[String] {
        self.content.motions.order()
    }

    pub fn rig(&self) -> Option<&crate::skeleton::Skeleton> {
        self.content.rig()
    }
    pub fn draw_order_groups(&self) -> &Option<Vec<DrawOrderGroup>> {
        self.content.draw_order_groups()
    }
    pub fn display_info(&self) -> &DisplayInfo {
        &self.content.display_info
    }
    pub fn set_display_info(&mut self, value: DisplayInfo) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::DisplayInfo);
            this.content.display_info = Arc::new(value);
            Ok(())
        })
    }
    pub fn hierarchy_order(&self) -> &HierarchyOrder {
        &self.content.hierarchy_order
    }
    pub fn set_hierarchy_order(&mut self, value: HierarchyOrder) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::HierarchyOrder);
            this.content.hierarchy_order = Arc::new(value);
            Ok(())
        })
    }
    pub fn editor_state(&self) -> &EditorState {
        &self.content.editor_state
    }
    pub fn set_editor_state(&mut self, value: EditorState) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::EditorState);
            this.content.editor_state = Arc::new(value.into());
            Ok(())
        })
    }
    pub fn motion_groups(&self) -> &Vec<MotionGroup> {
        &self.content.motion_groups
    }
    pub fn set_motion_groups(&mut self, value: Vec<MotionGroup>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::MotionGroups);
            this.content.motion_groups = Arc::new(value);
            Ok(())
        })
    }
    pub fn motion_roots(&self) -> &Vec<MotionRegistration> {
        &self.content.motion_roots
    }
    pub fn set_motion_roots(&mut self, value: Vec<MotionRegistration>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::MotionRoots);
            this.content.motion_roots = Arc::new(value);
            Ok(())
        })
    }
    pub fn pose(&self) -> &Option<Arc<PoseAsset>> {
        &self.content.pose
    }
    pub fn set_pose(&mut self, value: Option<Arc<PoseAsset>>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::Pose);
            this.content.pose = Arc::new(value.into());
            Ok(())
        })
    }
    pub fn physics(&self) -> &Option<Arc<PhysicsAsset>> {
        &self.content.physics
    }
    pub fn set_physics(&mut self, value: Option<Arc<PhysicsAsset>>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::Physics);
            this.content.physics = Arc::new(value.into());
            Ok(())
        })
    }
    pub fn missing_attachments(&self) -> &Vec<String> {
        &self.content.missing_attachments
    }
    pub fn set_missing_attachments(&mut self, value: Vec<String>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::MissingAttachments);
            this.content.missing_attachments = Arc::new(value);
            Ok(())
        })
    }
    pub fn model3_settings(&self) -> &Model3Settings {
        &self.content.model3_settings
    }
    pub fn set_model3_settings(&mut self, value: Model3Settings) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::Model3Settings);
            this.content.model3_settings = Arc::new(value.into());
            Ok(())
        })
    }
    pub fn package_attachments(&self) -> &Vec<PackageAttachment> {
        &self.content.package_attachments
    }
    pub fn set_package_attachments(&mut self, value: Vec<PackageAttachment>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::PackageAttachments);
            this.content.package_attachments = Arc::new(value);
            Ok(())
        })
    }
    pub fn reorder(&mut self, domain: RecordDomain, order: Vec<String>) -> Result<(), Status> {
        self.write(|this| {
            macro_rules! set_order {
                ($field:ident) => {{
                    this.content.$field.set_order(order)?;
                    this.content.$field.order()
                }};
            }
            let ids = records::with_record_field!(domain, set_order);
            let touched = match domain {
                RecordDomain::Asset => &mut this.touched_assets,
                RecordDomain::Parameter => &mut this.touched_parameters,
                _ => this.touched.entry(domain).or_default(),
            };
            touched.extend(ids.iter().cloned());
            match domain {
                RecordDomain::Bone
                | RecordDomain::Slot
                | RecordDomain::Skin
                | RecordDomain::SkeletalConstraint => this.content.invalidate_rig_projection(),
                RecordDomain::DrawingGroup => this.content.invalidate_drawing_projection(),
                _ => {}
            }
            Ok(())
        })
    }
    pub(super) fn finish_domains(&mut self, writes: &mut WriteSet) {
        macro_rules! finish {
            ($field:ident, $domain:ident) => {{
                let domain = RecordDomain::$domain;
                if self.content.$field.finish(
                    &self.base.content.$field,
                    self.touched.remove(&domain).unwrap_or_default(),
                    domain,
                    &mut writes.records,
                ) {
                    writes.orders.insert(domain);
                }
            }};
        }
        finish!(parts, Part);
        finish!(transforms, Transform);
        finish!(meshes, Mesh);
        finish!(bindings, Binding);
        finish!(scene_bindings, SceneBinding);
        finish!(blend_key_tables, BlendKeyTable);
        finish!(blend_constraints, BlendConstraint);
        finish!(blend_bindings, BlendBinding);
        finish!(glues, Glue);
        finish!(offscreens, Offscreen);
        finish!(expressions, Expression);
        finish!(motions, Motion);
        finish!(bones, Bone);
        finish!(slots, Slot);
        finish!(skins, Skin);
        finish!(drawing_groups, DrawingGroup);
        finish!(skeletal_constraints, SkeletalConstraint);
        macro_rules! finish_root {
            ($field:ident, $domain:ident) => {
                if self.roots_touched.contains(&RootDomain::$domain) {
                    if self.content.$field != self.base.content.$field {
                        writes.roots.insert(RootDomain::$domain);
                    } else {
                        self.content.$field = self.base.content.$field.clone();
                    }
                }
            };
        }
        finish_root!(function_wiring, Functions);
        finish_root!(function_library, Functions);
        finish_root!(skin_settings, SkinSettings);
        finish_root!(display_info, DisplayInfo);
        finish_root!(hierarchy_order, HierarchyOrder);
        finish_root!(editor_state, EditorState);
        finish_root!(motion_groups, MotionGroups);
        finish_root!(motion_roots, MotionRoots);
        finish_root!(pose, Pose);
        finish_root!(physics, Physics);
        finish_root!(missing_attachments, MissingAttachments);
        finish_root!(model3_settings, Model3Settings);
        finish_root!(package_attachments, PackageAttachments);
        if self.content.drawing_enabled != self.base.content.drawing_enabled {
            writes.roots.insert(RootDomain::DrawOrderGroups);
        }
    }
}

// Compile-time boilerplate only: callers retain distinct domain types and methods.
// Cross-record references may be assembled in any order and are checked at freeze.
macro_rules! record_writes {
    ($field:ident, $ty:ty, $domain:ident, $create:ident, $replace:ident, $remove:ident) => {
        record_writes!(@impl pub, $field, $ty, $domain, $create, $replace, $remove);
    };
    (@impl $visibility:vis, $field:ident, $ty:ty, $domain:ident, $create:ident, $replace:ident, $remove:ident) => {
        impl DocumentBuilder {
            $visibility fn $create(&mut self, value: $ty) -> Result<(), Status> {
                self.write(|this| {
                    this.check_new_id(&value.id)?;
                    this.touched
                        .entry(RecordDomain::$domain)
                        .or_default()
                        .insert(value.id.clone());
                    this.content.$field.insert(value.id.clone(), value.into());
                    Ok(())
                })
            }
            $visibility fn $replace(&mut self, value: $ty) -> Result<(), Status> {
                self.write(|this| {
                    if this.content.$field.get(&value.id).is_none() {
                        return Err(Status::error("MISSING_OBJECT", &value.id));
                    }
                    this.touched
                        .entry(RecordDomain::$domain)
                        .or_default()
                        .insert(value.id.clone());
                    this.content.$field.insert(value.id.clone(), value.into());
                    Ok(())
                })
            }
            pub fn $remove(&mut self, id: &str) -> Result<(), Status> {
                self.write(|this| {
                    if this.content.$field.get(id).is_none() {
                        return Err(Status::error("MISSING_OBJECT", id));
                    }
                    this.touched
                        .entry(RecordDomain::$domain)
                        .or_default()
                        .insert(id.into());
                    this.content.$field.remove(id);
                    Ok(())
                })
            }
        }
    };
}
record_writes!(parts, Part, Part, create_part, replace_part, remove_part);
record_writes!(
    transforms,
    Transform,
    Transform,
    create_transform,
    replace_transform,
    remove_transform
);
record_writes!(meshes, Mesh, Mesh, create_mesh, replace_mesh, remove_mesh);
record_writes!(
    bindings,
    MeshBinding,
    Binding,
    create_binding,
    replace_binding,
    remove_binding
);
record_writes!(
    scene_bindings,
    SceneBinding,
    SceneBinding,
    create_scene_binding,
    replace_scene_binding,
    remove_scene_binding
);
record_writes!(
    blend_key_tables,
    BlendShapeKeyTable,
    BlendKeyTable,
    create_blend_key_table,
    replace_blend_key_table,
    remove_blend_key_table
);
record_writes!(
    blend_constraints,
    BlendShapeConstraint,
    BlendConstraint,
    create_blend_constraint,
    replace_blend_constraint,
    remove_blend_constraint
);
record_writes!(
    blend_bindings,
    BlendShapeBinding,
    BlendBinding,
    create_blend_binding,
    replace_blend_binding,
    remove_blend_binding
);
record_writes!(glues, Glue, Glue, create_glue, replace_glue, remove_glue);
record_writes!(
    offscreens,
    Offscreen,
    Offscreen,
    create_offscreen,
    replace_offscreen,
    remove_offscreen
);

record_writes!(
    @impl pub(super),
    motions,
    MotionClip,
    Motion,
    create_motion_record,
    replace_motion_record,
    remove_motion
);
