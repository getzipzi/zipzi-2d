//! Bone weighting in stable mesh vertex order. Distances use model-space units.
use super::{
    skin_vertex, BoneInfluence, BoneWorld, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
};
use crate::{Status, Vec2, VertexId};
use std::collections::{HashMap, HashSet};

pub fn bone_weight(vertex: &MeshSkinVertex, bone: &str) -> f32 {
    vertex
        .influences
        .iter()
        .filter(|i| i.bind.bone_id == bone)
        .map(|i| i.bind.weight)
        .sum()
}

/// Append missing influences in bone order. Prefer IDs above the existing
/// maximum, then fill holes from zero if that maximum reaches u32::MAX.
pub fn append_bind_points<'a>(
    vertex: &mut MeshSkinVertex,
    points: impl IntoIterator<Item = Result<(&'a str, Vec2), Status>>,
) -> Result<(), Status> {
    let mut points = points.into_iter().peekable();
    if points.peek().is_none() {
        return Ok(());
    }
    let mut next = vertex
        .influences
        .iter()
        .map(|i| i.id)
        .max()
        .map_or(Some(0), |n| n.checked_add(1));
    let mut occupied = None;
    let mut gap = 0;
    for point in points {
        let (bone, local) = point?;
        let id = if let Some(id) = next {
            next = id.checked_add(1);
            id
        } else {
            let used = occupied.get_or_insert_with(|| {
                vertex
                    .influences
                    .iter()
                    .map(|i| i.id)
                    .collect::<HashSet<_>>()
            });
            while used.contains(&gap) {
                gap = gap.checked_add(1).ok_or_else(|| {
                    Status::error("INFLUENCE_ID_LIMIT", "Vertex has no free influence ID")
                })?;
            }
            let id = gap;
            gap += 1; // u32::MAX is already occupied on this path.
            id
        };
        vertex.influences.push(MeshSkinInfluence {
            id,
            bind: BoneInfluence {
                bone_id: bone.to_owned(),
                local,
                weight: 0.,
            },
        });
    }
    Ok(())
}

pub fn append_bind_point(
    vertex: &mut MeshSkinVertex,
    bone: &str,
    local: Vec2,
) -> Result<(), Status> {
    append_bind_points(vertex, [Ok((bone, local))])
}

/// Prepare bind points in the unconstrained setup pose when a stroke first
/// introduces a bone to a skinned mesh. Empty strokes discard this candidate.
pub fn bind_unbound_bone(
    skin: &mut MeshSkinning,
    bone: &str,
    worlds: &HashMap<String, BoneWorld>,
) -> Result<(), Status> {
    let lookup = |id: &str| {
        worlds
            .get(id)
            .ok_or_else(|| Status::error("MISSING_BONE", id))
    };
    let target = lookup(bone)?;
    let mut locals = Vec::with_capacity(skin.vertices.len());
    for v in &skin.vertices {
        if v.influences.iter().any(|i| i.bind.bone_id == bone) {
            return Err(Status::error("BONE_ALREADY_BOUND", bone));
        }
        for influence in &v.influences {
            lookup(&influence.bind.bone_id)?;
        }
        let p = skin_vertex(
            v.influences
                .iter()
                .map(|i| (&worlds[&i.bind.bone_id], i.bind.local, i.bind.weight)),
        );
        locals.push(bind_local(target, target, p, [0.; 2])?);
    }
    for (v, local) in skin.vertices.iter_mut().zip(locals) {
        append_bind_point(v, bone, local)?;
    }
    Ok(())
}

