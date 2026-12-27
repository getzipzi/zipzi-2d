//! A projection of one ordinary table call onto the properties of a bone or
//! lattice. Layout and actual inputs live on the binding. Applications can
//! refer to the same column, even after renaming a local output port.
use super::{Column, PropertyKey, Unit, WarpShape};
use crate::{
    document::MeshAppearanceChannel as Color,
    model::{Appearance, SpaceParentId, Status},
    skeleton::{BoneChannel as Channel, BoneLocal},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

pub const WARP_POINTS: &str = "points";
pub const APPEARANCE_PORTS: [&str; 7] = [
    "opacity",
    "multiply_r",
    "multiply_g",
    "multiply_b",
    "screen_r",
    "screen_g",
    "screen_b",
];

impl ShapeValue {
    /// Preserve an authored pivot's full precision until the runtime pose boundary.
    pub fn bone(channel: Channel, local: BoneLocal) -> Self {
        match channel {
            Channel::X => Self::Coordinate { value: local.x },
            Channel::Y => Self::Coordinate { value: local.y },
            Channel::ReflectX => Self::Reflection {
                value: local.reflect_x,
            },
            Channel::ReflectY => Self::Reflection {
                value: local.reflect_y,
            },
            _ => Self::Scalar {
                value: channel.value(local),
            },
        }
    }
}

/// A cell edit always names just one column. Coordinates and reflection
/// switches keep their own representations up to the evaluation boundary.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeValue {
    /// Set a local pivot coordinate.
    Coordinate {
        /// Local X or Y, or U or V when the immediate parent is a Warp.
        value: f64,
    },
    /// Set a continuous property.
    Scalar {
        /// Absolute sample in the property’s unit.
        value: f32,
    },
    /// Set a discrete axis reflection.
    Reflection {
        /// True mirrors the corresponding local axis.
        value: bool,
    },
    /// Replace one sampled lattice.
    Lattice {
        /// Local positions and optional Bezier control points for this sample.
        shape: WarpShape,
    },
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
/// Property wiring and outputs for one ordinary Bone or Warp table call.
pub struct ShapeSamples {
    /// Bone or Warp whose local properties read these ports.
    pub target: SpaceParentId,
    /// Only the original range application may disable this branch.
    pub domain: bool,
    /// Canonical property name -> local output port of the table call.
    pub ports: BTreeMap<String, String>,
    /// Table columns by output port. A port may feed several properties.
    pub outputs: BTreeMap<String, Column>,
}

impl PropertyKey {
    pub fn shape_field(&self) -> Option<&'static str> {
        match self {
            Self::Bone { channel, .. } => Some(channel.port()),
            Self::WarpPoints { .. } => Some(WARP_POINTS),
            Self::WarpAppearance { channel, .. } => Some(APPEARANCE_PORTS[*channel as usize]),
            _ => None,
        }
    }
}

impl ShapeSamples {
    pub fn empty(target: SpaceParentId, domain: bool) -> Self {
        Self {
            target,
            domain,
            ports: BTreeMap::new(),
            outputs: BTreeMap::new(),
        }
    }

    /// Select the required channels before allocating any row storage.
    pub fn bone(id: String, domain: bool, channels: &[Channel], poses: &[BoneLocal]) -> Self {
        let mut samples = Self::empty(SpaceParentId::Bone(id), domain);
        for &c in channels {
            let col = match c {
                Channel::X | Channel::Y => Column::Coordinate {
                    values: Arc::new(
                        poses
                            .iter()
                            .map(|p| if c == Channel::X { p.x } else { p.y })
                            .collect(),
                    ),
                },
                Channel::ReflectX | Channel::ReflectY => Column::Reflection {
                    values: Arc::new(
                        poses
                            .iter()
                            .map(|p| {
                                if c == Channel::ReflectX {
                                    p.reflect_x
                                } else {
                                    p.reflect_y
                                }
                            })
                            .collect(),
                    ),
                },
                _ => Column::Scalar {
                    unit: c.unit(),
                    values: Arc::new(poses.iter().map(|p| c.value(*p)).collect()),
                },
            };
            samples.insert(c.port(), col);
        }
        samples
    }

