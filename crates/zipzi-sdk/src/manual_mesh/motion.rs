//! Validate the entire UV motion of fixed edges and faces before moving vertices.
use super::{
    bad, between, boundary_edges, det, edge, inside_source_image, proper_cross, sub, xy, Edge,
};
use crate::{ManualVertexTarget, MeshGeometry, Status};
use rstar::{RTree, RTreeObject, AABB};
use std::collections::{BTreeSet, HashMap};
use zipzi_core::{MeshConstraintKind, MeshMeshing, Vec2, VertexId};

pub(super) fn move_vertices(
    geometry: &mut MeshGeometry,
    meshing: &MeshMeshing,
    targets: &[ManualVertexTarget],
    motion_from: Option<Vec<ManualVertexTarget>>,
) -> Result<BTreeSet<VertexId>, Status> {
    let motion = VertexMotion::new(geometry, targets, motion_from)?;
    // Automatic edges and generated support may flip and reconnect.
    let fixed: BTreeSet<_> = boundary_edges(&meshing.boundary)
        .into_iter()
        .chain(
            meshing
                .constraints
                .iter()
                .filter(|c| c.kind == MeshConstraintKind::User)
                .map(|c| c.endpoints),
        )
        .collect();
    if let Some((a, b)) = motion.crossing(&fixed) {
        return Err(bad(format!("motion crosses edges {a:?} and {b:?}")));
    }
    for &face in &geometry.triangles {
        if face.iter().any(|id| motion.targets.contains_key(id))
            && (0..3).all(|i| fixed.contains(&edge(face[i], face[(i + 1) % 3])))
            && motion.collapses(face)
        {
            return Err(bad(format!("motion collapses triangle {face:?}")));
        }
    }
    let mut moved = BTreeSet::new();
    for (id, uv) in motion.targets {
        let (slot, previous) = motion.vertices[&id];
        if previous != uv {
            geometry.uvs[slot] = uv;
            geometry.positions[slot] = uv;
            moved.insert(id);
        }
    }
    Ok(moved)
}

struct VertexMotion {
    vertices: HashMap<VertexId, (usize, Vec2)>,
    starts: HashMap<VertexId, Vec2>,
    targets: HashMap<VertexId, Vec2>,
}

impl VertexMotion {
    fn new(
        geometry: &MeshGeometry,
        targets: &[ManualVertexTarget],
        motion_from: Option<Vec<ManualVertexTarget>>,
    ) -> Result<Self, Status> {
        let endpoints: HashMap<_, _> = targets.iter().map(|v| (v.id, v.uv)).collect();
        if endpoints.len() != targets.len() {
            return Err(bad("duplicate moved vertex ID"));
        }
        let vertices: HashMap<_, _> = geometry
            .vertex_ids
            .iter()
            .copied()
            .zip(geometry.uvs.iter().copied().enumerate())
            .collect();
        if let Some(id) = endpoints
            .keys()
            .filter(|id| !vertices.contains_key(id))
            .min()
        {
            return Err(bad(format!("vertex {id}: unknown ID")));
        }
        let starts = if let Some(starts) = motion_from {
            let starts: HashMap<_, _> = starts.into_iter().map(|v| (v.id, v.uv)).collect();
            if starts.len() != endpoints.len()
                || starts.keys().any(|id| !endpoints.contains_key(id))
            {
                return Err(bad("motion start IDs do not match targets"));
            }
            starts
        } else {
            HashMap::new()
        };
        let motion = Self {
            vertices,
            starts,
            targets: endpoints,
        };
        if targets.iter().any(|v| {
            let start = motion.start(v.id);
            !start.x.is_finite() || !start.y.is_finite()
        }) {
            return Err(bad("motion start UVs must be finite"));
        }
        for target in targets {
            if !inside_source_image(target.uv) {
                return Err(bad(format!(
                    "vertex {}: UV outside source image",
                    target.id
                )));
            }
        }
        Ok(motion)
    }

    fn start(&self, id: VertexId) -> Vec2 {
        self.starts
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.vertices[&id].1)
    }

    fn trajectory(&self, id: VertexId) -> [[f64; 2]; 2] {
        let end = self
            .targets
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.vertices[&id].1);
        [xy(self.start(id)), xy(end)]
    }

    fn collapses(&self, face: [VertexId; 3]) -> bool {
        let [a, b, c] = face.map(|id| self.trajectory(id));
        let mut roots = Vec::new();
        add_orient_roots(&mut roots, a, b, c);
        !roots.is_empty()
    }

    fn crossing(&self, edges: &BTreeSet<Edge>) -> Option<(Edge, Edge)> {
        let tree = RTree::bulk_load(
            edges
                .iter()
                .copied()
                .enumerate()
                .map(|(index, ids)| {
                    let points = ids.map(|id| self.trajectory(id));
                    let bounds = AABB::from_points(points.iter().flatten());
                    SweptEdge {
                        ids,
                        index,
                        points,
                        moving: ids.iter().any(|id| self.targets.contains_key(id)),
                        bounds,
                    }
                })
                .collect(),
        );
        for a in &tree {
            if !a.moving {
                continue;
            }
            for b in tree.locate_in_envelope_intersecting(&a.bounds) {
                if a.index == b.index
                    || (b.moving && b.index < a.index)
                    || a.ids.iter().any(|id| b.ids.contains(id))
                {
                    continue;
                }
                if swept_intersect(a.points[0], a.points[1], b.points[0], b.points[1]) {
                    return Some((a.ids, b.ids));
                }
            }
        }
        None
    }
}