/// Set an absolute per-bone weight, keeping influence IDs and bind coordinates.
/// A bone with positive total weight retains its intra-bone proportions.
pub fn assign_weight(v: &mut MeshSkinVertex, bone: &str, target: f32) -> Result<(), Status> {
    if !target.is_finite() {
        return Err(Status::error("NON_FINITE", "Bone weight must be finite"));
    }
    let target = target.clamp(0., 1.);
    let previous = bone_weight(v, bone);
    let remainder: f32 = v
        .influences
        .iter()
        .filter(|i| i.bind.bone_id != bone)
        .map(|i| i.bind.weight)
        .sum();
    if previous == target {
        return Ok(());
    }
    // With no positive remainder, redistribution is unambiguous only when
    // all other bind points belong to one bone.
    let recipient = if remainder == 0. && target < 1. {
        let mut others = v
            .influences
            .iter()
            .enumerate()
            .filter(|(_, i)| i.bind.bone_id != bone);
        match others.next() {
            Some((index, first)) if others.all(|(_, i)| i.bind.bone_id == first.bind.bone_id) => Some(index),
            _ => return Err(Status::error("WEIGHT_REMAINDER_UNASSIGNED", format!(
                "Vertex {}: set a receiving bone's weight before lowering the full weight of {bone}",
                v.vertex_id
            ))),
        }
    } else {
        None
    };
    let first = match v.influences.iter().position(|i| i.bind.bone_id == bone) {
        Some(i) => i,
        None => {
            append_bind_point(v, bone, Vec2::default())?;
            v.influences.len() - 1
        }
    };
    for (index, i) in v.influences.iter_mut().enumerate() {
        i.bind.weight = if i.bind.bone_id == bone {
            proportion(i.bind.weight, previous, index == first) * target
        } else {
            proportion(i.bind.weight, remainder, recipient == Some(index)) * (1. - target)
        };
    }
    Ok(())
}

pub fn proportion(weight: f32, sum: f32, first: bool) -> f32 {
    if sum > 0. {
        weight / sum
    } else {
        f32::from(first)
    }
}

/// Current model position minus the shape displacement contributed by the
/// evaluator in bind-bone coordinates.
pub fn bind_local(
    world: &BoneWorld,
    reference: &BoneWorld,
    point: Vec2,
    delta: [f64; 2],
) -> Result<Vec2, Status> {
    let singular = || {
        Status::error(
            "SINGULAR_BONE",
            "Cannot record a bind point in a singular bone basis",
        )
    };
    let [x, y] = world
        .inverse_point([point.x.into(), point.y.into()])
        .ok_or_else(singular)?;
    let [dx, dy] = if delta == [0.; 2] {
        delta
    } else {
        reference.inverse_vector(delta).ok_or_else(singular)?
    };
    let local = Vec2::new((x - dx) as f32, (y - dy) as f32);
    if !local.x.is_finite() || !local.y.is_finite() {
        return Err(Status::error(
            "NON_FINITE",
            "Bind point exceeds coordinate precision",
        ));
    }
    Ok(local)
}

/// Inverse squared distance to each finite bone segment, regularized by 5%
/// of the global mean edge length and smoothed once over triangle neighbors.
/// Rows follow vertex order and columns follow the caller's bone order.
pub fn automatic_weights(
    vertices: &[VertexId],
    points: &[Vec2],
    triangles: &[[VertexId; 3]],
    segments: &[([f64; 2], [f64; 2])],
) -> Result<Vec<Vec<f32>>, Status> {
    automatic_weights_with_control(vertices, points, triangles, segments, || Ok(()))
}

