//! Serializable animation channels. Targets retain their authoring IDs after reordering.
use super::*;
use crate::{document::MotionPoint, SharedVec};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Skeletal channels owned by one MotionClipView. The binding name preserves lookup
/// of imported clips even after changing their display name.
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
pub struct SkeletalMotion {
    pub binding_name: String,
    pub channels: Arc<SkeletalChannels>,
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
#[serde(deny_unknown_fields)]
pub struct NumericCurve {
    pub initial: MotionPoint,
    pub segments: Arc<Vec<crate::document::MotionSegment>>,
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
pub struct BoundChannel {
    #[serde(default)]
    pub before_first: crate::function::BeforeFirst,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub initial_key_id: String,
    pub target: String,
    pub channel: Channel,
    pub curve: NumericCurve,
}

impl BoundChannel {
    pub fn keys(&self) -> impl Iterator<Item = (&str, MotionPoint)> {
        std::iter::once((self.initial_key_id.as_str(), self.curve.initial)).chain(
            self.curve
                .segments
                .iter()
                .map(|segment| (segment.end.id.as_str(), segment.end.point())),
        )
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum Channel {
    Bone(BoneChannel),
    Constraint(ConstraintChannel),
    SlotRed,
    SlotGreen,
    SlotBlue,
    SlotAlpha,
    SlotDarkRed,
    SlotDarkGreen,
    SlotDarkBlue,
}

impl Channel {
    /// Switches use stepped segments, even when a key is inserted between equal values.
    pub fn is_discrete(self) -> bool {
        match self {
            Self::Bone(channel) => channel.discrete(),
            Self::Constraint(channel) => channel.is_discrete(),
            _ => false,
        }
    }
}

/// Color or dark-tint channel written on a Slot.
#[derive(
    Clone,
    Copy,
    Debug,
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
pub enum SlotColorChannel {
    Red,
    Green,
    Blue,
    Alpha,
    DarkRed,
    DarkGreen,
    DarkBlue,
}

impl SlotColorChannel {
    pub const ALL: [Self; 7] = [
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Alpha,
        Self::DarkRed,
        Self::DarkGreen,
        Self::DarkBlue,
    ];
    pub fn from_channel(channel: Channel) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.into_channel() == channel)
    }
    pub fn available(self, slot: &super::Slot) -> bool {
        (self as usize) < 4 || slot.dark_color.is_some()
    }

    pub fn into_channel(self) -> Channel {
        match self {
            Self::Red => Channel::SlotRed,
            Self::Green => Channel::SlotGreen,
            Self::Blue => Channel::SlotBlue,
            Self::Alpha => Channel::SlotAlpha,
            Self::DarkRed => Channel::SlotDarkRed,
            Self::DarkGreen => Channel::SlotDarkGreen,
            Self::DarkBlue => Channel::SlotDarkBlue,
        }
    }

