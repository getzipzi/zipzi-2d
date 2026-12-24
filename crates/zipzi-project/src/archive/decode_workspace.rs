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
// Direct-typed scene geometry (Vec2 and MeshSkinning) deserializes without
// serde Content buffering; charge retained Vec/struct storage plus growth.
const SCENE_VEC2_OBJECT_ALLOWANCE: usize = 32;
const SCENE_VEC2_SLOT_ALLOWANCE: usize = 16;
const SCENE_SKIN_OBJECT_ALLOWANCE: usize = 128;
const SCENE_SKIN_SLOT_ALLOWANCE: usize = 48;
// Function-graph leaves sit behind internally tagged FunctionDef (and DeltaKeyforms),
// so serde buffers one definition at a time in Content before dropping it.
// Charge retained Vec2 storage globally plus the peak single-definition transient.
const FUNCTION_VEC2_RETAINED_OBJECT_ALLOWANCE: usize = 48;
const FUNCTION_VEC2_RETAINED_SLOT_ALLOWANCE: usize = 16;
const FUNCTION_VEC2_TRANSIENT_OBJECT_ALLOWANCE: usize = 256;
const FUNCTION_VEC2_TRANSIENT_SLOT_ALLOWANCE: usize = 96;

// Frozen roots, record directories, identity indexes and validation scratch have
// a fixed cost even for a nearly empty document. Scaling only the decoded model
// misses that cost (the small calibration fixture peaks at ~6 KiB vs ~4.7 KiB).
const FREEZE_FIXED_ALLOWANCE: usize = 16 << 10;

