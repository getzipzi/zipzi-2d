use super::*;
use crate::deformers::{rotation_parent_angle, PsmVec2};
use crate::PreciseVec2;
use std::collections::HashSet;
mod bake;
mod bone;
mod keep_children;
mod residual;
mod warp;
use residual::ParentResidual;

pub use zipzi_contract::document::{ReparentContext, ReparentEdit, ReparentStrategy};

#[derive(Debug, Clone)]
pub struct ReparentChanges {
    pub(crate) baked: bool,
    pub(crate) report: ConversionReport,
    pub(crate) delta: crate::model_validation::organization::Delta,
    pub(crate) affected: Vec<String>,
    pub(crate) guarantee: ReparentGuarantee,
    pub(crate) cost: ConversionWork,
}
// A Warp contributes a local basis for points and independently forwards
// the signed scale of its nearest bone. Keep these two quantities separate.
#[derive(Clone, Copy)]
struct ParentMap {
    origin: PreciseVec2,
    basis: [Vec2; 2],
    scale: f32,
    warp: bool,
    residual: ParentResidual,
}
impl ParentMap {
    fn identity() -> Self {
        Self {
            origin: PreciseVec2::default(),
            basis: [Vec2::new(1., 0.), Vec2::new(0., 1.)],
            scale: 1.,
            warp: false,
            residual: ParentResidual::default(),
        }
    }
    fn direction(self) -> f32 {
        rotation_parent_angle(
            !self.warp,
            |p| {
                let q = Self {
                    origin: PreciseVec2::default(),
                    ..self
                }
                .point(Vec2::new(p.x, p.y));
                PsmVec2::new(q.x, q.y)
            },
            &mut PsmVec2::default(),
        )
    }
    fn point(self, p: Vec2) -> Vec2 {
        let [x, y] = self.basis;
        Vec2::new(
            (self.origin.x + f64::from(x.x) * f64::from(p.x) + f64::from(y.x) * f64::from(p.y))
                as f32,
            (self.origin.y + f64::from(x.y) * f64::from(p.x) + f64::from(y.y) * f64::from(p.y))
                as f32,
        )
    }
    fn inverse(self, p: Vec2) -> Result<Vec2, Status> {
        let linear = Self {
            origin: PreciseVec2::default(),
            ..self
        };
        let x = linear.point(Vec2::new(1.0, 0.0));
        let y = linear.point(Vec2::new(0.0, 1.0));
        let (a, b, c, d) = (
            f64::from(x.x),
            f64::from(y.x),
            f64::from(x.y),
            f64::from(y.y),
        );
        let det = a * d - b * c;
        if !det.is_finite() || det == 0.0 {
            return Err(Status::error(
                "SINGULAR_PARENT",
                "A unique inverse is required",
            ));
        }
        let px = f64::from(p.x) - self.origin.x;
        let py = f64::from(p.y) - self.origin.y;
        let result = Vec2::new(
            ((d * px - b * py) / det) as f32,
            ((a * py - c * px) / det) as f32,
        );
        crate::geometry::validate_positions(&[result]).into_result()?;
        Ok(result)
    }
}

fn motion_space_error(id: &str, property: &str, clip: &str, track: &str) -> Status {
    // Keep the reference path on its own line for localized editor messages.
    Status::error(
        "REPARENT_MOTION_SPACE",
        format!(
            "Motion {clip} -> Track {track} -> {id} · {property}\n\
             A motion track uses the current local axes. Move the track or keep those axes unchanged."
        ),
    )
}

