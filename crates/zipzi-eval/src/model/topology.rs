//! Motion-independent skeleton binding for full frames and compact playback.
use super::*;

impl Attachment {
    pub fn skinning(&self) -> Option<&PreparedSkinning> {
        match self {
            Self::Control { skin, .. } => skin.as_ref(),
            Self::Mesh(_) => None,
        }
    }
}

fn slot_color(s: &Slot) -> Result<[f32; 7], Status> {
    let [r, g, b, a] = s.color;
    let [x, y, z] = s.dark_color.unwrap_or_default();
    let colors = [r, g, b, a, x, y, z];
    if !colors.iter().all(|v| (0.0..=1.0).contains(v)) {
        return Err(Status::error(
            "INVALID_RIG",
            format!("Invalid slot color: {}", s.id),
        ));
    }
    Ok(colors)
}

#[cfg(feature = "bench-instrumentation")]
thread_local! {
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Topology {
    pub fn skin_bind(&self) -> &[BoneWorld] {
        if self.skin_bind.is_empty() {
            &self.bind_worlds
        } else {
            &self.skin_bind
        }
    }
    /// Total builds on this thread, including uncached package loads.
    #[cfg(feature = "bench-instrumentation")]
    pub fn build_count() -> usize {
        BUILDS.get()
    }

    pub(super) fn build(
        rig: &Skeleton,
        tree: BoneTree,
        mesh_count: usize,
        mesh_index: impl Fn(&str) -> Option<usize>,
    ) -> Result<Self, Status> {
        #[cfg(feature = "bench-instrumentation")]
        BUILDS.set(BUILDS.get() + 1);
        tree.geometry().validate_rig(rig)?;
        let bones = tree.indices();
        let mut constraint_indices = HashMap::with_capacity(rig.constraints.len());
        for (i, c) in rig.constraints.iter().enumerate() {
            if c.id.is_empty() || constraint_indices.insert(c.id.clone(), i).is_some() {
                return Err(invalid(&c.id));
            }
        }
        let mut slot_indices = HashMap::new();
        for (i, s) in rig.slots.iter().enumerate() {
            if slot_indices.insert(s.id.clone(), i).is_some() {
                return Err(invalid(&s.id));
            }
        }
        let mut placeholders = HashMap::new();
        let mut members = HashMap::new();
        let mut slots = vec![];
        let mut mesh_members = vec![None; mesh_count];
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
                    if shape
                        .skinning
                        .as_ref()
                        .is_some_and(|s| s.reference.is_some())
                    {
                        return Err(invalid(id));
                    }
                    let skin = shape
                        .skinning
                        .as_ref()
                        .map(|w| PreparedSkinning::new(id, &shape.vertex_ids, w, bones))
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
                    let index = mesh_index(id).ok_or_else(|| invalid(id))?;
                    mesh_members[index] = Some((i, j));
                    Attachment::Mesh(index)
                });
            }
            colors.push(slot_color(s)?);
            slots.push(SlotBinding {
                bone,
                setup,
                choices: Arc::new(choices),
                members: attachments.into(),
            });
        }
        let skin = SkinLayout::prepare(rig, &tree, bones, &slot_indices, &placeholders, &members)?;
        let setup = skin.layers(None, &[])?;

        let lengths = rig.bones.iter().map(|b| b.length).collect();
        let constraints = rig
            .constraints
            .iter()
            .map(|c| constraints::Binding::prepare(rig, c, &tree, &slot_indices))
            .collect::<Result<_, _>>()?;
        Ok(Topology {
            constraints,
            skin_bind: {
                let mut out = Vec::new();
                if tree.has_motion_spaces() {
                    tree.skin_worlds(&tree.evaluate(tree.setup())?, tree.setup(), &mut out);
                }
                out
            },
            bind_worlds: tree.evaluate(tree.setup())?,
            tree,
            lengths,
            slots,
            skin: Arc::new(skin),
            setup,
            colors,
            slot_indices: Arc::new(slot_indices),
            constraint_indices: Arc::new(constraint_indices),
            mesh_members: mesh_members.into(),
        })
    }

    pub fn scalar_target(&self, channel: Channel, target: &str) -> Result<usize, Status> {
        match channel {
            Channel::Bone(_) => self.tree.indices().get(target),
            Channel::Constraint(_) => self.constraint_indices.get(target),
            _ => self.slot_indices.get(target),
        }
        .copied()
        .ok_or_else(|| Status::error("INVALID_SKELETAL_CLIP", target))
    }
}

#[derive(Debug)]
struct MeshBinding {
    id: String,
    weighted: Option<WeightedMesh>,
}

#[derive(Debug)]
struct WeightedMesh {
    vertices: Vec<VertexId>,
    source: std::sync::Weak<MeshSkinning>,
    plan: Arc<PreparedSkinning>,
}

/// Frozen authoring inputs and their derived tables. Neither the authoring
/// keys nor the source weak references are retained by a game instance.
#[derive(Clone, Debug)]
pub struct PreparedSkeleton {
    rig: Arc<Skeleton>,
    pub(super) topology: Arc<Topology>,
    meshes: Arc<[MeshBinding]>,
    pub(super) scalars: Arc<scalars::ScalarCache>,
}

