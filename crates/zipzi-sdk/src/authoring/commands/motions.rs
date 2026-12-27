use super::*;
use zipzi_core::document::MotionClipView;
impl Commands<'_> {
    pub fn create_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.run(|this| {
            crate::motion_curve::check_track_content(this.builder, &clip)?;
            this.builder.create_authored_motion(clip)
        })
    }
    pub fn replace_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.run(|this| {
            crate::motion_curve::check_track_content(this.builder, &clip)?;
            this.builder.replace_authored_motion(clip)
        })
    }
    pub fn edit_motion(&mut self, edit: MotionEdit) -> Result<(), Status> {
        self.run(|this| this.builder.edit_motion(edit))
    }
}

struct MeshKeyWrite<'a> {
    mesh: &'a str,
    track: &'a str,
    key: &'a str,
    time: f32,
    change: (zipzi_core::VertexId, Option<u32>, zipzi_core::Vec2),
}

impl<'a> MeshKeyWrite<'a> {
    fn from_edit(edit: &'a crate::MotionCurveEdit) -> Option<Self> {
        use crate::MotionCurveEdit::*;
        let (mesh, track, key, time, vertex, influence, offset) = match edit {
            WriteMeshDeformKey {
                mesh,
                track_id,
                key_id,
                time,
                vertex_id,
                offset,
            } => (mesh, track_id, key_id, time, vertex_id, None, offset),
            WriteMeshInfluenceDeformKey {
                mesh,
                track_id,
                key_id,
                time,
                vertex_id,
                influence_id,
                offset,
            } => (
                mesh,
                track_id,
                key_id,
                time,
                vertex_id,
                Some(*influence_id),
                offset,
            ),
            _ => return None,
        };
        Some(Self {
            mesh,
            track,
            key,
            time: *time,
            change: (*vertex, influence, *offset),
        })
    }
}

