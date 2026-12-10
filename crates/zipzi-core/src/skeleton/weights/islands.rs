use crate::geometry::{orient, triangle_islands};
use crate::{Status, Vec2, VertexId};
use std::collections::HashMap;

type Point = [f64; 2];
type Segment = (Point, Point);

/// Vertex slots refer to the mesh. Face indices refer to this island's slots,
/// so smoothing never crosses a vertex shared by two edge-connected components.
struct Island {
    vertices: Vec<usize>,
    faces: Vec<[usize; 3]>,
}

/// Selected topology can be prepared and budgeted before allocating any weight rows.
pub struct IslandWeightPlan {
    vertex_count: usize,
    islands: Vec<Island>,
    covers_all: bool,
    assign_nearest: bool,
}

impl IslandWeightPlan {
    /// Conservative byte bounds for vertex lookup, local slots and row headers,
    /// and for up to three edge-map entries, face partitions and adjacency per face.
    pub fn topology_workspace_bytes(vertices: usize, triangles: usize) -> usize {
        vertices
            .saturating_mul(160)
            .saturating_add(triangles.saturating_mul(192))
    }

    pub fn new(
        vertices: &[VertexId],
        triangles: &[[VertexId; 3]],
        seeds: Option<&[VertexId]>,
        mut check: impl FnMut() -> Result<(), Status>,
    ) -> Result<Self, Status> {
        let slots: HashMap<_, _> = vertices
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();
        if slots.len() != vertices.len() {
            return Err(Status::error("DUPLICATE_VERTEX", "Repeated mesh vertex ID"));
        }
        let mut selected = vec![seeds.is_none(); vertices.len()];
        if let Some(ids) = seeds {
            if ids.is_empty() {
                return Err(Status::error(
                    "MISSING_VERTEX",
                    "Select a vertex on each target island",
                ));
            }
            for id in ids {
                check()?;
                let slot = slots
                    .get(id)
                    .ok_or_else(|| Status::error("MISSING_VERTEX", id.to_string()))?;
                selected[*slot] = true;
            }
        }
        let mut islands = Vec::new();
        let mut covers_all = true;
        let mut used = vec![false; vertices.len()];
        let mut local = vec![usize::MAX; vertices.len()];
        for component in triangle_islands(triangles, &mut check)? {
            let mut island = Island {
                vertices: Vec::new(),
                faces: Vec::with_capacity(component.len()),
            };
            for face in component {
                check()?;
                let mut indices = [0; 3];
                for (index, id) in indices.iter_mut().zip(&triangles[face]) {
                    let &slot = slots
                        .get(id)
                        .ok_or_else(|| Status::error("MISSING_VERTEX", id.to_string()))?;
                    if local[slot] == usize::MAX {
                        local[slot] = island.vertices.len();
                        island.vertices.push(slot);
                        used[slot] = true;
                    }
                    *index = local[slot];
                }
                island.faces.push(indices);
            }
            for &slot in &island.vertices {
                local[slot] = usize::MAX;
            }
            if island.vertices.iter().any(|&i| selected[i]) {
                islands.push(island);
            } else {
                covers_all = false;
            }
        }
        // Vertices outside any triangle still need a binding.
        for (i, used) in used.into_iter().enumerate() {
            if !used {
                if selected[i] {
                    islands.push(Island {
                        vertices: vec![i],
                        faces: Vec::new(),
                    });
                } else {
                    covers_all = false;
                }
            }
        }
        Ok(Self {
            vertex_count: vertices.len(),
            assign_nearest: seeds.is_none() && islands.len() > 1,
            islands,
            covers_all,
        })
    }

    pub fn covers_all_islands(&self) -> bool {
        self.covers_all
    }

