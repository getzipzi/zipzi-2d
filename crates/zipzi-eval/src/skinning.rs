use super::{BoneWorld, MeshSkinning};
use crate::{Status, Vec2};
use std::collections::{HashMap, HashSet};

/// Transform each authored bind point by its own bone, accumulating in source order.
pub fn skin_vertex<'a>(influences: impl Iterator<Item = (&'a BoneWorld, Vec2, f32)>) -> Vec2 {
    let mut sum = [0.0_f64; 2];
    for (world, local, weight) in influences {
        let [x, y] = world.point([f64::from(local.x), f64::from(local.y)]);
        sum[0] += x * f64::from(weight);
        sum[1] += y * f64::from(weight);
    }
    Vec2::new(sum[0] as f32, sum[1] as f32)
}

/// Local geometry supplied by the active image sequence and both deform tracks.
pub struct RigidMeshGeometry<'a> {
    positions: Option<&'a [Vec2]>,
    offsets: [Option<&'a [f32]>; 2],
}

impl<'a> RigidMeshGeometry<'a> {
    pub fn resolve(
        mesh: &'a zipzi_contract::model::Mesh,
        index: Option<usize>,
        offsets: [Option<&'a [f32]>; 2],
    ) -> Result<Self, Status> {
        // A skinned mesh always uses its bind points.
        if mesh.skinning.is_some() {
            return Ok(Self {
                positions: None,
                offsets: [None, None],
            });
        }
        let positions =
            index.and_then(|i| mesh.sequence.as_ref()?.frames.get(i)?.positions.as_deref());
        let count = mesh.vertex_ids.len();
        if positions.is_some_and(|p| p.len() != count)
            || offsets[0].is_some_and(|p| p.len() != count * 2)
        {
            return Err(Status::error("INVALID_DEFORM", &mesh.id));
        }
        if offsets[1].is_some_and(|p| p.len() != count * 2) {
            return Err(Status::error("INVALID_MESH_DEFORM_SIZE", &mesh.id));
        }
        Ok(Self { positions, offsets })
    }
    pub fn apply(&self, setup: &[Vec2], points: &mut [Vec2]) {
        if self.positions.is_some() || self.offsets != [None, None] {
            for (i, p) in points.iter_mut().enumerate() {
                *p = self.position(i, setup[i], *p);
            }
        }
    }

    pub fn position(&self, index: usize, setup: Vec2, shaped: Vec2) -> Vec2 {
        let mut p = self.positions.map_or(shaped, |positions| {
            let frame = positions[index];
            Vec2::new(
                frame.x + (shaped.x - setup.x),
                frame.y + (shaped.y - setup.y),
            )
        });
        for offsets in self.offsets.into_iter().flatten() {
            p.x += offsets[index * 2];
            p.y += offsets[index * 2 + 1];
        }
        p
    }
}

#[derive(Clone, Debug)]
struct Influence {
    bone: usize,
    weight: f32,
    local: Vec2,
}

#[derive(Clone, Debug)]
struct VertexBinding {
    source: usize,
    end: usize,
}

#[derive(Clone, Debug)]
pub struct PreparedSkinning {
    /// Source vertex slots and exclusive influence ends, in geometry vertex order.
    vertices: Vec<VertexBinding>,
    influences: Vec<Influence>,
}

/// Setup positions and evaluated positions live in mesh space. Both
/// deform tracks on a weighted mesh are already in influence space.
pub struct SkinPose<'a> {
    plan: &'a PreparedSkinning,
    binding: &'a MeshSkinning,
    setup: &'a [Vec2],
    bind_worlds: &'a [BoneWorld],
    worlds: &'a [BoneWorld],
    offsets: [Option<&'a [f32]>; 2],
    original: bool,
}
impl SkinPose<'_> {
    // The scene stage consumes parent-local positions, including Warp parameters.
    fn restore_parent_space(&self, points: &mut [Vec2]) -> Result<(), Status> {
        if let Some(frame) = self.binding.reference {
            let basis = BoneWorld::skin_reference(frame);
            for p in points {
                let [x, y] = basis
                    .inverse_point([p.x.into(), p.y.into()])
                    .ok_or_else(|| {
                        Status::error("SINGULAR_SKIN_REFERENCE", "Invalid parent frame")
                    })?;
                *p = Vec2::new(x as f32, y as f32);
            }
        }
        Ok(())
    }
    fn shaped(&self, positions: &[Vec2]) -> bool {
        !std::ptr::eq(positions, self.setup) && positions != self.setup
    }
    fn packed(&self, shaped: bool) -> bool {
        self.original && !shaped && self.offsets == [None, None]
    }
    fn deform(&self, positions: &mut [Vec2], shaped: bool) -> Result<(), Status> {
        self.plan.apply(
            self.binding,
            self.worlds,
            positions,
            self.offsets,
            shaped.then_some((self.setup, self.bind_worlds)),
        )
    }
    pub fn apply(&self, positions: &mut [Vec2]) -> Result<(), Status> {
        let shaped = self.shaped(positions);
        if self.packed(shaped) {
            for (p, v) in positions.iter_mut().zip(self.plan.bind_points(self.worlds)) {
                *p = v;
            }
        } else {
            self.deform(positions, shaped)?;
        }
        self.restore_parent_space(positions)
    }
    pub(crate) fn append(&self, positions: &[Vec2], out: &mut Vec<Vec2>) -> Result<(), Status> {
        let shaped = self.shaped(positions);
        let start = out.len();
        if self.packed(shaped) {
            self.plan.append_bind_points(self.worlds, out);
        } else {
            out.extend_from_slice(positions);
            self.deform(&mut out[start..], shaped)?;
        }
        self.restore_parent_space(&mut out[start..])
    }
}

