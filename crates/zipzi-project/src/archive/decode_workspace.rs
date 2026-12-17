//! Admission estimate for the native document JSON decoder.
//!
//! This is a calibrated heap estimate, not an allocator-enforced hard bound.
//! It includes the input Vec, duplicate-key syntax checking, serde's temporary
//! representations (including flatten/untagged content), typed wire records and
//! conversion to OwnedDocument. ZIP indexes and PNG decoding are charged elsewhere.
//! The reader separately admits retained-model storage before freezing.
//!
//! Coefficients include collection spare capacity and overlapping representations:
//! - strings: four additional bytes per encoded byte for decoded storage, parser
//!   scratch, temporary content and the owned copy; escapes cannot expand UTF-8
//!   beyond their encoded length;
//! - arrays: initial collection allocation; commas charge subsequent elements;
//! - objects: fixed typed-record / initial map-node overhead;
//! - members: keys, map slots, duplicate-key sets and serde content;
//! - elements: numeric/value slots and Vec growth across temporary representations.
//!   On 64-bit builds an opaque numeric array can simultaneously retain serde
//!   content plus the old/new output Vec capacities: roughly five 32-byte slots
//!   per element just above a power of two. Round up to 192 bytes, not 96.
//! Current motion records use typed fields and bounded enum payloads. Skeletal
//! scalar tracks also buffer serde content while reading the tagged track.
//! Their typed curves carry an allowance for that content and the decoded
//! vectors. The legacy v22 conversion and opaque JSON keep the generic rate.
//!
//! These allowances are intentionally rounded, not Rust type-size promises. The
//! tests measure requested live heap bytes with System allocation forwarding over
//! numeric, string, metadata, geometry, keyform, motion and rejected inputs at
//! multiple sizes. Recalibrate when the codec, serde or collection layout changes.
//! They do not measure allocator bookkeeping, RSS, stacks or other threads.
use super::{check, Result};

const STRING_BYTE_ALLOWANCE: usize = 4;
const ARRAY_ALLOWANCE: usize = 128;
const OBJECT_ALLOWANCE: usize = 768;
const ELEMENT_ALLOWANCE: usize = 192;
const MEMBER_ALLOWANCE: usize = 192;
const MOTION_OBJECT_ALLOWANCE: usize = 128;
const MOTION_SLOT_ALLOWANCE: usize = 64;
const SKELETAL_SCALAR_OBJECT_ALLOWANCE: usize = 256;
const SKELETAL_SCALAR_SLOT_ALLOWANCE: usize = 96;

// Frozen roots, record directories, identity indexes and validation scratch have
// a fixed cost even for a nearly empty document. Scaling only the decoded model
// misses that cost (the small calibration fixture peaks at ~6 KiB vs ~4.7 KiB).
const FREEZE_FIXED_ALLOWANCE: usize = 16 << 10;

pub(super) fn document_freeze_workspace(document: &crate::codec::DecodedState) -> usize {
    let migration_bytes = document.migration.as_ref().map_or(0, |migration| {
        let header_bytes = migration.retired_rig_id.capacity().saturating_add(
            migration
                .diagnostics
                .capacity()
                .saturating_mul(size_of::<crate::ResourceDiagnostic>()),
        );
        migration
            .diagnostics
            .iter()
            .fold(header_bytes, |bytes, diagnostic| {
                bytes
                    .saturating_add(diagnostic.asset_id.capacity())
                    .saturating_add(diagnostic.code.capacity())
                    .saturating_add(diagnostic.message.capacity())
            })
    });
    document
        .model
        .estimated_bytes()
        .saturating_mul(3)
        .saturating_add(FREEZE_FIXED_ALLOWANCE)
        .saturating_add(migration_bytes)
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Generic,
    Project,
    Version,
    Document,
    AnimationAssets,
    FunctionGraph,
    Definitions,
    Definition,
    TimelineScalar,
    Motions,
    Motion,
    Tracks,
    Track,
    Segments,
    Segment,
    Target,
    Key,
    Curve,
    Point,
    ScalarCurve,
    ScalarSegments,
    ScalarSegment,
    ScalarPoints,
    FrameStep,
    Scalar,
}

