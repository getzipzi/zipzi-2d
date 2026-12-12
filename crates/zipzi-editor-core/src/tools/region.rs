//! Region selection shared by the rectangle and freehand tools.
use super::{
    ToolController,
    access::EditAccess,
    gesture::Press,
    selection::{SelectionScope, mesh_selection},
};
use crate::{
    CanvasFrame, CanvasObjectTarget, CanvasScene, ComponentRef, ControlKind, DeformerVisibility,
    Document, HitTarget, ObjectKind, ObjectRef, ObjectStateIndex, ToolId, ViewportPoint,
    ViewportTransform,
};
use anyhow::Result;
use std::{collections::HashSet, hash::Hash};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionOperation {
    Replace,
    Add,
    Remove,
}
impl SelectionOperation {
    pub fn from_modifiers(shift: bool, alt: bool) -> Self {
        if alt {
            Self::Remove
        } else if shift {
            Self::Add
        } else {
            Self::Replace
        }
    }
    pub(crate) fn apply<T: Eq + Hash + Clone>(self, selected: &mut Vec<T>, hits: Vec<T>) {
        match self {
            Self::Replace => *selected = hits,
            Self::Add => {
                let mut seen: HashSet<_> = selected.iter().cloned().collect();
                for hit in hits {
                    if seen.insert(hit.clone()) {
                        selected.push(hit);
                    }
                }
            }
            Self::Remove => {
                let hits: HashSet<_> = hits.into_iter().collect();
                selected.retain(|item| !hits.contains(item));
            }
        }
    }
    pub fn click<T: Eq + Hash + Clone>(self, selected: &mut Vec<T>, hit: T) {
        if self == Self::Add && selected.contains(&hit) {
            selected.retain(|item| item != &hit);
        } else {
            self.apply(selected, vec![hit]);
        }
    }

    /// Keep a group intact when grabbing a member. A Shift click on a selected
    /// point only removes it on release, so it can still start a group drag.
    pub(crate) fn press_point(
        self,
        components: &mut Vec<ComponentRef>,
        hit: &ComponentRef,
    ) -> bool {
        if self == Self::Remove {
            components.retain(|p| p != hit);
            return false;
        }
        if components.contains(hit) {
            return self == Self::Add;
        }
        if self == Self::Replace {
            components.clear();
        }
        components.push(hit.clone());
        false
    }

    /// A miss clears points first. Only the next miss clears the objects.
    /// A click on a selected mesh preserves a group for topology double-clicks.
    pub(crate) fn object_click(
        self,
        selection: &[ObjectRef],
        has_points: bool,
        hit: Option<&ObjectRef>,
    ) -> Option<Vec<ObjectRef>> {
        let Some(hit) = hit else {
            return (!has_points).then(Vec::new);
        };
        if self == Self::Replace && selection.contains(hit) && mesh_selection(selection) {
            return None;
        }
        let mut objects = selection.to_vec();
        self.click(&mut objects, hit.clone());
        Some(objects)
    }
}

pub(super) fn select_click(
    components: &mut Vec<ComponentRef>,
    document: &mut Document,
    press: &Press,
    target: &Option<HitTarget>,
    disabled_control: bool,
) -> Result<()> {
    if disabled_control {
        if press.operation == SelectionOperation::Replace {
            components.clear();
        }
        return Ok(());
    }
    if let Some(objects) = press.operation.object_click(
        &press.selection,
        press.scope == SelectionScope::Points && !components.is_empty(),
        target.as_ref().map(HitTarget::object),
    ) {
        document.select_objects(objects)?;
    }
    components.clear();
    Ok(())
}

/// Keep the last pointer position even when a release has no preceding move.
pub(crate) struct LassoPath(Vec<ViewportPoint>);
impl LassoPath {
    pub(crate) fn new(point: ViewportPoint) -> Self {
        Self(vec![point])
    }
    pub(crate) fn sample(&mut self, point: ViewportPoint) {
        if crate::picking::distance2(*self.0.last().unwrap(), point) >= 4. {
            self.0.push(point);
        }
    }
    pub(crate) fn finish(&mut self, point: ViewportPoint) -> Option<SelectionRegion<'_>> {
        if self.0.last() != Some(&point) {
            self.0.push(point);
        }
        SelectionRegion::lasso(&self.0)
    }
    pub(crate) fn overlay(&self, current: ViewportPoint, out: &mut super::OverlaySnapshot) {
        out.lasso.clone_from(&self.0);
        if out.lasso.last() != Some(&current) {
            out.lasso.push(current);
        }
    }
}

