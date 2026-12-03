//! Selection on the evaluated Animation frame. Only releasing the pointer publishes the selection.
use super::*;
use crate::{
    tools::region::{SelectionOperation, SelectionRegion},
    *,
};
use anyhow::{Result, anyhow, ensure};
use std::collections::BTreeMap;
use zipzi_core::VertexId;

pub(crate) struct AnimationSelectionGesture {
    pub(super) frame: AnimationViewportIdentity,
    tool: AnimationCanvasTool,
    operation: SelectionOperation,
    press: ViewportPoint,
    current: ViewportPoint,
    path: Vec<ViewportPoint>,
    brush: BrushSelectionSettings,
    stroke: crate::tools::SelectionStroke,
    pub(super) mesh: Option<ObjectRef>,
    points: Vec<(VertexId, ViewportPoint)>,
    original: BTreeMap<VertexId, f32>,
    selected: BTreeMap<VertexId, f32>,
    dragged: bool,
}

impl AnimationSelectionGesture {
    pub(super) fn valid(&self, editor: &Editor) -> bool {
        editor.animation_pose_active()
            && editor.animation_canvas_tool() == self.tool
            && editor.current_pose_geometry(self.frame.binding).is_some()
            && editor
                .viewport_presentation(self.frame.binding.viewport)
                .and_then(|p| p.animation)
                .is_some_and(|frame| {
                    frame.content.preview_generation == self.frame.content.preview_generation
                        && frame.content.model_generation == self.frame.content.model_generation
                        && frame.content.time == self.frame.content.time
                        && frame.viewport_revision == self.frame.viewport_revision
                })
    }

    fn region(&self) -> Option<SelectionRegion<'_>> {
        match self.tool {
            AnimationCanvasTool::Lasso => SelectionRegion::lasso(&self.path),
            AnimationCanvasTool::Select => {
                Some(SelectionRegion::rectangle(self.press, self.current))
            }
            _ => None,
        }
    }

    fn sample(&mut self, point: ViewportPoint) {
        self.current = point;
        self.dragged |= crate::picking::distance2(self.press, point) >= 4.;
        if self.tool == AnimationCanvasTool::Brush {
            if let Some(weight_at) = self.stroke.sample(point, self.brush, self.operation) {
                for &(vertex, position) in &self.points {
                    let old = self.selected.get(&vertex).copied().unwrap_or(0.);
                    if let Some(weight) = weight_at(position, old) {
                        if weight > 0. {
                            self.selected.insert(vertex, weight);
                        } else {
                            self.selected.remove(&vertex);
                        }
                    }
                }
            }
            return;
        }
        if self.tool == AnimationCanvasTool::Lasso && self.path.last() != Some(&point) {
            self.path.push(point);
        }
        let mut selected = self.original.clone();
        if self.operation == SelectionOperation::Replace {
            selected.clear();
        }
        if self.dragged
            && let Some(region) = self.region()
        {
            for &(vertex, p) in &self.points {
                if region.contains(p) {
                    if self.operation == SelectionOperation::Remove {
                        selected.remove(&vertex);
                    } else {
                        selected.insert(vertex, 1.);
                    }
                }
            }
        } else if !self.dragged
            && let Some((vertex, _)) = self
                .points
                .iter()
                .map(|(id, p)| (*id, crate::picking::distance2(*p, point)))
                .filter(|(_, d)| *d <= crate::picking::CONTROL_RADIUS.powi(2))
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            if self.operation == SelectionOperation::Remove
                || (self.operation == SelectionOperation::Add && selected.contains_key(&vertex))
            {
                selected.remove(&vertex);
            } else {
                selected.insert(vertex, 1.);
            }
        }
        self.selected = selected;
    }

    pub(super) fn overlay(&self, out: &mut OverlaySnapshot) {
        out.selection_operation = Some(self.operation.into());
        match self.tool {
            AnimationCanvasTool::Brush => {
                out.active_gesture = Some(CanvasGestureKind::BrushSelect);
                out.selection_brush = Some(OverlaySelectionBrush {
                    position: self.current,
                    radius: self.brush.diameter / 2.,
                    operation: self.operation.into(),
                    shape: self.brush.shape,
                    angle: self.brush.angle,
                });
            }
            AnimationCanvasTool::Lasso => {
                out.active_gesture = Some(CanvasGestureKind::LassoSelect);
                out.lasso.clone_from(&self.path);
            }
            _ => {
                out.active_gesture = Some(CanvasGestureKind::BoxSelect);
                out.marquee = self.dragged.then_some((self.press, self.current));
            }
        }
    }
}

