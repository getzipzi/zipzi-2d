use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATION: AtomicU64 = AtomicU64::new(1);

fn ids<'a>(names: impl Iterator<Item = &'a str>) -> Result<HashMap<&'a str, usize>, Status> {
    let mut map = HashMap::new();
    for (i, id) in names.enumerate() {
        if id.is_empty() || map.insert(id, i).is_some() {
            return Err(invalid(format!("Empty or duplicate ID {id}")));
        }
    }
    Ok(map)
}

impl ModelInput {
    pub fn prepare(self) -> Result<CompiledModel, Status> {
        self.prepare_reusing(None)
    }
    /// Shared buffers are admitted only after checking their complete inputs.
    /// Every published model receives a fresh handle generation.
    pub fn prepare_reusing(self, prior: Option<&CompiledModel>) -> Result<CompiledModel, Status> {
        let Self {
            mut controls,
            namespace,
            rig,
            mut meshes,
            textures,
            groups,
            motions,
            registrations,
        } = self;
        let bones = ids(rig.bones.iter().map(|v| v.id.as_str()))?;
        let assets = ids(textures.iter().map(String::as_str))?;
        let motion_ids = ids(motions.iter().map(|m| m.id.as_str()))?;
        ids(registrations.iter().map(|r| r.1.id.as_str()))?;
        for (_, r) in &registrations {
            if !motion_ids.contains_key(r.clip_id.as_str()) {
                return Err(invalid(&r.clip_id));
            }
        }
        let mesh_ids = ids(meshes.iter().map(|m| m.mesh.id.as_str()))?;
        ids(rig.constraints.iter().map(|v| v.id.as_str()))?;
        let previous_topology = prior.map(|m| &m.0).filter(|p| {
            p.namespace == namespace
                && p.rig == rig
                && p.meshes
                    .iter()
                    .map(|g| &g.data.mesh.id)
                    .eq(meshes.iter().map(|m| &m.mesh.id))
        });
        let topology = if let Some(previous) = previous_topology {
            previous.topology.clone()
        } else {
            let tree = BoneTree::runtime(&rig.bones)?;
            let mut slot_indices = HashMap::new();
            for (i, s) in rig.slots.iter().enumerate() {
                if slot_indices.insert(s.id.clone(), i).is_some() {
                    return Err(invalid(&s.id));
                }
            }
            let mut placeholders = HashMap::new();
            let mut members = HashMap::new();
            let mut slots = vec![];
            let mut colors = vec![];
            for (i, s) in rig.slots.iter().enumerate() {
                let bone = *bones
                    .get(s.bone_id.as_str())
                    .ok_or_else(|| invalid(&s.id))?;
                let mut choices = HashMap::new();
                for c in &s.placeholders {
                    let k = placeholders.len();
                    if placeholders.insert(c.id.clone(), (i, k)).is_some() {
                        return Err(invalid(&c.id));
                    }
                    choices.insert(c.id.clone(), k);
                }
                let setup = s
                    .setup_placeholder_id
                    .as_ref()
                    .map(|id| choices.get(id).copied().ok_or_else(|| invalid(id)))
                    .transpose()?;
                let mut attachments = vec![];
                for (j, m) in s.members.iter().enumerate() {
                    let id = m.target_id();
                    if members.insert(id, (i, j)).is_some() {
                        return Err(invalid(id));
                    }
                    attachments.push(if let Some(shape) = m.control() {
                        let skin = shape
                            .skinning
                            .as_ref()
                            .map(|w| PreparedSkinning::new(id, &shape.vertex_ids, w, &bones))
                            .transpose()?;
                        if skin.is_some() && shape.vertices.len() != shape.vertex_ids.len() {
                            return Err(invalid(id));
                        }
                        let end = match &shape.kind {
                            ControlKind::Clipping {
                                end_slot: Some(end),
                                ..
                            } => Some(*slot_indices.get(end).ok_or_else(|| invalid(end))?),
                            _ => None,
                        };
                        Attachment::Control { skin, end }
                    } else {
                        let index = *mesh_ids.get(id).ok_or_else(|| invalid(id))?;
                        Attachment::Mesh(index)
                    });
                }
                let [r, g, b, a] = s.color;
                let [x, y, z] = s.dark_color.unwrap_or_default();
                colors.push([r, g, b, a, x, y, z]);
                slots.push(SlotBinding {
                    bone,
                    setup,
                    choices,
                    members: attachments,
                });
            }
            let skin =
                SkinLayout::prepare(&rig, &tree, &bones, &slot_indices, &placeholders, &members)?;
            let setup = skin.layers(None, &[])?;

            let lengths = rig.bones.iter().map(|b| b.length).collect();
            Arc::new(Topology {
                bind_worlds: tree.evaluate(tree.setup())?,
                tree,
                lengths,
                slots,
                skin,
                setup,
                colors,
                slot_indices,
            })
        };
        let tree = &topology.tree;
        let slot_indices = &topology.slot_indices;
        let mut steps = vec![];
        for c in &rig.constraints {
            let mut solver = None;
            let mut slider = None;
            let (target, bones) = if matches!(c.kind, ConstraintKind::Function { .. }) {
                let plan = solver::Rotations::bind(&rig, c, &bones, &mut controls)?;
                let driven = c.bones.iter().map(|id| bones[id.as_str()]).collect();
                solver = Some(Box::new(plan));
                (0, driven)
            } else if let ConstraintKind::Slider { source, .. } = &c.kind {
                let m = *motion_ids
                    .get(c.target.as_str())
                    .ok_or_else(|| invalid(&c.target))?;
                let data = &motions[m].channels;
                if !data.attachments.is_empty()
                    || !data.draw_order.keys.is_empty()
                    || !data.source_deforms.is_empty()
                    || !data.deforms.is_empty()
                    || !data.warps.is_empty()
                    || !motions[m].scalar_tracks.is_empty()
                {
                    return Err(unsupported(format!("slider {}: invalid outputs", c.id)));
                }
                let driver = match source {
                    SliderSource::Manual => 0,
                    SliderSource::Bone {
                        bone,
                        from,
                        to,
                        scale,
                        ..
                    } => {
                        if ![from, to, scale].iter().all(|v| v.is_finite()) {
                            return Err(invalid(&c.id));
                        }
                        *bones.get(bone.as_str()).ok_or_else(|| invalid(bone))?
                    }
                };
                let mut touched = vec![];
                for t in &data.scalars {
                    match t.channel {
                        Channel::Bone(_) => {
                            let i = *bones
                                .get(t.target.as_str())
                                .ok_or_else(|| invalid(&t.target))?;
                            if !touched.contains(&i) {
                                touched.push(i);
                            }
                        }
                        Channel::Constraint(key)
                            if !matches!(key, ConstraintChannel::Mix | ConstraintChannel::Time)
                                || !rig.constraints.iter().any(|dest| {
                                    dest.id != c.id
                                        && dest.id == t.target
                                        && matches!(dest.kind, ConstraintKind::Slider { .. })
                                }) =>
                        {
                            return Err(invalid(&t.target))
                        }
                        _ => {}
                    }
                }
                if tree.setup().is_empty() {
                    return Err(invalid(&c.id));
                }
                slider = Some(m);
                (driver, touched)
            } else {
                constraints::bind_constraint(c, tree, &bones, slot_indices)?
            };
            let skins = rig
                .skins
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    rig.skin_constraints
                        .get(&s.id)
                        .is_some_and(|v| v.contains(&c.id))
                        .then_some(i)
                })
                .collect();
            steps.push(Step {
                solver,
                slider,
                target,
                bones,
                skins,
            });
        }
        let terminal = constraints::terminal_path(
            &rig.constraints.iter().zip(&steps).collect::<Vec<_>>(),
            tree,
            |(c, s)| (&c.kind, s.target, &s.bones),
        );
        let controls = controls::ControlPlan::prepare(
            controls,
            &meshes,
            &motions,
            &rig.bones,
            prior
                .filter(|p| p.namespace() == namespace)
                .and_then(|p| p.0.controls.as_deref()),
        )?;
        let mut mask_sources = HashSet::new();
        for id in meshes.iter().flat_map(|m| &m.mesh.masks).chain(
            controls
                .iter()
                .flat_map(|c| c.input.offscreens.iter().flat_map(|g| &g.masks)),
        ) {
            mask_sources.insert(*mesh_ids.get(id.as_str()).ok_or_else(|| invalid(id))?);
        }
        let compatible = previous_topology.map(Arc::as_ref).filter(|p| {
            p.textures == textures
                && p.groups == groups
                && p.mask_sources == mask_sources
                && p.meshes.len() == meshes.len()
                && p.meshes.iter().zip(&mut meshes).all(|(g, m)| {
                    if g.base != m.mesh.base_positions
                        || g.deform.is_some()
                            != motions
                                .iter()
                                .any(|v| v.channels.deforms.contains_key(&m.mesh.id))
                    {
                        return false;
                    }
                    let base = std::mem::take(&mut m.mesh.base_positions);
                    let same = *g.data == *m;
                    m.mesh.base_positions = base;
                    same
                })
        });
        let reusable = compatible.filter(|p| match (&p.controls, &controls) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.dynamic_order == b.dynamic_order
                    && a.input
                        .parts
                        .iter()
                        .map(|v| &v.id)
                        .eq(b.input.parts.iter().map(|v| &v.id))
                    && a.input.parameters.iter().map(|v| &v.id).eq(b
                        .input
                        .parameters
                        .iter()
                        .map(|v| &v.id))
            }
            _ => false,
        });
        let mut geometry = vec![];
        let texture = |id: &str| assets.get(id).copied().ok_or_else(|| invalid(id));
        if compatible.is_none() {
            let mut owners = vec![None; meshes.len()];
            for (index, slot) in topology.slots.iter().enumerate() {
                for member in &slot.members {
                    if let Attachment::Mesh(mesh) = member {
                        owners[*mesh] = Some(index);
                    }
                }
            }
            for (mut data, slot) in meshes.into_iter().zip(owners) {
                let m = &data.mesh;
                let n = m.vertex_ids.len();
                if m.base_positions.len() != n {
                    return Err(invalid(&m.id));
                }
                crate::geometry::validate_render_mesh(&m.base_positions, &m.uvs, &data.indices)
                    .into_result()?;

                let mut images = vec![];
                if let Some(sequence) = &m.sequence {
                    for image in &sequence.frames {
                        if image.uvs.len() != n
                            || image.positions.as_ref().is_some_and(|v| v.len() != n)
                        {
                            return Err(invalid(&m.id));
                        }
                        images.push(texture(&image.asset)?);
                    }
                }
                if images.is_empty() {
                    images.push(texture(m.texture_asset_id.as_str())?)
                }
                let parent = match &m.parent_id {
                    Some(SpaceParentId::Bone(id)) => {
                        Some(*bones.get(id.as_str()).ok_or_else(|| invalid(id))?)
                    }
                    Some(SpaceParentId::Transform(id)) => {
                        if controls.is_none() {
                            return Err(invalid(id));
                        }
                        None
                    }
                    None => None,
                };
                let skin = m
                    .skinning
                    .as_ref()
                    .map(|w| PreparedSkinning::new(&m.id, &m.vertex_ids, w, &bones))
                    .transpose()?;
                let deform = motions
                    .iter()
                    .any(|v| v.channels.deforms.contains_key(&m.id))
                    .then(|| BoundDeform::bind(m));
                let sequence = m.sequence.is_some();
                let appearance = m.appearance;
                let base = std::mem::take(&mut data.mesh.base_positions);
                geometry.push(Geometry {
                    dependency: mask_sources.contains(&geometry.len()),
                    sequence,
                    appearance,
                    base,
                    data: Box::new(data),
                    slot,
                    images,
                    parent,
                    skin: skin.map(Box::new),
                    deform: deform.map(Box::new),
                });
            }
        }
        let geometry =
            compatible.map_or_else(|| Arc::<[Geometry]>::from(geometry), |p| p.meshes.clone());
        let mut referenced = HashSet::new();
        for (i, group) in groups.iter().enumerate() {
            for item in group {
                let valid = match item.member {
                    Member::Slot(j) => j < topology.slots.len() && referenced.insert((0, j)),
                    Member::Mesh(j) => {
                        j < geometry.len()
                            && geometry[j].slot.is_none()
                            && referenced.insert((1, j))
                    }
                    Member::Group(j) => j > i && j < groups.len() && referenced.insert((2, j)),
                };
                if !valid {
                    return Err(invalid("Invalid drawing group reference"));
                }
            }
        }
        if groups.is_empty()
            || referenced.len()
                != groups.len() - 1
                    + topology.slots.len()
                    + geometry.iter().filter(|g| g.slot.is_none()).count()
        {
            return Err(invalid("Incomplete drawing groups"));
        }
        let rest = MotionInput {
            id: String::new(),
            mode: MixMode::Override,
            name: String::new(),
            duration: 0.,
            fps: 60.,
            looping: false,
            fade_in: None,
            fade_out: None,
            scalar_tracks: vec![],
            restricted: false,
            events: vec![],
            channels: Default::default(),
        };
        let physics = controls.as_ref().is_some_and(|c| {
            c.input.physics.is_some()
                || !c.input.pose.is_empty()
                || !c.input.expression_curves.is_empty()
                || c.has_linked_expressions()
        }) || rig
            .constraints
            .iter()
            .any(|c| matches!(c.kind, ConstraintKind::Physics(_)));
        let mut program = Program {
            mask_sources,
            controls,
            physics,
            sliders: steps.iter().any(|s| s.slider.is_some()),
            namespace,
            registrations,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            rig,
            topology,
            steps,
            terminal,
            groups,
            meshes: geometry,
            textures,
            motions: vec![],
            rest: MotionPlan::empty(rest),
        };
        let binding = ScalarTargets::new(Some(&program.rig));
        let mut budget = 256usize << 20;
        let previous: HashMap<_, _> = reusable
            .into_iter()
            .flat_map(|p| p.motions.iter())
            .map(|m| (m.id(), m))
            .collect();
        let mut plans = Vec::with_capacity(motions.len());
        for m in motions {
            if let Some(&old) = previous.get(m.id.as_str()).filter(|plan| plan.input == m) {
                budget = budget
                    .checked_sub(old.cost)
                    .ok_or_else(|| invalid("Model layout exceeds 256 MiB"))?;
                plans.push(old.clone());
            } else {
                plans.push(Arc::new(program.bind(
                    m,
                    &binding,
                    &program.topology.slot_indices,
                    &mut budget,
                )?));
            }
        }
        program.rest = program.bind(
            program.rest.input.clone(),
            &binding,
            &program.topology.slot_indices,
            &mut budget,
        )?;
        program.motions = plans;
        Ok(CompiledModel(Arc::new(program)))
    }
}