impl Shape {
    fn field(self, key: &[u8]) -> Self {
        use Shape::*;
        match (self, key) {
            (Project, b"format_version") => Version,
            (Project, b"document") => Document,
            (Document, b"function_graph") => FunctionGraph,
            (FunctionGraph, b"functions") => Definitions,
            (Definitions, _) => Definition,
            (Definition, b"scalar") => TimelineScalar,
            (TimelineScalar, b"curve") => ScalarCurve,
            (Document, b"animation_assets") => AnimationAssets,
            (Document | AnimationAssets, b"motions") => Motions,
            (Motion, b"tracks") => Tracks,
            (Track | Definition, b"segments") => Segments,
            (Track, b"curve") => ScalarCurve,
            (Track | Definition, b"initial") | (Segment, b"end") => Key,
            (Track, b"target") => Target,
            (Segment, b"curve") => Curve,
            (Segment, b"frame_step") => FrameStep,
            (Curve, b"control1" | b"control2")
            | (ScalarCurve, b"initial")
            | (ScalarSegment, b"end") => Point,
            (ScalarCurve, b"segments") => ScalarSegments,
            (ScalarSegment, b"interior" | b"spine_bezier") => ScalarPoints,
            (
                Motion,
                b"id"
                | b"name"
                | b"duration"
                | b"fps"
                | b"looping"
                | b"restricted_beziers"
                | b"fade_in"
                | b"fade_out"
                | b"opaque_source_content_hash",
            )
            | (Track, b"id" | b"fade_in" | b"fade_out")
            | (Target, b"kind" | b"runtime_id" | b"parameter_id" | b"part_id" | b"category")
            | (Key, b"id" | b"time" | b"value")
            | (Curve, b"kind" | b"preset")
            | (ScalarSegment, b"key_id" | b"stepped")
            | (Point, b"time" | b"value")
            | (FrameStep, b"kind" | b"frames") => Scalar,
            _ => Generic,
        }
    }

    fn array_element(self) -> Self {
        match self {
            Self::Motions => Self::Motion,
            Self::Tracks => Self::Track,
            Self::Segments => Self::Segment,
            Self::ScalarSegments => Self::ScalarSegment,
            Self::ScalarPoints => Self::Point,
            _ => Self::Generic,
        }
    }

    fn motion_object(self) -> bool {
        matches!(
            self,
            Self::Motion
                | Self::Track
                | Self::Segment
                | Self::Target
                | Self::Key
                | Self::Curve
                | Self::Point
                | Self::ScalarCurve
                | Self::ScalarSegment
                | Self::FrameStep
        )
    }
}

#[derive(Clone, Copy)]
struct Scope {
    object: Shape,
    next: Shape,
    reading_key: bool,
    skeletal_scalar: bool,
}

impl Scope {
    const GENERIC: Self = Self {
        object: Shape::Generic,
        next: Shape::Generic,
        reading_key: false,
        skeletal_scalar: false,
    };
    const ROOT: Self = Self {
        next: Shape::Project,
        ..Self::GENERIC
    };

    fn open(self, opener: u8) -> Self {
        let shape = self.next;
        let skeletal_scalar = self.skeletal_scalar || shape == Shape::ScalarCurve;
        if opener == b'[' {
            return Self {
                next: shape.array_element(),
                skeletal_scalar,
                ..Self::GENERIC
            };
        }
        if shape.motion_object()
            || matches!(
                shape,
                Shape::Project
                    | Shape::Document
                    | Shape::AnimationAssets
                    | Shape::FunctionGraph
                    | Shape::Definitions
                    | Shape::Definition
                    | Shape::TimelineScalar
            )
        {
            return Self {
                object: shape,
                reading_key: true,
                skeletal_scalar,
                ..Self::GENERIC
            };
        }
        Self::GENERIC
    }

    fn motion_slot(self) -> bool {
        (self.object.motion_object() && self.next != Shape::Generic)
            || (self.object == Shape::Generic
                && matches!(
                    self.next,
                    Shape::Motion
                        | Shape::Track
                        | Shape::Segment
                        | Shape::ScalarSegment
                        | Shape::Point
                ))
    }

    fn slot_savings(self, generic: usize) -> usize {
        generic
            - if self.skeletal_scalar {
                SKELETAL_SCALAR_SLOT_ALLOWANCE
            } else {
                MOTION_SLOT_ALLOWANCE
            }
    }
}

fn document_version(rest: &[u8]) -> Option<u64> {
    let digits = rest
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .take(20)
        .count();
    let version = std::str::from_utf8(&rest[..digits])
        .ok()
        .and_then(|v| v.parse().ok());
    version.filter(|_| {
        rest.get(digits)
            .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b',' | b'}'))
    })
}