impl Editor {
    pub fn animation_selected_vertices(&self, mesh: &str) -> Option<&BTreeMap<VertexId, f32>> {
        if let Some(g) = self.active_session()?.animation.selection_gesture.as_ref()
            && g.mesh.as_ref().is_some_and(|m| m.id == mesh)
        {
            return Some(&g.selected);
        }
        self.animation_vertex_selection(mesh)
    }

    pub fn animation_vertex_selection(&self, mesh: &str) -> Option<&BTreeMap<VertexId, f32>> {
        self.timeline_view()?.mesh_vertex_selections.get(mesh)
    }

    pub(super) fn begin_animation_selection(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
        operation: SelectionOperation,
    ) -> Result<ViewportInputUpdate> {
        ensure!(
            self.animation_pose_active(),
            "Pause in Motion only preview to select"
        );
        let (geometry, transform) = self
            .current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let scene = geometry
            .meshes
            .as_ref()
            .ok_or_else(|| anyhow!("Wait for mesh geometry"))?;
        let tool = self.animation_canvas_tool();
        let active = self
            .animation_pose_selection()
            .filter(|o| o.kind == ObjectKind::Mesh && scene.mesh_visible(&o.id));
        let mesh = active.cloned().or_else(|| {
            (tool == AnimationCanvasTool::Brush)
                .then(|| {
                    scene
                        .mesh_hits(transform.to_model(point))
                        .into_iter()
                        .map(|id| ObjectRef::new(ObjectKind::Mesh, id))
                        .find(|o| self.document().unwrap().object_state(o).visible())
                })
                .flatten()
        });
        let original = mesh
            .as_ref()
            .and_then(|m| self.animation_selected_vertices(&m.id))
            .cloned()
            .unwrap_or_default();
        let points = mesh
            .as_ref()
            .filter(|m| !self.document().unwrap().object_state(m).locked())
            .and_then(|m| scene.mesh(&m.id))
            .map_or_else(Vec::new, |m| {
                let driven: std::collections::HashSet<_> =
                    scene.glue_driven_vertices(&m.id).collect();
                m.vertices
                    .iter()
                    .filter(|(id, _)| !driven.contains(id))
                    .map(|&(id, p)| (id, transform.to_viewport(p)))
                    .collect()
            });
        let brush = self.brush_selection_settings();
        let mut gesture = AnimationSelectionGesture {
            frame: self
                .viewport_presentation(binding.viewport)
                .unwrap()
                .animation
                .unwrap(),
            tool,
            operation,
            press: point,
            current: point,
            path: vec![point],
            brush,
            stroke: crate::tools::SelectionStroke::new(point, brush),
            mesh,
            points,
            selected: if operation == SelectionOperation::Replace {
                Default::default()
            } else {
                original.clone()
            },
            original,
            dragged: false,
        };
        gesture.sample(point);
        let token =
            self.acquire_viewport_interaction(binding, ViewportInteractionKind::Selection)?;
        self.active_session_mut()
            .unwrap()
            .animation
            .selection_gesture = Some(gesture);
        Ok(ViewportInputUpdate {
            capture: Some(token),
            model_changed: false,
        })
    }

