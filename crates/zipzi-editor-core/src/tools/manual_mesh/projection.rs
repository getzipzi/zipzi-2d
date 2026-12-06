//! Screen-space geometry shared by picking, edge insertion, and overlay drawing.
use super::*;
use crate::canvas_topology::MeshTopology;

type ScreenLine = (ViewportPoint, ViewportPoint);
pub(super) struct ProjectedEdges {
    scene_revision: u64,
    topology: usize,
    mesh: usize,
    merged_positions: HashMap<VertexId, crate::ModelPoint>,
    transform: ViewportTransform,
    structural: Vec<ScreenLine>,
    automatic: Vec<ScreenLine>,
    truncated: bool,
}

pub(super) struct MeshProjection<'a> {
    mesh: &'a crate::picking::MeshGeometry,
    merged: HashMap<VertexId, crate::ModelPoint>,
    transform: ViewportTransform,
}

impl MeshProjection<'_> {
    pub(super) fn point(&self, slot: usize) -> ViewportPoint {
        let (id, p) = self.mesh.vertices[slot];
        self.transform
            .to_viewport(self.merged.get(&id).copied().unwrap_or(p))
    }

    fn line(&self, (a, b): (usize, usize)) -> ScreenLine {
        (self.point(a), self.point(b))
    }
}

