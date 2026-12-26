//! Model-space queries over one successfully published pose.
use super::*;
use instance::Workspace;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: Vec2,
    pub max: Vec2,
}
impl Bounds {
    fn of(mut points: impl Iterator<Item = Vec2>) -> Option<Self> {
        let first = points.next()?;
        let mut b = Self {
            min: first,
            max: first,
        };
        for p in points {
            b.min.x = b.min.x.min(p.x);
            b.min.y = b.min.y.min(p.y);
            b.max.x = b.max.x.max(p.x);
            b.max.y = b.max.y.max(p.y);
        }
        Some(b)
    }
    pub fn contains(&self, p: Vec2) -> bool {
        (self.min.x..=self.max.x).contains(&p.x) && (self.min.y..=self.max.y).contains(&p.y)
    }
    fn corners(self) -> [Vec2; 4] {
        [
            self.min,
            Vec2::new(self.max.x, self.min.y),
            self.max,
            Vec2::new(self.min.x, self.max.y),
        ]
    }
}

fn cross(a: Vec2, b: Vec2, p: Vec2) -> f64 {
    let delta = |x: f32, y: f32| f64::from(x) - f64::from(y);
    delta(b.x, a.x) * delta(p.y, a.y) - delta(b.y, a.y) * delta(p.x, a.x)
}
fn on(a: Vec2, b: Vec2, p: Vec2) -> bool {
    cross(a, b, p) == 0.
        && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
        && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
}
fn intersects(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let opposite = |u: f64, v: f64| u * v < 0.;
    (opposite(cross(a, b, c), cross(a, b, d)) && opposite(cross(c, d, a), cross(c, d, b)))
        || on(a, b, c)
        || on(a, b, d)
        || on(c, d, a)
        || on(c, d, b)
}
fn edges(points: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}
fn polygon_contains(points: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    for (a, b) in edges(points) {
        if on(a, b, p) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) && (cross(a, b, p) > 0.) == (b.y > a.y) {
            inside = !inside;
        }
    }
    inside
}

