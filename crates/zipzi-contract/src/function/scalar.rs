//! Pure, unit-specialized operations. Arguments belong to the caller.
use super::Unit;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, zipzi_api_derive::ApiShape)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[derive(zipzi_api_derive::BinaryWire)]
pub enum ScalarOp {
    /// A stateless oscillator sampled at an explicit time in seconds.
    Periodic {
        preset: super::BreathDef,
    },
    Identity {
        unit: Unit,
    },
    Constant {
        unit: Unit,
        value: f32,
    },
    Lerp {
        unit: Unit,
    },
    Add {
        unit: Unit,
    },
    Subtract {
        unit: Unit,
    },
    Multiply {
        unit: Unit,
    },
    Min {
        unit: Unit,
    },
    Max {
        unit: Unit,
    },
    Clamp {
        unit: Unit,
    },
    Remap {
        input: Unit,
        unit: Unit,
    },
}

impl ScalarOp {
    pub const OUTPUT: &'static str = "value";

    pub fn unit(self) -> Unit {
        match self {
            Self::Periodic { .. } => Unit::Control,
            Self::Identity { unit }
            | Self::Constant { unit, .. }
            | Self::Lerp { unit }
            | Self::Add { unit }
            | Self::Subtract { unit }
            | Self::Multiply { unit }
            | Self::Min { unit }
            | Self::Max { unit }
            | Self::Clamp { unit }
            | Self::Remap { unit, .. } => unit,
        }
    }

    /// Stable operand order, independent of how the caller stored its arguments.
    pub fn ports(self) -> impl ExactSizeIterator<Item = (&'static str, Unit)> {
        let names: &[&'static str] = match self {
            Self::Periodic { .. } => &["time"],
            Self::Identity { .. } => &["x"],
            Self::Constant { .. } => &[],
            Self::Lerp { .. } => &["a", "b", "k"],
            Self::Add { .. }
            | Self::Subtract { .. }
            | Self::Multiply { .. }
            | Self::Min { .. }
            | Self::Max { .. } => &["a", "b"],
            Self::Clamp { .. } => &["x", "min", "max"],
            Self::Remap { .. } => &["x", "from", "to", "start", "end"],
        };
        names.iter().map(move |&name| {
            let unit = match (self, name) {
                (Self::Periodic { .. }, _) => Unit::Seconds,
                (Self::Lerp { .. }, "k") => Unit::Weight,
                (Self::Multiply { .. }, "b") => Unit::Ratio,
                (Self::Remap { input, .. }, "x" | "from" | "to") => input,
                _ => self.unit(),
            };
            (name, unit)
        })
    }
}
