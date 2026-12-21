//! Import setup attachments with resolved image assets.
use super::mesh::{Geometry, MeshData};
use super::{decode_bones, one, Header, Source, SourceBone};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use zipzi_core::skeleton::{Placeholder, Skeleton, Skin, SkinEntry, Slot, SlotMember};
use zipzi_core::state::DocumentBuilder;
use zipzi_core::{Appearance, BlendMode, Mesh, PartId, Status, Vec2};

/// An image region in a document texture. Corners are bottom left, bottom right,
/// top right and top left. UVs are in native texture coordinates (V down).
#[derive(Debug, Clone)]
pub struct ResolvedRegion {
    pub asset_id: String,
    /// Visible [left, bottom, right, top] fractions of the untrimmed source image.
    pub trim_bounds: [f32; 4],
    pub uvs: [Vec2; 4],
    /// Both texture axes repeat across this page.
    pub repeat: bool,
}

impl ResolvedRegion {
    pub fn needs_extraction(&self) -> bool {
        !self.repeat && (self.uvs != Self::WHOLE_UVS || self.trim_bounds != [0., 0., 1., 1.])
    }

    const WHOLE_UVS: [Vec2; 4] = [
        Vec2 { x: 0., y: 1. },
        Vec2 { x: 1., y: 1. },
        Vec2 { x: 1., y: 0. },
        Vec2 { x: 0., y: 0. },
    ];

    pub fn whole_image(asset_id: String) -> Self {
        Self {
            asset_id,
            repeat: false,
            trim_bounds: [0., 0., 1., 1.],
            uvs: Self::WHOLE_UVS,
        }
    }
}

#[derive(Deserialize)]
struct Setup {
    skeleton: Header,
    bones: Vec<SourceBone>,
    #[serde(default)]
    slots: Vec<SourceSlot>,
    #[serde(default)]
    skins: Vec<SourceSkin>,
    #[serde(default)]
    constraints: Vec<super::constraints::SourceConstraint>,
}
#[derive(Deserialize)]
struct SourceSlot {
    name: String,
    bone: String,
    attachment: Option<String>,
    color: Option<String>,
    dark: Option<String>,
    blend: Option<String>,
}
#[derive(Deserialize)]
struct SourceSkin {
    name: String,
    #[serde(default)]
    bones: Vec<String>,
    #[serde(default)]
    ik: Vec<String>,
    #[serde(default)]
    transform: Vec<String>,
    #[serde(default)]
    path: Vec<String>,
    #[serde(default)]
    physics: Vec<String>,
    #[serde(default)]
    slider: Vec<String>,
    #[serde(default)]
    attachments: BTreeMap<String, BTreeMap<String, SourceAttachment>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceAttachment {
    skin: Option<String>,
    slot: Option<String>,
    #[serde(default, alias = "deform", deserialize_with = "timeline_flag")]
    timelines: Option<bool>,
    #[serde(rename = "type")]
    kind: Option<String>,
    name: Option<String>,
    path: Option<String>,
    color: Option<String>,
    width: Option<f32>,
    height: Option<f32>,
    #[serde(default)]
    x: f32,
    #[serde(default)]
    y: f32,
    #[serde(default)]
    rotation: f32,
    #[serde(default = "one")]
    scale_x: f32,
    #[serde(default = "one")]
    scale_y: f32,
    vertex_count: Option<usize>,
    closed: Option<bool>,
    end: Option<String>,
    convex: Option<bool>,
    inverse: Option<bool>,
    constant_speed: Option<bool>,
    lengths: Option<Vec<f32>>,
    sequence: Option<SourceSequence>,
    #[serde(flatten)]
    mesh: MeshData,
}
// Some converter versions encode the linked mesh flag as 0 or 1.
fn timeline_flag<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<bool>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flag {
        Boolean(bool),
        Integer(u8),
    }
    use serde::de::Error;
    match Option::<Flag>::deserialize(de)? {
        None => Ok(None),
        Some(Flag::Boolean(value)) => Ok(Some(value)),
        Some(Flag::Integer(value @ 0..=1)) => Ok(Some(value == 1)),
        _ => Err(D::Error::custom(
            "expected boolean or 0/1 for linked mesh timelines",
        )),
    }
}
#[derive(Deserialize)]
struct SourceSequence {
    count: usize,
    start: Option<usize>,
    digits: Option<usize>,
    setup: Option<usize>,
}
impl SourceSequence {
    fn image_key(&self, image: &str, index: usize) -> Result<String, Status> {
        let width = self.digits.unwrap_or(0);
        if width > 20 {
            return Err(invalid(image, "invalid sequence digit count"));
        }
        let n = self
            .start
            .unwrap_or(1)
            .checked_add(index)
            .ok_or_else(|| invalid(image, "sequence index overflow"))?;
        Ok(format!("{image}{n:0width$}"))
    }
}

