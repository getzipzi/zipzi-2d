//! Bone handles and pointer-owned edits in Modeling and Animation.
mod animation;
mod hit_test;
mod overlay;
use super::bone_handles::{BoneDrag, BoneHandle};
use super::*;
use crate::picking::{CanvasBone, distance2};
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::SceneTrackEvaluation;
use zipzi_sdk::Version;

pub(crate) struct PoseDrag {
    pub(crate) owner: ViewportInteractionToken,
    version: Version,
    preview_revision: u64,
    object: ObjectRef,
    handle: BoneHandle,
    press: ViewportPoint,
    drag: Option<BoneDrag>,
    target: PoseTarget,
    restore_result_preview: bool,
}

#[derive(Clone, Copy)]
struct ResultPress {
    local_time: f32,
    transform: ViewportTransform,
    joint: ViewportPoint,
}

enum PoseTarget {
    Modeling {
        patch: PropertyPatch,
        draft: Option<PropertyEditToken>,
    },
    Animation {
        motion: String,
        time: f32,
        // A click in result preview only selects. Cross the drag threshold to edit the clip.
        result_press: Option<ResultPress>,
        keys: [Option<TimelineKeyRef>; 2],
        draft: Option<TimelineCandidateIdentity>,
    },
}

impl Editor {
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
        let result = if self.editing_context() == Some(EditingContext::Animation) {
            let animation = self.animation()?;
            let selected = self.workspace_selection().last()?;
            let (frame, handle) =
                self.visible_viewport_bindings()
                    .into_iter()
                    .find_map(|binding| {
                        let id = self.viewport_presentation(binding.viewport)?.animation?;
                        let hit = self.animation_hover(id)?;
                        (hit.object == *selected).then_some((id, hit.handle?.0))
                    })?;
            let geometry = &self
                .viewport_presentation(frame.binding.viewport)?
                .animation_geometry
                .as_ref()?
                .0;
            let bone = geometry
                .skeleton
                .bones
                .iter()
                .find(|b| &b.object == selected)?;
            bone.handle_access(&geometry.skeleton, document)(handle).and_then(|_| {
                ensure!(
                    self.animation_bone_edit_available(),
                    "Select and pause a motion to pose a bone"
                );
                self.bone_write_target(selected, handle, animation.edit_time)
                    .map(|_| ())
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
        let Some((bone, handle)) = self.viewport_bone_at(frame, point, || {
            session.modeling.tools.canvas_hit(document, frame, point)
        }) else {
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
            handle,
            Some(drag),
            PoseTarget::Modeling { patch, draft: None },
        )
        .map(Some)
    }

    fn start_pose_drag(
        &mut self,
        binding: ViewportBinding,
        object: ObjectRef,
        press: ViewportPoint,
        handle: BoneHandle,
        drag: Option<BoneDrag>,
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
            handle,
            drag,
            target,
            restore_result_preview: false,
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
                        result_press,
                        ..
                    } => {
                        self.animation_bone_edit_available()
                            && self.animation().is_some_and(|a| {
                                let at_press = match result_press {
                                    Some(press) => {
                                        a.preview_mode == AnimationPreviewMode::Result
                                            && a.edit_time == press.local_time
                                    }
                                    None => {
                                        a.preview_mode == AnimationPreviewMode::Editing
                                            && a.edit_time == *time
                                    }
                                };
                                at_press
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
        if let PoseTarget::Animation {
            motion,
            time,
            result_press,
            ..
        } = &mut self.target
            && let Some(press) = *result_press
        {
            if !BoneDrag::exceeds_threshold(self.press, point) {
                return Ok(false);
            }
            // Full-effects geometry can differ from the authored pose. Sample the actual
            // write frame once, even if the mouse is released before the next presentation.
            let model = editor.document().unwrap().model();
            let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
            preview.sample(Some(motion), *time)?;
            let (_, pose) = preview.evaluate_drawables_with_pose()?;
            let skeleton = crate::picking::CanvasSkeleton::from_evaluated(&model, &pose);
            let bone = skeleton
                .bones
                .iter()
                .find(|b| b.object == self.object)
                .ok_or_else(|| anyhow!("Bone is unavailable at the write frame"))?;
            // Keep the gesture anchored at the joint the user actually pressed, even
            // when effects or frame snapping have translated the authored joint.
            let mut transform = press.transform;
            let origin = transform.to_viewport(bone.origin);
            transform.offset.x += press.joint.x - origin.x;
            transform.offset.y += press.joint.y - origin.y;
            self.drag = Some(BoneDrag::new(
                self.handle,
                self.press,
                transform,
                bone,
                &skeleton,
                &model,
            )?);
            editor.set_animation_preview_mode(
                self.owner.binding.document,
                AnimationPreviewMode::Editing,
            )?;
            self.restore_result_preview = true;
            if press.local_time != *time {
                editor.seek_timeline(self.owner.binding.document, *time)?;
            }
            *result_press = None;
        }
        if self.drag.is_none() {
            let Some((geometry, transform)) = editor.current_pose_geometry(self.owner.binding)
            else {
                return Ok(false);
            };
            let bone = geometry
                .skeleton
                .bones
                .iter()
                .find(|b| b.object == self.object)
                .ok_or_else(|| anyhow!("The selected bone is hidden at the write frame"))?;
            self.drag = Some(BoneDrag::new(
                self.handle,
                self.press,
                *transform,
                bone,
                &geometry.skeleton,
                &geometry.model,
            )?);
        }
        let values = self.drag.as_mut().unwrap().changes(point)?;
        if values.iter().all(Option::is_none) {
            return Ok(self.cancel(editor));
        }
        match &mut self.target {
            PoseTarget::Modeling { patch, draft } => {
                patch.changes = self
                    .handle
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
            PoseTarget::Animation { keys, draft, .. } => {
                let command = if self.handle == BoneHandle::Joint {
                    TimelineCommand::WriteBoneTranslation {
                        bone: self.object.id.clone(),
                        selected_keys: keys.clone(),
                        values,
                    }
                } else {
                    TimelineCommand::WriteValue {
                        channel: TimelineChannelId::Bone {
                            bone_id: self.object.id.clone(),
                            channel: self.handle.channels()[0],
                        },
                        track_id: keys[0].as_ref().map(|key| key.track_id.clone()),
                        selected_key: keys[0].clone(),
                        value: values[0].unwrap(),
                    }
                };
                let document = self.owner.binding.document;
                let token = match *draft {
                    Some(token) => token,
                    None => {
                        let token = editor.begin_timeline_edit(document, "Pose bone")?;
                        *draft = Some(token);
                        token
                    }
                };
                editor.update_timeline_edit(document, token, command)?;
                if finish {
                    editor.finish_timeline_edit(document, token)?;
                    *draft = None;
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
            PoseTarget::Animation { draft, .. } => {
                let document = self.owner.binding.document;
                let changed = draft
                    .take()
                    .is_some_and(|token| editor.cancel_timeline_edit_for(document, token));
                if std::mem::take(&mut self.restore_result_preview) {
                    let _ =
                        editor.set_animation_preview_mode(document, AnimationPreviewMode::Result);
                    true
                } else {
                    changed
                }
            }
        }
    }
}
