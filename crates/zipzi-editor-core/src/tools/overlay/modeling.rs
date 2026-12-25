//! Build overlay layers for the active Modeling tool and presented frame.
use super::*;
use crate::{
    ModelPoint,
    deformer::WarpGizmos,
    picking::{ControlDisplayMode, ControlGeometry},
    tools::{self, BoneWeightControls, DeformerVisibility, access::EditAccess, gesture::Gesture},
};
use std::collections::HashSet;
use zipzi_core::state::DocumentState;

struct ModelingOverlay<'a> {
    document: &'a Document,
    frame: &'a CanvasFrame,
    model: &'a DocumentState,
    selection: &'a [ObjectRef],
    hovered: Option<&'a HitTarget>,
    visibility: DeformerVisibility,
    warp_selection: Option<&'a WarpGizmos>,
    deformer_handles: bool,
    show_points: bool,
}

struct ControlOverlay<'a> {
    control: &'a ControlGeometry,
    points: Vec<ViewportPoint>,
    selected: bool,
    hovered: bool,
}

impl ModelingOverlay<'_> {
    fn display_color(&self, object: &ObjectRef) -> Option<[u8; 3]> {
        crate::property::display_color::read(self.model, object.kind, &object.id)
    }
}

impl ToolController {
    pub(crate) fn overlay_for_mode(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        create_bones: Option<&crate::viewport::BoneChain>,
    ) -> OverlaySnapshot {
        self.overlay_for_model(document, frame, create_bones, &document.model())
    }

    pub(crate) fn overlay_for_model(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        create_bones: Option<&crate::viewport::BoneChain>,
        model: &zipzi_core::state::DocumentState,
    ) -> OverlaySnapshot {
        if let Some(manual) = &self.manual {
            return manual.overlay(document, frame, self.shift, self.alt);
        }
        #[cfg(test)]
        self.overlay_builds
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("overlay.total");

        let trial = self
            .bone_weights
            .binding
            .as_ref()
            .and_then(|p| p.trial.as_ref());
        let model = trial.map_or(model, |trial| &trial.model);
        let weight_controls = (self.active == tools::ToolId::BoneWeights
            && (self.bone_weights.binding.is_none() || trial.is_some()))
        .then(|| self.weight_controls_for(model, self.weight_mesh(document)?))
        .flatten();
        let deformer_handles = !matches!(
            self.active,
            tools::ToolId::BrushSelect | tools::ToolId::BoneWeights
        );
        let warp_selection = deformer_handles
            .then(|| self.warp_selection_gizmo(document, frame))
            .flatten();
        let selection = self.overlay_selection(document, &frame.geometry);
        let weight_hover = self
            .pointer
            .filter(|(binding, _)| *binding == frame.version.binding && self.gesture.is_none())
            .and_then(|(_, p)| {
                if let Some(pick) = &self.bone_weights.binding {
                    return pick
                        .hit_bone(document, frame, p)
                        .cloned()
                        .map(HitTarget::Object);
                }
                self.weight_control_hit(document, frame, weight_controls.as_ref()?, p)
            });
        // A mesh cached before entering the bone picker must not appear on a miss.
        let hovered = self.hovered.as_ref().filter(|_| {
            self.bone_weights.binding.is_none()
                && self.hovered_binding == Some(frame.version.binding)
                && (self.active != tools::ToolId::BoneWeights || (!self.shift && !self.alt))
        });
        let view = ModelingOverlay {
            document,
            frame,
            model,
            selection: selection.as_ref(),
            hovered: weight_hover.as_ref().or(hovered),
            visibility: self.deformer_visibility_for(frame),
            warp_selection: warp_selection.as_ref(),
            deformer_handles,
            show_points: self.show_points(document),
        };
        let gesture = self
            .gesture
            .as_ref()
            .filter(|gesture| gesture.press().version.binding == frame.version.binding);
        let mut out = OverlaySnapshot {
            geometry: OverlayGeometry {
                editing_bone_weights: self.active == tools::ToolId::BoneWeights,
                ..Default::default()
            }
            .into(),
            feedback: OverlayInteractionFeedback {
                active_gesture: gesture.map(Gesture::kind),
                ..Default::default()
            },
        };
        self.add_overlay_bones(&view, weight_controls.as_ref(), create_bones, &mut out);
        self.add_glue_feedback_and_weights(&view, &mut out);
        out.feedback.selection_operation = self.overlay_selection_operation(&view, gesture);
        out.highlight_object(
            view.model,
            &frame.geometry,
            frame.transform,
            view.hovered.map(HitTarget::object),
            view.selection,
            self.active,
            view.visibility,
        );
        let access = self.edit_access(document, &frame.geometry, view.selection);
        self.add_overlay_control_feedback(&view, gesture, &access, &mut out);
        self.add_selected_overlay_geometry(&view, &access, &mut out);
        self.add_scene_control_overlays(&view, &access, &mut out);
        self.add_warp_selection_handles(&view, &access, &mut out);
        if let Some(gesture) = gesture {
            gesture.overlay(&mut out);
        }
        if let Err(error) = document.ensure_editable(view.selection) {
            out.feedback.unavailable = Some(error.to_string());
            out.feedback.unavailable_on_edit_only = false;
        }
        if self.active == tools::ToolId::BrushSelect {
            self.add_selection_brush(frame, &mut out);
        }
        if self.active == tools::ToolId::BoneWeights {
            if let Some(controls) = weight_controls {
                self.weight_overlay(document, frame, view.model, &controls, &mut out);
            }
        } else if !self.component_weights.is_empty() {
            self.add_component_weight_overlay(&view, &mut out);
        }
        out
    }