    pub fn setup_value(self, slot: &super::Slot) -> f32 {
        match self {
            Self::Red => slot.color[0],
            Self::Green => slot.color[1],
            Self::Blue => slot.color[2],
            Self::Alpha => slot.color[3],
            Self::DarkRed => slot.dark_color.map_or(0., |c| c[0]),
            Self::DarkGreen => slot.dark_color.map_or(0., |c| c[1]),
            Self::DarkBlue => slot.dark_color.map_or(0., |c| c[2]),
        }
    }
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
pub struct AttachmentTrack {
    #[serde(default)]
    pub id: String,
    pub slot: String,
    pub keys: Vec<AttachmentKey>,
}

impl AttachmentTrack {
    /// Last authored selection at or before clip-local time, including an explicit hide.
    pub fn key_at(&self, time: f32) -> Option<&AttachmentKey> {
        self.keys
            .partition_point(|k| k.time <= time)
            .checked_sub(1)
            .map(|i| &self.keys[i])
    }
}

#[derive(
    Clone, Debug, PartialEq, Serialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
pub struct DrawOrderKey {
    #[serde(default)]
    pub id: String,
    pub time: f32,
    /// Stepped draw_order values by Slot ID. Omitted slots use their setup value.
    pub values: BTreeMap<String, i32>,
    /// Stepped absolute priorities by independent Mesh ID. Omitted Meshes use their evaluated order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mesh_values: BTreeMap<String, i32>,
}

impl<'de> Deserialize<'de> for DrawOrderKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            id: String,
            time: f32,
            #[serde(flatten)]
            orders: Orders,
        }
        #[derive(Deserialize)]
        #[serde(untagged, deny_unknown_fields)]
        enum Orders {
            Numeric {
                values: BTreeMap<String, i32>,
                #[serde(default)]
                mesh_values: BTreeMap<String, i32>,
            },
            Legacy {
                slots: Vec<String>,
            },
        }
        let Wire { id, time, orders } = Wire::deserialize(deserializer)?;
        let (values, mesh_values) = match orders {
            Orders::Numeric {
                values,
                mesh_values,
            } => (values, mesh_values),
            Orders::Legacy { slots } => {
                let mut values = BTreeMap::new();
                for (rank, slot) in slots.into_iter().enumerate() {
                    if values.insert(slot, rank as i32).is_some() {
                        return Err(serde::de::Error::custom("Duplicate slot in draw order"));
                    }
                }
                (values, BTreeMap::new())
            }
        };
        Ok(Self {
            id,
            time,
            values,
            mesh_values,
        })
    }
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
#[serde(deny_unknown_fields)]
pub struct WarpKey {
    pub id: String,
    pub time: f32,
    pub rows: u32,
    pub columns: u32,
    /// Row-major local displacements, with one entry per lattice node.
    pub offsets: SharedVec<Vec2>,
    /// Optional authoring controller for this displacement lattice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bezier: Option<crate::warp_bezier::WarpBezier>,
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
pub struct DeformKey {
    #[serde(default)]
    pub id: String,
    pub time: f32,
    /// Sparse range in the flattened XY array for an attachment timeline.
    pub offset: usize,
    pub values: SharedVec<f32>,
    pub interpolation: Option<NumericCurve>,
    /// Mesh-local offsets addressed by stable vertex ID for a Mesh timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertex_offsets: Option<SharedVec<MeshVertexOffset>>,
    /// Bone-local offsets addressed by stable vertex and influence IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub influence_offsets: Option<SharedVec<MeshInfluenceOffset>>,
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
pub struct MeshInfluenceOffset {
    pub vertex_id: crate::model::VertexId,
    pub influence_id: u32,
    pub offset: crate::model::Vec2,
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
pub struct MeshVertexOffset {
    pub vertex_id: crate::model::VertexId,
    pub offset: crate::model::Vec2,
}

#[derive(
    Clone, Debug, PartialEq, Serialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
pub struct PhysicsResetKey {
    #[serde(default)]
    pub id: String,
    pub time: f32,
}

impl From<f32> for PhysicsResetKey {
    fn from(time: f32) -> Self {
        Self {
            id: String::new(),
            time,
        }
    }
}

impl<'de> Deserialize<'de> for PhysicsResetKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, deny_unknown_fields)]
        enum Wire {
            Key {
                #[serde(default)]
                id: String,
                time: f32,
            },
            Legacy(f32),
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Key { id, time } => Self { id, time },
            Wire::Legacy(time) => time.into(),
        })
    }
}

/// A time-ordered track with authored key identities.
#[derive(
    Clone, Debug, PartialEq, Serialize, zipzi_api_derive::ApiShape, zipzi_api_derive::BinaryWire,
)]
pub struct SkeletalKeyTrack<K> {
    #[serde(default)]
    pub id: String,
    pub keys: SharedVec<K>,
}

impl<K> SkeletalKeyTrack<K> {
    // An empty, unallocated draw-order track represents its absence.
    pub(crate) fn absent(&self) -> bool {
        self.id.is_empty() && self.keys.is_empty()
    }
}

impl<K> From<Vec<K>> for SkeletalKeyTrack<K> {
    fn from(keys: Vec<K>) -> Self {
        Self {
            id: String::new(),
            keys: keys.into(),
        }
    }
}

