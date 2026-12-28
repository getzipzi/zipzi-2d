//! Bound scene slots. Local grids are evaluated before bone constraints,
//! parent spaces and Glue are applied only after world matrices are final.
use super::*;
use crate::{
    deformers::QuadMap,
    grid::{self, BlendSelection, BlendSelectionInput, Selection},
    shape::{self, Branch, ShapeColumns},
    transform::{self, Space, TransformState},
};
use zipzi_contract::{
    animation::SceneDelta,
    evaluation::OffscreenFrame,
    function::Column,
    model::{BindingAxis, DeltaKeyforms, SceneTrack},
};

type Axes = Vec<(usize, Vec<f32>, f32)>;
#[derive(Default)]
struct Parent {
    tables: Vec<(usize, shape::WarpColumns<Column>)>,
    deltas: Vec<usize>,
    parameters: Vec<usize>,
    skin: Option<crate::skinning::PreparedSkinning>,
    part: Option<usize>,
}
#[derive(Clone, Default)]
struct WarpCache {
    // Empty means this Warp uses its immutable setup points.
    points: Vec<Vec2>,
    branch: Branch,
    overridden: bool,
    moved: bool,
    mapping: QuadMap,
}

// A signed zero can affect later direction computations. Check the actual
// affine inputs rather than approximating movement with an epsilon.
fn same_basis(a: &BoneWorld, b: &BoneWorld) -> bool {
    a.origin.map(f64::to_bits) == b.origin.map(f64::to_bits)
        && a.x_axis.map(f64::to_bits) == b.x_axis.map(f64::to_bits)
        && a.y_axis.map(f64::to_bits) == b.y_axis.map(f64::to_bits)
        && a.direction_scale.map(f32::to_bits) == b.direction_scale.map(f32::to_bits)
}

struct Seam {
    a: usize,
    b: usize,
    pairs: Vec<(usize, usize, f32, f32)>,
    axes: Axes,
}
pub(super) struct Scene {
    axes: Vec<Axes>,
    bindings: HashMap<String, usize>,
    parents: Vec<Parent>,
    mesh_parents: Vec<Option<GeometryNode<usize>>>,
    mesh_maps: Vec<Option<(usize, QuadMap)>>,
    bone_parts: Vec<Option<usize>>,
    tables: HashMap<String, Vec<usize>>,
    pub(super) bases: Vec<(usize, Vec<usize>)>,
    bone_deltas: Vec<usize>,
    blend: Vec<BlendSelectionInput>,
    targets: HashMap<String, Vec<usize>>,
    seams: Vec<Option<Seam>>,
    glued: Vec<bool>,
    groups: HashMap<String, usize>,
}
impl ControlPlan {
    pub(in crate::model) fn glued(&self, mesh: usize) -> bool {
        self.scene.glued[mesh]
    }
}