    /// The uniform-scale source has one port and two distinct applications.
    pub fn uniform_bone(id: String, poses: &[BoneLocal]) -> Self {
        let channels = Channel::ALL
            .into_iter()
            .filter(|c| !matches!(c, Channel::ScaleY | Channel::ShearX | Channel::ShearY))
            .collect::<Vec<_>>();
        let mut result = Self::bone(id, true, &channels, poses);
        result
            .ports
            .insert(Channel::ScaleY.port().into(), Channel::ScaleX.port().into());
        result
    }

    pub fn warp(
        id: String,
        rows: u32,
        columns: u32,
        forms: impl IntoIterator<Item = (WarpShape, Appearance)>,
    ) -> Self {
        let mut samples = Self::empty(SpaceParentId::Warp(id), true);
        let (shapes, appearance): (Vec<_>, Vec<_>) = forms
            .into_iter()
            .map(|(shape, a)| (Arc::new(shape), a))
            .unzip();
        samples.insert(
            WARP_POINTS,
            Column::WarpPoints {
                rows,
                columns,
                values: Arc::new(shapes),
            },
        );
        for c in Color::ALL {
            samples.insert(
                APPEARANCE_PORTS[c as usize],
                Column::Scalar {
                    unit: Unit::Ratio,
                    values: Arc::new(appearance.iter().map(|&a| c.get(a)).collect()),
                },
            );
        }
        samples
    }

