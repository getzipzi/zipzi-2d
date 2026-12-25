//! Resolve sparse animation targets once per geometry layout. Source offsets
//! and sequences fan out to linked meshes. Native offsets stay on the mesh.
use super::*;
use std::sync::{OnceLock, Weak};
use zipzi_contract::function::{PropertyKey, StepTarget, Target, TimelineTarget};

#[derive(Debug)]
struct Native {
    vertices: Vec<VertexId>,
    skin: Option<Weak<MeshSkinning>>,
    plan: Arc<BoundDeform>,
}

#[derive(Debug)]
struct MeshTarget {
    index: usize,
    frames: usize,
    points: usize,
    native: OnceLock<Box<Native>>,
}

impl MeshTarget {
    fn native(&self, mesh: &Mesh) -> Arc<BoundDeform> {
        let cache = self.native.get_or_init(|| {
            Box::new(Native {
                vertices: mesh.vertex_ids.clone(),
                skin: mesh.skinning.as_ref().map(Arc::downgrade),
                plan: Arc::new(BoundDeform::bind(mesh)),
            })
        });
        if cache.vertices == mesh.vertex_ids
            && cache.skin.as_ref().map(Weak::as_ptr) == mesh.skinning.as_ref().map(Arc::as_ptr)
        {
            cache.plan.clone()
        } else {
            // A separately supplied input can have the same IDs and counts
            // but a different vertex or influence order.
            Arc::new(BoundDeform::bind(mesh))
        }
    }
}

fn counts(mesh: &Mesh) -> (usize, usize) {
    (
        mesh.sequence.as_ref().map_or(1, |s| s.frames.len()),
        mesh.skinning
            .as_ref()
            .map_or(mesh.vertex_ids.len(), |s| s.influence_count()),
    )
}

#[derive(Debug, Default)]
pub struct GeometryTargets {
    meshes: HashMap<String, MeshTarget>,
    linked: HashMap<String, Vec<usize>>,
    controls: HashMap<String, (usize, usize, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct GeometryTracks {
    // In the BTreeMap order of the source channels, for authoring reads.
    lengths: Vec<usize>,
    points: Vec<(usize, BoundSource)>,
    native: Vec<Arc<BoundDeform>>,
}

#[derive(Clone, Debug)]
pub enum CallTarget {
    Scalar(usize),
    Sequence(usize),
    Source(usize, BoundSource),
    Native(Arc<BoundDeform>),
}

#[cfg(feature = "bench-instrumentation")]
thread_local! {
    static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl GeometryTargets {
    #[cfg(feature = "bench-instrumentation")]
    pub fn build_count() -> usize {
        BUILDS.get()
    }
    pub fn new<'a>(rig: Option<&Skeleton>, meshes: impl Iterator<Item = &'a Mesh>) -> Self {
        #[cfg(feature = "bench-instrumentation")]
        BUILDS.set(BUILDS.get() + 1);
        let mut table = Self {
            meshes: HashMap::with_capacity(meshes.size_hint().0),
            ..Self::default()
        };
        for (index, mesh) in meshes.enumerate() {
            let (frames, points) = counts(mesh);
            table.meshes.insert(
                mesh.id.clone(),
                MeshTarget {
                    index,
                    frames,
                    points,
                    native: OnceLock::new(),
                },
            );
        }
        if let Some(rig) = rig {
            for (i, slot) in rig.slots.iter().enumerate() {
                for (j, m) in slot.members.iter().enumerate() {
                    if let Some(c) = m.control() {
                        table
                            .controls
                            .insert(m.target_id().into(), (i, j, c.deform_point_count()));
                    } else if let Some(source) = m.timeline_source() {
                        if let Some(mesh) = table.meshes.get(m.target_id()) {
                            table
                                .linked
                                .entry(source.into())
                                .or_default()
                                .push(mesh.index);
                        }
                    }
                }
            }
        }
        for indices in table.linked.values_mut() {
            indices.sort_unstable();
        }
        table
    }

    pub(super) fn matches(&self, meshes: &[MeshInput], rig: &Skeleton) -> bool {
        let mut controls = 0;
        let mut linked = 0;
        self.meshes.len() == meshes.len()
            && meshes.iter().enumerate().all(|(i, g)| {
                let mesh = &g.mesh;
                self.meshes
                    .get(&mesh.id)
                    .is_some_and(|m| m.index == i && (m.frames, m.points) == counts(mesh))
            })
            && rig.slots.iter().enumerate().all(|(i, s)| {
                s.members.iter().enumerate().all(|(j, m)| {
                    if let Some(c) = m.control() {
                        controls += 1;
                        self.controls.get(m.target_id()) == Some(&(i, j, c.deform_point_count()))
                    } else if let Some(source) = m.timeline_source() {
                        linked += 1;
                        self.linked.get(source).is_some_and(|v| {
                            v.binary_search(&self.meshes[m.target_id()].index).is_ok()
                        })
                    } else {
                        true
                    }
                })
            })
            && controls == self.controls.len()
            && linked == self.linked.values().map(Vec::len).sum::<usize>()
    }

    pub(super) fn mesh_index(&self, id: &str) -> Option<usize> {
        self.meshes.get(id).map(|m| m.index)
    }
    fn mesh(&self, id: &str) -> Result<&MeshTarget, Status> {
        self.meshes
            .get(id)
            .ok_or_else(|| Status::error("MISSING_DEFORM_TARGET", id))
    }
    fn points(&self, id: &str) -> Result<usize, Status> {
        match self.controls.get(id) {
            Some(&(_, _, n)) => Ok(n),
            None => Ok(self.mesh(id)?.points),
        }
    }
    pub(super) fn drawables(&self, id: &str) -> Result<impl Iterator<Item = usize> + '_, Status> {
        Ok(std::iter::once(self.mesh(id)?.index)
            .chain(self.linked.get(id).into_iter().flatten().copied()))
    }

    pub(super) fn bind_call(
        &self,
        track: &zipzi_contract::function::playback::Track,
        geometry: &[MeshInput],
    ) -> Result<calls::Bound, Status> {
        use calls::{Bound, Offset};
        use zipzi_contract::function::playback::Track;
        match track {
            Track::Source {
                attachment: id,
                keys,
            } => {
                let n = self.points(id)?;
                prepare::validate_source(id, keys, n)?;
                let targets = if let Some(&(slot, member, _)) = self.controls.get(id) {
                    vec![Offset::Control(slot, member)]
                } else {
                    self.drawables(id)?
                        .map(|i| {
                            if counts(&geometry[i].mesh).1 != n {
                                return Err(invalid(id));
                            }
                            Ok(Offset::Source(i))
                        })
                        .collect::<Result<_, _>>()?
                };
                Ok(Bound::Source(n, targets, BoundSource::bind(keys)?))
            }
            Track::Native { mesh: id, keys } => {
                let mesh = self.mesh(id)?;
                let binding = mesh.native(&geometry[mesh.index].mesh);
                if !prepare::sorted(keys, |k| k.time) {
                    return Err(invalid(id));
                }
                binding.validate(keys)?;
                Ok(Bound::Native(mesh.index, binding))
            }
            _ => unreachable!(),
        }
    }

    pub fn needed(data: &SkeletalChannels) -> bool {
        !data.deforms.is_empty()
            || !data.source_deforms.is_empty()
            || !data.sequences.is_empty()
            || data
                .draw_order
                .keys
                .iter()
                .any(|k| !k.mesh_values.is_empty())
    }

    pub fn bind<'a>(
        &self,
        data: &SkeletalChannels,
        mesh: impl Fn(usize) -> &'a Mesh,
    ) -> Result<GeometryTracks, Status> {
        let mut tracks = GeometryTracks::default();
        for (id, t) in &data.sequences {
            if !prepare::sorted(&t.keys, |k| k.time) {
                return Err(invalid(id));
            }
            tracks.lengths.push(self.mesh(id)?.frames);
        }
        for (id, t) in &data.source_deforms {
            let n = self.points(id)?;
            prepare::validate_source(id, &t.keys, n)?;
            tracks.points.push((n, BoundSource::bind(&t.keys)?));
        }
        for (id, t) in &data.deforms {
            let target = self.mesh(id)?;
            let binding = target.native(mesh(target.index));
            if !prepare::sorted(&t.keys, |k| k.time) {
                return Err(invalid(id));
            }
            binding.validate(&t.keys)?;
            tracks.native.push(binding);
        }
        Ok(tracks)
    }