pub(crate) struct SelectionRegion<'a> {
    bounds: [f32; 4],
    polygon: Option<&'a [ViewportPoint]>,
}
impl<'a> SelectionRegion<'a> {
    pub fn rectangle(a: ViewportPoint, b: ViewportPoint) -> Self {
        Self {
            bounds: [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            polygon: None,
        }
    }
    pub fn lasso(points: &'a [ViewportPoint]) -> Option<Self> {
        let &first = points.first()?;
        if points.len() < 3 {
            return None;
        }
        let second = points.iter().find(|p| **p != first)?;
        // Signed polygon area can cancel out for a valid self-intersecting lasso.
        // Reject only collinear paths; the even-odd rule handles intersections.
        if !points.iter().any(|p| {
            ((second.x as f64 - first.x as f64) * (p.y as f64 - first.y as f64)
                - (second.y as f64 - first.y as f64) * (p.x as f64 - first.x as f64))
                .abs()
                > 0.01
        }) {
            return None;
        }
        let bounds = points.iter().fold(
            [first.x, first.y, first.x, first.y],
            |[x0, y0, x1, y1], p| [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
        );
        Some(Self {
            bounds,
            polygon: Some(points),
        })
    }
    pub fn contains(&self, p: ViewportPoint) -> bool {
        let [x0, y0, x1, y1] = self.bounds;
        if !p.x.is_finite() || !p.y.is_finite() || p.x < x0 || p.x > x1 || p.y < y0 || p.y > y1 {
            return false;
        }
        let Some(points) = self.polygon else {
            return true;
        };
        let mut inside = false;
        let mut a = *points.last().unwrap();
        for &b in points {
            // Include boundary points without expanding the selection by a pixel.
            if crate::picking::segment_distance2(p, a, b) <= 1e-8 {
                return true;
            }
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64
                    + (p.y as f64 - a.y as f64) * (b.x as f64 - a.x as f64)
                        / (b.y as f64 - a.y as f64);
                if (p.x as f64) < x {
                    inside = !inside;
                }
            }
            a = b;
        }
        inside
    }
}

impl CanvasScene {
    pub(crate) fn mesh_points_available(
        &self,
        object: &ObjectRef,
        locks: &ObjectStateIndex,
    ) -> bool {
        object.kind == ObjectKind::Mesh
            && !locks.is_locked(object)
            && self.in_isolation_scope(object)
            && self.mesh_visible(&object.id)
    }

    pub(crate) fn visit_mesh_points(
        &self,
        selection: &[ObjectRef],
        transform: ViewportTransform,
        locks: &ObjectStateIndex,
        mut visit: impl FnMut(&ObjectRef, u32, ViewportPoint),
    ) {
        for object in selection {
            if self.mesh_points_available(object, locks)
                && let Some(mesh) = self.mesh(&object.id)
            {
                for &(id, position) in &mesh.vertices {
                    visit(object, id, transform.to_viewport(position));
                }
            }
        }
    }

