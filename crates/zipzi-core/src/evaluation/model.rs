//! Read-only inputs to the shared evaluation algorithms.
use crate::document::SceneProjection;
use crate::draw_order::DrawOrderGroup;
use crate::function::ControlDomain;
use crate::*;
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    static INDEXED_BLEND_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// Only the axes are needed when interning interpolation layouts. In particular,
/// preparing a frozen grid should never clone vertex or controller data.
#[derive(Clone, Copy)]
pub enum GridAxes<'a> {
    Binding(&'a [BindingAxis]),
    Function(&'a [crate::function::GridAxis], &'a crate::function::Call),
}

#[derive(Clone, Copy)]
pub struct MeshRows<'a> {
    pub id: &'a str,
    pub axes: GridAxes<'a>,
    pub columns: crate::function::MeshColumns<'a>,
}

impl<'a> MeshRows<'a> {
    pub fn positions(&self, i: usize, mesh: &'a crate::Mesh) -> &'a [crate::Vec2] {
        self.columns
            .positions
            .map_or(mesh.base_positions.as_slice(), |p| &p[i])
    }
    pub fn appearance(&self, i: usize, mesh: &crate::Mesh) -> crate::Appearance {
        self.columns.appearance(i, mesh.appearance)
    }
    pub fn order(&self, i: usize) -> Option<f32> {
        self.columns.order.and_then(|v| v[i])
    }
    pub fn orders(&self) -> impl Iterator<Item = Option<f32>> + 'a {
        self.columns.order.unwrap_or_default().iter().copied()
    }
    pub fn samples(&self, slot: usize) -> Vec<String> {
        match self.axes {
            GridAxes::Binding(axes) => crate::function::GridLayout::new(axes)
                .coordinates_at(slot)
                .map(|(_, s)| s.id.clone())
                .collect(),
            GridAxes::Function(axes, _) => crate::function::GridLayout::new(axes)
                .coordinates_at(slot)
                .map(|(_, s)| s.id.clone())
                .collect(),
        }
    }
}

impl GridAxes<'_> {
    pub(crate) fn visit_parameters(&self, mut visit: impl FnMut(&str)) {
        match self {
            Self::Binding(axes) => {
                for axis in crate::function::GridLayout::new(*axes).active() {
                    visit(&axis.parameter_id);
                }
            }
            Self::Function(axes, call) => {
                for axis in crate::function::GridLayout::new(*axes).active() {
                    visit(
                        call.arguments[&axis.id]
                            .input()
                            .expect("projected binding input"),
                    );
                }
            }
        }
    }
}

pub struct DeltaRows<'a> {
    pub target: &'a str,
    pub table: Option<&'a str>,
    pub mix: crate::BlendConstraintMix,
    pub constraints: &'a [String],
    pub rows: &'a DeltaKeyforms,
}

pub struct GlueView<'a> {
    pub id: &'a str,
    pub mesh_a_id: &'a SceneReference,
    pub mesh_b_id: &'a SceneReference,
    pub pairs: &'a [GlueVertexPair],
    pub intensity: f32,
    pub binding: Option<(GridAxes<'a>, &'a [GlueKeyform])>,
}

pub struct SceneLayout<'a> {
    pub target: &'a str,
    pub bone: bool,
    pub axes: GridAxes<'a>,
}