impl PreparedSkinning {
    pub fn warp(
        t: &zipzi_contract::model::Transform,
        bones: &HashMap<String, usize>,
    ) -> Result<Option<Self>, Status> {
        use zipzi_contract::model::SpaceParentId;
        let Some(s) = &t.warp_skinning else {
            return Ok(None);
        };
        let invalid = || Status::error("INVALID_WARP_SKINNING", &t.id);
        let w = t.warp().ok_or_else(invalid)?;
        if t.part_id.is_none()
            || (s.rows, s.columns) != (w.rows, w.columns)
            || s.setup.len() != w.points.len()
            || s.binding.vertices.len() != s.setup.len()
        {
            return Err(invalid());
        }
        match (&t.parent_id, s.binding.reference) {
            (None, None) => {}
            (Some(SpaceParentId::Transform(_)), Some(frame)) => {
                BoneWorld::validate_skin_reference(frame, &t.id)?
            }
            _ => return Err(invalid()),
        }
        crate::geometry::validate_positions(&s.setup).into_result()?;
        for (i, v) in s.binding.vertices.iter().enumerate() {
            let sum: f64 = v.influences.iter().map(|a| f64::from(a.bind.weight)).sum();
            if v.vertex_id != i as u32 + 1 || (sum - 1.).abs() > 1e-5 {
                return Err(invalid());
            }
        }
        let ids: Vec<_> = (1..=s.setup.len() as u32).collect();
        Self::new(&t.id, &ids, &s.binding, bones).map(Some)
    }

