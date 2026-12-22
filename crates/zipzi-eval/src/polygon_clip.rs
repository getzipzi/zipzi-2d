use std::sync::Arc;
use zipzi_contract::{
    evaluation::DrawableFrame,
    model::{Status, Vec2, OFFSCREEN_BUDGET_BYTES},
};

/// Clip only the snapshot sent to the renderer. Editor and SDK geometry keep their vertex IDs.
pub fn clip_render_geometry(mut frame: Arc<DrawableFrame>) -> Result<Arc<DrawableFrame>, Status> {
    if frame.polygon_clips.is_empty() {
        return Ok(frame);
    }
    let output = Arc::make_mut(&mut frame);
    let clips = std::mem::take(&mut output.polygon_clips);
    let mut remaining_vertices = OFFSCREEN_BUDGET_BYTES as usize / 32;
    for clip in clips {
        let polygon = Polygon::new(clip.vertices, clip.convex, clip.inverse)?;
        for index in clip.drawables {
            let drawable = output
                .drawables
                .get_mut(index)
                .ok_or_else(|| Status::error("INVALID_CLIPPING", "Unknown clipped drawable"))?;
            if drawable.indices.is_empty() || polygon.is_identity() {
                continue;
            }
            let (positions, uvs, indices) = polygon.clip(
                &drawable.positions,
                &drawable.uvs,
                &drawable.indices,
                &mut remaining_vertices,
            )?;
            drawable.positions = positions;
            drawable.uvs = uvs.into();
            drawable.indices = indices.into();
        }
    }
    Ok(frame)
}