impl MotionPlan {
    fn empty(input: MotionInput) -> Self {
        Self {
            cost: 0,
            input,
            curves: vec![],
            animated_colors: false,
            tracks: vec![],
            discrete: vec![],
            sequences: Default::default(),
            mesh_deforms: Default::default(),
            controls: Default::default(),
        }
    }
}
fn sorted<K>(keys: &[K], time: impl Fn(&K) -> f32) -> bool {
    keys.iter().all(|k| time(k).is_finite()) && keys.is_sorted_by(|a, b| time(a) <= time(b))
}
impl Program {
    fn bind(
        &self,
        m: MotionInput,
        targets: &ScalarTargets,
        slots: &HashMap<String, usize>,
        budget: &mut usize,
    ) -> Result<MotionPlan, Status> {
        let initial_budget = *budget;
        if !m.duration.is_finite()
            || m.duration < 0.
            || !m.fps.is_finite()
            || m.fps <= 0.
            || !sorted(&m.events, |e| e.time)
        {
            return Err(invalid(&m.id));
        }
        let channels = &m.channels;

        for (id, t) in &channels.physics_resets {
            if !self
                .rig
                .constraints
                .iter()
                .any(|c| c.id == *id && matches!(c.kind, ConstraintKind::Physics(_)))
                || !sorted(&t.keys, |k| k.time)
            {
                return Err(invalid(id));
            }
        }
        let mut tracks = Vec::with_capacity(channels.scalars.len());
        for t in &channels.scalars {
            let mut start = t.curve.initial;
            if !start.time.is_finite() || !start.value.is_finite() {
                return Err(invalid(&t.id));
            }
            let mut segments = Vec::with_capacity(t.curve.segments.len());
            for seg in t.curve.segments.iter() {
                if !seg.end.time.is_finite()
                    || !seg.end.value.is_finite()
                    || seg.end.time < start.time
                {
                    return Err(invalid(&t.id));
                }
                let interior: Vec<_> = seg.samples(start).collect();
                if interior
                    .iter()
                    .any(|p| !p.time.is_finite() || !p.value.is_finite())
                {
                    return Err(invalid(&t.id));
                }
                *budget = budget
                    .checked_sub(48 + interior.len() * 8)
                    .ok_or_else(|| invalid("Curve budget exceeded"))?;
                segments.push(curve::Segment {
                    end: seg.end,
                    stepped: seg.stepped,
                    interior,
                });
                start = seg.end;
            }
            tracks.push(Track {
                target: targets.resolve(t.channel, &t.target)?,
                channel: t.channel,
                initial: t.curve.initial,
                segments,
            });
        }
        let mut plan = MotionPlan::empty(m);
        if let Some(c) = &self.controls {
            plan.curves = c.bind(&plan.input)?;
        }
        plan.animated_colors = tracks
            .iter()
            .any(|t| !matches!(t.channel, Channel::Bone(_) | Channel::Constraint(_)));
        plan.tracks = tracks;
        let data = &plan.input.channels;
        let mut times = vec![0.];
        if !sorted(&data.draw_order.keys, |k| k.time) {
            return Err(invalid("Draw order keys"));
        }
        times.extend(data.draw_order.keys.iter().map(|k| k.time));
        for a in &data.attachments {
            let slot = *slots.get(&a.slot).ok_or_else(|| invalid(&a.slot))?;
            if !sorted(&a.keys, |k| k.time)
                || a.keys.iter().any(|k| {
                    k.placeholder_id
                        .as_ref()
                        .is_some_and(|id| !self.topology.slots[slot].choices.contains_key(id))
                })
            {
                return Err(invalid(&a.slot));
            }
            times.extend(a.keys.iter().map(|k| k.time));
        }
        times.retain(|t| *t >= 0. && *t <= plan.input.duration);
        times.sort_unstable_by(f32::total_cmp);
        times.dedup();
        let count = times.len().saturating_mul(
            (self.topology.slots.len() + self.meshes.len() + self.topology.tree.setup().len())
                .max(1),
        );
        if count > 2_000_000 {
            return Err(invalid("Discrete layout exceeds 2000000 members"));
        }
        *budget = budget
            .checked_sub(count * 64)
            .ok_or_else(|| invalid("Model layout exceeds 256 MiB"))?;
        for time in times {
            let mut written = vec![];
            let mut choices: Vec<_> = self.topology.slots.iter().map(|s| s.setup).collect();
            for track in &data.attachments {
                if let Some(key) = track.key_at(time) {
                    let index = slots[&track.slot];
                    written.push(index);
                    choices[index] = key
                        .placeholder_id
                        .as_ref()
                        .map(|id| self.topology.slots[index].choices[id]);
                }
            }
            let order = curve::at(&data.draw_order.keys, time, |k| k.time)
                .map(|i| &data.draw_order.keys[i]);
            let orders = self
                .groups
                .iter()
                .flatten()
                .map(|item| {
                    let value = match item.member {
                        Member::Slot(i) => order
                            .and_then(|o| o.values.get(&self.rig.slots[i].id))
                            .copied()
                            .unwrap_or(self.rig.slots[i].draw_order),
                        Member::Mesh(i) => order
                            .and_then(|o| o.mesh_values.get(&self.meshes[i].data.mesh.id))
                            .copied()
                            .unwrap_or(self.meshes[i].data.order),
                        Member::Group(_) => item.order,
                    };
                    (value, item.tie)
                })
                .collect();
            let mut d = Discrete {
                time,
                written,
                order_written: order.is_some(),
                choices,
                orders,
                layout: Layout::default(),
            };
            d.layout = self.layout(&d, &self.topology.setup, &[])?;
            plan.discrete.push(d);
        }
        let mut sources = HashSet::new();
        for (i, g) in self.meshes.iter().enumerate() {
            let mesh = &g.data.mesh;
            let source = g
                .slot
                .and_then(|s| {
                    self.rig.slots[s]
                        .members
                        .iter()
                        .find(|m| m.target_id() == mesh.id)
                })
                .map_or(mesh.id.as_str(), |m| m.deform_source());
            if let Some(track) = data.sequences.get(source) {
                if !sorted(&track.keys, |k| k.time) {
                    return Err(invalid(source));
                }
                plan.sequences.insert(i, track.keys.clone());
            }
            let mut deforms = Deforms::default();
            if let Some(track) = data.source_deforms.get(source) {
                sources.insert(source);
                let n = mesh
                    .skinning
                    .as_ref()
                    .map_or(mesh.vertex_ids.len(), |s| s.influence_count());
                validate_source(source, &track.keys, n)?;
                deforms.source = Some((n, track.keys.clone()));
            }
            if let Some(track) = data.deforms.get(&mesh.id) {
                let bound = g.deform.as_ref().ok_or_else(|| invalid(&mesh.id))?;
                if !sorted(&track.keys, |k| k.time) {
                    return Err(invalid(&mesh.id));
                }
                bound.validate(&track.keys)?;
                deforms.native = Some(track.keys.clone());
            }
            if deforms.native.is_some() || deforms.source.is_some() {
                plan.mesh_deforms.insert(i, deforms);
            }
        }
        for (i, s) in self.rig.slots.iter().enumerate() {
            for (j, member) in s.members.iter().enumerate() {
                if let Some(shape) = member.control() {
                    if let Some(track) = data.source_deforms.get(member.target_id()) {
                        sources.insert(member.target_id());
                        validate_source(
                            member.target_id(),
                            &track.keys,
                            shape.deform_point_count(),
                        )?;
                        plan.controls.insert((i, j), track.keys.clone());
                    }
                }
            }
        }
        if sources.len() != data.source_deforms.len()
            || data
                .deforms
                .keys()
                .any(|id| !self.meshes.iter().any(|g| g.data.mesh.id == *id))
        {
            return Err(invalid("Unresolved deform source"));
        }
        plan.cost = initial_budget - *budget;
        Ok(plan)
    }

