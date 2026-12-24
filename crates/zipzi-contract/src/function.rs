//! Persistent Function records. Local IDs belong to their definition or instance.
//! These records are independent of sessions, evaluation caches and the SDK wire.
use crate::document::{MotionKey, MotionSegment, MotionTrackTarget};
use crate::model::{
    BindingSample, BlendShapeTargetKind, BoneKeyform, ConstraintSample, DeltaKeyforms, GlueKeyform,
    OffscreenKeyform, Parameter, ParameterKind, PartKeyform, RotationKeyform, WarpKeyform,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod edit;
pub mod playback;
mod property;
pub use property::*;
mod grid;
pub use grid::*;
mod table;
pub use table::*;
mod scalar;
pub use edit::*;
pub use scalar::ScalarOp;
mod timeline;
pub use timeline::{Timeline, TimelineTarget};

/// Definition and instance IDs are independent, stable keys in the document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionGraph {
    pub functions: BTreeMap<String, FunctionDef>,
    pub instances: BTreeMap<String, Instance>,
}

/// The position is supplied by the host's existing registration order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageBinding {
    pub owner: String,
    pub phase: Stage,
    pub instance_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Skeletal,
    Slider,
    AutoEyeBlink,
    Cursor,
    Breath,
    MotionEffect,
    Expression,
    Physics,
    Pose,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constant {
    pub unit: Unit,
    pub value: f32,
}

impl Constant {
    pub const OUTPUT: &'static str = "value";
}

/// A sinusoidal contribution at an explicit time in seconds.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct BreathDef {
    /// Positive cycle duration in seconds.
    pub period: f32,
    /// Vertical offset in parameter units.
    pub center: f32,
    /// Nonnegative peak deviation from the center.
    pub amplitude: f32,
    /// Initial phase in radians.
    pub phase: f32,
}
impl BreathDef {
    pub const STANDARD: Self = Self {
        period: 3.2345,
        center: 0.25,
        amplitude: 0.25,
        phase: 0.,
    };
    pub fn valid(self) -> bool {
        self.period.is_finite()
            && self.period > 0.
            && self.phase.is_finite()
            && self.amplitude >= 0.
            && (self.center.abs() + self.amplitude).is_finite()
    }
    pub fn sample(self, time: f32) -> f32 {
        if self == Self::STANDARD {
            return ScalarMapping::Breath.sample(|_| time);
        }
        let angle = (time % self.period) / self.period * std::f32::consts::TAU + self.phase;
        self.center + self.amplitude * angle.sin()
    }
}

/// Host-independent numerical mappings. Motion effects receive the sampled
/// model channel and the keyed parameter before fade and normalization.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mapping", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScalarMapping {
    Cursor {
        domain: ControlDomain,
        influence_percent: f64,
        reversed: bool,
    },
    Breath,
    Periodic {
        preset: BreathDef,
    },
    EyeBlink,
    LipSync,
}

impl ScalarMapping {
    pub fn inputs(self) -> &'static [&'static str] {
        match self {
            Self::Cursor { .. } => &["axis"],
            Self::Breath | Self::Periodic { .. } => &["time"],
            Self::EyeBlink | Self::LipSync => &["base", "effect"],
        }
    }
    pub fn sample(self, input: impl Fn(&str) -> f32) -> f32 {
        match self {
            Self::Cursor {
                domain,
                influence_percent,
                reversed,
            } => {
                let axis = input("axis");
                let direction = if reversed { -axis } else { axis };
                let endpoint = if direction >= 0. {
                    domain.maximum
                } else {
                    domain.minimum
                };
                let weight = f64::from(direction.abs()) * influence_percent / 100.;
                (f64::from(domain.default_value) * (1. - weight) + f64::from(endpoint) * weight)
                    as f32
            }
            Self::Periodic { preset } => preset.sample(input("time")),
            Self::Breath => {
                const CYCLE: f32 = 3.2345;
                let phase = (input("time") % CYCLE) * std::f32::consts::TAU / CYCLE;
                (0.5 + 0.5 * phase.sin()) * 0.5
            }
            Self::EyeBlink => input("base") * input("effect"),
            Self::LipSync => input("base") + input("effect"),
        }
    }
}

