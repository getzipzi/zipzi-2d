//! Fixture selection uses displayed geometry; measured edits use normal GPUI input.
use super::*;
use zipzi_editor_core::{
    CanvasGestureKind, ControlKind, HitTarget, ObjectKind, ObjectRef, OverlaySnapshot,
    OverlayVertexKind, ViewportPoint,
};

const MESH_SCALE: u64 = 14;
const MESH_ROTATE: u64 = 15;
const MESH_MOVE: u64 = 16;
pub(super) const MESH_WORKLOADS: [u64; 5] = [6, 5, MESH_SCALE, MESH_ROTATE, MESH_MOVE];

pub(super) struct Drag {
    pub start: Point<Pixels>,
    pub selected: Vec<(u32, Point<Pixels>)>,
    pub object: ObjectRef,
    rotation_center: Option<Point<Pixels>>,
    scale_direction: Option<Point<Pixels>>,
    manual_destination: Option<Point<Pixels>>,
    bounds: Bounds<Pixels>,
}

impl Drag {
    pub fn position(&self, sample: usize, elapsed: Duration) -> Point<Pixels> {
        if CONFIG.get().unwrap().drag_wide {
            // Wall-clock motion keeps the requested speed independent of UI stalls.
            // Blend into a large in-canvas figure eight without an initial teleport.
            let t = elapsed.as_secs_f32();
            let phase = t * std::f32::consts::TAU * 2.;
            let radius_x = (self.bounds.size.width.as_f32() * 0.5 - 48.).clamp(0., 300.);
            let radius_y = (self.bounds.size.height.as_f32() * 0.5 - 88.).clamp(0., 220.);
            let target = self.bounds.center()
                + point(
                    px(phase.sin() * radius_x),
                    px((phase * 0.5).sin() * radius_y - 20.),
                );
            return self.start + (target - self.start) * (t / 0.15).min(1.);
        }
        let phase = sample as f32 * 0.13;
        if let Some(destination) = self.manual_destination {
            return self.start + (destination - self.start) * (0.3 + phase.sin() * 0.1);
        }
        if let Some(direction) = self.scale_direction {
            return self.start + direction * (10. + phase.sin() * 5.);
        }
        if let Some(center) = self.rotation_center {
            let (sin, cos) = (0.12 + phase.sin() * 0.18).sin_cos();
            let delta = self.start - center;
            center + point(delta.x * cos - delta.y * sin, delta.x * sin + delta.y * cos)
        } else {
            self.start + point(px(phase.sin() * 12.), px((phase * 0.7).cos() * 6.))
        }
    }
}

pub(super) fn mesh_gesture(mode: u64) -> CanvasGestureKind {
    match mode {
        MESH_SCALE => CanvasGestureKind::Scale,
        MESH_ROTATE => CanvasGestureKind::Rotate,
        _ => CanvasGestureKind::Move,
    }
}

fn mesh_frame_drag(
    mode: u64,
    object: &ObjectRef,
    overlay: &OverlaySnapshot,
    bounds: Bounds<Pixels>,
) -> Option<Drag> {
    let corners: Vec<_> = overlay
        .handles
        .iter()
        .filter(|h| h.editable && !(h.tangent || h.round || h.movement))
        .step_by(2)
        .collect();
    let top_left = corners.first()?.position;
    let bottom_right = corners.get(2)?.position;
    let center = bounds.origin
        + point(
            px((top_left.x + bottom_right.x) * 0.5),
            px((top_left.y + bottom_right.y) * 0.5),
        );
    let absolute = |p: ViewportPoint| bounds.origin + point(px(p.x), px(p.y));
    let starts: Vec<_> = match mode {
        MESH_SCALE => corners.iter().map(|h| h.position).collect(),
        MESH_ROTATE => overlay
            .handles
            .iter()
            .filter(|h| h.editable && h.round)
            .map(|h| h.position)
            .collect(),
        MESH_MOVE => overlay
            .handles
            .iter()
            .filter(|h| h.editable && h.movement)
            .map(|h| h.position)
            .collect(),
        _ => unreachable!(),
    };
    starts
        .into_iter()
        .map(|p| {
            let start = absolute(p);
            let offset = start - center;
            let length = offset.x.as_f32().hypot(offset.y.as_f32());
            let scale_direction =
                (mode == MESH_SCALE && length > 0.).then(|| offset * (1. / length));
            Drag {
                start,
                selected: Vec::new(),
                object: object.clone(),
                rotation_center: (mode == MESH_ROTATE).then_some(center),
                scale_direction,
                manual_destination: None,
                bounds,
            }
        })
        .find(|drag| {
            (mode != MESH_SCALE || drag.scale_direction.is_some())
                && [
                    drag.start,
                    drag.position(0, Duration::ZERO),
                    drag.position(12, Duration::ZERO),
                    drag.position(36, Duration::ZERO),
                ]
                .into_iter()
                .all(|p| {
                    p.x >= bounds.left() + px(40.)
                        && p.x <= bounds.right() - px(40.)
                        && p.y >= bounds.top() + px(40.)
                        && p.y <= bounds.bottom() - px(80.)
                })
        })
}

