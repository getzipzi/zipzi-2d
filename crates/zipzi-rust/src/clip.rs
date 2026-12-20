use super::{
    geometry::{Frame, Geometry, Output},
    tracks::Tracks,
    Model, Status,
};
use std::{collections::HashMap, sync::Arc};
use zipzi_core::{
    document::MotionEvent,
    skeleton::{
        BoneLocal, BoneWorld, ConstraintKind, PlaybackRig, PreparedRig, RigPoseChannels,
        RigPoseInput, SkeletalChannels, SlotSelection,
    },
    DrawableFrame, FrameEvaluator, PreviewValues,
};

pub(crate) fn unsupported(what: &str) -> Status {
    Status::error(
        "UNSUPPORTED_RIG_CLIP",
        format!("Use Model::player() for {what}"),
    )
}

/// Compile once per motion. Clones and new instances share curves and mesh data.
#[derive(Clone)]
pub struct RigClip(Arc<Program>);
struct Program {
    model: Model,
    duration: f32,
    events: Vec<MotionEvent>,
    tracks: Tracks,
    geometry: Geometry,
    layouts: Vec<Layout>,
}
struct Layout {
    time: f32,
    meshes: Vec<usize>,
    pose: PlaybackRig,
}

fn slots(data: &SkeletalChannels, time: f32) -> Vec<SlotSelection<'_>> {
    data.attachments
        .iter()
        .filter_map(|track| {
            let key = track.key_at(time)?;
            Some(SlotSelection {
                slot_id: &track.slot,
                placeholder_id: key.placeholder_id.as_deref(),
            })
        })
        .collect()
}

/// Only discrete attachment and priority keys can change this subset's order.
/// Ask the existing solver at those boundaries, retaining no sampled vertices.
fn layouts(
    model: &Model,
    data: &SkeletalChannels,
    rig: Arc<PreparedRig>,
    duration: f32,
) -> Result<Vec<Layout>, Status> {
    let doc = model.document();
    let mut times = vec![0.];
    times.extend(data.draw_order.keys.iter().map(|k| k.time));
    times.extend(
        data.attachments
            .iter()
            .flat_map(|s| s.keys.iter().map(|k| k.time)),
    );
    times.retain(|&t| (0. ..=duration).contains(&t));
    times.sort_unstable_by(f32::total_cmp);
    times.dedup();
    let members = doc.mesh_order().len()
        + rig.bone_tree().setup().len()
        + doc.rig().expect("compiled skeleton").slots.len();
    if times.len().saturating_mul(members.max(1)) > 2_000_000 {
        return Err(unsupported("large discrete timelines"));
    }
    let mut evaluator = FrameEvaluator::default();
    let mut frame = DrawableFrame::default();
    let mut result = Vec::new();
    for time in times {
        let mut channels = RigPoseChannels::default();
        let order = &data.draw_order.keys;
        if let Some(i) = order.partition_point(|k| k.time <= time).checked_sub(1) {
            channels.draw_order.clone_from(&order[i].values);
            channels.mesh_draw_order.clone_from(&order[i].mesh_values);
        }
        let selection = slots(data, time);
        let status = evaluator.evaluate_rig(
            doc,
            &PreviewValues::new(),
            RigPoseInput {
                slots: &selection,
                channels: Some(&channels),
                ..Default::default()
            },
            &mut frame,
        );
        status.into_result()?;
        if !frame.polygon_clips.is_empty() {
            return Err(unsupported("active polygon clipping"));
        }
        let mut meshes: Vec<_> = frame
            .drawables
            .iter()
            .enumerate()
            .filter_map(|(i, d)| (d.enabled && d.renderable).then_some(i))
            .collect();
        meshes.sort_unstable_by_key(|&i| (frame.drawables[i].render_order, i));
        result.push(Layout {
            time,
            meshes,
            pose: PlaybackRig::bind(rig.clone(), &selection)?,
        });
    }
    Ok(result)
}

