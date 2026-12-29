//! Bone and vertex gestures in Modeling and Animation.
use zipzi_core::function::PropertyKey as StateProperty;
mod animation;
mod hit_test;
mod mesh;
mod overlay;
mod transform;
use super::bone_handles::{BoneDrag, BoneHandle};
use super::*;
use crate::picking::{CanvasBone, distance2};
use crate::*;
use anyhow::{Result, anyhow, ensure};
pub use transform::{BoneNudge, BoneTransform, NudgeDirection};
use zipzi_sdk::Version;

pub(crate) struct PoseDrag {
    pub(crate) owner: ViewportInteractionToken,
    version: Version,
    preview_revision: u64,
    object: ObjectRef,
    control: PoseControl,
    press: ViewportPoint,
    last_point: ViewportPoint,
    inverse_blocked: bool,
    shift: bool,
    target: PoseTarget,
    restore_result_preview: bool,
}

enum PoseControl {
    SelectOnly,
    Bone {
        handle: BoneHandle,
        drag: Option<BoneDrag>,
    },
    Nudge(BoneHandle),
    Mesh(Box<mesh::MeshDrag>),
}

#[derive(Clone, Copy)]
struct DeferredPose {
    mode: AnimationPreviewMode,
    local_time: f32,
    transform: ViewportTransform,
    joint: Option<ViewportPoint>,
}

enum PoseTarget {
    // The click may still toggle selection, or the scale axis may be undecided.
    Pending {
        frame: CanvasFrame,
        choose_scale_axis: bool,
        click: Option<Vec<ObjectRef>>,
        previous_selection: Option<Vec<ObjectRef>>,
        time: Option<f32>,
    },
    Parameter {
        edit: Box<crate::document::ParameterBoneEdit>,
        previous_selection: Option<Vec<ObjectRef>>,
    },
    Modeling {
        keep_children: bool,
        patch: PropertyPatch,
        draft: Option<PropertyEditToken>,
        previous_selection: Option<Vec<ObjectRef>>,
    },
    Animation {
        previous_selection: Option<Vec<ObjectRef>>,
        motion: String,
        time: f32,
        // Only switch preview or snap a vertex to the write frame on a real drag.
        deferred: Option<DeferredPose>,
        keys: [Option<TimelineKeyRef>; 2],
        draft: Option<TimelineCandidateIdentity>,
    },
}

/// Promote a member of a bone group for single-bone posing, retaining its peers.
fn bone_press_selection(
    selected: &[ObjectRef],
    object: &ObjectRef,
) -> (Vec<ObjectRef>, Option<Vec<ObjectRef>>) {
    if selected.len() < 2
        || !selected.contains(object)
        || !selected.iter().all(|r| r.kind == ObjectKind::Bone)
    {
        return (vec![object.clone()], None);
    }
    if selected.last() == Some(object) {
        return (selected.to_vec(), None);
    }
    let mut promoted = selected.to_vec();
    promoted.retain(|r| r != object);
    promoted.push(object.clone());
    (promoted, Some(selected.to_vec()))
}

impl Editor {
    pub fn canvas_keeps_bone_children(&self) -> bool {
        self.pose_drag.as_ref().is_some_and(|drag| {
            self.viewport_interaction_valid(drag.owner)
                && matches!(
                    drag.target,
                    PoseTarget::Modeling {
                        keep_children: true,
                        ..
                    }
                )
        })
    }

    pub fn canvas_modeling_pose_preview(&self) -> bool {
        self.pose_drag.as_ref().is_some_and(|drag| {
            self.viewport_interaction_valid(drag.owner)
                && (matches!(drag.target, PoseTarget::Modeling { draft: Some(_), .. })
                    || matches!(&drag.target, PoseTarget::Parameter { edit, .. } if edit.serial.is_some()))
        })
    }

    pub fn canvas_pose_properties(&self, object: &ObjectRef) -> Option<Result<PropertyValues>> {
        let drag = self.pose_drag.as_ref()?;
        if drag.object != *object || !self.canvas_modeling_pose_preview() {
            return None;
        }
        let document = self.document()?;
        let model = document.model();
        if matches!(drag.target, PoseTarget::Parameter { .. }) {
            return Some(document.sampled_bone_values(&model, object));
        }
        Some(Document::property_values_in(
            &model,
            object,
            &document.property_scope(object),
        ))
    }

