//! Presented bone controls and pointer-owned drafts shared by both viewports.
use super::*;
use crate::picking::{CanvasBone, CanvasSkeleton, distance2};
use crate::property::bone::ROTATION;
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{
    SceneTrackEvaluation,
    skeleton::{BoneChannel, BoneRotationBasis},
};
use zipzi_sdk::Version;

const ROTATION_RING: f32 = 24.;
const RING_HIT_WIDTH: f32 = 4.;
const DRAG_THRESHOLD: f32 = 2.;

pub(crate) struct PoseDrag {
    pub(crate) owner: ViewportInteractionToken,
    version: Version,
    preview_revision: u64,
    object: ObjectRef,
    rotation: PoseRotation,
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
        channel: TimelineChannelId,
        track: Option<String>,
        key: Option<TimelineKeyRef>,
        draft: Option<TimelineCandidateIdentity>,
    },
}

struct RotationDrag {
    press: ViewportPoint,
    origin: ViewportPoint,
    basis: BoneRotationBasis,
    start_pointer: f64,
    start_value: f32,
    delta: f64,
    moving: bool,
}

enum PoseRotation {
    Ready(RotationDrag),
    WaitingForFrame { press: ViewportPoint },
}

impl RotationDrag {
    fn direction(origin: ViewportPoint, point: ViewportPoint) -> [f64; 2] {
        [f64::from(point.x - origin.x), f64::from(origin.y - point.y)]
    }

    fn new(
        point: ViewportPoint,
        transform: ViewportTransform,
        bone: &CanvasBone,
        skeleton: &CanvasSkeleton,
        model: &zipzi_core::state::DocumentState,
    ) -> Result<Self> {
        let record = model
            .bone(&bone.object.id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?;
        let name = &record.name;
        ensure!(
            !bone.constrained,
            "{name}: rotation is driven by a constraint"
        );
        let basis = BoneRotationBasis::new(
            bone.local,
            record.parent_id.as_ref().map(|id| skeleton.worlds[id]),
            record.inherit,
            skeleton.worlds[&bone.object.id],
        )
        .ok_or_else(|| anyhow!("{name}: cannot recover rotation from the displayed bone basis"))?;
        let origin = transform.to_viewport(bone.origin);
        let start_pointer = basis
            .angle(Self::direction(origin, point))
            .ok_or_else(|| anyhow!("{name}: drag away from the joint to rotate"))?;
        Ok(Self {
            press: point,
            origin,
            basis,
            start_pointer,
            start_value: bone.local.rotation,
            delta: 0.,
            moving: false,
        })
    }

    fn value(&mut self, point: ViewportPoint) -> Result<f32> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        if !self.moving && distance2(point, self.press) < DRAG_THRESHOLD.powi(2) {
            return Ok(self.start_value);
        }
        self.moving = true;
        if distance2(point, self.origin) >= 1.
            && let Some(angle) = self.basis.angle(Self::direction(self.origin, point))
        {
            let delta = angle - self.start_pointer;
            self.delta = delta + ((self.delta - delta) / 360.).round() * 360.;
        }
        let value = (f64::from(self.start_value) + self.delta) as f32;
        ensure!(value.is_finite(), "Invalid bone rotation");
        Ok(if self.delta.abs() < 1e-4 {
            self.start_value
        } else {
            value
        })
    }
}

impl CanvasBone {
    fn ring_hit(&self, transform: ViewportTransform, point: ViewportPoint) -> bool {
        (distance2(transform.to_viewport(self.origin), point).sqrt() - ROTATION_RING).abs()
            <= RING_HIT_WIDTH
    }

    fn rotation_ring(&self, transform: ViewportTransform, overlay: &mut OverlaySnapshot) {
        let origin = transform.to_viewport(self.origin);
        let points = (0..=32).map(|i| {
            let angle = (i as f32) * std::f32::consts::TAU / 32.;
            let (sin, cos) = angle.sin_cos();
            ViewportPoint {
                x: origin.x + cos * ROTATION_RING,
                y: origin.y + sin * ROTATION_RING,
            }
        });
        let mut previous = None;
        for point in points {
            if let Some(a) = previous {
                overlay.gizmo_lines.push((a, point));
            }
            previous = Some(point);
        }
    }

