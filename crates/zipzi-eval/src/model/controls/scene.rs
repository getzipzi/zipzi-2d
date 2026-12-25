//! Bound scene slots. Local grids are evaluated before bone constraints,
//! parent spaces and Glue are applied only after world matrices are final.
use super::*;
use crate::{
    grid::{self, BlendSelection, BlendSelectionInput, Selection},
    transform::{self, TransformState},
};
use zipzi_contract::{
    animation::SceneDelta,
    evaluation::OffscreenFrame,
    model::{BindingAxis, DeltaKeyforms, SceneTrack},
};

type Axes = Vec<(usize, Vec<f32>, f32)>;
struct Parent {
    needed_when_hidden: bool,
    skin: Option<crate::skinning::PreparedSkinning>,
    bone: Option<usize>,
    transform: Option<usize>,
    part: Option<usize>,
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
    mesh_parents: Vec<Option<usize>>,
    pub(super) bases: Vec<(usize, usize)>,
    blend: Vec<BlendSelectionInput>,
    targets: HashMap<String, Vec<usize>>,
    seams: Vec<Option<Seam>>,
    groups: HashMap<String, usize>,
}
#[derive(Clone, Default)]
pub(in crate::model) struct Frame {
    selections: Vec<Selection>,
    blend: Vec<BlendSelection>,
    points: Vec<Vec2>,
    transforms: Vec<TransformState>,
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
        rig: &HashMap<String, usize>,
        params: &HashMap<String, usize>,
        meshes: &HashMap<String, usize>,
        parts: &HashMap<String, usize>,
        motions: &[MotionInput],
    ) -> Result<Self, Status> {
        let transforms = index(input.transforms.iter().map(|t| &t.id))?;
        let mut parents = vec![];
        for (i, t) in input.transforms.iter().enumerate() {
            let mut p = Parent {
                needed_when_hidden: false,
                skin: crate::skinning::PreparedSkinning::warp(t, rig)?,
                part: t
                    .part_id
                    .as_ref()
                    .map(|id| find(parts, id.as_str()))
                    .transpose()?,
                bone: None,
                transform: None,
            };
            match &t.parent_id {
                Some(SpaceParentId::Bone(id)) => p.bone = Some(find(rig, id)?),
                Some(SpaceParentId::Transform(id)) => {
                    let parent = find(&transforms, id)?;
                    if parent >= i {
                        return Err(invalid(id));
                    }
                    p.transform = Some(parent);
                }
                None => {}
            }
            if let Some(w) = t.warp() {
                if !(1..=1024).contains(&w.rows)
                    || !(1..=1024).contains(&w.columns)
                    || w.points.len() != ((w.rows + 1) * (w.columns + 1)) as usize
                {
                    return Err(invalid(&t.id));
                }
                crate::geometry::validate_positions(&w.points).into_result()?;
            }
            if t.rotation_scale_unit
                .is_some_and(|x| !x.is_finite() || x <= 0.)
            {
                return Err(invalid(&t.id));
            }
            parents.push(p);
        }
        for motion in motions {
            for (id, track) in &motion.channels.warps {
                let w = input.transforms[find(&transforms, id)?]
                    .warp()
                    .ok_or_else(|| invalid(id))?;
                calls::validate_warp(id, w, &track.keys)?;
            }
        }
        let mesh_parents = geometry
            .iter()
            .map(|m| match &m.mesh.parent_id {
                Some(SpaceParentId::Transform(id)) => find(&transforms, id).map(Some),
                _ => Ok(None),
            })
            .collect::<Result<Vec<_>, _>>()?;
        // draw_layout retains mask sources and, for Glue, every hidden mesh
        // until seams have been applied. Their entire parent path needs geometry
        // even when visibility would normally skip the lattice evaluation.
        let mut require_parent = |mesh: usize| {
            if let Some(i) = mesh_parents[mesh] {
                parents[i].needed_when_hidden = true;
            }
        };
        if input.glue.is_empty() {
            for id in geometry
                .iter()
                .flat_map(|m| &m.mesh.masks)
                .chain(input.offscreens.iter().flat_map(|g| &g.masks))
            {
                require_parent(find(meshes, id)?);
            }
        } else {
            for i in 0..geometry.len() {
                require_parent(i);
            }
        }
        for i in (0..parents.len()).rev() {
            if parents[i].needed_when_hidden {
                if let Some(j) = parents[i].transform {
                    parents[j].needed_when_hidden = true;
                }
            }
        }
        let mut grids = vec![];
        let mut bindings = HashMap::new();
        let mut bases = vec![];
        for (slot, b) in input.scene_bindings.iter().enumerate() {
            let (a, n) = axes(input, params, &b.axes)?;
            grids.push(a);
            if grids[slot].is_empty() {
                continue;
            }
            let id = b.track.target_id();
            if bindings.insert(id.into(), slot).is_some() || b.track.len() != n {
                return Err(invalid(id));
            }
            match &b.track {
                SceneTrack::Bone { .. } => bases.push((find(rig, id)?, slot)),
                SceneTrack::Part { .. } => {
                    find(parts, id)?;
                }
                SceneTrack::Rotation { .. } => {
                    input.transforms[find(&transforms, id)?]
                        .rotation()
                        .ok_or_else(|| invalid(id))?;
                }
                SceneTrack::Warp { keyforms, .. } => {
                    let w = input.transforms[find(&transforms, id)?]
                        .warp()
                        .ok_or_else(|| invalid(id))?;
                    if keyforms.iter().any(|k| k.positions.len() != w.points.len()) {
                        return Err(invalid(id));
                    }
                }
            }
        }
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
        let mut seams = vec![];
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
            bases,
            blend,
            targets,
            seams,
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
        for &(i, slot) in &scene.bases {
            if let SceneTrack::Bone { keyforms, .. } = &input.scene_bindings[slot].track {
                let s = &self.selections[slot];
                self.locals.push((
                    i,
                    grid::blend_locals(
                        s.indices
                            .iter()
                            .zip(&s.weights)
                            .map(|(&k, &w)| (keyforms[k].local, w)),
                    ),
                ));
            }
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

    pub fn anchor(&self, c: &ControlPlan, locals: &mut [BoneLocal]) -> Result<(), Status> {
        c.surfaces.apply(
            locals,
            |id| c.input.transforms.iter().find(|t| t.id == id),
            |id| {
                let j = *c.scene.bindings.get(id)?;
                Some((
                    (&c.input.scene_bindings[j].track).into(),
                    self.selections[j].clone(),
                ))
            },
        )
    }
    pub fn spaces(
        &mut self,
        c: &ControlPlan,
        worlds: &[BoneWorld],
        skin_worlds: &[BoneWorld],
        bind_worlds: &[BoneWorld],
        appearance: &mut [Appearance],
    ) -> Result<(), Status> {
        let s = &c.scene;
        if s.parents.is_empty() {
            return Ok(());
        }
        self.transforms
            .resize_with(s.parents.len(), Default::default);
        for (i, (parent, t)) in s.parents.iter().zip(&c.input.transforms).enumerate() {
            let (prev, out) = self.transforms.split_at_mut(i);
            let binding = s.bindings.get(&t.id);
            transform::evaluate(
                t,
                parent.part.is_none_or(|part| self.enabled[part]),
                parent.transform.map(|j| &prev[j]),
                parent.bone.map(|j| &worlds[j]),
                parent.skin.as_ref().map(|plan| {
                    let skin = t.warp_skinning.as_ref().unwrap();
                    plan.pose(
                        &skin.binding,
                        &skin.setup,
                        bind_worlds,
                        skin_worlds,
                        [None, None],
                        true,
                    )
                }),
                None,
                binding.map(|&j| (&c.input.scene_bindings[j].track).into()),
                binding.map(|&j| &self.selections[j]),
                self.changes.get(&t.id).into_iter(),
                s.rows(c, &t.id),
                &self.blend,
                parent.needed_when_hidden,
                &mut self.points,
                &mut out[0],
            )
            .into_result()?;
        }
        for (a, parent) in appearance.iter_mut().zip(&s.mesh_parents) {
            if let Some(i) = parent {
                let parent = &self.transforms[*i];
                grid::inherit_appearance(a, &parent.appearance);
                if !parent.enabled {
                    a.opacity = 0.;
                }
            }
        }
        Ok(())
    }
    pub fn apply(&self, c: &ControlPlan, mesh: usize, points: &mut [Vec2]) {
        if let Some(i) = c.scene.mesh_parents[mesh] {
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