pub(super) fn frame_ready(view: &EditorView) -> bool {
    let (Some(shown), Some(evaluated), Some(_document)) = (
        view.modeling_frame(),
        view.editor.evaluated_frame(),
        view.editor.document(),
    ) else {
        return false;
    };
    view.editor.has_presented_frame(Some(shown.canvas.version))
        && std::sync::Arc::ptr_eq(&shown.canvas.geometry.source.viewport_frame, &evaluated)
        && Some(shown.canvas.transform)
            == zipzi_editor_core::ViewportTransform::new(
                view.editor.canvas_metrics(),
                view.editor.view(),
            )
}

pub(super) fn prepare(
    view: &mut EditorView,
    mode: u64,
    fixed_mesh: Option<&ObjectRef>,
    cx: &mut Context<EditorView>,
) -> anyhow::Result<Drag> {
    let config = CONFIG.get().unwrap();
    let frame = view
        .modeling_frame()
        .context("no displayed canvas")?
        .canvas
        .clone();
    ensure!(
        view.editor.has_presented_frame(Some(frame.version)),
        "stale canvas frame"
    );
    let bounds = view
        .dock
        .as_ref()
        .unwrap()
        .active_viewport()
        .read(cx)
        .benchmark_bounds()
        .context("canvas has no bounds")?;
    let scene = &frame.geometry;
    let required = if mode == 6 { config.vertices } else { 1 };
    let mesh_frame = mode >= MESH_SCALE;
    let mut candidates: Vec<(ObjectRef, usize)> = if mode <= 6 || mesh_frame {
        scene
            .meshes
            .iter()
            .filter(|m| scene.mesh_visible(&m.id))
            .map(|m| (ObjectRef::new(ObjectKind::Mesh, &m.id), m.vertices.len()))
            .collect()
    } else {
        let kind = if mode == 7 {
            ControlKind::Warp
        } else {
            ControlKind::Rotation
        };
        scene
            .controls
            .iter()
            .filter(|c| c.enabled && c.kind == kind)
            .map(|c| {
                (
                    c.object.clone(),
                    scene
                        .member_meshes(&c.object)
                        .iter()
                        .filter(|m| scene.mesh_visible(&m.id))
                        .map(|m| m.vertices.len())
                        .sum(),
                )
            })
            .filter(|(_, count)| *count > 0)
            .collect()
    };
    // Stable sort preserves scene order for equal sizes (import IDs may be random).
    candidates.sort_by(|a, b| b.1.cmp(&a.1));
    let requested = match mode {
        5 | 6 | MESH_SCALE | MESH_ROTATE | MESH_MOVE => config.mesh.as_deref(),
        7 => config.warp.as_deref(),
        _ => config.rotation.as_deref(),
    };
    for (object, affected_vertices) in candidates {
        if fixed_mesh.is_some_and(|fixed| fixed != &object)
            || requested.is_some_and(|id| {
                id != object.id && (!config.mesh_transforms || id != scene.index.name(&object))
            })
        {
            continue;
        }
        view.editor
            .execute(EditorCommand::SelectObjects(Vec::new()))?;
        view.editor
            .execute(EditorCommand::SelectObject(object.clone()))?;
        if config.manual_mesh
            && view
                .editor
                .document()
                .unwrap()
                .manual_mesh_target()
                .is_err()
        {
            continue;
        }
        let overlay = view.editor.overlay();
        if !config.manual_mesh && overlay.feedback.unavailable.is_some() {
            continue;
        }
        let frame_drag = if config.mesh_transforms {
            // All workloads use the same mesh, with every grip reachable.
            let Some(scale) = mesh_frame_drag(MESH_SCALE, &object, &overlay, bounds) else {
                continue;
            };
            let Some(rotate) = mesh_frame_drag(MESH_ROTATE, &object, &overlay, bounds) else {
                continue;
            };
            let Some(move_mesh) = mesh_frame_drag(MESH_MOVE, &object, &overlay, bounds) else {
                continue;
            };
            match mode {
                MESH_SCALE => Some(scale),
                MESH_ROTATE => Some(rotate),
                MESH_MOVE => Some(move_mesh),
                _ => None,
            }
        } else {
            None
        };
        let manual_vertices: Vec<_> = if mode == 8 {
            scene
                .controls
                .iter()
                .find(|control| control.object == object)
                .and_then(|control| scene.deformer_gizmo(control, frame.transform))
                .map(|gizmo| zipzi_editor_core::OverlayVertex {
                    id: 0,
                    position: zipzi_editor_core::ViewportPoint {
                        x: (gizmo.center.x + gizmo.handles[0].1.x) * 0.5,
                        y: (gizmo.center.y + gizmo.handles[0].1.y) * 0.5,
                    },
                    kind: OverlayVertexKind::RotationTip,
                    selected: false,
                    hovered: false,
                    editable: true,
                })
                .into_iter()
                .collect()
        } else if config.manual_mesh {
            let document = view.editor.document().unwrap();
            let host = document.runtime_host();
            let runtime = host.read();
            let source = runtime
                .session_read(host.client_id(), document.runtime_session_id())?
                .snapshot()
                .document()
                .mesh(&object.id)
                .unwrap();
            scene
                .mesh(&object.id)
                .unwrap()
                .vertices
                .iter()
                .enumerate()
                .filter(|(slot, _)| {
                    (0.15..0.85).contains(&source.uvs[*slot].x)
                        && (0.15..0.85).contains(&source.uvs[*slot].y)
                })
                .map(|(_, &(id, p))| zipzi_editor_core::OverlayVertex {
                    id,
                    position: frame.transform.to_viewport(p),
                    kind: OverlayVertexKind::Mesh,
                    selected: false,
                    hovered: false,
                    editable: true,
                })
                .collect()
        } else {
            vec![]
        };
        let mut selected = Vec::new();
        let mut rotation_center = None;
        let mut manual_destination = None;
        for vertex in if mesh_frame {
            &[]
        } else if config.manual_mesh || mode == 8 {
            &manual_vertices[..]
        } else {
            &overlay.vertices
        } {
            let p = vertex.position;
            let absolute = bounds.origin + point(px(p.x), px(p.y));
            // Keep the complete motion inside the canvas, away from floating controls.
            if p.x < 40.
                || p.y < 40.
                || p.x > bounds.size.width.as_f32() - 40.
                || p.y > bounds.size.height.as_f32() - 80.
            {
                continue;
            }
            let hit = scene.hit(
                p,
                frame.transform,
                std::slice::from_ref(&object),
                view.editor.active_tool(),
                view.editor.deformer_visibility(),
            );
            let valid = if config.manual_mesh {
                true
            } else if mode == 8 {
                vertex.kind == OverlayVertexKind::RotationTip
                    && hit == Some(HitTarget::RotationHandle(object.clone()))
            } else {
                matches!(hit, Some(HitTarget::Component(ref c)) if c.object == object && c.id == vertex.id)
            };
            if !valid {
                continue;
            }
            if mode == 8 {
                let origin = overlay
                    .vertices
                    .iter()
                    .find(|v| v.kind == OverlayVertexKind::RotationCenter)
                    .context("rotation has no origin")?
                    .position;
                rotation_center = Some(bounds.origin + point(px(origin.x), px(origin.y)));
                let radius = (p.x - origin.x).hypot(p.y - origin.y);
                if radius < 40. {
                    continue;
                }
            }
            if config.manual_mesh {
                let mesh = scene.mesh(&object.id).unwrap();
                let positions: std::collections::HashMap<_, _> =
                    mesh.vertices.iter().copied().collect();
                let destination = mesh
                    .triangles
                    .iter()
                    .filter(|t| t.contains(&vertex.id))
                    .map(|t| {
                        let p = zipzi_editor_core::ModelPoint {
                            x: t.iter().map(|id| positions[id].x).sum::<f32>() / 3.,
                            y: t.iter().map(|id| positions[id].y).sum::<f32>() / 3.,
                        };
                        let p = frame.transform.to_viewport(p);
                        let distance = (p.x - vertex.position.x).hypot(p.y - vertex.position.y);
                        (distance, bounds.origin + point(px(p.x), px(p.y)))
                    })
                    .max_by(|a, b| a.0.total_cmp(&b.0));
                let Some((_, destination)) = destination.filter(|(d, _)| *d > 24.) else {
                    continue;
                };
                manual_destination = Some(destination);
            }
            selected.push((vertex.id, absolute));
            if selected.len() == required {
                break;
            }
        }
        if !mesh_frame && selected.len() != required {
            continue;
        }
        let drag = frame_drag.unwrap_or_else(|| Drag {
            start: selected[0].1,
            selected,
            object: object.clone(),
            rotation_center,
            scale_direction: None,
            manual_destination,
            bounds,
        });
        if (0..config.samples + config.warmup).any(|sample| {
            !bounds.contains(&drag.position(
                sample,
                Duration::from_secs_f64(sample as f64 / config.hz as f64),
            ))
        }) {
            continue;
        }
        eprintln!(
            "benchmark fixture: {}",
            serde_json::json!({
                "mode": mode, "object": object.id, "name": scene.index.name(&object),
                "component_ids": drag.selected.iter().map(|(id, _)| id).collect::<Vec<_>>(),
                "affected_vertices": affected_vertices,
                "physical_size": frame.transform.metrics.physical_size(),
            })
        );
        frame_trace::emit(
            frame_trace::next_id(),
            "benchmark_fixture",
            &[
                ("mode", mode),
                ("components", drag.selected.len() as u64),
                ("affected_vertices", affected_vertices as u64),
            ],
        );
        if config.manual_mesh {
            view.editor
                .enter_manual_mesh(view.editor.active_id().unwrap())?;
        }
        view.redraw(cx);
        return Ok(drag);
    }
    anyhow::bail!(
        "mode {mode}: no editable, visible target with {required} reachable controls (requested: {requested:?}); use a model with mesh, Warp and Rotation controls at editable keyforms"
    )
}

