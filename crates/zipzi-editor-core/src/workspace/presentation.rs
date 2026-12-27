//! Modeling content is evaluated once; projections and presented geometry belong to instances.
use super::*;
use crate::{CanvasFrame, CanvasScene, FrameVersion, SceneSnapshot, ViewportBinding, ViewportKind};
use std::sync::Arc;

impl Editor {
    /// Unselected controls for this document and viewport. Rotation includes native Bones.
    pub fn regular_deformers_visible(
        &self,
        binding: ViewportBinding,
        kind: crate::ControlKind,
    ) -> bool {
        self.viewport_binding_valid(binding)
            && kind != crate::ControlKind::Glue
            && self.active_session().is_some_and(|s| {
                !s.modeling
                    .tools
                    .hidden_deformer_viewports
                    .contains(&(binding.viewport, kind))
            })
    }
    pub fn set_regular_deformers_visible(
        &mut self,
        binding: ViewportBinding,
        kind: crate::ControlKind,
        visible: bool,
    ) {
        if !self.viewport_binding_valid(binding) || kind == crate::ControlKind::Glue {
            return;
        }
        self.cancel_gesture_for(binding);
        if let Some(s) = self.active_session_mut() {
            if binding.kind == ViewportKind::Modeling {
                s.modeling.tools.clear_hover();
            }
            if visible {
                s.modeling
                    .tools
                    .hidden_deformer_viewports
                    .remove(&(binding.viewport, kind));
            } else {
                s.modeling
                    .tools
                    .hidden_deformer_viewports
                    .insert((binding.viewport, kind));
            }
        }
    }

    pub fn gesture_active_for(&self, binding: ViewportBinding) -> bool {
        if binding.kind == ViewportKind::Animation {
            return self.viewport_interaction.is_some_and(|token| {
                token.binding == binding
                    && matches!(
                        token.kind,
                        crate::ViewportInteractionKind::AnimationSelection
                            | crate::ViewportInteractionKind::AnimationWeights
                    )
                    && self.viewport_interaction_valid(token)
            });
        }
        self.viewport_binding_valid(binding)
            && self.active_session().is_some_and(|session| {
                session.modeling.tools.interaction_viewport() == Some(binding.viewport)
            })
    }
    /// Whether the active Modeling capture is an ordinary mesh vertex drag.
    pub fn mesh_vertex_drag_for(&self, binding: ViewportBinding) -> bool {
        self.gesture_active_for(binding)
            && self
                .active_session()
                .is_some_and(|s| s.modeling.tools.mesh_vertex_drag())
    }
    pub fn cancel_gesture_for(&mut self, binding: ViewportBinding) -> bool {
        if !self.gesture_active_for(binding) {
            return false;
        }
        self.cancel_gesture();
        true
    }

    pub(crate) fn modeling_input(
        &mut self,
        binding: ViewportBinding,
        input: crate::CanvasInput,
    ) -> Result<bool> {
        let frame = self
            .viewport_presentation(binding.viewport)
            .and_then(|state| state.modeling.clone());
        let shortcut_preset = self.shortcut_preset;
        let session = self.active_session_mut().unwrap();
        session.modeling.tools.shortcut_preset = shortcut_preset;
        session.input(binding.viewport, input, frame)
    }
    pub fn displayed_modeling_frame(&self, binding: ViewportBinding) -> Option<&CanvasFrame> {
        self.viewport_binding_valid(binding).then_some(())?;
        self.viewport_presentation(binding.viewport)?
            .modeling
            .as_ref()
    }
    /// Geometry is usable only when it belongs to the image held by this viewport.
    pub fn has_presented_frame(&self, frame: Option<FrameVersion>) -> bool {
        let Some(frame) = frame else {
            return false;
        };
        self.displayed_modeling_frame(frame.binding)
            .is_some_and(|shown| shown.version == frame)
    }
    pub fn overlay_for_frame(&self, frame: Option<FrameVersion>) -> crate::OverlaySnapshot {
        frame
            .filter(|frame| self.has_presented_frame(Some(*frame)))
            .map_or_else(Default::default, |frame| {
                self.overlay_for_viewport(frame.binding)
            })
    }