/// Resolve only referenced PNGs from a JSON project's declared images directory.
pub(super) fn loose_image_paths(
    data: &[u8],
    parent: &std::path::Path,
    expected_atlas: &std::path::Path,
) -> Result<Vec<(String, std::path::PathBuf)>, Status> {
    use std::path::{Component, Path};
    let json = super::compat::normalize_data(data)?;
    let setup: Setup =
        serde_json::from_str(&json).map_err(|e| invalid("skeleton", &e.to_string()))?;
    let dir = setup
        .skeleton
        .images
        .ok_or_else(|| Status::error("MISSING_ATLAS", expected_atlas.display().to_string()))?;
    let safe = |name: &str| {
        !name.contains([':', '\\'])
            && Path::new(name)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    };
    if !safe(&dir) {
        return Err(invalid(&dir, "expected a relative images directory"));
    }
    let dir = parent.join(&dir);
    let root = dir
        .canonicalize()
        .map_err(|e| invalid(&dir.display().to_string(), &e.to_string()))?;
    if !root.starts_with(parent) {
        return Err(invalid(
            &dir.display().to_string(),
            "images directory outside project",
        ));
    }
    let mut paths = BTreeMap::new();
    let mut add = |name: &str| -> Result<(), Status> {
        if paths.contains_key(name) {
            return Ok(());
        }
        if !safe(name) || name.is_empty() {
            return Err(invalid(name, "invalid image path"));
        }
        let file = root.join(format!("{name}.png"));
        let path = file
            .canonicalize()
            .map_err(|e| invalid(&file.display().to_string(), &e.to_string()))?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err(invalid(name, "invalid image file"));
        }
        paths.insert(name.to_owned(), path);
        Ok(())
    };
    for skin in setup.skins {
        for entries in skin.attachments.into_values() {
            for (key, a) in entries {
                if !matches!(
                    a.kind.as_deref().unwrap_or("region"),
                    "region" | "mesh" | "linkedmesh"
                ) {
                    continue;
                }
                let image = a.path.as_deref().or(a.name.as_deref()).unwrap_or(&key);
                if let Some(seq) = a.sequence {
                    for i in 0..seq.count {
                        add(&seq.image_key(image, i)?)?;
                    }
                } else {
                    add(image)?;
                }
            }
        }
    }
    Ok(paths.into_iter().collect())
}

fn uid() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub(super) fn invalid(path: &str, why: &str) -> Status {
    Status::error("INVALID_SPINE", format!("{path}: {why}"))
}
fn unsupported(path: &str, feature: &str) -> Status {
    Status::error("UNSUPPORTED_SPINE_FEATURE", format!("{path}: {feature}"))
}
fn rgba(value: Option<&str>, path: &str) -> Result<[f32; 4], Status> {
    let Some(hex) = value else { return Ok([1.; 4]) };
    let encoded = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 8 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| invalid(path, "expected RRGGBBAA color"))?;
    Ok(encoded.to_be_bytes().map(|c| f32::from(c) / 255.))
}