impl ManualMeshMode {
    pub(super) fn projection<'a>(
        &self,
        frame: &'a CanvasFrame,
        source_view: bool,
    ) -> Option<MeshProjection<'a>> {
        Some(MeshProjection {
            mesh: frame.geometry.mesh(&self.target.object.id)?,
            merged: self.merged_positions(frame, source_view),
            transform: frame.transform,
        })
    }

    /// Endpoints share one editing position, used for topology lines and picking.
    /// The source frame still owns their independent pre-Glue artwork positions.
    fn merged_positions(
        &self,
        frame: &CanvasFrame,
        source_view: bool,
    ) -> HashMap<VertexId, crate::ModelPoint> {
        if source_view {
            return HashMap::new();
        }
        let mut result = HashMap::new();
        for glue in frame.geometry.topology.glues.iter() {
            let id = &self.target.object.id;
            let side = if glue.mesh_a == *id {
                0
            } else if glue.mesh_b == *id {
                1
            } else {
                continue;
            };
            if !frame
                .geometry
                .control(&glue.object.id)
                .is_some_and(|c| c.visible && c.enabled)
                || !frame.geometry.in_isolation_scope(&glue.object)
                || [&glue.mesh_a, &glue.mesh_b].into_iter().any(|mesh| {
                    !frame.geometry.mesh_visible(mesh)
                        || !frame.geometry.in_isolation_scope(&crate::ObjectRef::new(
                            crate::ObjectKind::Mesh,
                            mesh,
                        ))
                })
            {
                continue;
            }
            let (Some(a_mesh), Some(b_mesh)) = (
                frame.geometry.mesh(&glue.mesh_a),
                frame.geometry.mesh(&glue.mesh_b),
            ) else {
                continue;
            };
            for &(a, b) in &glue.pairs {
                let (Some(&(a_id, pa)), Some(&(b_id, pb))) =
                    (a_mesh.vertices.get(a), b_mesh.vertices.get(b))
                else {
                    continue;
                };
                let middle = crate::ModelPoint {
                    x: pa.x * 0.5 + pb.x * 0.5,
                    y: pa.y * 0.5 + pb.y * 0.5,
                };
                result
                    .entry(if side == 0 { a_id } else { b_id })
                    .or_insert(middle);
            }
        }
        result
    }

    pub(super) fn hit(&self, frame: &CanvasFrame, point: ViewportPoint, source_view: bool) -> Hit {
        self.nearest_hit(frame, point, source_view)
            .map_or(Hit::Empty, |(hit, _)| hit)
    }

    pub(super) fn nearest_hit(
        &self,
        frame: &CanvasFrame,
        point: ViewportPoint,
        source_view: bool,
    ) -> Option<(Hit, f32)> {
        let topology = frame.geometry.topology.meshes.get(&self.target.object.id)?;
        let projection = self.projection(frame, source_view)?;
        let mesh = projection.mesh;
        if let Some((id, distance)) = mesh
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, (id, _))| !projection.merged.contains_key(id))
            .map(|(slot, &(id, _))| (id, crate::picking::distance2(point, projection.point(slot))))
            .filter(|(_, distance)| *distance <= crate::canvas_style::POINT_HIT_RADIUS.powi(2))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Some((Hit::Vertex(id), distance));
        }
        for (edges, kind) in [
            (topology.boundary.as_ref(), EdgeHitKind::Boundary),
            (topology.user_edges.as_ref(), EdgeHitKind::Constraint),
            (topology.support_edges.as_ref(), EdgeHitKind::Constraint),
            (topology.automatic_edges.as_ref(), EdgeHitKind::Automatic),
        ] {
            if let Some(((a, b), distance)) = edges
                .iter()
                .copied()
                .map(|(a, b)| {
                    (
                        (a, b),
                        crate::picking::segment_distance2(
                            point,
                            projection.point(a),
                            projection.point(b),
                        ),
                    )
                })
                .filter(|(_, distance)| *distance <= crate::canvas_style::LINE_HIT_RADIUS.powi(2))
                .min_by(|a, b| a.1.total_cmp(&b.1))
            {
                let ids = [mesh.vertices[a].0, mesh.vertices[b].0];
                return Some((
                    Hit::Edge([ids[0].min(ids[1]), ids[0].max(ids[1])], kind),
                    distance,
                ));
            }
        }
        None
    }

    pub(super) fn region_vertices(
        &self,
        frame: &CanvasFrame,
        transform: ViewportTransform,
        region: &SelectionRegion<'_>,
        source_view: bool,
    ) -> Vec<VertexId> {
        let Some(projection) = self.projection(frame, source_view) else {
            return Vec::new();
        };
        projection
            .mesh
            .vertices
            .iter()
            .filter_map(|&(id, position)| {
                (!projection.merged.contains_key(&id)
                    && region.contains(transform.to_viewport(position)))
                .then_some(id)
            })
            .collect()
    }

    pub fn edge_at(
        &self,
        frame: &CanvasFrame,
        point: ViewportPoint,
        source_view: bool,
    ) -> Option<ManualMeshEdge> {
        if self.blocked.is_some() {
            return None;
        }
        match self.hit(frame, point, source_view) {
            Hit::Edge(endpoints, kind @ (EdgeHitKind::Constraint | EdgeHitKind::Automatic)) => {
                Some(ManualMeshEdge {
                    endpoints,
                    constrained: kind == EdgeHitKind::Constraint,
                })
            }
            _ => None,
        }
    }

    fn append_topology_lines(
        &self,
        frame: &CanvasFrame,
        topology: &Arc<MeshTopology>,
        projection: &MeshProjection<'_>,
        out: &mut OverlaySnapshot,
    ) -> bool {
        let topology_identity = Arc::as_ptr(topology) as usize;
        let mesh_identity = projection.mesh as *const _ as usize;
        let viewport = frame.version.binding.viewport;
        let mut cache = self.projected.borrow_mut();
        let current = cache.get(&viewport).is_some_and(|value| {
            value.scene_revision == frame.version.scene
                && value.topology == topology_identity
                && value.mesh == mesh_identity
                && value.merged_positions == projection.merged
                && value.transform == frame.transform
        });
        if !current {
            // Projection is local to a viewport. Topology remains shared by all viewports.
            const MAX_VIEWPORTS: usize = 8;
            const MAX_LINES: usize = 100_000;
            if cache.len() >= MAX_VIEWPORTS && !cache.contains_key(&viewport) {
                cache.clear();
            }
            let total = topology.boundary.len()
                + topology.user_edges.len()
                + topology.support_edges.len()
                + topology.automatic_edges.len();
            let structural: Vec<_> = topology
                .boundary
                .iter()
                .chain(topology.user_edges.iter())
                .chain(topology.support_edges.iter())
                .take(MAX_LINES)
                .map(|&edge| projection.line(edge))
                .collect();
            let automatic = topology
                .automatic_edges
                .iter()
                .take(MAX_LINES - structural.len())
                .map(|&edge| projection.line(edge))
                .collect();
            cache.insert(
                viewport,
                ProjectedEdges {
                    scene_revision: frame.version.scene,
                    topology: topology_identity,
                    mesh: mesh_identity,
                    merged_positions: projection.merged.clone(),
                    transform: frame.transform,
                    structural,
                    automatic,
                    truncated: total > MAX_LINES,
                },
            );
        }
        let projected = &cache[&viewport];
        out.lines.extend_from_slice(&projected.structural);
        out.automatic_lines.extend_from_slice(&projected.automatic);
        projected.truncated
    }

    pub(super) fn overlay(
        &self,
        interaction: &ManualInteraction,
        frame: &CanvasFrame,
        shift: bool,
        alt: bool,
    ) -> OverlaySnapshot {
        let mut out = OverlaySnapshot::default();
        let source_view = interaction.source_view;
        if interaction
            .edit_viewport
            .is_some_and(|id| id != frame.version.binding.viewport)
        {
            return out;
        }
        if let Some(reason) = &self.blocked {
            out.feedback.target_label = Some(self.target.object.id.clone());
            out.feedback.interaction_label = Some(reason.clone());
            out.feedback.point_unavailable = Some(reason.clone());
            out.feedback.unavailable = Some(reason.clone());
            return out;
        }
        let Some(projection) = self.projection(frame, source_view) else {
            return out;
        };
        let Some(topology) = frame.geometry.topology.meshes.get(&self.target.object.id) else {
            return out;
        };
        let mesh = projection.mesh;
        let truncated = self.append_topology_lines(frame, topology, &projection, &mut out);
        if source_view {
            let corners = [
                Vec2::new(0., 0.),
                Vec2::new(1., 0.),
                Vec2::new(1., 1.),
                Vec2::new(0., 1.),
            ]
            .map(|uv| {
                let p = self.target.mapping.position(uv);
                frame
                    .transform
                    .to_viewport(crate::ModelPoint { x: p.x, y: p.y })
            });
            for i in 0..4 {
                out.image_bounds.push((corners[i], corners[(i + 1) % 4]));
            }
        }
        if self.selected_edge.is_some() || matches!(self.hover, Hit::Edge(..)) {
            for edge in topology
                .boundary
                .iter()
                .chain(topology.user_edges.iter())
                .chain(topology.support_edges.iter())
                .chain(topology.automatic_edges.iter())
            {
                let ids = [mesh.vertices[edge.0].0, mesh.vertices[edge.1].0];
                let ids = [ids[0].min(ids[1]), ids[0].max(ids[1])];
                if self.selected_edge == Some(ids) {
                    out.accent_lines.push(projection.line(*edge));
                }
                if matches!(self.hover, Hit::Edge(hovered, _) if hovered == ids) {
                    out.hover_lines.push(projection.line(*edge));
                }
            }
        }
        for &(id, position) in &mesh.vertices {
            if projection.merged.contains_key(&id) {
                continue;
            }
            out.vertices.push(OverlayVertex {
                id,
                position: frame.transform.to_viewport(position),
                selected: self.selected.contains(&id),
                hovered: self.hover == Hit::Vertex(id),
                kind: OverlayVertexKind::Mesh,
                editable: true,
            });
        }
        let points = mesh
            .vertices
            .iter()
            .filter(|(id, _)| source_view && self.target.glue_vertices.contains(id))
            .map(|(id, p)| crate::OverlayGluePoint {
                position: frame.transform.to_viewport(*p),
                state: crate::GluePointState::Editable,
                selected: self.selected.contains(id),
                hovered: self.hover == Hit::Vertex(*id),
            })
            .collect();
        out.glues.push(crate::OverlayGlue {
            points,
            pairs: vec![],
            selected: false,
            hovered: false,
        });
        out.feedback.manual_mesh_feedback = Some(match self.hover {
            Hit::Vertex(_) => ManualMeshFeedback::Vertex,
            Hit::Edge(_, EdgeHitKind::Automatic) => ManualMeshFeedback::AutomaticEdge,
            Hit::Edge(..) => ManualMeshFeedback::FixedEdge,
            Hit::Empty => ManualMeshFeedback::Empty,
        });
        out.feedback.manual_mesh_delete_unavailable =
            matches!(self.hover, Hit::Vertex(id) if self.target.glue_vertices.contains(&id));
        out.feedback.selection_operation = match self.hover {
            Hit::Vertex(id) if alt && self.selected.iter().all(|selected| *selected == id) => {
                Some(crate::CanvasSelectionOperation::Remove)
            }
            Hit::Vertex(_) => None,
            _ => Some(SelectionOperation::from_modifiers(shift, alt).into()),
        };
        if let Some(gesture) = &interaction.gesture {
            out.feedback.active_gesture = Some(gesture.kind());
            out.feedback.selection_operation = gesture.selection_operation();
            if let GestureKind::Delete(Hit::Vertex(id)) = gesture.kind {
                out.feedback.manual_mesh_delete_unavailable =
                    self.target.glue_vertices.contains(&id);
            }
            gesture.selection_overlay(&mut out);
            match gesture.kind {
                GestureKind::Create(Hit::Vertex(id)) | GestureKind::Connect(Hit::Vertex(id)) => {
                    out.feedback.manual_mesh_feedback = Some(match self.hover {
                        Hit::Vertex(target) if target == id => ManualMeshFeedback::ConnectStart,
                        Hit::Vertex(_) => ManualMeshFeedback::ConnectVertex,
                        _ => ManualMeshFeedback::ConnectNewVertex,
                    });
                    if let Some((_, position)) =
                        mesh.vertices.iter().find(|(vertex, _)| *vertex == id)
                    {
                        if gesture.moved {
                            let end = if let Hit::Vertex(target) = self.hover {
                                mesh.vertices
                                    .iter()
                                    .find(|(id, _)| *id == target)
                                    .map(|(_, p)| frame.transform.to_viewport(*p))
                                    .unwrap_or(gesture.current)
                            } else {
                                gesture.current
                            };
                            out.gizmo_lines
                                .push((frame.transform.to_viewport(*position), end));
                        }
                    }
                }
                GestureKind::Connect(Hit::Edge(_, EdgeHitKind::Automatic)) => {
                    out.feedback.manual_mesh_feedback = Some(if gesture.moved {
                        ManualMeshFeedback::Cancelled
                    } else {
                        ManualMeshFeedback::FixEdge
                    });
                }
                _ => {}
            }
        }
        out.feedback.target_label = Some(self.target.object.id.clone());
        let tool = match interaction.gesture.as_ref().map(|gesture| &gesture.kind) {
            Some(GestureKind::Create(_) | GestureKind::Connect(_)) => ManualTool::Create,
            Some(GestureKind::Delete(_)) => ManualTool::Delete,
            _ => interaction.tool,
        };
        out.feedback.interaction_label = Some(if truncated {
            format!("Mesh Edit · {tool:?} · showing first 100000 edges")
        } else {
            format!("Mesh Edit · {tool:?}")
        });
        if let Some(reason) = &self.diagnostic {
            out.feedback.interaction_label = Some(reason.clone());
            out.feedback.point_unavailable = Some(reason.clone());
        }
        out.feedback.unavailable = self.diagnostic.clone();
        out
    }
}
