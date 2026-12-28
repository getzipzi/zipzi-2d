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
        self.prepare_with_bindings(prior, None, None)
    }

    pub fn prepare_with_bindings(
        self,
        prior: Option<&CompiledModel>,
        prepared: Option<&PreparedSkeleton>,
        geometry_targets: Option<&GeometryTargets>,
    ) -> Result<CompiledModel, Status> {
        let Self {
            metadata,
            mut controls,
            namespace,
            rig,
            mut meshes,
            textures,
            groups,
            motions,
            registrations,
        } = self;
        if let Some(canvas) = metadata.canvas {
            if [canvas.width, canvas.height, canvas.pixels_per_unit]
                .into_iter()
                .any(|n| !n.is_finite() || n <= 0.)
                || !canvas.origin.x.is_finite()
                || !canvas.origin.y.is_finite()
            {
                return Err(invalid("Invalid source canvas"));
            }
        }
        ids(metadata
            .expression_registrations
            .iter()
            .map(|r| r.id.as_str()))?;
        for registration in &metadata.expression_registrations {
            if registration.asset >= controls.expressions.len() {
                return Err(invalid(format!(
                    "Expression registration {} -> missing asset {}",
                    registration.id, registration.asset
                )));
            }
        }
        ids(metadata.groups.iter().map(|(id, _)| id.as_str()))?;
        ids(metadata.hit_areas.iter().flatten().map(|a| a.id.as_str()))?;
        let assets = ids(textures.iter().map(String::as_str))?;
        let motion_ids = ids(motions.iter().map(|m| m.id.as_str()))?;
        ids(registrations.iter().map(|r| r.1.id.as_str()))?;
        for (_, r) in &registrations {
            if !motion_ids.contains_key(r.clip_id.as_str()) {
                return Err(invalid(&r.clip_id));
            }
        }
        let mesh_ids = ids(meshes.iter().map(|m| m.mesh.id.as_str()))?;
        let hit_targets: Vec<_> = metadata
            .hit_areas
            .iter()
            .flatten()
            .map(|a| {
                a.target
                    .object_id()
                    .and_then(|id| mesh_ids.get(id).copied())
            })
            .collect();
        let hit_meshes = hit_targets.iter().flatten().copied().collect();
        let previous_topology = prior.map(|m| &m.0).filter(|p| {
            p.namespace == namespace
                && p.rig == rig
                && p.topology
                    .tree
                    .geometry()
                    .matches_warps(&controls.transforms)
                && p.meshes
                    .iter()
                    .map(|g| &g.data.mesh.id)
                    .eq(meshes.iter().map(|m| &m.mesh.id))
        });
        let prepared = prepared.filter(|p| p.accepts(&rig, &meshes, &controls.transforms));
        let topology = if let Some(previous) = previous_topology {
            previous.topology.clone()
        } else if let Some(binding) = prepared {
            binding.topology.clone()
        } else {
            Arc::new(Topology::build(
                &rig,
                BoneTree::from_geometry(
                    &rig.bones,
                    GeometryOrder::from_model(rig.bones.iter(), controls.transforms.iter())?,
                )?,
                meshes.len(),
                |id| mesh_ids.get(id).copied(),
            )?)
        };
        let tree = &topology.tree;
        let bones = tree.indices();
        let mut steps = Vec::with_capacity(rig.constraints.len());
        for (c, base) in rig.constraints.iter().zip(topology.constraints.iter()) {
            let mut binding = base.clone();
            let mut solver = None;
            let mut slider = None;
            if matches!(c.kind, ConstraintKind::Function { .. }) {
                solver = Some(Box::new(solver::Rotations::bind(c, bones, &mut controls)?));
            } else if let ConstraintKind::Slider { .. } = &c.kind {
                let m = *motion_ids
                    .get(c.target.as_str())
                    .ok_or_else(|| invalid(&c.target))?;
                let data = &motions[m].channels;
                if !data.attachments.is_empty()
                    || !data.draw_order.keys.is_empty()
                    || !data.source_deforms.is_empty()
                    || !data.deforms.is_empty()
                    || !data.warps.is_empty()
                {
                    return Err(unsupported(format!("slider {}: invalid outputs", c.id)));
                }
                let mut touched = vec![];
                for t in &data.scalars {
                    match t.channel {
                        Channel::Bone(_) => {
                            let i = tree
                                .geometry()
                                .require_slider_output(&c.id, &c.target, &t.id, &t.target)?;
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
                            return Err(invalid(&t.target));
                        }
                        _ => {}
                    }
                }
                if tree.setup().is_empty() {
                    return Err(invalid(&c.id));
                }
                if let Some(script) = controls.functions.get(&c.target) {
                    use zipzi_contract::function::{playback::Statement, PropertyKey};
                    for s in &script.statements {
                        if let Statement::Sample { id, track, .. } = s {
                            if !matches!(
                                track.as_ref(),
                                zipzi_contract::function::playback::Track::Sequence { .. }
                            ) {
                                return Err(unsupported(format!("slider {} output {}", c.id, id)));
                            }
                        }
                        if let Statement::Write { id, target, .. } = s {
                            match target {
                                PropertyKey::Bone { bone, .. } => {
                                    let i = tree
                                        .geometry()
                                        .require_slider_output(&c.id, &c.target, id, bone)?;
                                    if !touched.contains(&i) {
                                        touched.push(i);
                                    }
                                }
                                PropertyKey::Parameter { .. } | PropertyKey::SlotColor { .. } => {}
                                PropertyKey::Constraint {
                                    constraint,
                                    channel: ConstraintChannel::Mix | ConstraintChannel::Time,
                                } if constraint != &c.id
                                    && rig.constraints.iter().any(|dest| {
                                        dest.id == *constraint
                                            && matches!(dest.kind, ConstraintKind::Slider { .. })
                                    }) => {}
                                _ => {
                                    return Err(unsupported(format!(
                                        "slider {} output {:?}",
                                        c.id, target
                                    )))
                                }
                            }
                        }
                    }
                }
                let requested = controls.functions.get(&c.target).map(|script| {
                    crate::function::demand(script, |k| {
                        !matches!(k, zipzi_contract::function::PropertyKey::Parameter { .. })
                    })
                });
                slider = Some((m, requested));
                binding.bones = touched.into();
            }
            steps.push(Step {
                solver,
                slider,
                binding,
            });
        }
        let terminal = constraints::terminal_path(
            &rig.constraints.iter().zip(&steps).collect::<Vec<_>>(),
            tree,
            |(c, s)| (&c.kind, s.binding.target, &s.binding.bones),
        );
        let owned;
        let targets = if motions.iter().any(|m| GeometryTargets::needed(&m.channels))
            || controls.needs_geometry()
        {
            if let Some(t) = geometry_targets.filter(|t| t.matches(&meshes, &rig)) {
                Some(t)
            } else {
                owned = GeometryTargets::new(Some(&rig), meshes.iter().map(|g| &g.mesh));
                Some(&owned)
            }
        } else {
            None
        };
        let controls = controls::ControlPlan::prepare(
            controls,
            &meshes,
            &motions,
            &topology,
            &rig,
            steps.iter().flat_map(|s| s.binding.bones.iter().copied()),
            &groups,
            targets,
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
                    if g.base != m.mesh.base_positions {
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
            for (i, mut data) in meshes.into_iter().enumerate() {
                let slot = topology.mesh_members[i].map(|(s, _)| s);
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
                PreparedSkinning::validate_parent(m)?;
                if let Some(s) = &m.skinning {
                    tree.geometry().validate_skinning(&m.id, s)?;
                }
                let parent = match &m.parent_id {
                    Some(SpaceParentId::Bone(id)) => {
                        Some(*bones.get(id.as_str()).ok_or_else(|| invalid(id))?)
                    }
                    Some(SpaceParentId::Warp(id)) => {
                        if controls.is_none() {
                            return Err(invalid(id));
                        }
                        None
                    }
                    None => None,
                };
                let skin = match (&m.skinning, prepared.and_then(|p| p.skin_for(i, m))) {
                    (_, Some(plan)) => Some(plan),
                    (Some(w), None) => Some(Arc::new(PreparedSkinning::new(
                        &m.id,
                        &m.vertex_ids,
                        w,
                        bones,
                    )?)),
                    (None, None) => None,
                };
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
                    skin,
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
            bone_fades: Default::default(),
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
            hit_targets,
            hit_meshes,
            metadata,
            namespace_key: catalog::namespace_key(&namespace),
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
                plans.push(Arc::new(program.bind(m, prepared, targets, &mut budget)?));
            }
        }
        program.rest = program.bind(program.rest.input.clone(), None, None, &mut budget)?;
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
            tracks: ScalarPlan::default(),
            discrete: vec![],
            sequences: Default::default(),
            mesh_deforms: Default::default(),
            controls: Default::default(),
        }
    }
}
pub(super) fn sorted<K>(keys: &[K], time: impl Fn(&K) -> f32) -> bool {
    keys.iter().all(|k| time(k).is_finite()) && keys.is_sorted_by(|a, b| time(a) <= time(b))
}
impl Program {
    fn bind(
        &self,
        m: MotionInput,
        prepared: Option<&PreparedSkeleton>,
        targets: Option<&GeometryTargets>,
        budget: &mut usize,
    ) -> Result<MotionPlan, Status> {
        let slots = &self.topology.slot_indices;
        let initial_budget = *budget;
        if !m.duration.is_finite()
            || m.duration < 0.
            || !m.fps.is_finite()
            || m.fps <= 0.
            || !sorted(&m.events, |e| e.time)
        {
            return Err(invalid(&m.id));
        }
        for (&bone, channels) in &m.bone_fades {
            if bone >= self.rig.bones.len()
                || channels
                    .values()
                    .flatten()
                    .flatten()
                    .any(|f| !f.is_finite() || *f < 0.)
            {
                return Err(invalid(&m.id));
            }
        }
        let channels = &m.channels;
        for bytes in m
            .scalar_tracks
            .iter()
            .map(|t| crate::motion::CompiledCurve::storage_bytes(&t.segments))
            .chain(
                channels
                    .source_deforms
                    .values()
                    .map(|t| BoundSource::storage_bytes(&t.keys)),
            )
        {
            *budget = budget
                .checked_sub(bytes)
                .ok_or_else(|| invalid("Curve budget exceeded"))?;
        }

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
        let tracks = if let Some(binding) = prepared {
            binding.bind_scalars(&m.id, channels, m.fps, budget)?
        } else {
            ScalarPlan::compile(&self.topology, channels, m.fps, budget, None)?
        };
        let mut plan = MotionPlan::empty(m);
        if let Some(c) = &self.controls {
            plan.curves = c.bind(&plan.input)?;
        }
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
        let mut slot_orders = vec![];
        let mut mesh_priorities = vec![];
        for time in times {
            let mut written = vec![];
            let mut choices = vec![];
            self.topology.setup_choices(&mut choices);
            let order = sample_discrete(
                data,
                time,
                |_| true,
                |track, key| {
                    let (index, choice) = self
                        .topology
                        .attachment(&track.slot, key.placeholder_id.as_deref())
                        .expect("validated attachment");
                    written.push(index);
                    choices[index] = choice;
                },
            );
            if let Some(key) = order {
                self.topology
                    .slot_orders(&self.rig, [&key.values], &mut slot_orders)?;
                mesh_orders(
                    self.meshes.len(),
                    |id| {
                        let i = targets?.mesh_index(id)?;
                        self.meshes[i].slot.is_none().then_some(i)
                    },
                    [&key.mesh_values],
                    &mut mesh_priorities,
                )?;
            }
            let orders = self
                .groups
                .iter()
                .flatten()
                .map(|item| match item.member {
                    Member::Slot(i) => {
                        if order.is_some_and(|k| k.values.contains_key(&self.rig.slots[i].id)) {
                            DrawPriority::Authored(slot_orders[i])
                        } else {
                            DrawPriority::Setup(self.rig.slots[i].draw_order)
                        }
                    }
                    Member::Mesh(i) => DrawPriority::mesh(
                        mesh_priorities.get(i).copied().flatten(),
                        self.meshes[i].data.order,
                    ),
                    Member::Group(_) => DrawPriority::Setup(item.order),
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
            d.layout = self.layout(&d, &self.topology.setup, &[], Some(&plan.tracks))?;
            plan.discrete.push(d);
        }
        if let Some(targets) = targets.filter(|_| GeometryTargets::needed(data)) {
            targets.attach(&mut plan, &self.meshes)?;
        }
        plan.cost = initial_budget - *budget;
        Ok(plan)
    }

    pub(super) fn layout(
        &self,
        d: &Discrete,
        skins: &[usize],
        overrides: &[(usize, Option<usize>)],
        tracks: Option<&ScalarPlan>,
    ) -> Result<Layout, Status> {
        let selected = if !overrides.is_empty()
            && skins == self.topology.setup
            && d.layout.selected.len() == d.choices.len()
        {
            // A manual write on a precomputed interval only changes the
            // overridden slots. Mixed layers do not have a cached selection.
            let mut selected = d.layout.selected.clone();
            for &(i, key) in overrides {
                selected[i] = self
                    .topology
                    .skin
                    .resolve(self.topology.slots[i].bone, key, skins);
            }
            selected
        } else {
            let mut choices = d.choices.clone();
            self.topology
                .select(&mut choices, skins, overrides.iter().copied().map(Ok), None)?;
            choices
        };
        let mut layout = Layout {
            selected,
            ..Default::default()
        };
        if self.controls.as_ref().is_some_and(|c| c.dynamic_order) {
            layout.priorities.clone_from(&d.orders);
        }
        self.rank(&mut layout, &d.orders, &[], &[]);
        if let Some(tracks) = tracks.filter(|_| self.controls.is_none() && !self.sliders) {
            layout.prepare_fixed(self, tracks);
        }
        Ok(layout)
    }
    pub(super) fn rank(
        &self,
        layout: &mut Layout,
        priorities: &[DrawPriority],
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
                        let animated = match item.member {
                            Member::Group(i) => group_order.get(i).copied().flatten(),
                            Member::Mesh(i) => dynamic.get(i).copied().flatten(),
                            Member::Slot(_) => None,
                        };
                        let value = order.next().unwrap().resolve(animated);
                        let mut tie = item.tie;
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
pub(super) fn validate_source(id: &str, keys: &[DeformKey], n: usize) -> Result<(), Status> {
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
