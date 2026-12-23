//! Object and vertex selection on the presented animation frame. Selection never creates
//! a motion candidate or writes into the modeling document selection.
use crate::tools::region::{LassoPath, SelectionOperation, SelectionRegion};
use crate::tools::selection::SelectionScope;
use crate::*;
use anyhow::Result;
use std::sync::Arc;

pub(crate) struct AnimationSelectionGesture {
    identity: AnimationViewportIdentity,
    states: Arc<ObjectStateIndex>,
    objects: Vec<ObjectRef>,
    scope: SelectionScope,
    vertices: Vec<ComponentRef>,
    hit: Option<ObjectRef>,
    operation: SelectionOperation,
    start: ViewportPoint,
    current: ViewportPoint,
    dragged: bool,
    lasso: Option<LassoPath>,
    brush: Option<AnimationBrush>,
    resize: Option<BrushSelectionSettings>,
}

struct AnimationBrush {
    settings: BrushSelectionSettings,
    stroke: crate::tools::SelectionStroke,
    points: Vec<(ComponentRef, ViewportPoint, f32)>,
}

impl AnimationBrush {
    fn dab(&mut self, point: ViewportPoint, operation: SelectionOperation) {
        if let Some(sample) = self.stroke.sample(point, self.settings, operation) {
            for (_, position, weight) in &mut self.points {
                if let Some(value) = sample(*position, *weight) {
                    // Function vertices are a binary selection. A soft erase
                    // must clear a touched vertex even at the default 20% strength.
                    *weight = if operation == SelectionOperation::Remove {
                        0.
                    } else {
                        value
                    };
                }
            }
        }
    }
}

impl AnimationSelectionGesture {
    // Re-presenting an unchanged pose can advance both request counters and the
    // acceptance floor. Keep every value that affects picking, including time,
    // document generation, draft identity, viewport transform and metrics.
    fn matches_frame(&self, current: AnimationViewportIdentity) -> bool {
        let mut pressed = self.identity;
        pressed.request = current.request;
        pressed.content.request = current.content.request;
        pressed.content.acceptance_floor = current.content.acceptance_floor;
        pressed == current
    }

    pub(super) fn overlay(&self, identity: AnimationViewportIdentity, out: &mut OverlaySnapshot) {
        if !self.matches_frame(identity) {
            return;
        }
        if let Some(settings) = self.resized_brush() {
            out.feedback.active_gesture = Some(CanvasGestureKind::BrushResize);
            out.selection_brush = Some(OverlaySelectionBrush {
                position: self.start,
                radius: settings.diameter / 2.,
                shape: settings.shape,
                angle: settings.angle,
                operation: CanvasSelectionOperation::Replace,
            });
            return;
        }
        if let Some(brush) = &self.brush {
            out.feedback.active_gesture = Some(CanvasGestureKind::BrushSelect);
            out.feedback.selection_operation = Some(self.operation.into());
            out.selection_brush = Some(OverlaySelectionBrush {
                position: self.current,
                radius: brush.settings.diameter / 2.,
                shape: brush.settings.shape,
                angle: brush.settings.angle,
                operation: self.operation.into(),
            });
            return;
        }
        out.feedback.active_gesture = Some(if self.lasso.is_some() {
            CanvasGestureKind::LassoSelect
        } else {
            CanvasGestureKind::BoxSelect
        });
        out.feedback.selection_operation = Some(
            if !self.dragged
                && self.operation == SelectionOperation::Add
                && self.scope != SelectionScope::Points
                && self.hit.as_ref().is_some_and(|o| self.objects.contains(o))
            {
                CanvasSelectionOperation::Toggle
            } else {
                self.operation.into()
            },
        );
        if self.dragged {
            if let Some(path) = &self.lasso {
                path.overlay(self.current, out);
            } else {
                out.marquee = Some((self.start, self.current));
            }
        }
    }

    fn resized_brush(&self) -> Option<BrushSelectionSettings> {
        let mut s = self.resize?;
        s.diameter = (s.diameter + 2. * (self.current.x - self.start.x)).clamp(
            BrushSelectionSettings::MIN_DIAMETER,
            BrushSelectionSettings::MAX_DIAMETER,
        );
        Some(s)
    }
    pub(super) fn brush_preview(
        &self,
        id: AnimationViewportIdentity,
    ) -> Option<impl Iterator<Item = &ComponentRef>> {
        let brush = self.brush.as_ref().filter(|_| self.matches_frame(id))?;
        Some(
            brush
                .points
                .iter()
                .filter(|(_, _, weight)| *weight > 0.)
                .map(|(c, _, _)| c),
        )
    }

    fn click(self, editor: &mut Editor) -> Result<()> {
        if let Some(objects) =
            self.operation
                .object_click(&self.objects, !self.vertices.is_empty(), self.hit.as_ref())
        {
            editor.select_workspace_objects(self.identity.binding.document, objects)?;
        } else {
            editor.set_animation_vertices(Vec::new());
        }
        Ok(())
    }
}

