//! Animation observation values.
use std::collections::BTreeMap;

/// Read-only observation of one rig. Positions are the latest solved physics
/// step, not model-space attachment points or interpolated render geometry.
#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct PhysicsRigSnapshot {
    /// Native physics group UUID.
    pub id: String,
    /// Input channel UUIDs aligned with inputs.
    pub input_ids: Vec<String>,
    /// Output channel UUIDs aligned with outputs.
    pub output_ids: Vec<String>,
    /// Particle node UUIDs aligned with particles.
    pub node_ids: Vec<String>,
    /// Latest solved particle XY positions in the SDK solver coordinate system.
    pub particles: Vec<[f32; 2]>,
    /// Weighted, normalized angle in degrees used by the latest solved step.
    /// Rotate the Y-down solver coordinates by this angle to display a fixed
    /// gravity direction with rotating input axes.
    pub input_angle: f32,
    /// Latest normalized input values in channel order.
    pub inputs: Vec<f32>,
    /// Latest output observations; None marks an unavailable channel.
    pub outputs: Vec<Option<PhysicsOutputSnapshot>>,
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// One Physics output before weighting and after application to its target parameter.
pub struct PhysicsOutputSnapshot {
    /// Raw output value before weight and parameter clamping.
    pub raw: f32,
    /// Parameter value immediately before this output.
    pub before: f32,
    /// Parameter value after applying this output and clamping.
    pub after: f32,
    /// Whether the SDK clamped this output to the target parameter range.
    pub clamped: bool,
}

/// A motion event crossed during the last update, returned without side effects.
#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct MotionEventFired {
    /// Source clip UUID.
    pub motion_id: String,
    /// Source event UUID.
    pub event_id: String,
    /// User-authored event text.
    pub value: String,
}

/// A single authoring or playback issue, identified independently of display names.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct AnimationIssue {
    pub code: AnimationIssueCode,
    pub scope: AnimationIssueScope,
    pub owner_id: String,
    pub object_id: String,
    pub reference: String,
    pub category: String,
}
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "snake_case")]
pub enum AnimationIssueScope {
    Document,
    Playback,
}
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "snake_case")]
pub enum AnimationIssueCode {
    MissingAttachment,
    UnconfiguredMotion,
    UnresolvedMotion,
    UnsupportedChannel,
    UnconfiguredMotionEffect,
    PartOpacityWithoutPose,
    UnconfiguredExpression,
    UnresolvedExpression,
    UnconfiguredPhysics,
    UnresolvedPhysics,
    UnconfiguredPose,
    UnresolvedPose,
    SoundUnsupported,
    PhysicsStepLimit,
    /// Character control evaluation failed. Category holds the status code
    /// and reference holds its message.
    ControlEvaluation,
}

/// Combined values after Motion, Expression, Physics and Pose evaluation.
#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct MotionSnapshot {
    /// Optional inspector observations. Collected explicitly by a host after
    /// evaluation. Advance/seek results leave this empty; populate it with
    /// `snapshot.physics = preview.physics_snapshot();` when displaying an inspector.
    /// Internal observations are retained in replay checkpoints for consistent seeks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub physics: Vec<PhysicsRigSnapshot>,
    /// Absolute preview time in seconds.
    pub time: f32,
    /// Final parameter values keyed by parameter UUID.
    pub parameters: BTreeMap<String, f32>,
    /// PartOpacity curves write virtual controls when no real parameter has the Part runtime ID.
    pub part_opacity_channels: BTreeMap<String, f32>,
    /// Pose-produced opacities keyed by Part UUID.
    pub part_opacities: BTreeMap<String, f32>,
    /// Model Opacity channel, separate from the drawable geometry opacity.
    pub model_opacity: f32,
    /// Local offsets by mesh ID in MeshAppearanceChannel order, before inheritance.
    pub mesh_offsets: BTreeMap<String, [f32; 7]>,
    /// Local contributions for Parts, Glue and deformers keyed by object ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scene_offsets: BTreeMap<String, SceneDelta>,
    /// Active clip UUIDs in queue order; repeated activations may repeat a UUID.
    pub active_motions: Vec<String>,
    /// Active expression UUIDs in queue order, including fading-out entries.
    pub active_expressions: Vec<String>,
    /// Events crossed by the last update, not accumulated across all seek steps.
    pub fired_events: Vec<MotionEventFired>,
    /// Playback diagnostics with stable object identities.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<AnimationIssue>,
    /// SDK sampling coordinates, including the duration + 1 / FPS loop tail.
    pub motion_positions: Vec<MotionPlaybackPosition>,
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Motion playback location and loop identity on the Preview clock.
pub struct MotionPlaybackPosition {
    /// Source motion clip UUID for this SDK playback position.
    pub motion_id: String,
    /// SDK local sample time in seconds, including the loop tail.
    pub local_time: f32,
    /// SDK loop period in seconds, including the FPS tail.
    pub period: f32,
    /// Cycle index. Playback assigns exact seams to the preceding loop. Explicit clip sampling starts the next cycle at its seam.
    pub loop_index: u64,
    /// Absolute preview-clock time at the start of this cycle.
    pub cycle_origin: f32,
}

/// A frame's local contributions for one scene object. Offset channels
/// blend from zero, scale from one, reflections keep the underlying choice
/// until a step is active.
#[derive(
    Debug,
    Clone,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SceneDelta {
    pub warp: Vec<crate::model::Vec2>,
    pub appearance: [f32; 7],
    pub origin: [f32; 2],
    pub angle: f32,
    pub scale: f32,
    pub reflect_x: Option<bool>,
    pub reflect_y: Option<bool>,
    pub order: f32,
    pub intensity: f32,
}
impl Default for SceneDelta {
    fn default() -> Self {
        Self {
            warp: vec![],
            appearance: [0.; 7],
            origin: [0.; 2],
            angle: 0.,
            scale: 1.,
            reflect_x: None,
            reflect_y: None,
            order: 0.,
            intensity: 0.,
        }
    }
}
impl SceneDelta {
    pub fn mix(
        &mut self,
        key: &crate::function::PropertyKey,
        value: f32,
        weight: f32,
        mode: crate::function::MixMode,
    ) -> Option<(Option<f32>, Option<f32>)> {
        use crate::function::{PropertyKey as P, RotationChannel as R};
        let step = |v: &mut Option<bool>| {
            let before = v.map(|x| x as u8 as f32);
            if weight >= 0.5 {
                *v = Some(value >= 0.5);
            }
            Some((before, v.map(|x| x as u8 as f32)))
        };
        let dest = match key {
            P::PartOrder { .. } => &mut self.order,
            P::GlueIntensity { .. } => &mut self.intensity,
            P::DeformerAppearance { channel, .. } => &mut self.appearance[*channel as usize],
            P::Rotation { channel, .. } => match channel {
                R::OriginX => &mut self.origin[0],
                R::OriginY => &mut self.origin[1],
                R::Angle => &mut self.angle,
                R::Scale => &mut self.scale,
                R::ReflectX => return step(&mut self.reflect_x),
                R::ReflectY => return step(&mut self.reflect_y),
            },
            _ => return None,
        };
        let before = *dest;
        *dest = mode
            .for_delta(key.scene_scalar()?.contribution)
            .apply(before, value, weight);
        Some((Some(before), Some(*dest)))
    }
}
