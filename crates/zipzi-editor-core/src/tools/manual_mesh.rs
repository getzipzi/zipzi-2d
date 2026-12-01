//! One document-scoped mesh mode, shared by all Modeling viewports.
use super::{
    CanvasFrame, CanvasInput, FrameVersion, OverlaySnapshot, OverlayVertex, OverlayVertexKind,
    region::{SelectionOperation, SelectionRegion},
};
use crate::{Document, ManualMeshTarget, ViewportPoint, ViewportTransform};
use anyhow::Result;
use std::{cell::RefCell, collections::HashMap, sync::Arc};
use zipzi_contract::authoring::ManualMeshOperation;
use zipzi_contract::authoring::ManualVertexTarget;
use zipzi_contract::authoring::MeshGeometry;
use zipzi_core::{Vec2, VertexId};
use zipzi_sdk::ManualVertexIdAllocator;
mod mapping;
mod projection;
mod session;
use mapping::{PoseMapping, PositionUvMap};
use projection::ProjectedEdges;
pub use session::ManualGlueControls;
pub(super) use session::ManualMeshSession;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ManualTool {
    #[default]
    Select,
    Lasso,
    Create,
    Delete,
}

/// An interior edge that can be fixed or released through the context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManualMeshEdge {
    pub endpoints: [VertexId; 2],
    pub constrained: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManualMeshFeedback {
    Empty,
    Vertex,
    AutomaticEdge,
    FixedEdge,
    ConnectStart,
    ConnectVertex,
    ConnectNewVertex,
    FixEdge,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Vertex(VertexId),
    Edge([VertexId; 2], EdgeHitKind),
    Empty,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeHitKind {
    Boundary,
    Constraint,
    Automatic,
}

enum GestureKind {
    Drag(Vec<ManualVertexTarget>),
    Region {
        path: SelectionPath,
        operation: SelectionOperation,
        hit: Hit,
    },
    Create(Hit),
    Connect(Hit),
    Delete(Hit),
}

enum SelectionPath {
    Rectangle,
    Lasso(Vec<ViewportPoint>),
}
impl SelectionPath {
    fn update(&mut self, point: ViewportPoint, complete: bool) {
        if let Self::Lasso(points) = self {
            let last = *points.last().unwrap();
            if last != point && (complete || crate::picking::distance2(last, point) >= 4.) {
                points.push(point);
            }
        }
    }
    fn region(&self, start: ViewportPoint, end: ViewportPoint) -> Option<SelectionRegion<'_>> {
        match self {
            Self::Rectangle => Some(SelectionRegion::rectangle(start, end)),
            Self::Lasso(points) => SelectionRegion::lasso(points),
        }
    }
    fn overlay(&self, start: ViewportPoint, end: ViewportPoint, out: &mut OverlaySnapshot) {
        match self {
            Self::Rectangle => out.marquee = Some((start, end)),
            Self::Lasso(points) => {
                out.lasso.clone_from(points);
                if out.lasso.last() != Some(&end) {
                    out.lasso.push(end);
                }
            }
        }
    }
}

struct Gesture {
    version: FrameVersion,
    transform: ViewportTransform,
    start: ViewportPoint,
    current: ViewportPoint,
    kind: GestureKind,
    moved: bool,
    pose: Option<PoseMapping>,
}
impl Gesture {
    fn selection_operation(&self) -> Option<super::CanvasSelectionOperation> {
        match &self.kind {
            GestureKind::Region { operation, .. } => Some((*operation).into()),
            GestureKind::Drag(starts) if starts.is_empty() => {
                Some(super::CanvasSelectionOperation::Remove)
            }
            _ => None,
        }
    }
    fn kind(&self) -> super::CanvasGestureKind {
        use super::CanvasGestureKind as K;
        match &self.kind {
            GestureKind::Drag(_) => K::Move,
            GestureKind::Region {
                operation: SelectionOperation::Replace,
                ..
            } if !self.moved => K::MeshAdd,
            GestureKind::Region {
                path: SelectionPath::Lasso(_),
                ..
            } => K::LassoSelect,
            GestureKind::Region { .. } => K::BoxSelect,
            GestureKind::Create(Hit::Vertex(_)) | GestureKind::Connect(Hit::Vertex(_)) => {
                K::MeshConnect
            }
            GestureKind::Create(_) if self.moved => K::Cancelled,
            GestureKind::Create(_) => K::MeshAdd,
            GestureKind::Connect(Hit::Edge(_, EdgeHitKind::Automatic)) if !self.moved => {
                K::MeshFixEdge
            }
            GestureKind::Connect(Hit::Edge(_, EdgeHitKind::Automatic)) => K::Cancelled,
            GestureKind::Connect(_) => K::Unavailable,
            GestureKind::Delete(Hit::Empty) => K::Unavailable,
            GestureKind::Delete(_) if self.moved => K::Cancelled,
            GestureKind::Delete(_) => K::MeshDelete,
        }
    }

