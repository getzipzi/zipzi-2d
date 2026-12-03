//! Passive object picking and display on the presented Animation frame.
use crate::*;
use anyhow::Result;

impl Editor {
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

    fn animation_visibility(&self, binding: ViewportBinding) -> DeformerVisibility {
        DeformerVisibility {
            hide_unselected_warps: !self.regular_deformers_visible(binding, ControlKind::Warp),
            hide_unselected_bone_controls: !self
                .regular_deformers_visible(binding, ControlKind::Rotation),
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
        frame.geometry.candidates_with_locks(
            point,
            frame.transform,
            self.workspace_selection(),
            ToolId::Select,
            self.animation_visibility(frame.version.binding),
            &document.object_state_index(),
        )
    }

    pub fn select_animation_object_at(
        &mut self,
        identity: AnimationViewportIdentity,
        point: ViewportPoint,
    ) -> Option<Result<()>> {
        let frame = self.animation_object_frame(identity)?;
        let hit = frame.geometry.hit_with_state(
            point,
            frame.transform,
            self.workspace_selection(),
            ToolId::Select,
            self.animation_visibility(identity.binding),
            &self.document()?.object_state_index(),
            None,
        );
        Some(self.select_workspace_objects(
            identity.binding.document,
            hit.map(|h| h.object().clone()).into_iter().collect(),
        ))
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
        out.origin_crosshair = Some(transform.to_viewport(ModelPoint::default()));
        let visibility = self.animation_visibility(identity.binding);
        let selection = self.workspace_selection();
        let states = self.document().unwrap().object_state_index();
        for bone in &geometry.skeleton.bones {
            let selected = selection.contains(&bone.object);
            if states.state(&bone.object).visible()
                && (selected || !visibility.hide_unselected_bone_controls)
            {
                out.bones.push(bone.overlay(*transform, selected, false));
            }
        }
        if let Some(scene) = &geometry.meshes {
            for control in &scene.controls {
                if !scene.control_visible(control, selection, ToolId::Select, visibility)
                    || !states.state(&control.object).visible()
                {
                    continue;
                }
                let lines = match control.kind {
                    ControlKind::Warp => scene.warp_outline(control, *transform),
                    ControlKind::Rotation => scene
                        .deformer_gizmo(control, *transform)
                        .map(|g| g.outline.to_vec())
                        .unwrap_or_default(),
                    ControlKind::Glue => continue,
                };
                out.deformers.push(OverlayDeformer {
                    kind: control.kind,
                    selected: selection.contains(&control.object),
                    hovered: false,
                    outline_only: true,
                    lines,
                });
            }
            for object in selection
                .iter()
                .filter(|o| o.kind == ObjectKind::Mesh && scene.mesh_visible(&o.id))
            {
                if let Some(mesh) = scene.mesh(&object.id) {
                    out.lines.extend(
                        mesh.boundary()
                            .map(|(a, b)| (transform.to_viewport(a), transform.to_viewport(b))),
                    );
                }
            }
        }
        out
    }
}