impl<K> Default for SkeletalKeyTrack<K> {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl<'de, K: Deserialize<'de>> Deserialize<'de> for SkeletalKeyTrack<K> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Read legacy arrays directly. Buffering an untagged enum would duplicate large
        // streams of sparse vertex offsets before converting them to their typed values.
        struct Visitor<K>(std::marker::PhantomData<K>);
        impl<'de, K: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<K> {
            type Value = SkeletalKeyTrack<K>;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a skeletal track or a legacy key array")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                access: A,
            ) -> Result<Self::Value, A::Error> {
                Vec::deserialize(serde::de::value::SeqAccessDeserializer::new(access))
                    .map(Into::into)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                access: A,
            ) -> Result<Self::Value, A::Error> {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Wire<K> {
                    #[serde(default)]
                    id: String,
                    keys: Vec<K>,
                }
                let Wire { id, keys } =
                    Wire::deserialize(serde::de::value::MapAccessDeserializer::new(access))?;
                Ok(SkeletalKeyTrack {
                    id,
                    keys: keys.into(),
                })
            }
        }
        deserializer.deserialize_any(Visitor(std::marker::PhantomData))
    }
}

pub trait SkeletalTimedKey {
    fn id(&self) -> &str;
    fn time(&self) -> f32;
    fn id_mut(&mut self) -> &mut String;
    fn timing_mut(&mut self) -> (&str, &mut f32);
}

macro_rules! timed_keys {
    ($($key:ty),+) => {$(
        impl SkeletalTimedKey for $key {
            fn id(&self) -> &str { &self.id }
            fn time(&self) -> f32 { self.time }
            fn id_mut(&mut self) -> &mut String { &mut self.id }
            fn timing_mut(&mut self) -> (&str, &mut f32) { (&self.id, &mut self.time) }
        }
    )+};
}
timed_keys!(
    AttachmentKey,
    DrawOrderKey,
    SequenceKey,
    DeformKey,
    WarpKey,
    PhysicsResetKey
);

impl<K: SkeletalTimedKey> SkeletalKeyTrack<K> {
    fn entries(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        track_entries(&self.id, self.keys.iter().map(SkeletalTimedKey::id))
    }

    fn assign_ids(&mut self, renew: bool, assign: &mut impl FnMut(&mut String))
    where
        K: Clone,
    {
        assign(&mut self.id);
        if renew || self.keys.iter().any(|key| key.id().is_empty()) {
            for key in &mut self.keys {
                assign(key.id_mut());
            }
        }
    }
}

#[derive(
    Clone,
    Debug,
    PartialEq,
    Default,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct SkeletalChannels {
    #[serde(default)]
    pub physics_resets: BTreeMap<String, SkeletalKeyTrack<PhysicsResetKey>>,
    pub scalars: Vec<BoundChannel>,
    pub attachments: Vec<AttachmentTrack>,
    #[serde(default, skip_serializing_if = "SkeletalKeyTrack::absent")]
    pub draw_order: SkeletalKeyTrack<DrawOrderKey>,
    #[serde(default)]
    pub sequences: BTreeMap<String, SkeletalKeyTrack<SequenceKey>>,
    #[serde(default)]
    pub warps: BTreeMap<String, SkeletalKeyTrack<WarpKey>>,
    #[serde(default)]
    pub deforms: BTreeMap<String, SkeletalKeyTrack<DeformKey>>,
    /// Source-space deforms, keyed by Mesh or Control ID, before native Mesh offsets.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_deforms: BTreeMap<String, SkeletalKeyTrack<DeformKey>>,
}

/// Interior time coordinates can reverse on exported cubic curves. Keep their source order.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct LegacyInterval {
    /// Stable endpoint identity. Deform interpolation samples have no editable identity.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_id: String,
    pub end: MotionPoint,
    pub stepped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interior: Vec<MotionPoint>,
    /// True for a native cubic in the channel projection. Historic intervals
    /// have ordered, equally spaced parameter samples instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continuous: bool,
    /// Original time/value controls. Interior samples are derived during playback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine_bezier: Option<[MotionPoint; 2]>,
}