    fn add_overlay_bones(
        &self,
        view: &ModelingOverlay<'_>,
        weight_controls: Option<&BoneWeightControls>,
        create_bones: Option<&crate::viewport::BoneChain>,
        out: &mut OverlaySnapshot,
    ) {
        let (document, frame, selection) = (view.document, view.frame, view.selection);
        let scene = &frame.geometry;
        let t = frame.transform;
        let visibility = view.visibility;
        let hovered_target = view.hovered;
        if (matches!(self.active, tools::ToolId::Select | tools::ToolId::Lasso)
            || weight_controls.is_some()
            || self.bone_weights.binding.is_some())
            && !scene.skeleton.bones.is_empty()
        {
            let states = document.object_state_index();
            let mut selected_bones: HashSet<_> = selection
                .iter()
                .filter(|o| o.kind == ObjectKind::Bone)
                .collect();
            for slot in selection.iter().filter(|o| o.kind == ObjectKind::Slot) {
                if let Some((bone, mesh)) = scene.skeleton.slots.get(&slot.id) {
                    selected_bones.insert(bone);
                    if let Some(mesh) = mesh
                        .as_ref()
                        .filter(|id| scene.mesh_visible(id))
                        .and_then(|id| scene.mesh(id))
                    {
                        out.accent_lines.extend(
                            mesh.boundary()
                                .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                        );
                    }
                }
            }
            let mut endpoints = std::collections::HashMap::new();
            let hovered_bone = hovered_target.map(HitTarget::object);
            for bone in &scene.skeleton.bones {
                let object = &bone.object;
                let selected = if let Some(pick) = &self.bone_weights.binding {
                    if !pick.available.contains(&object.id) {
                        continue;
                    }
                    pick.chosen.contains(&object.id) || pick.bound.contains(&object.id)
                } else if let Some(controls) = weight_controls {
                    if !controls.colors.contains_key(&object.id) {
                        continue;
                    }
                    controls.active == object.id
                } else {
                    selected_bones.contains(object)
                };
                if (self.bone_weights.binding.is_some()
                    || !visibility.hide_unselected_bone_controls
                    || selected)
                    && scene.in_isolation_scope(object)
                    && states.state(object).visible()
                {
                    let mut shape = bone.overlay(t, selected, hovered_bone == Some(object));
                    shape.display_color = view.display_color(object);
                    if let Some(controls) = weight_controls
                        && let Some(&rgb) = controls.colors.get(&object.id)
                    {
                        shape.color = Some(rgb << 8 | shape.color.unwrap_or(255) & 255);
                    }
                    if create_bones.is_some() {
                        endpoints.insert(bone.object.id.as_str(), (shape.origin, shape.tip));
                    }
                    out.bones.push(shape);
                }
            }
            if let Some(chain) = create_bones {
                chain.add_parent_links(frame, &endpoints, out);
            }
        }
    }