impl Commands<'_> {
    /// Apply a batch of curve edits to one clip in a single workspace pass so
    /// multi-channel operations (such as 2D bone translation) detach and
    /// validate the skeletal clip once.
    pub fn edit_motion_curves(
        &mut self,
        id: &str,
        intents: Vec<crate::MotionCurveEdit>,
    ) -> Result<(), Status> {
        if intents.is_empty() {
            return Ok(());
        }
        let mesh_batch = MeshKeyWrite::from_edit(&intents[0]).and_then(|first| {
            // Canvas selection order can interleave meshes. Group independent
            // tracks at one frame, keeping the first IDs and last write per point.
            let mut groups = std::collections::BTreeMap::new();
            for edit in &intents {
                let write = MeshKeyWrite::from_edit(edit)?;
                if write.time != first.time {
                    return None;
                }
                let change = write.change;
                let (_, changes) = groups
                    .entry(write.mesh)
                    .or_insert_with(|| (write, Vec::new()));
                changes.push(change);
            }
            Some(groups)
        });
        if let Some(groups) = mesh_batch {
            return self.run(|this| {
                let document = &*this.builder;
                let original = document
                    .motion(id)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
                let mut workspace = crate::motion_curve::CurveWorkspace::new(document, original)?;
                for (first, changes) in groups.into_values() {
                    workspace.write_mesh_deform_key_unchecked(
                        document,
                        first.mesh,
                        first.track,
                        first.key,
                        first.time,
                        &changes,
                    )?;
                }
                workspace.validate_clip(document)?;
                this.builder.replace_authored_motion(workspace.into_clip())
            });
        }
        self.edit_motion_group(id, intents, || Ok(()))
    }

    /// Graph edits and edits that depend on intermediate document state
    /// must run outside a numeric candidate.
    pub fn can_group_curve(edit: &crate::MotionCurveEdit) -> bool {
        use crate::MotionCurveEdit as E;
        matches!(
            edit,
            E::WriteBoneKey { .. }
                | E::WriteSlotColorKey { .. }
                | E::WriteConstraintKey { .. }
                | E::InsertKey { .. }
                | E::BezierHandle { .. }
                | E::Interpolation { .. }
                | E::EasingPreset { .. }
                | E::FrameStep { .. }
        )
    }

    pub fn edit_motion_curve(
        &mut self,
        id: &str,
        intent: crate::MotionCurveEdit,
    ) -> Result<(), Status> {
        self.edit_motion_group(id, vec![intent], || Ok(()))
    }

    /// Locks and linked readers can make an intermediate result observable.
    /// Potential identity collisions also need validation at their own step.
    fn requires_curve_barriers(
        &mut self,
        id: &str,
        edits: &[crate::MotionCurveEdit],
    ) -> Result<bool, Status> {
        use crate::MotionCurveEdit as E;
        use zipzi_core::skeleton::Channel;
        if !edits.iter().all(Self::can_group_curve)
            || !self.builder.shared_motion_tracks(id)?.is_empty()
        {
            return Ok(true);
        }
        let Some(clip) = self.builder.motion(id) else {
            return Ok(true);
        };
        let editor = self.builder.editor_state();
        if editor.get(id).locked
            || (!editor.objects.is_empty()
                && (clip.child_ids().any(|child| editor.get(child).locked)
                    || clip.grouped_tracks().any(|track| {
                        zipzi_core::document::motion_target_lock(editor, track).is_some()
                    })))
        {
            return Ok(true);
        }
        // Reflection accepts stepped intervals only. A later interpolation
        // can erase an invalid intermediate curve before final validation.
        let reflections: HashSet<_> = clip
            .skeletal
            .iter()
            .flat_map(|s| &s.channels.scalars)
            .filter(|t| matches!(t.channel,Channel::Bone(channel) if channel.discrete()))
            .map(|t| t.id.as_str())
            .collect();
        let mut added = HashSet::new();
        let mut tracks = HashMap::new();
        for edit in edits {
            let (key, write) = match edit {
                E::Interpolation { keys, .. } | E::EasingPreset { keys, .. }
                    if !reflections.is_empty()
                        && keys
                            .iter()
                            .any(|k| reflections.contains(k.track_id.as_str())) =>
                {
                    return Ok(true);
                }
                E::InsertKey { id, .. } => (id, None),
                E::WriteBoneKey {
                    track_id,
                    key_id,
                    bone,
                    channel,
                    ..
                } => (key_id, Some((track_id, (bone, Channel::Bone(*channel))))),
                E::WriteConstraintKey {
                    track_id,
                    key_id,
                    constraint,
                    channel,
                    ..
                } => (
                    key_id,
                    Some((track_id, (constraint, Channel::Constraint(*channel)))),
                ),
                E::WriteSlotColorKey {
                    track_id,
                    key_id,
                    slot,
                    channel,
                    ..
                } => (key_id, Some((track_id, (slot, channel.into_channel())))),
                _ => continue,
            };
            if let Some((id, binding)) = write {
                match tracks.insert(id, binding) {
                    Some(previous) if previous != binding => return Ok(true),
                    None if uuid::Uuid::parse_str(id).is_err() || added.contains(id) => {
                        return Ok(true)
                    }
                    _ => {}
                }
            }
            if !added.insert(key) || tracks.contains_key(key) || uuid::Uuid::parse_str(key).is_err()
            {
                return Ok(true);
            }
        }
        if !added.is_empty() {
            let occupied = self.builder.identity_lookup();
            if added.into_iter().any(|key| occupied(key)) {
                return Ok(true);
            }
            // Repeated writes to the same channel can reuse its existing track
            // ID. Any other occupied ID must fail at the command that used it.
            if !tracks.is_empty() {
                for t in clip.skeletal.iter().flat_map(|s| &s.channels.scalars) {
                    if tracks.get(&t.id) == Some(&(&t.target, t.channel)) {
                        tracks.remove(&t.id);
                    }
                }
                if tracks.keys().any(|id| occupied(id)) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn edit_motion_group(
        &mut self,
        id: &str,
        intents: Vec<crate::MotionCurveEdit>,
        mut check: impl FnMut() -> Result<(), Status>,
    ) -> Result<(), Status> {
        use crate::{motion_curve::CurveWorkspace, MotionCurveEdit as E};
        if intents.is_empty() {
            return Ok(());
        }
        if intents.len() > 1
            && self.track_failure(|this| this.requires_curve_barriers(id, &intents))?
        {
            for intent in intents {
                check()?;
                self.edit_motion_curve(id, intent)?;
            }
            return Ok(());
        }
        self.run(|this| {
            let document = &*this.builder;
            let original = document
                .motion(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
            let mut workspace = CurveWorkspace::new(document, original)?;
            workspace.begin_batch();
            for intent in intents {
                check()?;
                match intent {
                    E::Share {
                        track,
                        source_track,
                    } => {
                        return this
                            .builder
                            .link_motion_curve(id, &track, Some(&source_track))
                    }
                    E::MakeIndependent { track } => {
                        return this.builder.link_motion_curve(id, &track, None)
                    }
                    E::MoveKeys(moves) => workspace.move_keys(document, &moves)?,
                    E::PasteKeys {
                        track,
                        target,
                        time_offset,
                        keys,
                    } => workspace.paste_keys(document, track, target, time_offset, keys)?,
                    E::WriteWarpKey {
                        deformer,
                        track_id,
                        key_id,
                        time,
                        offsets,
                        bezier,
                    } => workspace.write_warp_key(
                        document, deformer, track_id, key_id, time, offsets, bezier,
                    )?,
                    E::InsertKey {
                        track,
                        id,
                        time,
                        value,
                    } => workspace.insert_key(document, &track, &id, time, value)?,
                    E::WriteBoneKey {
                        bone,
                        channel,
                        track_id,
                        key_id,
                        time,
                        value,
                    } => workspace.write_bone_key(
                        document, &bone, channel, &track_id, &key_id, time, value,
                    )?,
                    E::WriteConstraintKey {
                        constraint,
                        channel,
                        track_id,
                        key_id,
                        time,
                        value,
                    } => workspace.write_constraint_key(
                        document,
                        &constraint,
                        channel,
                        &track_id,
                        &key_id,
                        time,
                        value,
                    )?,
                    E::InsertPhysicsReset {
                        constraint,
                        track_id,
                        key_id,
                        time,
                    } => workspace.insert_physics_reset(
                        document,
                        &constraint,
                        &track_id,
                        &key_id,
                        time,
                    )?,
                    E::WriteDrawOrder {
                        member,
                        time,
                        value,
                    } => workspace.write_draw_order(document, &member, time, value)?,
                    E::WriteSlotAttachment {
                        slot,
                        placeholder_id,
                        time,
                        track_id,
                        key_id,
                    } => workspace.write_slot_attachment(
                        document,
                        slot,
                        placeholder_id,
                        time,
                        track_id,
                        key_id,
                    )?,
                    E::WriteSlotColorKey {
                        slot,
                        channel,
                        track_id,
                        key_id,
                        time,
                        value,
                    } => workspace.write_slot_color_key(
                        document, &slot, channel, &track_id, &key_id, time, value,
                    )?,
                    ref edit @ (E::WriteMeshDeformKey { .. }
                    | E::WriteMeshInfluenceDeformKey { .. }) => {
                        let write = MeshKeyWrite::from_edit(edit).expect("mesh deform write");
                        workspace.write_mesh_deform_key_unchecked(
                            document,
                            write.mesh,
                            write.track,
                            write.key,
                            write.time,
                            &[write.change],
                        )?;
                    }
                    E::DeleteKeys(keys) => workspace.delete_keys(document, &keys)?,
                    E::Interpolation { keys, kind } => {
                        workspace.set_interpolation(document, &keys, kind)?
                    }
                    E::EasingPreset { keys, preset } => {
                        workspace.set_easing_preset(document, &keys, preset)?
                    }
                    E::FrameStep { keys, frame_step } => {
                        workspace.set_frame_step(document, &keys, frame_step)?
                    }
                    E::BezierHandle { end, handle, point } => {
                        workspace.set_handle(document, &end, handle, point)?
                    }
                    E::BezierHandleAligned { end, handle, point } => {
                        workspace.set_handle_aligned(document, &end, handle, point)?
                    }
                    E::TidyHandles { keys } => workspace.tidy_handles(document, &keys)?,
                    E::ScaleTime { duration } => workspace.scale_time(document, duration)?,
                    E::RetimeSelection {
                        keys,
                        events,
                        fixed_end,
                        moving_time,
                    } => workspace.retime_selection(
                        document,
                        &keys,
                        &events,
                        fixed_end,
                        moving_time,
                    )?,
                }
            }
            workspace.validate_clip(document)?;
            this.builder.replace_authored_motion(workspace.into_clip())
        })
    }
}