#[derive(Clone)]
struct SweptEdge {
    ids: Edge,
    index: usize,
    points: [[[f64; 2]; 2]; 2],
    moving: bool,
    bounds: AABB<[f64; 2]>,
}
impl RTreeObject for SweptEdge {
    type Envelope = AABB<[f64; 2]>;
    fn envelope(&self) -> Self::Envelope {
        self.bounds
    }
}

fn lerp(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn add_linear_root(times: &mut Vec<f64>, a: f64, b: f64) {
    if b != 0. {
        let t = -a / b;
        if t > 0. && t < 1. {
            times.push(t);
        }
    }
}
fn add_orient_roots(times: &mut Vec<f64>, a: [[f64; 2]; 2], b: [[f64; 2]; 2], c: [[f64; 2]; 2]) {
    let ab = sub(b[0], a[0]);
    let ac = sub(c[0], a[0]);
    let dab = sub(sub(b[1], b[0]), sub(a[1], a[0]));
    let dac = sub(sub(c[1], c[0]), sub(a[1], a[0]));
    let (p, q, r) = (det(dab, dac), det(ab, dac) + det(dab, ac), det(ab, ac));
    if p == 0. {
        add_linear_root(times, r, q);
    } else {
        let disc = q * q - 4. * p * r;
        if disc >= 0. {
            let root = disc.sqrt();
            for t in [(-q - root) / (2. * p), (-q + root) / (2. * p)] {
                if t > 0. && t < 1. {
                    times.push(t);
                }
            }
        }
    }
}
fn swept_intersect(a: [[f64; 2]; 2], b: [[f64; 2]; 2], c: [[f64; 2]; 2], d: [[f64; 2]; 2]) -> bool {
    let mut times = vec![0., 1.];
    for (x, y, z) in [(a, b, c), (a, b, d), (c, d, a), (c, d, b)] {
        add_orient_roots(&mut times, x, y, z);
    }
    // When two segments remain collinear, overlap changes at an endpoint meeting.
    for x in [a, b] {
        for y in [c, d] {
            for axis in 0..2 {
                add_linear_root(
                    &mut times,
                    x[0][axis] - y[0][axis],
                    (x[1][axis] - x[0][axis]) - (y[1][axis] - y[0][axis]),
                );
            }
        }
    }
    times.sort_by(f64::total_cmp);
    times.dedup();
    for window in times.windows(2) {
        for t in [window[0], (window[0] + window[1]) * 0.5] {
            if t == 0. {
                continue;
            }
            let (a, b, c, d) = (
                lerp(a[0], a[1], t),
                lerp(b[0], b[1], t),
                lerp(c[0], c[1], t),
                lerp(d[0], d[1], t),
            );
            if proper_cross(a, b, c, d)
                || between(a, c, d)
                || between(b, c, d)
                || between(c, a, b)
                || between(d, a, b)
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{edit_manual_mesh, ManualMeshOperation};

    #[test]
    fn returning_to_baseline_checks_the_path_from_the_last_drag_position() {
        let uvs = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)];
        let geometry = MeshGeometry {
            vertex_ids: vec![10, 20, 30],
            positions: uvs.clone(),
            uvs,
            triangles: vec![[10, 20, 30]],
            meshing: None,
        };
        let targets: Vec<_> = geometry
            .vertex_ids
            .iter()
            .zip(&geometry.uvs)
            .map(|(&id, &uv)| ManualVertexTarget { id, uv })
            .collect();
        // The opposite pose collapses the triangle halfway back to baseline.
        let starts = targets
            .iter()
            .map(|target| ManualVertexTarget {
                id: target.id,
                uv: Vec2::new(1. - target.uv.x, 1. - target.uv.y),
            })
            .collect();
        let error = edit_manual_mesh(
            &geometry,
            ManualMeshOperation::MoveVertices {
                targets,
                motion_from: Some(starts),
            },
        )
        .unwrap_err();
        assert_eq!(error.message, "motion collapses triangle [10, 20, 30]");
    }
}
