//! Version 2 logical model records. No instance state, prepared curves or layouts.
use crate::Status;
use std::{collections::BTreeMap, path::Path, sync::Arc};
use zipzi_api_derive::BinaryWire;
use zipzi_contract::model::{
    BlendShapeBinding, BlendShapeConstraint, BlendShapeKeyTable, Glue, Offscreen, SceneBinding,
    Transform,
};
use zipzi_contract::{
    binary_wire::{Reader, WireError, WireRead, WireWrite, MAX_BYTES},
    document::{MotionEvent, MotionRegistration},
    model::Mesh,
    skeleton::*,
};
use zipzi_eval::model::*;

const MAGIC: &[u8; 8] = b"ZIPZIR\x02\0";

#[derive(BinaryWire)]
struct PhysicsFile {
    data: zipzi_contract::physics::PhysicsDefinition,
    parameter_bindings: BTreeMap<String, String>,
}
#[derive(BinaryWire)]
struct HitFile {
    id: String,
    name: String,
    target: zipzi_contract::document::ModelTargetRef,
}
#[derive(BinaryWire)]
struct GroupFile {
    id: String,
    name: String,
}
#[derive(BinaryWire)]
struct ExpressionFile {
    id: String,
    asset: usize,
}
#[derive(BinaryWire)]
struct ModelFile {
    expression_registrations: Vec<ExpressionFile>,
    canvas: Option<zipzi_contract::model::Canvas>,
    motion_groups: Vec<GroupFile>,
    hit_areas: Option<Vec<HitFile>>,
    transforms: Vec<Transform>,
    scene_bindings: Vec<SceneBinding>,
    glue: Vec<Glue>,
    offscreens: Vec<Offscreen>,
    blends: Vec<BlendShapeBinding>,
    blend_constraints: BTreeMap<String, BlendShapeConstraint>,
    blend_tables: BTreeMap<String, BlendShapeKeyTable>,
    group_parts: Vec<String>,

    functions: BTreeMap<String, zipzi_contract::function::playback::Script>,
    expression_curves: BTreeMap<String, zipzi_contract::function::playback::Operator>,

    physics: Option<PhysicsFile>,
    pose: Vec<zipzi_contract::document::PoseGroup>,
    pose_fade: f32,
    blink_timing: Option<zipzi_contract::function::AutoEyeBlinkDef>,
    blink_members: Vec<String>,
    breath: Vec<String>,
    breath_preset: Option<zipzi_contract::function::BreathDef>,

    namespace: String,
    parameters: Vec<zipzi_contract::model::Parameter>,
    parts: Vec<zipzi_contract::model::Part>,
    bindings: Vec<zipzi_contract::model::MeshBinding>,
    expressions: Vec<zipzi_contract::document::ExpressionAsset>,
    blink: Vec<String>,
    lip: Vec<String>,
    part_parameters: BTreeMap<String, String>,
    resources: Vec<Texture>,
    bones: Vec<Bone>,
    slots: Vec<Slot>,
    skins: Vec<Skin>,
    default_skin: Option<String>,
    setup_skins: Vec<String>,
    skin_required: Vec<String>,
    skin_bones: BTreeMap<String, Vec<String>>,
    skin_constraints: BTreeMap<String, Vec<String>>,
    constraints: Vec<RigConstraint>,
    meshes: Vec<MeshFile>,
    groups: Vec<Vec<Item>>,
    motions: Vec<MotionFile>,
    registrations: Vec<Registration>,
}
#[derive(BinaryWire)]
struct MeshFile {
    mesh: Mesh,
    indices: Vec<u32>,
    order: i32,
}
#[derive(BinaryWire)]
struct Item {
    member: Reference,
    order: i32,
    tie: usize,
    alternatives: Vec<Tie>,
}
#[derive(BinaryWire)]
enum Reference {
    Mesh(usize),
    Slot(usize),
    Group(usize),
}
#[derive(BinaryWire)]
struct Tie {
    choice: usize,
    position: usize,
}
#[derive(BinaryWire)]
struct MotionFile {
    id: String,
    mode: MixMode,
    name: String,
    duration: f32,
    fps: f32,
    looping: bool,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    scalar_tracks: Vec<zipzi_contract::document::MotionTrack>,
    restricted: bool,
    events: Vec<MotionEvent>,
    channels: Arc<SkeletalChannels>,
}
#[derive(BinaryWire)]
struct Registration {
    group: Option<String>,
    entry: MotionRegistration,
}
#[derive(BinaryWire, Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub id: String,
    pub payload: u32,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
}