    /// Both workspaces query the displayed pose. Select All omits only the shape.
    pub(crate) fn objects_in_region(
        &self,
        target: CanvasObjectTarget,
        transform: ViewportTransform,
        selection: &[ObjectRef],
        visibility: DeformerVisibility,
        locks: &ObjectStateIndex,
        region: Option<&SelectionRegion<'_>>,
    ) -> Vec<ObjectRef> {
        let contains = |point| region.is_none_or(|r| r.contains(point));
        match target {
            CanvasObjectTarget::Bone => self
                .skeleton
                .bones
                .iter()
                .filter(|bone| {
                    let state = locks.state(&bone.object);
                    if !state.visible()
                        || state.locked()
                        || !bone.displayed()
                        || !self.bone_in_scope(&bone.object, selection, visibility)
                    {
                        return false;
                    }
                    // Use the body midpoint, or the visible joint for icon-only bones.
                    let a = transform.to_viewport(bone.origin);
                    let b = transform.to_viewport(bone.tip);
                    contains(if !bone.display.icon.is_empty() {
                        a
                    } else {
                        ViewportPoint {
                            x: (a.x + b.x) * 0.5,
                            y: (a.y + b.y) * 0.5,
                        }
                    })
                })
                .map(|bone| bone.object.clone())
                .collect(),
            CanvasObjectTarget::Deformer => self
                .controls
                .iter()
                .filter(|c| {
                    c.kind != ControlKind::Glue
                        && !locks.is_locked(&c.object)
                        && self.in_isolation_scope(&c.object)
                        && self.control_visible(c, selection, ToolId::Select, visibility)
                        && !c.points.is_empty()
                        && region.is_none_or(|_| {
                            self.control_points(c, transform).into_iter().all(contains)
                        })
                })
                .map(|c| c.object.clone())
                .collect(),
            CanvasObjectTarget::Mesh => self.meshes_in_region(transform, locks, region),
        }
    }