/// The nine stored-precision points used by Spine scalar playback, in source order.
pub fn spine_bezier_samples(
    start: MotionPoint,
    [a, b]: [MotionPoint; 2],
    end: MotionPoint,
) -> impl Iterator<Item = MotionPoint> {
    (1..10).map(move |i| {
        let t = f64::from(i) / 10.;
        let u = 1. - t;
        let cubic = |start: f32, a: f32, b: f32, end: f32| {
            (u * u * u * f64::from(start)
                + 3. * u * u * t * f64::from(a)
                + 3. * u * t * t * f64::from(b)
                + t * t * t * f64::from(end)) as f32
        };
        MotionPoint {
            time: cubic(start.time, a.time, b.time, end.time),
            value: cubic(start.value, a.value, b.value, end.value),
        }
    })
}
/// Animatable bone-local channel on a skeletal scalar track.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum BoneChannel {
    /// Additive local pivot offset along X or Warp U (neutral 0.0).
    X,
    /// Additive local pivot offset along Y or Warp V (neutral 0.0).
    Y,
    /// Additive bone-local rotation offset in degrees (neutral 0.0).
    Rotation,
    /// Bone-local X scale multiplier (neutral 1.0).
    ScaleX,
    /// Bone-local Y scale multiplier (neutral 1.0).
    ScaleY,
    /// Additive bone-local X shear offset in degrees (neutral 0.0).
    ShearX,
    /// Additive bone-local Y shear offset in degrees (neutral 0.0).
    ShearY,
    /// Select X reflection with a stepped 0 or 1.
    ReflectX,
    /// Select Y reflection with a stepped 0 or 1.
    ReflectY,
    /// Local opacity before ancestor composition.
    Opacity,
    /// Red component of the local multiply color.
    MultiplyRed,
    /// Green component of the local multiply color.
    MultiplyGreen,
    /// Blue component of the local multiply color.
    MultiplyBlue,
    /// Red component of the local screen color.
    ScreenRed,
    /// Green component of the local screen color.
    ScreenGreen,
    /// Blue component of the local screen color.
    ScreenBlue,
}

impl BoneChannel {
    pub const ALL: [Self; 16] = [
        Self::X,
        Self::Y,
        Self::Rotation,
        Self::ScaleX,
        Self::ScaleY,
        Self::ShearX,
        Self::ShearY,
        Self::ReflectX,
        Self::ReflectY,
        Self::Opacity,
        Self::MultiplyRed,
        Self::MultiplyGreen,
        Self::MultiplyBlue,
        Self::ScreenRed,
        Self::ScreenGreen,
        Self::ScreenBlue,
    ];