/// Selection and crossfade share the original group order. A link reads
/// the selected entry's final opacity after all groups have run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoseGroupDef {
    pub entries: Vec<PosePort>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PosePort {
    pub id: String,
    pub has_links: bool,
    pub extensions: BTreeMap<String, serde_json::Value>,
}

/// Solver configuration. Character parameter addresses belong to the
/// instance drivers and applications. Call IDs own independent state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicsRig {
    pub inputs: Vec<PhysicsPort>,
    pub nodes: Vec<crate::physics_document::PhysicsNode>,
    pub normalization: crate::physics::PhysicsNormalization,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicsPort {
    pub id: String,
    pub weight: f32,
    pub axis: crate::physics::PhysicsAxis,
    pub reflect: bool,
    pub extensions: BTreeMap<String, serde_json::Value>,
}

/// Cubism automatic eye blink timing, in seconds. Playback owns the seed,
/// next deadline and current phase.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub struct AutoEyeBlinkDef {
    pub max_wait: f64,
    pub closing: f64,
    pub closed: f64,
    pub opening: f64,
}

impl AutoEyeBlinkDef {
    pub fn valid(self) -> bool {
        [self.max_wait, self.closing, self.closed, self.opening]
            .iter()
            .all(|t| t.is_finite() && *t >= 0.)
            && self.closing > 0.
            && self.opening > 0.
    }
    // Cubism Native 5 R5 uses 2 × interval − 1 with a four-second interval.
    pub const STANDARD: Self = Self {
        max_wait: 7.,
        closing: 0.1,
        closed: 0.05,
        opening: 0.15,
    };
}

/// Reusable geometry of a solver. Animated channels remain addressed by
/// the constraint, even when multiple uses share this definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigSolverDef {
    pub solver: crate::skeleton::ConstraintKind,
    pub legacy_spine_42: bool,
}

/// The ordered solve supplies the current pose at this position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigBinding {
    pub target: String,
    pub bones: Vec<String>,
    pub setup: BTreeMap<crate::skeleton::ConstraintChannel, f32>,
    pub globals: Vec<crate::skeleton::ConstraintChannel>,
}

/// A leaf owns its samples. A composite owns the input declarations and calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FunctionDef {
    Composite(Composite),
    Constant(Constant),
    ScalarOp(ScalarOp),
    Table(SampleTable),
    Mapping(ScalarMapping),
    AutoEyeBlink(AutoEyeBlinkDef),
    RigSolver(std::sync::Arc<RigSolverDef>),
    PhysicsRig(std::sync::Arc<PhysicsRig>),
    PoseGroup(std::sync::Arc<PoseGroupDef>),
    Curve(Curve),
    Timeline(Timeline),
    Steps(StepTrack),
    PartGrid(OrdinaryGrid<PartKeyform>),
    GlueGrid(OrdinaryGrid<GlueKeyform>),
    WarpGrid(OrdinaryGrid<WarpKeyform>),
    RotationGrid(OrdinaryGrid<RotationKeyform>),
    BoneGrid(OrdinaryGrid<BoneKeyform>),
    MappedAppearance(MappedAppearance),
    SampleWeights(SampleWeights),
    WeightConstraint(WeightConstraint),
    Delta(DeltaGrid),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Composite {
    /// Declaration order also determines the default control order.
    pub inputs: Vec<Input>,
    pub calls: Vec<Call>,
    pub outputs: Vec<Export>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub id: String,
    pub name: String,
    pub domain: Domain,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire)]
pub enum Domain {
    /// Pass a scalar unchanged. Only outputs that read the port depend on it.
    /// All other variants describe axes shared by the entire call.
    Value {
        unit: Unit,
    },
    Control(ControlDomain),
    Degrees(ControlDomain),
    Weight,
    Seconds {
        duration: f32,
        fps: f32,
        restricted_beziers: bool,
    },
}

/// Numerical inputs to selection and evaluation, independent of host metadata.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub struct ControlDomain {
    pub minimum: f32,
    pub maximum: f32,
    pub default_value: f32,
    pub decimal_places: i32,
    pub repeat: bool,
}