    fn add_glue_feedback_and_weights(&self, view: &ModelingOverlay<'_>, out: &mut OverlaySnapshot) {
        let (document, frame) = (view.document, view.frame);
        out.feedback.glue_labels = self.glue_labels(document, frame);
        if self.active == tools::ToolId::Glue {
            if let Some(glue) =
                tools::glue::active_glue(document).and_then(|object| view.model.glue(&object.id))
            {
                if let Some(reason) = self
                    .glue_paint_controls(document, Some(frame))
                    .and_then(|controls| controls.diagnostic)
                {
                    out.feedback.point_unavailable = Some(reason.message);
                }
                if out
                    .feedback
                    .glue_labels
                    .iter()
                    .any(|label| label.object.id == glue.id)
                {
                    out.glue_weight_meshes = self.glue_weight_meshes(glue, frame);
                    out.glue_weights = glue
                        .pairs
                        .iter()
                        .filter_map(|pair| {
                            Some(tools::OverlayGlueWeight {
                                a: tools::glue::endpoint(
                                    frame,
                                    glue.mesh_a_id.as_str(),
                                    pair.vertex_a?,
                                )?,
                                b: tools::glue::endpoint(
                                    frame,
                                    glue.mesh_b_id.as_str(),
                                    pair.vertex_b?,
                                )?,
                                weights: [pair.weight_a, pair.weight_b],
                            })
                        })
                        .collect();
                }
            }
            let settings = self.brush_tools.presets.glue;
            out.glue_weight_opacity = settings.color[3];
            let operation = if self.shift {
                CanvasSelectionOperation::Remove
            } else {
                CanvasSelectionOperation::Replace
            };
            out.selection_brush =
                self.brush_footprint(frame, settings, operation)
                    .filter(|brush| {
                        out.feedback.point_unavailable.is_none()
                            && tools::glue::active_glue(document).is_some()
                            && !out
                                .feedback
                                .glue_labels
                                .iter()
                                .any(|label| label.hit(brush.position))
                    });
        }
    }

    fn overlay_selection_operation(
        &self,
        view: &ModelingOverlay<'_>,
        gesture: Option<&Gesture>,
    ) -> Option<CanvasSelectionOperation> {
        let scene = &view.frame.geometry;
        let selection = view.selection;
        let hovered_target = view.hovered;
        if let Some(gesture) = gesture {
            gesture.selection_operation()
        } else if self.active == tools::ToolId::BrushSelect {
            (self.brush_tools.selection_mode == tools::BrushMode::Select).then(|| {
                tools::region::SelectionOperation::from_modifiers(self.shift, self.alt).into()
            })
        } else if let Some(HitTarget::Component(component)) = hovered_target {
            let rotation_center = component.id == 0
                && scene
                    .control(&component.object.id)
                    .is_some_and(|control| control.kind == ControlKind::Rotation);
            if self.alt && !rotation_center {
                Some(CanvasSelectionOperation::Remove)
            } else if self.shift && self.components.contains(component) {
                Some(CanvasSelectionOperation::Toggle)
            } else {
                None
            }
        } else if self.active == tools::ToolId::Lasso {
            let operation = tools::region::SelectionOperation::from_modifiers(self.shift, self.alt);
            Some(
                if operation == tools::region::SelectionOperation::Add
                    && !tools::selection::mesh_selection(selection)
                    && !self.has_selected_points()
                    && matches!(&hovered_target, Some(HitTarget::Object(object)) if selection.contains(object))
                {
                    CanvasSelectionOperation::Toggle
                } else {
                    operation.into()
                },
            )
        } else {
            None
        }
    }

