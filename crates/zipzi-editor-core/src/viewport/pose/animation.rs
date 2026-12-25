//! Motion writes use the displayed skeleton and the snapped editing frame.
use super::*;
use zipzi_core::function::PropertyKey as StateProperty;

impl AnimationSession {
    pub(in crate::viewport) fn shows_pose_handles(&self) -> bool {
        !self.playing && !self.is_scrubbing() && !self.physics_preview.manual
    }
}
impl Editor {
    pub(in crate::viewport) fn animation_pose_edit_available(&self) -> bool {
        self.motion_target_writable()
            && self
                .animation()
                .is_some_and(|a| a.motion.is_some() && a.shows_pose_handles())
    }
    pub(in crate::viewport) fn begin_animation_bone(
        &mut self,
        frame: &CanvasFrame,
        point: ViewportPoint,
        bone: &CanvasBone,
        handle: BoneHandle,
    ) -> Result<ViewportInputUpdate> {
        let binding = frame.version.binding;
        let animation = self.animation().unwrap();
        let result = animation.preview_mode == AnimationPreviewMode::Result;
        self.current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let motion = animation.motion.as_ref().unwrap().clip_id.clone();
        let shown_time = animation.edit_time;
        let object = bone.object.clone();
        let prepared = (|| {
            let document = self.document().unwrap();
            bone.handle_access(&frame.geometry.skeleton, document)(handle)?;
            let (keys, time) = self.bone_write_target(&object, handle, shown_time)?;
            let drag = if !result && time == shown_time {
                Some(BoneDrag::new(
                    handle,
                    point,
                    frame.transform,
                    bone,
                    &frame.geometry.skeleton,
                    &document.model(),
                )?)
            } else {
                None
            };
            Ok::<_, anyhow::Error>((keys, time, drag))
        })();
        let newly_selected = self.workspace_selection().last() != Some(&object);
        let (selection, previous_selection) =
            bone_press_selection(self.workspace_selection(), &object);
        self.select_workspace_objects(binding.document, selection)?;
        if newly_selected && prepared.is_err() {
            return Ok(Default::default());
        }
        let (keys, time, drag) = prepared?;
        if !result && shown_time != time {
            self.seek_timeline(binding.document, time)?;
        }
        self.start_pose_drag(
            binding,
            object,
            point,
            PoseControl::Bone { handle, drag },
            PoseTarget::Animation {
                previous_selection,
                motion,
                time,
                deferred: result.then_some(DeferredPose {
                    mode: AnimationPreviewMode::Result,
                    local_time: shown_time,
                    transform: frame.transform,
                    joint: Some(frame.transform.to_viewport(bone.origin)),
                }),
                keys,
                draft: None,
            },
        )
    }

    pub(super) fn bone_write_target(
        &self,
        object: &ObjectRef,
        handle: BoneHandle,
        shown_time: f32,
    ) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
        self.pose_write_target(&pose_channels(object, handle), shown_time)
    }

    pub(in crate::viewport) fn mesh_write_target(
        &self,
        object: &ObjectRef,
        shown_time: f32,
    ) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
        self.pose_write_target(
            &[TimelineChannelId::Property(StateProperty::MeshGeometry {
                mesh: object.id.clone(),
            })],
            shown_time,
        )
    }

    fn pose_write_target(
        &self,
        channels: &[TimelineChannelId],
        shown_time: f32,
    ) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
        ensure!(self.motion_target_writable(), "Choose an editable motion");
        let projection = self
            .timeline_projection()
            .ok_or_else(|| anyhow!("Select a motion to pose"))?;
        let view = self
            .timeline_view()
            .ok_or_else(|| anyhow!("Select a motion to pose"))?;
        let (keys, time) = pose_write_time(&projection, view, channels, shown_time, false)?;
        ensure!(
            time == shown_time || f64::from(time) <= projection.duration,
            "Write frame is outside the motion"
        );
        for (channel, key) in channels.iter().zip(&keys) {
            validate_pose_channel(&projection, channel, key.as_ref(), time)?;
        }
        Ok((keys, time))
    }

    pub(super) fn current_pose_geometry(
        &self,
        binding: ViewportBinding,
    ) -> Option<&(std::sync::Arc<AnimationCanvasGeometry>, ViewportTransform)> {
        let view = self.viewport_presentation(binding.viewport)?;
        let id = view.animation?;
        let animation = self.animation()?;
        let frame_time = match animation.preview_mode {
            AnimationPreviewMode::Result => animation.time,
            AnimationPreviewMode::Editing => animation.edit_time,
        };
        (animation.candidate.is_none()
            && id.content.candidate.is_none()
            && id.content.time == frame_time
            && self.animation_content_valid(id.content)
            && self
                .viewport_state(binding.document, binding.viewport)?
                .revision
                == id.viewport_revision
            && self.viewport_metrics(binding.viewport) == Some(id.metrics))
        .then_some(())?;
        view.animation_geometry.as_ref()
    }
}

fn pose_channels(object: &ObjectRef, handle: BoneHandle) -> Vec<TimelineChannelId> {
    handle
        .channels()
        .iter()
        .map(|channel| {
            TimelineChannelId::Property(StateProperty::Bone {
                bone: object.id.clone(),
                channel: *channel,
            })
        })
        .collect()
}

fn pose_write_time(
    projection: &TimelineProjection,
    view: &TimelineViewState,
    channels: &[TimelineChannelId],
    shown_time: f32,
    snap: bool,
) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
    let keys: [Option<TimelineKeyRef>; 2] = std::array::from_fn(|i| {
        channels
            .get(i)
            .and_then(|c| selected_pose_key(projection, view, c, shown_time))
    });
    let time = timeline_time(
        f64::from(shown_time),
        projection.fps,
        snap && view.snap && keys.iter().all(Option::is_none),
    )?;
    Ok((keys, time))
}

fn selected_pose_key(
    projection: &TimelineProjection,
    view: &TimelineViewState,
    channel: &TimelineChannelId,
    time: f32,
) -> Option<TimelineKeyRef> {
    let channel = projection.channel(channel)?;
    let mut matching = view.keys.iter().filter(|key| {
        channel.tracks.contains(&key.track_id)
            && projection
                .key(key)
                .is_some_and(|k| k.time == f64::from(time))
    });
    let key = matching.next()?;
    matching.next().is_none().then(|| key.clone())
}

fn validate_pose_channel(
    projection: &TimelineProjection,
    channel: &TimelineChannelId,
    selected: Option<&TimelineKeyRef>,
    time: f32,
) -> Result<()> {
    let channel = projection
        .channel(channel)
        .ok_or_else(|| anyhow!("Missing pose channel"))?;
    ensure!(channel.editable, "{} is read-only", channel.name);
    if let Some(track) = channel.tracks.first() {
        let time = f64::from(time);
        let keys = projection.tracks[track].visible_keys(time, time);
        ensure!(
            selected.is_some() || keys.len() < 2,
            "Select a specific key at this time in the Timeline"
        );
        if let Some(key) = selected
            .and_then(|key| projection.key(key))
            .or_else(|| keys.first())
        {
            ensure!(key.time_editable, "{}: key is locked", channel.name);
        }
    }
    Ok(())
}
