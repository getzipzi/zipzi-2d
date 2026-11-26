use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire)]
#[serde(rename_all = "camelCase")]
pub enum ConstraintChannel {
    Mix,
    Softness,
    BendPositive,
    Stretch,
    Compress,
    MixRotate,
    MixX,
    MixY,
    MixScaleX,
    MixScaleY,
    MixShearY,
    Position,
    Spacing,
    Inertia,
    Strength,
    Damping,
    Mass,
    Wind,
    Gravity,
}
// JSON serializes the channel names as keys in the constraint's setup object.
impl crate::api_shape::ApiShape for BTreeMap<ConstraintChannel, f32> {
    fn api_shape() -> crate::api_shape::Shape {
        <BTreeMap<String, f32> as crate::api_shape::ApiShape>::api_shape()
    }
}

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
    Rotate,
    X,
    Y,
    ScaleX,
    ScaleY,
    ShearY,
}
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
    #[default]
    None,
    Uniform,
    Volume,
}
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
    pub from: TransformProperty,
    pub to: TransformProperty,
    pub origin: f32,
    pub offset: f32,
    pub scale: f32,
    pub max: f32,
}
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
    Physics(PhysicsConfig),
    Path {
        position_percent: bool,
        spacing: PathSpacing,
        rotation: PathRotation,
        offset: f32,
    },
    Ik {
        scale_y: ScaleYMode,
    },
    Transform {
        local_source: bool,
        local_target: bool,
        additive: bool,
        clamp: bool,
        offsets: [f32; 6],
        mappings: Vec<TransformMapping>,
    },
}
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
    pub id: String,
    pub name: String,
    pub target: String,
    pub bones: Vec<String>,
    pub kind: ConstraintKind,
    #[serde(default)]
    pub globals: Vec<ConstraintChannel>,
    pub setup: BTreeMap<ConstraintChannel, f32>,
    pub skin_required: bool,
}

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
    Length,
    Fixed,
    Percent,
    Proportional,
}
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
    Tangent,
    Chain,
    ChainScale,
}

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
    pub translation: [f32; 2],
    pub rotate: f32,
    pub shear: f32,
    pub scale: f32,
    pub scale_y: ScaleYMode,
    pub limit: f32,
    pub fps: f32,
    pub reference_scale: f32,
}