    fn add_overlay_control_feedback(
        &self,
        view: &ModelingOverlay<'_>,
        gesture: Option<&Gesture>,
        access: &EditAccess,
        out: &mut OverlaySnapshot,
    ) {
        let (document, frame) = (view.document, view.frame);
        let scene = &frame.geometry;
        let t = frame.transform;
        let deformer_handles = view.deformer_handles;
        let warp_selection = view.warp_selection;
        out.feedback.warp_frame_adjusting = deformer_handles
            && (self
                .gesture
                .as_ref()
                .is_some_and(|g| g.press().adjust_frame)
                || warp_selection.is_some_and(|g| !g.adjusting.is_empty()));
        if self.original_points {
            out.feedback.interaction_label =
                Some("Editing original points · Glue preview remains active".into());
        }
        let origin_pt = ModelPoint::default();
        out.origin_crosshair = Some(t.to_viewport(origin_pt));
        let active_target = gesture.and_then(Gesture::target).or(view.hovered);
        if deformer_handles
            && active_target.is_some_and(|target| {
                scene
                    .control(&target.object().id)
                    .is_some_and(|control| control.kind == ControlKind::Warp)
            })
        {
            let local = matches!(active_target, Some(HitTarget::Component(_)))
                || self
                    .gesture
                    .as_ref()
                    .map_or(warp_selection.is_some_and(|g| g.local), |g| {
                        g.press().warp_selection.as_ref().is_some_and(|g| g.local)
                    });
            let components = self
                .gesture
                .as_ref()
                .map_or(self.components.as_slice(), |g| {
                    g.press().components.as_slice()
                });
            out.feedback.warp_transform_points = Some(if local {
                components
                    .iter()
                    .filter(|c| {
                        scene
                            .control(&c.object.id)
                            .is_some_and(|control| control.kind == ControlKind::Warp)
                    })
                    .count()
            } else {
                0
            });
            if local
                && (matches!(active_target, Some(HitTarget::Component(c))
                    if crate::warp_bezier::component(c.id).is_some())
                    || components
                        .iter()
                        .any(|c| crate::warp_bezier::component(c.id).is_some()))
            {
                out.feedback.warp_bezier_mode = active_target
                    .and_then(|hit| {
                        view.model
                            .transform(&hit.object().id)
                            .and_then(|t| t.warp_authoring.as_ref().map(|s| s.edit_mode))
                    })
                    .filter(|mode| *mode != zipzi_core::WarpBezierEditMode::Local);
            }
        }
        out.feedback.active_component = active_target.and_then(|hit| match hit {
            HitTarget::Component(component) => Some(component.clone()),
            _ => None,
        });
        out.feedback.deformer_keep_children = active_target.is_some_and(|target| {
            scene
                .control(&target.object().id)
                .is_some_and(|c| matches!(c.kind, ControlKind::Warp | ControlKind::Rotation))
        }) && self
            .gesture
            .as_ref()
            .is_some_and(|g| g.press().keep_children)
            && !out.feedback.warp_frame_adjusting;
        out.feedback.active_handle = active_target.and_then(|hit| match hit {
            HitTarget::DeformerHandle(_, handle) => Some(*handle),
            HitTarget::RotationHandle(_) => Some(crate::DeformerHandle::Rotate),
            _ => None,
        });
        out.feedback.rotation_length_adjusting = match self.gesture.as_ref() {
            Some(tools::gesture::Gesture::Controls(g)) => g.adjusting_bone_length(),
            Some(_) => false,
            None => {
                self.alt && out.feedback.active_handle == Some(crate::DeformerHandle::RotationScale)
            }
        };
        let active_control = active_target.and_then(|hit| scene.control(&hit.object().id));
        out.feedback.active_control_kind = active_control.map(|control| control.kind);
        out.feedback.active_handle_radians = active_control
            .and_then(|control| scene.gizmo_for_selection(control, t, warp_selection))
            .map_or(0., |g| g.frame_angle);
        if let Some(component) = &out.feedback.active_component {
            if let Some(Err(reason)) = access.probe(component) {
                out.feedback.point_unavailable = Some(reason.into());
            }
        } else if let Some(target) = active_target {
            if matches!(
                target,
                HitTarget::DeformerHandle(..) | HitTarget::RotationHandle(..)
            ) {
                out.feedback.point_unavailable = if out.feedback.rotation_length_adjusting {
                    document
                        .ensure_editable(std::slice::from_ref(target.object()))
                        .err()
                        .map(|e| e.to_string())
                } else {
                    access
                        .object_restriction(target.object())
                        .map(str::to_owned)
                };
            }
        }
    }