/// Geometry and availability input. Evaluation never mutates authoring content.
pub trait EvaluationModel {
    /// Runtime function applications belong to a published scene snapshot.
    fn character_calls(&self) -> Option<&crate::state::DocumentState> {
        None
    }
    fn slider_motion(&self, _id: &str) -> Option<&crate::document::MotionClipView> {
        None
    }
    fn ordered_program(&self) -> Result<Option<Arc<crate::function::FunctionProgram>>, Status> {
        Ok(None)
    }
    /// A validation view contains only direct tracks. Its missing nested
    /// outputs can only be checked after the function graph is assembled.
    fn rig_is_projection(&self) -> bool {
        false
    }
    fn has_character_bone_calls(&self) -> bool {
        self.character_calls().is_some_and(|model| {
            model
                .function_applications(crate::function::CHARACTER_INSTANCE)
                .any(super::bones::is_bone_application)
        })
    }
    /// Share the immutable authoring projection with the prepared skeleton.
    fn shared_rig(&self) -> Option<&Arc<crate::skeleton::Skeleton>>;
    fn rig(&self) -> Option<&crate::skeleton::Skeleton> {
        self.shared_rig().map(Arc::as_ref)
    }
    fn skeletal_motions(&self) -> impl Iterator<Item = &crate::skeleton::SkeletalMotion> {
        std::iter::empty()
    }
    fn slot_member_is_referenced(&self, rig: &crate::skeleton::Skeleton, id: &str) -> bool {
        rig.skins
            .iter()
            .flat_map(|skin| &skin.entries)
            .any(|entry| entry.target_id == id)
            || rig
                .members()
                .any(|member| member.timeline_source() == Some(id))
            || self.skeletal_motions().any(|motion| {
                motion.channels.source_deforms.contains_key(id)
                    || (motion.channels.sequences.contains_key(id)
                        && self.get_mesh(id).is_none_or(|m| m.sequence.is_none()))
            })
    }