/// Host limits for unique texture payloads. RGBA8 costs exclude mipmaps
/// and driver allocations. Aliases of a payload share the same charge.
#[derive(Clone, Copy, Debug)]
pub struct TextureLimits {
    pub max_dimension: u32,
    pub max_encoded_bytes: u64,
    pub max_rgba_bytes: u64,
}
impl Default for TextureLimits {
    fn default() -> Self {
        Self {
            max_dimension: u32::MAX,
            max_encoded_bytes: MAX_BYTES as u64,
            max_rgba_bytes: u64::MAX,
        }
    }
}

#[derive(Clone)]
pub struct GameModel {
    pub model: CompiledModel,
    textures: Arc<[Texture]>,
}

fn invalid(msg: &str) -> Status {
    Status::error("INVALID_RUNTIME_MODEL", msg)
}
fn error(e: WireError) -> Status {
    invalid(e.0)
}
// Keep the existing v2 schema byte-identical for models with no per-Bone
// timing. Older players reject the extended signature before reading it.
#[derive(BinaryWire)]
struct FadedModel {
    model: ModelFile,
    fades: BTreeMap<usize, zipzi_eval::mixing::BoneFades>,
}

fn checked<T: WireRead>(bytes: &[u8]) -> Result<(), WireError> {
    let mut input = Reader::new(bytes)?;
    if T::input_cost(&mut input)? > MAX_BYTES {
        return Err(WireError("Model exceeds memory limit"));
    }
    input.finish()
}
impl GameModel {
    pub fn textures(&self) -> &[Texture] {
        &self.textures
    }