    pub(crate) fn validate_parent(mesh: &zipzi_contract::model::Mesh) -> Result<(), Status> {
        use zipzi_contract::model::SpaceParentId;
        if let Some(s) = &mesh.skinning {
            match (&mesh.parent_id, s.reference) {
                (None, None) => {}
                (Some(SpaceParentId::Transform(_)), Some(frame)) => {
                    BoneWorld::validate_skin_reference(frame, &mesh.id)?
                }
                _ => {
                    return Err(Status::error(
                        "INVALID_RIG",
                        format!(
                            "Skinned Mesh requires matching parent and reference: {}",
                            mesh.id
                        ),
                    ))
                }
            }
        }
        Ok(())
    }
    pub fn bone_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.influences
            .iter()
            .filter(|i| i.weight != 0.)
            .map(|i| i.bone)
    }

    pub fn new(
        name: &str,
        ids: &[crate::VertexId],
        skinning: &MeshSkinning,
        bones: &HashMap<String, usize>,
    ) -> Result<Self, Status> {
        let invalid = |why: &str| Status::error("INVALID_SKINNING", format!("{name}: {why}"));
        let mut sources: HashMap<_, _> = skinning
            .vertices
            .iter()
            .enumerate()
            .map(|(source, vertex)| (vertex.vertex_id, source))
            .collect();
        if sources.len() != skinning.vertices.len() || sources.len() != ids.len() {
            return Err(invalid("Expected one binding for each mesh vertex"));
        }
        let mut vertices = Vec::with_capacity(ids.len());
        let mut influences = Vec::new();
        for id in ids {
            let source = sources
                .remove(id)
                .ok_or_else(|| invalid("Missing vertex binding"))?;
            let weights = &skinning.vertices[source].influences;
            if weights.is_empty() {
                return Err(invalid("Weighted vertex has no influences"));
            }
            let unique: HashSet<_> = weights.iter().map(|influence| influence.id).collect();
            if unique.len() != weights.len() {
                return Err(Status::error("DUPLICATE_SKIN_INFLUENCE", name));
            }
            for influence in weights {
                let bind = &influence.bind;
                let &bone = bones
                    .get(bind.bone_id.as_str())
                    .ok_or_else(|| invalid("Unknown influence bone"))?;
                if !bind.weight.is_finite()
                    || bind.weight < 0.
                    || !bind.local.x.is_finite()
                    || !bind.local.y.is_finite()
                {
                    return Err(invalid("Invalid bind coordinates or weight"));
                }
                influences.push(Influence {
                    bone,
                    weight: bind.weight,
                    local: bind.local,
                });
            }
            vertices.push(VertexBinding {
                source,
                end: influences.len(),
            });
        }
        Ok(Self {
            vertices,
            influences,
        })
    }

    pub fn pose<'a>(
        &'a self,
        binding: &'a MeshSkinning,
        setup: &'a [Vec2],
        bind_worlds: &'a [BoneWorld],
        worlds: &'a [BoneWorld],
        offsets: [Option<&'a [f32]>; 2],
        original: bool,
    ) -> SkinPose<'a> {
        SkinPose {
            plan: self,
            binding,
            setup,
            bind_worlds,
            worlds,
            offsets,
            original,
        }
    }

    fn bind_points<'a>(
        &'a self,
        worlds: &'a [BoneWorld],
    ) -> impl ExactSizeIterator<Item = Vec2> + 'a {
        let mut start = 0;
        self.vertices.iter().map(move |vertex| {
            let influences = &self.influences[start..vertex.end];
            start = vertex.end;
            skin_vertex(
                influences
                    .iter()
                    .map(|i| (&worlds[i.bone], i.local, i.weight)),
            )
        })
    }

    pub(crate) fn append_bind_points(&self, worlds: &[BoneWorld], out: &mut Vec<Vec2>) {
        out.extend(self.bind_points(worlds));
    }

    pub fn apply(
        &self,
        skinning: &MeshSkinning,
        worlds: &[BoneWorld],
        positions: &mut [Vec2],
        offsets: [Option<&[f32]>; 2],
        bind_shape: Option<(&[Vec2], &[BoneWorld])>,
    ) -> Result<(), Status> {
        if offsets
            .iter()
            .flatten()
            .any(|v| v.len() != self.influences.len() * 2)
        {
            return Err(Status::error(
                "INVALID_DEFORM",
                "Expected one offset per bind point",
            ));
        }
        let mut start = 0;
        for (slot, (point, vertex)) in positions.iter_mut().zip(&self.vertices).enumerate() {
            let end = vertex.end;
            // Bind coordinates belong to the evaluated snapshot. The prepared
            // table fixes vertex and influence order for packed deform offsets.
            let source = skinning
                .vertices
                .get(vertex.source)
                .filter(|source| source.influences.len() == end - start)
                .ok_or_else(|| {
                    Status::error("INVALID_SKINNING", "Missing prepared vertex binding")
                })?;
            let shape = bind_shape.and_then(|(base, reference)| {
                let delta = [
                    f64::from(point.x) - f64::from(base[slot].x),
                    f64::from(point.y) - f64::from(base[slot].y),
                ];
                (delta != [0., 0.]).then_some((skinning.model_delta(delta), reference))
            });
            let mut invalid_basis = false;
            *point = skin_vertex(self.influences[start..end].iter().enumerate().map(
                |(index, i)| {
                    let bind = &source.influences[index].bind;
                    let mut local = bind.local;
                    if let Some((delta, reference)) = shape.filter(|_| bind.weight != 0.) {
                        if let Some([x, y]) = reference[i.bone].inverse_vector(delta) {
                            local.x += x as f32;
                            local.y += y as f32;
                        } else {
                            invalid_basis = true;
                        }
                    }
                    for v in offsets.iter().flatten() {
                        let n = 2 * (start + index);
                        local.x += v[n];
                        local.y += v[n + 1];
                    }
                    (&worlds[i.bone], local, bind.weight)
                },
            ));
            if invalid_basis {
                return Err(Status::error(
                    "SINGULAR_BIND_BASIS",
                    "Cannot transform a Mesh shape offset into bone-local space",
                ));
            }
            start = end;
        }
        Ok(())
    }
}