    fn add_selected_overlay_geometry(
        &self,
        view: &ModelingOverlay<'_>,
        access: &EditAccess,
        out: &mut OverlaySnapshot,
    ) {
        let scene = &view.frame.geometry;
        let t = view.frame.transform;
        let selection = view.selection;
        let hovered_target = view.hovered;
        let mut projected_vertices = Vec::new();
        for r in selection {
            #[cfg(feature = "bench-instrumentation")]
            let _span = zipzi_core::benchmark::span("overlay.selected_geometry");
            if r.kind == ObjectKind::Mesh {
                if let Some(m) = scene.mesh(&r.id).filter(|_| scene.mesh_visible(&r.id)) {
                    out.selected_mesh(r, m, t, view.display_color(r), &mut projected_vertices);
                    describe_edit(out, access, r);
                    if !view.show_points {
                        continue;
                    }
                    let uniform = access.uniform_editable(r);
                    let object = access.object(r).unwrap();
                    let hovered_id = hovered_target.and_then(|hit| match hit {
                        HitTarget::Component(c) if &c.object == r => Some(c.id),
                        _ => None,
                    });
                    for (&(id, _), &position) in m.vertices.iter().zip(&projected_vertices) {
                        let editable =
                            uniform.unwrap_or_else(|| access.probe_vertex(object, id).is_ok());
                        out.vertices.push(OverlayVertex {
                            id,
                            position,
                            selected: object.selected_ids.contains(&id),
                            hovered: hovered_id == Some(id),
                            kind: OverlayVertexKind::Mesh,
                            editable,
                        });
                    }
                }
            } else if matches!(r.kind, ObjectKind::Part | ObjectKind::Offscreen) {
                let members = scene.member_meshes(r);
                for m in &members {
                    out.accent_lines.extend(
                        m.boundary()
                            .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                    );
                }
                if let Some([x0, y0, x1, y1]) = crate::picking::bounds(
                    members
                        .iter()
                        .flat_map(|m| m.vertices.iter().map(|(_, p)| *p)),
                ) {
                    add_rect(
                        &mut out.accent_lines,
                        t.to_viewport(ModelPoint { x: x0, y: y0 }),
                        t.to_viewport(ModelPoint { x: x1, y: y1 }),
                    );
                }
            }
        }
    }

    fn add_scene_control_overlays(
        &self,
        view: &ModelingOverlay<'_>,
        access: &EditAccess,
        out: &mut OverlaySnapshot,
    ) {
        let scene = &view.frame.geometry;
        let t = view.frame.transform;
        let mut outlined_meshes: HashSet<&str> = view
            .selection
            .iter()
            .filter(|r| r.kind == ObjectKind::Mesh)
            .map(|r| r.id.as_str())
            .collect();
        for control in &scene.controls {
            #[cfg(feature = "bench-instrumentation")]
            let _span = zipzi_core::benchmark::span("overlay.controls");
            let display = scene.control_display_mode(
                control,
                view.selection,
                self.active,
                view.visibility,
                true,
            );
            if display == ControlDisplayMode::Hidden {
                continue;
            }
            let selected = view.selection.contains(&control.object);
            let hovered = control.kind != ControlKind::Rotation
                && view
                    .hovered
                    .is_some_and(|hit| hit.object() == &control.object);
            if control.kind == ControlKind::Warp && display == ControlDisplayMode::Outline {
                let color = view.display_color(&control.object);
                out.deformers
                    .extend(scene.control_outline_overlay(control, t, color, selected, hovered));
                continue;
            }
            let overlay = ControlOverlay {
                control,
                points: scene.control_points(control, t),
                selected,
                hovered,
            };
            if control.kind == ControlKind::Glue {
                Self::add_glue_control_overlay(view, access, &mut outlined_meshes, overlay, out);
            } else {
                self.add_deformer_control_overlay(view, access, overlay, out);
            }
        }
    }