#[derive(Clone, Default)]
pub(in crate::model) struct Frame {
    selections: Vec<Selection>,
    blend: Vec<BlendSelection>,
    points: Vec<Vec2>,
    transforms: Vec<TransformState>,
    warps: Vec<WarpCache>,
    warp_parameters: Option<Vec<f32>>,
    warp_bones: Vec<BoneWorld>,
    domains: Vec<bool>,
    branches: Vec<Branch>,
    pub changes: BTreeMap<String, SceneDelta>,
    pub locals: Vec<(usize, BoneLocal)>,
    pub groups: Vec<OffscreenFrame>,
    pub group_order: Vec<Option<i32>>,
    pub parents: Vec<Option<usize>>,
    enabled: Vec<bool>,
    intensities: Vec<f32>,
    ranges: Vec<Option<usize>>,
}
pub(super) fn axes(
    input: &ControlInput,
    params: &HashMap<String, usize>,
    source: &[BindingAxis],
) -> Result<(Axes, usize), Status> {
    let mut axes = vec![];
    let mut count = 1usize;
    for axis in source.iter().filter(|a| !a.parameter_id.is_empty()) {
        let param = find(params, &axis.parameter_id)?;
        let values = axis.samples.iter().map(|v| v.value).collect::<Vec<_>>();
        if values.is_empty()
            || values.iter().any(|x| !x.is_finite())
            || values.windows(2).any(|w| w[0] >= w[1])
            || axes.len() >= 16
        {
            return Err(invalid(&axis.id));
        }
        count = count
            .checked_mul(values.len())
            .ok_or_else(|| invalid(&axis.id))?;
        let eps = 0.1f32.powi(input.parameters[param].decimal_places);
        if !eps.is_finite() || eps == 0. {
            return Err(invalid(&axis.id));
        }
        axes.push((param, values, eps));
    }
    Ok((axes, count))
}
fn select(axes: &Axes, values: &[f32], selection: &mut Selection) {
    grid::select_grid(
        axes.iter().map(|(i, k, e)| (k.as_slice(), values[*i], *e)),
        selection,
    )
}
impl Scene {
    pub fn prepare(
        input: &ControlInput,
        geometry: &[MeshInput],
        topology: &Topology,
        skeleton: &Skeleton,
        params: &HashMap<String, usize>,
        meshes: &HashMap<String, usize>,
        parts: &HashMap<String, usize>,
        motions: &[MotionInput],
    ) -> Result<Self, Status> {
        let graph = topology.tree.geometry();
        let transforms = graph.warp_indices();
        let rig = topology.tree.indices();
        let mut parents = Vec::with_capacity(input.transforms.len());
        for t in &input.transforms {
            if let Some(weights) = &t.warp_skinning {
                graph.validate_skinning(&t.id, &weights.binding)?;
            }
            let w = &t.warp;
            if !(1..=1024).contains(&w.rows)
                || !(1..=1024).contains(&w.columns)
                || w.points.len() != ((w.rows + 1) * (w.columns + 1)) as usize
            {
                return Err(invalid(&t.id));
            }
            crate::geometry::validate_positions(&w.points).into_result()?;
            parents.push(Parent {
                skin: crate::skinning::PreparedSkinning::warp(t, rig)?,
                part: t
                    .part_id
                    .as_ref()
                    .map(|id| find(parts, id.as_str()))
                    .transpose()?,
                ..Default::default()
            });
        }
        let bone_parts = skeleton
            .bones
            .iter()
            .map(|b| {
                skeleton
                    .bone_part(&b.id)
                    .filter(|_| b.part_visibility)
                    .map(|id| find(parts, id))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        for motion in motions {
            for (id, track) in &motion.channels.warps {
                calls::validate_warp(
                    id,
                    &input.transforms[find(transforms, id)?].warp,
                    &track.keys,
                )?;
            }
        }
        let mesh_parents = geometry
            .iter()
            .map(|m| {
                m.mesh
                    .parent_id
                    .as_ref()
                    .map(|p| graph.resolve(&m.mesh.id, p.into()))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mesh_maps = geometry
            .iter()
            .zip(&mesh_parents)
            .map(|(g, parent)| {
                let Some(GeometryNode::Warp(i)) = *parent else {
                    return None;
                };
                let w = &input.transforms[i].warp;
                if !w.quad || g.mesh.skinning.is_some() {
                    return None;
                }
                let mut map = QuadMap::default();
                map.prepare(w.rows as i32, w.columns as i32, &g.mesh.base_positions);
                Some((i, map))
            })
            .collect();
        let mut tables = HashMap::<String, Vec<usize>>::new();
        let mut sources = HashSet::new();
        let mut domains = HashSet::new();
        let mut grids = vec![];
        let mut bindings = HashMap::new();
        for (slot, b) in input.scene_bindings.iter().enumerate() {
            let (a, n) = axes(input, params, &b.axes)?;
            grids.push(a);
            let id = b.target_id();
            if grids[slot].is_empty() {
                continue;
            }
            match &b.track {
                SceneTrack::Part { keyforms, .. } => {
                    find(parts, id)?;
                    if bindings.insert(id.into(), slot).is_some() || keyforms.len() != n {
                        return Err(invalid(id));
                    }
                }
                SceneTrack::Properties(samples) => {
                    let size = match &samples.target {
                        SpaceParentId::Bone(id) => {
                            find(rig, id)?;
                            None
                        }
                        SpaceParentId::Warp(id) => {
                            let w = &input.transforms[find(transforms, id)?].warp;
                            Some((w.rows, w.columns))
                        }
                    };
                    shape::validate_shape_samples(&b.id, samples, size)?;
                    if samples.domain && !domains.insert(id) {
                        return Err(invalid(id));
                    }
                    for key in samples.ports.keys() {
                        if !sources.insert((id, key)) {
                            return Err(invalid(id));
                        }
                    }
                    for column in samples.outputs.values() {
                        if column.cells() != n
                            || !match column {
                                Column::Scalar { values, unit } => {
                                    values.iter().all(|&n| unit.accepts(n))
                                }
                                Column::Coordinate { values } => {
                                    values.iter().all(|&n| (n as f32).is_finite())
                                }
                                Column::WarpPoints {
                                    values,
                                    rows,
                                    columns,
                                } => {
                                    size == Some((*rows, *columns))
                                        && values.iter().all(|v| {
                                            v.positions.len()
                                                == ((rows + 1) * (columns + 1)) as usize
                                                && crate::geometry::validate_positions(&v.positions)
                                                    .is_ok()
                                                && v.bezier
                                                    .as_ref()
                                                    .is_none_or(|b| b.validate().is_ok())
                                        })
                                }
                                _ => false,
                            }
                        {
                            return Err(invalid(&b.id));
                        }
                    }
                    tables.entry(id.into()).or_default().push(slot);
                }
            }
        }
        let bases = skeleton
            .bones
            .iter()
            .enumerate()
            .filter_map(|(i, b)| tables.get(&b.id).map(|slots| (i, slots.clone())))
            .collect();
        let mut bone_deltas = Vec::new();
        let mut targets = HashMap::<String, Vec<usize>>::new();
        let mut blend = vec![];
        for (i, b) in input.blends.iter().enumerate() {
            let t = input
                .blend_tables
                .get(&b.key_table_id)
                .ok_or_else(|| invalid(&b.id))?;
            let keys = t.samples.iter().map(|v| v.value).collect::<Vec<_>>();
            let base_key = t
                .samples
                .iter()
                .position(|v| v.id == t.base_sample_id)
                .ok_or_else(|| invalid(&b.id))?;
            if keys.len() != b.keyforms.len()
                || keys.iter().any(|k| !k.is_finite())
                || keys.windows(2).any(|w| w[0] >= w[1])
            {
                return Err(invalid(&b.id));
            }
            let mut constraints = vec![];
            for id in &b.constraint_ids {
                let mut c = input
                    .blend_constraints
                    .get(id)
                    .ok_or_else(|| invalid(id))?
                    .clone();
                c.keys = c.samples.iter().map(|s| s.value).collect();
                c.weights = c.samples.iter().map(|s| s.weight).collect();
                if c.samples
                    .iter()
                    .any(|s| !s.value.is_finite() || !s.weight.is_finite())
                {
                    return Err(invalid(id));
                }
                constraints.push((find(params, &c.parameter_id)?, c));
            }
            if let DeltaKeyforms::Bone(_) = &b.keyforms {
                let bone = find(rig, &b.target_id)?;
                if !targets.contains_key(&b.target_id) {
                    bone_deltas.push(bone);
                }
            }
            if let DeltaKeyforms::Warp(forms) = &b.keyforms {
                let n = input.transforms[find(transforms, &b.target_id)?]
                    .warp
                    .points
                    .len();
                if forms
                    .iter()
                    .any(|f| !f.points.is_empty() && f.points.len() != n)
                {
                    return Err(invalid(&b.id));
                }
            }
            if let DeltaKeyforms::Mesh(forms) = &b.keyforms {
                let n = geometry[find(meshes, &b.target_id)?].mesh.vertex_ids.len();
                if forms
                    .iter()
                    .any(|f| !f.positions.is_empty() && f.positions.len() != n)
                {
                    return Err(invalid(&b.id));
                }
            }
            blend.push(BlendSelectionInput {
                mix: b.constraint_mix,
                keys,
                base_key,
                parameter: find(params, &t.parameter_id)?,
                constraints,
            });
            targets.entry(b.target_id.clone()).or_default().push(i);
        }
        // Resolve every local dependency once, including BlendShape gates.
        for (parent, t) in parents.iter_mut().zip(&input.transforms) {
            if let Some(slots) = tables.get(&t.id) {
                for &slot in slots {
                    let columns =
                        ShapeColumns::from(input.scene_bindings[slot].track.properties().unwrap());
                    parent.tables.push((slot, columns.warp_columns().bind()));
                    parent.parameters.extend(grids[slot].iter().map(|a| a.0));
                }
            }
            if let Some(slots) = targets.get(&t.id) {
                parent.deltas.clone_from(slots);
                for &slot in slots {
                    parent.parameters.push(blend[slot].parameter);
                    parent
                        .parameters
                        .extend(blend[slot].constraints.iter().map(|c| c.0));
                }
            }
            parent.parameters.sort_unstable();
            parent.parameters.dedup();
        }
        let mut seams = vec![];
        let mut glued = vec![false; geometry.len()];
        for g in &input.glue {
            let (Some(a), Some(b)) = (g.mesh_a_id.resolved_id(), g.mesh_b_id.resolved_id()) else {
                seams.push(None);
                continue;
            };
            let (a, b) = (find(meshes, a)?, find(meshes, b)?);
            let mut pairs = vec![];
            for p in &g.pairs {
                let (Some(u), Some(v)) = (p.vertex_a, p.vertex_b) else {
                    continue;
                };
                let vertex = |i: usize, id| {
                    geometry[i]
                        .mesh
                        .vertex_ids
                        .iter()
                        .position(|v| *v == id)
                        .ok_or_else(|| invalid(&p.id))
                };
                if !p.weight_a.is_finite() || !p.weight_b.is_finite() {
                    return Err(invalid(&p.id));
                }
                pairs.push((vertex(a, u)?, vertex(b, v)?, p.weight_a, p.weight_b));
            }
            let axes = if let Some(b) = &g.binding {
                let (a, n) = axes(input, params, &b.axes)?;
                if !a.is_empty() && b.keyforms.len() != n {
                    return Err(invalid(&g.id));
                }
                a
            } else {
                vec![]
            };
            if !pairs.is_empty() {
                glued[a] = true;
                glued[b] = true;
            }
            seams.push(Some(Seam { a, b, pairs, axes }));
        }
        let mut groups = HashMap::new();
        index(input.offscreens.iter().map(|os| &os.id))?;
        for (i, os) in input.offscreens.iter().enumerate() {
            find(parts, &os.part_id)?;
            if groups.insert(os.part_id.clone(), i).is_some() {
                return Err(invalid(&os.part_id));
            }
            for mask in &os.masks {
                find(meshes, mask)?;
            }
        }
        for part in &input.parts {
            let mut id = part.parent_id.as_str();
            let mut depth = 0;
            while !id.is_empty() {
                depth += 1;
                if depth > parts.len() {
                    return Err(invalid(id));
                }
                id = &input.parts[find(parts, id)?].parent_id;
            }
        }
        Ok(Self {
            axes: grids,
            bindings,
            parents,
            mesh_parents,
            mesh_maps,
            bone_parts,
            tables,
            bone_deltas,
            bases,
            blend,
            targets,
            seams,
            glued,
            groups,
        })
    }
    fn rows<'a>(
        &'a self,
        c: &'a ControlPlan,
        id: &str,
    ) -> impl Iterator<Item = (&'a DeltaKeyforms, usize)> {
        self.targets
            .get(id)
            .into_iter()
            .flatten()
            .map(|&i| (&c.input.blends[i].keyforms, i))
    }
}
fn tables<'a>(
    c: &'a ControlPlan,
    selections: &'a [Selection],
    id: &str,
) -> impl Iterator<Item = (ShapeColumns<'a>, &'a Selection)> + 'a {
    c.scene.tables.get(id).into_iter().flatten().map(|&j| {
        (
            ShapeColumns::from(c.input.scene_bindings[j].track.properties().unwrap()),
            &selections[j],
        )
    })
}
impl Frame {
    pub fn sample(
        &mut self,
        c: &ControlPlan,
        p: &Program,
        values: &[f32],
        positions: &mut Vec<Vec<Vec2>>,
        meshes: &mut [Appearance],
        orders: &mut [Option<i32>],
    ) -> Result<(), Status> {
        let scene = &c.scene;
        let input = &c.input;
        self.selections
            .resize_with(scene.axes.len(), Default::default);
        for (a, s) in scene.axes.iter().zip(&mut self.selections) {
            select(a, values, s);
        }
        self.blend.resize_with(scene.blend.len(), Default::default);
        for (b, s) in scene.blend.iter().zip(&mut self.blend) {
            s.sample_with(b, |i| values[i]);
        }
        self.locals.clear();
        self.domains.clear();
        self.domains.resize(p.rig.bones.len(), true);
        for (i, slots) in &scene.bases {
            let mut local = p.topology.tree.setup()[*i];
            for &slot in slots {
                let columns =
                    ShapeColumns::from(input.scene_bindings[slot].track.properties().unwrap());
                let selection = &self.selections[slot];
                self.domains[*i] &= columns.enabled(selection);
                columns.sample_bone(selection, &mut local)?;
            }
            self.locals.push((*i, local));
        }
        self.enabled.clear();
        for part in &input.parts {
            let active = scene
                .bindings
                .get(&part.id)
                .is_none_or(|&slot| self.selections[slot].enabled);
            self.enabled.push(active && part.enabled);
        }
        for (i, part) in input.parts.iter().enumerate() {
            let mut parent = &part.parent_id;
            while !parent.is_empty() {
                let j = c.parts[parent];
                self.enabled[i] &= self.enabled[j];
                parent = &input.parts[j].parent_id;
            }
        }
        self.group_order.clear();
        if !orders.is_empty() {
            for id in &input.group_parts {
                let Some(&part) = c.parts.get(id) else {
                    self.group_order.push(None);
                    continue;
                };
                let mut order = input.parts[part].draw_order;
                if let Some(&slot) = scene.bindings.get(id) {
                    let s = &self.selections[slot];
                    if let SceneTrack::Part { keyforms, .. } = &input.scene_bindings[slot].track {
                        order = s
                            .indices
                            .iter()
                            .zip(&s.weights)
                            .map(|(&i, w)| keyforms[i].draw_order * w)
                            .sum();
                    }
                }
                if let Some(d) = self.changes.get(id) {
                    order += d.order;
                }
                for (rows, slot) in scene.rows(c, id) {
                    if let DeltaKeyforms::Part(rows) = rows {
                        for &(i, w) in self.blend[slot].as_slice() {
                            order += rows[i].draw_order * w;
                        }
                    }
                }
                self.group_order.push(Some(grid::sampled_order(order)));
            }
        }
        for (i, chain) in c.part_chain.iter().enumerate() {
            if chain.iter().any(|&j| !self.enabled[j]) {
                meshes[i].opacity = 0.;
            }
        }
        if !scene.blend.is_empty() {
            positions.resize_with(meshes.len(), Vec::new);
            for (id, slots) in &scene.targets {
                let Some(&i) = c.meshes.get(id) else { continue };
                if positions[i].is_empty() {
                    positions[i].clone_from(&p.meshes[i].base);
                }
                let attr = &mut meshes[i];
                let mut order = orders[i].unwrap_or(p.meshes[i].data.order) as f32;
                for &slot in slots {
                    if let DeltaKeyforms::Mesh(rows) = &input.blends[slot].keyforms {
                        for &(j, w) in self.blend[slot].as_slice() {
                            let f = &rows[j];
                            for (v, d) in positions[i].iter_mut().zip(&f.positions) {
                                v.x += d.x * w;
                                v.y += d.y * w;
                            }
                            order += f.draw_order.unwrap_or(0.) * w;
                            grid::add_delta(attr, f.opacity, f.multiply, f.screen, w);
                        }
                    }
                }
                grid::clamp_blend(attr);
                orders[i] = Some(grid::sampled_order(order.clamp(0., 1000.)));
            }
        }
        self.intensities.clear();
        for (seam, g) in scene.seams.iter().zip(&input.glue) {
            let mut k = g.intensity;
            if let (Some(seam), Some(b)) = (seam, &g.binding) {
                if !seam.axes.is_empty() {
                    let mut s = Selection::default();
                    select(&seam.axes, values, &mut s);
                    k = s
                        .indices
                        .iter()
                        .zip(&s.weights)
                        .map(|(&i, w)| b.keyforms[i].intensity * w)
                        .sum();
                }
            }
            if let Some(d) = self.changes.get(&g.id) {
                k += d.intensity;
            }
            for (rows, slot) in scene.rows(c, &g.id) {
                if let DeltaKeyforms::Glue(rows) = rows {
                    for &(j, w) in self.blend[slot].as_slice() {
                        k += rows[j].intensity * w;
                    }
                }
            }
            self.intensities.push(k.clamp(0., 1.));
        }
        self.groups.clear();
        if !scene.groups.is_empty() {
            self.parents.clear();
            self.parents.extend(c.part_chain.iter().map(|chain| {
                chain
                    .iter()
                    .find_map(|&i| scene.groups.get(&input.parts[i].id).copied())
            }));
            for (i, os) in input.offscreens.iter().enumerate() {
                let part = c.parts[&os.part_id];
                let mut id = &input.parts[part].parent_id;
                let mut parent = None;
                while !id.is_empty() {
                    if let Some(&j) = scene.groups.get(id) {
                        parent = Some(input.offscreens[j].id.clone());
                        break;
                    }
                    id = &input.parts[c.parts[id]].parent_id;
                }
                let sel = scene.bindings.get(&os.part_id).map(|&slot| {
                    (
                        input.scene_bindings[slot].track.len(),
                        &self.selections[slot],
                    )
                });
                self.groups.push(crate::composite::group(
                    os.into(),
                    os.enabled && self.enabled[part],
                    sel,
                    scene.rows(c, &os.id),
                    &self.blend,
                    i as i32,
                    parent,
                    true,
                )?);
            }
        }
        Ok(())
    }

