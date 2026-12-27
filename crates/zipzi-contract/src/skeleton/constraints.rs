use super::*;
use std::collections::BTreeMap;

/// Scalar property addressed by a constraint setup value or motion channel.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum ConstraintChannel {
    /// Blend between the unconstrained and solved pose.
    Mix,
    /// Distance over which a two-bone IK chain eases into full extension.
    Softness,
    /// Select the positive IK bend direction with a nonzero value.
    BendPositive,
    /// Enable stretching to reach a distant IK target.
    Stretch,
    /// Enable compression for a nearby IK target.
    Compress,
    /// Rotation mix.
    MixRotate,
    /// X translation mix.
    MixX,
    /// Y translation mix.
    MixY,
    /// X scale mix.
    MixScaleX,
    /// Y scale mix.
    MixScaleY,
    /// Y shear mix.
    MixShearY,
    /// Starting distance along a path, interpreted by the path position mode.
    Position,
    /// Distance between successive bones, interpreted by the path spacing mode.
    Spacing,
    /// Response to motion of the physics anchor.
    Inertia,
    /// Restoring spring strength.
    Strength,
    /// Velocity retention during physics integration.
    Damping,
    /// Mass used to convert force into acceleration.
    Mass,
    /// Horizontal force on the simulated bone.
    Wind,
    /// Vertical force on the simulated bone.
    Gravity,
    /// Target motion time in seconds for a manual Slider.
    Time,
}
impl ConstraintChannel {
    /// Path modes can override the default length unit with a fraction.
    pub fn input_unit(self) -> crate::function::Unit {
        use crate::function::Unit;
        match self {
            Self::Time => Unit::Seconds,
            Self::Mix
            | Self::MixX
            | Self::MixY
            | Self::MixRotate
            | Self::MixScaleX
            | Self::MixScaleY
            | Self::MixShearY
            | Self::Stretch
            | Self::Compress
            | Self::BendPositive => Unit::Weight,
            Self::Position | Self::Spacing | Self::Softness => Unit::Distance,
            Self::Inertia
            | Self::Strength
            | Self::Damping
            | Self::Mass
            | Self::Wind
            | Self::Gravity => Unit::Control,
        }
    }

    pub fn simulation_input(self) -> bool {
        matches!(
            self,
            Self::Inertia
                | Self::Strength
                | Self::Damping
                | Self::Mass
                | Self::Wind
                | Self::Gravity
        )
    }

    pub fn is_discrete(self) -> bool {
        matches!(self, Self::BendPositive | Self::Stretch | Self::Compress)
    }

    /// Physics samples require a strictly positive mass and a nonnegative damping.
    pub fn minimum_key_value(self) -> Option<f32> {
        match self {
            Self::Mass => Some(0.0_f32.next_up()),
            Self::Damping => Some(0.),
            _ => None,
        }
    }

    pub fn accepts_key_value(self, value: f32) -> bool {
        value.is_finite() && self.minimum_key_value().is_none_or(|min| value >= min)
    }
}

// JSON serializes the channel names as keys in the constraint's setup object.
impl crate::api_shape::ApiShape for BTreeMap<ConstraintChannel, f32> {
    fn api_shape() -> crate::api_shape::Shape {
        <BTreeMap<String, f32> as crate::api_shape::ApiShape>::api_shape()
    }
}

