use super::*;
use zipzi_core::document::MotionClip;
impl Commands<'_> {
    pub fn create_motion(&mut self, clip: MotionClip) -> Result<(), Status> {
        self.run(|this| this.builder.create_authored_motion(clip))
    }
    pub fn replace_motion(&mut self, clip: MotionClip) -> Result<(), Status> {
        self.run(|this| this.builder.replace_authored_motion(clip))
    }
    pub fn edit_motion(&mut self, edit: MotionEdit) -> Result<(), Status> {
        self.run(|this| this.builder.edit_motion(edit))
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
        if intents
            .iter()
            .all(|intent| matches!(intent, crate::MotionCurveEdit::WriteBoneKey { .. }))
        {
            return self.run(|this| {
                let document = &*this.builder;
                let original = document
                    .motion(id)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
                let mut workspace = crate::motion_curve::CurveWorkspace::new(document, original)?;
                for intent in intents {
                    let crate::MotionCurveEdit::WriteBoneKey {
                        bone,
                        channel,
                        track_id,
                        key_id,
                        time,
                        value,
                    } = intent
                    else {
                        unreachable!()
                    };
                    workspace.write_bone_key_unchecked(
                        document, &bone, channel, &track_id, &key_id, time, value,
                    )?;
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
                E::MoveKeys(moves) => workspace.move_keys(document, &moves)?,
                E::PasteKeys {
                    track,
                    target,
                    time_offset,
                    keys,
                } => workspace.paste_keys(document, track, target, time_offset, keys)?,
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
                E::WriteMeshDeformKey {
                    mesh,
                    vertex_id,
                    track_id,
                    key_id,
                    time,
                    offset,
                } => workspace.write_mesh_deform_key(
                    document, &mesh, vertex_id, None, &track_id, &key_id, time, offset,
                )?,
                E::WriteMeshInfluenceDeformKey {
                    mesh,
                    vertex_id,
                    influence_id,
                    track_id,
                    key_id,
                    time,
                    offset,
                } => workspace.write_mesh_deform_key(
                    document,
                    &mesh,
                    vertex_id,
                    Some(influence_id),
                    &track_id,
                    &key_id,
                    time,
                    offset,
                )?,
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
