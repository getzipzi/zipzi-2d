//! Isolated playback of a skeletal solver against the current Modeling pose.
use crate::{CanvasFrame, Document, OverlaySnapshot, picking::CanvasSkeleton};
use zipzi_core::skeleton::{
    ConstraintKind, RigConstraint, RigPoseChannels, RigPoseInput, SkeletalPhysics,
    TransformProperty,
};

pub struct SolverAudition {
    pub artwork: std::sync::Arc<zipzi_core::DrawableFrame>,
    evaluator: zipzi_core::evaluation::FrameEvaluator,
    values: zipzi_core::PreviewValues,
    record: RigConstraint,
    model: zipzi_core::state::DocumentState,
    locals: Vec<zipzi_core::skeleton::BoneLocal>,
    source: usize,
    physics: SkeletalPhysics,
    skeleton: CanvasSkeleton,
}
impl SolverAudition {
    pub fn new(doc: &Document, id: &str) -> anyhow::Result<Self> {
        let model = doc.skeletal_document();
        let record = model
            .skeletal_constraint(id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Missing constraint"))?;
        let source = model
            .bone_order()
            .iter()
            .position(|b| b == &record.target)
            .ok_or_else(|| anyhow::anyhow!("Missing source bone"))?;
        let values = doc.preservation_context().parameter_values;
        let locals =
            zipzi_core::evaluation::sample_bone_base(&model, |id| values.get(id).copied())?;
        let mut result = Self {
            values,
            evaluator: Default::default(),
            artwork: Default::default(),
            model,
            record,
            locals,
            source,
            physics: Default::default(),
            skeleton: Default::default(),
        };
        result.sample([0.; 2], 0)?;
        Ok(result)
    }
    pub fn overlay(&self, doc: &Document, frame: &CanvasFrame) -> OverlaySnapshot {
        doc.constraint_pose_overlay(frame, &self.skeleton, &self.record, None)
    }
    pub fn sample(&mut self, delta: [f64; 2], tick: u32) -> anyhow::Result<()> {
        let rig = self.model.rig().unwrap();
        let prepared = self.model.prepared_rig().map_err(Clone::clone)?.unwrap();
        let mut locals = self.locals.clone();
        let source = &mut locals[self.source];
        let length = rig.bones[self.source].length.max(12.);
        let mut channels = RigPoseChannels::default();
        match &self.record.kind {
            ConstraintKind::Physics(_) => {
                let excitation = match tick {
                    1..=5 => tick as f32 / 5.,
                    6..=10 => (10 - tick) as f32 / 5.,
                    _ => 0.,
                };
                source.x += length * 0.35 * excitation;
                source.y += length * 0.45 * excitation;
                channels.physics = prepared.advance_physics(
                    RigPoseInput {
                        locals: Some(&locals),
                        ..Default::default()
                    },
                    f64::from(tick) / 60.,
                    &mut self.physics,
                )?;
            }
            ConstraintKind::Transform { mappings, .. } => {
                let parent = rig.bones[self.source]
                    .parent_id
                    .as_deref()
                    .and_then(|id| self.skeleton.worlds.get(id));
                let local = parent
                    .map_or(Some(delta), |p| p.inverse_vector(delta))
                    .ok_or_else(|| anyhow::anyhow!("Collapsed source parent"))?;
                let component = |c| mappings.iter().any(|m| m.from == c);
                if component(TransformProperty::X) {
                    source.x += local[0] as f32;
                }
                if component(TransformProperty::Y) {
                    source.y += local[1] as f32;
                }
                if component(TransformProperty::Rotate) {
                    source.rotation += (delta[0] + delta[1]) as f32 / length * 90.;
                }
                if component(TransformProperty::ScaleX) {
                    source.scale_x *= 1. + delta[0] as f32 / length;
                }
                if component(TransformProperty::ScaleY) {
                    source.scale_y *= 1. + delta[1] as f32 / length;
                }
                if component(TransformProperty::ShearY) {
                    source.shear_y += delta[0] as f32 / length * 90.;
                }
            }
            _ => anyhow::bail!("This constraint has no audition"),
        }
        let input = RigPoseInput {
            locals: Some(&locals),
            channels: Some(&channels),
            ..Default::default()
        };
        let mut frame = zipzi_core::DrawableFrame::default();
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let status = self.evaluator.evaluate_rig_with_pose(
            &self.model,
            &self.values,
            input,
            &mut frame,
            &mut pose,
        );
        anyhow::ensure!(status.is_ok(), "{}", status.message);
        self.artwork = std::sync::Arc::new(frame);
        self.skeleton = CanvasSkeleton::from_evaluated(&self.model, &pose);
        Ok(())
    }
}
