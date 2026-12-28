use super::*;
use instance::Workspace;
use std::ops::Range;
use zipzi_contract::model::{Appearance, BlendMode, OFFSCREEN_BUDGET_BYTES};
#[path = "interpolation.rs"]
mod interpolation;

#[derive(Debug)]
pub struct Draw<'a> {
    pub mesh: usize,
    /// Within this generation and mesh, an unchanged image reuses UVs and indices.
    pub static_image: Option<usize>,
    pub id: &'a str,
    pub texture_id: &'a str,
    pub masks: &'a [String],
    pub inverted_mask: bool,
    pub offscreen: Option<usize>,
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
#[derive(Clone, Copy)]
pub struct RenderFrameView<'a> {
    pub(super) model: &'a CompiledModel,
    pub(super) output: &'a Output,
}
/// An asynchronous renderer can keep this immutable packet while the actor
/// advances. Static streams stay in the compiled model. The packet contains
/// no skeleton, integration state, function workspace or authoring geometry
/// copies.
pub struct RetainedFrame {
    model: CompiledModel,
    output: Output,
}
impl RetainedFrame {
    pub fn view(&self) -> RenderFrameView<'_> {
        RenderFrameView {
            model: &self.model,
            output: &self.output,
        }
    }
}
impl<'a> RenderFrameView<'a> {
    pub fn retain(self) -> RetainedFrame {
        let src = self.output;
        let controls = src
            .controls
            .as_ref()
            .filter(|v| v.model != 1. || !v.scene.groups.is_empty())
            .map(|v| {
                let mut output = Box::<controls::Values>::default();
                output.model = v.model;
                output.scene.groups.clone_from(&v.scene.groups);
                output.scene.parents.clone_from(&v.scene.parents);
                output
            });
        RetainedFrame {
            model: self.model.clone(),
            output: Output {
                spatial: None,
                controls,
                springs: Default::default(),
                positions: src.positions.clone(),
                commands: if src.fixed.is_none() {
                    src.commands.clone()
                } else {
                    vec![]
                },
                dependencies: src.dependencies.clone(),
                clipped: src.clipped.clone(),
                fixed: src.fixed.clone(),
                images: src.images.clone(),
                worlds: vec![],
            },
        }
    }
    pub fn parameters(self) -> impl Iterator<Item = (&'a str, f32)> {
        self.model
            .0
            .controls
            .iter()
            .flat_map(|c| c.input.parameters.iter())
            .zip(
                self.output
                    .controls
                    .iter()
                    .flat_map(|v| v.parameters.iter()),
            )
            .map(|(p, &value)| (p.id.as_str(), value))
    }
    /// Copy only observed motion fields. Geometry may have been clipped or
    /// hidden, so the values come directly from the original control writes.
    pub fn copy_motion_fields(self, snapshot: &mut zipzi_contract::animation::MotionSnapshot) {
        snapshot.mesh_offsets.clear();
        snapshot.scene_offsets.clear();
        snapshot.part_opacity_channels.clear();
        let (Some(c), Some(values)) = (&self.model.0.controls, &self.output.controls) else {
            return;
        };
        snapshot.scene_offsets.clone_from(&values.scene.changes);
        if let Some(writes) = &values.writes {
            for &(i, ch, value) in &writes.meshes {
                let id = &self.model.0.meshes[i].data.mesh.id;
                snapshot.mesh_offsets.entry(id.clone()).or_default()[ch as usize] = value;
            }
            for &(i, value) in &writes.parts {
                snapshot
                    .part_opacity_channels
                    .insert(c.input.parts[i].id.clone(), value);
            }
        }
    }
    pub fn character_inputs(self) -> impl Iterator<Item = (&'a str, f32)> {
        self.model
            .0
            .controls
            .iter()
            .flat_map(|c| &c.input.parameters)
            .zip(
                self.output
                    .controls
                    .iter()
                    .filter_map(|v| v.writes.as_ref())
                    .flat_map(|w| &w.before_character),
            )
            .map(|(p, &value)| (p.id.as_str(), value))
    }
    pub fn spring_offsets(
        self,
    ) -> impl Iterator<Item = (&'a str, crate::physics::BonePhysicsOffset)> {
        self.model
            .0
            .rig
            .constraints
            .iter()
            .zip(&self.output.springs)
            .filter_map(|(c, v)| v.map(|offset| (c.id.as_str(), offset)))
    }
    pub fn model_opacity(self) -> f32 {
        self.output.controls.as_ref().map_or(1., |v| v.model)
    }
    pub fn generation(self) -> u64 {
        self.model.0.generation
    }
    pub fn positions(self) -> &'a [Vec2] {
        &self.output.positions
    }
    pub fn draws(self) -> impl ExactSizeIterator<Item = Draw<'a>> {
        self.output
            .fixed
            .as_deref()
            .unwrap_or(&self.output.commands)
            .iter()
            .map(move |d| self.draw(d))
    }
    pub fn offscreens(self) -> &'a [zipzi_contract::evaluation::OffscreenFrame] {
        self.output
            .controls
            .as_deref()
            .map_or(&[], |v| v.scene.groups.as_slice())
    }
    pub fn mesh_count(self) -> usize {
        self.model.0.meshes.len()
    }
    pub fn mesh_id(self, i: usize) -> Option<&'a str> {
        self.model.0.meshes.get(i).map(|g| g.data.mesh.id.as_str())
    }
    pub fn masks(self, i: usize) -> Option<&'a [String]> {
        self.model
            .0
            .meshes
            .get(i)
            .map(|g| g.data.mesh.masks.as_slice())
    }
    /// Hidden sources retained for masks and Glue, excluded from the color pass.
    pub fn dependencies(self) -> impl ExactSizeIterator<Item = Draw<'a>> {
        self.output.dependencies.iter().map(move |d| self.draw(d))
    }
    fn draw(self, d: &Command) -> Draw<'a> {
        let g = &self.model.0.meshes[d.mesh];
        let m = &g.data.mesh;
        let image = if g.sequence && self.output.fixed.is_some() {
            self.output.images[d.mesh]
        } else {
            d.image
        };
        let (uvs, indices) =
            if let Some(buffers) = d.clipped.and_then(|i| self.output.clipped.get(i)) {
                (buffers.0.as_slice(), buffers.1.as_slice())
            } else {
                (
                    m.sequence
                        .as_ref()
                        .and_then(|s| s.frames.get(image))
                        .map_or(m.uvs.as_slice(), |f| f.uvs.as_slice()),
                    g.data.indices.as_slice(),
                )
            };
        Draw {
            mesh: d.mesh,
            static_image: d.clipped.is_none().then_some(image),
            id: &m.id,
            texture_id: &self.model.0.textures[g.images[image]],
            masks: &m.masks,
            inverted_mask: m.inverted_mask,
            offscreen: self
                .output
                .controls
                .as_deref()
                .and_then(|v| v.scene.parents.get(d.mesh))
                .copied()
                .flatten(),
            texture: g.images[image],
            positions: &self.output.positions[d.range.clone()],
            uvs,
            indices,
            appearance: d.appearance,
            dark_color: d.dark,
            blend_mode: m.blend_mode,
            raw_blend_mode: m.raw_blend_mode,
            double_sided: m.double_sided,
            texture_repeat: m.texture_repeat,
        }
    }
}
#[derive(Clone)]
pub(super) struct Command {
    mesh: usize,
    image: usize,
    range: Range<usize>,
    appearance: Appearance,
    dark: [f32; 3],
    clipped: Option<usize>,
}
#[derive(Clone, Default)]
pub(super) struct Output {
    pub spatial: Option<Box<spatial::Spatial>>,
    pub springs: Vec<Option<crate::physics::BonePhysicsOffset>>,
    pub controls: Option<Box<controls::Values>>,
    positions: Vec<Vec2>,
    commands: Vec<Command>,
    dependencies: Vec<Command>,
    clipped: Vec<(Vec<Vec2>, Vec<u32>)>,
    fixed: Option<Arc<[Command]>>,
    images: Vec<usize>,
    pub worlds: Vec<BoneWorld>,
}
impl Workspace {
    pub(super) fn draw(
        &mut self,
        p: &Program,
        plan: &MotionPlan,
        layout: &Layout,
        time: f32,
    ) -> Result<(), Status> {
        let out = &mut self.output;
        p.topology
            .tree
            .skin_worlds(&out.worlds, &self.scratch.locals, &mut self.skin_worlds);
        if let (Some(c), Some(v)) = (&p.controls, &mut out.controls) {
            v.scene.spaces(
                c,
                p,
                if p.sliders {
                    &self.scratch.locals
                } else {
                    &self.locals
                },
                &mut out.worlds,
                &self.skin_worlds,
                &v.parameters,
                &mut v.meshes,
            )?;
        }
        let skin_worlds = if self.skin_worlds.is_empty() {
            &out.worlds
        } else {
            &self.skin_worlds
        };
        if p.hit_meshes.is_empty()
            && !p.sliders
            && p.controls.is_none()
            && self.mixed.is_none()
            && plan.mesh_deforms.is_empty()
        {
            if let Some(commands) = &layout.fixed {
                out.positions.clear();
                if !layout.sequences.is_empty() {
                    out.images.resize(p.meshes.len(), 0);
                    for &index in &layout.sequences {
                        let g = &p.meshes[index];
                        let sample = plan
                            .sequences
                            .get(&index)
                            .and_then(|(len, k)| curve::sequence_frame(*len, k, time));
                        out.images[index] = g.data.mesh.sequence_index(sample).unwrap_or(0);
                    }
                }
                // Color tracks only rewrite affected commands. A zero alpha
                // removes the draw and its positions, even at the first key.
                let draws = if layout.tinted.is_empty() {
                    if out
                        .fixed
                        .as_ref()
                        .is_none_or(|prev| !Arc::ptr_eq(prev, commands))
                    {
                        out.fixed = Some(commands.clone());
                    }
                    commands.as_ref()
                } else {
                    out.fixed = None;
                    out.commands.clear();
                    out.commands.extend_from_slice(commands);
                    let mut hidden = false;
                    for &index in &layout.tinted {
                        let cmd = &mut out.commands[index];
                        let g = &p.meshes[cmd.mesh];
                        (cmd.appearance, cmd.dark) = g.tint(g.appearance, &self.colors);
                        hidden |= cmd.appearance.opacity <= 0.;
                    }
                    if hidden || !layout.sequences.is_empty() {
                        let mut start = 0;
                        out.commands.retain_mut(|cmd| {
                            if cmd.appearance.opacity <= 0. {
                                return false;
                            }
                            let end = start + cmd.range.len();
                            cmd.range = start..end;
                            start = end;
                            if p.meshes[cmd.mesh].sequence {
                                cmd.image = out.images[cmd.mesh];
                            }
                            true
                        });
                    }
                    out.commands.as_slice()
                };
                for cmd in draws {
                    let g = &p.meshes[cmd.mesh];
                    if let Some(skin) = &g.skin {
                        skin.append_bind_points(skin_worlds, &mut out.positions);
                    } else {
                        let base = if g.sequence {
                            g.data
                                .mesh
                                .sequence
                                .as_ref()
                                .and_then(|s| s.frames.get(out.images[cmd.mesh]))
                                .and_then(|f| f.positions.as_ref())
                                .unwrap_or(&g.base)
                        } else {
                            &g.base
                        };
                        append_rigid(base, g.parent, &out.worlds, &mut out.positions);
                    }
                }
                return finite(&out.positions);
            }
        }
        out.fixed = None;
        let mut ranked;
        let layout = if let Some(v) = out.controls.as_deref().filter(|v| !v.orders.is_empty()) {
            ranked = Layout {
                selected: layout.selected.clone(),
                ..Default::default()
            };
            p.rank(
                &mut ranked,
                &layout.priorities,
                &v.orders,
                &v.scene.group_order,
            );
            &ranked
        } else {
            layout
        };
        if self.mixed.is_none()
            && layout.clips.is_empty()
            && plan.mesh_deforms.is_empty()
            && out
                .controls
                .as_ref()
                .and_then(|v| v.layer_calls.first())
                .is_none_or(|w| w.offsets().next().is_none())
        {
            if p.controls.is_none() {
                self.draw_layout::<false, false>(p, plan, layout, time)
            } else {
                self.draw_layout::<false, true>(p, plan, layout, time)
            }
        } else {
            self.draw_layout::<true, true>(p, plan, layout, time)
        }
    }
    fn draw_layout<const DYNAMIC: bool, const CONTROLS: bool>(
        &mut self,
        p: &Program,
        plan: &MotionPlan,
        layout: &Layout,
        time: f32,
    ) -> Result<(), Status> {
        let out = &mut self.output;
        out.commands.clear();
        out.dependencies.clear();
        out.clipped.clear();
        out.positions.clear();
        let mut clips = layout
            .clips
            .iter()
            .filter(|(_, r)| !r.is_empty())
            .peekable();
        let mut polygon = None;
        let mut budget = OFFSCREEN_BUDGET_BYTES as usize / 32;
        // Glue pairs address the original vertices. When a seam and a clip
        // coexist, defer topology changes until every seam has been applied.
        let defer = DYNAMIC
            && !layout.clips.is_empty()
            && p.controls
                .as_ref()
                .is_some_and(|c| !c.input.glue.is_empty());
        let mut deferred = Vec::new();
        for (rank, &index) in layout.meshes.iter().enumerate() {
            if let Some(&(slot, ref range)) = clips.next_if(|(_, r)| DYNAMIC && r.start == rank) {
                let j = layout.selected[slot].unwrap();
                let shape = p.rig.slots[slot].members[j].control().unwrap();
                let ControlKind::Clipping {
                    convex, inverse, ..
                } = shape.kind
                else {
                    unreachable!()
                };
                p.points(
                    plan,
                    self.mixed.as_deref(),
                    out.controls.as_ref().and_then(|v| v.layer_calls.first()),
                    slot,
                    j,
                    time,
                    &out.worlds,
                    &mut self.scratch.control,
                    &mut self.source,
                )?;
                let shape = crate::polygon_clip::Polygon::new(
                    self.scratch
                        .control
                        .points
                        .iter()
                        .map(|v| Vec2::new(v[0] as f32, v[1] as f32))
                        .collect(),
                    convex,
                    inverse,
                )?;
                if defer {
                    if !shape.is_identity() {
                        deferred.push((range.clone(), shape));
                    }
                } else {
                    polygon = Some((range.end, shape));
                }
            }
            let g = &p.meshes[index];
            let m = &g.data.mesh;
            let (appearance, dark) = g.tint(
                if CONTROLS {
                    out.controls
                        .as_ref()
                        .map_or(g.appearance, |v| v.meshes[index])
                } else {
                    g.appearance
                },
                if p.sliders
                    || self.mixed.is_some()
                    || !plan.tracks.color_slots.is_empty()
                    || (CONTROLS
                        && (p.controls.as_ref().is_some_and(|c| c.character_colors)
                            || out.controls.as_ref().is_some_and(|v| {
                                v.layer_calls.first().is_some_and(|w| !w.scalars.is_empty())
                            })))
                {
                    &self.colors
                } else {
                    &p.topology.colors
                },
            );
            let hidden = !m.enabled || appearance.opacity <= 0.;
            let target = m.enabled && p.hit_meshes.contains(&index);
            // A hidden seam endpoint can move a visible mesh, even through
            // other hidden endpoints. Unrelated meshes need no vertices.
            if hidden
                && !target
                && !g.dependency
                && !p.controls.as_ref().is_some_and(|c| c.glued(index))
            {
                continue;
            }
            let image = if g.sequence {
                let sample = if let Some(mixed) = &self.mixed {
                    mixed.images.get(&index).copied()
                } else {
                    out.controls
                        .as_ref()
                        .and_then(|v| v.layer_calls.first()?.image(index))
                        .or_else(|| {
                            plan.sequences
                                .get(&index)
                                .and_then(|(len, k)| curve::sequence_frame(*len, k, time))
                        })
                };
                let sample = sample.or_else(|| out.controls.as_ref()?.character.steps.image(index));
                m.sequence_index(self.slider_images.get(&index).copied().or(sample))
                    .unwrap_or(0)
            } else {
                0
            };
            let frame = if g.sequence {
                m.sequence.as_ref().and_then(|s| s.frames.get(image))
            } else {
                None
            };
            let shaped = (if CONTROLS {
                out.controls.as_deref()
            } else {
                None
            })
            .and_then(|v| v.positions.get(index))
            .filter(|v| !v.is_empty())
            .map(|v| v.as_slice());
            let start = out.positions.len();
            let mut offsets = [None, None];
            if let Some(mixed) = self.mixed.as_deref().filter(|_| DYNAMIC) {
                offsets = [
                    mixed.source.get(&index).map(Vec::as_slice),
                    mixed.native.get(&index).map(Vec::as_slice),
                ];
            } else if let Some(d) = DYNAMIC.then(|| plan.mesh_deforms.get(&index)).flatten() {
                if let Some((n, source)) = &d.source {
                    offsets[0] = source
                        .sample_into(time, *n, &mut self.source)?
                        .then_some(self.source.as_slice());
                }
                if let Some((bound, keys)) = &d.native {
                    offsets[1] = bound
                        .sample_into(keys, time, &mut self.native)
                        .then_some(self.native.as_slice());
                }
            }
            if DYNAMIC && self.mixed.is_none() {
                if let Some(w) = out.controls.as_ref().and_then(|v| v.layer_calls.first()) {
                    offsets[0] = w.offset(calls::Offset::Source(index)).or(offsets[0]);
                    offsets[1] = w.offset(calls::Offset::Native(index)).or(offsets[1]);
                }
            }
            // Only the unchanged base positions have compiled cell coordinates.
            let base_map = if CONTROLS
                && g.skin.is_none()
                && shaped.is_none()
                && offsets == [None, None]
                && frame.and_then(|f| f.positions.as_ref()).is_none()
            {
                p.controls
                    .as_ref()
                    .zip(out.controls.as_ref())
                    .and_then(|(c, v)| v.scene.base_mapping(c, index))
            } else {
                None
            };
            if let Some((warp, map)) = base_map {
                warp.append_mapped(map, &mut out.positions);
            } else if let Some(skin) = &g.skin {
                skin.pose(
                    m.skinning.as_ref().unwrap(),
                    &g.base,
                    p.topology.skin_bind(),
                    if self.skin_worlds.is_empty() {
                        &out.worlds
                    } else {
                        &self.skin_worlds
                    },
                    offsets,
                    true,
                )
                .append(shaped.unwrap_or(&g.base), &mut out.positions)?;
                if let Some(parent) = g.parent {
                    out.worlds[parent].apply_points(&mut out.positions[start..]);
                }
            } else {
                let frame_positions = frame.and_then(|f| f.positions.as_deref());
                if offsets == [None, None] && (shaped.is_none() || frame_positions.is_none()) {
                    append_rigid(
                        shaped.or(frame_positions).unwrap_or(&g.base),
                        g.parent,
                        &out.worlds,
                        &mut out.positions,
                    );
                } else {
                    out.positions.extend_from_slice(shaped.unwrap_or(&g.base));
                    let positions = &mut out.positions[start..];
                    crate::skinning::RigidMeshGeometry::resolve(m, Some(image), offsets)?
                        .apply(&g.base, positions);
                    if let Some(parent) = g.parent {
                        out.worlds[parent].apply_points(positions);
                    }
                }
            }
            if let (true, Some(c), Some(v)) =
                (CONTROLS && base_map.is_none(), &p.controls, &out.controls)
            {
                v.scene.apply(c, index, &mut out.positions[start..]);
            }
            if target
                && !p
                    .controls
                    .as_ref()
                    .is_some_and(|c| !c.input.glue.is_empty())
            {
                let vertices = &out.positions[start..];
                finite(vertices)?;
                out.spatial
                    .as_mut()
                    .unwrap()
                    .targets
                    .entry(index)
                    .or_default()
                    .extend_from_slice(vertices);
                if hidden && !g.dependency {
                    out.positions.truncate(start);
                    continue;
                }
            }
            let mut clipped = None;
            if let Some((_, poly)) = polygon
                .as_ref()
                .filter(|(end, c)| DYNAMIC && rank < *end && !c.is_identity())
            {
                let (vertices, uvs, indices) = poly.clip(
                    &out.positions[start..],
                    frame.map_or(&m.uvs, |f| &f.uvs),
                    &g.data.indices,
                    &mut budget,
                )?;
                out.positions.truncate(start);
                out.positions.extend(vertices);
                clipped = Some(out.clipped.len());
                out.clipped.push((uvs, indices));
            }
            let commands = if hidden {
                &mut out.dependencies
            } else {
                &mut out.commands
            };
            commands.push(Command {
                mesh: index,
                image,
                range: start..out.positions.len(),
                appearance,
                dark,
                clipped,
            });
        }
        if let (Some(c), Some(v)) = (&p.controls, &mut out.controls) {
            v.scene.glue(
                c,
                out.commands
                    .iter()
                    .chain(&out.dependencies)
                    .map(|cmd| (cmd.mesh, cmd.range.start)),
                &mut out.positions,
            );
        }
        // Glue operates on source topology. Copy hit targets after it and before clipping.
        if !p.hit_meshes.is_empty()
            && p.controls
                .as_ref()
                .is_some_and(|c| !c.input.glue.is_empty())
        {
            for cmd in out.commands.iter().chain(&out.dependencies) {
                if p.hit_meshes.contains(&cmd.mesh) && p.meshes[cmd.mesh].data.mesh.enabled {
                    let vertices = &out.positions[cmd.range.clone()];
                    finite(vertices)?;
                    out.spatial
                        .as_mut()
                        .unwrap()
                        .targets
                        .entry(cmd.mesh)
                        .or_default()
                        .extend_from_slice(vertices);
                }
            }
        }
        if !deferred.is_empty() {
            let mut clips = vec![None; p.meshes.len()];
            for (range, shape) in &deferred {
                for &mesh in &layout.meshes[range.clone()] {
                    clips[mesh] = Some(shape);
                }
            }
            let mut positions = Vec::with_capacity(out.positions.len());
            for cmd in out.commands.iter_mut().chain(&mut out.dependencies) {
                let base = &out.positions[cmd.range.clone()];
                let start = positions.len();
                if let Some(shape) = clips[cmd.mesh] {
                    let g = &p.meshes[cmd.mesh];
                    let m = &g.data.mesh;
                    let uv = m
                        .sequence
                        .as_ref()
                        .and_then(|s| s.frames.get(cmd.image))
                        .map_or(&m.uvs, |f| &f.uvs);
                    let (vertices, uvs, indices) =
                        shape.clip(base, uv, &g.data.indices, &mut budget)?;
                    positions.extend(vertices);
                    cmd.clipped = Some(out.clipped.len());
                    out.clipped.push((uvs, indices));
                } else {
                    positions.extend_from_slice(base);
                }
                cmd.range = start..positions.len();
            }
            out.positions = positions;
        }
        finite(&out.positions)
    }
}
#[inline]
fn append_rigid(base: &[Vec2], parent: Option<usize>, worlds: &[BoneWorld], out: &mut Vec<Vec2>) {
    if let Some(parent) = parent {
        let world = &worlds[parent];
        out.extend(base.iter().map(|&v| world.geometry_point(v)));
    } else {
        out.extend_from_slice(base);
    }
}