/// Control shapes are read at the current solver position. Rigid points
/// stay in double precision after the slot transform. Weighted controls
/// share mesh influence order and round to mesh coordinates first.
#[derive(Default, Debug)]
pub struct ControlPoints {
    vertices: Vec<Vec2>,
    pub points: Vec<[f64; 2]>,
}

impl ControlPoints {
    pub fn evaluate(
        &mut self,
        member: &zipzi_contract::skeleton::SlotMember,
        skin: Option<&PreparedSkinning>,
        bone: usize,
        worlds: &[BoneWorld],
        offsets: Option<&[f32]>,
    ) -> Result<(), Status> {
        let shape = member
            .control()
            .ok_or_else(|| Status::error("INVALID_CONTROL", member.target_id()))?;
        self.points.clear();
        if let Some(plan) = skin {
            self.vertices.clone_from(&shape.vertices);
            plan.apply(
                shape.skinning.as_ref().expect("prepared control skinning"),
                worlds,
                &mut self.vertices,
                [offsets, None],
                None,
            )?;
            self.points
                .extend(self.vertices.iter().map(|p| [p.x.into(), p.y.into()]));
        } else {
            if offsets.is_some_and(|v| v.len() != shape.vertices.len() * 2) {
                return Err(Status::error("INVALID_DEFORM", member.target_id()));
            }
            let slot = worlds[bone];
            self.points
                .extend(shape.vertices.iter().enumerate().map(|(i, p)| {
                    slot.point([
                        f64::from(p.x + offsets.map_or(0., |v| v[2 * i])),
                        f64::from(p.y + offsets.map_or(0., |v| v[2 * i + 1])),
                    ])
                }));
        }
        Ok(())
    }
}

#[test]
fn frozen_reference_removes_the_bind_plane_before_the_live_parent() {
    use zipzi_contract::skeleton::{BoneInfluence, WeightedVertex};
    let mut binding = MeshSkinning::from(vec![WeightedVertex {
        vertex_id: 5,
        influences: vec![
            BoneInfluence {
                bone_id: "driver".into(),
                weight: 1.,
                local: Vec2::new(4., 24.),
            },
            BoneInfluence {
                bone_id: "other".into(),
                weight: 0.,
                local: Vec2::new(1000., 0.),
            },
        ],
    }]);
    // F maps (2,3) to (4,24). Both parent and driver then move.
    let frame = [10., 20., 0., 2., -2., 0.];
    binding.reference = Some(frame);
    let plan = PreparedSkinning::new(
        "m",
        &[5],
        &binding,
        &HashMap::from([("driver".into(), 0), ("other".into(), 1)]),
    )
    .unwrap();
    let setup = [Vec2::new(2., 3.)];
    let bind = [BoneWorld::skin_reference([0., 0., 1., 0., 0., 1.]); 2];
    let mut p = setup;
    plan.pose(&binding, &setup, &bind, &bind, [None, None], true)
        .apply(&mut p)
        .unwrap();
    assert_eq!(p, setup);
    let worlds = [BoneWorld::skin_reference([0., 4., 1., 0., 0., 1.]), bind[1]];
    let parent = BoneWorld::skin_reference([40., 20., 0., 2., -2., 0.]);
    let mut packed = Vec::new();
    plan.pose(&binding, &setup, &bind, &worlds, [None, None], true)
        .append(&setup, &mut packed)
        .unwrap();
    assert_eq!(parent.geometry_point(packed[0]), Vec2::new(34., 28.));
    // One extra unit of local X is (0,2) in F. Deform is influence-local.
    p[0].x += 1.;
    plan.pose(
        &binding,
        &setup,
        &bind,
        &worlds,
        [Some(&[3., 0., 500., 0.]), None],
        false,
    )
    .apply(&mut p)
    .unwrap();
    assert_eq!(parent.geometry_point(p[0]), Vec2::new(37., 30.));
}