/// Interruptible form used by Draft jobs. A failed check discards the partial tables.
pub fn automatic_weights_with_control(
    vertices: &[VertexId],
    points: &[Vec2],
    triangles: &[[VertexId; 3]],
    segments: &[([f64; 2], [f64; 2])],
    mut check: impl FnMut() -> Result<(), Status>,
) -> Result<Vec<Vec<f32>>, Status> {
    if points.len() != vertices.len()
        || segments.is_empty()
        || points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite())
        || segments
            .iter()
            .any(|(a, b)| a.iter().chain(b).any(|x| !x.is_finite()))
    {
        return Err(Status::error(
            "INVALID_WEIGHT_INPUT",
            "Expected finite points and bone segments",
        ));
    }
    let slots: HashMap<_, _> = vertices
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();
    if slots.len() != vertices.len() {
        return Err(Status::error("DUPLICATE_VERTEX", "Repeated mesh vertex ID"));
    }
    let mut adjacent = vec![Vec::new(); vertices.len()];
    for tri in triangles {
        check()?;
        for i in 0..3 {
            let a = slots
                .get(&tri[i])
                .ok_or_else(|| Status::error("MISSING_VERTEX", tri[i].to_string()))?;
            let b = slots
                .get(&tri[(i + 1) % 3])
                .ok_or_else(|| Status::error("MISSING_VERTEX", tri[(i + 1) % 3].to_string()))?;
            adjacent[*a].push(*b);
            adjacent[*b].push(*a);
        }
    }
    let mut length = 0.;
    let mut count = 0usize;
    for (slot, neighbors) in adjacent.iter_mut().enumerate() {
        neighbors.sort_unstable();
        neighbors.dedup();
        for &other in neighbors.iter() {
            let a = points[slot];
            let b = points[other];
            length += (f64::from(a.x) - f64::from(b.x)).hypot(f64::from(a.y) - f64::from(b.y));
        }
        count += neighbors.len();
    }
    let regularizer = (0.05 * length / count.max(1) as f64).powi(2).max(1e-20);
    let mut seeds = Vec::with_capacity(points.len());
    for p in points {
        check()?;
        let mut row = Vec::with_capacity(segments.len());
        for &(origin, end) in segments {
            let dx = end[0] - origin[0];
            let dy = end[1] - origin[1];
            let x = f64::from(p.x) - origin[0];
            let y = f64::from(p.y) - origin[1];
            let squared = dx * dx + dy * dy;
            let t = if squared == 0. {
                0.
            } else {
                ((x * dx + y * dy) / squared).clamp(0., 1.)
            };
            row.push(1. / ((x - t * dx).powi(2) + (y - t * dy).powi(2) + regularizer));
        }
        let sum: f64 = row.iter().sum();
        if !sum.is_finite() || sum <= 0. {
            return Err(Status::error(
                "INVALID_WEIGHT_INPUT",
                "Distance exceeds supported precision",
            ));
        }
        row.iter_mut().for_each(|v| *v /= sum);
        seeds.push(row);
    }
    seeds
        .iter()
        .zip(adjacent)
        .map(|(row, neighbors)| {
            check()?;
            Ok(row
                .iter()
                .enumerate()
                .map(|(b, &w)| {
                    if neighbors.is_empty() {
                        w as f32
                    } else {
                        let mean = neighbors.iter().map(|&i| seeds[i][b]).sum::<f64>()
                            / neighbors.len() as f64;
                        (0.85 * w + 0.15 * mean) as f32
                    }
                })
                .collect())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_rebind_accounts_for_shape_displacement_once() {
        let current = BoneWorld {
            origin: [12., -9.],
            x_axis: [0., 3.],
            y_axis: [-2., 0.],
        };
        let bind = BoneWorld {
            origin: [7., 1.],
            x_axis: [2., 0.],
            y_axis: [0., 4.],
        };
        let point = Vec2::new(20., 3.);
        let delta = [6., -8.];
        let local = bind_local(&current, &bind, point, delta).unwrap();
        let shape = bind.inverse_vector(delta).unwrap();
        assert_eq!(
            current.point([f64::from(local.x) + shape[0], f64::from(local.y) + shape[1]]),
            [20., 3.]
        );
    }
    #[test]
    fn disconnected_islands_share_distance_scale_but_only_smooth_across_their_own_edges() {
        let points = [
            Vec2::new(0., 0.),
            Vec2::new(2., 0.),
            Vec2::new(0., 2.),
            Vec2::new(2., 0.),
            Vec2::new(4., 0.),
            Vec2::new(4., 2.),
        ];
        let bones = [([0., 0.], [0., 2.]), ([4., 0.], [4., 2.])];
        let both = automatic_weights(
            &[0, 1, 2, 3, 4, 5],
            &points,
            &[[0, 1, 2], [3, 4, 5]],
            &bones,
        )
        .unwrap();
        let left = automatic_weights(&[0, 1, 2], &points[..3], &[[0, 1, 2]], &bones).unwrap();
        assert_eq!(both[..3], left);
        assert!(both[1][0] > both[3][0]);
        assert!(both[0][1] > 0. && both[4][0] > 0.);
    }

    #[test]
    fn adjacent_triangle_and_isolated_vertex() {
        let points = [
            Vec2::new(0., 0.),
            Vec2::new(2., 0.),
            Vec2::new(0., 2.),
            Vec2::new(1., 1.),
        ];
        let segments = [([0., 0.], [0., 2.]), ([2., 0.], [2., 2.])];
        let solve = |triangles: &[[u32; 3]]| {
            automatic_weights(&[7, 2, 9, 1], &points, triangles, &segments).unwrap()
        };
        let out = solve(&[[7, 2, 9]]);
        assert_eq!(out, solve(&[[7, 2, 9], [9, 2, 7]]));
        for (row, expected) in out.iter().zip([0.922265, 0.152252, 0.922265, 0.5]) {
            assert!((row[0] - expected).abs() < 1e-6);
            assert!((row[0] + row[1] - 1.).abs() < 1e-6);
        }
        let zero = automatic_weights(&[1], &points[..1], &[], &[([0.; 2], [0.; 2]); 2]).unwrap();
        assert_eq!(zero, vec![vec![0.5, 0.5]]);
    }
}