#[inline]
fn finite(positions: &[Vec2]) -> Result<(), Status> {
    if !crate::geometry::positions_finite(positions) {
        return Err(invalid("Nonfinite vertex"));
    }
    Ok(())
}
impl Layout {
    pub(super) fn prepare_fixed(&mut self, p: &Program, tracks: &ScalarPlan) {
        if !p.mask_sources.is_empty() || !self.clips.is_empty() {
            return;
        }
        let mut end = 0;
        let mut commands = Vec::with_capacity(self.meshes.len());
        for &index in &self.meshes {
            let g = &p.meshes[index];
            let (appearance, dark) = g.tint(g.appearance, &p.topology.colors);
            if !g.data.mesh.enabled {
                continue;
            }
            if g.slot
                .is_some_and(|slot| tracks.color_slots.binary_search(&slot).is_ok())
            {
                self.tinted.push(commands.len());
            } else if appearance.opacity <= 0. {
                continue;
            }
            if g.sequence {
                self.sequences.push(index);
            }
            let start = end;
            end += g.base.len();
            commands.push(Command {
                mesh: index,
                image: 0,
                range: start..end,
                appearance,
                dark,
                clipped: None,
            });
        }
        self.fixed = Some(commands.into());
    }
}
impl Geometry {
    fn tint(&self, mut appearance: Appearance, colors: &[[f32; 7]]) -> (Appearance, [f32; 3]) {
        let mut dark = [0.; 3];
        if let Some(slot) = self.slot {
            let color = colors[slot];
            appearance.opacity *= color[3];
            for i in 0..3 {
                appearance.multiply[i] *= color[i];
            }
            dark.copy_from_slice(&color[4..]);
        }
        (appearance, dark)
    }
}