    pub fn local_base(&self, i: usize) -> Option<BoneLocal> {
        self.locals
            .iter()
            .find_map(|&(j, base)| (j == i).then_some(base))
    }
    pub fn finish_bones(&self, c: &ControlPlan, p: &Program, locals: &mut [BoneLocal]) {
        for &i in &c.scene.bone_deltas {
            let b = &p.rig.bones[i];
            shape::apply_bone_deltas(
                b,
                &mut locals[i],
                c.scene.rows(c, &b.id).filter_map(|(rows, slot)| {
                    let DeltaKeyforms::Bone(rows) = rows else {
                        return None;
                    };
                    Some((rows.as_slice(), self.blend[slot].as_slice()))
                }),
            );
        }
    }
    pub fn anchor(
        &self,
        c: &ControlPlan,
        rig: &Skeleton,
        locals: &mut [BoneLocal],
    ) -> Result<(), Status> {
        c.surfaces.apply(
            rig,
            locals,
            |id| c.input.transforms.iter().find(|t| t.id == id),
            |id| tables(c, &self.selections, id),
        )
    }
    /// Cache local samples independently of parent motion. Scene changes
    /// apply after ordinary tables and must also invalidate on release.
    fn sample_warp(
        &mut self,
        c: &ControlPlan,
        i: usize,
        parameters: &[f32],
        previous: Option<&[f32]>,
    ) -> Result<bool, Status> {
        let t = &c.input.transforms[i];
        let options = &c.scene.parents[i];
        let cache = &mut self.warps[i];
        let change = self.changes.get(&t.id);
        let resample = cache.overridden
            || change.is_some()
            || previous.is_none_or(|old| {
                options
                    .parameters
                    .iter()
                    .any(|&j| old[j].to_bits() != parameters[j].to_bits())
            });
        cache.overridden = change.is_some();
        if !resample {
            return Ok(false);
        }
        cache.mapping.clear();
        if options.tables.is_empty() && options.deltas.is_empty() && change.is_none() {
            cache.points.clear();
            cache.branch = Branch {
                enabled: t.enabled,
                appearance: t.appearance,
            };
        } else {
            cache.branch = transform::sample_local(
                t,
                options
                    .tables
                    .iter()
                    .map(|(j, cols)| (cols.view(), &self.selections[*j])),
                change.into_iter(),
                options
                    .deltas
                    .iter()
                    .map(|&j| (&c.input.blends[j].keyforms, j)),
                &self.blend,
                &mut cache.points,
            )?;
        }
        Ok(true)
    }