impl From<&Parameter> for ControlDomain {
    fn from(parameter: &Parameter) -> Self {
        Self {
            minimum: parameter.minimum,
            maximum: parameter.maximum,
            default_value: parameter.default_value,
            decimal_places: parameter.decimal_places,
            repeat: parameter.repeat,
        }
    }
}

/// The unit travels with a value, including constants. A sampled weight is
/// a single normalized scalar, distinct from a sparse vector of sample weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub enum Unit {
    Seconds,
    Control,
    Degrees,
    Weight,
    Distance,
    Ratio,
}

impl crate::skeleton::BoneChannel {
    pub fn unit(self) -> Unit {
        match self {
            Self::X | Self::Y => Unit::Distance,
            Self::ScaleX | Self::ScaleY => Unit::Ratio,
            Self::Rotation | Self::ShearX | Self::ShearY => Unit::Degrees,
        }
    }
}

impl Unit {
    pub fn accepts(self, value: f32) -> bool {
        value.is_finite()
            && match self {
                Self::Weight => (0.0..=1.0).contains(&value),
                Self::Seconds => value >= 0.,
                _ => true,
            }
    }
}

impl Domain {
    pub fn is_axis(self) -> bool {
        !matches!(self, Self::Value { .. })
    }
    pub fn unit(self) -> Unit {
        match self {
            Self::Value { unit } => unit,
            Self::Seconds { .. } => Unit::Seconds,
            Self::Degrees(_) => Unit::Degrees,
            Self::Weight => Unit::Weight,
            Self::Control(_) => Unit::Control,
        }
    }
    pub fn contains(self, value: f32) -> bool {
        value.is_finite()
            && match self {
                Self::Value { unit } => unit.accepts(value),
                Self::Seconds { duration, .. } => (0.0..=duration).contains(&value),
                Self::Control(d) | Self::Degrees(d) => (d.minimum..=d.maximum).contains(&value),
                Self::Weight => (0.0..=1.0).contains(&value),
            }
    }
}

/// How the host provides an instance input. Current values are transient.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Driver {
    LocalRotation {
        bone: String,
    },
    SolverParameter {
        parameter: String,
    },
    Cursor {
        axis: crate::document::CursorPreviewAxis,
    },
    MotionEffect {
        group: String,
    },
    KeyedValue,
    PoseControl {
        part: crate::document::PosePartRef,
        parameter: Option<String>,
    },
    /// Read the current workspace at this call's position in the substep.
    PhysicsInput {
        source: crate::physics_document::PhysicsTarget,
        reference_extensions: BTreeMap<String, serde_json::Value>,
    },
    Control {
        runtime_id: String,
        classification: ParameterKind,
    },
    Clock {
        looping: bool,
    },
}

impl Input {
    /// Split the old public parameter record at the definition/instance boundary.
    pub fn from_parameter(parameter: Parameter) -> (Self, Driver) {
        (
            Self {
                domain: Domain::Control(ControlDomain::from(&parameter)),
                id: parameter.id,
                name: parameter.name,
            },
            Driver::Control {
                runtime_id: parameter.runtime_id,
                classification: parameter.kind,
            },
        )
    }