    pub fn weight_workspace_bytes(&self, bones: usize) -> usize {
        // Output rows for the selection, f64 seed rows for one island at a time,
        // and one distance per (island, bone) only for implicit bone assignment.
        let output_rows = self
            .islands
            .iter()
            .fold(0usize, |n, island| n.saturating_add(island.vertices.len()));
        let largest = self
            .islands
            .iter()
            .map(|i| i.vertices.len())
            .max()
            .unwrap_or(0);
        let distance_rows = if self.assign_nearest {
            self.islands.len().saturating_add(1)
        } else {
            0
        };
        output_rows
            .saturating_mul(size_of::<f32>())
            .saturating_add(
                largest
                    .saturating_add(distance_rows)
                    .saturating_mul(size_of::<f64>()),
            )
            .saturating_add(size_of::<usize>()) // eligible column indices
            .saturating_mul(bones)
    }

    /// Shared vertices receive the mean of the selected incident islands' solves.
    /// Vertices outside the selection have empty rows.
    pub fn solve(
        &self,
        points: &[Vec2],
        bones: &[Segment],
        mut check: impl FnMut() -> Result<(), Status>,
    ) -> Result<Vec<Vec<f32>>, Status> {
        if points.len() != self.vertex_count
            || bones.is_empty()
            || points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite())
            || bones
                .iter()
                .any(|(a, b)| a.iter().chain(b).any(|x| !x.is_finite()))
        {
            return Err(Status::error(
                "INVALID_WEIGHT_INPUT",
                "Expected finite points and bone segments",
            ));
        }
        let mut distances = Vec::new();
        let mut closest = Vec::new();
        if self.assign_nearest {
            closest.resize(bones.len(), f64::INFINITY);
            for island in &self.islands {
                let row = island.bone_distances(points, bones, &mut check)?;
                for (d, &value) in closest.iter_mut().zip(&row) {
                    *d = d.min(value);
                }
                distances.push(row);
            }
        }
        let mut weights = vec![Vec::new(); self.vertex_count];
        let mut contributions = vec![0usize; self.vertex_count];
        for (i, island) in self.islands.iter().enumerate() {
            check()?;
            let columns: Vec<_> = if let Some(row) = distances.get(i) {
                let has_owner = row.iter().zip(&closest).any(|(d, global)| d == global);
                let nearest = row.iter().copied().fold(f64::INFINITY, f64::min);
                (0..bones.len())
                    .filter(|&b| row[b] == if has_owner { closest[b] } else { nearest })
                    .collect()
            } else {
                (0..bones.len()).collect()
            };
            island.add_weights(points, bones, &columns, &mut weights, &mut check)?;
            for &slot in &island.vertices {
                contributions[slot] += 1;
            }
        }
        for (row, count) in weights.iter_mut().zip(contributions) {
            if count > 1 {
                for w in row {
                    *w /= count as f32;
                }
            }
        }
        Ok(weights)
    }
}

fn point(p: Vec2) -> Point {
    [p.x.into(), p.y.into()]
}

fn point_distance_squared(p: Point, (a, b): Segment) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (x, y) = (p[0] - a[0], p[1] - a[1]);
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared == 0. {
        0.
    } else {
        ((x * dx + y * dy) / length_squared).clamp(0., 1.)
    };
    (x - t * dx).powi(2) + (y - t * dy).powi(2)
}

fn triangle_distance_squared([a, b, c]: [Point; 3], bone @ (start, end): Segment) -> f64 {
    let edges = [(a, b), (b, c), (c, a)];
    let area = orient(a, b, c);
    let inside = |p| {
        edges
            .iter()
            .all(|&(a, b)| orient(a, b, p) * area.signum() >= 0.)
    };
    if area != 0. && (inside(start) || inside(end)) {
        return 0.;
    }
    let mut closest = f64::INFINITY;
    for edge @ (a, b) in edges {
        // Bounding intervals also handle collinear, point and collapsed edges.
        let overlaps = (0..2).all(|i| {
            a[i].min(b[i]) <= start[i].max(end[i]) && start[i].min(end[i]) <= a[i].max(b[i])
        });
        let straddles =
            |x: f64, y: f64| x == 0. || y == 0. || x.is_sign_positive() != y.is_sign_positive();
        if overlaps
            && straddles(orient(a, b, start), orient(a, b, end))
            && straddles(orient(start, end, a), orient(start, end, b))
        {
            return 0.;
        }
        closest = closest
            .min(point_distance_squared(a, bone))
            .min(point_distance_squared(start, edge))
            .min(point_distance_squared(end, edge));
    }
    closest
}