pub(super) fn document_freeze_workspace(document: &crate::codec::DecodedState) -> usize {
    // While freezing, the authored Function segments coexist with the
    // channel projection and validation copies used for Spine playback.
    // Charge only these definitions, once per ID (not once per caller).
    use zipzi_core::{document::MotionCurve, function::FunctionDef, skeleton::ScalarSegment};
    let mut projections = 0usize;
    // Historical layouts still carry their keys in the decoded motion list.
    // Each indexed key stores a track position and a key offset. Allow for
    // hash table slack during growth.
    let position_bytes = 2 * std::mem::size_of::<(usize, usize)>();
    let mut key_positions = document
        .model
        .motions
        .iter()
        .flat_map(|clip| clip.grouped_tracks())
        .fold(0usize, |bytes, t| {
            bytes.saturating_add(t.keys().len().saturating_mul(position_bytes))
        });
    if let Some((data, _)) = &document.functions {
        for def in data.function_graph.functions.values() {
            let FunctionDef::Curve(curve) = def else {
                continue;
            };
            key_positions = key_positions
                .saturating_add((curve.segments.len() + 1).saturating_mul(position_bytes));
            if curve.signature.is_none() {
                for seg in curve.segments.iter() {
                    projections = projections
                        .saturating_add(std::mem::size_of::<ScalarSegment>())
                        .saturating_add(seg.end.id.len());
                    if let MotionCurve::Sampled { interior, .. } = &seg.curve {
                        projections =
                            projections.saturating_add(std::mem::size_of_val(interior.as_slice()));
                    }
                }
            }
        }
    }
    document
        .model
        .estimated_bytes(document.functions.as_ref())
        .saturating_add(projections)
        .saturating_mul(3)
        .saturating_add(key_positions)
        .saturating_add(FREEZE_FIXED_ALLOWANCE)
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Generic,
    Project,
    Version,
    Document,
    Scene,
    Transforms,
    Transform,
    TransformData,
    WarpData,
    WarpSkinning,
    Meshes,
    Mesh,
    Skinning,
    SkinVertices,
    SkinVertex,
    SkinInfluences,
    SkinInfluence,
    BoneInfluence,
    Vec2Array,
    Vec2,
    TableMatrix,
    TableRow,
    TableItem,
    AnimationAssets,
    FunctionGraph,
    Definitions,
    Definition,
    GridTable,
    GridRows,
    GridRow,
    DeltaRows,
    DeltaItems,
    DeltaItem,
    TableOutputs,
    TableColumn,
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
            (Document, b"scene") => Scene,
            (Scene, b"transforms") => Transforms,
            (Transform, b"data") => TransformData,
            (Transform, b"warp_skinning") => WarpSkinning,
            (WarpSkinning, b"binding") => Skinning,
            (WarpSkinning, b"setup") => Vec2Array,
            (WarpSkinning, b"rows" | b"columns") => Scalar,
            (TransformData, b"Warp") => WarpData,
            (WarpData, b"points") => Vec2Array,
            (Scene, b"meshes") => Meshes,
            (Mesh, b"base_positions" | b"uvs") => Vec2Array,
            (Mesh, b"skinning") => Skinning,
            (Skinning, b"vertices") => SkinVertices,
            (SkinVertex, b"vertex_id") => Scalar,
            (SkinVertex, b"influences") => SkinInfluences,
            (SkinInfluence, b"id") => Scalar,
            (SkinInfluence, b"bind") => BoneInfluence,
            (BoneInfluence, b"bone_id" | b"weight") => Scalar,
            (BoneInfluence, b"local") => Vec2,
            (Vec2, b"x" | b"y") => Scalar,
            (Document, b"function_graph") => FunctionGraph,
            (FunctionGraph, b"functions") => Definitions,
            (Definitions, _) => Definition,
            (Definition, b"table") => GridTable,
            (GridTable, b"rows") => GridRows,
            (GridRow, b"positions" | b"points") => Vec2Array,
            (Definition, b"rows") => DeltaRows,
            (DeltaRows, b"items") => DeltaItems,
            (DeltaItem, b"points" | b"positions") => Vec2Array,
            (Definition, b"outputs") => TableOutputs,
            (TableOutputs, _) => TableColumn,
            (TableColumn, b"values") => TableMatrix,
            (TableItem, b"x" | b"y" | b"vertex_id") => Scalar,
            (TableItem, b"offset") => Vec2,
            (Curve, b"interior") => ScalarPoints,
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
            | (Curve, b"kind" | b"preset" | b"stepped")
            | (ScalarSegment, b"key_id" | b"stepped")
            | (Point, b"time" | b"value")
            | (FrameStep, b"kind" | b"frames") => Scalar,
            _ => Generic,
        }
    }

    fn array_element(self) -> Self {
        match self {
            Self::Transforms => Self::Transform,
            Self::Meshes => Self::Mesh,
            Self::SkinVertices => Self::SkinVertex,
            Self::SkinInfluences => Self::SkinInfluence,
            Self::GridRows => Self::GridRow,
            Self::DeltaItems => Self::DeltaItem,
            Self::Vec2Array => Self::Vec2,
            Self::TableMatrix => Self::TableRow,
            Self::TableRow => Self::TableItem,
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

    fn skin_object(self) -> bool {
        matches!(
            self,
            Self::SkinVertex | Self::SkinInfluence | Self::BoneInfluence
        )
    }
}

#[derive(Clone, Copy)]
struct Scope {
    object: Shape,
    next: Shape,
    reading_key: bool,
    skeletal_scalar: bool,
    in_function_def: bool,
}

impl Scope {
    const GENERIC: Self = Self {
        object: Shape::Generic,
        next: Shape::Generic,
        reading_key: false,
        skeletal_scalar: false,
        in_function_def: false,
    };
    const ROOT: Self = Self {
        next: Shape::Project,
        ..Self::GENERIC
    };

    fn open(self, opener: u8) -> Self {
        let shape = self.next;
        let skeletal_scalar = self.skeletal_scalar || shape == Shape::ScalarCurve;
        let in_function_def = self.in_function_def || shape == Shape::Definition;
        if opener == b'[' {
            return Self {
                next: shape.array_element(),
                skeletal_scalar,
                in_function_def,
                ..Self::GENERIC
            };
        }
        if shape.motion_object()
            || shape.skin_object()
            || matches!(
                shape,
                Shape::Project
                    | Shape::Document
                    | Shape::Scene
                    | Shape::Transform
                    | Shape::TransformData
                    | Shape::WarpSkinning
                    | Shape::WarpData
                    | Shape::Mesh
                    | Shape::Skinning
                    | Shape::Vec2
                    | Shape::TableItem
                    | Shape::AnimationAssets
                    | Shape::FunctionGraph
                    | Shape::Definitions
                    | Shape::Definition
                    | Shape::GridTable
                    | Shape::GridRow
                    | Shape::DeltaRows
                    | Shape::DeltaItem
                    | Shape::TableOutputs
                    | Shape::TableColumn
            )
        {
            return Self {
                object: shape,
                reading_key: true,
                skeletal_scalar,
                in_function_def,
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

    fn vec2_slot(self) -> bool {
        (self.object == Shape::Vec2 && self.next == Shape::Scalar)
            || (self.object == Shape::TableItem && self.next != Shape::Generic)
            || (self.object == Shape::Generic
                && matches!(self.next, Shape::Vec2 | Shape::TableItem))
    }

    fn skin_slot(self) -> bool {
        (self.object.skin_object() && self.next != Shape::Generic)
            || (self.object == Shape::Generic
                && matches!(self.next, Shape::SkinVertex | Shape::SkinInfluence))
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
    let mut scene_geometry_savings: usize = 0;
    let mut function_geometry_savings: usize = 0;
    let mut current_def_transient: usize = 0;
    let mut max_def_transient: usize = 0;
    // Track typed paths down to nested skinning influences and Vec2 arrays.
    // Deeper containers are generic and still contribute all structural costs.
    let mut parents = [Scope::GENERIC; 16];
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
            let mut scene_geom_saving = 0;
            let mut func_geom_saving = 0;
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
                        } else if matches!(scope.object, Shape::Vec2 | Shape::TableItem) {
                            if scope.in_function_def {
                                func_geom_saving =
                                    OBJECT_ALLOWANCE - FUNCTION_VEC2_RETAINED_OBJECT_ALLOWANCE;
                                current_def_transient = current_def_transient
                                    .saturating_add(FUNCTION_VEC2_TRANSIENT_OBJECT_ALLOWANCE);
                            } else {
                                scene_geom_saving = OBJECT_ALLOWANCE - SCENE_VEC2_OBJECT_ALLOWANCE;
                            }
                        } else if scope.object.skin_object() {
                            scene_geom_saving = OBJECT_ALLOWANCE - SCENE_SKIN_OBJECT_ALLOWANCE;
                        }
                        OBJECT_ALLOWANCE
                    }
                }
                b']' | b'}' => {
                    if byte == b'}' && scope.object == Shape::Definition {
                        max_def_transient = max_def_transient.max(current_def_transient);
                        current_def_transient = 0;
                    }
                    depth = depth.saturating_sub(1);
                    scope = parents.get(depth).copied().unwrap_or(Scope::GENERIC);
                    continue;
                }
                b',' => {
                    if scope.motion_slot() {
                        saving = scope.slot_savings(ELEMENT_ALLOWANCE);
                    } else if scope.vec2_slot() {
                        if scope.in_function_def {
                            func_geom_saving =
                                ELEMENT_ALLOWANCE - FUNCTION_VEC2_RETAINED_SLOT_ALLOWANCE;
                            current_def_transient = current_def_transient
                                .saturating_add(FUNCTION_VEC2_TRANSIENT_SLOT_ALLOWANCE);
                        } else {
                            scene_geom_saving = ELEMENT_ALLOWANCE - SCENE_VEC2_SLOT_ALLOWANCE;
                        }
                    } else if scope.skin_slot() {
                        scene_geom_saving = ELEMENT_ALLOWANCE - SCENE_SKIN_SLOT_ALLOWANCE;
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
                    } else if (scope.object == Shape::Vec2 && scope.next == Shape::Scalar)
                        || (scope.object == Shape::TableItem && scope.next != Shape::Generic)
                    {
                        if scope.in_function_def {
                            func_geom_saving =
                                MEMBER_ALLOWANCE - FUNCTION_VEC2_RETAINED_SLOT_ALLOWANCE;
                            current_def_transient = current_def_transient
                                .saturating_add(FUNCTION_VEC2_TRANSIENT_SLOT_ALLOWANCE);
                        } else {
                            scene_geom_saving = MEMBER_ALLOWANCE - SCENE_VEC2_SLOT_ALLOWANCE;
                        }
                    } else if scope.object.skin_object() && scope.next != Shape::Generic {
                        scene_geom_saving = MEMBER_ALLOWANCE - SCENE_SKIN_SLOT_ALLOWANCE;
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
            if scene_geom_saving != 0 {
                scene_geometry_savings = scene_geometry_savings.saturating_add(scene_geom_saving);
            }
            if func_geom_saving != 0 {
                function_geometry_savings =
                    function_geometry_savings.saturating_add(func_geom_saving);
            }
            workspace = workspace.saturating_add(overhead);
        }
    }
    max_def_transient = max_def_transient.max(current_def_transient);
    if let Some(start) = string_start {
        workspace =
            workspace.saturating_add((bytes.len() - start).saturating_mul(STRING_BYTE_ALLOWANCE));
    }
    // Only discount typed data reached through the typed path for its version.
    let typed_motions = match version {
        Some(23 | 24) => !flat_motions && !function_graph,
        Some(47 | 48) => !grouped_assets && !function_graph,
        Some(crate::codec::CURRENT_DOCUMENT_VERSION) => {
            !grouped_assets && !flat_motions && function_graph
        }
        _ => false,
    };
    Ok(if typed_motions && workspace != usize::MAX {
        let skeletal_savings = if matches!(
            version,
            Some(47 | 48 | crate::codec::CURRENT_DOCUMENT_VERSION)
        ) {
            skeletal_savings
        } else {
            0
        };
        let geometry_savings = if version == Some(crate::codec::CURRENT_DOCUMENT_VERSION) {
            scene_geometry_savings
                .saturating_add(function_geometry_savings.saturating_sub(max_def_transient))
        } else {
            0
        };
        workspace - motion_savings - skeletal_savings - geometry_savings
    } else {
        workspace
    })
}