impl Editor {
    pub(crate) fn set_animation_vertices(&mut self, vertices: Vec<ComponentRef>) {
        let session = &mut self.active_session_mut().unwrap().animation;
        if session.tools.active == ToolId::BoneWeights {
            session.tools.components = vertices;
            return;
        }
        let selection = &mut session.playback.selection;
        if let Some(primary) = vertices.last() {
            selection.inspected = Some(primary.object.clone());
            selection.inspected_field = None;
            if let Some(state) = session.timeline.current_mut() {
                state
                    .view
                    .mesh_deform_vertices
                    .insert(primary.object.id.clone(), primary.id);
            }
        }
        selection.vertices = vertices;
    }

    pub(super) fn animation_region_scope(&self) -> SelectionScope {
        let target = self.canvas_object_target();
        if matches!(
            self.active_tool(),
            ToolId::Select | ToolId::Lasso | ToolId::BrushSelect
        ) && self.animation().is_some_and(|a| a.shows_pose_handles())
        {
            SelectionScope::resolve(self.workspace_selection(), target)
        } else {
            SelectionScope::Objects(target)
        }
    }

    pub(crate) fn animation_selection_frame(
        &self,
        binding: ViewportBinding,
    ) -> Option<CanvasFrame> {
        let id = self.viewport_presentation(binding.viewport)?.animation?;
        if id.binding != binding || self.cursor_physics_active() {
            return None;
        }
        self.animation_object_frame(id)
    }

    pub(crate) fn select_all_animation(&mut self, binding: ViewportBinding) -> Result<()> {
        let frame = self
            .animation_selection_frame(binding)
            .ok_or_else(|| anyhow::anyhow!("Wait for the current animation frame"))?;
        let scope = if self.active_tool() == ToolId::BoneWeights {
            if self.bone_weight_controls().is_none() {
                return Ok(());
            }
            SelectionScope::Points
        } else {
            self.animation_region_scope()
        };
        self.select_animation_region(&frame, scope, SelectionOperation::Replace, None)
    }

    fn select_animation_region(
        &mut self,
        frame: &CanvasFrame,
        scope: SelectionScope,
        operation: SelectionOperation,
        region: Option<&SelectionRegion<'_>>,
    ) -> Result<()> {
        let binding = frame.version.binding;
        let states = self.document().unwrap().object_state_index();
        let objects = self.workspace_selection();
        match scope.for_scene(&frame.geometry, objects, &states) {
            SelectionScope::Objects(target) => {
                let hits = frame.geometry.objects_in_region(
                    target,
                    frame.transform,
                    objects,
                    self.animation_visibility(binding),
                    &states,
                    region,
                );
                let mut next = objects.to_vec();
                operation.apply(&mut next, hits);
                self.select_workspace_objects(binding.document, next)
            }
            SelectionScope::Points => {
                let mut hits = Vec::new();
                if self.active_tool() == ToolId::BoneWeights {
                    for object in objects {
                        if object.kind != ObjectKind::Deformer
                            || states.is_locked(object)
                            || !frame.geometry.in_isolation_scope(object)
                        {
                            continue;
                        }
                        if let Some(grid) = frame
                            .geometry
                            .control(&object.id)
                            .filter(|c| c.enabled && c.visible)
                        {
                            for (i, &point) in grid.points.iter().enumerate() {
                                if region
                                    .is_none_or(|r| r.contains(frame.transform.to_viewport(point)))
                                {
                                    hits.push(ComponentRef {
                                        object: object.clone(),
                                        id: i as u32,
                                    });
                                }
                            }
                        }
                    }
                }
                frame.geometry.visit_mesh_points(
                    objects,
                    frame.transform,
                    &states,
                    |object, id, point| {
                        if region.is_none_or(|r| r.contains(point)) {
                            hits.push(ComponentRef {
                                object: object.clone(),
                                id,
                            });
                        }
                    },
                );
                let mut vertices = self.canvas_components().to_vec();
                operation.apply(&mut vertices, hits);
                self.set_animation_vertices(vertices);
                Ok(())
            }
        }
    }