    fn update(&mut self, point: ViewportPoint, complete: bool) {
        self.current = point;
        self.moved |= crate::picking::distance2(self.start, point) >= 9.;
        if let GestureKind::Region { path, .. } = &mut self.kind {
            path.update(point, complete);
        }
    }
    fn selection_overlay(&self, out: &mut OverlaySnapshot) {
        if self.moved {
            if let GestureKind::Region { path, .. } = &self.kind {
                path.overlay(self.start, self.current, out);
            }
        }
    }
}

pub(super) struct ManualMeshMode {
    pub target: ManualMeshTarget,
    pub tool: ManualTool,
    pub selected: Vec<VertexId>,
    pub selected_edge: Option<[VertexId; 2]>,
    pub diagnostic: Option<String>,
    pub blocked: Option<String>,
    hover: Hit,
    gesture: Option<Gesture>,
    allocator: Arc<std::sync::Mutex<ManualVertexIdAllocator>>,
    pub source_view: bool,
    pub edit_viewport: Option<crate::ViewportId>,
    projected: RefCell<HashMap<crate::ViewportId, ProjectedEdges>>,
}

impl ManualMeshMode {
    /// Publications update an operation source, not the lifetime of the mode.
    /// Invalid targets stay suspended so Undo can recover them and Exit stays available.
    pub fn reconcile(&mut self, document: &mut Document) {
        if self.blocked.is_none() && document.validate_manual_target(&self.target).is_ok() {
            return;
        }
        self.cancel(document);
        // A history publication can turn a fixed edge back into an automatic
        // edge while keeping the same endpoints and triangles. Its old accent
        // and hover state must not survive the topology change.
        self.selected_edge = None;
        self.hover = Hit::Empty;
        if let Err(error) = self.refresh_source(document) {
            let reason = format!("Mesh Edit paused: {error}");
            self.blocked = Some(reason.clone());
            self.diagnostic = Some(reason);
        }
    }

    pub(super) fn refresh_source(&mut self, document: &Document) -> Result<()> {
        self.target = document.manual_mesh_target_for(&self.target.object)?;
        self.blocked = None;
        self.diagnostic = None;
        self.projected.borrow_mut().clear();
        let model = document.model();
        if let Some(mesh) = model.mesh(&self.target.object.id) {
            self.selected.retain(|id| mesh.vertex_ids.contains(id));
            self.selected_edge = self.selected_edge.filter(|edge| {
                mesh.triangles
                    .iter()
                    .any(|triangle| edge.iter().all(|id| triangle.contains(id)))
            });
        }
        Ok(())
    }
    pub fn new(target: ManualMeshTarget, document: &Document) -> Self {
        let mesh = document.model().mesh(&target.object.id).unwrap().clone();
        let allocator = document.manual_vertex_allocator(
            &target.object.id,
            &MeshGeometry {
                vertex_ids: mesh.vertex_ids,
                positions: mesh.base_positions,
                uvs: mesh.uvs,
                triangles: mesh.triangles,
                meshing: mesh.meshing,
            },
        );
        Self {
            target,
            tool: ManualTool::Select,
            selected: Vec::new(),
            selected_edge: None,
            diagnostic: None,
            blocked: None,
            hover: Hit::Empty,
            gesture: None,
            allocator,
            source_view: false,
            edit_viewport: None,
            projected: RefCell::new(HashMap::new()),
        }
    }

    pub fn dragging(&self) -> bool {
        self.gesture.is_some()
    }

    pub fn viewport(&self) -> Option<crate::ViewportId> {
        self.gesture
            .as_ref()
            .map(|gesture| gesture.version.binding.viewport)
    }

    pub fn accepts_frame(&self, version: FrameVersion) -> bool {
        self.gesture.as_ref().is_some_and(|gesture| {
            version.binding.document == gesture.version.binding.document
                && version.scene >= gesture.version.scene
        })
    }

    pub fn cancel(&mut self, document: &mut Document) -> bool {
        let active = self.gesture.take().is_some();
        let changed = document.cancel_manual_mesh_gesture();
        self.diagnostic = self.blocked.clone();
        active || changed
    }
    pub fn settle(&mut self, document: &mut Document) -> Result<bool> {
        let active = self.gesture.take().is_some();
        let changed = document.has_manual_mesh_gesture();
        document.finish_manual_mesh_gesture()?;
        if changed {
            self.refresh_source(document)?;
        }
        Ok(active || changed)
    }