    pub fn insert(&mut self, field: &str, column: Column) {
        self.ports.insert(field.to_owned(), field.to_owned());
        self.outputs.insert(field.to_owned(), column);
    }
    pub fn len(&self) -> usize {
        self.outputs.values().next().map_or(0, Column::cells)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn property(&self, field: &str) -> Option<PropertyKey> {
        Some(match &self.target {
            SpaceParentId::Bone(id) => PropertyKey::Bone {
                bone: id.clone(),
                channel: Channel::ALL.into_iter().find(|c| c.port() == field)?,
            },
            SpaceParentId::Warp(id) if field == WARP_POINTS => PropertyKey::WarpPoints {
                deformer: id.clone(),
            },
            SpaceParentId::Warp(id) => PropertyKey::WarpAppearance {
                deformer: id.clone(),
                channel: Color::ALL[APPEARANCE_PORTS.iter().position(|&p| p == field)?],
            },
        })
    }
    pub fn column(&self, field: &str) -> Option<&Column> {
        self.outputs.get(self.ports.get(field)?)
    }
    pub fn column_mut(&mut self, field: &str) -> Option<&mut Column> {
        self.outputs.get_mut(self.ports.get(field)?)
    }
    pub fn lattices(&self) -> Option<&[Arc<WarpShape>]> {
        match self.column(WARP_POINTS)? {
            Column::WarpPoints { values, .. } => Some(values),
            _ => None,
        }
    }
    pub fn lattices_mut(&mut self) -> Option<&mut [Arc<WarpShape>]> {
        match self.column_mut(WARP_POINTS)? {
            Column::WarpPoints { values, .. } => Some(Arc::make_mut(values).as_mut_slice()),
            _ => None,
        }
    }
    /// Whether this table owns a pose component or the Warp lattice.
    pub fn has_geometry(&self) -> bool {
        self.ports
            .keys()
            .any(|name| !APPEARANCE_PORTS.contains(&name.as_str()))
    }
    /// Resolve shared outputs first so an incompatible scale pair cannot partially update it.
    pub fn write_bone_geometry(&mut self, index: usize, pose: BoneLocal) -> Result<(), Status> {
        let mut writes = BTreeMap::new();
        for c in Channel::ALL {
            if c.appearance().is_some() {
                continue;
            }
            let Some(port) = self.ports.get(c.port()) else {
                continue;
            };
            let v = match c {
                Channel::X => ShapeValue::Coordinate { value: pose.x },
                Channel::Y => ShapeValue::Coordinate { value: pose.y },
                Channel::ReflectX => ShapeValue::Reflection {
                    value: pose.reflect_x,
                },
                Channel::ReflectY => ShapeValue::Reflection {
                    value: pose.reflect_y,
                },
                _ => ShapeValue::Scalar {
                    value: c.value(pose),
                },
            };
            if let Some(old) = writes.insert(port, v.clone()) {
                if old != v {
                    return Err(Status::error("SHARED_COLUMN_CONFLICT", port));
                }
            }
        }
        if writes.is_empty() {
            return Err(Status::error("WRONG_SHAPE_TARGET", self.target.as_str()));
        }
        for (port, value) in writes {
            let column = self
                .outputs
                .get_mut(port)
                .ok_or_else(|| Status::error("MISSING_OUTPUT", port))?;
            if column.shape_value(index).as_ref() != Some(&value) {
                column.set_shape_value(index, value)?;
            }
        }
        Ok(())
    }

    /// Overlay only the ports present in this group, without rounding authored coordinates.
    pub fn bone_local(&self, index: usize, mut base: BoneLocal) -> Result<BoneLocal, Status> {
        for c in Channel::ALL {
            let Some(col) = self.column(c.port()) else {
                continue;
            };
            match col.shape_value(index) {
                Some(ShapeValue::Coordinate { value }) if c == Channel::X => base.x = value,
                Some(ShapeValue::Coordinate { value }) if c == Channel::Y => base.y = value,
                Some(ShapeValue::Reflection { value }) if c.discrete() => {
                    c.set(&mut base, f32::from(value))
                }
                Some(ShapeValue::Scalar { value }) if !c.discrete() => c.set(&mut base, value),
                _ => return Err(Status::error("INVALID_BONE_KEYFORM", c.port())),
            }
        }
        Ok(base)
    }
    pub fn appearance(&self, index: usize, mut base: Appearance) -> Appearance {
        for c in Color::ALL {
            if let Some(Column::Scalar { values, .. }) = self.column(APPEARANCE_PORTS[c as usize]) {
                c.set(&mut base, values[index]);
            }
        }
        base
    }
    /// Resolve a stable property first. Only the selected buffer is made
    /// writable; impacts on shared consumers can be inspected via ports.
    pub fn set(
        &mut self,
        index: usize,
        key: &PropertyKey,
        value: ShapeValue,
    ) -> Result<(), Status> {
        let error = || Status::error("INCOMPATIBLE_FUNCTION_TARGET", format!("{key:?}"));
        let field = key.shape_field().ok_or_else(error)?;
        if self.property(field).as_ref() != Some(key) {
            return Err(error());
        }
        self.column_mut(field)
            .ok_or_else(error)?
            .set_shape_value(index, value)
    }
}
impl Column {
    pub fn shape_value(&self, i: usize) -> Option<ShapeValue> {
        Some(match self {
            Self::Scalar { values, .. } => ShapeValue::Scalar {
                value: *values.get(i)?,
            },
            Self::Coordinate { values } => ShapeValue::Coordinate {
                value: *values.get(i)?,
            },
            Self::Reflection { values } => ShapeValue::Reflection {
                value: *values.get(i)?,
            },
            Self::WarpPoints { values, .. } => ShapeValue::Lattice {
                shape: values.get(i)?.as_ref().clone(),
            },
            _ => return None,
        })
    }
    pub fn set_shape_value(&mut self, i: usize, value: ShapeValue) -> Result<(), Status> {
        if i >= self.cells() {
            return Err(Status::error("MISSING_SAMPLE", i.to_string()));
        }
        match (self, value) {
            (Self::Coordinate { values }, ShapeValue::Coordinate { value })
                if (value as f32).is_finite() =>
            {
                Arc::make_mut(values)[i] = value
            }
            (Self::Reflection { values }, ShapeValue::Reflection { value }) => {
                Arc::make_mut(values)[i] = value
            }
            (Self::Scalar { unit, values }, ShapeValue::Scalar { value })
                if unit.accepts(value) =>
            {
                Arc::make_mut(values)[i] = value
            }
            (
                Self::WarpPoints {
                    rows,
                    columns,
                    values,
                },
                ShapeValue::Lattice { shape },
            ) => {
                if (u64::from(*rows) + 1).checked_mul(u64::from(*columns) + 1)
                    != Some(shape.positions.len() as u64)
                    || shape
                        .positions
                        .iter()
                        .any(|p| !p.x.is_finite() || !p.y.is_finite())
                {
                    return Err(Status::error("INCOMPATIBLE_WARP_LAYOUT", "Lattice points"));
                }
                if let Some(b) = &shape.bezier {
                    b.validate().into_result()?;
                }
                Arc::make_mut(values)[i] = Arc::new(shape);
            }
            _ => {
                return Err(Status::error(
                    "INVALID_GRID_VALUE",
                    "Unexpected shape value",
                ))
            }
        }
        Ok(())
    }
}
