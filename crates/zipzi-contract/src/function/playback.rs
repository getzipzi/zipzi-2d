//! Logical port references for a frozen scalar program. No arena offsets.
use super::{Domain, MixMode, PropertyKey, ScalarOp};
use crate::{
    document::{MotionKey, MotionSegment},
    skeleton::ScalarCurve,
};
use zipzi_api_derive::BinaryWire;

#[derive(Clone, PartialEq, BinaryWire)]
pub enum Source {
    Parameter(String),
    Time,
    Constant(f32),
    Output(String),
}

#[derive(Clone, PartialEq, BinaryWire)]
pub enum Operator {
    Axis(Domain),
    Curve {
        initial: MotionKey,
        segments: Vec<MotionSegment>,
        fps: f32,
        restricted: bool,
    },
    Timeline(ScalarCurve),
    Scalar(ScalarOp),
    Pass,
    Table {
        axes: Vec<TableAxis>,
        values: Vec<f32>,
        exact: bool,
    },
}

#[derive(Clone, PartialEq, BinaryWire)]
pub struct TableAxis {
    pub keys: Vec<f32>,
    /// Ordinary controls use decimal snapping. Exact grids do not.
    pub epsilon: Option<f32>,
}

#[derive(Clone, PartialEq, BinaryWire)]
pub struct Port {
    pub id: String,
    pub inputs: Vec<Source>,
    pub op: Operator,
}

#[derive(Clone, PartialEq, BinaryWire)]
pub enum Statement {
    Read(Port),
    Write {
        id: String,
        target: PropertyKey,
        mode: MixMode,
        source: Source,
        weight: Source,
    },
}
#[derive(Default, Clone, PartialEq, BinaryWire)]
pub struct Script {
    pub statements: Vec<Statement>,
}
