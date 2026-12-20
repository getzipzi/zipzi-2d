use crate::{
    geometry::{Frame, Geometry, Output},
    rig::{Plan, Rig},
    tracks::{Channels, Tracks},
    BoneWorld, MotionEvent, Status,
};
use std::sync::Arc;
use zipzi_api_derive::BinaryWire;
use zipzi_contract::skeleton::BoneLocal;
#[cfg(feature = "authoring")]
use {
    crate::{rig::Bindings, Model},
    std::collections::HashMap,
    zipzi_core::{
        skeleton::{
            ConstraintKind, PreparedRig, RigPoseChannels, RigPoseInput, SkeletalChannels,
            SlotSelection,
        },
        DrawableFrame, FrameEvaluator, PreviewValues,
    },
};

#[cfg(feature = "authoring")]
pub(crate) fn unsupported(what: &str) -> Status {
    Status::error(
        "UNSUPPORTED_RIG_CLIP",
        format!("Cannot compile a standalone clip with {what}"),
    )
}

/// Immutable single-motion program. Clones and actors share all static data.
#[derive(Clone)]
pub struct RigClip(Arc<Program>);
struct Program {
    data: Data,
    rig: Rig,
}
#[derive(BinaryWire)]
pub(crate) struct Data {
    id: String,
    period: f32,
    looping: bool,
    textures: Vec<String>,
    meshes: Vec<String>,
    duration: f32,
    events: Vec<MotionEvent>,
    tracks: Tracks,
    geometry: Geometry,
    layouts: Vec<Layout>,
    rig: Plan,
}
#[derive(BinaryWire)]
struct Layout {
    time: f32,
    meshes: Vec<usize>,
    paths: Vec<Option<usize>>,
}

#[cfg(feature = "authoring")]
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
#[cfg(feature = "authoring")]
fn layouts(
    model: &Model,
    data: &SkeletalChannels,
    rig: &PreparedRig,
    bindings: &mut Bindings,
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
            paths: bindings.select(rig, &selection)?,
        });
    }
    Ok(result)
}

#[cfg(feature = "authoring")]
impl RigClip {
    pub(crate) fn compile(model: &Model, id: &str) -> Result<Self, Status> {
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
        let mut bindings = Bindings::new(rig, prepared, &bones)?;
        let layouts = layouts(model, data, prepared, &mut bindings, motion.duration)?;
        let program = Data {
            id: motion.id.clone(),
            period: motion.playback_period(),
            looping: motion.looping,
            textures: doc.asset_order().to_vec(),
            meshes: doc.mesh_order().to_vec(),
            rig: bindings.finish(),
            duration: motion.duration,
            events,
            tracks: Tracks::compile(rig, data, &bones)?,
            geometry: Geometry::compile(doc, rig, data, &bones)?,
            layouts,
        };
        Self::from_data(program)
    }
}
impl RigClip {
    pub(crate) fn data(&self) -> &Data {
        &self.0.data
    }
    pub fn motion_id(&self) -> &str {
        &self.0.data.id
    }
    pub fn texture_ids(&self) -> &[String] {
        &self.0.data.textures
    }
    pub fn mesh_ids(&self) -> &[String] {
        &self.0.data.meshes
    }
    pub fn bones(&self) -> &[zipzi_contract::skeleton::Bone] {
        &self.0.data.rig.bones
    }
    pub fn playback_period(&self) -> f32 {
        self.0.data.period
    }
    pub fn looping(&self) -> bool {
        self.0.data.looping
    }
    pub fn duration(&self) -> f32 {
        self.0.data.duration
    }
    /// Events in (previous, through]. None includes events at time zero.
    pub fn events_between(&self, previous: Option<f32>, through: f32) -> &[MotionEvent] {
        let events = &self.0.data.events;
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
    colors: Vec<[f32; 7]>,
    channels: Channels,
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

    /// Seek to clip-local seconds, including both endpoints.
    pub fn sample(&mut self, time: f32) -> Result<Frame<'_>, Status> {
        let p = &self.clip.0.data;
        let rig = &self.clip.0.rig;
        if !(0. ..=p.duration).contains(&time) {
            return Err(Status::error("INVALID_TIME", "Outside clip"));
        }
        p.tracks.sample(
            time,
            rig.tree.setup(),
            &mut self.locals,
            &mut self.colors,
            &mut self.channels,
        );
        let layout = &p.layouts[p.layouts.partition_point(|l| l.time <= time) - 1];
        rig.evaluate_into(
            &p.rig,
            &layout.paths,
            &self.locals,
            &self.channels,
            &mut self.worlds,
            &mut self.scratch,
        )?;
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
impl RigClip {
    pub(crate) fn from_data(data: Data) -> Result<Self, Status> {
        use crate::wire::invalid;
        if data.duration < 0.
            || data.period < data.duration
            || data.layouts.first().is_none_or(|l| l.time != 0.)
            || !data.layouts.is_sorted_by(|a, b| a.time < b.time)
            || !data.events.is_sorted_by(|a, b| a.time <= b.time)
        {
            return Err(invalid("Invalid timeline"));
        }
        let bones = data.rig.bones.len();
        let slots = data.tracks.validate(bones)?;
        data.geometry
            .validate(data.meshes.len(), data.textures.len(), bones, slots)?;
        let mut seen = vec![None; data.meshes.len()];
        for (index, layout) in data.layouts.iter().enumerate() {
            if layout.time > data.duration
                || layout
                    .meshes
                    .iter()
                    .any(|&i| i >= seen.len() || seen[i].replace(index) == Some(index))
            {
                return Err(invalid("Invalid draw order"));
            }
            data.rig.validate_layout(&layout.paths)?;
        }
        let rig = data.rig.prepare()?;
        Ok(Self(Arc::new(Program { data, rig })))
    }
}

impl RigPlayer {
    /// Sample absolute seconds since the start of this motion. Uses the authored
    /// loop and holds the last pose for its extra frame. No delta accumulation.
    pub fn sample_playback(&mut self, elapsed: f64) -> Result<Frame<'_>, Status> {
        if !elapsed.is_finite() || elapsed < 0. {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected finite nonnegative seconds",
            ));
        }
        let period = f64::from(self.clip.playback_period());
        let local = if self.clip.looping() && period > 0. && elapsed > period {
            let remainder = elapsed % period;
            if remainder == 0. {
                period
            } else {
                remainder
            }
        } else {
            elapsed
        };
        self.sample(local.min(self.clip.duration() as f64) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_rejects_invalid_draw_indices_before_sampling() {
        let mut clip = RigClip::from_bytes(include_bytes!("../tests/data/reach.zzr")).unwrap();
        for order in [vec![1], vec![0, 0]] {
            Arc::get_mut(&mut clip.0).unwrap().data.layouts[0].meshes = order;
            let bytes = clip.to_bytes().unwrap();
            let error = RigClip::from_bytes(&bytes).err().unwrap();
            assert_eq!(error.code, "INVALID_RUNTIME_CLIP");
        }
    }
}