    /// CPU-only preparation. The caller can bind textures through its own asset system.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Status> {
        let unsupported =
            || invalid("Unsupported model version or schema. Re-export with zipzi-bake");
        let header = bytes
            .strip_prefix(MAGIC)
            .and_then(|b| b.split_at_checked(16))
            .ok_or_else(unsupported)?;
        let (signature, payload) = header;
        let mut reader = Reader::new(payload).map_err(error)?;
        let (file, mut fades) = if signature == ModelFile::SIGNATURE.to_le_bytes() {
            checked::<ModelFile>(payload).map_err(error)?;
            (
                ModelFile::decode(&mut reader).map_err(error)?,
                BTreeMap::new(),
            )
        } else if signature == FadedModel::SIGNATURE.to_le_bytes() {
            checked::<FadedModel>(payload).map_err(error)?;
            let FadedModel { model, fades } = FadedModel::decode(&mut reader).map_err(error)?;
            if fades.keys().any(|&i| i >= model.motions.len()) {
                return Err(invalid("Invalid motion fade index"));
            }
            (model, fades)
        } else {
            return Err(unsupported());
        };
        reader.finish().map_err(error)?;
        let mut payloads = vec![];
        for t in &file.resources {
            if t.width == 0
                || t.height == 0
                || t.sha256.len() != 64
                || !t.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(invalid("Invalid texture metadata"));
            }
            let binding = (t.width, t.height, &t.sha256);
            if t.payload as usize == payloads.len() {
                payloads.push(binding)
            } else if payloads.get(t.payload as usize) != Some(&binding) {
                return Err(invalid("Invalid texture payload"));
            }
        }
        let textures = file.resources;
        let input = ModelInput {
            namespace: file.namespace,
            metadata: Metadata {
                canvas: file.canvas,
                expression_registrations: file
                    .expression_registrations
                    .into_iter()
                    .map(|r| ExpressionRegistration {
                        id: r.id,
                        asset: r.asset,
                    })
                    .collect(),
                groups: file
                    .motion_groups
                    .into_iter()
                    .map(|g| (g.id, g.name))
                    .collect(),
                hit_areas: file.hit_areas.map(|areas| {
                    areas
                        .into_iter()
                        .map(|a| HitRegistration {
                            id: a.id,
                            name: a.name,
                            target: a.target,
                        })
                        .collect()
                }),
            },
            controls: ControlInput {
                physics: file
                    .physics
                    .map(|v| zipzi_eval::particles::ExecutablePhysics {
                        data: v.data,
                        parameter_bindings: v.parameter_bindings,
                    }),
                pose: file.pose,
                pose_fade: file.pose_fade,
                blink_timing: file.blink_timing,
                blink_members: file.blink_members,
                breath: file.breath,
                breath_preset: file.breath_preset,
                functions: file.functions,
                expression_curves: file.expression_curves,
                transforms: file.transforms,
                scene_bindings: file.scene_bindings,
                glue: file.glue,
                offscreens: file.offscreens,
                blends: file.blends,
                blend_constraints: file.blend_constraints,
                blend_tables: file.blend_tables,
                group_parts: file.group_parts,
                parameters: file.parameters,
                parts: file.parts,
                bindings: file.bindings,
                expressions: file.expressions,
                blink: file.blink,
                lip: file.lip,
                part_parameters: file.part_parameters,
            },
            rig: Skeleton {
                bones: file.bones,
                slots: file.slots,
                skins: file.skins,
                default_skin_id: file.default_skin,
                setup_skins: file.setup_skins,
                skin_required: file.skin_required,
                skin_bones: file.skin_bones,
                skin_constraints: file.skin_constraints,
                constraints: file.constraints,
                ..Default::default()
            },
            meshes: file
                .meshes
                .into_iter()
                .map(|m| MeshInput {
                    mesh: m.mesh,
                    indices: m.indices,
                    order: m.order,
                })
                .collect(),
            groups: file
                .groups
                .into_iter()
                .map(|g| {
                    g.into_iter()
                        .map(|v| DrawingItem {
                            member: match v.member {
                                Reference::Mesh(i) => Member::Mesh(i),
                                Reference::Slot(i) => Member::Slot(i),
                                Reference::Group(i) => Member::Group(i),
                            },
                            order: v.order,
                            tie: v.tie,
                            alternatives: v
                                .alternatives
                                .into_iter()
                                .map(|t| (t.choice, t.position))
                                .collect(),
                        })
                        .collect()
                })
                .collect(),
            textures: textures.iter().map(|t| t.id.clone()).collect(),
            motions: file
                .motions
                .into_iter()
                .enumerate()
                .map(|(i, m)| MotionInput {
                    bone_fades: fades.remove(&i).unwrap_or_default(),
                    id: m.id,
                    mode: m.mode,
                    name: m.name,
                    duration: m.duration,
                    fps: m.fps,
                    looping: m.looping,
                    fade_in: m.fade_in,
                    fade_out: m.fade_out,
                    scalar_tracks: m.scalar_tracks,
                    restricted: m.restricted,
                    events: m.events,
                    channels: m.channels,
                })
                .collect(),
            registrations: file
                .registrations
                .into_iter()
                .map(|r| (r.group, r.entry))
                .collect(),
        };
        Ok(Self {
            model: input.prepare()?,
            textures: textures.into(),
        })
    }

    /// Validate all external payloads before making a replacement available.
    pub fn load(dir: &Path) -> Result<(Self, Vec<Arc<[u8]>>), Status> {
        Self::load_with_limits(dir, TextureLimits::default())
    }

    pub fn load_with_limits(
        dir: &Path,
        limits: TextureLimits,
    ) -> Result<(Self, Vec<Arc<[u8]>>), Status> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let read = |path: &Path, budget: u64| {
            let err = |e: std::io::Error| {
                Status::error("RESOURCE_IO", format!("{}: {e}", path.display()))
            };
            let file = std::fs::File::open(path).map_err(err)?;
            let length = file.metadata().map_err(err)?.len();
            let limit = budget.min(MAX_BYTES as u64 + 24);
            let exceeded = || {
                Status::error(
                    "RESOURCE_LIMIT",
                    format!("{}: {length} bytes, budget {limit}", path.display()),
                )
            };
            if length > limit {
                return Err(exceeded());
            }
            let mut bytes = Vec::with_capacity(length as usize);
            file.take(limit + 1).read_to_end(&mut bytes).map_err(err)?;
            if bytes.len() as u64 > limit {
                return Err(exceeded());
            }
            Ok(bytes)
        };
        let game = Self::from_bytes(&read(&dir.join("model.zzr"), MAX_BYTES as u64 + 24)?)?;
        let mut rgba = limits.max_rgba_bytes;
        let mut encoded = limits.max_encoded_bytes;
        let mut next = 0;
        for t in game.textures() {
            if t.payload < next {
                continue;
            }
            next += 1;
            if t.width.max(t.height) > limits.max_dimension {
                return Err(Status::error(
                    "RESOURCE_LIMIT",
                    format!(
                        "{}: {}x{} exceeds dimension {}",
                        t.id, t.width, t.height, limits.max_dimension
                    ),
                ));
            }
            let pixels = u64::from(t.width) * u64::from(t.height);
            rgba = pixels
                .checked_mul(4)
                .and_then(|cost| rgba.checked_sub(cost))
                .ok_or_else(|| {
                    Status::error(
                        "RESOURCE_LIMIT",
                        format!("{}: {pixels} RGBA8 pixels, {rgba} bytes remaining", t.id),
                    )
                })?;
        }
        let mut payloads = Vec::new();
        let mut resources = vec![];
        for t in game.textures() {
            if t.payload as usize == payloads.len() {
                let data = read(&dir.join(format!("{}.png", t.payload)), encoded)?;
                encoded -= data.len() as u64;
                let digest = Sha256::digest(&data);
                if !data.starts_with(b"\x89PNG\r\n\x1a\n")
                    || data.get(16..20) != Some(&t.width.to_be_bytes()[..])
                    || data.get(20..24) != Some(&t.height.to_be_bytes()[..])
                    || digest
                        .iter()
                        .map(|v| format!("{v:02x}"))
                        .collect::<String>()
                        != t.sha256
                {
                    return Err(Status::error("RESOURCE_MISMATCH", &t.id));
                }
                payloads.push(Arc::<[u8]>::from(data));
            }
            resources.push(payloads[t.payload as usize].clone());
        }
        Ok((game, resources))
    }
}