    /// Project one control for callers that still consume parameter records.
    pub fn parameter(&self, driver: &Driver) -> Option<Parameter> {
        let Domain::Control(ControlDomain {
            minimum,
            maximum,
            default_value,
            decimal_places,
            repeat,
        }) = self.domain
        else {
            return None;
        };
        let Driver::Control {
            runtime_id,
            classification,
        } = driver
        else {
            return None;
        };
        Some(Parameter {
            id: self.id.clone(),
            runtime_id: runtime_id.clone(),
            name: self.name.clone(),
            minimum,
            maximum,
            default_value,
            decimal_places,
            repeat,
            kind: *classification,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveSignature {
    pub domain: Domain,
    pub output: Unit,
}

/// Inputs reference local ports by ID.
/// Output references never cross a composite boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Argument {
    Input(String),
    Constant { unit: Unit, value: f32 },
    Output { call_id: String, output_id: String },
}

impl Argument {
    pub fn input(&self) -> Option<&str> {
        if let Self::Input(id) = self {
            Some(id)
        } else {
            None
        }
    }
}
impl From<String> for Argument {
    fn from(id: String) -> Self {
        Self::Input(id)
    }
}
impl From<&str> for Argument {
    fn from(id: &str) -> Self {
        Self::Input(id.to_owned())
    }
}

/// Connections are local call IDs in the containing composite. The table
/// produces sample weights and each constraint produces one scalar factor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightLinks {
    /// An unassigned domain is allowed only for an empty delta.
    pub table: Option<String>,
    pub constraints: Vec<String>,
    pub mix: crate::model::BlendConstraintMix,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleWeights {
    pub input_id: Option<String>,
    pub output_id: String,
    pub samples: Vec<BindingSample>,
    pub base_sample_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightConstraint {
    pub input_id: Option<String>,
    pub output_id: String,
    pub samples: Vec<ConstraintSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeltaGrid {
    pub output_id: String,
    pub rows: DeltaKeyforms,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: String,
    pub function_id: String,
    /// A grid's axes are its formal inputs. Names in arguments are local to
    /// this call's enclosing composite.
    pub arguments: BTreeMap<String, Argument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<WeightLinks>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub id: String,
    pub call_id: String,
    pub output_id: String,
}

/// Determines how intervals, equal times and the domain before the first key are sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
pub enum CurveSampling {
    Standard,
    Spine,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub sampling: CurveSampling,
    /// Host-authored motion tracks derive timing from the containing motion.
    /// Standalone mappings own their input domain and output unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<CurveSignature>,
    pub input_id: String,
    pub output_id: String,
    pub initial: MotionKey,
    pub segments: std::sync::Arc<Vec<MotionSegment>>,
}

impl Curve {
    pub fn is_spine(&self) -> bool {
        self.sampling == CurveSampling::Spine
    }

    /// Convert to the pre-existing scalar playback representation at compilation.
    pub fn scalar_playback(&self) -> Result<crate::skeleton::ScalarCurve, &'static str> {
        if !self.is_spine() || self.signature.is_some() {
            return Err("Expected a Spine curve in local seconds");
        }
        let segments = self
            .segments
            .iter()
            .map(crate::skeleton::ScalarSegment::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(crate::skeleton::ScalarCurve {
            initial: self.initial.point(),
            segments: segments.into(),
        })
    }
}

/// Cell coordinates are stable sample IDs in active axis order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(deny_unknown_fields)]
pub struct ScalarCell {
    pub samples: Vec<String>,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(deny_unknown_fields)]
pub struct GridAxis {
    /// Pending editing axes have no argument and contribute no coordinate.
    #[serde(default)]
    pub unassigned: bool,
    pub id: String,
    pub samples: Vec<BindingSample>,
}

/// Map the owning Part's selection to independent Offscreen appearance rows.
/// A negative entry means neutral appearance. Repeated entries share a row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappedAppearance {
    pub output_id: String,
    pub part_keyform_indices: Vec<i32>,
    pub keyforms: Vec<OffscreenKeyform>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    /// Composition of outgoing samples by source input. Absent entries retain
    /// the native application semantics, including joint interpolation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mix_modes: BTreeMap<String, MixMode>,
    pub function_id: String,
    pub drivers: BTreeMap<String, Driver>,
    /// In execution order, independently of any UI ordering.
    pub applications: Vec<Application>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Application {
    /// Ordered bone or parameter contribution. Omission means full strength.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<Argument>,
    pub id: String,
    pub output_id: String,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Rig {
        binding: Box<RigBinding>,
    },
    Cursor {
        parameter: String,
    },
    Breath {
        parameter: String,
    },
    EffectMember {
        member: crate::document::ModelTargetRef,
    },
    Pose {
        part: crate::document::PosePartRef,
    },
    PoseLink {
        part: crate::document::PosePartRef,
    },
    Physics {
        mapping: crate::physics_document::PhysicsOutput,
    },
    Expression {
        parameter: crate::document::ExpressionTarget,
        blend: Option<crate::document::ExpressionBlend>,
    },
    Timeline {
        channel: TimelineTarget,
    },
    ModelEffect {
        runtime_id: String,
    },
    Unresolved {
        category: String,
        runtime_id: String,
    },
    Unspecified,
    Delta {
        target_id: String,
        target_kind: BlendShapeTargetKind,
    },
    Warp {
        transform_id: String,
    },
    Rotation {
        transform_id: String,
    },
    Bone {
        bone_id: String,
    },
    Part {
        part_id: String,
    },
    Glue {
        glue_id: String,
    },
    Offscreen {
        offscreen_id: String,
        part_id: String,
    },
    Property {
        key: PropertyKey,
        contribution: Contribution,
    },
    MeshDomain {
        mesh_id: String,
    },
}

impl Application {
    pub fn weight(&self) -> Option<&Argument> {
        self.weight.as_ref()
    }
    pub fn control_blend(&self) -> crate::document::ExpressionBlend {
        use crate::document::ExpressionBlend as B;
        match self.target {
            Target::Property {
                key: PropertyKey::Parameter { .. },
                contribution: Contribution::Factor,
            } => B::Multiply,
            Target::Property {
                key: PropertyKey::Parameter { .. },
                contribution: Contribution::Offset,
            } => B::Add,
            _ => B::Overwrite,
        }
    }
    pub fn mesh_deform(&self) -> Option<&str> {
        match &self.target {
            Target::Property {
                key: PropertyKey::MeshGeometry { mesh },
                contribution: Contribution::Offset,
            } => Some(mesh),
            _ => None,
        }
    }
    pub fn mesh_appearance(&self) -> Option<(&str, crate::document::MeshAppearanceChannel)> {
        match &self.target {
            Target::Property {
                key: PropertyKey::MeshAppearance { mesh, channel },
                contribution: Contribution::Offset,
            } => Some((mesh, *channel)),
            _ => None,
        }
    }
    pub fn slot_color(&self) -> Option<(&str, crate::skeleton::SlotColorChannel)> {
        match &self.target {
            Target::Property {
                key: PropertyKey::SlotColor { slot, channel },
                contribution: Contribution::Absolute,
            } => Some((slot, *channel)),
            _ => None,
        }
    }
    pub fn bone_channel(&self) -> Option<(&str, crate::skeleton::BoneChannel)> {
        match &self.target {
            Target::Property {
                key: PropertyKey::Bone { bone, channel },
                contribution,
            } if *contribution == Contribution::bone(*channel) => Some((bone, *channel)),
            _ => None,
        }
    }

    /// Ordered solver steps expose only local rotations.
    pub fn rotation_bone(&self) -> Option<&str> {
        self.bone_channel()
            .and_then(|(id, c)| (c == crate::skeleton::BoneChannel::Rotation).then_some(id))
    }
}

/// A sparse selection in parameter space. No time, playback mode or event cursor.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StepTarget {
    Attachment { slot: String },
    Sequence { mesh: String },
    SlotOrder { slot: String },
    MeshOrder { mesh: String },
}
impl StepTarget {
    pub fn object(&self) -> &str {
        match self {
            Self::Attachment { slot } | Self::SlotOrder { slot } => slot,
            Self::Sequence { mesh } | Self::MeshOrder { mesh } => mesh,
        }
    }
}
#[derive(
    zipzi_api_derive::BinaryWire,
    Debug,
    Clone,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StepValue {
    Attachment { placeholder_id: Option<String> },
    Sequence { frame: usize },
    Order { value: i32 },
}
#[derive(zipzi_api_derive::BinaryWire, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepKey {
    pub id: String,
    pub coordinate: f32,
    pub value: StepValue,
}
#[derive(zipzi_api_derive::BinaryWire, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepTrack {
    pub keys: Vec<StepKey>,
}
impl StepTrack {
    pub const INPUT: &'static str = "x";
    pub const OUTPUT: &'static str = "selection";
    pub fn sample(&self, x: f32) -> Option<&StepKey> {
        self.keys.get(self.sample_index(x)?)
    }

    pub fn sample_index(&self, x: f32) -> Option<usize> {
        self.keys
            .partition_point(|k| k.coordinate <= x)
            .checked_sub(1)
    }
}
