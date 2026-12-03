//! Motion writes use the displayed skeleton and the snapped editing frame.
use super::*;

impl Editor {
    pub(super) fn animation_bone_at<'a>(
        &self,
        frame: &'a CanvasFrame,
        point: ViewportPoint,
    ) -> Option<(&'a CanvasBone, BoneHandle)> {
        let states = self.document()?.object_state_index();
        let selection = self.workspace_selection();
        let scene = &frame.geometry;
        if let Some(bone) = scene.skeleton.bones.iter().find(|bone| {
            selection.last() == Some(&bone.object) && states.state(&bone.object).visible()
        }) && let Some(handle) = bone.transform_hit(frame.transform, point)
        {
            return Some((bone, handle));
        }
        let visibility = self.animation_visibility(frame.version.binding);
        let (bone, class, _, _) = scene
            .bone_hits(point, frame.transform, &states, selection, visibility)
            .next()?;
        let hit = scene.hit_with_state(
            point,
            frame.transform,
            selection,
            ToolId::Select,
            visibility,
            &states,
            None,
        )?;
        (hit.object() == &bone.object).then_some((bone, hit_test::bone_surface_handle(class)))
    }
    pub(crate) fn begin_animation_bone(
        &mut self,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Result<Option<ViewportInputUpdate>> {
        let binding = frame.version.binding;
        if !self.motion_head_editable() {
            return Ok(None);
        }
        let Some((bone, handle)) = self.animation_bone_at(frame, point) else {
            return Ok(None);
        };
        let (geometry, transform) = self
            .current_pose_geometry(binding)
            .ok_or_else(|| anyhow!("Wait for the current motion frame"))?;
        let animation = self.animation().unwrap();
        let motion = animation.motion.as_ref().unwrap().clip_id.clone();
        let shown_time = animation.edit_time;
        let object = bone.object.clone();
        let prepared = (|| {
            let document = self.document().unwrap();
            bone.handle_access(&geometry.skeleton, document)(handle)?;
            let (keys, time) = self.bone_write_target(&object, handle, shown_time)?;
            let drag = if time == shown_time {
                Some(BoneDrag::new(
                    handle,
                    point,
                    *transform,
                    bone,
                    &geometry.skeleton,
                    &geometry.model,
                )?)
            } else {
                None
            };
            Ok::<_, anyhow::Error>((keys, time, drag))
        })();
        let newly_selected = self.workspace_selection() != std::slice::from_ref(&object);
        self.select_workspace_objects(binding.document, vec![object.clone()])?;
        if newly_selected && prepared.is_err() {
            return Ok(Some(Default::default()));
        }
        let (keys, time, drag) = prepared?;
        if shown_time != time {
            self.seek_timeline(binding.document, time)?;
        }
        self.start_pose_drag(
            binding,
            object,
            point,
            handle,
            drag,
            PoseTarget::Animation {
                motion,
                time,
                keys,
                draft: None,
            },
        )
        .map(Some)
    }

    pub(super) fn bone_write_target(
        &self,
        object: &ObjectRef,
        handle: BoneHandle,
        shown_time: f32,
    ) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
        let projection = self
            .timeline_projection()
            .ok_or_else(|| anyhow!("Select a motion to pose"))?;
        let view = self
            .timeline_view()
            .ok_or_else(|| anyhow!("Select a motion to pose"))?;
        let channels = pose_channels(object, handle);
        let (keys, time) = pose_write_time(&projection, view, &channels, shown_time)?;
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

    pub fn hover_animation_bone(
        &mut self,
        binding: ViewportBinding,
        point: Option<ViewportPoint>,
    ) -> bool {
        if binding.kind != ViewportKind::Animation || !self.viewport_binding_valid(binding) {
            return false;
        }
        let hit = point.and_then(|point| {
            if !self.motion_head_editable() || self.viewport_interaction_active() {
                return None;
            }
            self.current_pose_geometry(binding)?;
            let id = self.viewport_presentation(binding.viewport)?.animation?;
            let frame = self.animation_object_frame(id)?;
            let (bone, handle) = self.animation_bone_at(&frame, point)?;
            let hint = (self.workspace_selection().last() == Some(&bone.object))
                .then(|| (handle, handle.cursor_angle(bone, frame.transform, point)));
            Some((id, bone.object.clone(), hint))
        });
        let viewport = self.viewport_presentation_mut(binding.viewport).unwrap();
        if viewport.animation_bone_hover == hit {
            return false;
        }
        viewport.animation_bone_hover = hit;
        true
    }
}

fn pose_channels(object: &ObjectRef, handle: BoneHandle) -> Vec<TimelineChannelId> {
    handle
        .channels()
        .iter()
        .map(|channel| TimelineChannelId::Bone {
            bone_id: object.id.clone(),
            channel: *channel,
        })
        .collect()
}

fn pose_write_time(
    projection: &TimelineProjection,
    view: &TimelineViewState,
    channels: &[TimelineChannelId],
    shown_time: f32,
) -> Result<([Option<TimelineKeyRef>; 2], f32)> {
    let keys: [Option<TimelineKeyRef>; 2] = std::array::from_fn(|i| {
        channels
            .get(i)
            .and_then(|c| selected_pose_key(projection, view, c, shown_time))
    });
    let time = timeline_time(
        f64::from(shown_time),
        projection.fps,
        view.snap && keys.iter().all(Option::is_none),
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
        .ok_or_else(|| anyhow!("Missing bone channel"))?;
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
