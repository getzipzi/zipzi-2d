//! Object picking and display on the presented Animation frame.
use super::bone_handles::BoneHandle;
use crate::picking::{CanvasBone, ControlDisplayMode};
use crate::*;
use std::{cell::LazyCell, sync::Arc};

#[derive(Clone, PartialEq)]
pub(super) struct AnimationHover {
    pub object: ObjectRef,
    pub handle: Option<(BoneHandle, f32)>,
    vertex: Option<u32>,
}

pub(super) struct AnimationHoverCache {
    frame: AnimationViewportIdentity,
    point: ViewportPoint,
    selection: Vec<ObjectRef>,
    states: Arc<ObjectStateIndex>,
    visibility: DeformerVisibility,
    shows_handles: bool,
    mode: Option<BoneTransform>,
    shows_vertices: bool,
    hover: Option<AnimationHover>,
}

pub(super) enum AnimationPick<'a> {
    Bone(&'a CanvasBone, BoneHandle),
    Vertex(ComponentRef),
    Object(ObjectRef),
}
impl AnimationPick<'_> {
    pub(super) fn object(&self) -> &ObjectRef {
        match self {
            Self::Bone(bone, _) => &bone.object,
            Self::Vertex(vertex) => &vertex.object,
            Self::Object(object) => object,
        }
    }
}

impl AnimationCanvasGeometry {
    fn canvas_frame(
        &self,
        id: AnimationViewportIdentity,
        transform: ViewportTransform,
    ) -> Option<CanvasFrame> {
        Some(CanvasFrame {
            version: FrameVersion {
                binding: id.binding,
                scene: id.content.preview_generation,
                viewport: id.viewport_revision,
                request: id.request,
            },
            transform,
            geometry: self.meshes.clone()?,
        })
    }
}

impl Editor {
    pub(crate) fn animation_pointer_present(&self, binding: ViewportBinding) -> bool {
        self.viewport_presentation(binding.viewport)
            .is_some_and(|p| p.animation_pointer.is_some())
    }
    pub fn animation_object_frame(
        &self,
        identity: AnimationViewportIdentity,
    ) -> Option<CanvasFrame> {
        if !self.can_display_animation_viewport(identity)
            || !self.animation_content_valid(identity.content)
            || self
                .viewport_state(identity.binding.document, identity.binding.viewport)?
                .revision
                != identity.viewport_revision
            || self.viewport_metrics(identity.binding.viewport) != Some(identity.metrics)
        {
            return None;
        }
        let (geometry, transform) = self
            .viewport_presentation(identity.binding.viewport)?
            .animation_geometry
            .as_ref()?;
        geometry.canvas_frame(identity, *transform)
    }

    pub(super) fn animation_visibility(&self, binding: ViewportBinding) -> DeformerVisibility {
        DeformerVisibility {
            hide_unselected_warps: !self
                .regular_deformers_visible(binding, crate::ControlLayer::Warps),
            hide_unselected_bone_controls: !self
                .regular_deformers_visible(binding, crate::ControlLayer::Bones),
            all: true,
            ..Default::default()
        }
    }

    pub fn animation_object_candidates(
        &self,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Vec<PickCandidate> {
        let Some(document) = self
            .document()
            .filter(|_| self.viewport_binding_valid(frame.version.binding))
        else {
            return Vec::new();
        };
        if let Some(pick) = self
            .active_session()
            .and_then(|s| s.animation.tools.bone_weights.binding.as_ref())
        {
            return pick.candidates(document, frame, point);
        }
        frame.geometry.candidates_for(
            point,
            frame.transform,
            self.workspace_selection(),
            ToolId::Select,
            self.animation_visibility(frame.version.binding),
            &document.object_state_index(),
            self.animation_pick_detail(),
        )
    }

    fn animation_pick_detail(&self) -> crate::picking::PickDetail<'static> {
        match self.animation_region_scope() {
            crate::tools::selection::SelectionScope::Points => {
                crate::picking::PickDetail::MeshVertices
            }
            _ => crate::picking::PickDetail::Objects,
        }
    }