    fn modeling_handle_access(
        &self,
        document: &Document,
        object: &ObjectRef,
        scope: &PropertyScope,
        view: Option<&ParameterTimeline>,
        binding: ViewportBinding,
    ) -> impl Fn(BoneHandle) -> Result<()> + use<> {
        let own_drag = self
            .pose_drag
            .as_ref()
            .is_some_and(|d| d.owner.binding == binding);
        let access = (|| {
            if own_drag {
                return Ok(None);
            }
            ensure!(
                !document.has_pending_edit(),
                "Finish the current edit before posing a bone"
            );
            if self.edit_target() == EditTarget::Character {
                ensure!(
                    !matches!(scope, PropertyScope::BlendShapeBaseRequired),
                    "Return BlendShapes to their base pose"
                );
                return document
                    .parameter_bone_sources(
                        object,
                        view.ok_or_else(|| anyhow!("Missing parameter axis"))?,
                        scope,
                    )
                    .map(Some);
            }
            ensure!(
                self.property_target_writable(scope)
                    && matches!(scope, PropertyScope::Object | PropertyScope::Shape { .. }),
                "Select the matching edit target"
            );
            Ok(None)
        })();
        move |handle| match &access {
            Ok(Some(sources)) => sources.check(handle.channels()),
            Ok(None) => Ok(()),
            Err(error) => Err(anyhow!("{error}")),
        }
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
                    self.animation_pose_edit_available(),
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
            let handle = bone.modeling_handle_at(
                document,
                tools,
                frame,
                point,
                true,
                self.bone_transform(binding),
            )?;
            bone.handle_access(&frame.geometry.skeleton, document)(handle).and_then(|_| {
                self.modeling_handle_access(
                    document,
                    selected,
                    &document.property_scope(selected),
                    document.parameter_timeline().as_ref(),
                    binding,
                )(handle)
            })
        };
        Some(result)
    }

    fn modeling_bone_target(&self, bone: &CanvasBone, handle: BoneHandle) -> Result<PoseTarget> {
        let document = self.document().unwrap();
        let object = &bone.object;
        let scope = document.property_scope(object);
        let parameter = if self.edit_target() == EditTarget::Character {
            ensure!(
                !matches!(scope, PropertyScope::BlendShapeBaseRequired),
                "Return BlendShapes to their base pose"
            );
            let view = document
                .parameter_timeline()
                .ok_or_else(|| anyhow!("Missing parameter axis"))?;
            document
                .parameter_bone_sources(object, &view, &scope)?
                .into_edit(handle.channels(), &scope)?
        } else {
            None
        };
        if let Some(edit) = parameter {
            return Ok(PoseTarget::Parameter {
                edit: Box::new(edit),
                previous_selection: None,
            });
        }
        ensure!(
            self.property_target_writable(&scope)
                && matches!(scope, PropertyScope::Object | PropertyScope::Shape { .. }),
            "Select the matching edit target"
        );
        let expected: PropertyValues = handle
            .properties()
            .iter()
            .zip(handle.baseline(bone))
            .map(|(spec, value)| {
                (
                    spec.key,
                    if handle == BoneHandle::Joint {
                        PropertyValue::Double(value)
                    } else {
                        PropertyValue::Float(value as f32)
                    },
                )
            })
            .collect();
        let patch = PropertyPatch {
            scope,
            changes: expected.clone(),
            expected,
        };
        document.validate_property_preview(object, &patch)?;
        Ok(PoseTarget::Modeling {
            keep_children: false,
            patch,
            draft: None,
            previous_selection: None,
        })
    }

    pub(crate) fn begin_modeling_pose(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
        keep_children: bool,
    ) -> Result<Option<ViewportInputUpdate>> {
        let session = self.active_session().unwrap();
        if session.active_tool() != ToolId::Select || self.manual_active() {
            return Ok(None);
        }
        let frame = self.displayed_modeling_frame(binding).unwrap();
        let scene = &frame.geometry;
        let document = session.document();
        let states = document.object_state_index();
        let Some((bone, handle, gizmo)) = self.viewport_bone_at(frame, point, || {
            session.modeling.tools.canvas_hit(document, frame, point)
        }) else {
            return Ok(None);
        };
        // Modified presses outside the selected transform gizmo still pick
        // through bones, including on top of a Warp or another bone.
        if keep_children && (!gizmo || handle == BoneHandle::Length) {
            return Ok(None);
        }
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
            let mut target = self.modeling_bone_target(bone, handle)?;
            if keep_children {
                let PoseTarget::Modeling { keep_children, .. } = &mut target else {
                    anyhow::bail!("Keep children requires Setup");
                };
                let model = document.model();
                let setup = model.bone(&object.id).unwrap().setup;
                model
                    .builder()
                    .edit_scene_content(
                        zipzi_core::document::SceneContentEdit::BoneKeepChildren {
                            bone_id: object.id.clone(),
                            setup,
                        },
                        Default::default(),
                        &Default::default(),
                    )
                    .map_err(crate::AuthoringPlanningError::from_status)?;
                *keep_children = true;
            }
            let drag = BoneDrag::new(
                handle,
                point,
                frame.transform,
                bone,
                &scene.skeleton,
                &document.model(),
            )?;
            Ok::<_, anyhow::Error>((target, drag))
        })();
        let previous_selection = if document.context().selection.as_ref() != Some(&object) {
            let (selection, original) =
                bone_press_selection(&document.context().selections, &object);
            let session = self.active_session_mut().unwrap();
            session.document.select_objects(selection)?;
            session.modeling.tools.clear_selection();
            session.modeling.tools.remember_target(&session.document);
            if prepared.is_err() {
                // A bone with an unavailable transform can still be selected.
                return Ok(Some(ViewportInputUpdate::default()));
            }
            original
        } else {
            None
        };
        let (mut target, drag) = prepared?;
        match &mut target {
            PoseTarget::Modeling {
                previous_selection: s,
                ..
            }
            | PoseTarget::Parameter {
                previous_selection: s,
                ..
            } => *s = previous_selection,
            _ => unreachable!(),
        }
        self.start_pose_drag(
            binding,
            object,
            point,
            PoseControl::Bone {
                handle,
                drag: Some(drag),
            },
            target,
        )
        .map(Some)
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
            last_point: press,
            inverse_blocked: false,
            shift: false,
            control,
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
                && (!matches!(drag.control, PoseControl::Nudge(_))
                    || (self.bone_transform(owner.binding).is_some()
                        && self.primary_pose_bone(owner.binding) == Some(&drag.object)))
                && self
                    .document()
                    .is_some_and(|document| document.session.version() == drag.version)
                && match &drag.target {
                    PoseTarget::Pending { time, .. } => {
                        self.bone_transform(owner.binding).is_some()
                            && self.document().unwrap().preview_revision() == drag.preview_revision
                            && time.is_none_or(|t| {
                                self.motion_head_editable()
                                    && self.animation().is_some_and(|a| a.edit_time == t)
                            })
                    }
                    PoseTarget::Parameter { edit, .. } => {
                        let doc = self.document().unwrap();
                        self.edit_target() == EditTarget::Character
                            && self.active_tool() == ToolId::Select
                            && self.active_parameter_axis() == Some(edit.axis.as_str())
                            && doc.preview_revision() == drag.preview_revision
                            && edit.serial.is_none_or(|id| doc.owns_parameter_bone(id))
                    }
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
                        deferred,
                        ..
                    } => {
                        self.animation_pose_edit_available()
                            && match &drag.control {
                                PoseControl::SelectOnly => false,
                                PoseControl::Bone { .. } | PoseControl::Nudge(_) => true,
                                PoseControl::Mesh(mesh) => {
                                    matches!(self.active_tool(), ToolId::Select | ToolId::Lasso)
                                        && self.canvas_components() == mesh.vertices
                                }
                            }
                            && self.animation().is_some_and(|a| {
                                let at_press = match deferred {
                                    Some(press) => {
                                        a.preview_mode == press.mode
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
            CanvasInput::ModifiersChanged { shift, .. } => {
                let drag = self.pose_drag.as_mut().unwrap();
                if drag.shift == shift || !matches!(drag.control, PoseControl::Bone { .. }) {
                    return Ok(ViewportInputUpdate {
                        model_changed: false,
                        capture: Some(owner),
                    });
                }
                drag.shift = shift;
                (drag.last_point, false)
            }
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
        let mut result = drag.update(self, point, finish);
        if finish
            && result.is_ok()
            && let PoseControl::Mesh(mesh) = &mut drag.control
            && mesh.toggle
        {
            mesh.vertices.retain(|c| c != &mesh.hit);
            self.set_animation_vertices(std::mem::take(&mut mesh.vertices));
        }
        if finish || result.is_err() {
            match &mut result {
                Ok(changed) => *changed |= drag.cancel_preview(self),
                Err(_) => drag.cancel(self),
            }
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
    pub(super) fn mesh_component(&self) -> Option<&ComponentRef> {
        match &self.control {
            PoseControl::Mesh(mesh) => Some(&mesh.hit),
            _ => None,
        }
    }

    fn update(&mut self, editor: &mut Editor, point: ViewportPoint, finish: bool) -> Result<bool> {
        self.last_point = point;
        if matches!(self.target, PoseTarget::Pending { .. })
            && !self.resolve_transform_press(editor, point, finish)?
        {
            return Ok(false);
        }
        if let PoseTarget::Animation {
            motion,
            time,
            deferred,
            ..
        } = &mut self.target
            && let Some(press) = *deferred
        {
            if !BoneDrag::exceeds_threshold(self.press, point) {
                return Ok(false);
            }
            // Full-effects geometry can differ from the authored pose. Sample the actual
            // write frame once, even if the mouse is released before the next presentation.
            let model = editor.document().unwrap().model();
            let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
            preview.sample(Some(motion), *time)?;
            let (frame, pose) = preview.evaluate_drawables_with_pose()?;
            let skeleton = crate::picking::CanvasSkeleton::from_evaluated(&model, &pose, &frame);
            match &mut self.control {
                PoseControl::Bone { handle, drag } => {
                    let bone = skeleton
                        .bones
                        .iter()
                        .find(|b| b.object == self.object)
                        .ok_or_else(|| anyhow!("Bone is unavailable at the write frame"))?;
                    // Keep the gesture anchored at the displayed joint even when
                    // effects or snapping have translated the authored joint.
                    let mut transform = press.transform;
                    let origin = transform.to_viewport(bone.origin);
                    let joint = press.joint.unwrap();
                    transform.offset.x += joint.x - origin.x;
                    transform.offset.y += joint.y - origin.y;
                    *drag = Some(BoneDrag::new(
                        *handle, self.press, transform, bone, &skeleton, &model,
                    )?);
                }
                PoseControl::SelectOnly | PoseControl::Nudge(_) => unreachable!(),
                PoseControl::Mesh(mesh) => mesh.resample(editor, frame, skeleton),
            }
            if press.mode == AnimationPreviewMode::Result {
                editor.set_animation_preview_mode(
                    self.owner.binding.document,
                    AnimationPreviewMode::Editing,
                )?;
                self.restore_result_preview = true;
            }
            if press.local_time != *time {
                editor.seek_timeline(self.owner.binding.document, *time)?;
            }
            *deferred = None;
        }
        let (handle, values) = match &mut self.control {
            PoseControl::SelectOnly => unreachable!(),
            PoseControl::Nudge(_) => anyhow::bail!("Release the arrow key before dragging"),
            PoseControl::Mesh(mesh) => {
                let PoseTarget::Animation { time, .. } = &self.target else {
                    unreachable!()
                };
                let Some(command) = mesh.command(editor, *time, self.press, point)? else {
                    return Ok(self.discard_draft(editor));
                };
                return self.write_motion(editor, command, finish);
            }
            PoseControl::Bone { handle, drag } => {
                if drag.is_none() {
                    let Some((geometry, transform)) =
                        editor.current_pose_geometry(self.owner.binding)
                    else {
                        return Ok(false);
                    };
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
                        &geometry.model,
                    )?);
                }
                let values = drag.as_mut().unwrap().changes(
                    point,
                    self.shift.then(|| editor.shortcut_preset.rotation_snap()),
                );
                if !finish
                    && let Err(e) = &values
                    && e.downcast_ref::<zipzi_core::Status>().is_some_and(|s| {
                        matches!(s.code.as_str(), "PARENT_INVERSE_FAILED" | "SINGULAR_PARENT")
                    })
                {
                    // Keep the last presented candidate. Returning to a valid
                    // point resumes this same draft. An invalid release cancels.
                    return Ok(!std::mem::replace(&mut self.inverse_blocked, true));
                }
                (*handle, values?)
            }
        };
        let resumed = std::mem::take(&mut self.inverse_blocked);
        Ok(self.write_bone(editor, handle, values, finish)? || resumed)
    }

    fn write_bone(
        &mut self,
        editor: &mut Editor,
        handle: BoneHandle,
        values: [Option<f64>; 2],
        finish: bool,
    ) -> Result<bool> {
        if values.iter().all(Option::is_none) {
            return Ok(self.discard_draft(editor));
        }
        match &mut self.target {
            PoseTarget::Pending { .. } => unreachable!(),
            PoseTarget::Parameter { edit, .. } => {
                let session = editor.active_session_mut().unwrap();
                session
                    .document
                    .preview_parameter_bone(&self.object, edit, values)?;
                session.invalidate_scene();
                if finish {
                    editor.execute_for(self.owner.binding.document, EditorCommand::FinishEdit)?;
                    edit.serial = None;
                }
            }
            PoseTarget::Modeling {
                patch,
                draft,
                keep_children,
                ..
            } => {
                patch.changes = handle
                    .properties()
                    .iter()
                    .zip(values)
                    .filter_map(|(spec, value)| {
                        let value = value?;
                        let new = match patch.expected.get(&spec.key) {
                            Some(PropertyValue::Double(_)) => PropertyValue::Double(value),
                            _ => PropertyValue::Float(value as f32),
                        };
                        Some((spec.key, new))
                    })
                    .collect();
                if draft.is_none() {
                    *draft = Some(editor.begin_property_edit(
                        editor.editing_context_token().unwrap(),
                        self.object.clone(),
                        patch,
                    )?);
                    if *keep_children {
                        editor
                            .active_session_mut()
                            .unwrap()
                            .document
                            .preserve_bone_children(draft.as_ref().unwrap().serial)?;
                    }
                }
                editor.update_property_edit(draft.as_ref().unwrap(), patch)?;
                if finish {
                    editor.finish_property_edit(draft.as_ref().unwrap())?;
                    *draft = None;
                }
            }
            PoseTarget::Animation { keys, .. } => {
                let command = match handle {
                    BoneHandle::Joint => TimelineCommand::WriteBoneTranslation {
                        bone: self.object.id.clone(),
                        selected_keys: keys.clone(),
                        values: values.map(|v| v.map(|n| n as f32)),
                    },
                    _ => TimelineCommand::WriteValue {
                        channel: TimelineChannelId::Property(StateProperty::Bone {
                            bone: self.object.id.clone(),
                            channel: handle.channels()[0],
                        }),
                        track_id: keys[0].as_ref().map(|key| key.track_id.clone()),
                        selected_key: keys[0].clone(),
                        value: values[0].unwrap() as f32,
                    },
                };
                return self.write_motion(editor, command, finish);
            }
        }
        Ok(true)
    }

    fn write_motion(
        &mut self,
        editor: &mut Editor,
        command: TimelineCommand,
        finish: bool,
    ) -> Result<bool> {
        let PoseTarget::Animation { draft, .. } = &mut self.target else {
            unreachable!()
        };
        let document = self.owner.binding.document;
        let token = match *draft {
            Some(token) => token,
            None => {
                let label = match self.control {
                    PoseControl::SelectOnly => unreachable!(),
                    PoseControl::Mesh(_) => "Deform mesh",
                    PoseControl::Bone { .. } | PoseControl::Nudge(_) => "Pose bone",
                };
                let token = editor.begin_timeline_edit(document, label)?;
                *draft = Some(token);
                token
            }
        };
        editor.update_timeline_edit(document, token, command)?;
        if finish {
            editor.finish_timeline_edit(document, token)?;
            *draft = None;
        }
        Ok(true)
    }
    fn cancel(&mut self, editor: &mut Editor) {
        self.cancel_preview(editor);
        if let PoseTarget::Pending {
            previous_selection: Some(original),
            ..
        }
        | PoseTarget::Animation {
            previous_selection: Some(original),
            ..
        } = &self.target
            && editor.active_id() == Some(self.owner.binding.document)
            && editor.workspace_selection().last() == Some(&self.object)
        {
            let _ = editor.select_workspace_objects(self.owner.binding.document, original.clone());
        }
        if let PoseTarget::Modeling {
            previous_selection: Some(original),
            ..
        }
        | PoseTarget::Parameter {
            previous_selection: Some(original),
            ..
        } = &self.target
            && editor.active_id() == Some(self.owner.binding.document)
            && let Some(session) = editor.active_session_mut()
            && session.document.context().selection.as_ref() == Some(&self.object)
        {
            let _ = session.document.select_objects(original.clone());
        }
    }

    fn cancel_preview(&mut self, editor: &mut Editor) -> bool {
        let changed = self.discard_draft(editor);
        if std::mem::take(&mut self.restore_result_preview) {
            let _ = editor.set_animation_preview_mode(
                self.owner.binding.document,
                AnimationPreviewMode::Result,
            );
            return true;
        }
        changed
    }

    // A move back to the press point drops the draft. Keep the editing pose
    // and capture until release or cancellation so the drag can reverse.
    fn discard_draft(&mut self, editor: &mut Editor) -> bool {
        match &mut self.target {
            PoseTarget::Pending { .. } => false,
            PoseTarget::Parameter { edit, .. } => {
                if let Some(serial) = edit.take_serial()
                    && editor
                        .document()
                        .is_some_and(|d| d.owns_parameter_bone(serial))
                {
                    let _ =
                        editor.execute_for(self.owner.binding.document, EditorCommand::CancelEdit);
                    return true;
                }
                false
            }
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