    pub(super) fn begin_animation_selection(
        &mut self,
        identity: AnimationViewportIdentity,
        point: ViewportPoint,
        hit: Option<ObjectRef>,
        shift: bool,
        alt: bool,
        resizing: bool,
    ) -> Result<ViewportInputUpdate> {
        let binding = identity.binding;
        let operation = SelectionOperation::from_modifiers(shift, alt);
        let brush = if !resizing && self.active_tool() == ToolId::BrushSelect {
            let Some(frame) = self.animation_object_frame(identity) else {
                return Ok(Default::default());
            };
            if self.animation_region_scope() != SelectionScope::Points {
                let hit = self
                    .animation_pick(&frame, point, false)
                    .map(|p| p.object().clone());
                if let Some(objects) =
                    operation.object_click(self.workspace_selection(), false, hit.as_ref())
                {
                    self.select_workspace_objects(binding.document, objects)?;
                }
                return Ok(Default::default());
            }
            let settings = self.brush_selection_settings();
            let mut brush = AnimationBrush {
                settings,
                stroke: crate::tools::SelectionStroke::new(point, settings),
                points: Vec::new(),
            };
            let previous: std::collections::HashSet<_> = self.canvas_components().iter().collect();
            frame.geometry.visit_mesh_points(
                self.workspace_selection(),
                frame.transform,
                &self.document().unwrap().object_state_index(),
                |object, id, pos| {
                    let c = ComponentRef {
                        object: object.clone(),
                        id,
                    };
                    let weight =
                        if operation != SelectionOperation::Replace && previous.contains(&c) {
                            1.
                        } else {
                            0.
                        };
                    brush.points.push((c, pos, weight));
                },
            );
            if brush.points.is_empty() {
                return Ok(Default::default());
            }
            brush.dab(point, operation);
            Some(brush)
        } else {
            None
        };
        let gesture = AnimationSelectionGesture {
            resize: resizing.then(|| self.brush_selection_settings()),
            brush,
            identity,
            states: self.document().unwrap().object_state_index(),
            objects: self.workspace_selection().to_vec(),
            scope: self.animation_region_scope(),
            vertices: self.canvas_components().to_vec(),
            hit,
            operation,
            start: point,
            current: point,
            dragged: false,
            lasso: (self.active_tool() == ToolId::Lasso).then(|| LassoPath::new(point)),
        };
        // A running preview advances between press and release. Keep the existing
        // immediate click on the frame the user actually saw.
        if self
            .animation()
            .is_some_and(|a| a.playing || a.is_scrubbing())
        {
            if !resizing {
                gesture.click(self)?;
            }
            return Ok(Default::default());
        }
        let owner = self
            .acquire_viewport_interaction(binding, ViewportInteractionKind::AnimationSelection)?;
        self.animation_selection = Some(gesture);
        Ok(ViewportInputUpdate {
            capture: Some(owner),
            ..Default::default()
        })
    }

    pub(super) fn update_animation_selection(
        &mut self,
        owner: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        if !self.viewport_interaction_valid(owner) {
            self.cancel_viewport_interaction(owner);
            return Ok(Default::default());
        }
        let (point, finish) = match input {
            CanvasInput::Move {
                point,
                left_down: true,
            } => (point, false),
            CanvasInput::Up { point } => (point, true),
            CanvasInput::Cancel
            | CanvasInput::Move {
                left_down: false, ..
            } => {
                self.cancel_viewport_interaction(owner);
                return Ok(Default::default());
            }
            _ => {
                return Ok(ViewportInputUpdate {
                    capture: Some(owner),
                    ..Default::default()
                });
            }
        };
        if !point.x.is_finite() || !point.y.is_finite() {
            self.cancel_viewport_interaction(owner);
            anyhow::bail!("Invalid pointer position");
        }
        let gesture = self.animation_selection.as_mut().unwrap();
        gesture.current = point;
        if let Some(brush) = &mut gesture.brush {
            brush.dab(point, gesture.operation);
        }
        gesture.dragged |= crate::picking::distance2(gesture.start, point)
            >= crate::tools::SELECTION_DRAG_DISTANCE.powi(2);
        if !finish {
            if let Some(path) = &mut gesture.lasso {
                path.sample(point);
            }
            return Ok(ViewportInputUpdate {
                capture: Some(owner),
                ..Default::default()
            });
        }
        // Only accept currently valid geometry for the same pose and viewport.
        // Never reuse the old frame after a seek, rebind or external selection change.
        let mut gesture = self.animation_selection.take().unwrap();
        self.viewport_interaction = None;
        self.sync_runtime()?;
        let Some(frame) = self
            .viewport_presentation(owner.binding.viewport)
            .and_then(|view| view.animation)
            .filter(|id| gesture.matches_frame(*id))
            .and_then(|id| self.animation_object_frame(id))
        else {
            return Ok(Default::default());
        };
        // Lock and visibility changes can leave the pose generation unchanged.
        if gesture.objects != self.workspace_selection()
            || gesture.vertices != self.canvas_components()
            || gesture.scope != self.animation_region_scope()
            || self.cursor_physics_active()
            || !Arc::ptr_eq(
                &gesture.states,
                &self.document().unwrap().object_state_index(),
            )
        {
            return Ok(Default::default());
        }
        if let Some(settings) = gesture.resized_brush() {
            self.execute(EditorCommand::SetBrushSelectionSettings(settings))?;
        } else if let Some(brush) = gesture.brush.take() {
            self.set_animation_vertices(
                brush
                    .points
                    .into_iter()
                    .filter_map(|(c, _, w)| (w > 0.).then_some(c))
                    .collect(),
            );
        } else if gesture.dragged {
            let region = if let Some(path) = &mut gesture.lasso {
                let Some(region) = path.finish(point) else {
                    return Ok(Default::default());
                };
                region
            } else {
                SelectionRegion::rectangle(gesture.start, point)
            };
            self.select_animation_region(&frame, gesture.scope, gesture.operation, Some(&region))?;
        } else {
            gesture.click(self)?;
        }
        Ok(Default::default())
    }
}