    pub fn select_all(&mut self, document: &Document) {
        if self.blocked.is_some() {
            return;
        }
        if let Some(mesh) = document.model().mesh(&self.target.object.id) {
            self.selected = mesh.vertex_ids.clone();
            self.selected_edge = None;
        }
    }

    pub fn delete_selection(&mut self, document: &mut Document) -> Result<bool> {
        if self.blocked.is_some() {
            return Ok(false);
        }
        let operation = if !self.selected.is_empty() {
            Some(ManualMeshOperation::DeleteVertices {
                ids: self.selected.clone(),
            })
        } else {
            self.selected_edge
                .map(|[a, b]| ManualMeshOperation::DeleteEdge { a, b })
        };
        let Some(operation) = operation else {
            return Ok(false);
        };
        let changed = self.apply_once(document, operation)?;
        if changed {
            self.selected.clear();
            self.selected_edge = None;
        }
        Ok(changed)
    }

    fn selected_starts(&self, document: &Document) -> Vec<ManualVertexTarget> {
        let model = document.model();
        let Some(mesh) = model.mesh(&self.target.object.id) else {
            return Vec::new();
        };
        mesh.vertex_ids
            .iter()
            .zip(&mesh.uvs)
            .filter(|(id, _)| self.selected.contains(id))
            .map(|(&id, &uv)| ManualVertexTarget { id, uv })
            .collect()
    }

