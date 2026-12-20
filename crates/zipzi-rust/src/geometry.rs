//! Keep UVs, index buffers and material state in the shared model. A frame
//! contains just a packed XY stream and the currently visible draw records.
use crate::{DocumentState, Status, Vec2};
use std::{collections::HashMap, ops::Range};
use zipzi_core::{
    curve::sequence_frame,
    evaluation::EvaluationModel,
    skeleton::{skin_vertex, BoneWorld, SequenceKey, SkeletalChannels, Skeleton},
    Appearance, BlendMode, SpaceParentId,
};

/// A resolved draw in back-to-front order. Positions are model-space, Y up.
/// Mesh and texture numbers index DocumentState::mesh_order and asset_order.
#[derive(Debug)]
pub struct Draw<'a> {
    pub mesh: usize,
    pub texture: usize,
    pub positions: &'a [Vec2],
    pub uvs: &'a [Vec2],
    pub indices: &'a [u32],
    pub appearance: Appearance,
    pub dark_color: [f32; 3],
    pub blend_mode: BlendMode,
    pub raw_blend_mode: Option<u32>,
    pub double_sided: bool,
    pub texture_repeat: Option<bool>,
}

/// Borrowed until the next mutable operation on this player.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub(crate) geometry: &'a Geometry,
    pub(crate) output: &'a Output,
}
impl<'a> Frame<'a> {
    pub fn positions(self) -> &'a [Vec2] {
        &self.output.positions
    }
    pub fn draws(self) -> impl ExactSizeIterator<Item = Draw<'a>> {
        self.output.commands.iter().map(move |d| {
            let m = &self.geometry.meshes[d.mesh];
            let img = &m.images[d.image];
            Draw {
                mesh: d.mesh,
                texture: img.texture,
                positions: &self.output.positions[d.range.clone()],
                uvs: &img.uvs,
                indices: &m.indices,
                appearance: d.appearance,
                dark_color: d.dark,
                blend_mode: m.blend,
                raw_blend_mode: m.raw,
                double_sided: m.double_sided,
                texture_repeat: m.repeat,
            }
        })
    }
}

struct Image {
    texture: usize,
    uvs: Vec<Vec2>,
    replacement: Option<Vec<Vec2>>,
}

struct Influence {
    bone: usize,
    local: Vec2,
    weight: f32,
}

enum Binding {
    Model,
    Rigid(usize),
    Weighted {
        ends: Vec<usize>,
        influences: Vec<Influence>,
    },
}

struct Mesh {
    slot: Option<usize>,
    images: Vec<Image>,
    setup: usize,
    keys: Vec<SequenceKey>,
    base: Vec<Vec2>,
    indices: Vec<u32>,
    binding: Binding,
    appearance: Appearance,
    blend: BlendMode,
    raw: Option<u32>,
    double_sided: bool,
    repeat: Option<bool>,
}
struct Command {
    mesh: usize,
    image: usize,
    range: Range<usize>,
    appearance: Appearance,
    dark: [f32; 3],
}

pub(crate) struct Geometry {
    meshes: Vec<Mesh>,
}

#[derive(Default)]
pub(crate) struct Output {
    positions: Vec<Vec2>,
    commands: Vec<Command>,
}