impl PreparedSkeleton {
    pub fn new<'a>(
        rig: &'a Skeleton,
        warps: impl ExactSizeIterator<Item = &'a zipzi_contract::model::Transform> + Clone,
        meshes: impl ExactSizeIterator<Item = &'a Mesh>,
    ) -> Result<Self, Status> {
        let tree = BoneTree::prepare_mixed(&rig.bones, warps.clone())?;
        for w in warps {
            if let Some(s) = &w.warp_skinning {
                tree.geometry().validate_skinning(&w.id, &s.binding)?;
            }
        }
        let bones = tree.indices();
        let mut ids = HashMap::with_capacity(meshes.len());
        let mut bindings = Vec::with_capacity(meshes.len());
        for (i, mesh) in meshes.enumerate() {
            if ids.insert(mesh.id.as_str(), i).is_some() {
                return Err(Status::error("INVALID_RIG", &mesh.id));
            }
            PreparedSkinning::validate_parent(mesh)?;
            let weighted = if let Some(w) = &mesh.skinning {
                tree.geometry().validate_skinning(&mesh.id, w)?;
                Some(WeightedMesh {
                    vertices: mesh.vertex_ids.clone(),
                    source: Arc::downgrade(w),
                    plan: Arc::new(PreparedSkinning::new(&mesh.id, &mesh.vertex_ids, w, bones)?),
                })
            } else {
                None
            };
            bindings.push(MeshBinding {
                id: mesh.id.clone(),
                weighted,
            });
        }
        let topology = Topology::build(rig, tree, bindings.len(), |id| ids.get(id).copied())
            .map_err(|e| {
                if e.code == "INVALID_PLAYBACK_MODEL" {
                    Status::error("INVALID_RIG", e.message)
                } else {
                    e
                }
            })?;
        Ok(Self {
            rig: Arc::new(rig.clone()),
            topology: Arc::new(topology),
            meshes: bindings.into(),
            scalars: Default::default(),
        })
    }
    pub fn rig(&self) -> &Skeleton {
        &self.rig
    }
    pub fn topology(&self) -> &Topology {
        &self.topology
    }
    pub fn mesh_skinning(&self, i: usize) -> Option<&PreparedSkinning> {
        self.meshes[i].weighted.as_ref().map(|w| w.plan.as_ref())
    }
    pub fn same_binding(&self, i: usize, binding: &Arc<MeshSkinning>) -> bool {
        self.meshes[i]
            .weighted
            .as_ref()
            .is_some_and(|w| w.source.as_ptr() == Arc::as_ptr(binding))
    }
    pub(super) fn accepts(
        &self,
        rig: &Skeleton,
        meshes: &[MeshInput],
        warps: &[zipzi_contract::model::Transform],
    ) -> bool {
        self.rig.as_ref() == rig
            && self.topology.tree.geometry().matches_warps(warps)
            && self.meshes.len() == meshes.len()
            && self
                .meshes
                .iter()
                .zip(meshes)
                .all(|(key, m)| key.id == m.mesh.id)
    }
    pub(super) fn skin_for(&self, i: usize, mesh: &Mesh) -> Option<Arc<PreparedSkinning>> {
        let w = self.meshes[i].weighted.as_ref()?;
        (self.same_binding(i, mesh.skinning.as_ref()?) && w.vertices == mesh.vertex_ids)
            .then(|| w.plan.clone())
    }
    #[cfg(feature = "bench-instrumentation")]
    pub fn shared_mesh_bindings(&self, model: &CompiledModel) -> usize {
        self.meshes
            .iter()
            .zip(model.0.meshes.iter())
            .filter(|(key, g)| match (&key.weighted, &g.skin) {
                (Some(w), Some(s)) => Arc::ptr_eq(&w.plan, s),
                _ => false,
            })
            .count()
    }
    pub fn shares_topology(&self, model: &CompiledModel) -> bool {
        Arc::ptr_eq(&self.topology, &model.0.topology)
    }
    pub fn with_setup_edits<'a>(
        &self,
        edits: impl IntoIterator<Item = (usize, &'a Bone)>,
    ) -> Result<Self, Status> {
        let mut next = self.clone();
        let topology = Arc::make_mut(&mut next.topology);
        let rig = Arc::make_mut(&mut next.rig);
        for (i, bone) in edits {
            if !bone.valid_setup() {
                return Err(Status::error("INVALID_BONE_SETUP", &bone.id));
            }
            rig.bones[i].setup = bone.setup;
            rig.bones[i].length = bone.length;
            topology.tree.set_setup(i, bone.setup);
            topology.lengths[i] = bone.length;
        }
        topology.bind_worlds = topology.tree.evaluate(topology.tree.setup())?;
        topology.tree.skin_worlds(
            &topology.bind_worlds,
            topology.tree.setup(),
            &mut topology.skin_bind,
        );
        Ok(next)
    }
    pub fn with_slot_setup<'a>(
        &self,
        edits: impl IntoIterator<Item = &'a Slot>,
    ) -> Result<(Self, bool), Status> {
        let mut next = self.clone();
        let topology = Arc::make_mut(&mut next.topology);
        let rig = Arc::make_mut(&mut next.rig);
        let mut changed = false;
        for slot in edits {
            let i = topology.slot_indices[&slot.id];
            let binding = &mut topology.slots[i];
            let setup = slot
                .setup_placeholder_id
                .as_ref()
                .map(|id| {
                    binding
                        .choices
                        .get(id)
                        .copied()
                        .ok_or_else(|| Status::error("INVALID_RIG", id))
                })
                .transpose()?;
            changed |= setup != binding.setup;
            binding.setup = setup;
            topology.colors[i] = slot_color(slot)?;
            let s = &mut rig.slots[i];
            s.color = slot.color;
            s.dark_color = slot.dark_color;
            s.draw_order = slot.draw_order;
            s.setup_placeholder_id
                .clone_from(&slot.setup_placeholder_id);
        }
        Ok((next, changed))
    }
}