    pub fn appearance(self) -> Option<crate::document::MeshAppearanceChannel> {
        use crate::document::MeshAppearanceChannel as A;
        Some(match self {
            Self::Opacity => A::Opacity,
            Self::MultiplyRed => A::MultiplyRed,
            Self::MultiplyGreen => A::MultiplyGreen,
            Self::MultiplyBlue => A::MultiplyBlue,
            Self::ScreenRed => A::ScreenRed,
            Self::ScreenGreen => A::ScreenGreen,
            Self::ScreenBlue => A::ScreenBlue,
            _ => return None,
        })
    }
    pub const fn discrete(self) -> bool {
        matches!(self, Self::ReflectX | Self::ReflectY)
    }
    pub const fn port(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Rotation => "rotation",
            Self::ScaleX => "scale_x",
            Self::ScaleY => "scale_y",
            Self::ShearX => "shear_x",
            Self::ShearY => "shear_y",
            Self::ReflectX => "reflect_x",
            Self::ReflectY => "reflect_y",
            Self::Opacity => "opacity",
            Self::MultiplyRed => "multiply_r",
            Self::MultiplyGreen => "multiply_g",
            Self::MultiplyBlue => "multiply_b",
            Self::ScreenRed => "screen_r",
            Self::ScreenGreen => "screen_g",
            Self::ScreenBlue => "screen_b",
        }
    }
    pub fn value(self, local: BoneLocal) -> f32 {
        match self {
            Self::X => local.x as f32,
            Self::Y => local.y as f32,
            Self::ReflectX => f32::from(local.reflect_x),
            Self::ReflectY => f32::from(local.reflect_y),
            Self::Rotation => local.rotation,
            Self::ScaleX => local.scale_x,
            Self::ScaleY => local.scale_y,
            Self::ShearX => local.shear_x,
            Self::ShearY => local.shear_y,
            ch => ch.appearance().unwrap().get(local.appearance),
        }
    }

    fn mix_mode(self) -> crate::function::MixMode {
        crate::function::Contribution::bone(self)
            .mix_mode()
            .expect("bone channel composition")
    }

    pub fn neutral(self) -> f32 {
        if self.discrete() {
            0.
        } else {
            self.mix_mode().neutral()
        }
    }

    pub fn compose(self, base: f32, contribution: f32) -> f32 {
        self.compose_weighted(base, contribution, 1.)
    }

    pub fn compose_weighted(self, base: f32, contribution: f32, weight: f32) -> f32 {
        if self.discrete() {
            return if weight >= 0.5 { contribution } else { base };
        }
        self.mix_mode().apply(base, contribution, weight)
    }

    pub fn contribution(self, base: f32, local: f32) -> Option<f32> {
        use crate::function::MixMode;
        if self.discrete() {
            return (local == 0. || local == 1.).then_some(local);
        }
        let raw = match self.mix_mode() {
            MixMode::Multiply => local / base,
            MixMode::Additive => local - base,
            MixMode::Override => local,
        };
        raw.is_finite().then_some(raw)
    }

    pub fn apply(self, local: &mut BoneLocal, value: f32) {
        match self {
            Self::X => local.x += f64::from(value),
            Self::Y => local.y += f64::from(value),
            _ => self.set(local, self.compose(self.value(*local), value)),
        }
    }

    pub fn set(self, local: &mut BoneLocal, value: f32) {
        let field = match self {
            Self::X => return local.x = f64::from(value),
            Self::Y => return local.y = f64::from(value),
            Self::ReflectX => return local.reflect_x = value != 0.,
            Self::ReflectY => return local.reflect_y = value != 0.,
            Self::Rotation => &mut local.rotation,
            Self::ScaleX => &mut local.scale_x,
            Self::ScaleY => &mut local.scale_y,
            Self::ShearX => &mut local.shear_x,
            Self::ShearY => &mut local.shear_y,
            ch => ch.appearance().unwrap().get_mut(&mut local.appearance),
        };
        *field = value;
    }
}

#[derive(
    Serialize,
    Deserialize,
    Debug,
    Clone,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct AttachmentKey {
    #[serde(default)]
    pub id: String,
    pub time: f32,
    pub placeholder_id: Option<String>,
}

#[derive(
    Serialize,
    Deserialize,
    Debug,
    Clone,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SkeletalEvent {
    pub time: f32,
    pub name: String,
    pub int: i32,
    pub float: f32,
    pub string: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<f32>,
}

#[derive(
    Serialize,
    Deserialize,
    Debug,
    Clone,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(deny_unknown_fields)]
pub struct SkeletalEventPayload {
    pub int: i32,
    pub float: f32,
    pub string: String,
    pub audio: Option<String>,
    pub volume: Option<f32>,
    pub balance: Option<f32>,
    /// Preserve the original delivery path of an unmatched legacy rig event.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_direct_only: bool,
    /// Source order for legacy events at equal times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_order: Option<usize>,
}

impl SkeletalEvent {
    pub fn into_motion_event(
        self,
        id: String,
        legacy_direct_only: bool,
    ) -> crate::document::MotionEvent {
        crate::document::MotionEvent {
            id,
            time: self.time,
            value: self.name,
            extensions: Default::default(),
            skeletal: Some(SkeletalEventPayload {
                int: self.int,
                float: self.float,
                string: self.string,
                audio: self.audio,
                volume: self.volume,
                balance: self.balance,
                legacy_direct_only,
                legacy_order: None,
            }),
        }
    }