    /// Locks affect interaction feedback while the artwork stays intact.
    pub fn lock_edit_affects_viewport(&self) -> bool {
        self.editing_context() != Some(crate::EditingContext::Modeling)
            || self.bone_chain.is_some()
            || self.active_session().is_some_and(|session| {
                let tools = &session.modeling.tools;
                let document = &session.document;
                tools.active != crate::ToolId::Select
                    || tools.manual_active()
                    || tools.dragging()
                    || tools.hovered_binding().is_some()
                    || tools.bone_weights.binding.is_some()
                    || !tools.components.is_empty()
                    || !document.context().selections.is_empty()
                    || !document.model().glue_order().is_empty()
            })
    }

    pub fn overlay_for_viewport(&self, binding: ViewportBinding) -> crate::OverlaySnapshot {
        self.displayed_modeling_frame(binding)
            .zip(self.active_session())
            .map_or_else(Default::default, |(frame, session)| {
                if self.bone_chain_active_for(binding) {
                    let mut overlay = session.modeling.tools.overlay_for_mode(
                        &session.document,
                        frame,
                        self.bone_chain.as_ref(),
                    );
                    self.add_bone_chain_overlay(frame, &mut overlay);
                    overlay
                } else {
                    let mut overlay = session.overlay(frame);
                    self.add_modeling_pose_overlay(frame, &mut overlay);
                    overlay
                }
            })
    }
    pub fn canvas_hover_hint(&self) -> Option<String> {
        if let Some(access) = self.hovered_bone_handle_access() {
            return access.err().map(|e| e.to_string());
        }
        let session = self.active_session()?;
        if session.modeling.tools.dragging() {
            return None;
        }
        let binding = session.modeling.tools.hovered_binding()?;
        let frame = self.displayed_modeling_frame(binding)?;
        session.modeling.tools.hover_hint(session.document(), frame)
    }
    /// Persistent edit restrictions for the primary presented canvas; no vertex/edge allocation.
    pub fn canvas_notice(&self) -> Option<String> {
        let frame = self.displayed_modeling_frame(self.primary_viewport_binding()?)?;
        let session = self.active_session()?;
        session.modeling.tools.notice(session.document(), frame)
    }
    pub fn pick_candidates(
        &self,
        point: crate::ViewportPoint,
        image: Option<FrameVersion>,
    ) -> Vec<crate::PickCandidate> {
        let Some(version) = image.filter(|version| self.has_presented_frame(Some(*version))) else {
            return Vec::new();
        };
        let frame = self.displayed_modeling_frame(version.binding).unwrap();
        let session = self.active_session().unwrap();
        if let Some(pick) = &session.modeling.tools.bone_weights.binding {
            return pick.candidates(session.document(), frame, point);
        }
        frame.geometry.candidates_for(
            point,
            frame.transform,
            &session.document().context().selections,
            session.modeling.tools.active,
            session.modeling.tools.deformer_visibility_for(frame),
            &session.document().object_state_index(),
            crate::picking::PickDetail::Modeling(
                session.modeling.tools.show_points(&session.document),
                None,
            ),
        )
    }
    /// The constraint picker displays the visible skeleton independently of the posing tool.
    pub fn constraint_pick_objects(
        &self,
        point: crate::ViewportPoint,
        version: FrameVersion,
    ) -> Vec<crate::ObjectRef> {
        if !self.has_presented_frame(Some(version)) {
            return vec![];
        }
        let frame = self.displayed_modeling_frame(version.binding).unwrap();
        let locks = self.document().unwrap().object_state_index();
        let mut bones: Vec<_> = frame
            .geometry
            .skeleton
            .hits(
                point,
                frame.transform,
                &locks,
                |o| frame.geometry.in_isolation_scope(o),
                true,
            )
            .map(|(b, ..)| b.object.clone())
            .collect();
        if bones.is_empty() {
            bones.extend(
                self.pick_candidates(point, Some(version))
                    .into_iter()
                    .map(|hit| hit.object),
            );
        }
        bones
    }