pub(super) fn document_decode_workspace(
    bytes: &[u8],
    keep_going: &mut impl FnMut() -> bool,
) -> Result<usize> {
    // Include the input and additional storage for string decoding and copies.
    // Container and member costs cover collection capacity, growth and temporary
    // serde values. Numeric text only needs the input and its value slots.
    // Scan without allocating before the syntax checker or typed decoder runs.
    let mut workspace = bytes.len();
    let mut motion_savings: usize = 0;
    let mut skeletal_savings: usize = 0;
    // Only the path through the motion control point needs tracking. Deeper
    // containers are generic and still contribute all of their structural costs.
    let mut parents = [Scope::GENERIC; 12];
    let mut scope = Scope::ROOT;
    let mut depth: usize = 0;
    let mut version = None;
    let mut grouped_assets = false;
    let mut flat_motions = false;
    let mut function_graph = false;
    let mut reading_version = false;
    let mut string_start: Option<usize> = None;
    let mut escaped = false;
    const CHUNK_BYTES: usize = 64 << 10;
    for (chunk_index, chunk) in bytes.chunks(CHUNK_BYTES).enumerate() {
        check(keep_going)?;
        for (offset, &byte) in chunk.iter().enumerate() {
            if let Some(start) = string_start {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    let position = chunk_index * CHUNK_BYTES + offset;
                    workspace = workspace.saturating_add(
                        (position - start + 1).saturating_mul(STRING_BYTE_ALLOWANCE),
                    );
                    string_start = None;
                    if scope.reading_key {
                        scope.next = scope.object.field(&bytes[start..position]);
                        function_graph |= scope.next == Shape::FunctionGraph;
                        grouped_assets |= scope.next == Shape::AnimationAssets;
                        flat_motions |=
                            scope.object == Shape::Document && scope.next == Shape::Motions;
                        scope.reading_key = false;
                    }
                }
                continue;
            }
            if reading_version && !byte.is_ascii_whitespace() {
                let position = chunk_index * CHUNK_BYTES + offset;
                version = document_version(&bytes[position..]);
                reading_version = false;
            }
            let mut saving = 0;
            let overhead = match byte {
                b'"' => {
                    string_start = Some(chunk_index * CHUNK_BYTES + offset + 1);
                    continue;
                }
                b'[' | b'{' => {
                    if let Some(parent) = parents.get_mut(depth) {
                        *parent = scope;
                    }
                    depth += 1;
                    scope = scope.open(byte);
                    if byte == b'[' {
                        ARRAY_ALLOWANCE
                    } else {
                        if scope.object.motion_object() {
                            saving = OBJECT_ALLOWANCE
                                - if scope.skeletal_scalar {
                                    SKELETAL_SCALAR_OBJECT_ALLOWANCE
                                } else {
                                    MOTION_OBJECT_ALLOWANCE
                                };
                        }
                        OBJECT_ALLOWANCE
                    }
                }
                b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    scope = parents.get(depth).copied().unwrap_or(Scope::GENERIC);
                    continue;
                }
                b',' => {
                    if scope.motion_slot() {
                        saving = scope.slot_savings(ELEMENT_ALLOWANCE);
                    }
                    if scope.object != Shape::Generic {
                        scope.next = Shape::Generic;
                        scope.reading_key = true;
                    }
                    ELEMENT_ALLOWANCE
                }
                b':' => {
                    reading_version = scope.next == Shape::Version;
                    if scope.object.motion_object() && scope.next != Shape::Generic {
                        saving = scope.slot_savings(MEMBER_ALLOWANCE);
                    }
                    MEMBER_ALLOWANCE
                }
                _ => continue,
            };
            if saving != 0 {
                let total = if scope.skeletal_scalar {
                    &mut skeletal_savings
                } else {
                    &mut motion_savings
                };
                *total = total.saturating_add(saving);
            }
            workspace = workspace.saturating_add(overhead);
        }
    }
    if let Some(start) = string_start {
        workspace =
            workspace.saturating_add((bytes.len() - start).saturating_mul(STRING_BYTE_ALLOWANCE));
    }
    // Only discount motion data reached through the typed path for its version.
    let typed_motions = match version {
        Some(23..=38) => !flat_motions && !function_graph,
        Some(39 | 41..=crate::codec::LAST_LEGACY_DOCUMENT_VERSION) => {
            !grouped_assets && !function_graph
        }
        Some(
            crate::codec::FUNCTION_DOCUMENT_VERSION
            | crate::codec::CALLABLE_DOCUMENT_VERSION
            | crate::codec::CONTROL_DOCUMENT_VERSION
            | crate::codec::STAGE_DOCUMENT_VERSION
            | crate::codec::SCALAR_DOCUMENT_VERSION
            | crate::codec::GRID_DOCUMENT_VERSION
            | crate::codec::DELTA_MIX_DOCUMENT_VERSION
            | crate::codec::CONSTRAINT_INPUT_DOCUMENT_VERSION
            | crate::codec::AUTO_DRIVE_DOCUMENT_VERSION,
        ) => !grouped_assets && !flat_motions && function_graph,
        _ => false,
    };
    Ok(if typed_motions && workspace != usize::MAX {
        let skeletal_savings = if matches!(
            version,
            Some(
                43..=crate::codec::LAST_LEGACY_DOCUMENT_VERSION
                    | crate::codec::FUNCTION_DOCUMENT_VERSION
                    | crate::codec::CALLABLE_DOCUMENT_VERSION
                    | crate::codec::CONTROL_DOCUMENT_VERSION
                    | crate::codec::STAGE_DOCUMENT_VERSION
                    | crate::codec::SCALAR_DOCUMENT_VERSION
                    | crate::codec::GRID_DOCUMENT_VERSION
                    | crate::codec::DELTA_MIX_DOCUMENT_VERSION
                    | crate::codec::CONSTRAINT_INPUT_DOCUMENT_VERSION
                    | crate::codec::AUTO_DRIVE_DOCUMENT_VERSION
            )
        ) {
            skeletal_savings
        } else {
            0
        };
        workspace - motion_savings - skeletal_savings
    } else {
        workspace
    })
}
