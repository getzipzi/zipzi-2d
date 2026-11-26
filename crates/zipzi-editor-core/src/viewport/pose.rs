//! Presented bone controls and pointer-owned drafts shared by both viewports.
use super::bone_handles::{BoneDrag, BoneHandle};
use super::*;
use crate::picking::{CanvasBone, distance2};
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{SceneTrackEvaluation, skeleton::BoneChannel};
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
    pub fn animation_pose_active(&self) -> bool {
        self.editing_context() == Some(EditingContext::Animation)
            && self.animation().is_some_and(|a| {
                a.pose_tool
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
        self.ensure_animation_target(document)?;
        if enabled {
            ensure!(
                self.animation().unwrap().motion.is_some(),
                "Select a motion to pose"
            );
            self.pause_animation();
            self.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
        }
        self.cancel_pose_interaction();
        let session = self.active_session_mut().unwrap();
        session.animation.playback.pose_tool = enabled;
        session.animation.playback.barrier();
        Ok(())
    }

    pub(crate) fn add_modeling_pose_overlay(&self, frame: &CanvasFrame, out: &mut OverlaySnapshot) {
        let Some(session) = self.active_session() else {
            return;
        };
        if session.active_tool() != ToolId::Select
            || session.modeling.tools.deformer_visibility.hide_bones
            || self.manual_active()
        {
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
        bone.rotation_ring(frame.transform, out);
        let label = match document.property_scope(&bone.object) {
            PropertyScope::Object => {
                if let Some(position) = bone.length_handle(
                    frame.transform,
                    frame.geometry.skeleton.worlds[&bone.object.id],
                ) {
                    out.handles.push(OverlayHandle {
                        movement: false,
                        tangent: false,
                        rotation: false,
                        position,
                        round: false,
                        hovered: false,
                        selected: false,
                        editable: !bone.constrained
                            && !document.object_state_index().is_locked(&bone.object),
                    });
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
            out.active_gesture = Some(drag.handle.gesture());
        }
    }

    pub fn animation_pose_overlay(&self, identity: AnimationViewportIdentity) -> OverlaySnapshot {
        let mut out = OverlaySnapshot::default();
        if !self.animation_pose_active() || !self.can_display_animation_viewport(identity) {
            return out;
        }
        let Some((geometry, transform)) = self
            .viewport_presentation(identity.binding.viewport)
            .and_then(|view| view.animation_geometry.as_ref())
        else {
            return out;
        };
        let document = self.document().unwrap();
        let states = document.object_state_index();
        let animation = self.animation().unwrap();
        for bone in &geometry.skeleton.bones {
            if states.state(&bone.object).visible() {
                let selected = animation.pose_selection.as_ref() == Some(&bone.object);
                out.bones.push(bone.overlay(*transform, selected, false));
                if selected {
                    bone.rotation_ring(*transform, &mut out);
                }
            }
        }
        if let Some(projection) = self.timeline_projection() {
            let clip = document.motion_definition(&projection.clip_id);
            let name = clip.as_ref().map_or("Motion", |m| m.name.as_str());
            let time = timeline_time(
                f64::from(animation.edit_time),
                projection.fps,
                self.timeline_view().unwrap().snap,
            )
            .unwrap_or(animation.edit_time);
            let frame = f64::from(time) * f64::from(projection.fps);
            let selection = animation
                .pose_selection
                .as_ref()
                .map(|object| {
                    let handle = self
                        .pose_drag
                        .as_ref()
                        .map_or("Rotation / X / Y", |drag| drag.handle.label());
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
            out.active_gesture = Some(drag.handle.gesture());
        }
        out
    }

    pub(crate) fn begin_modeling_pose(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
    ) -> Result<Option<ViewportInputUpdate>> {
        let session = self.active_session().unwrap();
        if session.active_tool() != ToolId::Select
            || self.manual_active()
            || session.modeling.tools.deformer_visibility.hide_bones
        {
            return Ok(None);
        }
        let frame = self.displayed_modeling_frame(binding).unwrap();
        let scene = &frame.geometry;
        let document = session.document();
        let states = document.object_state_index();
        let selected = |bone: &CanvasBone| {
            document.context().selection.as_ref() == Some(&bone.object)
                && scene.in_isolation_scope(&bone.object)
                && states.state(&bone.object).visible()
        };
        let length = scene
            .skeleton
            .bones
            .iter()
            .filter(|bone| selected(bone))
            .find(|bone| {
                document.property_scope(&bone.object) == PropertyScope::Object
                    && bone
                        .length_handle(frame.transform, scene.skeleton.worlds[&bone.object.id])
                        .is_some_and(|handle| distance2(point, handle) <= 5_f32.powi(2))
            })
            .map(|bone| (bone, BoneHandle::Length));
        let ring = || {
            scene
                .skeleton
                .bones
                .iter()
                .find(|bone| selected(bone) && bone.ring_hit(frame.transform, point))
                .map(|bone| (bone, BoneHandle::Rotation))
        };
        let picked = || {
            let HitTarget::Object(object) =
                session.modeling.tools.canvas_hit(document, frame, point)?
            else {
                return None;
            };
            let (bone, class, _, _) = scene.bone_hits(point, frame.transform, &states).next()?;
            if bone.object != object || !selected(bone) {
                return None;
            }
            let handle = if bone.joint_hit(frame.transform, point) {
                BoneHandle::Joint
            } else if class == 1 {
                BoneHandle::Rotation
            } else {
                return None;
            };
            Some((bone, handle))
        };
        let Some((bone, handle)) = length.or_else(ring).or_else(picked) else {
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
        self.start_pose_drag(
            binding,
            object,
            handle,
            point,
            Some(drag),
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
        let motion = animation.motion.as_ref().unwrap().clip_id.clone();
        let shown_time = animation.edit_time;
        let (geometry, transform) = self
            .current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let document = self.document().unwrap();
        let states = document.object_state_index();
        let selected = |bone: &CanvasBone| {
            animation.pose_selection.as_ref() == Some(&bone.object)
                && states.state(&bone.object).visible()
        };
        let picked = geometry
            .skeleton
            .bones
            .iter()
            .find(|bone| selected(bone) && bone.ring_hit(*transform, point))
            .map(|bone| (bone, Some(BoneHandle::Rotation)))
            .or_else(|| {
                geometry
                    .skeleton
                    .hits(point, *transform, &states, |_| true, true)
                    .next()
                    .map(|(bone, class, _, _)| {
                        let handle = if bone.joint_hit(*transform, point) && selected(bone) {
                            Some(BoneHandle::Joint)
                        } else if class == 1 {
                            Some(BoneHandle::Rotation)
                        } else {
                            None
                        };
                        (bone, handle)
                    })
            });
        let Some((bone, handle)) = picked else {
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .pose_selection = None;
            return Ok(Default::default());
        };
        let object = bone.object.clone();
        let channels: Vec<_> = handle
            .unwrap_or(BoneHandle::Rotation)
            .channels()
            .iter()
            .map(|channel| TimelineChannelId::Bone {
                bone_id: object.id.clone(),
                channel: *channel,
            })
            .collect();
        let projection = self.timeline_projection().unwrap();
        let view = self.timeline_view().unwrap();
        let selected = |i: usize| {
            channels.get(i).and_then(|channel| {
                let channel = projection.channel(channel)?;
                view.keys
                    .iter()
                    .find(|key| {
                        channel.tracks.contains(&key.track_id)
                            && projection
                                .key(key)
                                .is_some_and(|k| k.time == f64::from(shown_time))
                    })
                    .cloned()
            })
        };
        let keys = [selected(0), selected(1)];
        // A selected key at this time allows an explicit unsnapped write.
        let time = if keys.iter().any(Option::is_some) {
            shown_time
        } else {
            timeline_time(f64::from(shown_time), projection.fps, view.snap)?
        };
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
                f64::from(time) <= projection.display_end,
                "Write frame is outside the motion"
            );
            self.seek_timeline(binding.document, time)?;
        }
        self.start_pose_drag(
            binding,
            object,
            handle,
            point,
            drag,
            PoseTarget::Animation {
                motion,
                time,
                keys,
                draft: None,
            },
        )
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
        handle: BoneHandle,
        press: ViewportPoint,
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
            handle,
            press,
            drag,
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
                &editor.document().unwrap().model(),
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
                let document = self.owner.binding.document;
                if draft.is_none() {
                    *draft = Some(editor.begin_timeline_edit(document, "Pose bone")?);
                }
                let id = draft.unwrap();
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
                            channel: BoneChannel::Rotation,
                        },
                        track_id: keys[0].as_ref().map(|key| key.track_id.clone()),
                        selected_key: keys[0].clone(),
                        value: values[0].unwrap(),
                    }
                };
                editor.update_timeline_edit(document, id, command)?;
                if finish {
                    editor.finish_timeline_edit(document, id)?;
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
            PoseTarget::Animation { draft, .. } => draft.take().is_some_and(|token| {
                editor.cancel_timeline_edit_for(self.owner.binding.document, token)
            }),
        }
    }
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
        ensure!(
            selected.is_some()
                || projection.tracks[track]
                    .keys
                    .iter()
                    .filter(|key| key.time == f64::from(time))
                    .take(2)
                    .count()
                    < 2,
            "Select a specific key at this time in the Timeline"
        );
    }
    Ok(())
}