    pub(crate) fn overlay(
        &self,
        transform: ViewportTransform,
        selected: bool,
        hovered: bool,
    ) -> OverlayBone {
        OverlayBone {
            icon_angle: self.icon_angle,
            icon_size: self.display.icon_size,
            icon_order: self.icon_order,
            constrained: self.constrained,
            zoom: transform.scale,
            foreground: self.foreground,
            color: self.display.color,
            icon: self.display.icon.clone(),
            origin: transform.to_viewport(self.origin),
            tip: transform.to_viewport(self.tip),
            selected,
            hovered,
        }
    }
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
            PropertyScope::Object => "Setup pose".into(),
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
        if self
            .pose_drag
            .as_ref()
            .is_some_and(|drag| drag.owner.binding == frame.version.binding)
        {
            out.active_gesture = Some(CanvasGestureKind::Rotate);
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
                .map(|object| format!(" · {} · Rotation", document.object_index().name(object)))
                .unwrap_or_default();
            out.pose_label = Some(format!("{name} · Frame {:.3}{selection}", frame));
        }
        if self
            .pose_drag
            .as_ref()
            .is_some_and(|d| d.owner.binding == identity.binding)
        {
            out.active_gesture = Some(CanvasGestureKind::Rotate);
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
        let picked = || {
            let hit = session.modeling.tools.canvas_hit(document, frame, point)?;
            let HitTarget::Object(object) = hit else {
                return None;
            };
            let (bone, class, _, _) = scene.bone_hits(point, frame.transform, &states).next()?;
            (class == 1 && bone.object == object && selected(bone)).then_some(bone)
        };
        let Some(bone) = scene
            .skeleton
            .bones
            .iter()
            .find(|bone| selected(bone) && bone.ring_hit(frame.transform, point))
            .or_else(picked)
        else {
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
        let patch = PropertyPatch {
            scope,
            expected: [(ROTATION.key, PropertyValue::Float(bone.local.rotation))].into(),
            changes: [(ROTATION.key, PropertyValue::Float(bone.local.rotation))].into(),
        };
        document.validate_property_preview(&object, &patch)?;
        let rotation = RotationDrag::new(
            point,
            frame.transform,
            bone,
            &scene.skeleton,
            &document.model(),
        )?;
        self.start_pose_drag(
            binding,
            object,
            PoseRotation::Ready(rotation),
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
        let picked = geometry
            .skeleton
            .bones
            .iter()
            .find(|bone| {
                animation.pose_selection.as_ref() == Some(&bone.object)
                    && states.state(&bone.object).visible()
                    && bone.ring_hit(*transform, point)
            })
            .map(|bone| (bone, true))
            .or_else(|| {
                geometry
                    .skeleton
                    .hits(point, *transform, &states, |_| true, true)
                    .next()
                    .map(|(bone, class, _, _)| (bone, class == 1))
            });
        let Some((bone, rotate)) = picked else {
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .pose_selection = None;
            return Ok(Default::default());
        };
        let object = bone.object.clone();
        let channel = TimelineChannelId::Bone {
            bone_id: object.id.clone(),
            channel: BoneChannel::Rotation,
        };
        let projection = self.timeline_projection().unwrap();
        let view = self.timeline_view().unwrap();
        let key_target = pose_key_target(&projection, view, &channel, animation.edit_time);
        let selected = key_target.as_ref().ok().and_then(|(_, key)| key.clone());
        // An explicitly selected key at the current time retains Timeline's
        // unsnapped time. All other writes follow the frame grid.
        let time = if selected.is_some() {
            animation.edit_time
        } else {
            timeline_time(f64::from(animation.edit_time), projection.fps, view.snap)?
        };
        let rotation = rotate.then(|| {
            ensure!(
                !states.is_locked(&object),
                "{} is locked",
                document.object_index().name(&object)
            );
            let row = projection
                .channel(&channel)
                .ok_or_else(|| anyhow!("Missing rotation channel"))?;
            ensure!(
                row.editable,
                "{}: rotation channel is read-only",
                document.object_index().name(&object)
            );
            if time == shown_time {
                RotationDrag::new(
                    point,
                    *transform,
                    bone,
                    &geometry.skeleton,
                    &document.model(),
                )
                .map(PoseRotation::Ready)
            } else {
                Ok(PoseRotation::WaitingForFrame { press: point })
            }
        });
        let session = self.active_session_mut().unwrap();
        session.animation.playback.pose_selection = Some(object.clone());
        session.animation.playback.inspected = None;
        let timeline = session.animation.timeline.current_mut().unwrap();
        timeline.view.keys = selected.into_iter().collect();
        timeline.view.events.clear();
        timeline.reveal_channel(&channel);
        let Some(rotation) = rotation else {
            return Ok(Default::default());
        };
        let rotation = rotation?;
        let (track, key) = key_target?;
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
            rotation,
            PoseTarget::Animation {
                motion,
                time,
                channel,
                track,
                key,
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
        rotation: PoseRotation,
        target: PoseTarget,
    ) -> Result<ViewportInputUpdate> {
        ensure!(self.pose_drag.is_none(), "Finish the captured pose gesture");
        let owner = self.acquire_viewport_interaction(binding, ViewportInteractionKind::Pose)?;
        self.pose_drag = Some(PoseDrag {
            owner,
            version: self.document().unwrap().session.version(),
            preview_revision: self.document().unwrap().preview_revision(),
            object,
            rotation,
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
        if let PoseRotation::WaitingForFrame { press } = self.rotation {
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
            self.rotation = PoseRotation::Ready(RotationDrag::new(
                press,
                *transform,
                bone,
                &geometry.skeleton,
                &editor.document().unwrap().model(),
            )?);
        }
        let PoseRotation::Ready(rotation) = &mut self.rotation else {
            unreachable!("A displayed write frame initializes rotation");
        };
        let value = rotation.value(point)?;
        if value == rotation.start_value {
            return Ok(self.cancel(editor));
        }
        match &mut self.target {
            PoseTarget::Modeling { patch, draft } => {
                patch
                    .changes
                    .insert(ROTATION.key, PropertyValue::Float(value));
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
            PoseTarget::Animation {
                channel,
                track,
                key,
                draft,
                ..
            } => {
                let document = self.owner.binding.document;
                if draft.is_none() {
                    *draft = Some(editor.begin_timeline_edit(document, "Pose bone")?);
                }
                let id = draft.unwrap();
                editor.update_timeline_edit(
                    document,
                    id,
                    TimelineCommand::WriteValue {
                        channel: channel.clone(),
                        track_id: track.clone(),
                        selected_key: key.clone(),
                        value,
                    },
                )?;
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

fn pose_key_target(
    projection: &TimelineProjection,
    view: &TimelineViewState,
    channel: &TimelineChannelId,
    local_time: f32,
) -> Result<(Option<String>, Option<TimelineKeyRef>)> {
    let track = projection
        .channel(channel)
        .and_then(|c| c.tracks.first())
        .cloned();
    let selected = track
        .as_ref()
        .and_then(|track| {
            view.keys.iter().find(|key| {
                key.track_id == *track
                    && projection
                        .key(key)
                        .is_some_and(|k| k.time == f64::from(local_time))
            })
        })
        .cloned();
    let write_time = if selected.is_some() {
        local_time
    } else {
        timeline_time(f64::from(local_time), projection.fps, view.snap)?
    };
    if let Some(track) = track.as_ref() {
        ensure!(
            selected.is_some()
                || projection.tracks[track]
                    .keys
                    .iter()
                    .filter(|key| key.time == f64::from(write_time))
                    .take(2)
                    .count()
                    < 2,
            "Select a specific key at this time in the Timeline"
        );
    }
    Ok((track, selected))
}