    pub(super) fn attach(&self, plan: &mut MotionPlan, meshes: &[Geometry]) -> Result<(), Status> {
        let data = &plan.input.channels;
        let tracks = self.bind(data, |i| &meshes[i].data.mesh)?;
        for ((id, t), &len) in data.sequences.iter().zip(&tracks.lengths) {
            for i in self.drawables(id)? {
                plan.sequences.insert(i, (len, t.keys.clone()));
            }
        }
        for (id, (n, source)) in data.source_deforms.keys().zip(tracks.points) {
            if let Some(&(i, j, _)) = self.controls.get(id) {
                plan.controls.insert((i, j), (n, source.clone()));
            } else {
                for i in self.drawables(id)? {
                    if counts(&meshes[i].data.mesh).1 != n {
                        return Err(invalid(id));
                    }
                    plan.mesh_deforms.entry(i).or_default().source = Some((n, source.clone()));
                }
            }
        }
        for ((id, t), bound) in data.deforms.iter().zip(tracks.native) {
            plan.mesh_deforms
                .entry(self.mesh(id)?.index)
                .or_default()
                .native = Some((bound, t.keys.clone()));
        }
        Ok(())
    }
}

impl GeometryTracks {
    pub fn lengths(&self) -> &[usize] {
        &self.lengths
    }
    pub fn points(&self) -> &[(usize, BoundSource)] {
        &self.points
    }
    pub fn native(&self) -> &[Arc<BoundDeform>] {
        &self.native
    }
}

impl CallTarget {
    pub fn bind<'a>(
        target: &Target,
        source: impl FnOnce() -> Result<BoundSource, Status>,
        skeleton: Option<&PreparedSkeleton>,
        geometry: impl FnOnce() -> &'a GeometryTargets,
        mesh: impl Fn(usize) -> &'a Mesh,
    ) -> Result<Option<Self>, Status> {
        if let Some((id, c)) = target.skeletal_channel() {
            let binding = skeleton.ok_or_else(|| Status::error("INVALID_SKELETAL_CLIP", id))?;
            return binding
                .topology()
                .scalar_target(c, id)
                .map(|i| Some(Self::Scalar(i)));
        }
        Ok(match target {
            Target::Property {
                key: PropertyKey::MeshGeometry { mesh: id },
                ..
            } => {
                let m = geometry().mesh(id)?;
                Some(Self::Native(m.native(mesh(m.index))))
            }
            Target::Timeline {
                channel: TimelineTarget::SourceDeform { attachment },
            } => Some(Self::Source(geometry().points(attachment)?, source()?)),
            t if let Some(StepTarget::Sequence { mesh }) = t.selection() => {
                Some(Self::Sequence(geometry().mesh(mesh)?.frames))
            }
            _ => None,
        })
    }
}
