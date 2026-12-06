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

struct ManualInteraction {
    tool: ManualTool,
    source_view: bool,
    edit_viewport: Option<crate::ViewportId>,
    gesture: Option<Gesture>,
}

impl Default for ManualInteraction {
    fn default() -> Self {
        Self {
            tool: ManualTool::Select,
            source_view: false,
            edit_viewport: None,
            gesture: None,
        }
    }
}

pub(super) struct ManualMeshMode {
    pub target: ManualMeshTarget,
    pub selected: Vec<VertexId>,
    pub selected_edge: Option<[VertexId; 2]>,
    pub diagnostic: Option<String>,
    pub blocked: Option<String>,
    hover: Hit,
    allocator: Arc<std::sync::Mutex<ManualVertexIdAllocator>>,
    projected: RefCell<HashMap<crate::ViewportId, ProjectedEdges>>,
}

impl ManualMeshMode {
    /// Publications update an operation source, not the lifetime of the mode.
    /// Invalid targets stay suspended so Undo can recover them and Exit stays available.
    pub fn reconcile(&mut self, document: &mut Document) {
        if self.blocked.is_none() && document.validate_manual_target(&self.target).is_ok() {
            return;
        }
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
            selected: Vec::new(),
            selected_edge: None,
            diagnostic: None,
            blocked: None,
            hover: Hit::Empty,
            allocator,
            projected: RefCell::new(HashMap::new()),
        }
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

    fn capture(
        &mut self,
        interaction: &ManualInteraction,
        document: &Document,
        frame: &CanvasFrame,
        event: CanvasInput,
    ) -> Option<Gesture> {
        let CanvasInput::Down {
            point,
            shift,
            alt,
            primary,
        } = event
        else {
            return None;
        };
        self.hover = self.hit(frame, point, interaction.source_view);
        // Resolve once at press time: releasing a modifier during a drag
        // must not change the gesture or the persistent toolbar tool.
        let tool = if primary {
            if shift {
                ManualTool::Delete
            } else {
                ManualTool::Create
            }
        } else {
            interaction.tool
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
        Some(Gesture {
            version: frame.version,
            transform: frame.transform,
            start: point,
            current: point,
            kind,
            moved: false,
        })
    }

    pub fn input(
        &mut self,
        interaction: &mut ManualInteraction,
        document: &mut Document,
        frame: &CanvasFrame,
        event: CanvasInput,
    ) -> Result<bool> {
        match event {
            CanvasInput::BrushTick { .. } => Ok(false),
            CanvasInput::Cancel => unreachable!("manual session cancels input"),
            CanvasInput::ModifiersChanged { .. } | CanvasInput::BrushResizeDown { .. } => Ok(false),
            CanvasInput::Leave => {
                self.hover = Hit::Empty;
                Ok(false)
            }
            CanvasInput::Down { .. } => Ok(false),
            CanvasInput::Move { point, left_down } => {
                if interaction.gesture.is_none() {
                    self.hover = self.hit(frame, point, interaction.source_view);
                    return Ok(false);
                }
                if !left_down {
                    interaction.gesture = None;
                    self.diagnostic = self.blocked.clone();
                    document.cancel_manual_mesh_gesture();
                    return Ok(true);
                }
                if interaction.gesture.as_ref().is_some_and(|g| {
                    matches!(g.kind, GestureKind::Connect(_) | GestureKind::Create(_))
                }) {
                    self.hover = self.hit(frame, point, interaction.source_view);
                }
                interaction.gesture.as_mut().unwrap().update(point, false);
                Ok(false)
            }
            CanvasInput::Up { point } => {
                let Some(mut gesture) = interaction.gesture.take() else {
                    return Ok(false);
                };
                let mut changed = false;
                gesture.update(point, true);
                let connecting = matches!(gesture.kind, GestureKind::Connect(_));
                match gesture.kind {
                    GestureKind::Drag(_) => unreachable!("session owns mesh drags"),
                    GestureKind::Region {
                        path,
                        operation,
                        hit,
                    } => {
                        if gesture.moved {
                            if let Some(region) = path.region(gesture.start, point) {
                                let ids = self.region_vertices(
                                    frame,
                                    gesture.transform,
                                    &region,
                                    interaction.source_view,
                                );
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
                                    interaction.source_view,
                                )?;
                            }
                        }
                    }
                    GestureKind::Create(hit) | GestureKind::Connect(hit) => {
                        if let Hit::Vertex(a) = hit {
                            self.selected = vec![a];
                            self.selected_edge = None;
                            let end = self.hit(frame, point, interaction.source_view);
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
                                changed = self.create_vertex_at(
                                    document,
                                    frame,
                                    point,
                                    end,
                                    Some(a),
                                    interaction.source_view,
                                )?;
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
                                    interaction.source_view,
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
        source_view: bool,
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
                    .projection(frame, source_view)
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
                if source_view {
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

    fn move_operation(
        &self,
        document: &Document,
        starts: &[ManualVertexTarget],
        pose: Option<&PoseMapping>,
        delta: crate::ModelVector,
        selected: &[(String, VertexId)],
    ) -> Result<ManualMeshOperation> {
        let targets = if let Some(pose) = pose {
            pose.move_targets_with_selection(starts, delta, selected)?
        } else {
            starts
                .iter()
                .map(|start| {
                    let base = self.target.mapping.position(start.uv);
                    let uv = self
                        .target
                        .mapping
                        .uv(Vec2::new(base.x + delta.x, base.y + delta.y))?;
                    Ok(ManualVertexTarget { id: start.id, uv })
                })
                .collect::<Result<Vec<_>>>()?
        };
        let model = document.model();
        let mesh = model
            .mesh(&self.target.object.id)
            .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
        let current: HashMap<_, _> = mesh
            .vertex_ids
            .iter()
            .copied()
            .zip(mesh.uvs.iter().copied())
            .collect();
        let motion_from = targets
            .iter()
            .map(|target| ManualVertexTarget {
                id: target.id,
                uv: current[&target.id],
            })
            .collect();
        Ok(ManualMeshOperation::MoveVertices {
            targets,
            motion_from: Some(motion_from),
        })
    }
}