    pub fn from_motion_event(event: &crate::document::MotionEvent) -> Option<Self> {
        let payload = event.skeletal.as_ref()?;
        Some(Self {
            time: event.time,
            name: event.value.clone(),
            int: payload.int,
            float: payload.float,
            string: payload.string.clone(),
            audio: payload.audio.clone(),
            volume: payload.volume,
            balance: payload.balance,
        })
    }
}

/// Image playback between sequence keys. Hold selects a frame. Once stops
/// at the end, Loop wraps and Pingpong bounces without repeating endpoints.
/// Reverse variants start at the last image before applying the step offset.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(rename_all = "camelCase")]
pub enum SequenceMode {
    /// Display the indexed frame until the next key.
    #[default]
    Hold,
    /// Advance to the last frame and stay there.
    Once,
    /// Advance and wrap to the first frame.
    Loop,
    /// Alternate directions without repeating either endpoint.
    Pingpong,
    /// Count back from the last frame and stop at the first.
    OnceReverse,
    /// Count back from the last frame and wrap.
    LoopReverse,
    /// Bounce starting at the last frame.
    PingpongReverse,
}

/// One mesh playback key. Before the first key the track contributes no frame.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SequenceKey {
    /// Stable key ID.
    #[serde(default)]
    pub id: String,
    /// Absolute clip-local seconds. Divide an author frame by the motion FPS.
    pub time: f32,
    /// Playback within this key's interval, independent of motion looping.
    pub mode: SequenceMode,
    /// Zero-based frame for Hold. Other modes start this many steps into playback.
    pub index: usize,
    /// Seconds per image. Use 0 for Hold and a positive interval such as 1/12 for playback.
    pub delay: f32,
}

/// Image and vertex data for one frame of a mesh sequence.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SequenceFrame {
    /// ID of the image asset for this frame.
    pub asset: String,
    /// Texture coordinates in mesh vertex order.
    pub uvs: Vec<Vec2>,
    /// Optional replacement positions in mesh vertex order.
    pub positions: Option<Vec<Vec2>>,
}
/// Ordered images on an independent mesh or a mesh in a slot.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct AttachmentSequence {
    /// Zero-based frame index selected in the setup pose.
    pub setup: usize,
    /// Frame data in playback order.
    pub frames: Vec<SequenceFrame>,
}

fn track_entries<'a>(
    track: &'a str,
    keys: impl Iterator<Item = &'a str>,
) -> impl Iterator<Item = (&'a str, Option<&'a str>)> {
    std::iter::once((track, None)).chain(keys.map(move |key| (track, Some(key))))
}

impl SkeletalChannels {
    /// Yields each track followed by its keys, including tracks with no keys.
    pub fn timeline_entries(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.scalar_and_attachment_entries()
            .chain(
                self.physics_resets
                    .values()
                    .flat_map(SkeletalKeyTrack::entries),
            )
            .chain(
                (!self.draw_order.absent())
                    .then_some(&self.draw_order)
                    .into_iter()
                    .flat_map(SkeletalKeyTrack::entries),
            )
            .chain(self.sequences.values().flat_map(SkeletalKeyTrack::entries))
            .chain(self.warps.values().flat_map(SkeletalKeyTrack::entries))
            .chain(
                self.deforms
                    .values()
                    .chain(self.source_deforms.values())
                    .flat_map(SkeletalKeyTrack::entries),
            )
    }

    pub fn timeline_ids(&self) -> impl Iterator<Item = &str> {
        self.timeline_entries()
            .map(|(track, key)| key.unwrap_or(track))
    }

    pub fn scalar_and_attachment_ids(&self) -> impl Iterator<Item = &str> {
        self.scalar_and_attachment_entries()
            .map(|(track, key)| key.unwrap_or(track))
    }