fn rgb(hex: Option<&str>, path: &str) -> Result<Option<[f32; 3]>, Status> {
    let Some(hex) = hex else {
        return Ok(None);
    };
    let encoded = (hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
        .ok_or_else(|| invalid(path, "expected RRGGBB dark color"))?;
    let [_, r, g, b] = encoded.to_be_bytes().map(|c| f32::from(c) / 255.);
    // Neutral black dark tint is visually identical to no dark tint.
    Ok(([r, g, b] != [0.; 3]).then_some([r, g, b]))
}

impl SourceAttachment {
    fn region_geometry(&self, location: &str, region: &ResolvedRegion) -> Result<Geometry, Status> {
        let width = self
            .width
            .ok_or_else(|| invalid(location, "missing region width"))?;
        let height = self
            .height
            .ok_or_else(|| invalid(location, "missing region height"))?;
        let [l, b, r, t] = region.trim_bounds;
        if ![
            width,
            height,
            self.scale_x,
            self.scale_y,
            self.rotation,
            self.x,
            self.y,
        ]
        .into_iter()
        .all(f32::is_finite)
            || width < 0.
            || height < 0.
            || !region.trim_bounds.iter().all(|x| (0.0..=1.0).contains(x))
            || l > r
            || b > t
        {
            return Err(invalid(location, "invalid region transform or trim bounds"));
        }
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let positions = [[l, b], [r, b], [r, t], [l, t]].map(|[u, v]| {
            let x = (u - 0.5) * width * self.scale_x;
            let y = (v - 0.5) * height * self.scale_y;
            Vec2::new(self.x + cos * x - sin * y, self.y + sin * x + cos * y)
        });
        Ok(Geometry {
            uvs: region.uvs.to_vec(),
            positions: positions.to_vec(),
            triangles: vec![[1, 2, 3], [1, 3, 4]],
            weights: None,
        })
    }
}

pub(super) fn add_placeholder(slot: &mut Slot, name: String) -> String {
    let id = uid();
    slot.placeholders.push(Placeholder {
        id: id.clone(),
        name,
    });
    id
}

fn placeholder(slot: &mut Slot, ids: &mut HashMap<String, String>, name: &str) -> String {
    ids.entry(name.to_owned())
        .or_insert_with(|| add_placeholder(slot, name.to_owned()))
        .clone()
}

/// Import the regions, unweighted meshes and weighted meshes of a Spine 4.3 setup. The caller resolves
/// image paths to existing document assets (whole PNG or pre-resolved atlas region).
/// Missing images and unsupported setup semantics leave the supplied draft untouched.
pub fn import_mesh_setup(
    builder: &mut DocumentBuilder,
    part_id: PartId,
    json: &str,
    regions: &HashMap<String, ResolvedRegion>,
) -> Result<(), Status> {
    let json = super::compat::normalize(json)?;
    let (mut staged, rig) = build_normalized_setup(
        builder,
        &part_id,
        &json,
        regions,
        &Default::default(),
        &mut |_, _, _| {},
    )?;
    staged.admit_imported_skeleton(part_id, rig)?;
    staged.validate_candidate()?;
    *builder = staged;
    Ok(())
}

pub(super) fn build_normalized_setup(
    builder: &DocumentBuilder,
    part_id: &PartId,
    json: &str,
    regions: &HashMap<String, ResolvedRegion>,
    animations: &std::collections::BTreeMap<String, String>,
    visit: &mut impl FnMut(&str, Option<usize>, &ResolvedRegion),
) -> Result<(DocumentBuilder, Skeleton), Status> {
    if builder
        .rig()
        .is_some_and(|skeleton| !skeleton.bones.is_empty())
    {
        return Err(Status::error(
            "RIG_ALREADY_EXISTS",
            "Document already has a skeletal rig",
        ));
    }
    if builder.part(part_id.as_str()).is_none() {
        return Err(Status::error("MISSING_PART", part_id.as_str()));
    }

    let setup: Setup =
        serde_json::from_str(json).map_err(|e| Status::error("INVALID_SPINE", e.to_string()))?;
    // An exact name can contain significant whitespace. Build the compatibility
    // index only when a reference has no exact match.
    let trimmed_regions = std::cell::LazyCell::new(|| {
        let mut index = HashMap::new();
        for (name, region) in regions {
            index
                .entry(name.trim())
                .and_modify(|r| *r = None)
                .or_insert(Some(region));
        }
        index
    });
    let resolve = |name: &str, path: &str, kind: &str| {
        if let Some(region) = regions.get(name) {
            return Ok(region);
        }
        match trimmed_regions.get(name.trim()) {
            Some(Some(region)) => Ok(*region),
            Some(None) => Err(invalid(path, &format!("ambiguous {kind} region {name}"))),
            None => Err(invalid(path, &format!("missing {kind} region {name}"))),
        }
    };
    let reference_scale = setup.skeleton.reference_scale.unwrap_or(100.);
    let required: Vec<_> = setup
        .bones
        .iter()
        .filter(|b| b.skin)
        .map(|b| b.name.clone())
        .collect();
    let (bones, tree, display) = decode_bones(Source {
        skeleton: setup.skeleton,
        bones: setup.bones,
    })?;

    let mut rig = Skeleton {
        bones,
        ..Default::default()
    };

    rig.bone_display = display;
    let bind_worlds = tree.evaluate(tree.setup())?;
    let bone_ids: HashMap<_, _> = rig
        .bones
        .iter()
        .map(|b| (b.name.as_str(), b.id.as_str()))
        .collect();
    rig.skin_required = required
        .iter()
        .map(|n| bone_ids[n.as_str()].to_owned())
        .collect();
    let mut slot_indices = HashMap::new();
    let mut keys = Vec::new();
    let mut blend_modes = Vec::new();
    for (i, s) in setup.slots.into_iter().enumerate() {
        let path = format!("slots[{i}]");
        let bone_id = bone_ids
            .get(s.bone.as_str())
            .ok_or_else(|| invalid(&path, "unknown bone"))?;
        if s.name.is_empty() || slot_indices.insert(s.name.clone(), i).is_some() {
            return Err(invalid(&path, "empty or duplicate slot name"));
        }
        let dark_color = rgb(s.dark.as_deref(), &path)?;
        let blend = match s.blend.as_deref().unwrap_or("normal") {
            "normal" => (BlendMode::Normal, None),
            "additive" => (BlendMode::Additive, None),
            "multiply" => (BlendMode::Multiplicative, None),
            "screen" => (BlendMode::Normal, Some(crate::SCREEN_BLEND)),
            other => return Err(unsupported(&path, other)),
        };
        let mut slot = Slot {
            members: Default::default(),
            legacy_attachment_ties: false,
            draw_order: i as i32,
            id: uid(),
            name: s.name.clone(),
            bone_id: (*bone_id).to_owned(),
            placeholders: vec![],
            setup_placeholder_id: None,
            color: rgba(s.color.as_deref(), &path)?,
            dark_color,
        };
        let mut names = HashMap::new();
        if let Some(key) = s.attachment {
            slot.setup_placeholder_id = Some(placeholder(&mut slot, &mut names, &key));
        }
        rig.slots.push(slot);
        keys.push(names);
        blend_modes.push(blend);
    }
    let slot_ids: Vec<_> = rig.slots.iter().map(|slot| slot.id.clone()).collect();
    rig.constraints = setup
        .constraints
        .into_iter()
        .map(|c| c.decode(&rig, reference_scale, animations))
        .collect::<Result<_, _>>()?;
    let mut staged = builder.clone();
    let mut imported_meshes = Vec::new();
    let mut skin_names = std::collections::HashSet::new();
    // Resolve linked geometry independently of serialization order, including cross-skin links.
    let mut sources = HashMap::new();
    let mut addresses = HashMap::new();
    for s in &setup.skins {
        for (slot, entries) in &s.attachments {
            for (key, a) in entries {
                let address = (s.name.clone(), slot.clone(), key.clone());
                sources.insert(address.clone(), a);
                addresses.insert(address, uid());
            }
        }
    }
    for s in &setup.skins {
        if s.name.is_empty() || !skin_names.insert(s.name.clone()) {
            return Err(invalid("skins", "empty or duplicate skin name"));
        }
        let mut skin = Skin {
            id: uid(),
            name: s.name.clone(),
            entries: vec![],
        };
        for (kind, names) in [
            ("ik", &s.ik),
            ("transform", &s.transform),
            ("path", &s.path),
            ("physics", &s.physics),
            ("slider", &s.slider),
        ] {
            for name in names {
                let target = super::constraints::find_named(&rig, kind, name).ok_or_else(|| {
                    invalid(&s.name, &format!("unknown {kind} constraint {name}"))
                })?;
                let target_id = target.id.clone();
                rig.skin_constraints
                    .entry(skin.id.clone())
                    .or_default()
                    .push(target_id);
            }
        }
        let active = s
            .bones
            .iter()
            .map(|name| {
                bone_ids
                    .get(name.as_str())
                    .map(|&s| s.to_owned())
                    .ok_or_else(|| invalid(&s.name, name))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if !active.is_empty() {
            rig.skin_bones.insert(skin.id.clone(), active);
        }
        if skin.name == "default" {
            rig.default_skin_id = Some(skin.id.clone());
        }
        for (slot_name, entries) in &s.attachments {
            let &i = slot_indices
                .get(slot_name)
                .ok_or_else(|| invalid(slot_name, "unknown skin slot"))?;
            let slot = &mut rig.slots[i];
            for (key, a) in entries {
                let path = format!("skins.{}.attachments.{slot_name}.{key}", skin.name);
                let kind = a.kind.as_deref().unwrap_or("region");
                let name = a.name.as_deref().unwrap_or(key);
                let image = a.path.as_deref().unwrap_or(name);
                let address = (s.name.clone(), slot_name.clone(), key.clone());
                let geometry_id = addresses[&address].clone();
                if matches!(kind, "point" | "path" | "boundingbox" | "clipping") {
                    use zipzi_core::skeleton::{ControlKind, ControlShape};
                    let (vertices, weights) = if kind == "point" {
                        (vec![Vec2::new(a.x, a.y)], None)
                    } else {
                        a.mesh.vertices(
                            &path,
                            a.vertex_count
                                .ok_or_else(|| invalid(&path, "missing vertexCount"))?,
                            &rig.bones,
                            &bind_worlds,
                        )?
                    };
                    let shape = match kind {
                        "path" => ControlKind::Path {
                            closed: a.closed.unwrap_or(false),
                            constant_speed: a.constant_speed.unwrap_or(true),
                            lengths: a.lengths.clone().unwrap_or_default(),
                        },
                        "point" => ControlKind::Point {
                            rotation: a.rotation,
                        },
                        "clipping" => ControlKind::Clipping {
                            end_slot: a
                                .end
                                .as_ref()
                                .map(|end| {
                                    slot_indices
                                        .get(end)
                                        .map(|&i| slot_ids[i].clone())
                                        .ok_or_else(|| invalid(&path, "unknown clipping end slot"))
                                })
                                .transpose()?,
                            convex: a.convex.unwrap_or(false),
                            inverse: a.inverse.unwrap_or(false),
                        },
                        _ => ControlKind::BoundingBox,
                    };
                    slot.members.push(SlotMember::Control {
                        id: geometry_id.clone(),
                        name: name.to_owned(),
                        shape: ControlShape {
                            vertex_ids: (1..=vertices.len() as u32).collect(),
                            vertices,
                            kind: shape,
                            skinning: weights.map(Into::into),
                        },
                    });
                    skin.entries.push(SkinEntry {
                        slot_id: slot.id.clone(),
                        placeholder_id: placeholder(slot, &mut keys[i], key),
                        target_id: geometry_id,
                    });
                    continue;
                }
                if !matches!(kind, "region" | "mesh" | "linkedmesh") {
                    return Err(unsupported(&path, kind));
                }
                let mut timeline_source = None;
                let mut base = a;
                let mut base_slot = slot_name.clone();
                let mut seen = std::collections::HashSet::new();
                while let Some(target) = &base.mesh.source {
                    let src = (
                        base.skin.as_deref().unwrap_or("default").to_owned(),
                        base.slot.as_deref().unwrap_or(&base_slot).to_owned(),
                        target.clone(),
                    );
                    if !seen.insert(src.clone()) {
                        return Err(invalid(&path, "cyclic linked mesh"));
                    }
                    if std::ptr::eq(base, a) && a.timelines.unwrap_or(true) {
                        let id = addresses
                            .get(&src)
                            .ok_or_else(|| invalid(&path, "missing linked mesh source"))?;
                        timeline_source = Some(id.clone());
                    }
                    base = sources
                        .get(&src)
                        .copied()
                        .ok_or_else(|| invalid(&path, "missing linked mesh source"))?;
                    base_slot = src.1;
                }
                let mut sequence = Vec::new();
                let mut setup_frame = 0;
                if let Some(seq) = &a.sequence {
                    setup_frame = seq.setup.unwrap_or(0);
                    if seq.count == 0
                        || seq.count > regions.len()
                        || setup_frame >= seq.count
                        || seq.digits.unwrap_or(0) > 20
                    {
                        return Err(invalid(&path, "invalid sequence bounds"));
                    }
                    for i in 0..seq.count {
                        let key = seq.image_key(image, i)?;
                        let reg = resolve(&key, &path, "sequence")?;
                        let g = if kind == "region" {
                            a.region_geometry(&path, reg)?
                        } else {
                            base.mesh.geometry(&path, reg, &rig.bones, &bind_worlds)?
                        };
                        visit(&geometry_id, Some(i), reg);
                        sequence.push((
                            key,
                            zipzi_core::skeleton::SequenceFrame {
                                asset: reg.asset_id.clone(),
                                uvs: g.uvs,
                                positions: (kind == "region").then_some(g.positions),
                            },
                        ));
                    }
                }
                let image = sequence.get(setup_frame).map_or(image, |f| f.0.as_str());
                let region = resolve(image, &path, "image")?;
                if staged.asset(&region.asset_id).is_none() {
                    return Err(invalid(
                        &path,
                        &format!("missing asset {}", region.asset_id),
                    ));
                }
                let geometry = if kind != "region" {
                    base.mesh
                        .geometry(&path, region, &rig.bones, &bind_worlds)?
                } else {
                    a.region_geometry(&path, region)?
                };
                let [red, green, blue, opacity] = rgba(a.color.as_deref(), &path)?;
                visit(&geometry_id, None, region);
                let mesh_id = geometry_id;
                let mesh = Mesh {
                    sequence: (!sequence.is_empty()).then(|| {
                        zipzi_core::skeleton::AttachmentSequence {
                            setup: setup_frame,
                            frames: sequence.into_iter().map(|s| s.1).collect(),
                        }
                    }),
                    runtime_id: mesh_id.clone(),
                    id: mesh_id.clone(),
                    name: name.to_owned(),
                    part_id: part_id.as_str().to_owned(),
                    parent_id: geometry
                        .weights
                        .is_none()
                        .then(|| zipzi_core::SpaceParentId::Bone(slot.bone_id.clone())),
                    texture_asset_id: region.asset_id.clone().into(),
                    vertex_ids: (1..=geometry.positions.len() as u32).collect(),
                    uvs: geometry.uvs,
                    base_positions: geometry.positions,
                    skinning: geometry
                        .weights
                        .map(|weights| std::sync::Arc::new(weights.into())),
                    triangles: geometry.triangles,
                    blend_mode: blend_modes[i].0,
                    raw_blend_mode: blend_modes[i].1,
                    texture_repeat: Some(region.repeat),
                    appearance: Appearance {
                        opacity,
                        multiply: [red, green, blue],
                        ..Default::default()
                    },
                    ..Default::default()
                };
                staged.create_mesh(mesh)?;
                imported_meshes.push(mesh_id.clone());
                let key = placeholder(slot, &mut keys[i], key);
                skin.entries.push(SkinEntry {
                    slot_id: slot.id.clone(),
                    placeholder_id: key,
                    target_id: mesh_id.clone(),
                });
                slot.members.push(SlotMember::Mesh {
                    mesh_id,
                    name: name.to_owned(),
                    region: kind == "region",
                    timeline_source,
                });
            }
        }
        rig.skins.push(skin);
    }
    add_to_drawing_group(&mut staged, part_id.as_str(), imported_meshes)?;
    Ok((staged, rig))
}

fn add_to_drawing_group(
    builder: &mut DocumentBuilder,
    owner: &str,
    mesh_ids: Vec<String>,
) -> Result<(), Status> {
    use zipzi_core::draw_order::DrawOrderGroup;
    let Some(mut groups) = builder.draw_order_groups().clone() else {
        return Ok(());
    };
    if let Some(group) = groups.iter_mut().find(|g| g.owner == owner) {
        group.items.extend(mesh_ids);
    } else {
        // Explicit drawing groups can omit organizational Parts. Attach the new group
        // under its nearest ancestor that participates in the existing drawing layout.
        let mut parent = builder
            .part(owner)
            .ok_or_else(|| Status::error("MISSING_PART", owner))?
            .parent_id
            .as_str();
        let mut seen = std::collections::HashSet::new();
        while !groups.iter().any(|g| g.owner == parent) {
            if !seen.insert(parent) {
                return Err(Status::error("INVALID_DRAW_GROUP", parent));
            }
            parent = builder
                .part(parent)
                .ok_or_else(|| Status::error("MISSING_PART", parent))?
                .parent_id
                .as_str();
        }
        if let Some(group) = groups.iter_mut().find(|g| g.owner == parent) {
            group.items.push(owner.to_owned());
        }
        groups.push(DrawOrderGroup {
            owner: owner.to_owned(),
            min_order: 0,
            max_order: 0,
            items: mesh_ids,
        });
    }
    builder.set_draw_order_groups(Some(groups))
}