pub struct Polygon {
    inverse: bool,
    polygons: Vec<Vec<Vec2>>,
}
impl Polygon {
    pub fn new(vertices: Vec<Vec2>, convex: bool, inverse: bool) -> Result<Self, Status> {
        Ok(Self {
            inverse,
            polygons: convex_pieces(vertices, convex || inverse)?,
        })
    }
    pub fn is_identity(&self) -> bool {
        self.inverse && self.polygons.is_empty()
    }
    pub fn clip(
        &self,
        input: &[Vec2],
        texcoords: &[Vec2],
        triangles: &[u32],
        remaining_vertices: &mut usize,
    ) -> Result<(Vec<Vec2>, Vec<Vec2>, Vec<u32>), Status> {
        let (mut positions, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        let mut emit = |polygon: &[Vertex]| -> Result<(), Status> {
            if polygon.len() < 3 {
                return Ok(());
            }
            *remaining_vertices = remaining_vertices
                .checked_sub(polygon.len())
                .ok_or_else(|| Status::error("CLIPPING_BUDGET_EXCEEDED", "polygon"))?;
            let first = positions.len() as u32;
            positions.extend(polygon.iter().map(|p| p.position));
            uvs.extend(polygon.iter().map(|p| p.uv));
            for i in 1..polygon.len() as u32 - 1 {
                indices.extend([first, first + i, first + i + 1]);
            }
            Ok(())
        };
        let (mut inside, mut next, mut outside) = (Vec::new(), Vec::new(), Vec::new());
        for triangle in triangles.chunks_exact(3) {
            for polygon in &self.polygons {
                inside.clear();
                for &index in triangle {
                    let i = index as usize;
                    let invalid = || Status::error("INVALID_CLIPPING", "polygon");
                    inside.push(Vertex {
                        position: *input.get(i).ok_or_else(invalid)?,
                        uv: *texcoords.get(i).ok_or_else(invalid)?,
                    });
                }
                for (&a, &b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
                    split(
                        &inside,
                        a,
                        b,
                        &mut next,
                        self.inverse.then_some(&mut outside),
                    );
                    if self.inverse {
                        emit(&outside)?;
                    }
                    std::mem::swap(&mut inside, &mut next);
                    if inside.len() < 3 {
                        break;
                    }
                }
                if !self.inverse {
                    emit(&inside)?;
                }
            }
        }
        Ok((positions, uvs, indices))
    }
}

#[derive(Clone, Copy)]
struct Vertex {
    position: Vec2,
    uv: Vec2,
}

fn cross(a: Vec2, b: Vec2, p: Vec2) -> f64 {
    let [ax, ay, bx, by, px, py] = [a.x, a.y, b.x, b.y, p.x, p.y].map(f64::from);
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

fn split(
    polygon: &[Vertex],
    a: Vec2,
    b: Vec2,
    inside: &mut Vec<Vertex>,
    mut outside: Option<&mut Vec<Vertex>>,
) {
    inside.clear();
    if let Some(output) = &mut outside {
        output.clear();
    }
    let Some(&last) = polygon.last() else { return };
    let mut previous = last;
    let mut before = cross(a, b, previous.position);
    for &vertex in polygon {
        let after = cross(a, b, vertex.position);
        if (before > 0. && after < 0.) || (before < 0. && after > 0.) {
            let t = before / (before - after);
            let lerp = |a: Vec2, b: Vec2| {
                let scalar = |a: f32, b: f32| (f64::from(a) * (1. - t) + f64::from(b) * t) as f32;
                Vec2::new(scalar(a.x, b.x), scalar(a.y, b.y))
            };
            let edge = Vertex {
                position: lerp(previous.position, vertex.position),
                uv: lerp(previous.uv, vertex.uv),
            };
            inside.push(edge);
            if let Some(output) = &mut outside {
                output.push(edge);
            }
        }
        if after >= 0. {
            inside.push(vertex);
        }
        if after <= 0. {
            if let Some(output) = &mut outside {
                output.push(vertex);
            }
        }
        previous = vertex;
        before = after;
    }
}

fn convex_pieces(mut points: Vec<Vec2>, use_hull: bool) -> Result<Vec<Vec<Vec2>>, Status> {
    if points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err(Status::error("INVALID_CLIPPING", "Nonfinite clip polygon"));
    }
    // The official runtime makes convex and inverse attachments convex before clipping.
    if use_hull {
        points.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        points.dedup();
        let half = |points: &mut dyn Iterator<Item = Vec2>| {
            let mut hull = Vec::new();
            for point in points {
                while hull.len() >= 2
                    && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0.
                {
                    hull.pop();
                }
                hull.push(point);
            }
            hull.pop();
            hull
        };
        let mut hull = half(&mut points.iter().copied());
        hull.extend(half(&mut points.iter().rev().copied()));
        return Ok((hull.len() >= 3).then_some(hull).into_iter().collect());
    }

    points.dedup();
    if points.first() == points.last() {
        points.pop();
    }
    let Some(&origin) = points.first() else {
        return Ok(Vec::new());
    };
    let area: f64 = points
        .windows(2)
        .map(|edge| cross(origin, edge[0], edge[1]))
        .sum();
    if area == 0. {
        return Ok(Vec::new());
    }
    if area < 0. {
        points.reverse();
    }
    let mut pieces = Vec::new();
    loop {
        let n = points.len();
        if n <= 3
            || (0..n).all(|i| cross(points[i], points[(i + 1) % n], points[(i + 2) % n]) >= 0.)
        {
            if n >= 3 {
                pieces.push(points);
            }
            return Ok(pieces);
        }
        let mut ear = None;
        for i in 0..n {
            let prev = (i + n - 1) % n;
            let next = (i + 1) % n;
            let [a, b, c] = [points[prev], points[i], points[next]];
            let turn = cross(a, b, c);
            if turn == 0.
                && b.x >= a.x.min(c.x)
                && b.x <= a.x.max(c.x)
                && b.y >= a.y.min(c.y)
                && b.y <= a.y.max(c.y)
            {
                ear = Some(i);
                break;
            }
            if turn > 0.
                && points.iter().enumerate().all(|(j, &p)| {
                    j == prev
                        || j == i
                        || j == next
                        || cross(a, b, p) < 0.
                        || cross(b, c, p) < 0.
                        || cross(c, a, p) < 0.
                })
            {
                pieces.push(vec![a, b, c]);
                ear = Some(i);
                break;
            }
        }
        // A deformed polygon can self-intersect. Retain only the pieces with a well-defined interior.
        let Some(ear) = ear else { return Ok(pieces) };
        points.remove(ear);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::evaluation::Drawable;

    #[test]
    fn clip_concave_and_inverse_geometry_preserves_uvs_and_authoring_vertices() {
        let original = Drawable {
            positions: vec![Vec2::new(0., 0.), Vec2::new(3., 0.), Vec2::new(0., 3.)],
            uvs: Arc::from([Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)]),
            indices: Arc::from([0, 1, 2]),
            ..Default::default()
        };
        // The L fits inside the triangle and covers three unit squares.
        let points = [[0., 0.], [2., 0.], [2., 1.], [1., 1.], [1., 2.], [0., 2.]];
        for (inverse, expected) in [(false, 3.), (true, 1.)] {
            let mut frame = DrawableFrame {
                drawables: vec![original.clone(), original.clone()],
                ..Default::default()
            };
            frame
                .polygon_clips
                .push(zipzi_contract::evaluation::PolygonClip {
                    vertices: points
                        .into_iter()
                        .rev()
                        .map(|[x, y]| Vec2::new(x, y))
                        .collect(),
                    convex: false,
                    inverse,
                    drawables: vec![0],
                });
            let frame = Arc::new(frame);
            let output = clip_render_geometry(frame.clone()).unwrap();
            assert_eq!(frame.drawables[0], original);
            assert_eq!(output.drawables[1], original);
            let mesh = &output.drawables[0];
            let area: f64 = mesh
                .indices
                .chunks_exact(3)
                .map(|t| {
                    cross(
                        mesh.positions[t[0] as usize],
                        mesh.positions[t[1] as usize],
                        mesh.positions[t[2] as usize],
                    ) / 2.
                })
                .sum();
            assert!((area - expected).abs() < 1e-6, "{area} vs {expected}");
            for (point, uv) in mesh.positions.iter().zip(mesh.uvs.iter()) {
                assert!((point.x / 3. - uv.x).abs() < 1e-6);
                assert!((point.y / 3. - uv.y).abs() < 1e-6);
            }
        }
    }
}