    fn add_glue_control_overlay<'a>(
        view: &ModelingOverlay<'a>,
        access: &EditAccess,
        outlined_meshes: &mut HashSet<&'a str>,
        overlay: ControlOverlay<'_>,
        out: &mut OverlaySnapshot,
    ) {
        let ControlOverlay {
            control,
            points,
            selected,
            hovered,
        } = overlay;
        let scene = view.frame.geometry.as_ref();
        let t = view.frame.transform;
        let mut glue_points = Vec::new();
        let glue = scene.topology.glue(&control.object.id);
        if let Some(g) = glue {
            let endpoints = [&g.mesh_a, &g.mesh_b].map(|mesh| {
                let object = ObjectRef::new(ObjectKind::Mesh, mesh);
                let hovered_id = out
                    .feedback
                    .active_component
                    .as_ref()
                    .filter(|component| component.object == object)
                    .map(|component| component.id);
                (scene.mesh(mesh), access.object(&object), hovered_id)
            });
            glue_points.reserve(g.pairs.len().saturating_mul(2));
            for &(a, b) in &g.pairs {
                for ((mesh, object, hovered_id), slot) in endpoints.into_iter().zip([a, b]) {
                    let Some(&(id, position)) = mesh.and_then(|m| m.vertices.get(slot)) else {
                        continue;
                    };
                    let selected = object.is_some_and(|o| o.selected_ids.contains(&id));
                    let hovered = hovered_id == Some(id);
                    let restriction = object.map(|o| access.probe_vertex(o, id));
                    let state = match restriction {
                        None => GluePointState::Reference,
                        Some(Ok(())) => GluePointState::Editable,
                        Some(Err(reason)) => {
                            if hovered {
                                out.feedback.point_unavailable = Some(reason.into());
                            }
                            GluePointState::Restricted
                        }
                    };
                    glue_points.push(OverlayGluePoint {
                        position: t.to_viewport(position),
                        state,
                        selected,
                        hovered,
                    });
                }
            }
        }
        out.glues.push(OverlayGlue {
            points: glue_points,
            pairs: control
                .edges
                .iter()
                .filter_map(|&(a, b)| Some((*points.get(a)?, *points.get(b)?)))
                .collect(),
            selected,
            hovered,
        });
        if (selected || hovered)
            && let Some(glue) = glue
        {
            for id in [&glue.mesh_a, &glue.mesh_b] {
                // An explicitly selected mesh already has its own outline.
                if outlined_meshes.insert(id.as_str()) {
                    if let Some(mesh) = scene.mesh(id) {
                        out.reference_lines.extend(
                            mesh.boundary()
                                .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                        );
                    }
                }
            }
        }
    }

    fn add_deformer_control_overlay(
        &self,
        view: &ModelingOverlay<'_>,
        access: &EditAccess,
        overlay: ControlOverlay<'_>,
        out: &mut OverlaySnapshot,
    ) {
        let ControlOverlay {
            control,
            points,
            selected,
            hovered,
        } = overlay;
        let (document, frame) = (view.document, view.frame);
        let scene = &frame.geometry;
        let t = frame.transform;
        let hovered_target = view.hovered;
        let deformer_handles = view.deformer_handles;
        let warp_selection = view.warp_selection;
        let color = view.display_color(&control.object);
        let mut deformer = OverlayDeformer {
            display_color: color,
            outline_only: false,
            kind: control.kind,
            lines: Vec::new(),
            selected,
            hovered,
        };
        let adjusting_frame = deformer_handles
            && control.kind == ControlKind::Warp
            && self
                .warp_frame_state(document, frame.version.binding.viewport, &control.object)
                .is_some_and(|state| state.info.adjusting);
        if let Some(bezier) = (selected && deformer_handles && view.show_points)
            .then(|| scene.bezier(&control.object.id))
            .flatten()
        {
            out.bezier_lines.extend(
                bezier
                    .curves
                    .iter()
                    .map(|(a, b)| (t.to_viewport(*a), t.to_viewport(*b))),
            );
            for (i, p) in bezier.anchors.iter().enumerate() {
                let id = crate::warp_bezier::component_id(i, 0);
                let c = ComponentRef {
                    object: control.object.clone(),
                    id,
                };
                out.vertices.push(OverlayVertex {
                    id,
                    position: t.to_viewport(*p),
                    selected: access.component_selected(&c),
                    hovered: hovered_target == Some(&HitTarget::Component(c.clone())),
                    kind: OverlayVertexKind::Warp,
                    editable: !adjusting_frame && matches!(access.probe(&c), Some(Ok(()))),
                });
            }
            for (id, a, b) in &bezier.handles {
                let c = ComponentRef {
                    object: control.object.clone(),
                    id: *id,
                };
                out.bezier_tangents
                    .push((t.to_viewport(*a), t.to_viewport(*b)));
                out.handles.push(OverlayHandle {
                    movement: false,
                    tangent: true,
                    rotation: false,
                    position: t.to_viewport(*b),
                    round: true,
                    editable: !adjusting_frame && matches!(access.probe(&c), Some(Ok(()))),
                    selected: access.component_selected(&c),
                    hovered: hovered_target == Some(&HitTarget::Component(c.clone())),
                });
            }
        }
        {
            if control.kind != ControlKind::Rotation {
                deformer.lines.extend(
                    control
                        .edges
                        .iter()
                        .filter_map(|&(a, b)| Some((*points.get(a)?, *points.get(b)?))),
                );
            }
            if control.kind == ControlKind::Rotation && (!selected || !deformer_handles) {
                if let Some(gizmo) = scene.deformer_gizmo(control, t) {
                    out.rotation_bones.push(scene.rotation_bone_overlay(
                        control,
                        t,
                        &gizmo.outline,
                        color,
                        selected,
                        !selected
                            && hovered_target.is_some_and(|hit| hit.object() == &control.object),
                    ));
                }
            }
            if selected && (control.kind == ControlKind::Rotation || view.show_points) {
                for (i, p) in points.iter().enumerate() {
                    // The bone tip is the scale handle, not a second rotation component.
                    if control.kind == ControlKind::Rotation && i == 1 {
                        continue;
                    }
                    let c = ComponentRef {
                        object: control.object.clone(),
                        id: i as u32,
                    };
                    out.vertices.push(OverlayVertex {
                        id: i as u32,
                        kind: match (control.kind, i) {
                            (ControlKind::Rotation, 0) => OverlayVertexKind::RotationCenter,
                            (ControlKind::Rotation, _) => OverlayVertexKind::RotationTip,
                            _ => OverlayVertexKind::WarpGrid,
                        },
                        editable: !adjusting_frame && matches!(access.probe(&c), Some(Ok(()))),
                        position: *p,
                        selected: access.component_selected(&c),
                        hovered: hovered_target == Some(&HitTarget::Component(c.clone()))
                            || (i == 1
                                && hovered_target
                                    == Some(&HitTarget::RotationHandle(control.object.clone()))),
                    });
                }
            }
        }
        out.deformers.push(deformer);
        if selected {
            describe_edit(out, access, &control.object);
            if self.warp.show_grid && control.kind == ControlKind::Warp {
                // Completed drag frames can retain a different lattice size.
                // Sample their points using their own captured topology.
                if let Some(shape) = scene
                    .topology
                    .controls
                    .get(&control.object.id)
                    .and_then(|t| t.warp_shape)
                {
                    out.guide_lines
                        .extend(crate::deformer::sample_grid(control, shape, t));
                }
            }
            if let Some(gizmo) = (deformer_handles
                && (control.kind == ControlKind::Rotation
                    || !warp_selection.is_some_and(|s| !s.objects.is_empty())))
            .then(|| scene.gizmo_for_selection(control, t, warp_selection))
            .flatten()
            {
                if control.kind == ControlKind::Rotation {
                    out.rotation_bones.push(scene.rotation_bone_overlay(
                        control,
                        t,
                        &gizmo.outline,
                        color,
                        true,
                        false,
                    ));
                } else {
                    out.warp_frame_lines.extend(gizmo.outline);
                }
                let adjusting_length = out.feedback.rotation_length_adjusting;
                out.handles
                    .extend(
                        gizmo
                            .handles
                            .into_iter()
                            .map(|(kind, position)| OverlayHandle {
                                movement: kind == crate::DeformerHandle::Move,
                                tangent: false,
                                rotation: control.kind == ControlKind::Rotation,
                                position,
                                editable: if adjusting_length
                                    && control.kind == ControlKind::Rotation
                                {
                                    document
                                        .ensure_editable(std::slice::from_ref(&control.object))
                                        .is_ok()
                                } else {
                                    access.object_editable(&control.object)
                                },
                                round: matches!(kind, crate::DeformerHandle::Rotate),
                                selected: !adjusting_length
                                    && self.gesture.as_ref().is_some_and(|p| {
                                        p.target()
                                            == Some(&HitTarget::DeformerHandle(
                                                control.object.clone(),
                                                kind,
                                            ))
                                    }),
                                hovered: hovered_target
                                    == Some(&HitTarget::DeformerHandle(
                                        control.object.clone(),
                                        kind,
                                    )),
                            }),
                    );
            }
        }
    }

    fn add_warp_selection_handles(
        &self,
        view: &ModelingOverlay<'_>,
        access: &EditAccess,
        out: &mut OverlaySnapshot,
    ) {
        let warp_selection = view.warp_selection;
        let hovered_target = view.hovered;
        if let Some(frames) = warp_selection.filter(|s| !s.objects.is_empty()) {
            let editable = frames.objects.iter().all(|o| access.object_editable(o));
            for (object, gizmo) in &frames.items {
                out.warp_frame_lines.extend(gizmo.outline.iter().copied());
                out.handles
                    .extend(gizmo.handles.iter().map(|(kind, position)| OverlayHandle {
                        movement: *kind == crate::DeformerHandle::Move,
                        tangent: false,
                        rotation: false,
                        position: *position,
                        editable,
                        round: matches!(kind, crate::DeformerHandle::Rotate),
                        selected: self.gesture.as_ref().is_some_and(|g| {
                            g.target() == Some(&HitTarget::DeformerHandle(object.clone(), *kind))
                        }),
                        hovered: hovered_target
                            == Some(&HitTarget::DeformerHandle(object.clone(), *kind)),
                    }));
            }
        }
    }

    fn add_selection_brush(&self, frame: &CanvasFrame, out: &mut OverlaySnapshot) {
        out.feedback.brush_mode = self.brush_tools.selection_mode;
        if !matches!(self.gesture, Some(tools::gesture::Gesture::Controls(_))) {
            let operation = match &self.gesture {
                Some(tools::gesture::Gesture::Inflate(g)) if g.shrinking => {
                    CanvasSelectionOperation::Remove
                }
                Some(tools::gesture::Gesture::Inflate(_)) => CanvasSelectionOperation::Replace,
                Some(g) => g.press().operation.into(),
                None if self.brush_tools.selection_mode == tools::BrushMode::Select => {
                    tools::region::SelectionOperation::from_modifiers(self.shift, self.alt).into()
                }
                None if self.brush_tools.selection_mode == tools::BrushMode::Inflate
                    && self.shift =>
                {
                    CanvasSelectionOperation::Remove
                }
                None => CanvasSelectionOperation::Replace,
            };
            out.selection_brush =
                self.brush_footprint(frame, self.brush_tools.presets.selection, operation);
        }
    }

    fn add_component_weight_overlay(&self, view: &ModelingOverlay<'_>, out: &mut OverlaySnapshot) {
        let scene = &view.frame.geometry;
        let t = view.frame.transform;
        let selection = view.selection;
        let mut weights = OverlaySelectionWeights {
            color: self.brush_tools.presets.selection.color,
            points: Vec::new(),
            triangles: Vec::new(),
        };
        let selected: std::collections::HashSet<_> = self.components.iter().collect();
        let weight = |object: &ObjectRef, id| {
            let c = ComponentRef {
                object: object.clone(),
                id,
            };
            if selected.contains(&c) {
                self.component_weights.get(&c).copied().unwrap_or(1.)
            } else {
                0.
            }
        };
        for object in selection {
            if object.kind == ObjectKind::Mesh && scene.mesh_visible(&object.id) {
                if let Some(mesh) = scene.mesh(&object.id) {
                    weights.add_mesh(mesh, t, |id| weight(object, id));
                }
            } else if let Some(control) = scene
                .control(&object.id)
                .filter(|c| c.kind == ControlKind::Warp && c.enabled && c.visible)
            {
                for (id, p) in control.points.iter().enumerate() {
                    let w = weight(object, id as u32);
                    if w > 0. {
                        weights
                            .points
                            .push((t.to_viewport(*p), w, OverlayVertexKind::WarpGrid));
                    }
                }
                if let Some((rows, columns, _)) = scene
                    .topology
                    .controls
                    .get(&object.id)
                    .and_then(|c| c.warp_shape)
                {
                    let (rows, columns) = (rows as usize, columns as usize);
                    for y in 0..rows {
                        for x in 0..columns {
                            let a = y * (columns + 1) + x;
                            let b = a + 1;
                            let c = a + columns + 1;
                            let d = c + 1;
                            for ids in [[a, b, c], [b, d, c]] {
                                let w = ids.map(|id| weight(object, id as u32));
                                if w.iter().any(|w| *w > 0.) {
                                    weights
                                        .triangles
                                        .push((ids.map(|id| t.to_viewport(control.points[id])), w));
                                }
                            }
                        }
                    }
                }
            }
        }
        out.selection_weights = Some(weights);
    }
}

fn describe_edit(out: &mut OverlaySnapshot, access: &EditAccess, r: &ObjectRef) {
    if let Some(object) = access.object(r) {
        if let Some(reason) = &object.restriction {
            out.feedback.unavailable = Some(reason.to_string());
            out.feedback.unavailable_on_edit_only = object.on_edit_only;
        } else if let Some(label) = &object.label {
            out.feedback.target_label = Some(label.clone());
            out.feedback.blend_shape_target = object.blend_shape;
        }
    }
}
fn add_rect(lines: &mut Vec<(ViewportPoint, ViewportPoint)>, a: ViewportPoint, b: ViewportPoint) {
    let c = ViewportPoint { x: b.x, y: a.y };
    let d = ViewportPoint { x: a.x, y: b.y };
    lines.extend([(a, c), (c, b), (b, d), (d, a)]);
}
