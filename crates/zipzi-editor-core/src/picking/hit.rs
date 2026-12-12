//! Shared point, line and surface picking policy, paired with the displayed frame.
use super::{
    CanvasScene, ComponentRef, ControlDisplayMode, ControlKind, HitTarget, PickCandidate,
    distance2, segment_distance2,
};
use crate::canvas_style::{self, LINE_HIT_RADIUS, POINT_HIT_RADIUS};
use crate::{
    DeformerVisibility, ObjectKind as K, ObjectRef, ToolId, ViewportPoint, ViewportTransform,
};
use std::collections::HashSet;

impl super::MeshGeometry {
    pub(crate) fn vertex_hits(
        &self,
        point: ViewportPoint,
        transform: ViewportTransform,
    ) -> impl Iterator<Item = (u32, f32)> + '_ {
        self.vertices.iter().filter_map(move |&(id, position)| {
            let distance = distance2(point, transform.to_viewport(position));
            (distance <= POINT_HIT_RADIUS.powi(2)).then_some((id, distance))
        })
    }
}

impl super::CanvasBone {
    pub(crate) fn displayed(&self) -> bool {
        self.display.icon_size > 0. && !self.display.color.is_some_and(|rgba| rgba as u8 == 0)
    }
}

impl super::CanvasSkeleton {
    pub(crate) fn hits<'a>(
        &'a self,
        point: ViewportPoint,
        transform: ViewportTransform,
        locks: &crate::ObjectStateIndex,
        in_scope: impl Fn(&ObjectRef) -> bool,
        include_locked: bool,
    ) -> impl Iterator<Item = (&'a super::scene::CanvasBone, u8, f32, bool)> {
        let mut handles_at_pointer = Vec::new();
        let mut hits: Vec<_> = self
            .bones
            .iter()
            .rev()
            .filter_map(|bone| {
                let object = &bone.object;
                let state = locks.state(object);
                if !in_scope(object) || !state.visible() || !bone.displayed() {
                    return None;
                }
                let a = transform.to_viewport(bone.origin);
                let b = transform.to_viewport(bone.tip);
                let joint = distance2(point, a);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let len = dx.hypot(dy);
                let size = canvas_style::BoneScreenSize::for_pose(
                    &bone.display.icon,
                    bone.display.icon_size,
                    transform.scale,
                    len,
                    bone.local.scale_y,
                );
                let clip_radius = size.handle_radius(&bone.display.icon);
                if clip_radius > 0. && joint <= clip_radius.powi(2) {
                    handles_at_pointer.push((a, clip_radius.powi(2)));
                }
                if state.locked() && !include_locked {
                    return None;
                }
                let radius = size.joint_radius;
                let circle = bone.display.icon == "circle";
                if joint <= radius.powi(2) {
                    return Some((bone, 0, joint, true));
                }
                if circle {
                    if joint <= clip_radius.powi(2) {
                        return Some((bone, 0, joint, true));
                    }
                } else if (!bone.display.icon.is_empty() && size.glyph_scale > 0.)
                    || (bone.display.icon.is_empty() && len == 0.)
                {
                    let glyph_scale = if bone.display.icon.is_empty() {
                        size.cross_scale
                    } else {
                        size.glyph_scale
                    };
                    let (sin, cos) = bone.icon_angle.sin_cos();
                    let (dx, dy) = (point.x - a.x, point.y - a.y);
                    let local = ViewportPoint {
                        x: (cos * dx + sin * dy) / glyph_scale,
                        y: (-sin * dx + cos * dy) / glyph_scale,
                    };
                    if !bone.display.icon.is_empty() {
                        if local.x.abs().max(local.y.abs()) <= 8. {
                            return Some((bone, 0, joint, true));
                        }
                    } else if joint > radius.powi(2) {
                        let at = |[x, y]: [f32; 2]| ViewportPoint { x, y };
                        let distance = canvas_style::BONE_CROSS_ARMS
                            .into_iter()
                            .map(|(a, b)| segment_distance2(local, at(a), at(b)))
                            .min_by(f32::total_cmp)?
                            * glyph_scale.powi(2);
                        let stroke = canvas_style::BONE_CROSS_ARM_RADIUS * glyph_scale;
                        if distance <= LINE_HIT_RADIUS.max(stroke).powi(2) {
                            return Some((bone, 0, distance, distance <= stroke.powi(2)));
                        }
                    }
                }
                let near_joint =
                    (circle || bone.display.icon.is_empty()) && joint <= POINT_HIT_RADIUS.powi(2);
                if len > 0. && size.shaft_half_width > 0. {
                    let shaft = segment_distance2(point, a, b);
                    let width = size.shaft_half_width;
                    let along = ((point.x - a.x) * dx + (point.y - a.y) * dy) / len;
                    if (0. ..=len).contains(&along) {
                        let (outer, inner) = canvas_style::bone_cross_section(
                            len,
                            width,
                            along,
                            canvas_style::bone_profile(len, width, bone.constraint_effect.active),
                            clip_radius > 0.,
                        );
                        let across = shaft.sqrt();
                        if across <= outer {
                            return Some((bone, 1, shaft, across >= inner));
                        }
                    }
                    if !near_joint && shaft <= LINE_HIT_RADIUS.powi(2) {
                        return Some((bone, 1, shaft, false));
                    }
                }
                near_joint.then_some((bone, 0, joint, false))
            })
            .collect();
        // A shaft crossing a joint can be in front. A shaft ending inside that
        // joint is clipped, so only its visible neighbor should receive the click.
        if !handles_at_pointer.is_empty() {
            hits.retain(|(bone, class, _, _)| {
                if *class == 0 {
                    return true;
                }
                let b = transform.to_viewport(bone.tip);
                !handles_at_pointer
                    .iter()
                    .any(|&(center, radius2)| distance2(b, center) <= radius2)
            });
        }
        hits.sort_by(|(a, ac, ad, inside_a), (b, bc, bd, inside_b)| {
            inside_b
                .cmp(inside_a)
                .then(b.foreground.cmp(&a.foreground))
                .then_with(|| {
                    if *inside_a {
                        let order = |bone: &super::scene::CanvasBone, class| {
                            if class == 0
                                && (!bone.display.icon.is_empty() || bone.origin == bone.tip)
                            {
                                (true, bone.icon_order)
                            } else {
                                (false, bone.body_order)
                            }
                        };
                        order(b, *bc).cmp(&order(a, *ac))
                    } else {
                        ad.total_cmp(bd).then(b.body_order.cmp(&a.body_order))
                    }
                })
        });
        hits.into_iter()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PickDetail<'a> {
    Objects,
    MeshVertices,
    Modeling(bool, Option<&'a crate::deformer::WarpGizmos>),
    Components(Option<&'a crate::deformer::WarpGizmos>),
}

impl PickDetail<'_> {
    fn picks_bones(self, tool: ToolId) -> bool {
        tool == ToolId::Select || tool == ToolId::Lasso && matches!(self, Self::Modeling(..))
    }
}

impl CanvasScene {
    pub(crate) fn bone_in_scope(
        &self,
        object: &ObjectRef,
        selection: &[ObjectRef],
        visibility: DeformerVisibility,
    ) -> bool {
        self.in_isolation_scope(object)
            && (!visibility.hide_unselected_bone_controls
                || selection.iter().any(|selected| {
                    selected == object
                        || (selected.kind == K::Slot
                            && self
                                .skeleton
                                .slots
                                .get(&selected.id)
                                .is_some_and(|(bone, _)| bone == object))
                }))
    }

    pub(crate) fn bone_hits(
        &self,
        point: ViewportPoint,
        transform: ViewportTransform,
        locks: &crate::ObjectStateIndex,
        selection: &[ObjectRef],
        visibility: DeformerVisibility,
    ) -> impl Iterator<Item = (&super::CanvasBone, u8, f32, bool)> {
        self.skeleton.hits(
            point,
            transform,
            locks,
            move |object| self.bone_in_scope(object, selection, visibility),
            false,
        )
    }

    fn warp_outline_hits(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
        locks: &crate::ObjectStateIndex,
    ) -> Vec<ObjectRef> {
        if tool == ToolId::Hand {
            return Vec::new();
        }
        let mut hits: Vec<_> = self
            .controls
            .iter()
            .filter(|c| {
                c.kind == ControlKind::Warp
                    && !locks.is_locked(&c.object)
                    && self.control_visible(c, selection, tool, visibility)
            })
            .filter_map(|c| {
                let d = self
                    .warp_outline(c, t)
                    .into_iter()
                    .map(|(a, b)| segment_distance2(point, a, b))
                    .min_by(f32::total_cmp)?;
                (d <= LINE_HIT_RADIUS.powi(2)).then_some((d, c.object.clone()))
            })
            .collect();
        hits.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| selection.contains(&b.1).cmp(&selection.contains(&a.1)))
                .then_with(|| self.ancestors(&b.1).len().cmp(&self.ancestors(&a.1).len()))
                .then(a.1.id.cmp(&b.1.id))
        });
        hits.into_iter().map(|(_, o)| o).collect()
    }
    pub fn hit(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
    ) -> Option<HitTarget> {
        self.hit_with_state(
            point,
            t,
            selection,
            tool,
            visibility,
            &crate::ObjectStateIndex::default(),
            PickDetail::Components(None),
        )
    }
    pub(crate) fn hit_with_state(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
        locks: &crate::ObjectStateIndex,
        detail: PickDetail,
    ) -> Option<HitTarget> {
        self.hit_with_meshes(point, t, selection, tool, visibility, locks, detail, || {
            self.selectable_mesh_at(t.to_model(point), selection, locks)
        })
    }

    fn hit_with_meshes(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
        locks: &crate::ObjectStateIndex,
        detail: PickDetail,
        mesh: impl FnOnce() -> Option<ObjectRef>,
    ) -> Option<HitTarget> {
        if tool == ToolId::Hand {
            return None;
        }
        let (components, pick_points, warp_selection) = match detail {
            PickDetail::Objects => (false, false, None),
            PickDetail::MeshVertices => (false, true, None),
            PickDetail::Components(warp) => (true, true, warp),
            PickDetail::Modeling(points, warp) => (true, points, warp),
        };
        // Within each selection tier, rank points, lines, then visible surfaces.
        let mut hits = Vec::new();
        if detail.picks_bones(tool)
            && let Some((bone, class, distance, inside)) = self
                .bone_hits(point, t, locks, selection, visibility)
                .next()
        {
            let target = HitTarget::Object(bone.object.clone());
            if bone.foreground && inside {
                return Some(target);
            }
            hits.push((selection.contains(&bone.object), class, distance, target));
        }
        macro_rules! add {
            ($class:literal, $target:expr, $distance:expr $(,)?) => {{
                let distance = $distance;
                let limit = match $class {
                    0 => POINT_HIT_RADIUS.powi(2),
                    1 => LINE_HIT_RADIUS.powi(2),
                    _ => 0.,
                };
                if distance <= limit {
                    let target = $target;
                    hits.push((
                        selection.contains(target.object()),
                        $class,
                        distance,
                        target,
                    ));
                }
            }};
        }
        for object in selection.iter().filter(|o| {
            pick_points && o.kind == K::Mesh && self.in_isolation_scope(o) && !locks.is_locked(o)
        }) {
            if let Some(mesh) = self
                .mesh(&object.id)
                .filter(|_| self.mesh_visible(&object.id))
            {
                for (id, distance) in mesh.vertex_hits(point, t) {
                    hits.push((
                        true,
                        0,
                        distance,
                        HitTarget::Component(ComponentRef {
                            object: object.clone(),
                            id,
                        }),
                    ));
                }
            }
        }
        if let Some(frames) = warp_selection
            .filter(|s| !s.objects.is_empty() && s.objects.iter().all(|o| !locks.is_locked(o)))
        {
            for (object, gizmo) in &frames.items {
                for (handle, p) in &gizmo.handles {
                    add!(
                        0,
                        HitTarget::DeformerHandle(object.clone(), *handle),
                        distance2(point, *p),
                    );
                }
            }
        }
        for c in &self.controls {
            if !self.in_isolation_scope(&c.object) {
                continue;
            }
            let display = self.control_display_mode(c, selection, tool, visibility, components);
            if display == ControlDisplayMode::Hidden || locks.is_locked(&c.object) {
                continue;
            }
            let selected = components && selection.contains(&c.object);
            if c.kind == ControlKind::Rotation {
                if let Some(gizmo) = self.deformer_gizmo(c, t) {
                    if selected {
                        if let Some(p) = self.control_points(c, t).first() {
                            add!(
                                0,
                                HitTarget::Component(ComponentRef {
                                    object: c.object.clone(),
                                    id: 0,
                                }),
                                distance2(point, *p),
                            );
                        }
                        for (handle, p) in &gizmo.handles {
                            add!(
                                0,
                                HitTarget::DeformerHandle(c.object.clone(), *handle),
                                distance2(point, *p),
                            );
                        }
                    }
                    if gizmo.bone_hit(point) {
                        add!(
                            2,
                            if selected {
                                HitTarget::RotationHandle(c.object.clone())
                            } else {
                                HitTarget::Object(c.object.clone())
                            },
                            0.,
                        );
                    }
                }
                continue;
            }
            let adjusting = warp_selection.is_some_and(|s| s.adjusting.contains(&c.object));
            // The idle Warp outline selects its object; transform-frame edges do not move it.
            if c.kind == ControlKind::Glue || display == ControlDisplayMode::Detail {
                let points = self.control_points(c, t);
                if !adjusting && ((pick_points && selected) || c.kind == ControlKind::Glue) {
                    for (id, p) in points.iter().enumerate() {
                        add!(
                            0,
                            if c.kind == ControlKind::Glue {
                                HitTarget::Object(c.object.clone())
                            } else {
                                HitTarget::Component(ComponentRef {
                                    object: c.object.clone(),
                                    id: id as u32,
                                })
                            },
                            distance2(point, *p),
                        );
                    }
                }
                for &(a, b) in c.edges.iter() {
                    if let Some((a, b)) = points.get(a).zip(points.get(b)) {
                        add!(
                            1,
                            HitTarget::Object(c.object.clone()),
                            segment_distance2(point, *a, *b),
                        );
                    }
                }
            } else {
                for (a, b) in self.warp_outline(c, t) {
                    add!(
                        1,
                        HitTarget::Object(c.object.clone()),
                        segment_distance2(point, a, b),
                    );
                }
            }
            if selected && c.kind == ControlKind::Warp {
                if let Some(bezier) = self.bezier(&c.object.id) {
                    if pick_points && !adjusting {
                        for (id, p) in bezier.points() {
                            add!(
                                0,
                                HitTarget::Component(ComponentRef {
                                    object: c.object.clone(),
                                    id,
                                }),
                                distance2(point, t.to_viewport(p)),
                            );
                        }
                    }
                    for &(a, b) in &bezier.curves {
                        add!(
                            1,
                            HitTarget::Object(c.object.clone()),
                            segment_distance2(point, t.to_viewport(a), t.to_viewport(b)),
                        );
                    }
                    for &(_, a, b) in &bezier.handles {
                        add!(
                            1,
                            HitTarget::Object(c.object.clone()),
                            segment_distance2(point, t.to_viewport(a), t.to_viewport(b)),
                        );
                    }
                }
                if !warp_selection.is_some_and(|s| !s.objects.is_empty()) {
                    if let Some(gizmo) = self.gizmo_for_selection(c, t, warp_selection) {
                        for (handle, p) in gizmo.handles {
                            add!(
                                0,
                                HitTarget::DeformerHandle(c.object.clone(), handle),
                                distance2(point, p),
                            );
                        }
                    }
                }
            }
        }
        // On a coincident point, an explicit component wins over its frame.
        // Bezier component IDs rank before coincident lattice IDs.
        let component_rank = |hit: &HitTarget| match hit {
            HitTarget::Component(c) => (0, u32::MAX - c.id),
            _ => (1, 0),
        };
        let control_hit = hits.into_iter().min_by(|a, b| {
            b.0.cmp(&a.0)
                .then(a.1.cmp(&b.1))
                .then(a.2.total_cmp(&b.2))
                .then_with(|| component_rank(&a.3).cmp(&component_rank(&b.3)))
        });
        let control_hit = match control_hit {
            Some((selected, _, _, target))
                if selected
                    || !selection.iter().any(|object| {
                        object.kind == K::Mesh
                            && self.mesh_visible(&object.id)
                            && !locks.is_locked(object)
                    }) =>
            {
                return Some(target);
            }
            hit => hit.map(|(_, _, _, target)| target),
        };
        match mesh() {
            Some(object) if selection.contains(&object) => Some(HitTarget::Object(object)),
            mesh_hit => control_hit.or_else(|| mesh_hit.map(HitTarget::Object)),
        }
    }
    /// Prefer an already selected Mesh at the pointer, preserving draw order within each tier.
    pub(crate) fn selectable_mesh_at(
        &self,
        point: crate::ModelPoint,
        selection: &[ObjectRef],
        locks: &crate::ObjectStateIndex,
    ) -> Option<ObjectRef> {
        Self::selectable_mesh(&self.mesh_hit_ids(point), selection, locks)
    }

    fn selectable_mesh(
        hits: &[&str],
        selection: &[ObjectRef],
        locks: &crate::ObjectStateIndex,
    ) -> Option<ObjectRef> {
        hits.iter()
            .filter(|id| !locks.is_kind_locked(K::Mesh, id))
            .min_by_key(|id| {
                !selection
                    .iter()
                    .any(|object| object.kind == K::Mesh && object.id == **id)
            })
            .map(|&id| ObjectRef::new(K::Mesh, id))
    }

    pub fn candidates(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
    ) -> Vec<PickCandidate> {
        self.candidates_with_locks(
            point,
            t,
            selection,
            tool,
            visibility,
            &crate::ObjectStateIndex::default(),
        )
    }
    pub fn candidates_with_locks(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
        locks: &crate::ObjectStateIndex,
    ) -> Vec<PickCandidate> {
        self.candidates_for(
            point,
            t,
            selection,
            tool,
            visibility,
            locks,
            PickDetail::Components(None),
        )
    }
    pub(crate) fn candidates_for(
        &self,
        point: ViewportPoint,
        t: ViewportTransform,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
        locks: &crate::ObjectStateIndex,
        detail: PickDetail,
    ) -> Vec<PickCandidate> {
        let mut objects = Vec::new();
        let mesh_hits = std::cell::LazyCell::new(|| self.mesh_hit_ids(t.to_model(point)));
        if let Some(hit) =
            self.hit_with_meshes(point, t, selection, tool, visibility, locks, detail, || {
                Self::selectable_mesh(&mesh_hits, selection, locks)
            })
        {
            objects.push(hit.object().clone());
        }
        if detail.picks_bones(tool) {
            objects.extend(
                self.bone_hits(point, t, locks, selection, visibility)
                    .map(|(bone, _, _, _)| bone.object.clone()),
            );
        }
        // Include every overlapping bone, even with no drawable beneath it.
        if tool != ToolId::Hand {
            for control in &self.controls {
                if control.kind == ControlKind::Rotation
                    && !locks.is_locked(&control.object)
                    && self.control_visible(control, selection, tool, visibility)
                    && self
                        .deformer_gizmo(control, t)
                        .is_some_and(|g| g.bone_hit(point))
                {
                    objects.push(control.object.clone());
                }
            }
        }
        objects.extend(self.warp_outline_hits(point, t, selection, tool, visibility, locks));
        for &id in mesh_hits.iter() {
            let mesh = ObjectRef::new(K::Mesh, id);
            objects.push(mesh.clone());
            let ancestors = self.ancestors(&mesh);
            objects.extend(ancestors.iter().cloned());
            for info in &self.index.objects {
                if info.reference.kind == K::Offscreen
                    && ancestors.contains(&ObjectRef::new(K::Part, &info.part_id))
                {
                    objects.push(info.reference.clone());
                }
            }
        }
        let mut seen = HashSet::new();
        objects
            .into_iter()
            // Ancestors of a hit mesh must obey the same viewport switches as direct hits.
            .filter(|r| match r.kind {
                K::Deformer => self
                    .control(&r.id)
                    .is_some_and(|c| self.control_visible(c, selection, tool, visibility)),
                K::Bone => self.bone_in_scope(r, selection, visibility),
                _ => true,
            })
            .filter(|r| self.in_isolation_scope(r) && !locks.is_locked(r) && seen.insert(r.clone()))
            .map(|object| PickCandidate {
                label: format!("{} · {:?}", self.index.name(&object), object.kind),
                object,
            })
            .collect()
    }
}
