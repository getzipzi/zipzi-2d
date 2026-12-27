use super::*;
use zipzi_animation::{CompiledCurve, MotionEditingPreview};
use zipzi_contract::kernel_commands::{BonePoseMode, BonePoseSpace, BonePoseTarget};
use zipzi_core::{
    evaluation::{sample_bone_base, MeshParentSpace},
    skeleton::{
        Bone, BoneChannel, BoneLocal, BoneRotationBasis, BoneTree, BoneWorld, Channel,
        GeometryNode, Inherit,
    },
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
                    locals[i] = FkFrame {
                        tree,
                        i,
                        worlds: &worlds,
                        warp: None,
                    }
                    .solve(target, bone, base[i], locals[i], time, &mut edits)?;
                }
                worlds[i] = tree.world_for_local(i, locals[i], &worlds);
            }
            this.edit_motion_curves(clip_id, edits)?;
            if selected
                .keys()
                .all(|&id| tree.geometry().early_index(indices[id]).is_some())
            {
                return Ok(());
            }
            // A Warp can also be skinned to early bones. Sample the authored
            // candidate after the early writes, then after each changed
            // ancestor. Siblings share a single solve and a single curve batch.
            let graph = tree.geometry();
            let mut depth = HashMap::new();
            let mut batches = Vec::<Vec<usize>>::new();
            for &node in graph.order() {
                let mut level = graph.parent(node).map_or(0, |p| depth[&p]);
                if let GeometryNode::Bone(i) = node {
                    if graph.early_index(i).is_none() && selected.contains_key(bones[i].id.as_str())
                    {
                        if level == batches.len() {
                            batches.push(Vec::new());
                        }
                        batches[level].push(i);
                        level += 1;
                    }
                }
                depth.insert(node, level);
            }
            let mut expected = Vec::new();
            for batch in batches {
                control.check()?;
                let candidate = this.read_document()?;
                let (frame, pose) = pose_at(&candidate, clip_id, time)?;
                let mut spaces = HashMap::new();
                let mut edits = Vec::new();
                for i in batch {
                    control.check()?;
                    let bone = &bones[i];
                    let warp = if let Some(zipzi_core::SpaceParentId::Warp(id)) = &bone.parent_id {
                        if !spaces.contains_key(id) {
                            let deformer = frame
                                .deformers
                                .iter()
                                .find(|t| t.id == *id)
                                .ok_or_else(|| Status::error("MISSING_TRANSFORM", id))?;
                            let space = MeshParentSpace::from_warp(
                                &candidate.transform(id).unwrap().warp,
                                deformer,
                            )?;
                            spaces.insert(id, space);
                        }
                        spaces.get(id)
                    } else {
                        None
                    };
                    let parent = FkFrame {
                        tree,
                        i,
                        worlds: &pose.worlds,
                        warp,
                    };
                    // Account for any additive contribution that is already in
                    // the presented pose but does not belong to the edited clip.
                    let original = pose.locals[i];
                    let neutral = BoneLocal {
                        x: original.x - (locals[i].x - base[i].x),
                        y: original.y - (locals[i].y - base[i].y),
                        rotation: original.rotation - (locals[i].rotation - base[i].rotation),
                        ..base[i]
                    };
                    let next = parent.solve(
                        selected[bone.id.as_str()],
                        bone,
                        neutral,
                        original,
                        time,
                        &mut edits,
                    )?;
                    expected.push((i, parent.frame(bone, next)?.0));
                }
                this.edit_motion_curves(clip_id, edits)?;
            }
            // A linked call or a clamp can supersede a direct write. Commit
            // none of the batch unless all requested targets reproduce.
            let candidate = this.read_document()?;
            let (_, pose) = pose_at(&candidate, clip_id, time)?;
            for (i, world) in expected {
                control.check()?;
                if !pose.worlds[i].matches_authoring_pose(world) {
                    return Err(Status::error("BONE_POSE_NOT_PRESERVED", &bones[i].id));
                }
            }
            Ok(())
        })
    }
}