    pub(super) fn animation_pick<'a>(
        &self,
        frame: &'a CanvasFrame,
        point: ViewportPoint,
        pose_handles: bool,
    ) -> Option<AnimationPick<'a>> {
        let hit = LazyCell::new(|| self.animation_select_hit(frame, point));
        if pose_handles
            && let Some((bone, handle, _)) = self.viewport_bone_at(frame, point, || hit.clone())
        {
            return Some(AnimationPick::Bone(bone, handle));
        }
        hit.as_ref().map(|target| match target {
            HitTarget::Component(c) => AnimationPick::Vertex(c.clone()),
            _ => AnimationPick::Object(target.object().clone()),
        })
    }

    pub(super) fn animation_select_hit(
        &self,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Option<HitTarget> {
        frame.geometry.hit_with_state(
            point,
            frame.transform,
            self.workspace_selection(),
            ToolId::Select,
            self.animation_visibility(frame.version.binding),
            &self.document()?.object_state_index(),
            self.animation_pick_detail(),
        )
    }

    pub(super) fn animation_hover(&self, id: AnimationViewportIdentity) -> Option<AnimationHover> {
        if self.viewport_interaction_active() || self.cursor_physics_active() {
            return None;
        }
        let presentation = self.viewport_presentation(id.binding.viewport)?;
        let p = presentation.animation_pointer?;
        let frame = self.animation_object_frame(id)?;
        let shows_handles =
            self.active_tool() == ToolId::Select && self.animation()?.shows_pose_handles();
        let mode = self.bone_transform(id.binding);
        let shows_vertices =
            self.animation_region_scope() == crate::tools::selection::SelectionScope::Points;
        let selection = self.workspace_selection();
        let states = self.document()?.object_state_index();
        let visibility = self.animation_visibility(id.binding);
        let mut cache = presentation.animation_hover.lock().unwrap();
        if let Some(cached) = cache.as_ref()
            && cached.frame == id
            && cached.point == p
            && cached.selection == selection
            && Arc::ptr_eq(&cached.states, &states)
            && cached.visibility == visibility
            && cached.mode == mode
            && cached.shows_handles == shows_handles
            && cached.shows_vertices == shows_vertices
        {
            return cached.hover.clone();
        }
        let hover = self.animation_pick(&frame, p, shows_handles).map(|pick| {
            let handle = match &pick {
                AnimationPick::Bone(bone, handle)
                    if shows_handles
                        && selection.last() == Some(&bone.object)
                        && (mode != Some(BoneTransform::Shear) || handle.is_shear()) =>
                {
                    Some((*handle, handle.cursor_angle(bone, frame.transform, p)))
                }
                _ => None,
            };
            AnimationHover {
                object: pick.object().clone(),
                vertex: match &pick {
                    AnimationPick::Vertex(hit) => Some(hit.id),
                    _ => None,
                },
                handle,
            }
        });
        *cache = Some(AnimationHoverCache {
            frame: id,
            point: p,
            selection: selection.to_vec(),
            states,
            visibility,
            shows_handles,
            mode,
            shows_vertices,
            hover: hover.clone(),
        });
        hover
    }
    pub fn hover_animation_object(
        &mut self,
        binding: ViewportBinding,
        point: Option<ViewportPoint>,
    ) -> bool {
        if binding.kind != ViewportKind::Animation || !self.viewport_binding_valid(binding) {
            return false;
        }
        let Some(view) = self.viewport_presentation(binding.viewport) else {
            return false;
        };
        if view.animation_pointer == point {
            return false;
        }
        let id = view.animation;
        let old = id.and_then(|id| self.animation_hover(id));
        self.viewport_presentation_mut(binding.viewport)
            .unwrap()
            .animation_pointer = point;
        self.active_tool() == ToolId::BrushSelect
            || old != id.and_then(|id| self.animation_hover(id))
    }

    pub fn animation_object_overlay(&self, identity: AnimationViewportIdentity) -> OverlaySnapshot {
        let mut out = OverlaySnapshot::default();
        if !self.can_display_animation_viewport(identity) {
            return out;
        }
        let Some((geometry, transform)) = self
            .viewport_presentation(identity.binding.viewport)
            .and_then(|v| v.animation_geometry.as_ref())
        else {
            return out;
        };
        if self.active_tool() == ToolId::BoneWeights && !self.cursor_physics_active() {
            // The image can trail the live draft by a frame. Colors and positions
            // must come from the same presented sample.
            if let Some(frame) = geometry.canvas_frame(identity, *transform) {
                let session = self.active_session().unwrap();
                out = session.animation.tools.overlay_for_model(
                    &session.document,
                    &frame,
                    None,
                    &geometry.model,
                );
                out.origin_crosshair = Some(transform.to_viewport(ModelPoint::default()));
            }
            return out;
        }
        if self.active_tool() == ToolId::BrushSelect
            && let Some(position) = self
                .viewport_presentation(identity.binding.viewport)
                .and_then(|v| v.animation_pointer)
        {
            let settings = self.brush_selection_settings();
            out.selection_brush = Some(OverlaySelectionBrush {
                position,
                radius: settings.diameter / 2.,
                shape: settings.shape,
                angle: settings.angle,
                operation: CanvasSelectionOperation::Replace,
            });
        }
        if let Some(gesture) = &self.animation_selection {
            gesture.overlay(identity, &mut out);
        }
        out.origin_crosshair = Some(transform.to_viewport(ModelPoint::default()));
        let visibility = self.animation_visibility(identity.binding);
        let selection = self.workspace_selection();
        let document = self.document().unwrap();
        let model = document.model();
        let states = document.object_state_index();
        let hover = self.animation_hover(identity);
        let hovered = hover.as_ref().map(|h| &h.object);
        self.add_animation_bone_overlay(identity, geometry, *transform, hover.as_ref(), &mut out);
        if let Some(scene) = &geometry.meshes {
            out.highlight_object(
                &model,
                scene,
                *transform,
                hovered,
                selection,
                ToolId::Select,
                visibility,
            );
            for control in &scene.controls {
                if scene.control_display_mode(control, selection, ToolId::Select, visibility, false)
                    == ControlDisplayMode::Hidden
                    || !states.state(&control.object).visible()
                {
                    continue;
                }
                out.deformers.extend(scene.control_outline_overlay(
                    control,
                    *transform,
                    crate::property::display_color::read(
                        &model,
                        control.object.kind,
                        &control.object.id,
                    ),
                    selection.contains(&control.object),
                    hovered == Some(&control.object),
                ));
            }
            let show_vertices =
                self.animation_region_scope() == crate::tools::selection::SelectionScope::Points;
            fn key(c: &ComponentRef) -> (&str, u32) {
                (c.object.id.as_str(), c.id)
            }
            let selected: std::collections::HashSet<_> = match self
                .animation_selection
                .as_ref()
                .and_then(|g| g.brush_preview(identity))
            {
                Some(preview) => preview.map(key).collect(),
                None => self.canvas_components().iter().map(key).collect(),
            };
            let mut projected = Vec::new();
            for object in selection
                .iter()
                .filter(|o| o.kind == ObjectKind::Mesh && scene.mesh_visible(&o.id))
            {
                if let Some(mesh) = scene.mesh(&object.id) {
                    out.selected_mesh(
                        object,
                        mesh,
                        *transform,
                        crate::property::display_color::read(&model, object.kind, &object.id),
                        &mut projected,
                    );
                    if show_vertices {
                        let editable = !states.is_locked(object)
                            && self.animation_pose_edit_available()
                            && self
                                .mesh_write_target(object, self.animation().unwrap().edit_time)
                                .is_ok();
                        let hovered_vertex = hover
                            .as_ref()
                            .filter(|h| &h.object == object)
                            .and_then(|h| h.vertex);
                        out.vertices
                            .extend(mesh.vertices.iter().zip(&projected).map(
                                |(&(id, _), &position)| OverlayVertex {
                                    id,
                                    position,
                                    selected: selected.contains(&(object.id.as_str(), id)),
                                    hovered: hovered_vertex == Some(id),
                                    kind: OverlayVertexKind::Mesh,
                                    editable,
                                },
                            ));
                        if let Some(id) = hovered_vertex {
                            out.feedback.active_component = Some(ComponentRef {
                                object: object.clone(),
                                id,
                            });
                        }
                    }
                }
            }
        }
        if let Some(drag) = self
            .pose_drag
            .as_ref()
            .filter(|d| d.owner.binding == identity.binding)
            && let Some(component) = drag.mesh_component()
        {
            out.feedback.active_gesture = Some(CanvasGestureKind::Move);
            out.feedback.active_component = Some(component.clone());
        }
        out
    }
}