/// Component read or written by a transform constraint.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum TransformProperty {
    /// Rotation angle in degrees.
    Rotate,
    /// X translation in model units.
    X,
    /// Y translation in model units.
    Y,
    /// X scale factor.
    ScaleX,
    /// Y scale factor.
    ScaleY,
    /// Y shear angle in degrees.
    ShearY,
}
/// Response of the Y scale to constrained stretching along X.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum ScaleYMode {
    /// Keep the current Y scale.
    #[default]
    None,
    /// Apply the X stretch factor to Y.
    Uniform,
    /// Compensate on Y as X stretches or compresses.
    Volume,
}
/// Maps a source component to a driven component as offset + (source - origin) × scale.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct TransformMapping {
    /// Component read from the source bone.
    pub from: TransformProperty,
    /// Component written on each constrained bone.
    pub to: TransformProperty,
    /// Source value that maps to offset.
    pub origin: f32,
    /// Output value at the source origin and one endpoint of the clamp interval.
    pub offset: f32,
    /// Output change for a unit change in the source.
    pub scale: f32,
    /// Other endpoint of the output interval when clamping is enabled.
    pub max: f32,
}
/// Determines the sampled time at the Slider's position in constraint order.
/// Mapping coefficients keep file precision through signed loop reduction.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum SliderSource {
    /// Use the setup time or the active Time timeline.
    Manual,
    /// Read the current pose after preceding constraints.
    Bone {
        /// Source bone identity in the containing skeleton.
        bone: String,
        /// Transform component used to compute the motion time.
        property: TransformProperty,
        /// Read local coordinates when true and world coordinates otherwise.
        local: bool,
        /// Origin in source property units.
        from: f64,
        /// Offset in target seconds.
        to: f64,
        /// Seconds per unit of source property.
        scale: f64,
        /// Optional editor extent. The runtime uses the scale.
        max: Option<f64>,
    },
}
/// Read the pose as it exists when this step is reached.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SolverSource {
    LocalRotation {
        bone: String,
    },
    Parameter {
        parameter: String,
    },
    Constant {
        unit: crate::function::Unit,
        value: f32,
    },
}

/// A local rotation offset applied to the corresponding driven bone.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct RotationOutput {
    /// Function output port providing an angle in degrees.
    pub port: String,
    /// Multiplier applied to the angle before adding it to the local rotation.
    pub weight: f32,
}

/// Solver and settings used by a skeletal constraint.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum ConstraintKind {
    /// Apply a spring response to bone motion.
    Physics(
        /// Spring integration settings for this constraint.
        PhysicsConfig,
    ),
    /// Place a chain along the active path in a slot.
    Path {
        /// Interpret position as a fraction of path length when enabled.
        position_percent: bool,
        /// How to measure distance between successive bones.
        spacing: PathSpacing,
        /// How the bone axes follow the path.
        rotation: PathRotation,
        /// Rotation offset in degrees.
        offset: f32,
    },
    /// Aim a single bone or a parent-child pair at the target bone.
    Ik {
        /// How Y scale follows IK stretching or compression.
        scale_y: ScaleYMode,
    },
    /// Drive bone components from a source transform.
    Transform {
        /// Read source components in local space when enabled, otherwise in world space.
        local_source: bool,
        /// Write driven components in local space when enabled, otherwise in world space.
        local_target: bool,
        /// Add the mapped value to the current driven component.
        additive: bool,
        /// Limit each mapped output to the interval between its offset and max.
        clamp: bool,
        /// Source offsets in rotation, X, Y, scale X, scale Y and shear Y order.
        offsets: [f32; 6],
        /// Component mappings applied to each driven bone in list order.
        mappings: Vec<TransformMapping>,
    },
    /// Sample the motion identified by the constraint target exactly once.
    Slider {
        /// Manual time channel or mapping from the current bone pose.
        source: SliderSource,
        /// Wrap the sampled time at the source motion duration.
        looping: bool,
        /// Add the difference from setup to the incoming bone pose.
        additive: bool,
    },
    /// A stateless library call at this position in the constraint list.
    Function {
        /// Inputs keyed by the library's formal port ID.
        inputs: BTreeMap<String, SolverSource>,
        /// In driven bone order. No two outputs may write the same bone.
        outputs: Vec<RotationOutput>,
        /// Optional required predecessor. None reads the current pose anywhere in the list.
        after: Option<String>,
    },
}
/// An ordered set of bones driven by one skeletal solver.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct RigConstraint {
    /// Stable constraint ID used by skins and motion channels.
    pub id: String,
    /// Display name of the constraint.
    pub name: String,
    /// Library ID for Function, motion ID for Slider, slot ID for Path, otherwise a bone ID.
    pub target: String,
    /// Driven bone IDs in solve order. Two-bone IK takes a parent followed by its child.
    pub bones: Vec<String>,
    /// Solver and its geometric or physical settings.
    pub kind: ConstraintKind,
    /// Physics channels that accept untargeted animation timelines on Spine import.
    #[serde(default)]
    pub globals: Vec<ConstraintChannel>,
    /// Initial scalar values keyed by ConstraintChannel. Python uses snake_case channel names.
    pub setup: BTreeMap<ConstraintChannel, f32>,
    /// Enable the solver only when a selected skin activates this constraint.
    pub skin_required: bool,
    /// Preserve Spine 4.2 applied-local recovery for a world transform constraint.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_spine_42: bool,
}