    pub fn preview_if_needed(&mut self) -> Result<Option<EditorPreview>> {
        let Some(binding) = self
            .primary_viewport_binding()
            .filter(|b| b.kind == ViewportKind::Modeling)
        else {
            return Ok(None);
        };
        self.preview_for_if_needed(binding)
    }
    pub fn preview_for_if_needed(
        &mut self,
        binding: ViewportBinding,
    ) -> Result<Option<EditorPreview>> {
        self.preview_modeling_artwork(binding, None)
    }
    pub fn preview_modeling_artwork(
        &mut self,
        binding: ViewportBinding,
        artwork: Option<Arc<zipzi_core::DrawableFrame>>,
    ) -> Result<Option<EditorPreview>> {
        if !self.viewport_binding_valid(binding) || binding.kind != ViewportKind::Modeling {
            return Ok(None);
        }
        let metrics = self.viewport_metrics(binding.viewport).unwrap();
        if !metrics.visible() {
            return Ok(None);
        }
        let session = self.active_session().unwrap();
        let versions = (
            session.scene_revision,
            session.view_state(binding.viewport).revision,
        );
        let presentation = self.viewport_presentation(binding.viewport).unwrap();
        let unchanged = match (&presentation.requested_artwork, &artwork) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if unchanged && presentation.requested_modeling == Some(versions) {
            return Ok(None);
        }
        self.preview_for_artwork(binding, artwork).map(Some)
    }
    pub fn preview(&mut self) -> Result<EditorPreview> {
        let binding = self
            .primary_viewport_binding()
            .ok_or_else(|| anyhow!("No primary viewport"))?;
        self.preview_for(binding)
    }
    pub fn preview_for(&mut self, binding: ViewportBinding) -> Result<EditorPreview> {
        self.preview_for_artwork(binding, None)
    }
    fn preview_for_artwork(
        &mut self,
        binding: ViewportBinding,
        artwork: Option<Arc<zipzi_core::DrawableFrame>>,
    ) -> Result<EditorPreview> {
        ensure!(
            self.viewport_binding_valid(binding) && binding.kind == ViewportKind::Modeling,
            "Modeling viewport binding changed"
        );
        let metrics = self.viewport_metrics(binding.viewport).unwrap();
        let session = self.active_session_mut().unwrap();
        session.fit_default_view(binding.viewport, metrics)?;
        let (mut scene, geometry) = if artwork.is_none()
            && let Some(preview) = session.modeling.tools.bone_weights.preview()
        {
            (preview.scene.source.clone(), preview.scene.clone())
        } else {
            session.scene()?
        };
        if let Some(frame) = &artwork {
            scene.viewport_frame = session.document().viewport_frame(frame);
            scene.runtime_frame = frame.clone();
        }
        let view_state = session.view_state(binding.viewport);
        let scene_revision = session.scene_revision;
        let (mut scene, geometry) = self.project_modeling_scene(binding, scene, geometry)?;
        scene.onion = self.modeling_onion(binding);
        let presentation = self.viewport_presentation_mut(binding.viewport).unwrap();
        let revision = presentation.next();
        if presentation.requested_artwork.is_some() != artwork.is_some() {
            presentation.floor = revision;
        }
        presentation.requested_artwork = artwork;
        presentation.requested_modeling = Some((scene_revision, view_state.revision));
        let canvas =
            crate::ViewportTransform::new(metrics, view_state.view).map(|transform| CanvasFrame {
                version: FrameVersion {
                    binding,
                    scene: scene_revision,
                    viewport: view_state.revision,
                    request: revision,
                },
                transform,
                geometry,
            });
        Ok(EditorPreview {
            revision,
            scene,
            view: view_state.view,
            canvas,
        })
    }