#[cfg(feature = "authoring")]
pub(crate) fn encode(input: ModelInput, resources: Vec<Texture>) -> Result<Vec<u8>, Status> {
    let r = input.rig;
    let mut fades = BTreeMap::new();
    let file = ModelFile {
        namespace: input.namespace,
        canvas: input.metadata.canvas,
        expression_registrations: input
            .metadata
            .expression_registrations
            .into_iter()
            .map(|r| ExpressionFile {
                id: r.id,
                asset: r.asset,
            })
            .collect(),
        motion_groups: input
            .metadata
            .groups
            .into_iter()
            .map(|(id, name)| GroupFile { id, name })
            .collect(),
        hit_areas: input.metadata.hit_areas.map(|areas| {
            areas
                .into_iter()
                .map(|a| HitFile {
                    id: a.id,
                    name: a.name,
                    target: a.target,
                })
                .collect()
        }),
        physics: input.controls.physics.map(|v| PhysicsFile {
            data: v.data,
            parameter_bindings: v.parameter_bindings,
        }),
        pose: input.controls.pose,
        pose_fade: input.controls.pose_fade,
        blink_timing: input.controls.blink_timing,
        blink_members: input.controls.blink_members,
        breath: input.controls.breath,
        breath_preset: input.controls.breath_preset,
        functions: input.controls.functions,
        expression_curves: input.controls.expression_curves,
        transforms: input.controls.transforms,
        scene_bindings: input.controls.scene_bindings,
        glue: input.controls.glue,
        offscreens: input.controls.offscreens,
        blends: input.controls.blends,
        blend_constraints: input.controls.blend_constraints,
        blend_tables: input.controls.blend_tables,
        group_parts: input.controls.group_parts,
        parameters: input.controls.parameters,
        parts: input.controls.parts,
        bindings: input.controls.bindings,
        expressions: input.controls.expressions,
        blink: input.controls.blink,
        lip: input.controls.lip,
        part_parameters: input.controls.part_parameters,
        resources,
        bones: r.bones,
        slots: r.slots,
        skins: r.skins,
        default_skin: r.default_skin_id,
        setup_skins: r.setup_skins,
        skin_required: r.skin_required,
        skin_bones: r.skin_bones,
        skin_constraints: r.skin_constraints,
        constraints: r.constraints,
        meshes: input
            .meshes
            .into_iter()
            .map(|m| MeshFile {
                mesh: m.mesh,
                indices: m.indices,
                order: m.order,
            })
            .collect(),
        groups: input
            .groups
            .into_iter()
            .map(|g| {
                g.into_iter()
                    .map(|v| Item {
                        member: match v.member {
                            Member::Mesh(i) => Reference::Mesh(i),
                            Member::Slot(i) => Reference::Slot(i),
                            Member::Group(i) => Reference::Group(i),
                        },
                        order: v.order,
                        tie: v.tie,
                        alternatives: v
                            .alternatives
                            .into_iter()
                            .map(|(choice, position)| Tie { choice, position })
                            .collect(),
                    })
                    .collect()
            })
            .collect(),
        motions: input
            .motions
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                if !m.bone_fades.is_empty() {
                    fades.insert(i, m.bone_fades);
                }
                MotionFile {
                    id: m.id,
                    mode: m.mode,
                    name: m.name,
                    duration: m.duration,
                    fps: m.fps,
                    looping: m.looping,
                    fade_in: m.fade_in,
                    fade_out: m.fade_out,
                    scalar_tracks: m.scalar_tracks,
                    restricted: m.restricted,
                    events: m.events,
                    channels: m.channels,
                }
            })
            .collect(),
        registrations: input
            .registrations
            .into_iter()
            .map(|(group, entry)| Registration { group, entry })
            .collect(),
    };
    let mut bytes = Vec::from(*MAGIC);
    if fades.is_empty() {
        bytes.extend_from_slice(&ModelFile::SIGNATURE.to_le_bytes());
        file.encode(&mut bytes).map_err(error)?;
        checked::<ModelFile>(&bytes[24..]).map_err(error)?;
    } else {
        bytes.extend_from_slice(&FadedModel::SIGNATURE.to_le_bytes());
        FadedModel { model: file, fades }
            .encode(&mut bytes)
            .map_err(error)?;
        checked::<FadedModel>(&bytes[24..]).map_err(error)?;
    }
    Ok(bytes)
}