impl RigClip {
    pub(crate) fn compile(model: Model, id: &str) -> Result<Self, Status> {
        let doc = model.document();
        let motion = doc
            .motion(id)
            .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
        if !motion.duration.is_finite() || motion.duration < 0. {
            return Err(Status::error("INVALID_TIME", "Invalid clip length"));
        }
        let rig = doc.rig().ok_or_else(|| unsupported("no skeleton"))?;
        let data = &motion
            .skeletal
            .as_ref()
            .ok_or_else(|| unsupported("non-skeletal motion"))?
            .channels;
        if !motion.tracks.is_empty()
            || !doc.parameter_order().is_empty()
            || !doc.transform_order().is_empty()
            || !doc.glue_order().is_empty()
            || !doc.offscreen_order().is_empty()
            || !doc.binding_order().is_empty()
            || !doc.scene_binding_order().is_empty()
            || !doc.blend_binding_order().is_empty()
            || doc.function_applications("character").next().is_some()
            || doc.function_applications(id).next().is_some()
        {
            return Err(unsupported("mixed document or Function tracks"));
        }
        if !data.deforms.is_empty()
            || !data.source_deforms.is_empty()
            || !data.warps.is_empty()
            || !data.physics_resets.is_empty()
        {
            return Err(unsupported("deform or physics tracks"));
        }
        if rig.constraints.iter().any(|c| {
            !matches!(
                c.kind,
                ConstraintKind::Ik { .. }
                    | ConstraintKind::Path { .. }
                    | ConstraintKind::Transform { .. }
            )
        }) {
            return Err(unsupported("stateful or scripted constraints"));
        }
        let prepared = doc
            .prepared_rig()
            .map_err(Clone::clone)?
            .ok_or_else(|| unsupported("missing rig"))?;
        let bones: HashMap<_, _> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();
        let mut events = motion.events.to_vec();
        events.sort_by(|a, b| a.time.total_cmp(&b.time));
        let program = Program {
            duration: motion.duration,
            events,
            tracks: Tracks::compile(rig, data, &bones)?,
            geometry: Geometry::compile(doc, rig, data, &bones)?,
            layouts: layouts(&model, data, Arc::new(prepared.clone()), motion.duration)?,
            model,
        };
        Ok(Self(Arc::new(program)))
    }
    #[cfg(feature = "gpu")]
    pub(crate) fn geometry(&self) -> &Geometry {
        &self.0.geometry
    }
    #[cfg(feature = "gpu")]
    pub(crate) fn layouts(&self) -> impl Iterator<Item = &[usize]> {
        self.0.layouts.iter().map(|l| l.meshes.as_slice())
    }
    #[cfg(feature = "gpu")]
    pub(crate) fn meshes(&self, layout: usize) -> &[usize] {
        &self.0.layouts[layout].meshes
    }

    pub fn model(&self) -> &Model {
        &self.0.model
    }
    pub fn duration(&self) -> f32 {
        self.0.duration
    }
    /// Events in (previous, through]. None includes events at time zero.
    pub fn events_between(&self, previous: Option<f32>, through: f32) -> &[MotionEvent] {
        let events = &self.0.events;
        let start = previous.map_or(0, |t| events.partition_point(|e| e.time <= t));
        let end = events.partition_point(|e| e.time <= through);
        &events[start.min(end)..end]
    }
    pub fn player(&self) -> RigPlayer {
        RigPlayer {
            clip: self.clone(),
            time: 0.,
            locals: Vec::new(),
            colors: Vec::new(),
            channels: Default::default(),
            output: Default::default(),
            worlds: Vec::new(),
            scratch: Vec::new(),
        }
    }
}

/// Independent single-motion player. A sample always includes world transforms
/// and skinning. Seeking never requires replaying intermediate frames.
pub struct RigPlayer {
    clip: RigClip,
    time: f32,
    locals: Vec<BoneLocal>,
    pub(crate) colors: Vec<[f32; 7]>,
    channels: RigPoseChannels,
    worlds: Vec<BoneWorld>,
    scratch: Vec<BoneLocal>,
    output: Output,
}
impl RigPlayer {
    pub fn time(&self) -> f32 {
        self.time
    }
    pub fn clip(&self) -> &RigClip {
        &self.clip
    }
    pub fn worlds(&self) -> &[BoneWorld] {
        &self.worlds
    }

    /// Advance by a finite nonnegative interval, holding at the final pose.
    pub fn advance(&mut self, dt: f32) -> Result<Frame<'_>, Status> {
        if dt < 0. || !dt.is_finite() {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected a nonnegative delta",
            ));
        }
        self.sample((self.time + dt).min(self.clip.duration()))
    }
    /// Wrap to time zero on the end boundary. For a still clip, stay at zero.
    pub fn advance_looping(&mut self, dt: f32) -> Result<Frame<'_>, Status> {
        if dt < 0. || !dt.is_finite() {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected a nonnegative delta",
            ));
        }
        let duration = self.clip.duration();
        let time = if duration > 0. {
            ((f64::from(self.time) + f64::from(dt)) % f64::from(duration)) as f32
        } else {
            0.
        };
        self.sample(if time < duration { time } else { 0. })
    }

    // Both backends evaluate exactly the same curves and constraints.
    pub(crate) fn solve(&mut self, time: f32) -> Result<usize, Status> {
        let p = &self.clip.0;
        if !(0. ..=p.duration).contains(&time) {
            return Err(Status::error("INVALID_TIME", "Outside clip"));
        }
        p.tracks
            .sample(time, &mut self.locals, &mut self.colors, &mut self.channels);
        let index = p.layouts.partition_point(|l| l.time <= time) - 1;
        let layout = &p.layouts[index];
        layout.pose.evaluate_into(
            &self.locals,
            &self.channels,
            &mut self.worlds,
            &mut self.scratch,
        )?;
        Ok(index)
    }

    /// Seek to clip-local seconds, including both endpoints.
    pub fn sample(&mut self, time: f32) -> Result<Frame<'_>, Status> {
        let index = self.solve(time)?;
        let p = &self.clip.0;
        let layout = &p.layouts[index];
        p.geometry.draw(
            &layout.meshes,
            &self.worlds,
            &self.colors,
            time,
            &mut self.output,
        )?;
        self.time = time;
        Ok(Frame {
            geometry: &p.geometry,
            output: &self.output,
        })
    }
}
