use super::*;

impl PoseDrag {
    fn bone_cursor(
        &self,
        bone: &CanvasBone,
        transform: ViewportTransform,
        out: &mut OverlaySnapshot,
    ) {
        if let PoseControl::Bone { handle, drag } = &self.control {
            let point = drag.as_ref().map_or(self.press, BoneDrag::cursor_point);
            handle.hint(handle.cursor_angle(bone, transform, point), out);
        }
    }
}

impl Editor {
    pub(crate) fn add_modeling_pose_overlay(&self, frame: &CanvasFrame, out: &mut OverlaySnapshot) {
        let Some(session) = self.active_session() else {
            return;
        };
        if session.active_tool() != ToolId::Select || self.manual_active() {
            return;
        }
        let document = session.document();
        let Some(bone) = frame.geometry.skeleton.bones.iter().find(|b| {
            document.context().selection.as_ref() == Some(&b.object)
                && frame.geometry.in_isolation_scope(&b.object)
                && document.object_state_index().state(&b.object).visible()
        }) else {
            return;
        };
        let scope = document.property_scope(&bone.object);
        bone.transform_overlay(
            frame.transform,
            &frame.geometry.skeleton,
            document,
            |_| self.check_modeling_handle_context(document, &scope, frame.version.binding),
            out,
        );
        let label = match scope {
            PropertyScope::Object => {
                if let Some(position) = bone.length_handle(
                    frame.transform,
                    frame.geometry.skeleton.worlds[&bone.object.id],
                ) {
                    let editable = out.bone_handle_restrictions.length.is_none();
                    out.bone_length_handle = Some((position, editable));
                }
                "Setup pose".into()
            }
            PropertyScope::BoneKeyform { binding, samples } => {
                let model = document.model();
                model
                    .scene_binding(&binding)
                    .and_then(|b| {
                        b.track
                            .samples()
                            .enumerate()
                            .find(|(i, _)| b.track.sample_ids(*i) == samples.as_slice())
                            .map(|(_, s)| {
                                b.axes
                                    .iter()
                                    .filter(|axis| !axis.parameter_id.is_empty())
                                    .zip(s.keys)
                                    .map(|(axis, value)| {
                                        let name = model
                                            .parameter(&axis.parameter_id)
                                            .map_or(axis.parameter_id.as_str(), |param| {
                                                param.name.as_str()
                                            });
                                        format!("{name} = {value}")
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                    })
                    .unwrap_or_else(|| "Parameter keyform".into())
            }
            _ => "Locate or create a parameter keyform".into(),
        };
        out.pose_label = Some(format!(
            "{label} · {}",
            document.object_index().name(&bone.object)
        ));
        if let Some(drag) = self
            .pose_drag
            .as_ref()
            .filter(|drag| drag.owner.binding == frame.version.binding)
        {
            out.active_gesture = Some(drag.control.gesture());
            drag.bone_cursor(bone, frame.transform, out);
            out.pose_label = Some(format!(
                "{label} · {} · {}",
                document.object_index().name(&bone.object),
                drag.control.label()
            ));
        } else if let Some((binding, point)) = session.modeling.tools.pointer
            && binding == frame.version.binding
            && let Some(handle) = bone.modeling_handle_at(
                document,
                &session.modeling.tools,
                frame,
                point,
                out.bones.iter().any(|b| b.selected && b.hovered),
            )
        {
            handle.hint(handle.cursor_angle(bone, frame.transform, point), out);
            if let Some(label) = &mut out.pose_label {
                label.push_str(" · ");
                label.push_str(handle.label());
            }
        }
    }

    pub fn animation_pose_overlay(&self, identity: AnimationViewportIdentity) -> OverlaySnapshot {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.animation_pose_overlay");
        let mut out = OverlaySnapshot::default();
        if !self.animation_pose_active() || !self.can_display_animation_viewport(identity) {
            return out;
        }
        let Some(viewport) = self.viewport_presentation(identity.binding.viewport) else {
            return out;
        };
        let Some((geometry, transform)) = viewport.animation_geometry.as_ref() else {
            return out;
        };
        let document = self.document().unwrap();
        let states = document.object_state_index();
        let animation = self.animation().unwrap();
        if animation.canvas_tool == AnimationCanvasTool::Weights {
            if let Some(frame) = self.animation_weight_frame(identity) {
                return self
                    .active_session()
                    .unwrap()
                    .animation
                    .weight_tools
                    .animation_weight_overlay(document, &frame, &geometry.model);
            }
            return out;
        }
        let selection = self
            .active_session()
            .and_then(|s| s.animation.selection_gesture.as_ref())
            .filter(|g| g.frame.binding == identity.binding);
        {
            let mesh = selection
                .and_then(|g| g.mesh.as_ref())
                .or_else(|| animation.canvas_object());
            if let (Some(scene), Some(object)) = (&geometry.meshes, mesh) {
                if object.kind == ObjectKind::Mesh {
                    self.add_animation_mesh_overlay(scene, *transform, object, &mut out);
                }
                if let Some(control) = scene.control(&object.id) {
                    let points = control
                        .points
                        .iter()
                        .map(|p| transform.to_viewport(*p))
                        .collect::<Vec<_>>();
                    let mut lines = control
                        .edges
                        .iter()
                        .filter_map(|&(a, b)| Some((*points.get(a)?, *points.get(b)?)))
                        .collect::<Vec<_>>();
                    if let Some(gizmo) = scene.deformer_gizmo(control, *transform)
                        && control.kind == crate::picking::ControlKind::Rotation
                    {
                        lines.extend(gizmo.outline.iter().copied());
                    }
                    out.deformers.push(OverlayDeformer {
                        kind: control.kind,
                        selected: true,
                        hovered: false,
                        outline_only: false,
                        lines,
                    });
                }
            }
            let hovered = viewport
                .animation_bone_hover
                .as_ref()
                .and_then(|(frame, bone, hint)| {
                    (*frame == identity
                        && !self.viewport_interaction_active()
                        && self.current_pose_geometry(identity.binding).is_some())
                    .then_some((bone, *hint))
                });
            for bone in &geometry.skeleton.bones {
                if states.state(&bone.object).visible() {
                    let selected = animation.canvas_object() == Some(&bone.object);
                    out.bones.push(bone.overlay(
                        *transform,
                        animation.selected_objects.contains(&bone.object),
                        hovered.is_some_and(|(o, _)| o == &bone.object),
                    ));
                    if selected {
                        bone.transform_overlay(
                            *transform,
                            &geometry.skeleton,
                            document,
                            |handle| {
                                self.check_animation_handle_context(
                                    &bone.object,
                                    handle,
                                    animation.edit_time,
                                )
                            },
                            &mut out,
                        );
                        if let Some(drag) = self
                            .pose_drag
                            .as_ref()
                            .filter(|d| d.owner.binding == identity.binding)
                        {
                            drag.bone_cursor(bone, *transform, &mut out);
                        } else if let Some((_, Some((handle, angle)))) = hovered {
                            handle.hint(angle, &mut out);
                        }
                    }
                }
            }
        }
        if let Some(g) = selection {
            g.overlay(&mut out);
        } else if animation.canvas_tool == AnimationCanvasTool::Brush
            && let Some((position, operation)) = viewport.animation_brush_hover
        {
            let brush = self.brush_selection_settings();
            out.selection_brush = Some(OverlaySelectionBrush {
                position,
                operation,
                radius: brush.diameter / 2.,
                shape: brush.shape,
                angle: brush.angle,
            });
        }
        if let Some(projection) = self.timeline_projection() {
            let clip = document.motion_definition(&projection.clip_id);
            let name = clip.as_ref().map_or("Motion", |m| m.name.as_str());
            let view = self.timeline_view().unwrap();
            let explicit_time = animation.canvas_object().is_some_and(|object| {
                view.keys.iter().any(|key| {
                    let Some(track) = projection.tracks.get(&key.track_id) else {
                        return false;
                    };
                    let same_object = match &track.channel {
                        TimelineChannelId::Bone { bone_id, .. }
                        | TimelineChannelId::MeshDeform(bone_id) => bone_id == &object.id,
                        _ => false,
                    };
                    same_object
                        && projection
                            .key(key)
                            .is_some_and(|key| key.time == f64::from(animation.edit_time))
                })
            });
            let time = self
                .pose_drag
                .as_ref()
                .and_then(|drag| match drag.target {
                    PoseTarget::Animation { time, .. } => Some(time),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    timeline_time(
                        f64::from(animation.edit_time),
                        projection.fps,
                        view.snap && !explicit_time,
                    )
                    .unwrap_or(animation.edit_time)
                });
            let frame = f64::from(time) * f64::from(projection.fps);
            let selection = animation
                .canvas_object()
                .map(|object| {
                    let handle = self.pose_drag.as_ref().map_or_else(
                        || {
                            if object.kind == ObjectKind::Mesh {
                                "Vertex deform"
                            } else {
                                "Rotate / Translate / Scale"
                            }
                        },
                        |drag| drag.control.label(),
                    );
                    format!(" · {} · {handle}", document.object_index().name(object))
                })
                .unwrap_or_default();
            out.pose_label = Some(format!("{name} · Frame {:.3}{selection}", frame));
        }
        if let Some(drag) = self
            .pose_drag
            .as_ref()
            .filter(|d| d.owner.binding == identity.binding)
        {
            out.active_gesture = Some(drag.control.gesture());
            if let Some(notice) = &drag.notice {
                out.pose_label = Some(notice.clone());
            }
        }
        out
    }

    pub fn hover_animation_canvas(
        &mut self,
        binding: ViewportBinding,
        point: Option<ViewportPoint>,
        shift: bool,
        alt: bool,
    ) -> bool {
        let bone_changed = self.hover_animation_bone(binding, point);
        let brush = point
            .filter(|_| {
                self.animation_canvas_tool() == AnimationCanvasTool::Brush
                    && self.current_pose_geometry(binding).is_some()
            })
            .map(|p| {
                (
                    p,
                    crate::tools::region::SelectionOperation::from_modifiers(shift, alt).into(),
                )
            });
        let Some(view) = self.viewport_presentation_mut(binding.viewport) else {
            return bone_changed;
        };
        let changed = view.animation_brush_hover != brush;
        view.animation_brush_hover = brush;
        changed || bone_changed
    }

    /// Refresh the bone highlight for this viewport without requesting a pose evaluation.
    pub fn hover_animation_bone(
        &mut self,
        binding: ViewportBinding,
        point: Option<ViewportPoint>,
    ) -> bool {
        if binding.kind != ViewportKind::Animation || !self.viewport_binding_valid(binding) {
            return false;
        }
        let hit = point.and_then(|point| {
            if self.animation_canvas_tool() != AnimationCanvasTool::Select
                || self.viewport_interaction_active()
            {
                return None;
            }
            let (geometry, transform) = self.current_pose_geometry(binding)?;
            let frame = self.viewport_presentation(binding.viewport)?.animation?;
            let states = self.document()?.object_state_index();
            let selection = self.animation()?.canvas_object();
            let (bone, handle) =
                animation_bone_at(&geometry.skeleton, *transform, point, &states, selection)?;
            let hint = handle
                .filter(|_| selection == Some(&bone.object))
                .map(|h| (h, h.cursor_angle(bone, *transform, point)));
            Some((frame, bone.object.clone(), hint))
        });
        let viewport = self.viewport_presentation_mut(binding.viewport).unwrap();
        if viewport.animation_bone_hover == hit {
            return false;
        }
        viewport.animation_bone_hover = hit;
        true
    }

    fn add_animation_mesh_overlay(
        &self,
        scene: &CanvasScene,
        transform: ViewportTransform,
        object: &ObjectRef,
        out: &mut OverlaySnapshot,
    ) {
        if object.kind != ObjectKind::Mesh || !scene.mesh_visible(&object.id) {
            return;
        }
        let document = self.document().unwrap();
        let state = document.object_state(object);
        if !state.visible() {
            return;
        }
        let Some(mesh) = scene.mesh(&object.id) else {
            return;
        };
        let selected = self
            .timeline_view()
            .and_then(|view| view.mesh_deform_vertices.get(&object.id))
            .copied();
        if let Some(selected) = selected
            && let Some((_, position)) = mesh.vertices.iter().find(|(id, _)| *id == selected)
        {
            let influences = self.animation_mesh_influences();
            let label = if let Some(influence) = influences.iter().find(|i| i.selected) {
                Some(format!(
                    "{} · {:.1}%",
                    influence.bone,
                    influence.weight * 100.
                ))
            } else {
                (!influences.is_empty()).then_some("Select a bone influence".into())
            };
            out.pose_handle_label = label.map(|label| (transform.to_viewport(*position), label));
        }
        let selection = self.animation_selected_vertices(&object.id);
        if self.animation_canvas_tool() == AnimationCanvasTool::Brush
            && let Some(selection) = selection.filter(|s| !s.is_empty())
        {
            let mut weights = OverlaySelectionWeights {
                color: self.brush_selection_settings().color,
                points: Vec::new(),
                triangles: Vec::new(),
            };
            weights.add_mesh(mesh, transform, |id| {
                selection.get(&id).copied().unwrap_or(0.)
            });
            out.selection_weights = Some(weights);
        }
        let driven: std::collections::HashSet<_> = scene.glue_driven_vertices(&object.id).collect();
        out.vertices
            .extend(mesh.vertices.iter().map(|&(id, position)| OverlayVertex {
                id,
                position: transform.to_viewport(position),
                selected: selection.map_or(selected == Some(id), |s| s.contains_key(&id)),
                hovered: false,
                kind: OverlayVertexKind::Mesh,
                editable: !state.locked() && !driven.contains(&id),
            }));
        out.lines.extend(mesh.edges.iter().map(|&(a, b)| {
            (
                transform.to_viewport(mesh.vertices[a].1),
                transform.to_viewport(mesh.vertices[b].1),
            )
        }));
    }
}
