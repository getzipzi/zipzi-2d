//! A weight stroke owns the geometry which was visible when the pointer went down.
use crate::*;
use anyhow::{Result, anyhow, ensure};

impl Editor {
    pub(super) fn animation_weight_frame(
        &self,
        identity: AnimationViewportIdentity,
    ) -> Option<CanvasFrame> {
        let (geometry, transform) = self
            .viewport_presentation(identity.binding.viewport)?
            .animation_geometry
            .as_ref()?;
        Some(CanvasFrame {
            version: FrameVersion {
                binding: identity.binding,
                scene: identity.content.preview_generation,
                viewport: identity.viewport_revision,
                request: identity.request,
            },
            transform: *transform,
            geometry: geometry.meshes.clone()?,
        })
    }
    pub fn animation_weight_controls(&self) -> Option<BoneWeightControls> {
        let session = self.active_session()?;
        session
            .animation
            .weight_tools
            .animation_weight_mesh
            .as_ref()?;
        session
            .animation
            .weight_tools
            .bone_weight_controls(&session.document)
    }
    pub fn animation_weight_scope(&self, mesh: &ObjectRef) -> Option<PropertyScope> {
        if self.animation_canvas_tool() != AnimationCanvasTool::Weights {
            return None;
        }
        let tools = &self.active_session()?.animation.weight_tools;
        if tools.animation_weight_mesh.as_ref() != Some(mesh) {
            return None;
        }
        let controls = self.animation_weight_controls()?;
        Some(PropertyScope::WeightSelection {
            bone: controls.active,
            vertices: tools
                .components
                .iter()
                .filter(|c| &c.object == mesh)
                .map(|c| c.id)
                .collect(),
        })
    }

    pub fn set_animation_vertex_weight(
        &mut self,
        document: DocumentId,
        mesh: &ObjectRef,
        scope: &PropertyScope,
        value: f32,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.animation_weight_scope(mesh).as_ref() == Some(scope),
            "Weight selection changed"
        );
        let PropertyScope::WeightSelection { bone, vertices } = scope else {
            anyhow::bail!("Choose vertices first")
        };
        ensure!(
            !vertices.is_empty() && value.is_finite() && (0.0..=1.).contains(&value),
            "Choose vertices and a weight between zero and one"
        );
        let session = self.active_session_mut().unwrap();
        let d = &mut session.document;
        let model = d.model();
        let mut skin = model
            .mesh(&mesh.id)
            .and_then(|m| m.skinning.as_deref())
            .ok_or_else(|| anyhow!("Missing mesh binding"))?
            .clone();
        if !skin.references_bone(bone) {
            let rig = model
                .prepared_rig()
                .map_err(|e| anyhow!("{e}"))?
                .ok_or_else(|| anyhow!("Missing skeleton"))?;
            let worlds = model
                .bone_order()
                .iter()
                .cloned()
                .zip(rig.bind_worlds().iter().copied())
                .collect();
            zipzi_core::skeleton::weights::bind_unbound_bone(&mut skin, bone, &worlds)?;
        }
        for vertex in &mut skin.vertices {
            if vertices.contains(&vertex.vertex_id) {
                zipzi_core::skeleton::weights::assign_weight(vertex, bone, value)?;
            }
        }
        d.preview_bone_weights(&mesh.id, skin)?;
        d.finish_edit()?;
        session.animation.playback.property_preview_changed();
        session.reconcile_animation();
        Ok(())
    }
    pub fn set_animation_weight_mode(
        &mut self,
        document: DocumentId,
        mode: BoneWeightMode,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.animation_canvas_tool() == AnimationCanvasTool::Weights,
            "Choose the weights tool"
        );
        self.cancel_animation_weight_stroke();
        self.active_session_mut()
            .unwrap()
            .animation
            .weight_tools
            .bone_weight_mode = mode;
        Ok(())
    }
    pub(crate) fn cancel_animation_weight_stroke(&mut self) {
        if let Some(token) = self
            .viewport_interaction
            .filter(|t| t.kind == ViewportInteractionKind::Weights)
        {
            self.cancel_viewport_interaction(token);
        }
    }
    pub(super) fn begin_animation_weights(
        &mut self,
        binding: ViewportBinding,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        self.current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let identity = self
            .viewport_presentation(binding.viewport)
            .unwrap()
            .animation
            .unwrap();
        let frame = self
            .animation_weight_frame(identity)
            .ok_or_else(|| anyhow!("Wait for mesh geometry"))?;
        if self
            .active_session()
            .unwrap()
            .animation
            .weight_tools
            .animation_weight_mesh
            .is_none()
        {
            if let CanvasInput::Down { point, .. } = input
                && let Some(id) = frame
                    .geometry
                    .mesh_hits(frame.transform.to_model(point))
                    .first()
            {
                self.select_workspace_objects(
                    binding.document,
                    vec![ObjectRef::new(ObjectKind::Mesh, id)],
                )?;
            }
            return Ok(Default::default());
        }
        let token = self.acquire_viewport_interaction(binding, ViewportInteractionKind::Weights)?;
        self.active_session_mut().unwrap().animation.weight_frame = Some(frame);
        self.update_animation_weights(token, input)
    }
    pub(super) fn update_animation_weights(
        &mut self,
        token: ViewportInteractionToken,
        input: CanvasInput,
    ) -> Result<ViewportInputUpdate> {
        ensure!(
            self.viewport_interaction_valid(token),
            "Weight stroke ended"
        );
        let session = self.active_session_mut().unwrap();
        let frame = session.animation.weight_frame.as_ref().unwrap();
        let result = session
            .animation
            .weight_tools
            .input(&mut session.document, frame, input);
        if !matches!(result, Ok(false)) {
            session.animation.playback.property_preview_changed();
        }
        let active = session.animation.weight_tools.dragging();
        if !active || result.is_err() {
            self.cancel_viewport_interaction(token);
        }
        Ok(ViewportInputUpdate {
            model_changed: result?,
            capture: active.then_some(token),
        })
    }
}
