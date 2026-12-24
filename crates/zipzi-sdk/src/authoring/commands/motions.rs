use super::*;
use zipzi_core::document::MotionClipView;
impl Commands<'_> {
    pub fn create_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.run(|this| {
            if clip
                .skeletal
                .as_ref()
                .is_some_and(|s| !s.channels.sequences.is_empty())
            {
                return Err(Status::error("READ_ONLY_SEQUENCE", &clip.id));
            }
            this.builder.create_authored_motion(clip)
        })
    }
    pub fn replace_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.run(|this| {
            let previous = this
                .builder
                .motion(&clip.id)
                .and_then(|old| old.skeletal.as_ref())
                .map(|s| &s.channels.sequences)
                .filter(|tracks| !tracks.is_empty());
            let next = clip
                .skeletal
                .as_ref()
                .map(|s| &s.channels.sequences)
                .filter(|tracks| !tracks.is_empty());
            if previous != next {
                return Err(Status::error("READ_ONLY_SEQUENCE", &clip.id));
            }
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
        use crate::MotionCurveEdit as E;
        // Keep ordinary curves on their own edit path. Only skeletal handles
        // can be updated in place without touching compiled curve metadata.
        let skeletal = self.builder.motion(id).and_then(|c| c.skeletal.as_ref());
        if intents.iter().all(|intent| match intent {
            E::WriteBoneKey { .. } => true,
            E::BezierHandle { end, .. } => {
                skeletal.is_some_and(|s| s.channels.scalars.iter().any(|t| t.id == end.track_id))
            }
            _ => false,
        }) {
            return self.run(|this| {
                let document = &*this.builder;
                let original = document
                    .motion(id)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
                let mut workspace = crate::motion_curve::CurveWorkspace::new(document, original)?;
                for intent in intents {
                    match intent {
                        E::WriteBoneKey {
                            bone,
                            channel,
                            track_id,
                            key_id,
                            time,
                            value,
                        } => workspace.write_bone_key_unchecked(
                            document, &bone, channel, &track_id, &key_id, time, value,
                        )?,
                        E::BezierHandle { end, handle, point } => {
                            workspace.set_bone_handle_unchecked(document, &end, handle, point)?
                        }
                        _ => unreachable!(),
                    }
                }
                workspace.validate_clip(document)?;
                this.builder.replace_authored_motion(workspace.into_clip())
            });
        }
        for intent in intents {
            self.edit_motion_curve(id, intent)?;
        }
        Ok(())
    }

    /// Apply one curve operation to a clip and install it through the same tracked
    /// Builder path as other motion writes. Any error aborts the enclosing Draft.
    pub fn edit_motion_curve(
        &mut self,
        id: &str,
        intent: crate::MotionCurveEdit,
    ) -> Result<(), Status> {
        use crate::{motion_curve::CurveWorkspace, MotionCurveEdit as E};
        self.run(|this| {
            let document = &*this.builder;
            let original = document
                .motion(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
            let mut workspace = CurveWorkspace::new(document, original)?;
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
                } => workspace
                    .write_warp_key(document, deformer, track_id, key_id, time, offsets, bezier)?,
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
                } => workspace
                    .write_bone_key(document, &bone, channel, &track_id, &key_id, time, value)?,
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
                ref
                edit @ (E::WriteMeshDeformKey { .. } | E::WriteMeshInfluenceDeformKey { .. }) => {
                    let write = MeshKeyWrite::from_edit(edit).expect("mesh deform write");
                    workspace.write_mesh_deform_key_unchecked(
                        document,
                        write.mesh,
                        write.track,
                        write.key,
                        write.time,
                        &[write.change],
                    )?;
                    workspace.validate_clip(document)?;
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
                } => {
                    workspace.retime_selection(document, &keys, &events, fixed_end, moving_time)?
                }
            }
            this.builder.replace_authored_motion(workspace.into_clip())
        })
    }
}