    pub(crate) fn meshes_in_region(
        &self,
        transform: ViewportTransform,
        locks: &ObjectStateIndex,
        region: Option<&SelectionRegion<'_>>,
    ) -> Vec<ObjectRef> {
        self.meshes
            .iter()
            .filter(|mesh| {
                self.in_isolation_scope(&ObjectRef::new(ObjectKind::Mesh, &mesh.id))
                    && self.mesh_visible(&mesh.id)
                    && !locks.is_locked(&ObjectRef::new(ObjectKind::Mesh, &mesh.id))
                    && !mesh.vertices.is_empty()
                    && region.is_none_or(|r| {
                        mesh.vertices
                            .iter()
                            .all(|(_, p)| r.contains(transform.to_viewport(*p)))
                    })
            })
            .map(|mesh| ObjectRef::new(ObjectKind::Mesh, &mesh.id))
            .collect()
    }
}

pub(super) fn select_region(
    components: &mut Vec<ComponentRef>,
    document: &mut Document,
    press: &Press,
    region: &SelectionRegion<'_>,
) -> Result<()> {
    RegionSelection {
        scope: press.scope,
        visibility: press.visibility,
        scene: &press.scene,
        selection: &press.selection,
        transform: press.transform,
        access: &press.access,
    }
    .apply(components, document, Some(region), press.operation)
}

/// Brush selection paints only Mesh vertices and Warp lattice points.
pub(super) fn brush_points(
    document: &Document,
    press: &Press,
) -> Vec<(ComponentRef, ViewportPoint)> {
    RegionSelection {
        scope: press.scope,
        visibility: press.visibility,
        scene: &press.scene,
        selection: &press.selection,
        transform: press.transform,
        access: &press.access,
    }
    .component_points(document, press.operation, false)
}

impl ToolController {
    pub(crate) fn select_all(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
    ) -> Result<()> {
        let scope = self.region_scope(document);
        let selection: Vec<_> = document
            .context()
            .selections
            .iter()
            .filter(|object| frame.geometry.in_isolation_scope(object))
            .cloned()
            .collect();
        let access = self.edit_access(document, &frame.geometry, &selection);
        self.component_weights.clear();
        let region = RegionSelection {
            scope,
            visibility: self.deformer_visibility_for(frame),
            scene: &frame.geometry,
            selection: &selection,
            transform: frame.transform,
            access: &access,
        };
        if matches!(self.active, ToolId::BrushSelect | ToolId::BoneWeights) {
            self.components = region
                .component_points(document, SelectionOperation::Replace, false)
                .into_iter()
                .map(|(component, _)| component)
                .collect();
            return Ok(());
        }
        region.apply(
            &mut self.components,
            document,
            None,
            SelectionOperation::Replace,
        )
    }
}

struct RegionSelection<'a> {
    scope: SelectionScope,
    visibility: DeformerVisibility,
    scene: &'a CanvasScene,
    selection: &'a [ObjectRef],
    transform: ViewportTransform,
    access: &'a EditAccess,
}
impl RegionSelection<'_> {
    fn component_points(
        &self,
        document: &Document,
        operation: SelectionOperation,
        include_bezier: bool,
    ) -> Vec<(ComponentRef, ViewportPoint)> {
        let locks = document.object_state_index();
        let mut hits = Vec::new();
        for c in &self.scene.controls {
            if c.kind != ControlKind::Warp
                || locks.is_locked(&c.object)
                || !c.enabled
                || !c.visible
                || !self.selection.contains(&c.object)
                || !self.scene.in_isolation_scope(&c.object)
            {
                continue;
            }
            let mut add = |id, point| {
                let component = ComponentRef {
                    object: c.object.clone(),
                    id,
                };
                if operation == SelectionOperation::Remove
                    || matches!(self.access.probe(&component), Some(Ok(())))
                {
                    hits.push((component, self.transform.to_viewport(point)));
                }
            };
            if include_bezier && let Some(bezier) = self.scene.bezier(&c.object.id) {
                for (i, &p) in bezier.anchors.iter().enumerate() {
                    add(crate::warp_bezier::component_id(i, 0), p);
                }
            }
            for (i, &p) in c.points.iter().enumerate() {
                add(i as u32, p);
            }
        }
        self.scene.visit_mesh_points(
            self.selection,
            self.transform,
            &locks,
            |object, id, point| {
                let c = ComponentRef {
                    object: object.clone(),
                    id,
                };
                if operation == SelectionOperation::Remove
                    || matches!(self.access.probe(&c), Some(Ok(())))
                {
                    hits.push((c, point));
                }
            },
        );
        hits
    }
    fn apply(
        &self,
        components: &mut Vec<ComponentRef>,
        document: &mut Document,
        region: Option<&SelectionRegion<'_>>,
        operation: SelectionOperation,
    ) -> Result<()> {
        let contains = |point| region.is_none_or(|region| region.contains(point));
        let locks = document.object_state_index();
        if let SelectionScope::Objects(target) =
            self.scope
                .for_scene(self.scene, &document.context().selections, &locks)
        {
            let hits = self.scene.objects_in_region(
                target,
                self.transform,
                self.selection,
                self.visibility,
                &locks,
                region,
            );
            let mut selection = document.context().selections.clone();
            operation.apply(&mut selection, hits);
            document.select_objects(selection)?;
            components.clear();
        } else {
            let hits = self
                .component_points(document, operation, true)
                .into_iter()
                .filter(|(_, point)| contains(*point))
                .map(|(component, _)| component)
                .collect();
            operation.apply(components, hits);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: f32, y: f32) -> ViewportPoint {
        ViewportPoint { x, y }
    }

    #[test]
    fn concave_regions_include_boundaries_and_work_in_both_directions() {
        let mut path = vec![
            p(0., 0.),
            p(10., 0.),
            p(10., 4.),
            p(4., 4.),
            p(4., 10.),
            p(0., 10.),
        ];
        for _ in 0..2 {
            let region = SelectionRegion::lasso(&path).unwrap();
            assert!(region.contains(p(2., 8.)));
            assert!(region.contains(p(4., 8.)));
            assert!(region.contains(p(0., 0.)));
            assert!(!region.contains(p(8., 8.)));
            assert!(!region.contains(p(-1., 0.)));
            path.reverse();
        }
    }
    #[test]
    fn self_intersection_uses_even_odd_and_degenerate_paths_are_rejected() {
        let path = [p(0., 0.), p(10., 10.), p(0., 10.), p(10., 0.), p(0., 0.)];
        let region = SelectionRegion::lasso(&path).unwrap();
        assert!(region.contains(p(5., 2.)));
        assert!(region.contains(p(5., 8.)));
        assert!(region.contains(p(5., 5.)));
        assert!(!region.contains(p(1., 5.)));
        for path in [
            vec![],
            vec![p(0., 0.)],
            vec![p(0., 0.), p(1., 1.), p(2., 2.)],
        ] {
            assert!(SelectionRegion::lasso(&path).is_none());
        }
    }
}