impl Island {
    fn bone_distances(
        &self,
        points: &[Vec2],
        bones: &[Segment],
        check: &mut impl FnMut() -> Result<(), Status>,
    ) -> Result<Vec<f64>, Status> {
        check()?;
        if self.faces.is_empty() {
            let p = point(points[self.vertices[0]]);
            return Ok(bones
                .iter()
                .map(|&bone| point_distance_squared(p, bone))
                .collect());
        }
        let mut row = vec![f64::INFINITY; bones.len()];
        for face in &self.faces {
            check()?;
            let triangle = face.map(|i| point(points[self.vertices[i]]));
            for (d, &bone) in row.iter_mut().zip(bones) {
                if *d > 0. {
                    *d = d.min(triangle_distance_squared(triangle, bone));
                }
            }
        }
        Ok(row)
    }

    fn add_weights(
        &self,
        points: &[Vec2],
        bones: &[Segment],
        columns: &[usize],
        weights: &mut [Vec<f32>],
        check: &mut impl FnMut() -> Result<(), Status>,
    ) -> Result<(), Status> {
        let mut adjacent = vec![Vec::new(); self.vertices.len()];
        for &[a, b, c] in &self.faces {
            check()?;
            for (a, b) in [(a, b), (b, c), (c, a)] {
                adjacent[a].push(b);
                adjacent[b].push(a);
            }
        }
        let mut length = 0.;
        let mut count = 0;
        for (i, neighbors) in adjacent.iter_mut().enumerate() {
            check()?;
            neighbors.sort_unstable();
            neighbors.dedup();
            let a = point(points[self.vertices[i]]);
            for &j in neighbors.iter() {
                let b = point(points[self.vertices[j]]);
                length += (a[0] - b[0]).hypot(a[1] - b[1]);
            }
            count += neighbors.len();
        }
        let regularizer = (0.05 * length / count.max(1) as f64).powi(2).max(1e-20);
        let mut seeds = Vec::with_capacity(self.vertices.len());
        for &slot in &self.vertices {
            check()?;
            let p = point(points[slot]);
            let mut row: Vec<_> = columns
                .iter()
                .map(|&b| 1. / (point_distance_squared(p, bones[b]) + regularizer))
                .collect();
            let sum: f64 = row.iter().sum();
            if !sum.is_finite() || sum <= 0. {
                return Err(Status::error(
                    "INVALID_WEIGHT_INPUT",
                    "Distance exceeds supported precision",
                ));
            }
            row.iter_mut().for_each(|w| *w /= sum);
            seeds.push(row);
        }
        for (i, neighbors) in adjacent.iter().enumerate() {
            check()?;
            let row = &mut weights[self.vertices[i]];
            row.resize(bones.len(), 0.);
            for (j, &b) in columns.iter().enumerate() {
                let w = seeds[i][j];
                row[b] += if neighbors.is_empty() {
                    w
                } else {
                    let mean = neighbors.iter().map(|&n| seeds[n][j]).sum::<f64>()
                        / neighbors.len() as f64;
                    0.85 * w + 0.15 * mean
                } as f32;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigns_bones_using_triangle_surfaces() {
        let points = [
            Vec2::new(0., 0.),
            Vec2::new(100., 0.),
            Vec2::new(0., 100.),
            Vec2::new(52., 51.),
            Vec2::new(55., 51.),
            Vec2::new(52., 54.),
        ];
        let bones = [
            ([48., 48.], [50., 48.]), // lies wholly inside the larger face
            ([52., 51.], [54., 51.]),
            ([0., 0.], [2., 0.]),
        ];
        let plan = IslandWeightPlan::new(
            &[0, 1, 2, 3, 4, 5],
            &[[0, 1, 2], [3, 4, 5]],
            None,
            || Ok(()),
        )
        .unwrap();
        let rows = plan.solve(&points, &bones, || Ok(())).unwrap();
        assert!(rows[..3]
            .iter()
            .all(|r| r[0] > 0. && r[1] == 0. && r[2] > 0.));
        assert!(rows[3..].iter().all(|r| r == &[0., 1., 0.]));
    }

    #[test]
    fn distances_include_crossing_segments_nearest_edges_and_collapsed_faces() {
        let triangle = [[0., 0.], [0., 4.], [4., 0.]];
        assert_eq!(
            triangle_distance_squared(triangle, ([-1., 1.], [5., 1.])),
            0.
        );
        assert_eq!(
            triangle_distance_squared(triangle, ([1., -2.], [2., -2.])),
            4.
        );
        assert_eq!(
            triangle_distance_squared(triangle, ([1., 1.], [1., 1.])),
            0.
        );
        let collapsed = [[0., 0.], [2., 0.], [4., 0.]];
        assert_eq!(
            triangle_distance_squared(collapsed, ([1., -1.], [1., 1.])),
            0.
        );
        assert_eq!(
            triangle_distance_squared(collapsed, ([6., 0.], [7., 0.])),
            4.
        );
    }

    #[test]
    fn shared_corner_selects_incident_islands_and_smooths_each_independently() {
        let ids = [42, 7, 99, 21, 8, 13];
        let faces = [[42, 7, 99], [7, 13, 99], [42, 21, 8]];
        let points = [
            Vec2::new(0., 0.),
            Vec2::new(2., 0.),
            Vec2::new(0., 2.),
            Vec2::new(-2., 0.),
            Vec2::new(0., -2.),
            Vec2::new(2., 2.),
        ];
        let bones = [([1., 1.], [2., 1.]), ([-1., -1.], [-2., -1.])];
        let solve = |seeds| {
            let plan = IslandWeightPlan::new(&ids, &faces, seeds, || Ok(())).unwrap();
            (
                plan.covers_all_islands(),
                plan.solve(&points, &bones, || Ok(())).unwrap(),
            )
        };
        let (_, automatic) = solve(None);
        assert_eq!(automatic[0], [0.5, 0.5]);
        for i in [1, 2, 5] {
            assert_eq!(automatic[i], [1., 0.]);
        }
        for i in [3, 4] {
            assert_eq!(automatic[i], [0., 1.]);
        }

        let (all, left) = solve(Some(&[13]));
        assert!(!all);
        assert!(left[3].is_empty() && left[4].is_empty());
        assert!(left[0][0] > 0. && left[0][1] > 0.);
        let (_, right) = solve(Some(&[8]));
        let (all, shared) = solve(Some(&[42]));
        assert!(all);
        assert_eq!(shared[0][0], (left[0][0] + right[0][0]) / 2.);
        assert_eq!(shared[1], left[1]);
        assert_eq!(shared[3], right[3]);
    }

    #[test]
    fn local_weight_tables_scale_with_selected_vertices() {
        let ids: Vec<_> = (0..18003).collect();
        let faces: Vec<_> = ids.chunks_exact(3).map(|v| [v[0], v[1], v[2]]).collect();
        let plan = IslandWeightPlan::new(&ids, &faces, Some(&[1]), || Ok(())).unwrap();
        let small = IslandWeightPlan::new(&ids[..3], &faces[..1], Some(&[1]), || Ok(())).unwrap();
        assert_eq!(
            plan.weight_workspace_bytes(200),
            small.weight_workspace_bytes(200)
        );
        let all = IslandWeightPlan::new(&ids, &faces, None, || Ok(())).unwrap();
        assert!(all.weight_workspace_bytes(200) > plan.weight_workspace_bytes(200));
    }
}
