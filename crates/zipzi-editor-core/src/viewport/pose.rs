//! Presented bone controls and pointer-owned drafts shared by both viewports.
use super::bone_handles::{BoneDrag, BoneHandle};
use super::mesh_pose::MeshPoseDrag;
use super::*;
use crate::picking::{CanvasBone, CanvasSkeleton, distance2};
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{SceneTrackEvaluation, Vec2, VertexId};
use zipzi_sdk::Version;

pub(crate) struct PoseDrag {
    pub(crate) owner: ViewportInteractionToken,
    version: Version,
    preview_revision: u64,
    object: ObjectRef,
    press: ViewportPoint,
    control: PoseControl,
    notice: Option<String>,
    target: PoseTarget,
}

enum PoseControl {
    Bone {
        handle: BoneHandle,
        drag: Option<BoneDrag>,
    },
    Mesh {
        vertex: VertexId,
        influence: Option<u32>,
        drag: Option<MeshPoseDrag>,
    },
}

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

impl CanvasBone {
    fn modeling_gizmo_at(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Option<BoneHandle> {
        if let Some(handle) = self.transform_hit(frame.transform, point) {
            return Some(handle);
        }
        if document.property_scope(&self.object) == PropertyScope::Object
            && self
                .length_handle(
                    frame.transform,
                    frame.geometry.skeleton.worlds[&self.object.id],
                )
                .is_some_and(|tip| distance2(point, tip) <= 5_f32.powi(2))
        {
            return Some(BoneHandle::Length);
        }
        None
    }

    fn modeling_handle_at(
        &self,
        document: &Document,
        tools: &crate::tools::ToolController,
        frame: &CanvasFrame,
        point: ViewportPoint,
        check_body: bool,
    ) -> Option<BoneHandle> {
        self.modeling_gizmo_at(document, frame, point).or_else(|| {
            if !check_body {
                return None;
            }
            let (bone, handle) = modeling_bone_surface_at(document, tools, frame, point)?;
            (bone.object == self.object).then_some(handle)
        })
    }
}

impl PoseControl {
    fn gesture(&self) -> CanvasGestureKind {
        match self {
            Self::Bone { handle, .. } => handle.gesture(),
            Self::Mesh { .. } => CanvasGestureKind::Move,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Bone { handle, .. } => handle.label(),
            Self::Mesh { .. } => "Vertex deform",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AnimationMeshInfluence {
    pub id: u32,
    pub bone: String,
    pub weight: f32,
    pub selected: bool,
}

enum MeshInfluence {
    Unweighted,
    AwaitingChoice,
    Selected(u32),
}

enum PoseTarget {
    Modeling {
        patch: PropertyPatch,
        draft: Option<PropertyEditToken>,
    },
    Animation {
        motion: String,
        time: f32,
        keys: [Option<TimelineKeyRef>; 2],
        draft: Option<TimelineCandidateIdentity>,
    },
}

impl Editor {
    pub fn canvas_pose_candidate(&self) -> Option<TimelineCandidateIdentity> {
        let drag = self.pose_drag.as_ref()?;
        if self.viewport_interaction_valid(drag.owner)
            && matches!(drag.target, PoseTarget::Animation { draft: Some(_), .. })
        {
            self.animation()?.candidate
        } else {
            None
        }
    }

    pub fn canvas_modeling_pose_preview(&self) -> bool {
        self.pose_drag.as_ref().is_some_and(|drag| {
            self.viewport_interaction_valid(drag.owner)
                && matches!(drag.target, PoseTarget::Modeling { draft: Some(_), .. })
        })
    }

    pub fn canvas_pose_properties(&self, object: &ObjectRef) -> Option<Result<PropertyValues>> {
        let drag = self.pose_drag.as_ref()?;
        if drag.object != *object || !self.canvas_modeling_pose_preview() {
            return None;
        }
        let document = self.document()?;
        Some(Document::property_values_in(
            &document.model(),
            object,
            &document.property_scope(object),
        ))
    }

    pub fn animation_pose_selection(&self) -> Option<&ObjectRef> {
        self.animation()?.pose_selection.as_ref()
    }

    pub fn select_animation_pose_bone(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.animation_pose_active()
                && self.animation_canvas_tool() == AnimationCanvasTool::Bones,
            "Enable the Animation bone pose tool first"
        );
        ensure!(
            object.kind == ObjectKind::Bone
                && self
                    .document()
                    .is_some_and(|doc| doc.model().bone(&object.id).is_some()),
            "Bone no longer exists"
        );
        let session = self.active_session_mut().unwrap();
        session.animation.playback.pose_selection = Some(object);
        session.animation.playback.inspected = None;
        Ok(())
    }

    pub fn animation_pose_active(&self) -> bool {
        self.editing_context() == Some(EditingContext::Animation)
            && self.animation().is_some_and(|a| {
                a.canvas_tool != AnimationCanvasTool::Navigate
                    && !a.playing
                    && !a.is_scrubbing()
                    && !a.physics_preview.manual
                    && a.preview_mode == AnimationPreviewMode::Editing
                    && a.motion.is_some()
            })
    }

    pub fn set_animation_pose_enabled(
        &mut self,
        document: DocumentId,
        enabled: bool,
    ) -> Result<()> {
        self.set_animation_canvas_tool(
            document,
            if enabled {
                AnimationCanvasTool::Bones
            } else {
                AnimationCanvasTool::Navigate
            },
        )
    }

    pub fn animation_canvas_tool(&self) -> AnimationCanvasTool {
        self.animation()
            .filter(|_| self.animation_pose_active())
            .map_or(AnimationCanvasTool::Navigate, |animation| {
                animation.canvas_tool
            })
    }

    pub fn set_animation_canvas_tool(
        &mut self,
        document: DocumentId,
        tool: AnimationCanvasTool,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        if tool != AnimationCanvasTool::Navigate {
            ensure!(
                self.animation().unwrap().motion.is_some(),
                "Select a motion to pose"
            );
            self.pause_animation();
            self.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
        }
        self.cancel_pose_interaction();
        let session = self.active_session_mut().unwrap();
        session.animation.playback.canvas_tool = tool;
        session.animation.playback.barrier();
        Ok(())
    }

    fn check_modeling_handle_context(
        &self,
        document: &Document,
        scope: &PropertyScope,
        binding: ViewportBinding,
    ) -> Result<()> {
        let own_drag = self
            .pose_drag
            .as_ref()
            .is_some_and(|d| d.owner.binding == binding);
        ensure!(
            own_drag || !document.has_pending_edit(),
            "Finish the current edit before posing a bone"
        );
        ensure!(
            matches!(
                scope,
                PropertyScope::Object | PropertyScope::BoneKeyform { .. }
            ),
            "Locate or create a parameter keyform"
        );
        Ok(())
    }

    fn check_animation_handle_context(
        &self,
        object: &ObjectRef,
        handle: BoneHandle,
        shown_time: f32,
    ) -> Result<()> {
        let projection = self
            .timeline_projection()
            .ok_or_else(|| anyhow!("Select a motion to pose"))?;
        let view = self
            .timeline_view()
            .ok_or_else(|| anyhow!("Select a motion to pose"))?;
        let channels = pose_channels(object, handle);
        let (keys, time) = pose_write_time(&projection, view, &channels, shown_time)?;
        ensure!(
            time == shown_time || f64::from(time) <= projection.duration,
            "Write frame is outside the motion"
        );
        for (channel, key) in channels.iter().zip(&keys) {
            validate_pose_channel(&projection, channel, key.as_ref(), time)?;
        }
        Ok(())
    }

    pub(crate) fn hovered_bone_handle_access(&self) -> Option<Result<()>> {
        if self.viewport_interaction_active() {
            return None;
        }
        let session = self.active_session()?;
        let document = session.document();
        let result = if self.editing_context() == Some(EditingContext::Animation) {
            if self.animation_canvas_tool() != AnimationCanvasTool::Bones {
                return None;
            }
            let animation = self.animation()?;
            let selected = animation.pose_selection.as_ref()?;
            let (binding, handle) =
                self.visible_viewport_bindings()
                    .into_iter()
                    .find_map(|binding| {
                        let v = self.viewport_presentation(binding.viewport)?;
                        let (frame, object, hint) = v.animation_bone_hover.as_ref()?;
                        (v.animation == Some(*frame) && object == selected)
                            .then_some((binding, hint.as_ref()?.0))
                    })?;
            let (geometry, _) = self.current_pose_geometry(binding)?;
            let bone = geometry
                .skeleton
                .bones
                .iter()
                .find(|b| &b.object == selected)?;
            bone.handle_access(&geometry.skeleton, document)(handle).and_then(|_| {
                self.check_animation_handle_context(selected, handle, animation.edit_time)
            })
        } else {
            let selected = document.context().selection.as_ref()?;
            if selected.kind != ObjectKind::Bone
                || session.active_tool() != ToolId::Select
                || self.manual_active()
            {
                return None;
            }
            let tools = &session.modeling.tools;
            let (binding, point) = tools.pointer?;
            let frame = self.displayed_modeling_frame(binding)?;
            if !frame.geometry.in_isolation_scope(selected)
                || !document.object_state(selected).visible()
            {
                return None;
            }
            let bone = frame
                .geometry
                .skeleton
                .bones
                .iter()
                .find(|b| &b.object == selected)?;
            let handle = bone.modeling_handle_at(document, tools, frame, point, true)?;
            bone.handle_access(&frame.geometry.skeleton, document)(handle).and_then(|_| {
                self.check_modeling_handle_context(
                    document,
                    &document.property_scope(selected),
                    binding,
                )
            })
        };
        Some(result)
    }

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
        if animation.canvas_tool == AnimationCanvasTool::Vertices {
            if let (Some(scene), Some(object)) = (&geometry.meshes, &animation.pose_selection) {
                self.add_animation_mesh_overlay(scene, *transform, object, &mut out);
            }
        } else {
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
                    let selected = animation.pose_selection.as_ref() == Some(&bone.object);
                    out.bones.push(bone.overlay(
                        *transform,
                        selected,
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
        if let Some(projection) = self.timeline_projection() {
            let clip = document.motion_definition(&projection.clip_id);
            let name = clip.as_ref().map_or("Motion", |m| m.name.as_str());
            let view = self.timeline_view().unwrap();
            let explicit_time = animation.pose_selection.as_ref().is_some_and(|object| {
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
                .pose_selection
                .as_ref()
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
            if self.animation_canvas_tool() != AnimationCanvasTool::Bones
                || self.viewport_interaction_active()
            {
                return None;
            }
            let (geometry, transform) = self.current_pose_geometry(binding)?;
            let frame = self.viewport_presentation(binding.viewport)?.animation?;
            let states = self.document()?.object_state_index();
            let selection = self.animation()?.pose_selection.as_ref();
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

    pub(crate) fn begin_modeling_pose(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
    ) -> Result<Option<ViewportInputUpdate>> {
        let session = self.active_session().unwrap();
        if session.active_tool() != ToolId::Select || self.manual_active() {
            return Ok(None);
        }
        let frame = self.displayed_modeling_frame(binding).unwrap();
        let scene = &frame.geometry;
        let document = session.document();
        let states = document.object_state_index();
        let selected = scene.skeleton.bones.iter().find(|bone| {
            document.context().selection.as_ref() == Some(&bone.object)
                && scene.in_isolation_scope(&bone.object)
                && states.state(&bone.object).visible()
        });
        let hit = selected
            .and_then(|bone| {
                bone.modeling_gizmo_at(document, frame, point)
                    .map(|handle| (bone, handle))
            })
            .or_else(|| {
                let tools = &session.modeling.tools;
                let hit = modeling_bone_surface_at(document, tools, frame, point)?;
                tools
                    .pick_glue_label(document, frame, point)
                    .is_none()
                    .then_some(hit)
            });
        let Some((bone, handle)) = hit else {
            return Ok(None);
        };
        let object = bone.object.clone();
        ensure!(
            !document.has_pending_edit(),
            "Finish the current edit before posing a bone"
        );
        ensure!(
            !states.is_locked(&object),
            "{} is locked",
            document.object_index().name(&object)
        );
        let prepared = (|| {
            let scope = document.property_scope(&object);
            ensure!(
                matches!(
                    scope,
                    PropertyScope::Object | PropertyScope::BoneKeyform { .. }
                ),
                "{}: locate or create a parameter keyform",
                document.object_index().name(&object)
            );
            let expected: PropertyValues = handle
                .properties()
                .iter()
                .zip(handle.baseline(bone))
                .map(|(spec, value)| (spec.key, PropertyValue::Float(value)))
                .collect();
            let patch = PropertyPatch {
                scope,
                changes: expected.clone(),
                expected,
            };
            document.validate_property_preview(&object, &patch)?;
            let drag = BoneDrag::new(
                handle,
                point,
                frame.transform,
                bone,
                &scene.skeleton,
                &document.model(),
            )?;
            Ok((patch, drag))
        })();
        if document.context().selection.as_ref() != Some(&object) {
            let session = self.active_session_mut().unwrap();
            session.document.select_object(object.clone())?;
            session.modeling.tools.clear_selection();
            if prepared.is_err() {
                // A bone with an unavailable transform can still be selected.
                return Ok(Some(ViewportInputUpdate::default()));
            }
        }
        let (patch, drag) = prepared?;
        self.start_pose_drag(
            binding,
            object,
            point,
            PoseControl::Bone {
                handle,
                drag: Some(drag),
            },
            PoseTarget::Modeling { patch, draft: None },
        )
        .map(Some)
    }

    pub(crate) fn begin_animation_pose(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
    ) -> Result<ViewportInputUpdate> {
        ensure!(
            self.animation_pose_active(),
            "Pause in Motion only preview to pose"
        );
        ensure!(
            self.viewport_binding_valid(binding),
            "Viewport binding changed"
        );
        let animation = self.animation().unwrap();
        if animation.canvas_tool == AnimationCanvasTool::Vertices {
            return self.begin_mesh_pose(binding, point);
        }
        let motion = animation.motion.as_ref().unwrap().clip_id.clone();
        let shown_time = animation.edit_time;
        let (geometry, transform) = self
            .current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let document = self.document().unwrap();
        let states = document.object_state_index();
        let picked = animation_bone_at(
            &geometry.skeleton,
            *transform,
            point,
            &states,
            animation.pose_selection.as_ref(),
        );
        let Some((bone, handle)) = picked else {
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .pose_selection = None;
            return Ok(Default::default());
        };
        let object = bone.object.clone();
        let channels = pose_channels(&object, handle.unwrap_or(BoneHandle::Rotation));
        let projection = self.timeline_projection().unwrap();
        let view = self.timeline_view().unwrap();
        let (keys, time) = pose_write_time(&projection, view, &channels, shown_time)?;
        let drag = handle.map(|handle| {
            ensure!(
                !states.is_locked(&object),
                "{} is locked",
                document.object_index().name(&object)
            );
            for (channel, key) in channels.iter().zip(&keys) {
                validate_pose_channel(&projection, channel, key.as_ref(), time)?;
            }
            if time == shown_time {
                BoneDrag::new(
                    handle,
                    point,
                    *transform,
                    bone,
                    &geometry.skeleton,
                    &document.model(),
                )
                .map(Some)
            } else {
                Ok(None)
            }
        });
        let session = self.active_session_mut().unwrap();
        session.animation.playback.pose_selection = Some(object.clone());
        session.animation.playback.inspected = None;
        let timeline = session.animation.timeline.current_mut().unwrap();
        timeline.view.keys = keys.iter().flatten().cloned().collect();
        timeline.view.events.clear();
        timeline.reveal_channels(&channels);
        let Some(handle) = handle else {
            return Ok(Default::default());
        };
        let drag = drag.transpose()?.flatten();
        if shown_time != time {
            ensure!(
                f64::from(time) <= projection.duration,
                "Write frame is outside the motion"
            );
            self.seek_timeline(binding.document, time)?;
        }
        self.start_pose_drag(
            binding,
            object,
            point,
            PoseControl::Bone { handle, drag },
            PoseTarget::Animation {
                motion,
                time,
                keys,
                draft: None,
            },
        )
    }

    pub fn animation_mesh_influences(&self) -> Vec<AnimationMeshInfluence> {
        let Some((mesh, vertex)) = self.animation_mesh_vertex() else {
            return Vec::new();
        };
        let document = self.document().unwrap();
        let model = document.model();
        let Some(weights) = model
            .mesh(&mesh.id)
            .and_then(|mesh| mesh.skinning.as_ref()?.vertex(vertex))
        else {
            return Vec::new();
        };
        let index = document.object_index();
        let selected = self.mesh_pose_influence(&mesh.id, vertex);
        weights
            .influences
            .iter()
            .map(|i| AnimationMeshInfluence {
                id: i.id,
                bone: index
                    .name(&ObjectRef::new(ObjectKind::Bone, &i.bind.bone_id))
                    .to_owned(),
                weight: i.bind.weight,
                selected: matches!(selected, MeshInfluence::Selected(id) if id == i.id),
            })
            .collect()
    }

    pub fn select_animation_mesh_influence(
        &mut self,
        document: DocumentId,
        influence: u32,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        let (mesh, vertex) = self
            .animation_mesh_vertex()
            .ok_or_else(|| anyhow!("Select a mesh vertex"))?;
        self.select_mesh_deform_influence(document, &mesh.id, vertex, influence)
    }

    fn animation_mesh_vertex(&self) -> Option<(ObjectRef, VertexId)> {
        if self.animation_canvas_tool() != AnimationCanvasTool::Vertices {
            return None;
        }
        let mesh = self
            .animation()?
            .pose_selection
            .as_ref()
            .filter(|object| object.kind == ObjectKind::Mesh)?;
        let vertex = self.timeline_view()?.mesh_deform_vertices.get(&mesh.id)?;
        Some((mesh.clone(), *vertex))
    }

    fn mesh_pose_influence(&self, mesh: &str, vertex: VertexId) -> MeshInfluence {
        let model = self.document().unwrap().model();
        let Some(weighted) = model
            .mesh(mesh)
            .and_then(|m| m.skinning.as_ref()?.vertex(vertex))
        else {
            return MeshInfluence::Unweighted;
        };
        if let [single] = weighted.influences.as_slice() {
            return MeshInfluence::Selected(single.id);
        }
        let explicit = self
            .timeline_view()
            .and_then(|view| view.mesh_deform_influences.get(&(mesh.into(), vertex)));
        weighted
            .influences
            .iter()
            .find(|input| explicit == Some(&input.id))
            .map_or(MeshInfluence::AwaitingChoice, |input| {
                MeshInfluence::Selected(input.id)
            })
    }

    fn begin_mesh_pose(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
    ) -> Result<ViewportInputUpdate> {
        let animation = self.animation().unwrap();
        let shown_time = animation.edit_time;
        let motion = animation.motion.as_ref().unwrap().clip_id.clone();
        let (geometry, transform) = self
            .current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let scene = geometry
            .meshes
            .as_ref()
            .ok_or_else(|| anyhow!("Wait for mesh controls"))?;
        let document = self.document().unwrap();
        let states = document.object_state_index();
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.animation_pick");
        let vertex = animation.pose_selection.as_ref().and_then(|object| {
            scene
                .mesh(&object.id)
                .filter(|_| scene.mesh_visible(&object.id) && states.state(object).visible())?
                .vertices
                .iter()
                .map(|(id, vertex)| (*id, distance2(point, transform.to_viewport(*vertex))))
                .filter(|(_, distance)| *distance <= crate::picking::CONTROL_RADIUS.powi(2))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(vertex, _)| (object.clone(), vertex))
        });
        let hit = vertex
            .as_ref()
            .map(|(object, _)| object.clone())
            .or_else(|| {
                scene
                    .mesh_hits(transform.to_model(point))
                    .into_iter()
                    .map(|id| ObjectRef::new(ObjectKind::Mesh, id))
                    .find(|object| states.state(object).visible())
            });
        #[cfg(feature = "bench-instrumentation")]
        drop(_span);
        let Some(object) = hit else {
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .pose_selection = None;
            return Ok(Default::default());
        };
        let channel = TimelineChannelId::MeshDeform(object.id.clone());
        let projection = self.timeline_projection().unwrap();
        let view = self.timeline_view().unwrap();
        let key = selected_pose_key(&projection, view, &channel, shown_time);
        let time = if key.is_some() {
            shown_time
        } else {
            timeline_time(f64::from(shown_time), projection.fps, view.snap)?
        };
        let influence = vertex
            .as_ref()
            .map(|(_, vertex)| self.mesh_pose_influence(&object.id, *vertex));
        let drag = vertex
            .as_ref()
            .zip(influence.as_ref())
            .map(|((_, vertex), influence)| {
                let influence = match influence {
                    MeshInfluence::AwaitingChoice => return Ok(None),
                    MeshInfluence::Selected(id) => Some(*id),
                    MeshInfluence::Unweighted => None,
                };
                ensure!(
                    !states.is_locked(&object),
                    "{} is locked",
                    document.object_index().name(&object)
                );
                validate_pose_channel(&projection, &channel, key.as_ref(), time)?;
                if let Some(key) = key.as_ref().and_then(|key| projection.key(key)) {
                    ensure!(key.time_editable, "The selected deform key is read-only");
                }
                if time == shown_time {
                    MeshPoseDrag::new(
                        self, scene, *transform, point, &object, *vertex, influence, time,
                    )
                    .map(Some)
                } else {
                    Ok(None)
                }
            });
        let session = self.active_session_mut().unwrap();
        session.animation.playback.pose_selection = Some(object.clone());
        session.animation.playback.inspected = None;
        let timeline = session.animation.timeline.current_mut().unwrap();
        timeline.view.keys = key.iter().cloned().collect();
        timeline.view.events.clear();
        if let Some((_, vertex)) = vertex {
            timeline
                .view
                .mesh_deform_vertices
                .insert(object.id.clone(), vertex);
        }
        timeline.reveal_channels(&[channel]);
        let Some((_, vertex)) = vertex else {
            return Ok(Default::default());
        };
        let influence = match influence.unwrap() {
            MeshInfluence::AwaitingChoice => return Ok(Default::default()),
            MeshInfluence::Selected(id) => Some(id),
            MeshInfluence::Unweighted => None,
        };
        let drag = drag.transpose()?.flatten();
        if shown_time != time {
            ensure!(
                f64::from(time) <= projection.duration,
                "Write frame is outside the motion"
            );
            self.seek_timeline(binding.document, time)?;
        }
        self.start_pose_drag(
            binding,
            object,
            point,
            PoseControl::Mesh {
                vertex,
                influence,
                drag,
            },
            PoseTarget::Animation {
                motion,
                time,
                keys: [key, None],
                draft: None,
            },
        )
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
        let driven: std::collections::HashSet<_> = scene.glue_driven_vertices(&object.id).collect();
        out.vertices
            .extend(mesh.vertices.iter().map(|&(id, position)| OverlayVertex {
                id,
                position: transform.to_viewport(position),
                selected: selected == Some(id),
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

    fn current_pose_geometry(
        &self,
        binding: ViewportBinding,
    ) -> Option<&(std::sync::Arc<AnimationCanvasGeometry>, ViewportTransform)> {
        let view = self.viewport_presentation(binding.viewport)?;
        let id = view.animation?;
        let animation = self.animation()?;
        (animation.candidate.is_none()
            && id.content.candidate.is_none()
            && id.content.time == animation.edit_time
            && self.animation_content_valid(id.content)
            && self
                .viewport_state(binding.document, binding.viewport)?
                .revision
                == id.viewport_revision
            && self.viewport_metrics(binding.viewport) == Some(id.metrics))
        .then_some(())?;
        view.animation_geometry.as_ref()
    }

    fn start_pose_drag(
        &mut self,
        binding: ViewportBinding,
        object: ObjectRef,
        press: ViewportPoint,
        control: PoseControl,
        target: PoseTarget,
    ) -> Result<ViewportInputUpdate> {
        ensure!(self.pose_drag.is_none(), "Finish the captured pose gesture");
        let owner = self.acquire_viewport_interaction(binding, ViewportInteractionKind::Pose)?;
        self.pose_drag = Some(PoseDrag {
            owner,
            version: self.document().unwrap().session.version(),
            preview_revision: self.document().unwrap().preview_revision(),
            object,
            press,
            control,
            notice: None,
            target,
        });
        Ok(ViewportInputUpdate {
            model_changed: false,
            capture: Some(owner),
        })
    }

    pub(crate) fn pose_interaction_valid(&self, owner: ViewportInteractionToken) -> bool {
        self.pose_drag.as_ref().is_some_and(|drag| {
            drag.owner == owner
                && self
                    .document()
                    .is_some_and(|document| document.session.version() == drag.version)
                && match &drag.target {
                    PoseTarget::Modeling { draft, .. } => {
                        self.document().unwrap().preview_revision() == drag.preview_revision
                            && self.active_tool() == ToolId::Select
                            && draft
                                .as_ref()
                                .is_none_or(|token| self.property_edit_owned(token))
                    }
                    PoseTarget::Animation {
                        motion,
                        time,
                        draft,
                        ..
                    } => {
                        self.animation_pose_active()
                            && self.animation().is_some_and(|a| {
                                a.edit_time == *time
                                    && a.motion.as_ref().is_some_and(|m| m.clip_id == *motion)
                                    && a.candidate.map(|id| id.edit) == draft.map(|id| id.edit)
                            })
                    }
                }
        })
    }

    pub(crate) fn cancel_pose_interaction(&mut self) {
        if let Some(owner) = self.pose_drag.as_ref().map(|d| d.owner) {
            self.cancel_viewport_interaction(owner);
        }
    }

    pub(crate) fn cancel_animation_pose_interaction(&mut self) {
        if self
            .pose_drag
            .as_ref()
            .is_some_and(|drag| drag.owner.binding.kind == ViewportKind::Animation)
        {
            self.cancel_pose_interaction();
        }
    }

    pub(crate) fn cancel_pose_drag(&mut self, owner: ViewportInteractionToken) {
        if self
            .pose_drag
            .as_ref()
            .is_some_and(|drag| drag.owner == owner)
        {
            let mut drag = self.pose_drag.take().unwrap();
            drag.cancel(self);
        }
    }

    pub(crate) fn update_pose_gesture(
        &mut self,
        owner: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        if !self.viewport_interaction_valid(owner) {
            return Ok(ViewportInputUpdate {
                model_changed: self.cancel_viewport_interaction(owner),
                capture: None,
            });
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
                return Ok(ViewportInputUpdate {
                    model_changed: self.cancel_viewport_interaction(owner),
                    capture: None,
                });
            }
            _ => {
                return Ok(ViewportInputUpdate {
                    model_changed: false,
                    capture: Some(owner),
                });
            }
        };
        let mut drag = self.pose_drag.take().unwrap();
        let result = drag.update(self, point, finish);
        if finish || result.is_err() {
            drag.cancel(self);
            self.cancel_viewport_interaction(owner);
        } else {
            self.pose_drag = Some(drag);
        }
        result.map(|model_changed| ViewportInputUpdate {
            model_changed,
            capture: self.current_viewport_interaction(),
        })
    }
}

impl PoseDrag {
    fn update(&mut self, editor: &mut Editor, point: ViewportPoint, finish: bool) -> Result<bool> {
        let is_pending = match &self.control {
            PoseControl::Bone { drag, .. } => drag.is_none(),
            PoseControl::Mesh { drag, .. } => drag.is_none(),
        };
        if is_pending && !self.initialize_from_write_frame(editor)? {
            return Ok(false);
        }
        let document = self.owner.binding.document;
        self.notice = None;
        match (&mut self.control, &mut self.target) {
            (PoseControl::Bone { handle, drag }, PoseTarget::Modeling { patch, draft }) => {
                let values = drag.as_mut().unwrap().changes(point)?;
                if values.iter().all(Option::is_none) {
                    return Ok(self.cancel(editor));
                }
                patch.changes = handle
                    .properties()
                    .iter()
                    .zip(values)
                    .filter_map(|(spec, value)| Some((spec.key, PropertyValue::Float(value?))))
                    .collect();
                if draft.is_none() {
                    *draft = Some(editor.begin_property_edit(
                        editor.editing_context_token().unwrap(),
                        self.object.clone(),
                        patch,
                    )?);
                }
                editor.update_property_edit(draft.as_ref().unwrap(), patch)?;
                if finish {
                    editor.finish_property_edit(draft.as_ref().unwrap())?;
                    *draft = None;
                }
            }
            (control, PoseTarget::Animation { keys, draft, .. }) => {
                let (command, mesh_target) = match control {
                    PoseControl::Bone { handle, drag } => {
                        let values = drag.as_mut().unwrap().changes(point)?;
                        if values.iter().all(Option::is_none) {
                            return Ok(self.cancel(editor));
                        }
                        let command = if *handle == BoneHandle::Joint {
                            TimelineCommand::WriteBoneTranslation {
                                bone: self.object.id.clone(),
                                selected_keys: keys.clone(),
                                values,
                            }
                        } else {
                            TimelineCommand::WriteValue {
                                channel: TimelineChannelId::Bone {
                                    bone_id: self.object.id.clone(),
                                    channel: handle.channels()[0],
                                },
                                track_id: keys[0].as_ref().map(|key| key.track_id.clone()),
                                selected_key: keys[0].clone(),
                                value: values[0].unwrap(),
                            }
                        };
                        (command, None)
                    }
                    PoseControl::Mesh {
                        vertex,
                        influence,
                        drag,
                    } => {
                        let drag = drag.as_mut().unwrap();
                        let result = drag.target(point);
                        let target = match result {
                            Err(error) if !finish => {
                                self.notice = Some(error.to_string());
                                return Ok(false);
                            }
                            result => result?,
                        };
                        let Some((Vec2 { x, y }, desired)) = target else {
                            return Ok(self.cancel(editor));
                        };
                        (
                            TimelineCommand::WriteMeshDeform {
                                mesh: self.object.id.clone(),
                                vertex: *vertex,
                                influence: *influence,
                                selected_key: keys[0].clone(),
                                x: Some(x),
                                y: Some(y),
                            },
                            Some((drag, desired)),
                        )
                    }
                };
                if draft.is_none() {
                    *draft = Some(editor.begin_timeline_edit(
                        document,
                        if mesh_target.is_some() {
                            "Pose vertex"
                        } else {
                            "Pose bone"
                        },
                    )?);
                }
                let id = draft.unwrap();
                editor.update_timeline_edit(document, id, command)?;
                if finish {
                    if let Some((drag, desired)) = mesh_target {
                        drag.verify_candidate(editor, &self.object.id, desired)?;
                    }
                    editor.finish_timeline_edit(document, id)?;
                    *draft = None;
                }
            }
            _ => unreachable!("Mesh deforms use a motion draft"),
        }
        Ok(true)
    }

    fn initialize_from_write_frame(&mut self, editor: &Editor) -> Result<bool> {
        let Some((geometry, transform)) = editor.current_pose_geometry(self.owner.binding) else {
            return Ok(false);
        };
        match &mut self.control {
            PoseControl::Bone { handle, drag } => {
                let bone = geometry
                    .skeleton
                    .bones
                    .iter()
                    .find(|b| b.object == self.object)
                    .ok_or_else(|| anyhow!("The selected bone is hidden at the write frame"))?;
                *drag = Some(BoneDrag::new(
                    *handle,
                    self.press,
                    *transform,
                    bone,
                    &geometry.skeleton,
                    &editor.document().unwrap().model(),
                )?);
            }
            PoseControl::Mesh {
                vertex,
                influence,
                drag,
            } => {
                let scene = geometry
                    .meshes
                    .as_ref()
                    .ok_or_else(|| anyhow!("Wait for mesh editing controls"))?;
                *drag = Some(MeshPoseDrag::new(
                    editor,
                    scene,
                    *transform,
                    self.press,
                    &self.object,
                    *vertex,
                    *influence,
                    editor.animation().unwrap().edit_time,
                )?);
            }
        }
        Ok(true)
    }

    fn cancel(&mut self, editor: &mut Editor) -> bool {
        match &mut self.target {
            PoseTarget::Modeling { draft, .. } => {
                let Some(token) = draft.take() else {
                    return false;
                };
                editor.cancel_property_edit(&token);
                true
            }
            PoseTarget::Animation { draft, .. } => draft.take().is_some_and(|token| {
                editor.cancel_timeline_edit_for(self.owner.binding.document, token)
            }),
        }
    }
}

fn modeling_bone_surface_at<'a>(
    document: &Document,
    tools: &crate::tools::ToolController,
    frame: &'a CanvasFrame,
    point: ViewportPoint,
) -> Option<(&'a CanvasBone, BoneHandle)> {
    let (bone, class, _, _) = frame
        .geometry
        .bone_hits(
            point,
            frame.transform,
            &document.object_state_index(),
            &document.context().selections,
            tools.deformer_visibility_for(frame),
        )
        .next()?;
    let HitTarget::Object(object) = tools.canvas_hit(document, frame, point)? else {
        return None;
    };
    (bone.object == object).then_some((bone, bone_surface_handle(class)))
}

fn bone_surface_handle(class: u8) -> BoneHandle {
    if class == 0 {
        BoneHandle::Joint
    } else {
        BoneHandle::Rotation
    }
}

fn animation_bone_at<'a>(
    skeleton: &'a CanvasSkeleton,
    transform: ViewportTransform,
    point: ViewportPoint,
    states: &ObjectStateIndex,
    selection: Option<&ObjectRef>,
) -> Option<(&'a CanvasBone, Option<BoneHandle>)> {
    let selected =
        |bone: &CanvasBone| selection == Some(&bone.object) && states.state(&bone.object).visible();
    if let Some(bone) = skeleton.bones.iter().find(|bone| selected(bone))
        && let Some(handle) = bone.transform_hit(transform, point)
    {
        return Some((bone, Some(handle)));
    }
    let (bone, class, _, _) = skeleton
        .hits(point, transform, states, |_| true, true)
        .next()?;
    let handle =
        (class == 1 || !states.is_locked(&bone.object)).then(|| bone_surface_handle(class));
    Some((bone, handle))
}

fn pose_channels(object: &ObjectRef, handle: BoneHandle) -> Vec<TimelineChannelId> {
    handle
        .channels()
        .iter()
        .map(|channel| TimelineChannelId::Bone {
            bone_id: object.id.clone(),
            channel: *channel,
        })
        .collect()
}

fn pose_write_time(
    projection: &TimelineProjection,
    view: &TimelineViewState,
    channels: &[TimelineChannelId],
    shown_time: f32,
) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
    let keys: [Option<TimelineKeyRef>; 2] = std::array::from_fn(|i| {
        channels
            .get(i)
            .and_then(|c| selected_pose_key(projection, view, c, shown_time))
    });
    let time = timeline_time(
        f64::from(shown_time),
        projection.fps,
        view.snap && keys.iter().all(Option::is_none),
    )?;
    Ok((keys, time))
}

fn selected_pose_key(
    projection: &TimelineProjection,
    view: &TimelineViewState,
    channel: &TimelineChannelId,
    time: f32,
) -> Option<TimelineKeyRef> {
    let channel = projection.channel(channel)?;
    let mut matching = view.keys.iter().filter(|key| {
        channel.tracks.contains(&key.track_id)
            && projection
                .key(key)
                .is_some_and(|k| k.time == f64::from(time))
    });
    let key = matching.next()?;
    matching.next().is_none().then(|| key.clone())
}

fn validate_pose_channel(
    projection: &TimelineProjection,
    channel: &TimelineChannelId,
    selected: Option<&TimelineKeyRef>,
    time: f32,
) -> Result<()> {
    let channel = projection
        .channel(channel)
        .ok_or_else(|| anyhow!("Missing bone channel"))?;
    ensure!(channel.editable, "{} is read-only", channel.name);
    if let Some(track) = channel.tracks.first() {
        let time = f64::from(time);
        let keys = projection.tracks[track].visible_keys(time, time);
        ensure!(
            selected.is_some() || keys.len() < 2,
            "Select a specific key at this time in the Timeline"
        );
        if let Some(key) = selected
            .and_then(|key| projection.key(key))
            .or_else(|| keys.first())
        {
            ensure!(key.time_editable, "{}: key is locked", channel.name);
        }
    }
    Ok(())
}