    pub(super) fn layout(
        &self,
        d: &Discrete,
        skins: &[usize],
        overrides: &[(usize, Option<usize>)],
    ) -> Result<Layout, Status> {
        let mut choices = d.choices.clone();
        for &(slot, key) in overrides {
            choices[slot] = key;
        }
        let mut layout = Layout::default();
        layout.selected = self
            .topology
            .slots
            .iter()
            .zip(choices)
            .map(|(slot, key)| self.topology.skin.resolve(slot.bone, key, skins))
            .collect();
        if self.controls.as_ref().is_some_and(|c| c.dynamic_order) {
            layout.priorities.clone_from(&d.orders);
        }
        self.rank(&mut layout, &d.orders, &[], &[]);
        layout.prepare_fixed(self);
        Ok(layout)
    }
    pub(super) fn rank(
        &self,
        layout: &mut Layout,
        priorities: &[(i32, usize)],
        dynamic: &[Option<i32>],
        group_order: &[Option<i32>],
    ) {
        let mut order = priorities.iter();
        let groups: Vec<_> = self
            .groups
            .iter()
            .map(|g| {
                let mut ranked: Vec<_> = g
                    .iter()
                    .map(|item| {
                        let &(mut value, mut tie) = order.next().unwrap();
                        if let Member::Group(i) = item.member {
                            if let Some(Some(v)) = group_order.get(i) {
                                value = *v;
                            }
                        }
                        if let Member::Mesh(i) = item.member {
                            if let Some(Some(sampled)) = dynamic.get(i) {
                                value = *sampled;
                            }
                        }
                        if let Member::Slot(i) = item.member {
                            if let Some(choice) = layout.selected[i] {
                                if let Some((_, t)) =
                                    item.alternatives.iter().find(|(k, _)| *k == choice)
                                {
                                    tie = *t;
                                }
                            }
                        }
                        ((value, tie), item.member)
                    })
                    .collect();
                ranked.sort_unstable_by_key(|row| row.0);
                ranked
            })
            .collect();
        let mut pending = vec![Member::Group(0)];
        let mut clipping = None;
        while let Some(member) = pending.pop() {
            let mut draw = |index: usize| {
                if self.meshes[index].data.mesh.enabled || self.meshes[index].dependency {
                    layout.meshes.push(index);
                }
            };
            match member {
                Member::Group(i) => pending.extend(groups[i].iter().rev().map(|row| row.1)),
                Member::Mesh(i) => draw(i),
                Member::Slot(i) => {
                    let selected = layout.selected[i];
                    if let Some(Attachment::Mesh(index)) =
                        selected.map(|k| &self.topology.slots[i].members[k])
                    {
                        draw(*index);
                    }
                    if let Some((slot, Some(end), start)) = clipping {
                        if end == i {
                            layout.clips.push((slot, start..layout.meshes.len()));
                            clipping = None;
                        }
                    }
                    if let Some(k) = selected.filter(|_| clipping.is_none()) {
                        if let Attachment::Control { end, .. } = self.topology.slots[i].members[k] {
                            if self.rig.slots[i].members[k]
                                .control()
                                .is_some_and(|c| matches!(c.kind, ControlKind::Clipping { .. }))
                            {
                                clipping = Some((i, end, layout.meshes.len()));
                            }
                        }
                    }
                }
            }
        }
        if let Some((slot, _, start)) = clipping {
            layout.clips.push((slot, start..layout.meshes.len()));
        }
    }
}
fn validate_source(id: &str, keys: &[DeformKey], n: usize) -> Result<(), Status> {
    if !sorted(keys, |k| k.time)
        || keys.iter().any(|k| {
            k.offset.saturating_add(k.values.len()) > 2 * n
                || k.values.iter().any(|v| !v.is_finite())
        })
    {
        return Err(invalid(id));
    }
    Ok(())
}