    pub fn input(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
        event: CanvasInput,
    ) -> Result<bool> {
        if (self.blocked.is_some()
            || self
                .edit_viewport
                .is_some_and(|id| id != frame.version.binding.viewport))
            && !matches!(event, CanvasInput::Cancel)
        {
            return Ok(false);
        }
        match event {
            CanvasInput::BrushTick { .. } => Ok(false),
            CanvasInput::Cancel => Ok(self.cancel(document)),
            CanvasInput::ModifiersChanged { .. } | CanvasInput::BrushResizeDown { .. } => Ok(false),
            CanvasInput::Leave => {
                self.hover = Hit::Empty;
                Ok(false)
            }
            CanvasInput::Down {
                point,
                shift,
                alt,
                primary,
            } => {
                self.cancel(document);
                self.hover = self.hit(frame, point);
                // Resolve once at press time: releasing a modifier during a drag
                // must not change the gesture or the persistent toolbar tool.
                let tool = if primary {
                    if shift {
                        ManualTool::Delete
                    } else {
                        ManualTool::Create
                    }
                } else {
                    self.tool
                };
                let kind = if primary && !shift {
                    GestureKind::Connect(self.hover)
                } else {
                    match tool {
                        ManualTool::Select | ManualTool::Lasso => match self.hover {
                            Hit::Vertex(id) => {
                                if alt {
                                    self.selected.retain(|selected| *selected != id);
                                } else if shift {
                                    if !self.selected.contains(&id) {
                                        self.selected.push(id);
                                    }
                                } else if !self.selected.contains(&id) {
                                    self.selected = vec![id];
                                }
                                self.selected_edge = None;
                                GestureKind::Drag(self.selected_starts(document))
                            }
                            _ => GestureKind::Region {
                                path: if tool == ManualTool::Lasso {
                                    SelectionPath::Lasso(vec![point])
                                } else {
                                    SelectionPath::Rectangle
                                },
                                operation: SelectionOperation::from_modifiers(shift, alt),
                                hit: self.hover,
                            },
                        },
                        ManualTool::Create => GestureKind::Create(self.hover),
                        ManualTool::Delete => GestureKind::Delete(self.hover),
                    }
                };
                let pose = if !self.source_view && matches!(kind, GestureKind::Drag(_)) {
                    match PoseMapping::capture(document, frame, &self.target.object.id) {
                        Ok(pose) => Some(pose),
                        Err(error) => {
                            self.diagnostic = Some(error.to_string());
                            return Ok(false);
                        }
                    }
                } else {
                    None
                };
                self.gesture = Some(Gesture {
                    version: frame.version,
                    transform: frame.transform,
                    start: point,
                    current: point,
                    kind,
                    moved: false,
                    pose,
                });
                Ok(false)
            }
            CanvasInput::Move { point, left_down } => {
                if self.gesture.is_none() {
                    self.hover = self.hit(frame, point);
                    return Ok(false);
                }
                if !left_down {
                    return Ok(self.cancel(document));
                }
                if self.gesture.as_ref().is_some_and(|g| {
                    matches!(g.kind, GestureKind::Connect(_) | GestureKind::Create(_))
                }) {
                    self.hover = self.hit(frame, point);
                }
                self.update_drag(document, point)
            }
            CanvasInput::Up { point } => {
                let Some(gesture) = self.gesture.as_ref() else {
                    return Ok(false);
                };
                let drag = matches!(
                    gesture.kind,
                    GestureKind::Drag(_) | GestureKind::Region { .. }
                );
                let mut changed = if drag {
                    self.update_drag(document, point)?
                } else {
                    false
                };
                let mut gesture = self.gesture.take().unwrap();
                gesture.update(point, true);
                let connecting = matches!(gesture.kind, GestureKind::Connect(_));
                match gesture.kind {
                    GestureKind::Drag(_) => {
                        let had_candidate = document.has_manual_mesh_gesture();
                        document.finish_manual_mesh_gesture()?;
                        changed |= had_candidate;
                        if had_candidate {
                            self.refresh_source(document)?;
                        }
                    }
                    GestureKind::Region {
                        path,
                        operation,
                        hit,
                    } => {
                        if gesture.moved {
                            if let Some(region) = path.region(gesture.start, point) {
                                let ids = self.region_vertices(frame, gesture.transform, &region);
                                operation.apply(&mut self.selected, ids);
                                self.selected_edge = None;
                            }
                        } else {
                            self.selected_edge = match (operation, hit) {
                                (SelectionOperation::Add, Hit::Edge(ids, _)) => {
                                    self.selected.clear();
                                    Some(ids)
                                }
                                _ => None,
                            };
                            if operation == SelectionOperation::Replace {
                                changed = self.create_vertex_at(
                                    document,
                                    frame,
                                    gesture.start,
                                    hit,
                                    None,
                                )?;
                            }
                        }
                    }
                    GestureKind::Create(hit) | GestureKind::Connect(hit) => {
                        if let Hit::Vertex(a) = hit {
                            self.selected = vec![a];
                            self.selected_edge = None;
                            let end = self.hit(frame, point);
                            if let Hit::Vertex(b) = end {
                                if a != b {
                                    changed = self.apply_once(
                                        document,
                                        ManualMeshOperation::ConstrainEdge { a, b },
                                    )?;
                                }
                            } else if gesture.moved
                                || crate::picking::distance2(gesture.start, point) >= 9.
                            {
                                changed =
                                    self.create_vertex_at(document, frame, point, end, Some(a))?;
                            }
                        } else if !gesture.moved
                            && crate::picking::distance2(gesture.start, point) < 9.
                        {
                            if connecting {
                                if let Hit::Edge([a, b], EdgeHitKind::Automatic) = hit {
                                    changed = self.apply_once(
                                        document,
                                        ManualMeshOperation::ConstrainEdge { a, b },
                                    )?;
                                    if changed {
                                        self.hover = Hit::Edge([a, b], EdgeHitKind::Constraint);
                                    }
                                    self.selected.clear();
                                    self.selected_edge = Some([a, b]);
                                }
                            } else {
                                changed = self.create_vertex_at(
                                    document,
                                    frame,
                                    gesture.start,
                                    hit,
                                    None,
                                )?;
                            }
                        }
                    }
                    GestureKind::Delete(hit) => {
                        if gesture.moved || crate::picking::distance2(gesture.start, point) >= 9. {
                            return Ok(changed);
                        }
                        changed = match hit {
                            Hit::Vertex(id) => self.apply_once(
                                document,
                                ManualMeshOperation::DeleteVertices { ids: vec![id] },
                            )?,
                            Hit::Edge([a, b], _) => {
                                self.apply_once(document, ManualMeshOperation::DeleteEdge { a, b })?
                            }
                            _ => false,
                        };
                    }
                }
                Ok(changed)
            }
        }
    }

