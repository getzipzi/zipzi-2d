//! Modeling bone handles and pointer-owned property edits.
mod hit_test;
mod overlay;
use super::bone_handles::{BoneDrag, BoneHandle};
use super::*;
use crate::picking::{CanvasBone, distance2};
use crate::*;
use anyhow::{Result, ensure};
use hit_test::modeling_bone_surface_at;
use zipzi_core::SceneTrackEvaluation;
use zipzi_sdk::Version;

pub(crate) struct PoseDrag {
    pub(crate) owner: ViewportInteractionToken,
    version: Version,
    preview_revision: u64,
    object: ObjectRef,
    handle: BoneHandle,
    drag: BoneDrag,
    patch: PropertyPatch,
    draft: Option<PropertyEditToken>,
}

impl Editor {
    pub fn canvas_modeling_pose_preview(&self) -> bool {
        self.pose_drag
            .as_ref()
            .is_some_and(|drag| self.viewport_interaction_valid(drag.owner) && drag.draft.is_some())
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

    pub(crate) fn hovered_bone_handle_access(&self) -> Option<Result<()>> {
        if self.viewport_interaction_active() {
            return None;
        }
        let session = self.active_session()?;
        let document = session.document();
        if self.editing_context() != Some(EditingContext::Modeling) {
            return None;
        }
        let result = {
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
        let owner = self.acquire_viewport_interaction(binding, ViewportInteractionKind::Pose)?;
        self.pose_drag = Some(PoseDrag {
            owner,
            version: self.document().unwrap().session.version(),
            preview_revision: self.document().unwrap().preview_revision(),
            object,
            handle,
            drag,
            patch,
            draft: None,
        });
        Ok(Some(ViewportInputUpdate {
            model_changed: false,
            capture: Some(owner),
        }))
    }

    pub(crate) fn pose_interaction_valid(&self, owner: ViewportInteractionToken) -> bool {
        self.pose_drag.as_ref().is_some_and(|drag| {
            drag.owner == owner
                && self
                    .document()
                    .is_some_and(|document| document.session.version() == drag.version)
                && self.document().unwrap().preview_revision() == drag.preview_revision
                && self.active_tool() == ToolId::Select
                && drag
                    .draft
                    .as_ref()
                    .is_none_or(|token| self.property_edit_owned(token))
        })
    }

    pub(crate) fn cancel_pose_interaction(&mut self) {
        if let Some(owner) = self.pose_drag.as_ref().map(|d| d.owner) {
            self.cancel_viewport_interaction(owner);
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
        let values = self.drag.changes(point)?;
        if values.iter().all(Option::is_none) {
            return Ok(self.cancel(editor));
        }
        self.patch.changes = self
            .handle
            .properties()
            .iter()
            .zip(values)
            .filter_map(|(spec, value)| Some((spec.key, PropertyValue::Float(value?))))
            .collect();
        if self.draft.is_none() {
            self.draft = Some(editor.begin_property_edit(
                editor.editing_context_token().unwrap(),
                self.object.clone(),
                &self.patch,
            )?);
        }
        editor.update_property_edit(self.draft.as_ref().unwrap(), &self.patch)?;
        if finish {
            editor.finish_property_edit(self.draft.as_ref().unwrap())?;
            self.draft = None;
        }
        Ok(true)
    }
    fn cancel(&mut self, editor: &mut Editor) -> bool {
        self.draft.take().is_some_and(|token| {
            editor.cancel_property_edit(&token);
            true
        })
    }
}