impl Geometry {
    pub fn compile(
        doc: &DocumentState,
        rig: &Skeleton,
        tracks: &SkeletalChannels,
        bones: &HashMap<&str, usize>,
    ) -> Result<Self, Status> {
        let assets: HashMap<_, _> = doc
            .asset_order()
            .iter()
            .enumerate()
            .map(|(i, s)| (s.as_str(), i))
            .collect();
        let slots: HashMap<_, _> = rig
            .slots
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                s.members
                    .iter()
                    .filter_map(move |m| Some((m.mesh_id()?, (i, m.deform_source()))))
            })
            .collect();
        let texture = |id: &str| {
            assets
                .get(id)
                .copied()
                .ok_or_else(|| Status::error("MISSING_TEXTURE", id))
        };
        let bone = |id: &str| {
            bones
                .get(id)
                .copied()
                .ok_or_else(|| Status::error("MISSING_BONE", id))
        };
        let mut meshes = Vec::new();
        for id in doc.mesh_order() {
            let mesh = doc
                .get_mesh(id)
                .ok_or_else(|| Status::error("MISSING_MESH", id))?;
            if !mesh.masks.is_empty() {
                return Err(super::clip::unsupported("masks"));
            }
            let slot = slots.get(id.as_str()).copied();
            let source = slot.map_or(id.as_str(), |(_, s)| s);
            let mut indices = Vec::new();
            doc.render_indices_into(id, &mut indices)?;
            let mut images = Vec::new();
            if let Some(s) = &mesh.sequence {
                for f in &s.frames {
                    images.push(Image {
                        texture: texture(&f.asset)?,
                        uvs: f.uvs.clone(),
                        replacement: f.positions.clone(),
                    });
                }
            }
            if images.is_empty() {
                images.push(Image {
                    texture: texture(mesh.texture_asset_id.as_str())?,
                    uvs: mesh.uvs.clone(),
                    replacement: None,
                });
            }
            let binding = if let Some(skin) = &mesh.skinning {
                let by_id: HashMap<_, _> = skin
                    .vertices
                    .iter()
                    .map(|v| (v.vertex_id, &v.influences))
                    .collect();
                let mut ends = Vec::with_capacity(mesh.vertex_ids.len());
                let mut influences = Vec::new();
                for vertex in &mesh.vertex_ids {
                    let weights = by_id
                        .get(vertex)
                        .ok_or_else(|| Status::error("MISSING_SKIN_VERTEX", id))?;
                    for w in weights.iter() {
                        influences.push(Influence {
                            bone: bone(&w.bind.bone_id)?,
                            local: w.bind.local,
                            weight: w.bind.weight,
                        });
                    }
                    ends.push(influences.len());
                }
                Binding::Weighted { ends, influences }
            } else {
                match &mesh.parent_id {
                    Some(SpaceParentId::Bone(parent)) => Binding::Rigid(bone(parent)?),
                    Some(SpaceParentId::Transform(_)) => {
                        return Err(super::clip::unsupported("transform"))
                    }
                    None => Binding::Model,
                }
            };
            meshes.push(Mesh {
                slot: slot.map(|(i, _)| i),
                images,
                setup: mesh.sequence_index(None).unwrap_or(0),
                keys: tracks
                    .sequences
                    .get(source)
                    .map(|t| t.keys.to_vec())
                    .unwrap_or_default(),
                base: mesh.base_positions.clone(),
                indices,
                binding,
                appearance: mesh.appearance,
                blend: mesh.blend_mode,
                raw: mesh.raw_blend_mode,
                double_sided: mesh.double_sided,
                repeat: mesh.texture_repeat,
            });
        }
        Ok(Self { meshes })
    }

    pub fn draw(
        &self,
        order: &[usize],
        worlds: &[BoneWorld],
        colors: &[[f32; 7]],
        time: f32,
        out: &mut Output,
    ) -> Result<(), Status> {
        out.commands.clear();
        out.positions.clear();
        for &index in order {
            let m = &self.meshes[index];
            let Some((image, appearance, dark)) = m.resolve(colors, time) else {
                continue;
            };
            let base = m.images[image].replacement.as_deref().unwrap_or(&m.base);
            let start = out.positions.len();
            match &m.binding {
                Binding::Model => out.positions.extend_from_slice(base),
                Binding::Rigid(bone) => {
                    let world = &worlds[*bone];
                    out.positions.extend(base.iter().map(|p| {
                        let [x, y] = world.point([p.x as f64, p.y as f64]);
                        Vec2::new(x as f32, y as f32)
                    }));
                }
                Binding::Weighted { ends, influences } => {
                    let mut first = 0;
                    out.positions.extend(ends.iter().map(|&end| {
                        let slice = &influences[first..end];
                        first = end;
                        skin_vertex(slice.iter().map(|i| (&worlds[i.bone], i.local, i.weight)))
                    }));
                }
            }
            out.commands.push(Command {
                mesh: index,
                image,
                range: start..out.positions.len(),
                appearance,
                dark,
            });
        }
        if out
            .positions
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        {
            return Err(Status::error("INVALID_BONE_POSE", "Non-finite vertex"));
        }
        Ok(())
    }
}

impl Mesh {
    fn resolve(&self, colors: &[[f32; 7]], time: f32) -> Option<(usize, Appearance, [f32; 3])> {
        let mut appearance = self.appearance;
        let mut dark = [0.; 3];
        if let Some(slot) = self.slot {
            let rgba = colors[slot];
            appearance.opacity *= rgba[3];
            for i in 0..3 {
                appearance.multiply[i] *= rgba[i];
            }
            dark.copy_from_slice(&rgba[4..]);
        }
        if appearance.opacity == 0. {
            return None;
        }
        let image = if self.keys.is_empty() {
            self.setup
        } else {
            sequence_frame(self.images.len(), &self.keys, time).unwrap_or(self.setup)
        };
        Some((image, appearance, dark))
    }
}

#[cfg(feature = "gpu")]
pub mod gpu;