impl Model<'_> {
    /// Both reparent and keep-children write a new local basis. A frozen skin
    /// reference can only be introduced on the initial move from model space.
    fn check_mesh_space_change(
        &self,
        mesh: &Mesh,
        allow_first_reference: bool,
    ) -> Result<(), Status> {
        let id = &mesh.id;
        if mesh.skinning.is_some() && (mesh.parent_id.is_some() || !allow_first_reference) {
            return Err(Status::error(
                "SKINNING_REQUIRES_REFERENCE",
                format!("{id}: unbind the mesh before changing its frozen parent space"),
            ));
        }
        if mesh.has_frame_positions()
            || self
                .content
                .rig
                .and_then(|rig| rig.slot_member(id))
                .is_some_and(|(_, member)| {
                    crate::evaluation::EvaluationModel::member_has_animated_positions(self, member)
                })
        {
            return Err(Status::error("ATTACHMENT_OWNS_GEOMETRY",
                format!("{id}: sequence positions or attachment deform keys require the original geometry space")));
        }
        Ok(())
    }

    /// A constant translation leaves local offsets intact. Otherwise a
    /// preservation plan would have to rewrite every affected motion key.
    /// Influence offsets are already in the influence bone's local frame.
    fn check_offset_tracks(&self, id: &str, control: &ConversionControl) -> Result<(), Status> {
        for clip in self.motion_order() {
            control.checkpoint()?;
            let Some(motion) = &self.get_motion(clip).unwrap().skeletal else {
                continue;
            };
            let channel = &motion.channels;
            let track = if let Some(t) = channel.warps.get(id) {
                Some(("WarpPoints", &t.id))
            } else {
                channel
                    .deforms
                    .get(id)
                    .filter(|t| t.keys.iter().any(|k| k.vertex_offsets.is_some()))
                    .map(|t| ("MeshGeometry", &t.id))
            };
            if let Some((property, track)) = track {
                return Err(motion_space_error(id, property, clip, track));
            }
        }
        Ok(())
    }

    pub(crate) fn reparent_drivers(&self, id: &str) -> Result<Vec<String>, Status> {
        if let Some(rig) = self
            .content
            .rig
            .filter(|_| self.content.bones.contains_key(id))
        {
            let slot = rig
                .bones
                .iter()
                .position(|bone| bone.id == id)
                .expect("bone parent");
            return crate::evaluation::bones::world_parameters(self, slot);
        }
        let mut out = Vec::new();
        if let Some(b) = self.binding_for_mesh(id) {
            out.extend(
                b.axes
                    .iter()
                    .filter(|a| !a.parameter_id.is_empty())
                    .map(|a| a.parameter_id.clone()),
            );
        }
        for b in self.bindings_for_scene(id) {
            out.extend(
                b.axes
                    .iter()
                    .filter(|a| !a.parameter_id.is_empty())
                    .map(|a| a.parameter_id.clone()),
            );
        }
        for b in self.iter_active_blend_bindings_for_target(id) {
            out.push(
                self.get_blend_key_table(&b.key_table_id)
                    .unwrap()
                    .parameter_id
                    .clone(),
            );
            out.extend(
                b.constraint_ids
                    .iter()
                    .map(|id| self.get_blend_constraint(id).unwrap().parameter_id.clone()),
            );
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
    fn validate_reparent_context(
        &self,
        edit: &ReparentEdit,
        changing: &[String],
    ) -> Result<Option<ReparentContext>, Status> {
        if edit.strategy == ReparentStrategy::KeepLocalData {
            return Ok(None);
        }
        let mut c = edit.context.clone().ok_or_else(|| {
            Status::error(
                "REPARENT_CONTEXT_REQUIRED",
                "Capture explicit native parameter inputs and edit time",
            )
        })?;
        if !c.edit_time_seconds.is_finite() || c.edit_time_seconds < 0. {
            return Err(Status::error(
                "INVALID_EDIT_TIME",
                "Expected finite nonnegative time",
            ));
        }
        if edit.strategy == ReparentStrategy::PreserveEditState && !c.parameter_domain.is_empty() {
            return Err(Status::error(
                "UNEXPECTED_PARAMETER_DOMAIN",
                "Edit state has fixed parameter values only",
            ));
        }
        let mut seen = HashSet::new();
        for d in &c.parameter_domain {
            let p = self
                .get_parameter(&d.parameter_id)
                .ok_or_else(|| Status::error("MISSING_PARAMETER", &d.parameter_id))?;
            if !seen.insert(&d.parameter_id)
                || !d.minimum.is_finite()
                || !d.maximum.is_finite()
                || d.minimum > d.maximum
                || d.minimum < p.minimum
                || d.maximum > p.maximum
            {
                return Err(Status::error("INVALID_PARAMETER_DOMAIN", &d.parameter_id));
            }
            let midpoint = (f64::from(d.minimum) * 0.5 + f64::from(d.maximum) * 0.5) as f32;
            c.parameter_values
                .entry(d.parameter_id.clone())
                .or_insert(midpoint);
        }
        for (id, &v) in &c.parameter_values {
            let p = self
                .get_parameter(id)
                .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?;
            if !v.is_finite()
                || v < p.minimum
                || v > p.maximum
                || c.parameter_domain
                    .iter()
                    .any(|d| d.parameter_id == *id && (v < d.minimum || v > d.maximum))
            {
                return Err(Status::error("INVALID_EDIT_PARAMETER", id));
            }
        }
        let mut pending: Vec<_> = changing
            .iter()
            .map(|s| s.as_str())
            .chain(std::iter::once(edit.parent_id.as_str()))
            .collect();
        let mut visited = HashSet::new();
        while let Some(id) = pending.pop() {
            if id.is_empty() || !visited.insert(id) {
                continue;
            }
            for p in self.reparent_drivers(id)? {
                if !c.parameter_values.contains_key(&p) {
                    return Err(Status::error("MISSING_EDIT_PARAMETER", p));
                }
            }
            if let Some(m) = self.get_mesh(id) {
                pending.push(m.parent());
            }
            if let Some(p) = self.scene_deformer_parent(id) {
                pending.push(p);
            }
        }
        Ok(Some(c))
    }
    fn needs_fixed_parent_frames(&self, edit: &ReparentEdit, changing: &[String]) -> bool {
        edit.strategy == ReparentStrategy::PreserveParameterDomain
            && !changing.iter().all(|id| {
                self.shares_parent_translation(
                    self.scene_deformer_parent(id).unwrap(),
                    &edit.parent_id,
                )
            })
    }

    fn destination_map(
        &self,
        id: &str,
        context: &ReparentContext,
        domain: bool,
        evaluate: bool,
        changing: &[String],
    ) -> Result<ParentMap, Status> {
        if !domain
            && changing
                .iter()
                .all(|key| self.get_mesh(key).is_some_and(|m| m.skinning.is_some()))
            && self.get_transform(id).is_some()
        {
            let mut map = self.reparent_parent_map("", context, false, false)?;
            if evaluate {
                let space =
                    crate::evaluation::MeshParentSpace::new(self, id, &context.parameter_values)?;
                if !space.affine() {
                    return Err(Status::error("NONLINEAR_PARENT_UNPROVEN", id));
                }
                let [x, y, a, b, c, d] = space.skin_reference(id)?.map(|v| v as f32);
                map.origin = PreciseVec2::new(x.into(), y.into());
                map.basis = [Vec2::new(a, b), Vec2::new(c, d)];
                map.warp = true;
                map.scale = space.inherited_scale();
            }
            return Ok(map);
        }
        self.reparent_parent_map(id, context, domain, evaluate)
    }
    fn reparent_parent_map(
        &self,
        id: &str,
        context: &ReparentContext,
        domain: bool,
        evaluate_driven: bool,
    ) -> Result<ParentMap, Status> {
        let mut cursor = id;
        let mut chain = Vec::new();
        let mut map = ParentMap::identity();
        while !cursor.is_empty() {
            if domain {
                for parameter in self.reparent_drivers(cursor)? {
                    if context
                        .parameter_domain
                        .iter()
                        .any(|d| d.parameter_id == parameter && d.minimum != d.maximum)
                    {
                        return Err(Status::error(
                            "PARAMETER_DOMAIN_UNPROVEN",
                            format!("{cursor}: ancestor depends on varying parameter {parameter}"),
                        ));
                    }
                }
            }
            if self.content.bones.contains_key(cursor) {
                if evaluate_driven || self.reparent_drivers(cursor)?.is_empty() {
                    let w = crate::evaluation::bones::bone_world_at(
                        self,
                        cursor,
                        &context.parameter_values,
                    )?
                    .ok_or_else(|| Status::error("MISSING_BONE", cursor))?;
                    let axis = |[x, y]: [f64; 2]| Vec2::new(x as f32, y as f32);
                    map.basis = [axis(w.x_axis), axis(w.y_axis)];
                    map.scale = w.uniform_scale();
                    map.origin = PreciseVec2::new(w.origin[0], w.origin[1]);
                    map.inverse(Vec2::default())?;
                }
                break;
            }
            let t = self
                .get_transform(cursor)
                .ok_or_else(|| Status::error("MISSING_TRANSFORM", cursor))?;
            if t.warp_skinning.is_some()
                || self.warp_binding(cursor).is_some()
                || !self.blend_bindings_for_target(cursor).is_empty()
            {
                return Err(Status::error("NONLINEAR_PARENT_UNPROVEN", cursor));
            }
            chain.push(t);
            cursor = t.parent();
            if chain.len() > self.transform_order().len() {
                return Err(Status::error("RELATION_CYCLE", id));
            }
        }
        for t in chain.into_iter().rev() {
            map = ParentMap::warp(&t.warp, map).map_err(|e| {
                if e.code == "NONLINEAR_WARP_PRESERVATION_UNPROVEN" {
                    Status::error("NONLINEAR_PARENT_UNPROVEN", &t.id)
                } else {
                    e
                }
            })?;
        }
        Ok(map)
    }
    /// Cheap structural/driver preflight: no geometry, Cartesian forms, candidate
    /// document, or runtime frame is constructed. A successful preservation query
    /// still needs a conversion plan to check capacity and the numeric error bound.
    pub fn reparent_support(&self, edit: &ReparentEdit) -> Result<ReparentSupport, Status> {
        let (sources, changing, _) =
            self.prepare_reparent(edit, &ConversionControl::default(), true)?;
        let hierarchy = self.reparent_placement(&sources, edit)?;
        Ok(if changing.is_empty() && hierarchy.is_none() {
            ReparentSupport::NoChange
        } else if changing.is_empty() || edit.strategy == ReparentStrategy::KeepLocalData {
            ReparentSupport::Available
        } else {
            ReparentSupport::RequiresConversionPlan
        })
    }
    /// Recompute eligibility before coordinate conversion. This also covers
    /// reverse references from other branches, skins and inactive constraints.
    pub(crate) fn validate_parent_dependencies<'a>(
        &self,
        moving: impl IntoIterator<Item = &'a str>,
        dest: Option<&crate::SpaceParentId>,
    ) -> Result<(), Status> {
        let Some(rig) = self.content.rig else {
            return Ok(());
        };
        let changing: HashSet<_> = moving.into_iter().collect();
        let edge = |id: &str| {
            if changing.contains(id) {
                dest.map(Into::into)
            } else {
                self.get_transform(id)
                    .and_then(|t| t.parent_id.as_ref())
                    .or_else(|| self.content.bones.get(id)?.bone.parent_id.as_ref())
                    .map(Into::into)
            }
        };
        let graph = zipzi_eval::GeometryOrder::prepare(
            rig.bones.iter().map(|b| (b.id.as_str(), edge(&b.id))),
            self.transform_order()
                .iter()
                .map(|id| (id.as_str(), edge(id))),
        )?;
        if graph.early().len() == rig.bones.len() {
            return Ok(());
        }
        let mut check = graph.dependencies();
        check.rig(rig)?;
        // A slider can write a descendant with no explicit entry in
        // RigConstraint::bones. Check both timeline and mapped outputs.
        use crate::skeleton::ConstraintKind;
        for c in &rig.constraints {
            if !matches!(c.kind, ConstraintKind::Slider { .. }) {
                continue;
            }
            for (output, bone, _) in self.bone_motion_outputs(&c.target) {
                check.slider_output(&c.id, &c.target, output, bone)?;
            }
        }
        for id in self.transform_order() {
            if let Some(s) = &self.get_transform(id).unwrap().warp_skinning {
                check.skinning(id, &s.binding)?;
            }
        }
        for id in self.mesh_order() {
            if let Some(s) = &self.get_mesh(id).unwrap().skinning {
                check.skinning(id, s)?;
            }
        }
        check.finish()
    }

    fn prepare_reparent(
        &self,
        edit: &ReparentEdit,
        control: &ConversionControl,
        check_locks: bool,
    ) -> Result<(Vec<String>, Vec<String>, Option<ReparentContext>), Status> {
        if edit.strategy != ReparentStrategy::KeepLocalData
            && (!edit.tolerance.is_finite()
                || edit.tolerance <= 0.0
                || !edit.relative_tolerance.is_finite()
                || edit.relative_tolerance < 0.0)
        {
            return Err(Status::error(
                "INVALID_TOLERANCE",
                "A finite positive model-space tolerance is required",
            ));
        }
        if !edit.parent_id.is_empty()
            && self.get_transform(&edit.parent_id).is_none()
            && !self.content.bones.contains_key(&edit.parent_id)
        {
            return Err(Status::error("MISSING_TRANSFORM", &edit.parent_id));
        }
        if check_locks {
            self.authoring_unlocked(&edit.parent_id)?;
        }
        let selected: HashSet<_> = edit.sources.iter().cloned().collect();
        if selected.len() != edit.sources.len() {
            return Err(Status::error("DUPLICATE_SOURCE", "Select each source once"));
        }
        for id in &edit.sources {
            control.checkpoint()?;
            if self.scene_deformer_parent(id).is_none() {
                return Err(Status::error("INVALID_REPARENT_SOURCE", id));
            }
            if check_locks {
                self.authoring_unlocked(id)?;
            }
        }
        let parent_of = |id: &str| self.scene_deformer_parent(id).unwrap_or("");
        let contained = |id: &str| {
            let mut parent = parent_of(id);
            while !parent.is_empty() {
                if selected.contains(parent) {
                    return true;
                }
                parent = parent_of(parent);
            }
            false
        };
        // Canonical document projection order, independent of selection order.
        let mut seen_sources = HashSet::new();
        let sources: Vec<_> = self
            .hierarchy_order()
            .deformation
            .iter()
            .chain(self.transform_order())
            .chain(self.spatial_bone_ids())
            .chain(self.mesh_order())
            .filter(|id| {
                selected.contains(*id) && !contained(id) && seen_sources.insert((*id).clone())
            })
            .cloned()
            .collect();
        for id in &sources {
            let mut parent = edit.parent_id.as_str();
            while !parent.is_empty() {
                if parent == id {
                    return Err(Status::error("RELATION_CYCLE", id));
                }
                parent = parent_of(parent);
            }
        }
        // Lock validation covers all descendants and their owned bindings,
        // including those omitted from the normalized multi-selection.
        for id in self
            .transform_order()
            .iter()
            .chain(self.spatial_bone_ids())
            .chain(self.mesh_order())
        {
            control.checkpoint()?;
            let mut parent = id.as_str();
            let mut affected = false;
            while !parent.is_empty() {
                affected |= sources.iter().any(|s| s == parent);
                parent = parent_of(parent);
            }
            if affected && check_locks {
                self.authoring_unlocked(id)?;
                if let Some(b) = self.binding_for_mesh(id) {
                    self.authoring_unlocked(&b.id)?;
                }
                for b in self.bindings_for_scene(id) {
                    self.authoring_unlocked(&b.id)?;
                }
                for b in self.blend_bindings_for_target(id) {
                    self.authoring_unlocked(&b.id)?;
                }
            }
        }
        let changing: Vec<_> = sources
            .iter()
            .filter(|id| parent_of(id) != edit.parent_id)
            .cloned()
            .collect();
        for id in &changing {
            if self
                .get_transform(id)
                .is_some_and(|t| t.warp_skinning.is_some())
            {
                return Err(Status::error("WARP_UNBIND_BEFORE_REPARENT", id));
            }
            if let Some(mesh) = self.get_mesh(id) {
                self.check_mesh_space_change(
                    mesh,
                    !edit.parent_id.is_empty() && edit.strategy != ReparentStrategy::KeepLocalData,
                )?;
            }
        }
        if !changing.is_empty() {
            let dest = self.resolve_space_parent(&edit.parent_id);
            self.validate_parent_dependencies(changing.iter().map(String::as_str), dest.as_ref())?;
        }
        let context = self.validate_reparent_context(edit, &changing)?;
        if edit.strategy != ReparentStrategy::KeepLocalData && !changing.is_empty() {
            let context = context.as_ref().unwrap();
            let domain = self.needs_fixed_parent_frames(edit, &changing);
            for id in &changing {
                let support = self.reparent_parent_map(
                    self.scene_deformer_parent(id).unwrap(),
                    context,
                    domain,
                    false,
                );
                if let Err(status) = support {
                    if !self.can_bake_reparent_source(edit, id, &status) {
                        return Err(status);
                    }
                }
            }
            match self.destination_map(&edit.parent_id, context, domain, false, &changing) {
                Ok(destination) if self.content.bones.contains_key(&edit.parent_id) => {
                    destination.inverse(Vec2::default())?;
                }
                Err(e) if !self.can_invert_destination(edit, &changing, &e) => return Err(e),
                _ => {}
            }
        }
        Ok((sources, changing, context))
    }

    pub fn plan_reparent_with_control(
        &self,
        edit: ReparentEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ReparentChanges, Status> {
        control.checkpoint()?;
        self.plan_reparent_with_access(edit, limits, control, true)
    }
    // The deletion planner validates the exact final write set, including locks
    // on converted bindings/samples. Read-only destinations and unchanged
    // descendants must not be locked merely because ordinary reparent checks them.
    pub(crate) fn deletion_reparent_supported(&self, edit: &ReparentEdit) -> Result<(), Status> {
        self.prepare_reparent(edit, &ConversionControl::default(), false)
            .map(|_| ())
    }
    pub(crate) fn plan_deletion_reparent(
        &self,
        edit: ReparentEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ReparentChanges, Status> {
        self.plan_reparent_with_access(edit, limits, control, false)
    }
    fn plan_reparent_with_access(
        &self,
        edit: ReparentEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
        check_locks: bool,
    ) -> Result<ReparentChanges, Status> {
        let (sources, changing, context) = self.prepare_reparent(&edit, control, check_locks)?;
        let hierarchy = self.reparent_placement(&sources, &edit)?;
        // Compensate the first bone below a moved Warp on each branch.
        let mut written = changing.clone();
        if edit.strategy != ReparentStrategy::KeepLocalData {
            for id in self.spatial_bone_ids() {
                if changing.contains(id) {
                    continue;
                }
                let mut parent = self.scene_deformer_parent(id).unwrap();
                while let Some(t) = self.get_transform(parent) {
                    if changing.iter().any(|root| root == parent) {
                        written.push(id.clone());
                        break;
                    }
                    parent = t.parent();
                }
            }
        }
        let point_count = written.iter().try_fold(0usize, |count, id| {
            let Some(m) = self.get_mesh(id) else {
                let forms = self
                    .bindings_for_scene(id)
                    .map(|b| b.track.len())
                    .sum::<usize>();
                let forms = self
                    .blend_bindings_for_target(id)
                    .iter()
                    .try_fold(forms, |n, b| {
                        n.checked_add(b.keyforms.len())
                            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", id))
                    })?;
                let points = self.get_transform(id).map_or(8, |t| {
                    let w = &t.warp;
                    w.points.len() + w.bezier.as_ref().map_or(0, |b| b.nodes.len() * 5)
                });
                return (forms + 1)
                    .checked_mul(points)
                    .and_then(|n| n.checked_add(count))
                    .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", id));
            };
            if edit.strategy == ReparentStrategy::KeepLocalData {
                return count
                    .checked_add(1)
                    .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", &m.id));
            }
            let forms = self.binding_for_mesh(&m.id).map_or(0, |b| b.columns.len());
            let forms = self
                .blend_bindings_for_target(&m.id)
                .iter()
                .try_fold(forms, |n, b| {
                    n.checked_add(b.keyforms.len())
                        .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", &m.id))
                })?;
            m.base_positions
                .len()
                .checked_mul(forms + 1)
                .and_then(|n| n.checked_add(count))
                .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", &m.id))
        })?;
        let mut payload = point_count
            .checked_mul(std::mem::size_of::<Vec2>() * 2 + 64)
            .ok_or_else(|| {
                Status::error("AUTHORING_CAPACITY_OVERFLOW", "Mesh conversion payload")
            })?;
        let verify_geometry =
            edit.strategy != ReparentStrategy::KeepLocalData && !changing.is_empty();
        if verify_geometry {
            // Native before/after verification retains two complete geometry frames.
            for id in self.mesh_order() {
                payload = self
                    .get_mesh(id)
                    .unwrap()
                    .base_positions
                    .len()
                    .checked_mul(8 * std::mem::size_of::<Vec2>())
                    .and_then(|n| payload.checked_add(n))
                    .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", id))?;
            }
            for id in self.transform_order() {
                let points = self.get_transform(id).unwrap().warp.points.len();
                payload = points
                    .checked_mul(8 * std::mem::size_of::<Vec2>())
                    .and_then(|n| payload.checked_add(n))
                    .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", id))?;
            }
        }
        if let Some(order) = &hierarchy {
            payload = order
                .organization
                .iter()
                .chain(&order.deformation)
                .chain(&order.glues)
                .try_fold(payload, |bytes, id| {
                    bytes
                        .checked_add(std::mem::size_of::<String>())
                        .and_then(|n| n.checked_add(id.len()))
                        .ok_or_else(|| {
                            Status::error(
                                "AUTHORING_CAPACITY_OVERFLOW",
                                "Reparent hierarchy payload",
                            )
                        })
                })?;
        }
        let mut combinations = if edit.strategy == ReparentStrategy::KeepLocalData {
            1
        } else {
            written
                .iter()
                .map(|id| {
                    self.binding_for_mesh(id).map_or_else(
                        || {
                            self.bindings_for_scene(id)
                                .map(|b| b.track.len())
                                .max()
                                .unwrap_or(1)
                        },
                        |b| b.columns.len(),
                    )
                })
                .max()
                .unwrap_or(1)
                .max(1)
        };
        // Parent poses also expand ordinary Cartesian selections. Budget them
        // before sampling any driven ancestor, even for an unbound source Mesh.
        if edit.strategy != ReparentStrategy::KeepLocalData && !changing.is_empty() {
            let mut visited = HashSet::new();
            for parent in changing
                .iter()
                .map(|id| self.scene_deformer_parent(id).unwrap())
                .chain(std::iter::once(edit.parent_id.as_str()))
            {
                let mut parent = parent;
                while !parent.is_empty() && visited.insert(parent) {
                    control.checkpoint()?;
                    for b in self
                        .bindings_for_scene(parent)
                        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
                    {
                        combinations = combinations.max(b.track.len());
                        payload = b
                            .track
                            .len()
                            .checked_mul(
                                2 * (std::mem::size_of::<usize>() + std::mem::size_of::<f32>()),
                            )
                            .and_then(|n| payload.checked_add(n))
                            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", parent))?;
                    }
                    parent = self.scene_deformer_parent(parent).unwrap_or("");
                }
            }
        }
        let cost = limits.check_conversion(combinations, payload)?;
        let mut affected = changing.clone();
        if hierarchy.is_some() {
            affected.extend(sources.iter().cloned());
        }
        // A transform move changes the coordinate context of its entire subtree,
        // including bindings that KeepLocalData leaves byte-for-byte intact.
        for id in self
            .transform_order()
            .iter()
            .chain(self.spatial_bone_ids())
            .chain(self.mesh_order())
        {
            control.checkpoint()?;
            let mut parent = id.as_str();
            let mut in_subtree = false;
            while !parent.is_empty() {
                if changing.iter().any(|root| root == parent) {
                    in_subtree = true;
                    break;
                }
                parent = self.scene_deformer_parent(parent).unwrap_or("");
            }
            if in_subtree {
                affected.push(id.clone());
                if let Some(b) = self.binding_for_mesh(id) {
                    affected.push(b.id.clone());
                }
                for b in self.bindings_for_scene(id) {
                    affected.push(b.id.clone());
                }
                affected.extend(
                    self.blend_bindings_for_target(id)
                        .iter()
                        .map(|b| b.id.clone()),
                );
            }
        }
        affected.sort();
        affected.dedup();
        let cost = self.conversion_report_cost(&affected, cost, limits)?;
        control.checkpoint()?;
        let mut per_bone = std::collections::HashMap::new();
        let fixed_frames = self.needs_fixed_parent_frames(&edit, &changing);
        let destination = if verify_geometry {
            let ctx = context.as_ref().unwrap();
            match self.destination_map(&edit.parent_id, ctx, fixed_frames, true, &changing) {
                Ok(map) => Some(map),
                Err(e) if self.can_invert_destination(&edit, &changing, &e) => {
                    per_bone =
                        self.bone_destination_maps(&edit.parent_id, &changing, ctx, control)?;
                    None
                }
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let mut meshes = Vec::new();
        let mut bindings = Vec::new();
        let mut transforms = Vec::new();
        let mut bones = Vec::new();
        let mut scene_bindings = Vec::new();
        let mut blend_bindings = Vec::new();
        let mut baked_sources = Vec::new();
        let mut measured_error = 0.0f64;
        let mut magnitude = 1.0f64;
        let mut max_axes = 0;
        for id in &changing {
            control.checkpoint()?;
            let new_map = destination.or_else(|| per_bone.get(id).copied());
            if per_bone.contains_key(id) {
                baked_sources.push(id.clone());
            }
            if let Some(m) = self.get_mesh(id) {
                let mut mesh = m.clone();
                if let Some(new_map) = new_map {
                    let old_map = match self.reparent_parent_map(
                        m.parent(),
                        context.as_ref().unwrap(),
                        fixed_frames,
                        true,
                    ) {
                        Ok(map) => map,
                        Err(status) if self.can_bake_reparent_source(&edit, id, &status) => {
                            self.check_offset_tracks(id, control)?;
                            let baked = self.bake_mesh_parent(
                                id,
                                &edit.parent_id,
                                new_map,
                                context.as_ref().unwrap(),
                                control,
                            )?;
                            meshes.push(baked.mesh);
                            bindings.extend(baked.binding);
                            blend_bindings.extend(baked.blends);
                            baked_sources.push(id.clone());
                            continue;
                        }
                        Err(status) => return Err(status),
                    };
                    if old_map.basis != new_map.basis {
                        self.check_offset_tracks(id, control)?;
                    }
                    let mut convert = |points: &mut [Vec2]| -> Result<(), Status> {
                        for chunk in points.chunks_mut(256) {
                            control.checkpoint()?;
                            for point in chunk {
                                let world = old_map.point(*point);
                                let old_linear = ParentMap {
                                    origin: PreciseVec2::default(),
                                    ..old_map
                                }
                                .point(*point);
                                magnitude = magnitude.max(
                                    f64::from(old_linear.x).abs() + f64::from(old_linear.y).abs(),
                                );
                                *point = new_map.inverse(world)?;
                                let after = new_map.point(*point);
                                measured_error = measured_error.max(
                                    (f64::from(after.x) - f64::from(world.x))
                                        .hypot(f64::from(after.y) - f64::from(world.y)),
                                );
                                magnitude = magnitude
                                    .max(f64::from(world.x).abs() + f64::from(world.y).abs());
                                // Also bound intermediate products before translation,
                                // so cancellation at a large origin cannot hide error.
                                let linear = ParentMap {
                                    origin: PreciseVec2::default(),
                                    ..new_map
                                }
                                .point(*point);
                                magnitude = magnitude
                                    .max(f64::from(linear.x).abs() + f64::from(linear.y).abs());
                            }
                        }
                        Ok(())
                    };
                    convert(&mut mesh.base_positions)?;
                    if let Some(b) = self.binding_for_mesh(id) {
                        let mut binding = b.clone();
                        max_axes = max_axes.max(
                            binding
                                .axes
                                .iter()
                                .filter(|a| !a.parameter_id.is_empty() && a.keys.len() > 1)
                                .count(),
                        );
                        for points in binding.columns.position_rows_mut() {
                            convert(points)?;
                        }
                        self.canonicalize_binding(&mut binding).into_result()?;
                        bindings.push(binding);
                    }
                    for b in self.blend_bindings_for_target(id) {
                        let mut next = b.clone();
                        if let crate::DeltaKeyforms::Mesh(forms) = &mut next.keyforms {
                            let old_linear = ParentMap {
                                origin: PreciseVec2::default(),
                                ..old_map
                            };
                            let new_linear = ParentMap {
                                origin: PreciseVec2::default(),
                                ..new_map
                            };
                            let mut delta_magnitude = 0.0f64;
                            let mut delta_error = 0.0f64;
                            for f in forms {
                                control.checkpoint()?;
                                for chunk in f.positions.chunks_mut(256) {
                                    control.checkpoint()?;
                                    for p in chunk {
                                        let world = old_linear.point(*p);
                                        *p = new_linear.inverse(world)?;
                                        let after = new_linear.point(*p);
                                        delta_error = delta_error.max(
                                            (f64::from(after.x) - f64::from(world.x))
                                                .hypot(f64::from(after.y) - f64::from(world.y)),
                                        );
                                        delta_magnitude = delta_magnitude.max(
                                            f64::from(world.x).abs() + f64::from(world.y).abs(),
                                        );
                                    }
                                }
                            }
                            magnitude += delta_magnitude;
                            measured_error += delta_error;
                        }
                        self.validate_blend_binding(&next).into_result()?;
                        blend_bindings.push(next);
                    }
                    crate::geometry::validate_positions(&mesh.base_positions).into_result()?;
                }
                if let Some(binding) = mesh.skinning.as_mut() {
                    let space = crate::evaluation::MeshParentSpace::new(
                        self,
                        &edit.parent_id,
                        &context.as_ref().unwrap().parameter_values,
                    )?;
                    Arc::make_mut(binding).reference = Some(space.skin_reference(id)?);
                }
                mesh.parent_id = self.resolve_space_parent(&edit.parent_id);
                self.validate_mesh_properties(&mesh).into_result()?;
                meshes.push(mesh);
            } else if let Some(record) = self.content.bones.get(id) {
                if let Some(new) = new_map {
                    let ctx = context.as_ref().unwrap();
                    let old = match self.reparent_parent_map(
                        record.bone.parent(),
                        ctx,
                        fixed_frames,
                        true,
                    ) {
                        Ok(map) => map,
                        Err(status) if self.can_bake_reparent_source(&edit, id, &status) => {
                            baked_sources.push(id.clone());
                            self.bake_bone_source(id, ctx)?
                        }
                        Err(status) => return Err(status),
                    };
                    let converted =
                        self.convert_bone_parent(id, &edit.parent_id, old, new, control)?;
                    magnitude = magnitude.max(converted.magnitude);
                    measured_error = measured_error.max(converted.error);
                    max_axes = max_axes.max(converted.axes);
                    bones.push(converted.bone);
                    scene_bindings.extend(converted.bindings);
                    blend_bindings.extend(converted.blends);
                } else {
                    let mut bone = record.bone.clone();
                    bone.parent_id = self.resolve_space_parent(&edit.parent_id);
                    bones.push(bone);
                }
            } else {
                if let Some(new_map) = new_map {
                    let old_map = match self.reparent_parent_map(
                        self.get_transform(id).unwrap().parent(),
                        context.as_ref().unwrap(),
                        fixed_frames,
                        true,
                    ) {
                        Ok(map) => map,
                        Err(status) if self.can_bake_reparent_source(&edit, id, &status) => {
                            let baked = self.bake_transform_parent(
                                id,
                                &edit.parent_id,
                                new_map,
                                context.as_ref().unwrap(),
                                control,
                            )?;
                            magnitude = magnitude.max(baked.magnitude);
                            measured_error = measured_error.max(baked.error);
                            transforms.extend(baked.transforms);
                            bones.extend(baked.bones);
                            scene_bindings.extend(baked.bindings);
                            blend_bindings.extend(baked.blends);
                            baked_sources.push(id.clone());
                            continue;
                        }
                        Err(status) => return Err(status),
                    };
                    {
                        let converted = self.convert_warp_parent(
                            id,
                            &edit.parent_id,
                            old_map,
                            new_map,
                            control,
                        )?;
                        magnitude = magnitude.max(converted.magnitude);
                        measured_error = measured_error.max(converted.error);
                        max_axes = max_axes.max(converted.axes);
                        transforms.extend(converted.transforms);
                        bones.extend(converted.bones);
                        scene_bindings.extend(converted.bindings);
                        blend_bindings.extend(converted.blends);
                    }
                    continue;
                }
                let mut t = self.get_transform(id).unwrap().clone();
                t.parent_id = self.resolve_space_parent(&edit.parent_id);
                self.validate_transform(&t).into_result()?;
                transforms.push(t);
            }
        }
        // The converted sample errors extend through convex multilinear weights.
        // The forward/inverse maps have already been measured above. Reserve
        // float32 rounding for the converted inputs and multilinear accumulation;
        // charging for the affine operations again rejects exact translations.
        // Native verification below also checks the actual captured geometry.
        let error_bound = if verify_geometry {
            measured_error
                + magnitude * f64::from(f32::EPSILON) * (2 + (1usize << max_axes) + max_axes) as f64
        } else {
            0.0
        };
        baked_sources.sort();
        baked_sources.dedup();
        let mut effects: Vec<String> = if changing.is_empty() {
            vec![]
        } else {
            vec![
            "Opacity inheritance: unknown; not covered by the geometry proof".into(),
            "Multiply color inheritance: unknown; not covered by the geometry proof".into(),
            "Screen color inheritance: unknown; not covered by the geometry proof".into(),
            "Enabled state: unknown; source and ancestor visibility may differ".into(),
            "Parameter-domain visibility: unknown; not covered by the geometry proof".into(),
            "Glue postprocessing: unknown; guarantee ends before Glue".into(),
            "Stateful animation: only the explicitly frozen native parameter inputs are covered".into(),
        ]
        };
        if !baked_sources.is_empty() {
            effects.push(format!(
                "Baked nonlinear parent effects at the captured parameter values for {}. Bindings remain editable; other parameter poses and Bezier controller behavior may change.",
                baked_sources.join(", ")
            ));
        }
        let before = self.conversion_inventory(&affected, control);
        let mut after = self.conversion_inventory(&affected, control);
        for m in &meshes {
            after.scene_base(&m.id, m.parent());
        }
        for b in &bones {
            after.scene_base(&b.id, b.parent());
        }
        for t in &transforms {
            after.scene_base(&t.id, t.parent());
        }
        let mut report = ConversionReport::between(
            before,
            after,
            &affected,
            format!(
                "{:?}: geometry before Glue at the declared parameter scope",
                edit.strategy
            ),
            effects.clone(),
        );
        let guarantee = ReparentGuarantee {
            strategy: edit.strategy,
            position_scope: if !baked_sources.is_empty() {
                "Baked subtree geometry at captured native parameter values only; other poses are not preserved"
            } else if verify_geometry {
                "Affine Mesh, Warp and Bone channel conversion; explicit native edit snapshot/domain"
            } else {
                "Local data only"
            }
            .into(),
            tolerance: edit.tolerance,
            relative_tolerance: edit.relative_tolerance,
            // Filled from original native Mesh and deformer geometry below.
            reference_scale: 1.,
            context,
            measured_error,
            error_bound,
            effects,
        };
        report.reparent_guarantee = Some(guarantee.clone());
        control.check()?;
        let mut plan = ReparentChanges {
            baked: !baked_sources.is_empty(),
            report,
            delta: crate::model_validation::organization::Delta {
                hierarchy,
                meshes,
                bindings,
                transforms,
                bones,
                scene_bindings,
                blends: blend_bindings,
                ..Default::default()
            },
            affected,
            cost,
            guarantee,
        };
        if verify_geometry {
            self.verify_reparent_geometry(&mut plan, control)?;
        }
        Ok(plan)
    }
}