    fn member_has_animated_positions(&self, member: &crate::skeleton::SlotMember) -> bool {
        self.skeletal_motions().any(|motion| {
            motion
                .channels
                .source_deforms
                .contains_key(member.deform_source())
                || motion
                    .channels
                    .source_deforms
                    .contains_key(member.target_id())
        })
    }
    fn control_domain(&self, id: &str) -> Option<&ControlDomain>;
    fn get_part(&self, id: &str) -> Option<&Part>;
    fn get_transform(&self, id: &str) -> Option<&Transform>;
    fn get_mesh(&self, id: &str) -> Option<&Mesh>;
    fn get_binding(&self, id: &str) -> Option<&MeshBinding>;
    fn get_scene_binding(&self, id: &str) -> Option<&SceneBinding>;
    fn get_blend_binding(&self, id: &str) -> Option<&BlendShapeBinding>;
    fn delta_rows(&self, id: &str) -> Option<DeltaRows<'_>> {
        let binding = self.get_blend_binding(id)?;
        Some(DeltaRows {
            target: &binding.target_id,
            table: (!binding.key_table_id.is_empty()).then_some(binding.key_table_id.as_str()),
            constraints: &binding.constraint_ids,
            mix: binding.constraint_mix,
            rows: &binding.keyforms,
        })
    }
    fn get_blend_key_table(&self, id: &str) -> Option<&BlendShapeKeyTable>;
    fn get_blend_constraint(&self, id: &str) -> Option<&BlendShapeConstraint>;
    fn get_glue(&self, id: &str) -> Option<&Glue>;
    fn glue_view(&self, id: &str) -> Option<GlueView<'_>> {
        let glue = self.get_glue(id)?;
        Some(GlueView {
            id: &glue.id,
            mesh_a_id: &glue.mesh_a_id,
            mesh_b_id: &glue.mesh_b_id,
            pairs: &glue.pairs,
            intensity: glue.intensity,
            binding: glue
                .binding
                .as_ref()
                .map(|b| (GridAxes::Binding(&b.axes), b.keyforms.as_slice())),
        })
    }
    fn get_offscreen(&self, id: &str) -> Option<&Offscreen>;
    fn offscreen_view(&self, id: &str) -> Option<OffscreenView<'_>> {
        self.get_offscreen(id).map(OffscreenView::from)
    }
    fn mesh_rows(&self, mesh: &str) -> Option<MeshRows<'_>> {
        let binding = self.binding_for_mesh(mesh)?;
        binding
            .axes
            .iter()
            .any(|a| !a.parameter_id.is_empty())
            .then_some(MeshRows {
                id: &binding.id,
                axes: GridAxes::Binding(&binding.axes),
                columns: crate::function::MeshColumns {
                    positions: binding.columns.positions.as_ref().map(|v| v.as_slice()),
                    order: binding.columns.order.as_ref().map(|v| v.as_slice()),
                    components: binding
                        .columns
                        .components
                        .each_ref()
                        .map(|c| c.as_ref().map(|v| v.as_slice())),
                },
            })
    }
    fn scene_layout(&self, id: &str) -> Option<SceneLayout<'_>> {
        let binding = self.get_scene_binding(id)?;
        Some(SceneLayout {
            target: binding.target_id(),
            bone: binding
                .track
                .properties()
                .is_some_and(|s| matches!(s.target, SpaceParentId::Bone(_))),
            axes: GridAxes::Binding(&binding.axes),
        })
    }
    fn scene_samples(&self, target: &str) -> Option<SceneSamples<'_>> {
        let samples = SceneSamples::from(&self.get_scene_binding(target)?.track);
        (!samples.is_empty()).then_some(samples)
    }
    fn part_samples(&self, id: &str) -> Option<SceneSamples<'_>> {
        self.scene_samples(&self.part_binding(id)?.id)
    }
    fn asset_order(&self) -> &[String];
    fn parameter_order(&self) -> &[String];
    fn part_order(&self) -> &[String];
    fn transform_order(&self) -> &[String];
    fn mesh_order(&self) -> &[String];
    fn scene_binding_order(&self) -> &[String];
    fn blend_binding_order(&self) -> &[String];
    fn glue_order(&self) -> &[String];
    fn offscreen_order(&self) -> &[String];
    fn binding_for_mesh(&self, id: &str) -> Option<&MeshBinding>;
    fn part_binding(&self, id: &str) -> Option<&SceneBinding>;
    fn warp_binding(&self, id: &str) -> Option<&SceneBinding>;
    fn offscreen_for_part(&self, id: &str) -> Option<&Offscreen>;
    fn parent_offscreen_for_part(&self, id: &str) -> Option<&Offscreen>;
    fn has_image_content(&self, id: &str) -> bool;
    fn draw_order_groups(&self) -> Option<&[DrawOrderGroup]>;
    fn sorted_parts(&self) -> Vec<String>;
    fn sorted_transforms(&self) -> Vec<String>;
    fn prepared_evaluation(&self) -> Result<&super::PreparedEvaluation, &Status>;
    fn scene_projection(&self) -> Arc<SceneProjection>;
    /// The immutable model has no session revision. A host may stamp its sourced result.
    fn evaluation_revision(&self) -> u64 {
        0
    }
    fn initialized(&self) -> bool {
        true
    }
    fn vertex_slot(&self, mesh: &str, vertex: VertexId) -> Option<usize> {
        self.get_mesh(mesh)?
            .vertex_ids
            .iter()
            .position(|id| *id == vertex)
    }
    fn render_indices_into(&self, id: &str, out: &mut Vec<u32>) -> Result<(), Status> {
        let mesh = self
            .get_mesh(id)
            .ok_or_else(|| Status::error("MISSING_MESH", id))?;
        let slots: std::collections::HashMap<_, _> = mesh
            .vertex_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i))
            .collect();
        out.clear();
        out.reserve(mesh.triangles.len() * 3);
        for triangle in &mesh.triangles {
            for vertex in triangle {
                out.push(
                    *slots
                        .get(vertex)
                        .ok_or_else(|| Status::error("MISSING_VERTEX", id))?
                        as u32,
                );
            }
        }
        Ok(())
    }
    fn setup_bone_world(&self, id: &str) -> Result<Option<crate::skeleton::BoneWorld>, Status> {
        let Some(slot) = self
            .rig()
            .and_then(|rig| rig.bones.iter().position(|b| b.id == id))
        else {
            return Ok(None);
        };
        let prepared = self.prepared_evaluation().map_err(Clone::clone)?;
        Ok(prepared.rig.as_ref().map(|rig| rig.setup_worlds()[slot]))
    }

    fn geometry_parent_space(
        &self,
        parent: Option<&SpaceParentId>,
    ) -> Result<CoordinateSpace, Status> {
        match parent {
            None => Ok(CoordinateSpace::Model),
            Some(SpaceParentId::Warp(id)) => match self.get_transform(id) {
                Some(_) => Ok(CoordinateSpace::WarpParameter),
                None => Err(Status::error("MISSING_TRANSFORM", id)),
            },
            Some(SpaceParentId::Bone(id))
                if self.rig().is_some_and(|rig| rig.bone(id).is_some()) =>
            {
                Ok(CoordinateSpace::BoneLocal)
            }
            Some(SpaceParentId::Bone(id)) => Err(Status::error("MISSING_BONE", id)),
        }
    }

    fn coordinate_space(&self, parent: &str) -> Result<CoordinateSpace, Status> {
        if parent.is_empty() {
            return Ok(CoordinateSpace::Model);
        }
        match self.get_transform(parent) {
            Some(_) => Ok(CoordinateSpace::WarpParameter),
            None if self.rig().is_some_and(|rig| rig.bone(parent).is_some()) => {
                Ok(CoordinateSpace::BoneLocal)
            }
            None => Err(Status::error("MISSING_TRANSFORM", parent)),
        }
    }
    fn is_part_ancestor(&self, ancestor: &str, part: &str) -> bool {
        if ancestor == part {
            return true;
        }
        let mut next = part;
        while let Some(p) = self.get_part(next) {
            if p.parent_id.is_empty() {
                break;
            }
            if p.parent_id == ancestor {
                return true;
            }
            next = &p.parent_id;
        }
        false
    }
    fn blend_binding_active(&self, b: &BlendShapeBinding) -> bool {
        self.get_blend_key_table(&b.key_table_id)
            .is_some_and(|t| !t.parameter_id.is_empty() && !t.keys.is_empty())
            && b.constraint_ids.iter().all(|id| {
                self.get_blend_constraint(id)
                    .is_some_and(|c| !c.parameter_id.is_empty() && !c.keys.is_empty())
            })
    }
    fn iter_active_blend_bindings_for_target<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = &'a BlendShapeBinding> {
        self.blend_binding_order()
            .iter()
            .filter_map(|key| self.get_blend_binding(key))
            .filter(move |b| b.target_id == id && self.blend_binding_active(b))
    }
}
impl EvaluationModel for crate::model_validation::Model<'_> {
    fn rig_is_projection(&self) -> bool {
        true
    }
    fn slider_motion(&self, id: &str) -> Option<&crate::document::MotionClipView> {
        self.get_motion(id)
    }
    fn shared_rig(&self) -> Option<&Arc<crate::skeleton::Skeleton>> {
        self.content.rig
    }
    fn skeletal_motions(&self) -> impl Iterator<Item = &crate::skeleton::SkeletalMotion> {
        self.content
            .motions
            .values()
            .filter_map(|motion| motion.skeletal.as_ref())
    }
    fn control_domain(&self, id: &str) -> Option<&ControlDomain> {
        self.content
            .character_inputs
            .get(id)
            .map(crate::state::CharacterInput::domain)
    }
    fn get_part(&self, id: &str) -> Option<&Part> {
        self.get_part(id)
    }
    fn get_transform(&self, id: &str) -> Option<&Transform> {
        self.get_transform(id)
    }
    fn get_mesh(&self, id: &str) -> Option<&Mesh> {
        self.get_mesh(id)
    }
    fn get_binding(&self, id: &str) -> Option<&MeshBinding> {
        self.get_binding(id)
    }
    fn get_scene_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.get_scene_binding(id)
    }
    fn get_blend_binding(&self, id: &str) -> Option<&BlendShapeBinding> {
        self.get_blend_binding(id)
    }
    fn get_blend_key_table(&self, id: &str) -> Option<&BlendShapeKeyTable> {
        self.get_blend_key_table(id)
    }
    fn get_blend_constraint(&self, id: &str) -> Option<&BlendShapeConstraint> {
        self.get_blend_constraint(id)
    }
    fn get_glue(&self, id: &str) -> Option<&Glue> {
        self.get_glue(id)
    }
    fn get_offscreen(&self, id: &str) -> Option<&Offscreen> {
        self.get_offscreen(id)
    }
    fn asset_order(&self) -> &[String] {
        self.asset_order()
    }
    fn parameter_order(&self) -> &[String] {
        self.parameter_order()
    }
    fn part_order(&self) -> &[String] {
        self.part_order()
    }
    fn transform_order(&self) -> &[String] {
        self.transform_order()
    }
    fn mesh_order(&self) -> &[String] {
        self.mesh_order()
    }
    fn scene_binding_order(&self) -> &[String] {
        self.scene_binding_order()
    }
    fn blend_binding_order(&self) -> &[String] {
        self.blend_binding_order()
    }
    fn glue_order(&self) -> &[String] {
        self.glue_order()
    }
    fn offscreen_order(&self) -> &[String] {
        self.offscreen_order()
    }
    fn binding_for_mesh(&self, id: &str) -> Option<&MeshBinding> {
        self.binding_for_mesh(id)
    }
    fn part_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.part_binding(id)
    }
    fn warp_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.warp_binding(id)
    }
    fn offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
        self.offscreen_for_part(id)
    }
    fn parent_offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
        self.parent_offscreen_for_part(id)
    }
    fn has_image_content(&self, id: &str) -> bool {
        self.has_image_content(id)
    }
    fn draw_order_groups(&self) -> Option<&[DrawOrderGroup]> {
        self.draw_order_groups()
    }
    fn sorted_parts(&self) -> Vec<String> {
        self.sorted_parts()
    }
    fn sorted_transforms(&self) -> Vec<String> {
        self.sorted_transforms()
    }
    fn prepared_evaluation(&self) -> Result<&super::PreparedEvaluation, &Status> {
        self.prepared_evaluation()
    }
    fn scene_projection(&self) -> Arc<SceneProjection> {
        self.scene_projection()
    }
}
impl EvaluationModel for crate::state::DocumentState {
    fn slider_motion(&self, id: &str) -> Option<&crate::document::MotionClipView> {
        self.motion(id)
    }
    fn ordered_program(&self) -> Result<Option<Arc<crate::function::FunctionProgram>>, Status> {
        if self.function_program().is_some() {
            self.function_snapshot().map(Some)
        } else {
            Ok(None)
        }
    }
    fn character_calls(&self) -> Option<&crate::state::DocumentState> {
        self.function_applications(crate::function::CHARACTER_INSTANCE)
            .next()
            .map(|_| self)
    }
    fn delta_rows(&self, id: &str) -> Option<DeltaRows<'_>> {
        let delta = self.delta_function(id)?;
        let crate::function::Target::Delta { target_id, .. } = &delta.application.target else {
            return None;
        };
        let links = delta.call.weights.as_ref()?;
        Some(DeltaRows {
            target: target_id,
            table: links.table.as_deref(),
            constraints: &links.constraints,
            mix: links.mix,
            rows: &delta.definition.rows,
        })
    }
    fn glue_view(&self, id: &str) -> Option<GlueView<'_>> {
        self.glue_view(id)
    }
    fn mesh_rows(&self, mesh: &str) -> Option<MeshRows<'_>> {
        let source = self.mesh_shape_for_target(mesh)?;
        (source.definition.axes.iter().any(|a| !a.unassigned)).then_some(MeshRows {
            id: &source.application.id,
            axes: GridAxes::Function(&source.definition.axes, &source.call),
            columns: source.columns(),
        })
    }
    fn scene_layout(&self, id: &str) -> Option<SceneLayout<'_>> {
        self.scene_function(id)
            .map(crate::state::SceneFunction::layout)
    }
    fn scene_samples(&self, target: &str) -> Option<SceneSamples<'_>> {
        self.scene_samples(target)
    }
    fn offscreen_view(&self, id: &str) -> Option<OffscreenView<'_>> {
        self.offscreen_view(id)
    }
    fn shared_rig(&self) -> Option<&Arc<crate::skeleton::Skeleton>> {
        self.shared_rig()
    }
    fn skeletal_motions(&self) -> impl Iterator<Item = &crate::skeleton::SkeletalMotion> {
        self.motion_order()
            .iter()
            .filter_map(|id| self.motion(id)?.skeletal.as_ref())
    }
    fn iter_active_blend_bindings_for_target<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = &'a BlendShapeBinding> {
        #[cfg(test)]
        INDEXED_BLEND_LOOKUPS.with(|calls| calls.set(calls.get() + 1));
        self.blend_binding_ids_for_target(id)
            .iter()
            .map(|key| self.blend_binding(key).unwrap())
            .filter(|binding| self.blend_binding_active(binding))
    }
    fn control_domain(&self, id: &str) -> Option<&ControlDomain> {
        self.character_input(id)
            .and_then(|(input, _)| match &input.domain {
                crate::function::Domain::Control(domain) => Some(domain),
                _ => None,
            })
    }
    fn get_part(&self, id: &str) -> Option<&Part> {
        self.part(id)
    }
    fn get_transform(&self, id: &str) -> Option<&Transform> {
        self.transform(id)
    }
    fn get_mesh(&self, id: &str) -> Option<&Mesh> {
        self.mesh(id)
    }
    fn get_binding(&self, id: &str) -> Option<&MeshBinding> {
        self.binding(id)
    }
    fn get_scene_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.scene_binding(id)
    }
    fn get_blend_binding(&self, id: &str) -> Option<&BlendShapeBinding> {
        self.blend_binding(id)
    }
    fn get_blend_key_table(&self, id: &str) -> Option<&BlendShapeKeyTable> {
        self.blend_key_table(id)
    }
    fn get_blend_constraint(&self, id: &str) -> Option<&BlendShapeConstraint> {
        self.blend_constraint(id)
    }
    fn get_glue(&self, id: &str) -> Option<&Glue> {
        self.glue(id)
    }
    fn get_offscreen(&self, id: &str) -> Option<&Offscreen> {
        self.offscreen(id)
    }
    fn asset_order(&self) -> &[String] {
        self.asset_order()
    }
    fn parameter_order(&self) -> &[String] {
        self.parameter_order()
    }
    fn part_order(&self) -> &[String] {
        self.part_order()
    }
    fn transform_order(&self) -> &[String] {
        self.transform_order()
    }
    fn mesh_order(&self) -> &[String] {
        self.mesh_order()
    }
    fn scene_binding_order(&self) -> &[String] {
        self.scene_binding_order()
    }
    fn blend_binding_order(&self) -> &[String] {
        self.blend_binding_order()
    }
    fn glue_order(&self) -> &[String] {
        self.glue_order()
    }
    fn offscreen_order(&self) -> &[String] {
        self.offscreen_order()
    }
    fn binding_for_mesh(&self, id: &str) -> Option<&MeshBinding> {
        self.binding_for_mesh(id)
    }
    fn part_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.part_binding(id)
    }
    fn warp_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.warp_binding(id)
    }
    fn offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
        self.offscreen_for_part(id)
    }
    fn parent_offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
        self.parent_offscreen_for_part(id)
    }
    fn has_image_content(&self, id: &str) -> bool {
        self.has_image_content(id)
    }
    fn draw_order_groups(&self) -> Option<&[DrawOrderGroup]> {
        self.draw_order_groups().as_deref()
    }
    fn sorted_parts(&self) -> Vec<String> {
        self.sorted_parts()
    }
    fn sorted_transforms(&self) -> Vec<String> {
        self.sorted_transforms()
    }
    fn prepared_evaluation(&self) -> Result<&super::PreparedEvaluation, &Status> {
        self.prepared_evaluation()
    }
    fn scene_projection(&self) -> Arc<SceneProjection> {
        self.scene_projection()
    }
}

