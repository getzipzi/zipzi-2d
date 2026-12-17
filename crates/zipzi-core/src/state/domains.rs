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
        Self::build(input, None, false, false)
    }

    pub fn from_function_data(scene: OwnedDocument, data: FunctionData) -> Result<Self, Status> {
        Self::build(scene, Some(data), false, false)
    }

    pub fn from_callable_functions(
        scene: OwnedDocument,
        data: FunctionData,
    ) -> Result<Self, Status> {
        Self::build(scene, Some(data), true, false)
    }

    pub fn from_scalar_functions(scene: OwnedDocument, data: FunctionData) -> Result<Self, Status> {
        Self::build(scene, Some(data), true, true)
    }

    fn build(
        mut input: OwnedDocument,
        functions: Option<FunctionData>,
        callable: bool,
        scalar_functions: bool,
    ) -> Result<Self, Status> {
        let mut builder = Self::empty(std::mem::take(&mut input.id), input.setup)?.builder();
        let spare = if let Some(data) = functions {
            if !scalar_functions {
                data.check_pre_scalar_format()?;
            }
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
    pub fn motion_handle(&self, id: &str) -> Option<Arc<MotionClip>> {
        Some(self.content.motions.get(id)?.view().clone())
    }

    /// Identity of the shared document inputs used to project one motion's timeline.
    /// The caller compares the selected clip separately.
    pub fn timeline_input_id(&self) -> super::ContentId {
        self.timeline_input_id
    }
    pub fn editor_state_handle(&self) -> Arc<EditorState> {
        self.content.editor_state.view().clone()
    }
}
// A projected FunctionRecord dereferences to its public value. Both owners
// expose the same read API, including the collection's independent order.
macro_rules! record_reads {
    ($($field:ident: $ty:ty => $get:ident, $order:ident;)*) => {
        document_reads! {
            $(
                pub fn $get(&self, id: &str) -> Option<&$ty> {
                    let value: &$ty = self.content.$field.get(id)?;
                    Some(value)
                }
                pub fn $order(&self) -> &[String] {
                    self.content.$field.order()
                }
            )*
        }
    };
}
record_reads! {
    expressions: ExpressionAsset => expression, expression_order;
    motions: MotionClip => motion, motion_order;
}

document_reads! {
    pub fn rig(&self) -> Option<&crate::skeleton::Skeleton> {
        self.content.rig()
    }
    pub fn draw_order_groups(&self) -> &Option<Vec<DrawOrderGroup>> {
        self.content.draw_order_groups()
    }
    pub fn physics(&self) -> &Option<Arc<PhysicsAsset>> {
        &self.content.physics
    }
}

// Root replacement must mark the same domain as in-place edits. Physics
// additionally rebuilds its projection, so it has its own setter.
macro_rules! root_accessors {
    ($($field:ident: $ty:ty => $domain:ident, $set:ident $(, $edit:ident $(.$project:ident)?)?;)*) => {
        document_reads! {
            $(
                pub fn $field(&self) -> &$ty {
                    &self.content.$field
                }
            )*
        }
        impl DocumentBuilder {
            $(
                $(
                    pub(super) fn $edit(&mut self) -> &mut $ty {
                        self.roots_touched.insert(RootDomain::$domain);
                        Arc::make_mut(&mut self.content.$field)$(.$project())?
                    }
                )?
                pub fn $set(&mut self, value: $ty) -> Result<(), Status> {
                    self.write(|this| {
                        this.roots_touched.insert(RootDomain::$domain);
                        this.content.$field = Arc::new(value.into());
                        Ok(())
                    })
                }
            )*
        }
    };
}
root_accessors! {
    display_info: DisplayInfo => DisplayInfo, set_display_info, display_info_mut;
    hierarchy_order: HierarchyOrder => HierarchyOrder, set_hierarchy_order, hierarchy_order_mut;
    editor_state: EditorState => EditorState, set_editor_state, editor_state_mut.edit;
    motion_groups: Vec<MotionGroup> => MotionGroups, set_motion_groups, motion_groups_mut;
    motion_roots: Vec<MotionRegistration> => MotionRoots, set_motion_roots, motion_roots_mut;
    pose: Option<Arc<PoseAsset>> => Pose, set_pose, pose_mut.edit;
    missing_attachments: Vec<String> => MissingAttachments, set_missing_attachments;
    model3_settings: Model3Settings => Model3Settings, set_model3_settings, model3_settings_mut.edit;
    package_attachments: Vec<PackageAttachment> => PackageAttachments, set_package_attachments, package_attachments_mut;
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
    pub fn set_physics(&mut self, value: Option<Arc<PhysicsAsset>>) -> Result<(), Status> {
        self.write(|this| {
            this.roots_touched.insert(RootDomain::Physics);
            this.set_physics_projection(value)?;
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
macro_rules! record_domains {
    ($($field:ident: $ty:ty, $domain:ident => $get:ident, $order:ident,
        $create:ident, $replace:ident, $remove:ident, $put:ident;)*) => {
        record_reads! { $($field: $ty => $get, $order;)* }
        $(
            record_writes!(pub, $field, $ty, $domain, $create, $replace, $remove);
        )*
        impl DocumentBuilder {
            $(
                pub(super) fn $put(&mut self, values: Vec<$ty>) -> Result<(), Status> {
                    for value in values {
                        if self.content.$field.get(&value.id).is_some() {
                            self.$replace(value)?;
                        } else {
                            self.$create(value)?;
                        }
                    }
                    Ok(())
                }
            )*
        }
    };
}
macro_rules! record_writes {
    ($visibility:vis, $field:ident, $ty:ty, $domain:ident, $create:ident, $replace:ident, $remove:ident) => {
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
record_domains! {
    parts: Part, Part => part, part_order,
        create_part, replace_part, remove_part, put_parts;
    transforms: Transform, Transform => transform, transform_order,
        create_transform, replace_transform, remove_transform, put_transforms;
    meshes: Mesh, Mesh => mesh, mesh_order,
        create_mesh, replace_mesh, remove_mesh, put_meshes;
    bindings: MeshBinding, Binding => binding, binding_order,
        create_binding, replace_binding, remove_binding, put_bindings;
    scene_bindings: SceneBinding, SceneBinding => scene_binding, scene_binding_order,
        create_scene_binding, replace_scene_binding, remove_scene_binding, put_scene_bindings;
    blend_key_tables: BlendShapeKeyTable, BlendKeyTable => blend_key_table, blend_key_table_order,
        create_blend_key_table, replace_blend_key_table, remove_blend_key_table, put_blend_key_tables;
    blend_constraints: BlendShapeConstraint, BlendConstraint => blend_constraint, blend_constraint_order,
        create_blend_constraint, replace_blend_constraint, remove_blend_constraint, put_blend_constraints;
    blend_bindings: BlendShapeBinding, BlendBinding => blend_binding, blend_binding_order,
        create_blend_binding, replace_blend_binding, remove_blend_binding, put_blend_bindings;
    glues: Glue, Glue => glue, glue_order,
        create_glue, replace_glue, remove_glue, put_glues;
    offscreens: Offscreen, Offscreen => offscreen, offscreen_order,
        create_offscreen, replace_offscreen, remove_offscreen, put_offscreens;
}

record_writes!(
    pub(super),
    motions,
    MotionClip,
    Motion,
    create_motion_record,
    replace_motion_record,
    remove_motion
);