    /// Use the same viewport scope and displayed point space for rendering and edits.
    pub(crate) fn project_modeling_scene(
        &mut self,
        binding: ViewportBinding,
        mut scene: SceneSnapshot,
        mut geometry: Arc<CanvasScene>,
    ) -> Result<(SceneSnapshot, Arc<CanvasScene>)> {
        let session = self.active_session().unwrap();
        let uv_plane = session.modeling.tools.manual_uv_plane(binding.viewport);
        if uv_plane {
            let target = session.modeling.tools.manual_target().unwrap();
            scene = scene.with_manual_reference(target);
            geometry = Arc::new(geometry.with_manual_uv(&session.document, target, scene.clone()));
        } else if session.modeling.tools.manual_viewport() == Some(binding.viewport) {
            geometry = Arc::new(geometry.without_glue(&session.document)?);
            scene = geometry.source.clone();
        } else if !session.modeling.tools.manual_active() && session.modeling.tools.original_points
        {
            // Restore pre-Glue points from the same binding that produced this frame.
            let model = session.document.model();
            let source = session
                .modeling
                .tools
                .bone_weights
                .preview()
                .filter(|p| Arc::ptr_eq(&p.scene, &geometry))
                .map_or(&*model, |p| &p.model);
            geometry = Arc::new(
                geometry.with_original_points(source, &session.document.context().selections)?,
            );
        }
        let display = self.viewport_isolation_display(binding);
        let presentation = self.viewport_presentation_mut(binding.viewport).unwrap();
        if !uv_plane
            && let Some((isolated_scene, isolated_geometry)) =
                presentation.isolation.project(&scene, &geometry, display)
        {
            scene = isolated_scene;
            geometry = isolated_geometry;
        }
        Ok((scene, geometry))
    }
    pub fn accepts_preview(&self, revision: u64) -> bool {
        self.primary_viewport_binding()
            .is_some_and(|binding| self.accepts_viewport_preview(binding, revision))
    }
    pub fn accepts_viewport_preview(&self, binding: ViewportBinding, revision: u64) -> bool {
        if !self.viewport_binding_valid(binding) {
            return false;
        }
        let session = self.active_session().unwrap();
        let presentation = self.viewport_presentation(binding.viewport).unwrap();
        presentation.sequence == revision
            && presentation.requested_modeling
                == Some((
                    session.scene_revision,
                    session.view_state(binding.viewport).revision,
                ))
    }
    pub fn present_frame(&mut self, frame: CanvasFrame) -> bool {
        let binding = frame.version.binding;
        if !self.viewport_binding_valid(binding)
            || binding.kind != ViewportKind::Modeling
            || self.viewport_metrics(binding.viewport) != Some(frame.transform.metrics)
        {
            return false;
        }
        let session = self.active_session().unwrap();
        let presentation = self.viewport_presentation(binding.viewport).unwrap();
        // Continuous candidates may progress through intermediate completed images.
        if frame.version.request < presentation.floor
            || frame.version.request > presentation.sequence
            || frame.version.scene > session.scene_revision
            || (frame.version.scene != session.scene_revision
                && !session
                    .parameter_preview_floor
                    .is_some_and(|floor| frame.version.scene >= floor)
                && !session.modeling.tools.accepts_drag_frame(frame.version))
            || frame.version.viewport > session.view_state(binding.viewport).revision
            || presentation
                .modeling
                .as_ref()
                .is_some_and(|shown| shown.version.request >= frame.version.request)
        {
            return false;
        }
        // The pointer can stay on the new bone's tip after release, or on a bone
        // removed by Undo. Pick against the image that is about to be displayed.
        let hover = session.modeling.tools.pointer.filter(|(owner, _)| {
            *owner == binding
                && self.bone_chain_active_for(binding)
                && !self.viewport_interaction_active()
                && presentation.modeling.as_ref().is_none_or(|shown| {
                    shown.version.scene != frame.version.scene
                        || shown.version.viewport != frame.version.viewport
                })
        });
        self.viewport_presentation_mut(binding.viewport)
            .unwrap()
            .modeling = Some(frame);
        if let Some((_, point)) = hover {
            self.hover_bone_chain(binding, Some(point));
        }
        true
    }
}