    fn create_vertex_at(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
        hit: Hit,
        from: Option<VertexId>,
    ) -> Result<bool> {
        let mesh = document
            .model()
            .mesh(&self.target.object.id)
            .unwrap()
            .clone();
        let transform = frame.transform;
        let mapped = (|| -> Result<Vec2> {
            let uv = if let Hit::Edge([a, b], _) = hit {
                let a = mesh.vertex_ids.iter().position(|id| *id == a).unwrap();
                let b = mesh.vertex_ids.iter().position(|id| *id == b).unwrap();
                let projection = self
                    .projection(frame)
                    .ok_or_else(|| anyhow::anyhow!("Mesh is unavailable in this frame"))?;
                let pa = projection.point(a);
                let pb = projection.point(b);
                let dx = (pb.x - pa.x) as f64;
                let dy = (pb.y - pa.y) as f64;
                anyhow::ensure!(
                    dx * dx + dy * dy > 0.,
                    "This edge is collapsed; use Edit on source image"
                );
                let t = (((point.x - pa.x) as f64 * dx + (point.y - pa.y) as f64 * dy)
                    / (dx * dx + dy * dy))
                    .clamp(0., 1.);
                let a = mesh.uvs[a];
                let b = mesh.uvs[b];
                Vec2::new(
                    (a.x as f64 + t * (b.x as f64 - a.x as f64)) as f32,
                    (a.y as f64 + t * (b.y as f64 - a.y as f64)) as f32,
                )
            } else {
                let position = transform.to_model(point);
                if self.source_view {
                    self.target.mapping.uv(Vec2::new(position.x, position.y))?
                } else {
                    let initial =
                        PositionUvMap::displayed(document, frame, &self.target.object.id)?
                            .uv(Vec2::new(position.x, position.y))?;
                    PoseMapping::capture(document, frame, &self.target.object.id)?
                        .insert_uv(position, initial)?
                }
            };
            Ok(uv)
        })();
        let uv = match mapped {
            Ok(uv) => uv,
            Err(error) => {
                self.diagnostic = Some(error.to_string());
                return Ok(false);
            }
        };
        let geometry = MeshGeometry {
            vertex_ids: mesh.vertex_ids,
            positions: mesh.base_positions,
            uvs: mesh.uvs,
            triangles: mesh.triangles,
            meshing: mesh.meshing,
        };
        let id = self.allocator.lock().unwrap().allocate(&geometry)?;
        let operation = match from {
            Some(from) => ManualMeshOperation::InsertConnectedVertex { from, id, uv },
            None => ManualMeshOperation::InsertVertex { id, uv },
        };
        let changed = self.apply_once(document, operation)?;
        if changed {
            self.selected = vec![id];
            self.selected_edge = None;
        }
        Ok(changed)
    }

    fn apply_once(
        &mut self,
        document: &mut Document,
        operation: ManualMeshOperation,
    ) -> Result<bool> {
        match document.apply_manual_mesh_once(&self.target, operation) {
            Ok(changed) => {
                self.diagnostic = None;
                if changed {
                    self.refresh_source(document)?;
                }
                Ok(changed)
            }
            Err(error) => {
                self.diagnostic = Some(error.to_string());
                Ok(false)
            }
        }
    }

    fn update_drag(&mut self, document: &mut Document, point: ViewportPoint) -> Result<bool> {
        let Some(gesture) = self.gesture.as_mut() else {
            return Ok(false);
        };
        gesture.update(point, false);
        let GestureKind::Drag(starts) = &gesture.kind else {
            return Ok(false);
        };
        if !gesture.moved || starts.is_empty() {
            return Ok(false);
        }
        let before = gesture.transform.to_model(gesture.start);
        let after = gesture.transform.to_model(point);
        let delta = Vec2::new(after.x - before.x, after.y - before.y);
        let targets: Result<Vec<_>> = if let Some(pose) = &gesture.pose {
            pose.move_targets(
                starts,
                crate::ModelVector {
                    x: delta.x,
                    y: delta.y,
                },
            )
        } else {
            starts
                .iter()
                .map(|start| {
                    let original = self.target.mapping.position(start.uv);
                    let target = Vec2::new(original.x + delta.x, original.y + delta.y);
                    Ok(ManualVertexTarget {
                        id: start.id,
                        uv: self.target.mapping.uv(target)?,
                    })
                })
                .collect()
        };
        let targets = match targets {
            Ok(targets) => targets,
            Err(error) => {
                self.diagnostic = Some(error.to_string());
                return Ok(false);
            }
        };
        let current: HashMap<_, _> = {
            let model = document.model();
            let mesh = model.mesh(&self.target.object.id).unwrap();
            mesh.vertex_ids
                .iter()
                .copied()
                .zip(mesh.uvs.iter().copied())
                .collect()
        };
        let operation = ManualMeshOperation::MoveVertices {
            targets,
            motion_from: Some(
                starts
                    .iter()
                    .map(|start| ManualVertexTarget {
                        id: start.id,
                        uv: current[&start.id],
                    })
                    .collect(),
            ),
        };
        match document.preview_manual_mesh(&self.target, operation) {
            Ok(changed) => {
                self.diagnostic = None;
                Ok(changed)
            }
            Err(error) => {
                self.diagnostic = Some(error.to_string());
                Ok(false)
            }
        }
    }
}