    pub fn spaces(
        &mut self,
        c: &ControlPlan,
        p: &Program,
        locals: &[BoneLocal],
        worlds: &mut [BoneWorld],
        skin_worlds: &[BoneWorld],
        parameters: &[f32],
        appearance: &mut [Appearance],
    ) -> Result<(), Status> {
        let s = &c.scene;
        let graph = p.topology.tree.geometry();
        if graph.order().is_empty() {
            return Ok(());
        }
        self.transforms
            .resize_with(s.parents.len(), Default::default);
        self.branches.resize(worlds.len(), Branch::default());
        self.warps.resize_with(s.parents.len(), Default::default);
        // Commit only after a complete geometry pass. Hidden ticks don't
        // publish geometry and failed evaluations may leave partial results.
        let previous = self.warp_parameters.take();
        for &node in graph.order() {
            match node {
                GeometryNode::Bone(i) => {
                    let parent = Space::resolve(
                        graph.parent(node),
                        worlds,
                        |i| self.branches[i],
                        &self.transforms,
                    );
                    let b = &p.rig.bones[i];
                    if graph.nearest_warp(i).is_some() {
                        worlds[i] = parent.child(b, locals[i])?;
                    }
                    self.branches[i] = Branch::bone(
                        b,
                        locals[i].appearance,
                        s.bone_parts[i].is_none_or(|j| self.enabled[j]),
                        self.domains[i],
                        parent.branch(),
                    );
                }
                GeometryNode::Warp(i) => {
                    let t = &c.input.transforms[i];
                    let options = &s.parents[i];
                    let edge = graph.parent(node);
                    let parent_moved = match edge {
                        None => false,
                        Some(GeometryNode::Warp(j)) => self.warps[j].moved,
                        Some(GeometryNode::Bone(j)) => self
                            .warp_bones
                            .get(j)
                            .is_none_or(|prior| !same_basis(prior, &worlds[j])),
                    };
                    let resample = self.sample_warp(c, i, parameters, previous.as_deref())?;
                    let cache = &mut self.warps[i];
                    let mut next = std::mem::take(&mut self.transforms[i]);
                    let parent =
                        Space::resolve(edge, worlds, |j| self.branches[j], &self.transforms);
                    next.inherit(
                        cache.branch,
                        options.part.is_none_or(|j| self.enabled[j]),
                        parent,
                    );
                    cache.moved = resample || parent_moved || options.skin.is_some();
                    if cache.moved {
                        let skin = options.skin.as_ref().map(|plan| {
                            let data = t.warp_skinning.as_ref().unwrap();
                            plan.pose(
                                &data.binding,
                                &data.setup,
                                p.topology.skin_bind(),
                                if skin_worlds.is_empty() {
                                    worlds
                                } else {
                                    skin_worlds
                                },
                                [None, None],
                                true,
                            )
                        });
                        let local = if cache.points.is_empty() {
                            &t.warp.points
                        } else {
                            &cache.points
                        };
                        let quad = match parent {
                            Space::Warp(w) if w.is_quad() && skin.is_none() => Some(w),
                            _ => None,
                        };
                        if let Some(w) = quad {
                            // A moving parent still uses the child's existing
                            // cell coordinates until the next local resample.
                            let mapping = (!resample).then_some(&mut cache.mapping);
                            w.compose_quad(t, local, mapping, &mut next)?;
                        } else {
                            self.points.clone_from(local);
                            transform::compose(t, parent, skin, None, &mut self.points, &mut next)?;
                        }
                    }
                    self.transforms[i] = next;
                }
            }
        }
        if !s.parents.is_empty() {
            let mut values = previous.unwrap_or_default();
            values.clear();
            values.extend_from_slice(parameters);
            self.warp_parameters = Some(values);
            self.warp_bones.clear();
            self.warp_bones.extend_from_slice(worlds);
        }
        for (a, &parent) in appearance.iter_mut().zip(&s.mesh_parents) {
            if parent.is_some() {
                let branch =
                    Space::resolve(parent, worlds, |i| self.branches[i], &self.transforms).branch();
                grid::inherit_appearance(a, &branch.appearance);
                if !branch.enabled {
                    a.opacity = 0.;
                }
            }
        }
        Ok(())
    }
    pub fn base_mapping<'a>(
        &'a self,
        c: &'a ControlPlan,
        mesh: usize,
    ) -> Option<(&'a TransformState, &'a QuadMap)> {
        let (i, map) = c.scene.mesh_maps[mesh].as_ref()?;
        Some((&self.transforms[*i], map))
    }
    pub fn apply(&self, c: &ControlPlan, mesh: usize, points: &mut [Vec2]) {
        if let Some(GeometryNode::Warp(i)) = c.scene.mesh_parents[mesh] {
            self.transforms[i].apply(points);
        }
    }
    pub fn glue(
        &mut self,
        c: &ControlPlan,
        commands: impl Iterator<Item = (usize, usize)>,
        points: &mut [Vec2],
    ) {
        if c.scene.seams.is_empty() {
            return;
        }
        self.ranges.clear();
        self.ranges.resize(c.meshes.len(), None);
        for (i, start) in commands {
            self.ranges[i] = Some(start);
        }
        for (seam, &k) in c.scene.seams.iter().zip(&self.intensities) {
            let Some(s) = seam else {
                continue;
            };
            let (Some(a), Some(b)) = (self.ranges[s.a], self.ranges[s.b]) else {
                continue;
            };
            for &(i, j, x, y) in &s.pairs {
                let (p, q) = grid::glue_pair(points[a + i], points[b + j], k, x, y);
                points[a + i] = p;
                points[b + j] = q;
            }
        }
    }
}

#[cfg(test)]
mod tests;