fn pose_at(
    doc: &zipzi_core::state::DocumentState,
    clip: &str,
    time: f32,
) -> Result<
    (
        zipzi_core::DrawableFrame,
        zipzi_core::evaluation::EvaluatedRigPose,
    ),
    Status,
> {
    let mut preview = MotionEditingPreview::new(doc);
    preview
        .sample(Some(clip), time)
        .map_err(|e| Status::error("ANIMATION_SAMPLE", e.to_string()))?;
    let mut pose = Default::default();
    let frame = preview
        .evaluate_observation(Some(&mut pose), None)
        .map_err(|e| Status::error("ANIMATION_SAMPLE", e.to_string()))?;
    Ok((frame, pose))
}

struct FkFrame<'a> {
    tree: &'a BoneTree,
    i: usize,
    worlds: &'a [BoneWorld],
    warp: Option<&'a MeshParentSpace>,
}
impl FkFrame<'_> {
    fn frame(
        &self,
        bone: &Bone,
        pose: BoneLocal,
    ) -> Result<(BoneWorld, Option<BoneWorld>), Status> {
        if let Some(warp) = self.warp {
            return warp.bone_frame(bone, pose);
        }
        Ok((
            self.tree.world_for_local(self.i, pose, self.worlds),
            self.tree.parent(self.i).map(|i| self.worlds[i]),
        ))
    }
    fn solve(
        &self,
        target: &BonePoseTarget,
        bone: &Bone,
        base: BoneLocal,
        original: BoneLocal,
        time: f32,
        edits: &mut Vec<crate::MotionCurveEdit>,
    ) -> Result<BoneLocal, Status> {
        let (current, parent) = self.frame(bone, original)?;
        let axes = match target.space {
            BonePoseSpace::World => MODEL,
            BonePoseSpace::Parent => parent.unwrap_or(MODEL),
            BonePoseSpace::Local if target.mode == BonePoseMode::Offset => current,
            BonePoseSpace::Local => self.frame(bone, base)?.0,
        };
        let mut pose = original;
        let mut write = |channel: BoneChannel, value: f32| -> Result<(), Status> {
            if !value.is_finite() {
                return Err(Status::error("INVALID_BONE_POSE", &bone.id));
            }
            edits.push(crate::MotionCurveEdit::WriteBoneKey {
                bone: bone.id.clone(),
                channel,
                track_id: uuid::Uuid::new_v4().to_string(),
                key_id: uuid::Uuid::new_v4().to_string(),
                time,
                value: Some(value),
            });
            Ok(())
        };
        if target.x.is_some() || target.y.is_some() {
            let [x, y] = position(
                target,
                parent,
                current,
                axes,
                [original.x, original.y],
                self.warp,
            )?;
            if target.x.is_some() || target.space != BonePoseSpace::Parent {
                let dx = (x - base.x) as f32;
                write(BoneChannel::X, dx)?;
                pose.x = base.x + f64::from(dx);
            }
            if target.y.is_some() || target.space != BonePoseSpace::Parent {
                let dy = (y - base.y) as f32;
                write(BoneChannel::Y, dy)?;
                pose.y = base.y + f64::from(dy);
            }
        }
        if let Some(degrees) = target.rotation {
            // A moved pivot samples the new tangent before solving the angle.
            let (displayed, at) = self.frame(bone, pose)?;
            let axes = if target.space == BonePoseSpace::Parent {
                at.unwrap_or(MODEL)
            } else {
                axes
            };
            let angle = rotation(target, degrees, pose, bone.inherit, at, displayed, axes)?;
            let delta = (angle - f64::from(base.rotation)) as f32;
            write(BoneChannel::Rotation, delta)?;
            pose.rotation = base.rotation + delta;
        }
        Ok(pose)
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
    warp: Option<&MeshParentSpace>,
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
    if let Some(warp) = warp {
        return warp.local_pivot(point, local);
    }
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
