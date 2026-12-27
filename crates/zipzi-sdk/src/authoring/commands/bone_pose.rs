use super::*;
use zipzi_animation::{CompiledCurve, MotionEditingPreview};
use zipzi_contract::kernel_commands::{BonePoseMode, BonePoseSpace, BonePoseTarget};
use zipzi_core::{
    evaluation::sample_bone_base,
    skeleton::{BoneChannel, BoneLocal, BoneRotationBasis, BoneWorld, Channel, Inherit},
};

const MODEL: BoneWorld = BoneWorld {
    origin: [0., 0.],
    x_axis: [1., 0.],
    y_axis: [0., 1.],
    direction_scale: None,
};

impl Commands<'_> {
    /// Solve parent-first FK and publish the requested native channels in one curve edit.
    pub fn write_bone_pose(
        &mut self,
        clip_id: &str,
        frame: f32,
        targets: Vec<BonePoseTarget>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            let doc = this.read_document()?;
            let clip = doc
                .motion(clip_id)
                .ok_or_else(|| Status::error("MISSING_MOTION", clip_id))?;
            let time = crate::motion_curve::frame_to_key_time(clip, frame)?;
            if targets.is_empty() {
                return Err(Status::error(
                    "EMPTY_BONE_POSE",
                    "Select at least one FK target",
                ));
            }
            let mut selected = HashMap::new();
            for target in &targets {
                if doc.bone(&target.bone).is_none() {
                    return Err(Status::error("MISSING_BONE", &target.bone));
                }
                this.unlocked(&target.bone)?;
                if target.x.is_none() && target.y.is_none() && target.rotation.is_none() {
                    return Err(Status::error("EMPTY_BONE_POSE", &target.bone));
                }
                if selected.insert(target.bone.as_str(), target).is_some() {
                    return Err(Status::error("DUPLICATE_BONE", &target.bone));
                }
            }
            let parameters = MotionEditingPreview::sample_parameters(&doc, clip, time)
                .map_err(|e| Status::error("ANIMATION_SAMPLE", e.to_string()))?;
            let base = sample_bone_base(&doc, |id| parameters.get(id).copied())?;
            let bones = &doc.rig().expect("validated targets").bones;
            let indices: HashMap<_, _> = bones
                .iter()
                .enumerate()
                .map(|(i, bone)| (bone.id.as_str(), i))
                .collect();
            let tree = doc
                .prepared_rig()
                .map_err(Clone::clone)?
                .expect("validated targets")
                .bone_tree();
            for id in selected.keys() {
                tree.geometry().require_early("FK pose", id)?;
            }
            let mut locals = base.clone();
            if let Some(motion) = &clip.skeletal {
                for track in &motion.channels.scalars {
                    if let Channel::Bone(channel) = track.channel {
                        if let Some(value) =
                            CompiledCurve::from_channel(track).sample(time, clip.restricted_beziers)
                        {
                            channel.apply(&mut locals[indices[track.target.as_str()]], value);
                        }
                    }
                }
            }
            let mut worlds = vec![MODEL; bones.len()];
            let mut edits = Vec::new();
            for &i in tree.preorder() {
                control.check()?;
                let bone = &bones[i];
                if let Some(target) = selected.get(bone.id.as_str()) {
                    let parent = bone.parent_bone().map(|p| worlds[indices[p]]);
                    let original = locals[i];
                    let current = tree.world_for_local(i, original, &worlds);
                    let axes = match target.space {
                        BonePoseSpace::World => MODEL,
                        BonePoseSpace::Parent => parent.unwrap_or(MODEL),
                        BonePoseSpace::Local if target.mode == BonePoseMode::Offset => current,
                        BonePoseSpace::Local => tree.world_for_local(i, base[i], &worlds),
                    };
                    let mut key = |channel: BoneChannel, value: f32| -> Result<(), Status> {
                        let baseline = channel.value(base[i]);
                        let contribution = channel
                            .contribution(baseline, value)
                            .ok_or_else(|| Status::error("INVALID_BONE_POSE", &bone.id))?;
                        channel.set(&mut locals[i], channel.compose(baseline, contribution));
                        edits.push(crate::MotionCurveEdit::WriteBoneKey {
                            bone: bone.id.clone(),
                            channel,
                            track_id: uuid::Uuid::new_v4().to_string(),
                            key_id: uuid::Uuid::new_v4().to_string(),
                            time,
                            value: Some(contribution),
                        });
                        Ok(())
                    };
                    if target.x.is_some() || target.y.is_some() {
                        let [x, y] = position(
                            target,
                            parent,
                            current,
                            axes,
                            [f64::from(original.x), f64::from(original.y)],
                        )?;
                        if target.x.is_some() || target.space != BonePoseSpace::Parent {
                            key(BoneChannel::X, x as f32)?;
                        }
                        if target.y.is_some() || target.space != BonePoseSpace::Parent {
                            key(BoneChannel::Y, y as f32)?;
                        }
                    }
                    if let Some(degrees) = target.rotation {
                        let angle = rotation(
                            target,
                            degrees,
                            original,
                            bone.inherit,
                            parent,
                            current,
                            axes,
                        )?;
                        key(BoneChannel::Rotation, angle as f32)?;
                    }
                }
                worlds[i] = tree.world_for_local(i, locals[i], &worlds);
            }
            this.edit_motion_curves(clip_id, edits)
        })
    }
}

fn singular(target: &BonePoseTarget) -> Status {
    Status::error("SINGULAR_BONE_SPACE", &target.bone)
}

fn position(
    target: &BonePoseTarget,
    parent: Option<BoneWorld>,
    current: BoneWorld,
    axes: BoneWorld,
    local: [f64; 2],
) -> Result<[f64; 2], Status> {
    let components = |[x, y]: [f64; 2]| match target.mode {
        BonePoseMode::Set => [target.x.unwrap_or(x), target.y.unwrap_or(y)],
        BonePoseMode::Offset => [x + target.x.unwrap_or(0.), y + target.y.unwrap_or(0.)],
    };
    if target.space == BonePoseSpace::Parent {
        return Ok(components(local));
    }
    let origin = axes
        .authoring_point(current.origin)
        .ok_or_else(|| singular(target))?;
    let point = axes.point(components(origin));
    parent
        .unwrap_or(MODEL)
        .authoring_point(point)
        .ok_or_else(|| singular(target))
}

fn rotation(
    target: &BonePoseTarget,
    degrees: f64,
    local: BoneLocal,
    inherit: Inherit,
    parent: Option<BoneWorld>,
    current: BoneWorld,
    axes: BoneWorld,
) -> Result<f64, Status> {
    let basis =
        BoneRotationBasis::new(local, parent, inherit, current).ok_or_else(|| singular(target))?;
    let start = basis
        .angle(current.x_axis)
        .ok_or_else(|| singular(target))?;
    let mut angle = degrees.to_radians();
    if target.mode == BonePoseMode::Offset {
        let linear = BoneWorld {
            origin: [0., 0.],
            ..axes
        };
        let [x, y] = linear
            .authoring_point(current.x_axis)
            .ok_or_else(|| singular(target))?;
        angle += y.atan2(x);
    }
    let (sin, cos) = angle.sin_cos();
    let end = basis
        .angle(axes.vector([cos, sin]))
        .ok_or_else(|| singular(target))?;
    let delta = (end - start + 180.).rem_euclid(360.) - 180.;
    Ok(f64::from(local.rotation) + delta)
}