    fn scalar_and_attachment_entries(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.scalars
            .iter()
            .flat_map(|track| track_entries(&track.id, track.keys().map(|(id, _)| id)))
            .chain(self.attachments.iter().flat_map(|track| {
                track_entries(&track.id, track.keys.iter().map(|key| key.id.as_str()))
            }))
    }

    pub fn assign_timeline_ids(&mut self, renew: bool, mut allocate: impl FnMut() -> String) {
        let mut assign = |id: &mut String| {
            if renew || id.is_empty() {
                *id = allocate();
            }
        };
        for track in &mut self.scalars {
            assign(&mut track.id);
            assign(&mut track.initial_key_id);
            if renew
                || track
                    .curve
                    .segments
                    .iter()
                    .any(|segment| segment.end.id.is_empty())
            {
                for segment in Arc::make_mut(&mut track.curve.segments) {
                    assign(&mut segment.end.id);
                }
            }
        }
        for track in &mut self.attachments {
            assign(&mut track.id);
            for key in &mut track.keys {
                assign(&mut key.id);
            }
        }
        for track in self.physics_resets.values_mut() {
            track.assign_ids(renew, &mut assign);
        }
        if !self.draw_order.absent() {
            self.draw_order.assign_ids(renew, &mut assign);
        }
        for track in self.warps.values_mut() {
            track.assign_ids(renew, &mut assign);
        }
        for track in self.sequences.values_mut() {
            track.assign_ids(renew, &mut assign);
        }
        for track in self
            .deforms
            .values_mut()
            .chain(self.source_deforms.values_mut())
        {
            track.assign_ids(renew, &mut assign);
        }
    }

    /// Enumerate tracks that require native pose evaluation, including Mesh tracks without a rig.
    /// Draw order belongs to the whole motion and has no single target object.
    pub fn pose_track_targets(&self) -> impl Iterator<Item = (&'static str, &str, Option<&str>)> {
        self.scalars
            .iter()
            .map(|track| {
                let kind = match track.channel {
                    Channel::Bone(_) => "bone",
                    Channel::Constraint(_) => "constraint",
                    _ => "slot color",
                };
                (kind, track.id.as_str(), Some(track.target.as_str()))
            })
            .chain(
                self.attachments
                    .iter()
                    .map(|t| ("attachment switch", t.id.as_str(), Some(t.slot.as_str()))),
            )
            .chain(
                self.warps
                    .iter()
                    .map(|(target, t)| ("warp points", t.id.as_str(), Some(target.as_str()))),
            )
            .chain(
                self.deforms
                    .iter()
                    .chain(&self.source_deforms)
                    .map(|(target, t)| ("deform", t.id.as_str(), Some(target.as_str()))),
            )
            .chain(
                self.sequences
                    .iter()
                    .map(|(target, t)| ("sequence", t.id.as_str(), Some(target.as_str()))),
            )
            .chain(
                self.physics_resets
                    .iter()
                    .map(|(target, t)| ("physics reset", t.id.as_str(), Some(target.as_str()))),
            )
            .chain((!self.draw_order.keys.is_empty()).then_some((
                "draw order",
                self.draw_order.id.as_str(),
                None,
            )))
    }

    pub fn has_pose_channels(&self) -> bool {
        self.pose_track_targets().next().is_some()
    }

    pub fn duration(&self) -> f32 {
        self.tracks()
            .filter_map(|track| track.keys().next_back())
            .map(|key| key.time)
            .fold(0., f32::max)
    }
}

impl WarpKey {
    /// Before the first key the track is inactive. Between keys interpolate
    /// displacements in the deformer parent's local space.
    pub fn sample(keys: &[Self], time: f32) -> Option<Vec<Vec2>> {
        let i = keys.partition_point(|k| k.time <= time);
        let left = keys.get(i.checked_sub(1)?)?;
        let Some(right) = keys.get(i).filter(|_| time != left.time) else {
            return Some(left.offsets.to_vec());
        };
        let t = (time - left.time) / (right.time - left.time);
        Some(
            left.offsets
                .iter()
                .zip(right.offsets.iter())
                .map(|(a, b)| Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t))
                .collect(),
        )
    }
}
