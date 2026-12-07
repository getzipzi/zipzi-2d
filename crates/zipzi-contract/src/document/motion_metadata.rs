use super::MotionSourceRange;
use crate::{
    api_shape::{ApiShape, Shape},
    binary_wire::{self, Reader, WireError, WireRead, WireWrite},
};
use serde::{ser::SerializeMap, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::{borrow::Cow, collections::BTreeMap, io::Write, ops::Bound::*};

const SOURCE_RANGE: &str = "ZipziSourceKeyRange";
type MetadataWire = BTreeMap<String, Value>;

/// Motion metadata with typed bounds and the existing map representation on disk and wire.
#[derive(Debug, Clone, Default)]
pub struct MotionMetadata {
    opaque: MetadataWire,
    source_range: Option<SourceKeyRange>,
}

#[derive(Debug, Clone)]
enum SourceKeyRange {
    Authored(MotionSourceRange),
    // Keep the received representation for existing opaque content hashes. A malformed
    // record remains distinguishable from an omitted range until domain validation.
    Decoded {
        value: Option<MotionSourceRange>,
        wire: Value,
    },
}

impl MotionMetadata {
    pub fn source_key_range(&self) -> Option<MotionSourceRange> {
        match self.source_range.as_ref()? {
            SourceKeyRange::Authored(value) => Some(*value),
            SourceKeyRange::Decoded { value, .. } => *value,
        }
    }

    pub fn has_malformed_source_key_range(&self) -> bool {
        matches!(
            self.source_range,
            Some(SourceKeyRange::Decoded { value: None, .. })
        )
    }

    pub(super) fn set_source_key_range(&mut self, range: MotionSourceRange) {
        self.source_range = Some(SourceKeyRange::Authored(range));
    }

    pub fn opaque_fields(&self) -> &BTreeMap<String, Value> {
        &self.opaque
    }

    pub(super) fn opaque_fields_mut(&mut self) -> &mut BTreeMap<String, Value> {
        &mut self.opaque
    }

    pub fn decoded_source_range_payload(&self) -> Option<&Value> {
        match self.source_range.as_ref()? {
            SourceKeyRange::Decoded { wire, .. } => Some(wire),
            SourceKeyRange::Authored(_) => None,
        }
    }

    fn wire_range(&self) -> Option<Cow<'_, Value>> {
        Some(match self.source_range.as_ref()? {
            SourceKeyRange::Authored(value) => {
                Cow::Owned(serde_json::json!({"start": value.start, "end": value.end}))
            }
            SourceKeyRange::Decoded { wire, .. } => Cow::Borrowed(wire),
        })
    }

    fn wire_entries(&self) -> impl Iterator<Item = (&str, Cow<'_, Value>)> {
        fn borrow<'a>((key, value): (&'a String, &'a Value)) -> (&'a str, Cow<'a, Value>) {
            (key.as_str(), Cow::Borrowed(value))
        }
        self.opaque
            .range::<str, _>((Unbounded, Excluded(SOURCE_RANGE)))
            .map(borrow)
            .chain(self.wire_range().map(|value| (SOURCE_RANGE, value)))
            .chain(
                self.opaque
                    .range::<str, _>((Excluded(SOURCE_RANGE), Unbounded))
                    .map(borrow),
            )
    }

    fn wire_len(&self) -> usize {
        self.opaque.len() + usize::from(self.source_range.is_some())
    }
}

impl From<MetadataWire> for MotionMetadata {
    fn from(mut opaque: MetadataWire) -> Self {
        let source_range = opaque
            .remove(SOURCE_RANGE)
            .map(|wire| SourceKeyRange::Decoded {
                value: MotionSourceRange::deserialize(&wire).ok(),
                wire,
            });
        Self {
            opaque,
            source_range,
        }
    }
}

impl PartialEq for MotionMetadata {
    fn eq(&self, other: &Self) -> bool {
        self.opaque == other.opaque
            && match (&self.source_range, &other.source_range) {
                (Some(SourceKeyRange::Authored(a)), Some(SourceKeyRange::Authored(b))) => a == b,
                _ => self.wire_range() == other.wire_range(),
            }
    }
}

impl Serialize for MotionMetadata {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.wire_len()))?;
        for (key, value) in self.wire_entries() {
            map.serialize_entry(key, value.as_ref())?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for MotionMetadata {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        MetadataWire::deserialize(deserializer).map(Self::from)
    }
}

impl ApiShape for MotionMetadata {
    fn api_shape() -> Shape {
        MetadataWire::api_shape()
    }
}

impl WireWrite for MotionMetadata {
    const SIGNATURE: u128 = MetadataWire::SIGNATURE;

    fn encode<W: Write>(&self, out: &mut W) -> binary_wire::Result<()> {
        u32::try_from(self.wire_len())
            .map_err(|_| WireError("Binary map too large"))?
            .encode(out)?;
        for (key, value) in self.wire_entries() {
            key.encode(out)?;
            value.as_ref().encode(out)?;
        }
        Ok(())
    }

    fn expansion_bytes(&self) -> usize {
        self.wire_entries().fold(128usize, |size, (key, value)| {
            size.saturating_add(key.expansion_bytes())
                .saturating_add(value.as_ref().expansion_bytes())
                .saturating_add(128)
        })
    }
}

impl WireRead for MotionMetadata {
    fn input_cost(input: &mut Reader<'_>) -> binary_wire::Result<usize> {
        MetadataWire::input_cost(input)
    }

    fn decode(input: &mut Reader<'_>) -> binary_wire::Result<Self> {
        MetadataWire::decode(input).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn source_bounds_keep_legacy_json_and_binary_map_representation() {
        for (wire_range, expected) in [
            (
                json!({"start": -1, "end": 2.125000001}),
                Some(MotionSourceRange {
                    start: -1.,
                    end: 2.125,
                }),
            ),
            (json!("invalid"), None),
        ] {
            let wire = MetadataWire::from([
                ("Format".into(), json!({"unknown": 3})),
                (SOURCE_RANGE.into(), wire_range),
                ("custom".into(), json!([1, 2])),
            ]);
            let json = serde_json::to_string(&wire).unwrap();
            let metadata: MotionMetadata = serde_json::from_str(&json).unwrap();
            assert_eq!(metadata.source_key_range(), expected);
            assert_eq!(
                metadata.has_malformed_source_key_range(),
                expected.is_none()
            );
            assert_eq!(serde_json::to_string(&metadata).unwrap(), json);

            let mut bytes = Vec::new();
            wire.encode(&mut bytes).unwrap();
            let mut reader = Reader::new(&bytes).unwrap();
            assert_eq!(MotionMetadata::decode(&mut reader).unwrap(), metadata);
            reader.finish().unwrap();
            let mut output = Vec::new();
            metadata.encode(&mut output).unwrap();
            assert_eq!(output, bytes);
        }
        assert_eq!(MotionMetadata::SIGNATURE, MetadataWire::SIGNATURE);
    }
}
