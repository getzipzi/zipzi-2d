//! Modeling-only chain drawing. Confirmed segments publish through scene creation.
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::skeleton::BoneWorld;
use zipzi_sdk::Version;

pub(crate) struct BoneChain {
    pub(crate) binding: ViewportBinding,
    version: Version,
    selection: ObjectRef,
    root_start: Option<ModelPoint>,
    pointer: Option<ViewportPoint>,
}

impl BoneChain {
    fn start(&self, frame: &CanvasFrame) -> Option<(ModelPoint, Option<BoneWorld>)> {
        if self.selection.kind == ObjectKind::Bone {
            let bone = frame
                .geometry
                .skeleton
                .bones
                .iter()
                .find(|b| b.object == self.selection)?;
            let parent = frame
                .geometry
                .skeleton
                .worlds
                .get(&self.selection.id)
                .copied()?;
            Some((bone.tip, Some(parent)))
        } else {
            self.root_start.map(|point| (point, None))
        }
    }
}

impl Editor {
    pub fn bone_chain_active_for(&self, binding: ViewportBinding) -> bool {
        self.bone_chain.as_ref().is_some_and(|chain| {
            chain.binding == binding
                && self.viewport_binding_valid(binding)
                && self.active_tool() == ToolId::Select
                && !self.manual_active()
                && self.document().is_some_and(|document| {
                    document.session.version() == chain.version
                        && document.context().selection.as_ref() == Some(&chain.selection)
                })
        })
    }

    pub fn can_draw_bone_chain(&self, binding: ViewportBinding) -> bool {
        self.viewport_binding_valid(binding)
            && binding.kind == ViewportKind::Modeling
            && self.editing_context() == Some(EditingContext::Modeling)
            && !self.manual_active()
            && self.document().is_some_and(|document| {
                document.context().selection.as_ref().is_some_and(|object| {
                    matches!(object.kind, ObjectKind::Bone | ObjectKind::Part)
                        && !document.object_state_index().is_locked(object)
                })
            })
    }

    pub fn set_bone_chain_tool(&mut self, binding: ViewportBinding, enabled: bool) -> Result<()> {
        if !enabled {
            self.cancel_bone_chain_for(binding);
            return Ok(());
        }
        self.sync_runtime()?;
        ensure!(
            self.can_draw_bone_chain(binding),
            "Select an editable Part or bone"
        );
        self.cancel_gesture();
        self.cancel_pose_interaction();
        ensure!(
            !self.document().unwrap().has_pending_edit(),
            "Finish the current edit before drawing bones"
        );
        if self.active_tool() != ToolId::Select {
            self.execute_for(binding.document, EditorCommand::SetTool(ToolId::Select))?;
        }
        let document = self.document().unwrap();
        self.bone_chain = Some(BoneChain {
            binding,
            version: document.session.version(),
            selection: document.context().selection.clone().unwrap(),
            root_start: None,
            pointer: None,
        });
        Ok(())
    }

    pub(crate) fn cancel_bone_chain_for(&mut self, binding: ViewportBinding) {
        if self
            .bone_chain
            .as_ref()
            .is_some_and(|chain| chain.binding == binding)
        {
            self.bone_chain = None;
        }
    }

    pub(crate) fn draw_bone_chain_at(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
    ) -> Result<bool> {
        self.validate_modeling_press(binding)?;
        let frame = self.displayed_modeling_frame(binding).unwrap();
        let end = frame.transform.to_model(point);
        let chain = self.bone_chain.as_ref().unwrap();
        let Some((start, parent)) = chain.start(frame) else {
            ensure!(
                chain.selection.kind == ObjectKind::Part,
                "The parent bone is hidden"
            );
            let chain = self.bone_chain.as_mut().unwrap();
            chain.root_start = Some(end);
            chain.pointer = Some(point);
            return Ok(false);
        };
        let start_on_screen = frame.transform.to_viewport(start);
        ensure!(
            crate::picking::distance2(start_on_screen, point) >= 4.,
            "Move away from the joint to draw a segment"
        );
        let document = self.document().unwrap();
        let plan = document.plan_drawn_bone(&chain.selection, start, end, parent)?;
        let result = self.execute_scene_object_creation(binding.document, &plan)?;
        let object = result
            .suggested_selection
            .first()
            .cloned()
            .ok_or_else(|| anyhow!("Bone creation did not return the new bone"))?;
        let session = self.active_session_mut().unwrap();
        session.document.select_object(object.clone())?;
        let version = session.document.session.version();
        self.bone_chain = Some(BoneChain {
            binding,
            version,
            selection: object,
            root_start: None,
            pointer: Some(point),
        });
        Ok(true)
    }

    pub(crate) fn hover_bone_chain(&mut self, point: Option<ViewportPoint>) {
        if let Some(chain) = &mut self.bone_chain {
            chain.pointer = point;
        }
    }

    pub(crate) fn add_bone_chain_overlay(
        &self,
        frame: &CanvasFrame,
        overlay: &mut OverlaySnapshot,
    ) {
        if !self.bone_chain_active_for(frame.version.binding) {
            return;
        }
        let chain = self.bone_chain.as_ref().unwrap();
        if let Some((start, _)) = chain.start(frame) {
            let start = frame.transform.to_viewport(start);
            if let Some(pointer) = chain.pointer {
                overlay.gizmo_lines.push((start, pointer));
            }
            overlay.pose_label = Some("Click the next joint · Esc to finish".into());
        } else {
            overlay.pose_label = Some("Click the first joint".into());
        }
    }
}