    pub(super) fn update_animation_selection(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        if !self.viewport_interaction_valid(token)
            || matches!(
                input,
                CanvasInput::Cancel
                    | CanvasInput::Move {
                        left_down: false,
                        ..
                    }
            )
        {
            self.cancel_viewport_interaction(token);
            return Ok(Default::default());
        }
        let finish = matches!(input, CanvasInput::Up { .. });
        if let CanvasInput::Move { point, .. } | CanvasInput::Up { point } = input {
            let gesture = self
                .active_session_mut()
                .unwrap()
                .animation
                .selection_gesture
                .as_mut()
                .unwrap();
            gesture.sample(point);
        }
        if !finish {
            return Ok(ViewportInputUpdate {
                capture: Some(token),
                model_changed: false,
            });
        }
        let g = self
            .active_session_mut()
            .unwrap()
            .animation
            .selection_gesture
            .take()
            .unwrap();
        self.cancel_viewport_interaction(token);
        if g.tool == AnimationCanvasTool::Brush && g.mesh.is_none() {
            return Ok(Default::default());
        }
        if let Some(mesh) = &g.mesh {
            if !g.dragged
                && g.tool != AnimationCanvasTool::Brush
                && !g.points.iter().any(|(_, p)| {
                    crate::picking::distance2(*p, g.press) <= crate::picking::CONTROL_RADIUS.powi(2)
                })
            {
                let hit = super::pose::selection_hit(self, token.binding, g.press);
                if hit.as_ref() != Some(mesh) {
                    let mut objects = self.workspace_selection().to_vec();
                    if let Some(object) = hit {
                        g.operation.click(&mut objects, object);
                    } else if g.operation == SelectionOperation::Replace {
                        objects.clear();
                    }
                    self.select_workspace_objects(token.binding.document, objects)?;
                    return Ok(Default::default());
                }
            }
            let unresolved = g
                .selected
                .keys()
                .copied()
                .find(|&id| self.selected_deform_influence(&mesh.id, id).is_err());
            self.select_workspace_objects(token.binding.document, vec![mesh.clone()])?;
            let view = &mut self
                .active_session_mut()
                .unwrap()
                .animation
                .timeline
                .current_mut()
                .unwrap()
                .view;
            let primary = unresolved
                .or_else(|| {
                    view.mesh_deform_vertices
                        .get(&mesh.id)
                        .copied()
                        .filter(|id| g.selected.contains_key(id))
                })
                .or_else(|| g.selected.keys().next_back().copied());
            if let Some(id) = primary {
                view.mesh_deform_vertices.insert(mesh.id.clone(), id);
            } else {
                view.mesh_deform_vertices.remove(&mesh.id);
            }
            view.mesh_vertex_selections
                .insert(mesh.id.clone(), g.selected);
        } else {
            let (geometry, transform) = self.current_pose_geometry(token.binding).unwrap();
            let scene = geometry.meshes.as_ref().unwrap();
            let states = self.document().unwrap().object_state_index();
            let mut selected = self.workspace_selection().to_vec();
            if g.dragged
                && let Some(region) = g.region()
            {
                let mut hits = scene.meshes_in_region(*transform, &states, Some(&region));
                hits.extend(
                    scene
                        .controls
                        .iter()
                        .filter(|c| {
                            c.enabled
                                && c.visible
                                && c.object.kind == ObjectKind::Deformer
                                && states.state(&c.object).visible()
                                && !states.is_locked(&c.object)
                                && !c.points.is_empty()
                                && c.points
                                    .iter()
                                    .all(|p| region.contains(transform.to_viewport(*p)))
                        })
                        .map(|c| c.object.clone()),
                );
                hits.extend(
                    geometry
                        .skeleton
                        .bones
                        .iter()
                        .filter(|b| {
                            states.state(&b.object).visible()
                                && !states.is_locked(&b.object)
                                && region.contains(transform.to_viewport(b.origin))
                                && region.contains(transform.to_viewport(b.tip))
                        })
                        .map(|b| b.object.clone()),
                );
                g.operation.apply(&mut selected, hits);
            } else if !g.dragged {
                let hit = super::pose::selection_hit(self, token.binding, g.press);
                if let Some(object) = hit {
                    g.operation.click(&mut selected, object);
                } else if g.operation == SelectionOperation::Replace {
                    selected.clear();
                }
            }
            self.select_workspace_objects(token.binding.document, selected)?;
        }
        Ok(Default::default())
    }
}