// Preserve specialized lookups on the wrapped model as well as required methods.
macro_rules! forward_evaluation_model {
    () => {
        fn slider_motion(&self, id: &str) -> Option<&crate::document::MotionClipView> {
            self.as_ref().slider_motion(id)
        }
        fn ordered_program(&self) -> Result<Option<Arc<crate::function::FunctionProgram>>, Status> {
            self.as_ref().ordered_program()
        }
        fn rig_is_projection(&self) -> bool {
            self.as_ref().rig_is_projection()
        }
        fn character_calls(&self) -> Option<&crate::state::DocumentState> {
            self.as_ref().character_calls()
        }
        fn shared_rig(&self) -> Option<&Arc<crate::skeleton::Skeleton>> {
            self.as_ref().shared_rig()
        }
        fn skeletal_motions(&self) -> impl Iterator<Item = &crate::skeleton::SkeletalMotion> {
            self.as_ref().skeletal_motions()
        }
        fn iter_active_blend_bindings_for_target<'a>(
            &'a self,
            id: &'a str,
        ) -> impl Iterator<Item = &'a BlendShapeBinding> {
            self.as_ref().iter_active_blend_bindings_for_target(id)
        }
        fn control_domain(&self, id: &str) -> Option<&ControlDomain> {
            self.as_ref().control_domain(id)
        }
        fn get_part(&self, id: &str) -> Option<&Part> {
            self.as_ref().get_part(id)
        }
        fn get_transform(&self, id: &str) -> Option<&Transform> {
            self.as_ref().get_transform(id)
        }
        fn get_mesh(&self, id: &str) -> Option<&Mesh> {
            self.as_ref().get_mesh(id)
        }
        fn get_binding(&self, id: &str) -> Option<&MeshBinding> {
            self.as_ref().get_binding(id)
        }
        fn get_scene_binding(&self, id: &str) -> Option<&SceneBinding> {
            self.as_ref().get_scene_binding(id)
        }
        fn delta_rows(&self, id: &str) -> Option<DeltaRows<'_>> {
            self.as_ref().delta_rows(id)
        }
        fn get_blend_binding(&self, id: &str) -> Option<&BlendShapeBinding> {
            self.as_ref().get_blend_binding(id)
        }
        fn get_blend_key_table(&self, id: &str) -> Option<&BlendShapeKeyTable> {
            self.as_ref().get_blend_key_table(id)
        }
        fn get_blend_constraint(&self, id: &str) -> Option<&BlendShapeConstraint> {
            self.as_ref().get_blend_constraint(id)
        }
        fn glue_view(&self, id: &str) -> Option<GlueView<'_>> {
            self.as_ref().glue_view(id)
        }
        fn get_glue(&self, id: &str) -> Option<&Glue> {
            self.as_ref().get_glue(id)
        }
        fn mesh_rows(&self, mesh: &str) -> Option<MeshRows<'_>> {
            self.as_ref().mesh_rows(mesh)
        }
        fn scene_layout(&self, id: &str) -> Option<SceneLayout<'_>> {
            self.as_ref().scene_layout(id)
        }
        fn scene_samples(&self, target: &str) -> Option<SceneSamples<'_>> {
            self.as_ref().scene_samples(target)
        }
        fn offscreen_view(&self, id: &str) -> Option<OffscreenView<'_>> {
            self.as_ref().offscreen_view(id)
        }
        fn get_offscreen(&self, id: &str) -> Option<&Offscreen> {
            self.as_ref().get_offscreen(id)
        }
        fn asset_order(&self) -> &[String] {
            self.as_ref().asset_order()
        }
        fn parameter_order(&self) -> &[String] {
            self.as_ref().parameter_order()
        }
        fn part_order(&self) -> &[String] {
            self.as_ref().part_order()
        }
        fn transform_order(&self) -> &[String] {
            self.as_ref().transform_order()
        }
        fn mesh_order(&self) -> &[String] {
            self.as_ref().mesh_order()
        }
        fn scene_binding_order(&self) -> &[String] {
            self.as_ref().scene_binding_order()
        }
        fn blend_binding_order(&self) -> &[String] {
            self.as_ref().blend_binding_order()
        }
        fn glue_order(&self) -> &[String] {
            self.as_ref().glue_order()
        }
        fn offscreen_order(&self) -> &[String] {
            self.as_ref().offscreen_order()
        }
        fn binding_for_mesh(&self, id: &str) -> Option<&MeshBinding> {
            self.as_ref().binding_for_mesh(id)
        }
        fn part_binding(&self, id: &str) -> Option<&SceneBinding> {
            self.as_ref().part_binding(id)
        }
        fn warp_binding(&self, id: &str) -> Option<&SceneBinding> {
            self.as_ref().warp_binding(id)
        }
        fn offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
            self.as_ref().offscreen_for_part(id)
        }
        fn parent_offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
            self.as_ref().parent_offscreen_for_part(id)
        }
        fn has_image_content(&self, id: &str) -> bool {
            self.as_ref().has_image_content(id)
        }
        fn draw_order_groups(&self) -> Option<&[DrawOrderGroup]> {
            self.as_ref().draw_order_groups()
        }
        fn sorted_parts(&self) -> Vec<String> {
            self.as_ref().sorted_parts()
        }
        fn sorted_transforms(&self) -> Vec<String> {
            self.as_ref().sorted_transforms()
        }
        fn prepared_evaluation(&self) -> Result<&super::PreparedEvaluation, &Status> {
            self.as_ref().prepared_evaluation()
        }
        fn scene_projection(&self) -> Arc<SceneProjection> {
            self.as_ref().scene_projection()
        }
        fn evaluation_revision(&self) -> u64 {
            self.as_ref().evaluation_revision()
        }
        fn initialized(&self) -> bool {
            self.as_ref().initialized()
        }
        fn vertex_slot(&self, mesh: &str, vertex: VertexId) -> Option<usize> {
            self.as_ref().vertex_slot(mesh, vertex)
        }
    };
}

impl<T: EvaluationModel> EvaluationModel for Arc<T> {
    forward_evaluation_model!();
}

impl<T: EvaluationModel + Clone> EvaluationModel for std::borrow::Cow<'_, T> {
    forward_evaluation_model!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DocumentState;
    use std::borrow::Cow;

    #[test]
    fn blend_binding_index_is_called_through_wrappers() {
        let state = DocumentState::new(
            "00000000-0000-4000-8000-000000000001",
            ModelSetup::default(),
        )
        .unwrap();
        INDEXED_BLEND_LOOKUPS.with(|calls| calls.set(0));
        let arc = Arc::new(state.clone());
        let borrowed = Cow::Borrowed(&state);
        let owned = Cow::<DocumentState>::Owned(state.clone());
        assert_eq!(arc.iter_active_blend_bindings_for_target("").count(), 0);
        assert_eq!(
            borrowed.iter_active_blend_bindings_for_target("").count(),
            0
        );
        assert_eq!(owned.iter_active_blend_bindings_for_target("").count(), 0);
        INDEXED_BLEND_LOOKUPS.with(|calls| assert_eq!(calls.get(), 3));
    }
}