impl RigConstraint {
    /// Animatable channels for this solver in inspector order, with their effective setup values.
    pub fn setup_channels(&self) -> Vec<(ConstraintChannel, f32)> {
        use ConstraintChannel as C;
        let mut result = Vec::new();
        let mut add = |c, default| {
            if !result.iter().any(|(channel, _)| *channel == c) {
                result.push((c, self.setup.get(&c).copied().unwrap_or(default)));
            }
        };
        match &self.kind {
            ConstraintKind::Function { .. } => {}
            ConstraintKind::Slider { source, .. } => {
                if matches!(source, SliderSource::Manual) {
                    add(C::Time, 0.);
                }
                add(C::Mix, 0.);
            }
            ConstraintKind::Ik { .. } => {
                add(C::Mix, 1.);
                if self.bones.len() == 2 {
                    add(C::BendPositive, 1.);
                    add(C::Softness, 0.);
                } else {
                    add(C::Compress, 0.);
                }
                add(C::Stretch, 0.);
            }
            ConstraintKind::Physics(_) => {
                for (channel, value) in [
                    (C::Mix, 1.),
                    (C::Inertia, 0.5),
                    (C::Strength, 100.),
                    (C::Damping, 0.85),
                    (C::Mass, 1.),
                    (C::Wind, 0.),
                    (C::Gravity, 0.),
                ] {
                    add(channel, value);
                }
            }
            ConstraintKind::Path { .. } => {
                for (channel, value) in [
                    (C::Position, 0.),
                    (C::Spacing, 0.),
                    (C::MixRotate, 1.),
                    (C::MixX, 1.),
                    (C::MixY, 1.),
                ] {
                    add(channel, value);
                }
            }
            ConstraintKind::Transform { mappings, .. } => {
                for m in mappings {
                    add(
                        match m.to {
                            TransformProperty::Rotate => C::MixRotate,
                            TransformProperty::X => C::MixX,
                            TransformProperty::Y => C::MixY,
                            TransformProperty::ScaleX => C::MixScaleX,
                            TransformProperty::ScaleY => C::MixScaleY,
                            TransformProperty::ShearY => C::MixShearY,
                        },
                        1.,
                    );
                }
            }
        }
        result
    }
}

/// How a path constraint converts its spacing channel into travel distances.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Deserialize,
    Serialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum PathSpacing {
    /// Add spacing to each bone’s setup length.
    Length,
    /// Use the supplied spacing in model units, adjusted for bone scale.
    Fixed,
    /// Use a fraction of the evaluated path length per step.
    Percent,
    /// Distribute path distance according to the relative lengths of the bones.
    Proportional,
}
/// How constrained bones orient themselves along a path.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Deserialize,
    Serialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum PathRotation {
    /// Follow the tangent at each sampled point.
    Tangent,
    /// Aim each bone at the next sampled point.
    Chain,
    /// Aim at the next point and scale X to span the distance.
    ChainScale,
}

/// Per-constraint response axes and fixed-step settings for bone physics.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct PhysicsConfig {
    /// Horizontal and vertical translation response multipliers.
    pub translation: [f32; 2],
    /// Rotation response multiplier.
    pub rotate: f32,
    /// Shear response multiplier.
    pub shear: f32,
    /// Response multiplier for stretching the bone along X.
    pub scale: f32,
    /// How Y scale responds to simulated X stretching.
    pub scale_y: ScaleYMode,
    /// Maximum anchor displacement per second used to drive the simulation.
    pub limit: f32,
    /// Integration steps per second, greater than zero and at most 1000.
    pub fps: f32,
    /// Positive length scale used to convert wind and gravity into model-space forces.
    pub reference_scale: f32,
}
