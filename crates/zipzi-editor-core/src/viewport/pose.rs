//! Presented bone controls and pointer-owned drafts shared by both viewports.
mod hit_test;
mod overlay;
use super::bone_handles::{BoneDrag, BoneHandle};
use super::mesh_pose::MeshPoseDrag;
use super::*;
use crate::picking::{CanvasBone, CanvasSkeleton, distance2};
use crate::*;
use anyhow::{Result, anyhow, ensure};
use hit_test::{animation_bone_at, modeling_bone_surface_at};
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
        vertices: Vec<PoseVertex>,
    },
}

struct PoseVertex {
    vertex: VertexId,
    influence: Option<u32>,
    weight: f32,
    drag: Option<MeshPoseDrag>,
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
        self.animation()?.canvas_object()
    }

    pub fn select_animation_pose_bone(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.animation_pose_active()
                && self.animation_canvas_tool() == AnimationCanvasTool::Select,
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
        session.animation.playback.inspected_field = None;

        session.animation.playback.inspected = Some(object.clone());
        session.animation.playback.selected_objects = vec![object];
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
                AnimationCanvasTool::Select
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
        self.cancel_animation_pose_interaction();
        let session = self.active_session_mut().unwrap();
        let previous = session.animation.playback.canvas_tool;
        if previous == AnimationCanvasTool::Weights
            && tool != previous
            && let Some(mesh) = &session.animation.weight_tools.animation_weight_mesh
            && let Some(motion) = session.animation.timeline.current_mut()
        {
            let tools = &session.animation.weight_tools;
            let vertices: std::collections::BTreeMap<_, _> = tools
                .components
                .iter()
                .filter(|c| &c.object == mesh)
                .map(|c| (c.id, tools.component_weights.get(c).copied().unwrap_or(1.)))
                .collect();
            if let Some(id) = motion
                .view
                .mesh_deform_vertices
                .get(&mesh.id)
                .copied()
                .filter(|id| vertices.contains_key(id))
                .or_else(|| vertices.keys().next_back().copied())
            {
                motion.view.mesh_deform_vertices.insert(mesh.id.clone(), id);
            } else {
                motion.view.mesh_deform_vertices.remove(&mesh.id);
            }
            motion
                .view
                .mesh_vertex_selections
                .insert(mesh.id.clone(), vertices);
            let playback = &mut session.animation.playback;
            if matches!(playback.selected_objects.as_slice(), [selected, bone] if selected == mesh && bone.kind == ObjectKind::Bone)
            {
                playback.selected_objects.truncate(1);
                playback.inspected = Some(mesh.clone());
                playback.inspected_field = None;
            }
        }
        if tool == AnimationCanvasTool::Weights && tool != previous {
            let tools = &mut session.animation.weight_tools;
            tools.active = ToolId::BoneWeights;
            if let Some(mesh) = session
                .animation
                .playback
                .canvas_object()
                .filter(|o| o.kind == ObjectKind::Mesh)
            {
                tools.animation_weight_mesh = Some(mesh.clone());
                tools.components.clear();
                tools.component_weights.clear();
                if let Some(vertices) = session
                    .animation
                    .timeline
                    .current_mut()
                    .and_then(|m| m.view.mesh_vertex_selections.get(&mesh.id))
                {
                    for (&id, &weight) in vertices {
                        let component = ComponentRef {
                            object: mesh.clone(),
                            id,
                        };
                        tools.components.push(component.clone());
                        tools.component_weights.insert(component, weight);
                    }
                }
            }
        }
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
            if self.animation_canvas_tool() != AnimationCanvasTool::Select {
                return None;
            }
            let animation = self.animation()?;
            let selected = animation.canvas_object()?;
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
        shift: bool,
        alt: bool,
        primary: bool,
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
        let operation = crate::tools::region::SelectionOperation::from_modifiers(shift, alt);
        let (geometry, transform) = self
            .current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let vertex = self
            .animation_pose_selection()
            .filter(|o| o.kind == ObjectKind::Mesh)
            .and_then(|mesh| {
                let scene = geometry.meshes.as_ref()?;
                if !scene.mesh_visible(&mesh.id) || !self.document()?.object_state(mesh).visible() {
                    return None;
                }
                scene
                    .mesh(&mesh.id)?
                    .vertices
                    .iter()
                    .map(|(id, p)| (*id, distance2(point, transform.to_viewport(*p))))
                    .filter(|(_, d)| *d <= crate::picking::CONTROL_RADIUS.powi(2))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(id, _)| (mesh.clone(), id))
            });
        let brush_drag = animation.canvas_tool == AnimationCanvasTool::Brush && primary;
        if let Some((mesh, id)) = &vertex
            && ((animation.canvas_tool == AnimationCanvasTool::Select && !shift && !alt)
                || (brush_drag
                    && self
                        .animation_selected_vertices(&mesh.id)
                        .is_some_and(|s| s.contains_key(id))))
        {
            return self.begin_mesh_pose(binding, point, vertex.unwrap());
        }
        if brush_drag {
            return Ok(Default::default());
        }
        if matches!(
            animation.canvas_tool,
            AnimationCanvasTool::Brush | AnimationCanvasTool::Lasso
        ) || (vertex.is_some() && (shift || alt))
        {
            return self.begin_animation_selection(binding, point, operation);
        }
        let motion = animation.motion.as_ref().unwrap().clip_id.clone();
        let shown_time = animation.edit_time;
        let document = self.document().unwrap();
        let states = document.object_state_index();
        let picked = animation_bone_at(
            &geometry.skeleton,
            *transform,
            point,
            &states,
            animation.canvas_object(),
        );
        if shift || alt || picked.is_none() {
            if let Some(object) = selection_hit(self, binding, point) {
                if !shift
                    && !alt
                    && picked.is_none()
                    && self.animation_pose_selection() == Some(&object)
                    && object.kind == ObjectKind::Mesh
                {
                    return self.begin_animation_selection(binding, point, operation);
                }
                let mut selected = self.workspace_selection().to_vec();
                operation.click(&mut selected, object);
                self.select_workspace_objects(binding.document, selected)?;
                return Ok(Default::default());
            }
            return self.begin_animation_selection(binding, point, operation);
        }
        let (bone, handle) = picked.unwrap();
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
        session.animation.playback.inspected_field = None;

        session.animation.playback.inspected = Some(object.clone());
        session.animation.playback.selected_objects = vec![object.clone()];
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
        if !self.animation_pose_active()
            || self.animation_canvas_tool() == AnimationCanvasTool::Weights
        {
            return None;
        }
        let mesh = self
            .animation()?
            .canvas_object()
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

    pub(crate) fn selected_deform_influence(
        &self,
        mesh: &str,
        vertex: VertexId,
    ) -> Result<Option<u32>> {
        match self.mesh_pose_influence(mesh, vertex) {
            MeshInfluence::Selected(id) => Ok(Some(id)),
            MeshInfluence::Unweighted => Ok(None),
            MeshInfluence::AwaitingChoice => {
                anyhow::bail!("Choose a bone influence for vertex {vertex}")
            }
        }
    }

    fn begin_mesh_pose(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
        (object, vertex): (ObjectRef, VertexId),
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
        self.document()
            .unwrap()
            .ensure_editable(std::slice::from_ref(&object))?;
        let channel = TimelineChannelId::MeshDeform(object.id.clone());
        let projection = self.timeline_projection().unwrap();
        let view = self.timeline_view().unwrap();
        let key = selected_pose_key(&projection, view, &channel, shown_time);
        let time = if key.is_some() {
            shown_time
        } else {
            timeline_time(f64::from(shown_time), projection.fps, view.snap)?
        };
        validate_pose_channel(&projection, &channel, key.as_ref(), time)?;
        let selection = self
            .animation_selected_vertices(&object.id)
            .filter(|s| s.contains_key(&vertex))
            .cloned()
            .unwrap_or_else(|| [(vertex, 1.)].into());
        let mut vertices = Vec::with_capacity(selection.len());
        for (&id, &weight) in &selection {
            let influence = match self.mesh_pose_influence(&object.id, id) {
                MeshInfluence::Selected(i) => Some(i),
                MeshInfluence::Unweighted => None,
                MeshInfluence::AwaitingChoice => {
                    let session = self.active_session_mut().unwrap();
                    session.animation.playback.inspected_field = None;
                    session.animation.playback.inspected = Some(object.clone());
                    let view = &mut session.animation.timeline.current_mut().unwrap().view;
                    view.mesh_deform_vertices.insert(object.id.clone(), id);
                    view.mesh_vertex_selections
                        .insert(object.id.clone(), selection.clone());
                    return Ok(Default::default());
                }
            };
            let drag = (time == shown_time)
                .then(|| {
                    MeshPoseDrag::new(self, scene, *transform, point, &object, id, influence, time)
                })
                .transpose()?;
            vertices.push(PoseVertex {
                vertex: id,
                influence,
                weight,
                drag,
            });
        }
        let session = self.active_session_mut().unwrap();
        session.animation.playback.inspected_field = None;
        session.animation.playback.inspected = Some(object.clone());
        let view = &mut session.animation.timeline.current_mut().unwrap().view;
        view.mesh_vertex_selections
            .insert(object.id.clone(), selection);
        view.mesh_deform_vertices.insert(object.id.clone(), vertex);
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
            PoseControl::Mesh { vertices },
            PoseTarget::Animation {
                motion,
                time,
                keys: [key, None],
                draft: None,
            },
        )
    }

    pub(super) fn current_pose_geometry(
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
        self.cancel_animation_weight_stroke();
        if let Some(owner) = self.pose_drag.as_ref().map(|d| d.owner) {
            self.cancel_viewport_interaction(owner);
        }
    }

    pub(crate) fn cancel_animation_pose_interaction(&mut self) {
        if let Some(token) = self
            .viewport_interaction
            .filter(|t| t.kind == ViewportInteractionKind::Selection)
        {
            self.cancel_viewport_interaction(token);
        }
        self.cancel_animation_weight_stroke();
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
            PoseControl::Mesh { vertices } => vertices.iter().any(|v| v.drag.is_none()),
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
                        (command, Vec::new())
                    }
                    PoseControl::Mesh { vertices } => {
                        let mut writes = Vec::with_capacity(vertices.len());
                        let mut targets = Vec::with_capacity(vertices.len());
                        for v in vertices {
                            let drag = v.drag.as_mut().unwrap();
                            let target = match drag.target(point, v.weight) {
                                Err(error) if !finish => {
                                    self.notice = Some(error.to_string());
                                    return Ok(false);
                                }
                                result => result?,
                            };
                            let Some((Vec2 { x, y }, desired)) = target else {
                                continue;
                            };
                            writes.push(TimelineCommand::WriteMeshDeform {
                                mesh: self.object.id.clone(),
                                vertex: v.vertex,
                                influence: v.influence,
                                selected_key: keys[0].clone(),
                                x: Some(x),
                                y: Some(y),
                            });
                            targets.push((drag, desired));
                        }
                        if writes.is_empty() {
                            return Ok(self.cancel(editor));
                        }
                        (
                            if writes.len() == 1 {
                                writes.pop().unwrap()
                            } else {
                                TimelineCommand::WriteSelection(writes)
                            },
                            targets,
                        )
                    }
                };
                if draft.is_none() {
                    *draft = Some(editor.begin_timeline_edit(
                        document,
                        if !mesh_target.is_empty() {
                            "Pose vertex"
                        } else {
                            "Pose bone"
                        },
                    )?);
                }
                let id = draft.unwrap();
                editor.update_timeline_edit(document, id, command)?;
                if finish {
                    if !mesh_target.is_empty() {
                        let frame = MeshPoseDrag::candidate_frame(editor)?;
                        for (drag, desired) in mesh_target {
                            drag.verify_candidate(&frame, &self.object.id, desired)?;
                        }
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
            PoseControl::Mesh { vertices } => {
                let scene = geometry
                    .meshes
                    .as_ref()
                    .ok_or_else(|| anyhow!("Wait for mesh editing controls"))?;
                for v in vertices {
                    v.drag = Some(MeshPoseDrag::new(
                        editor,
                        scene,
                        *transform,
                        self.press,
                        &self.object,
                        v.vertex,
                        v.influence,
                        editor.animation().unwrap().edit_time,
                    )?);
                }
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

pub(super) fn selection_hit(
    editor: &Editor,
    binding: ViewportBinding,
    point: ViewportPoint,
) -> Option<ObjectRef> {
    let (g, t) = editor.current_pose_geometry(binding)?;
    let states = editor.document()?.object_state_index();
    if let Some((b, _)) = animation_bone_at(
        &g.skeleton,
        *t,
        point,
        &states,
        editor.animation_pose_selection(),
    ) {
        return Some(b.object.clone());
    }
    g.meshes
        .as_ref()?
        .hit_with_state(
            point,
            *t,
            editor.workspace_selection(),
            ToolId::Select,
            DeformerVisibility {
                all: true,
                ..Default::default()
            },
            &states,
            None,
        )
        .map(|h| h.object().clone())
}