impl Drag {
    pub(super) fn mesh_positions(
        &self,
        view: &EditorView,
    ) -> anyhow::Result<Vec<zipzi_core::Vec2>> {
        let frame = view
            .editor
            .evaluated_frame()
            .context("no evaluated mesh frame")?;
        let mesh = frame
            .drawables
            .iter()
            .find(|d| d.id == self.object.id)
            .context("selected mesh missing from the evaluated frame")?;
        Ok(mesh.positions.clone())
    }

    pub(super) fn verify_mesh_edit(
        &self,
        view: &EditorView,
        before: &[zipzi_core::Vec2],
    ) -> anyhow::Result<usize> {
        let after = self.mesh_positions(view)?;
        let model = view.editor.document().unwrap().skeletal_document();
        let mesh = model.mesh(&self.object.id).context("edited mesh missing")?;
        ensure!(
            before.len() == after.len() && before.len() == mesh.vertex_ids.len(),
            "mesh drag changed topology"
        );
        let mut changed = 0;
        for ((before, after), id) in before.iter().zip(after).zip(&mesh.vertex_ids) {
            let moved = (after.x - before.x).hypot(after.y - before.y) > 0.002;
            changed += usize::from(moved);
            if !self.selected.is_empty() {
                ensure!(
                    moved == self.selected.iter().any(|(selected, _)| selected == id),
                    "vertex {id} did not match the intended edit scope"
                );
            }
        }
        ensure!(
            changed > 0 && (!self.selected.is_empty() || changed > before.len() / 2),
            "mesh drag did not visibly change the intended geometry"
        );
        Ok(changed)
    }
}

pub(super) fn select_components(
    view: &WeakEntity<EditorView>,
    drag: &Drag,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<()> {
    if drag.rotation_center.is_some() {
        return Ok(());
    }
    for (index, (_, position)) in drag.selected.iter().enumerate() {
        dispatch_pointer(
            window,
            MouseDownEvent {
                button: MouseButton::Left,
                position: *position,
                click_count: 1,
                modifiers: Modifiers {
                    shift: index > 0,
                    ..Default::default()
                },
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        dispatch_pointer(
            window,
            MouseUpEvent {
                button: MouseButton::Left,
                position: *position,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    }
    view.update(cx, |view, _| {
        let selected: Vec<_> = view
            .editor
            .overlay()
            .vertices
            .into_iter()
            .filter(|v| v.selected)
            .map(|v| v.id)
            .collect();
        ensure!(
            selected.len() == drag.selected.len()
                && drag.selected.iter().all(|(id, _)| selected.contains(id)),
            "component selection did not reach the intended controls"
        );
        Ok(())
    })?
}