#[derive(Debug, Clone, PartialEq)]
pub struct HitShape {
    pub id: String,
    pub name: String,
    pub bounds: Bounds,
    /// A Spine polygon or a registered mesh's deformed vertices in source order.
    pub points: Arc<[Vec2]>,
    /// Mesh registrations use the bounding rectangle by default.
    pub mesh: Option<usize>,
}
impl HitShape {
    pub fn contains(&self, p: Vec2) -> bool {
        self.bounds.contains(p) && (self.mesh.is_some() || polygon_contains(&self.points, p))
    }
    pub fn intersects(&self, a: Vec2, b: Vec2) -> bool {
        if ![a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()) {
            return false;
        }
        if self.contains(a) || self.contains(b) {
            return true;
        }
        let corners = self.bounds.corners();
        let points = if self.mesh.is_some() {
            &corners[..]
        } else {
            &self.points
        };
        let hit = edges(points).any(|(c, d)| intersects(a, b, c, d));
        hit
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Socket {
    pub id: String,
    pub name: String,
    pub slot: usize,
    pub position: Vec2,
    /// Counterclockwise model-space degrees. None when the axis collapses.
    pub rotation: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct PoseSnapshot {
    model: CompiledModel,
    worlds: Vec<BoneWorld>,
    parts: Vec<f32>,
    parameters: Vec<f32>,
    selected: Vec<Option<usize>>,
    skins: Vec<usize>,
    hits: Vec<HitShape>,
    sockets: Vec<Socket>,
    draw_bounds: Option<Bounds>,
}
impl PoseSnapshot {
    pub fn worlds(&self) -> &[BoneWorld] {
        &self.worlds
    }
    pub fn parameters(&self) -> impl Iterator<Item = (&str, f32)> {
        self.model
            .parameters()
            .iter()
            .zip(&self.parameters)
            .map(|(p, &v)| (p.id.as_str(), v))
    }
    pub fn parts(&self) -> impl Iterator<Item = (&str, f32)> {
        self.model
            .parts()
            .iter()
            .zip(&self.parts)
            .map(|(p, &v)| (p.id.as_str(), v))
    }
    pub fn skins(&self) -> impl Iterator<Item = &Skin> {
        self.skins.iter().map(|&i| &self.model.0.rig.skins[i])
    }
    pub fn slots(&self) -> impl Iterator<Item = (&Slot, Option<&SlotMember>)> {
        self.model
            .slots()
            .iter()
            .zip(&self.selected)
            .map(|(s, i)| (s, i.map(|j| &s.members[j])))
    }
    pub fn draw_bounds(&self) -> Option<Bounds> {
        self.draw_bounds
    }
    pub fn hit_bounds(&self) -> Option<Bounds> {
        Bounds::of(self.hits.iter().flat_map(|h| [h.bounds.min, h.bounds.max]))
    }
    pub fn sockets(&self) -> &[Socket] {
        &self.sockets
    }
    pub fn socket(&self, id: &str) -> Option<&Socket> {
        self.sockets.iter().find(|p| p.id == id)
    }
    pub fn hits(&self) -> &[HitShape] {
        &self.hits
    }
    pub fn hit(&self, id: &str) -> Option<&HitShape> {
        self.hits.iter().find(|h| h.id == id)
    }
    pub fn hits_at(&self, p: Vec2) -> impl Iterator<Item = &HitShape> {
        self.hits.iter().filter(move |h| h.contains(p))
    }
    pub fn hits_along(&self, a: Vec2, b: Vec2) -> impl Iterator<Item = &HitShape> {
        self.hits.iter().filter(move |h| h.intersects(a, b))
    }
    pub fn contains_exact(&self, id: &str, p: Vec2) -> bool {
        let Some(shape) = self.hit(id) else {
            return false;
        };
        let Some(i) = shape.mesh else {
            return shape.contains(p);
        };
        self.model.0.meshes[i]
            .data
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .any(|t| {
                let [a, b, c] = t.map(|i| shape.points[i as usize]);
                cross(a, b, c) != 0. && polygon_contains(&[a, b, c], p)
            })
    }
}

#[derive(Clone, Default)]
pub(super) struct Spatial {
    pub selected: Vec<Option<usize>>,
    pub skins: Vec<usize>,
    controls: Vec<(usize, Vec<Vec2>)>,
    pub targets: HashMap<usize, Vec<Vec2>>,
}

impl Workspace {
    pub(super) fn capture_pose(
        &mut self,
        p: &Program,
        plan: &MotionPlan,
        layout: &Layout,
        skins: &[usize],
        time: f32,
    ) -> Result<(), Status> {
        let data = self.output.spatial.get_or_insert_with(Default::default);
        data.selected.clone_from(&layout.selected);
        data.skins.clear();
        data.skins.extend_from_slice(skins);
        for points in data.targets.values_mut() {
            points.clear();
        }
        let mut count = 0;
        for (i, choice) in layout.selected.iter().enumerate() {
            let Some(j) = *choice else {
                continue;
            };
            let Some(shape) = p.rig.slots[i].members[j].control() else {
                continue;
            };
            if !matches!(
                shape.kind,
                ControlKind::BoundingBox | ControlKind::Point { .. }
            ) {
                continue;
            }
            p.points(
                plan,
                self.mixed.as_deref(),
                self.output
                    .controls
                    .as_ref()
                    .and_then(|v| v.layer_calls.first()),
                i,
                j,
                time,
                &self.output.worlds,
                &mut self.scratch.control,
                &mut self.source,
            )?;
            if count == data.controls.len() {
                data.controls.push((i, Vec::new()));
            }
            let (slot, points) = &mut data.controls[count];
            *slot = i;
            points.clear();
            for &[x, y] in &self.scratch.control.points {
                let pt = Vec2::new(x as f32, y as f32);
                if !pt.x.is_finite() || !pt.y.is_finite() {
                    return Err(invalid("Nonfinite control point"));
                }
                points.push(pt);
            }
            count += 1;
        }
        data.controls.truncate(count);
        Ok(())
    }
}
impl Instance {
    /// Copy the last published pose, independently of later writes or rendering leases.
    pub fn pose(&self) -> Option<PoseSnapshot> {
        let frame = self.frame();
        let model = frame.model;
        let data = frame.output.spatial.as_ref()?;
        let controls = frame.output.controls.as_ref();
        let mut snapshot = PoseSnapshot {
            model: model.clone(),
            worlds: frame.output.worlds.clone(),
            parts: controls.map(|v| v.parts.clone()).unwrap_or_default(),
            parameters: controls.map(|v| v.parameters.clone()).unwrap_or_default(),
            selected: data.selected.clone(),
            skins: data.skins.clone(),
            hits: vec![],
            sockets: vec![],
            draw_bounds: Bounds::of(frame.draws().flat_map(|d| d.positions.iter().copied())),
        };
        for (i, points) in &data.controls {
            let member = &model.slots()[*i].members[data.selected[*i]?];
            let id = member.target_id().to_owned();
            let name = member.name().to_owned();
            match member.control()?.kind {
                ControlKind::Point { rotation } => {
                    let world = frame.output.worlds[model.0.topology.slots[*i].bone];
                    let [x, y] = world.vector(crate::unit(f64::from(rotation)));
                    if let Some(&position) = points.first() {
                        snapshot.sockets.push(Socket {
                            id,
                            name,
                            slot: *i,
                            position,
                            rotation: (x != 0. || y != 0.).then(|| y.atan2(x).to_degrees()),
                        });
                    }
                }
                ControlKind::BoundingBox
                    if points.len() >= 3
                        && edges(points)
                            .map(|(a, b)| cross(points[0], a, b))
                            .sum::<f64>()
                            != 0. =>
                {
                    snapshot.hits.push(HitShape {
                        id,
                        name,
                        bounds: Bounds::of(points.iter().copied())?,
                        points: points.as_slice().into(),
                        mesh: None,
                    });
                }
                _ => {}
            }
        }
        let mut shared = HashMap::new();
        for (area, index) in model
            .hit_areas()
            .into_iter()
            .flatten()
            .zip(&model.0.hit_targets)
        {
            let Some(&i) = index.as_ref() else {
                continue;
            };
            let Some(points) = data.targets.get(&i).filter(|v| !v.is_empty()) else {
                continue;
            };
            let (bounds, vertices) = shared.entry(i).or_insert_with(|| {
                (
                    Bounds::of(points.iter().copied()).unwrap(),
                    Arc::<[Vec2]>::from(points.as_slice()),
                )
            });
            if bounds.min.x < bounds.max.x && bounds.min.y < bounds.max.y {
                snapshot.hits.push(HitShape {
                    id: area.id.clone(),
                    name: area.name.clone(),
                    bounds: *bounds,
                    points: vertices.clone(),
                    mesh: Some(i),
                });
            }
        }
        Some(snapshot)
    }
}
