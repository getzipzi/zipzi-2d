#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    Default,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Offscreen appearance selected by a Part keyform mapping.
pub struct OffscreenKeyform {
    /// Finite nonnegative opacity factor; 0 is transparent and 1 is opaque. Imported values
    /// above 1 are retained without clamping.
    pub opacity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// RGB multiply factors in channel order R, G, B; (1, 1, 1) is neutral.
    pub multiply: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// RGB screen factors in channel order R, G, B; (0, 0, 0) is neutral.
    pub screen: Option<[f32; 3]>,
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
/// Part-owned compositing group with masks and mapped appearance keyforms.
pub struct Offscreen {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// External format/runtime identifier retained for import/export; not the document object ID.
    pub runtime_id: String,
    /// Human-readable display name; use the stable ID for identity because names can change.
    pub name: String,
    /// Owning Part object ID; it must name an existing Part rather than a root sentinel.
    pub part_id: String,
    /// Controls visibility of the composited group without changing its contents.
    #[serde(default = "offscreen_enabled_default")]
    pub enabled: bool,
    /// Compositing mode used when drawing this object.
    pub blend_mode: u32,
    /// Preserved format-specific Offscreen compositing flags.
    pub flags: u8,
    /// Ordered stable mesh IDs used as clipping-mask sources, not texture IDs.
    pub masks: Vec<String>,
    /// Part-keyform-to-Offscreen-keyform mapping; entries are keyform slots, not object IDs.
    pub part_keyform_indices: Vec<i32>,
    /// Shape samples for this binding; coordinate/sample identities must match its axes or key
    /// table.
    pub keyforms: Vec<OffscreenKeyform>,
}

fn offscreen_enabled_default() -> bool {
    true
}

impl Default for Offscreen {
    fn default() -> Self {
        Self {
            id: String::new(),
            runtime_id: String::new(),
            name: String::new(),
            part_id: String::new(),
            enabled: true,
            blend_mode: 0,
            flags: 4,
            masks: Vec::new(),
            part_keyform_indices: Vec::new(),
            keyforms: Vec::new(),
        }
    }
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    Default,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Ordinary columns in first-active-axis-fastest order. A missing column
/// belongs to another source. An absent order within a column uses base order.
#[serde(deny_unknown_fields)]
pub struct MeshSamples {
    pub positions: Option<std::sync::Arc<Vec<std::sync::Arc<Vec<Vec2>>>>>,
    /// Opacity, Multiply RGB and Screen RGB, in MeshAppearanceChannel order.
    pub components: [Option<std::sync::Arc<Vec<f32>>>; 7],
    pub order: Option<std::sync::Arc<Vec<Option<f32>>>>,
}

impl MeshSamples {
    pub fn full() -> Self {
        Self {
            positions: Some(Default::default()),
            components: std::array::from_fn(|_| Some(Default::default())),
            order: Some(Default::default()),
        }
    }
    pub fn lengths(&self) -> impl Iterator<Item = usize> + '_ {
        self.positions
            .iter()
            .map(|v| v.len())
            .chain(self.components.iter().flatten().map(|v| v.len()))
            .chain(self.order.iter().map(|v| v.len()))
    }
    pub fn is_empty(&self) -> bool {
        self.lengths().all(|n| n == 0)
    }
    pub fn len(&self) -> usize {
        self.lengths().next().unwrap_or(0)
    }
    pub fn appearance(&self, slot: usize, mut base: Appearance) -> Appearance {
        for (ch, values) in crate::document::MeshAppearanceChannel::ALL
            .into_iter()
            .zip(&self.components)
        {
            if let Some(v) = values {
                ch.set(&mut base, v[slot]);
            }
        }
        base
    }
    pub fn draw_order(&self, slot: usize) -> Option<f32> {
        self.order.as_ref().and_then(|v| v[slot])
    }
    pub fn positions(&self, slot: usize) -> Option<&[Vec2]> {
        self.positions.as_ref()?.get(slot).map(|v| v.as_slice())
    }
    pub fn positions_mut(&mut self, slot: usize) -> Option<&mut Vec<Vec2>> {
        Some(std::sync::Arc::make_mut(
            std::sync::Arc::make_mut(self.positions.as_mut()?).get_mut(slot)?,
        ))
    }
    pub fn position_rows(&self) -> impl Iterator<Item = &[Vec2]> {
        self.positions
            .iter()
            .flat_map(|v| v.iter())
            .map(|row| row.as_slice())
    }
    pub fn position_rows_mut(&mut self) -> impl Iterator<Item = &mut Vec<Vec2>> {
        self.positions
            .iter_mut()
            .flat_map(|v| std::sync::Arc::make_mut(v).iter_mut())
            .map(std::sync::Arc::make_mut)
    }
    pub fn set_appearance(&mut self, slot: usize, value: Appearance) {
        for (ch, values) in crate::document::MeshAppearanceChannel::ALL
            .into_iter()
            .zip(&mut self.components)
        {
            if let Some(v) = values {
                let x = ch.get(value);
                if v[slot].to_bits() != x.to_bits() {
                    std::sync::Arc::make_mut(v)[slot] = x;
                }
            }
        }
    }
}

impl FromIterator<(Vec<Vec2>, Appearance, Option<f32>)> for MeshSamples {
    fn from_iter<I: IntoIterator<Item = (Vec<Vec2>, Appearance, Option<f32>)>>(iter: I) -> Self {
        let iter = iter.into_iter();
        let n = iter.size_hint().0;
        let mut positions = Vec::with_capacity(n);
        let mut order = Vec::with_capacity(n);
        let mut components: [Vec<f32>; 7] = std::array::from_fn(|_| Vec::with_capacity(n));
        for (points, appearance, z) in iter {
            positions.push(std::sync::Arc::new(points));
            order.push(z);
            for (ch, values) in crate::document::MeshAppearanceChannel::ALL
                .into_iter()
                .zip(&mut components)
            {
                values.push(ch.get(appearance));
            }
        }
        Self {
            positions: Some(positions.into()),
            components: components.map(|v| Some(v.into())),
            order: Some(order.into()),
        }
    }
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MeshCellValue {
    Positions {
        positions: Vec<Vec2>,
    },
    Scalar {
        channel: crate::document::MeshAppearanceChannel,
        value: f32,
    },
    Order {
        value: Option<f32>,
    },
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    Default,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Ordinary parameter grid that drives mesh shapes and appearance.
pub struct MeshBinding {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// Stable ID of the target mesh in this document.
    pub mesh_id: String,
    /// Ordered parameter axes; keyform coordinates follow this order and samples retain their
    /// own identities.
    pub axes: Vec<BindingAxis>,
    /// Shared column buffers. Axis and sample identity are stored once on the binding.
    pub columns: MeshSamples,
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
/// Target and ordinary keyforms driven by a scene binding.
pub enum SceneTrack {
    /// Drive a warp transform with ordinary lattice shapes.
    Warp {
        /// Stable warp transform ID driven by this ordinary binding.
        target_id: TransformId,
        /// Ordered Warp shape records whose samples refer to this binding's active axes.
        keyforms: Vec<WarpKeyform>,
    },
    /// Drive a rotation transform with ordinary poses.
    Rotation {
        /// Stable rotation transform ID driven by this ordinary binding.
        target_id: TransformId,
        /// Ordered Rotation shape records whose samples refer to this binding's active axes.
        keyforms: Vec<RotationKeyform>,
    },
    /// Drive a Part with ordinary drawing-order samples.
    Part {
        /// Stable Part ID driven by this ordinary binding.
        target_id: PartId,
        /// Ordered Part shape records whose samples refer to this binding's active axes.
        keyforms: Vec<PartKeyform>,
    },
    /// Drive a bone's local pose before animation and constraints.
    Bone {
        /// Stable ID of the bone driven by this ordinary binding.
        target_id: String,
        /// Ordered local poses whose samples refer to this binding's active axes.
        keyforms: Vec<BoneKeyform>,
    },
}
impl SceneTrack {
    pub fn target_id(&self) -> &str {
        match self {
            Self::Warp { target_id, .. } | Self::Rotation { target_id, .. } => target_id.as_str(),
            Self::Part { target_id, .. } => target_id.as_str(),
            Self::Bone { target_id, .. } => target_id,
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::Warp { keyforms, .. } => keyforms.len(),
            Self::Rotation { keyforms, .. } => keyforms.len(),
            Self::Part { keyforms, .. } => keyforms.len(),
            Self::Bone { keyforms, .. } => keyforms.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn sample_ids(&self, index: usize) -> &[String] {
        match self {
            Self::Warp { keyforms, .. } => &keyforms[index].samples,
            Self::Rotation { keyforms, .. } => &keyforms[index].samples,
            Self::Part { keyforms, .. } => &keyforms[index].samples,
            Self::Bone { keyforms, .. } => &keyforms[index].samples,
        }
    }
    pub fn part_keyforms_mut(&mut self) -> Option<&mut Vec<PartKeyform>> {
        match self {
            Self::Part { keyforms, .. } => Some(keyforms),
            _ => None,
        }
    }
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
/// Ordinary parameter grid driving a Warp, Rotation, Part or Bone track.
pub struct SceneBinding {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// Ordered parameter axes; keyform coordinates follow this order and samples retain their
    /// own identities.
    pub axes: Vec<BindingAxis>,
    /// Typed keyform track; the track target determines shape
    /// interpretation.
    pub track: SceneTrack,
}
impl SceneBinding {
    pub fn target_id(&self) -> &str {
        self.track.target_id()
    }
}
/// Shared renderer attachment ceiling, also used by metadata-only observation estimates.
pub const OFFSCREEN_BUDGET_BYTES: i64 = 512 * 1024 * 1024;
