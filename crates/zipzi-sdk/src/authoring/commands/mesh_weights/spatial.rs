use super::*;

pub(super) fn chain_weights(
    bones: &[Bone<'_>],
    points: &[Vec2],
    sigma: f32,
    root_anchor_radius: f32,
    control: &ConversionControl,
) -> Result<Vec<Vec<f32>>, Status> {
    if !sigma.is_finite()
        || sigma <= 0.
        || !root_anchor_radius.is_finite()
        || root_anchor_radius < 0.
    {
        return Err(Status::error(
            "INVALID_CHAIN_WEIGHTS",
            "Expected positive sigma and a nonnegative root anchor radius",
        ));
    }
    let sigma = f64::from(sigma);
    let root = bones[0].world.origin;
    let radius = f64::from(root_anchor_radius);
    let distance = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut arc = 0.;
    let segments: Vec<_> = bones
        .iter()
        .enumerate()
        .map(|(i, bone)| {
            let start = bone.world.origin;
            let end = bones
                .get(i + 1)
                .map_or(bone.tip, |child| child.world.origin);
            let length = distance(start, end);
            let segment = (start, end, arc, length);
            arc += length;
            segment
        })
        .collect();
    if !arc.is_finite() || arc == 0. {
        return Err(Status::error(
            "INVALID_CHAIN_WEIGHTS",
            "The bone chain needs a finite positive arc length",
        ));
    }
    let centers: Vec<_> = segments
        .iter()
        .map(|&(_, _, start, length)| start + length / 2.)
        .collect();
    points
        .iter()
        .map(|point| {
            control.check()?;
            let point = [f64::from(point.x), f64::from(point.y)];
            let mut nearest = (f64::INFINITY, 0.);
            for &(a, b, arc, length) in &segments {
                let t = if length == 0. {
                    0.
                } else {
                    (((point[0] - a[0]) * ((b[0] - a[0]) / length)
                        + (point[1] - a[1]) * ((b[1] - a[1]) / length))
                        / length)
                        .clamp(0., 1.)
                };
                let projected = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                let distance = distance(point, projected);
                if distance < nearest.0 {
                    nearest = (distance, arc + t * length);
                }
            }
            let offsets: Vec<_> = centers
                .iter()
                .map(|&center| (center - nearest.1).abs())
                .collect();
            let closest = offsets.iter().copied().fold(f64::INFINITY, f64::min);
            // Shift by the largest exponent so very narrow Gaussians still normalize.
            let mut weights: Vec<_> = offsets
                .iter()
                .map(|&offset| {
                    (-0.5 * ((offset - closest) / sigma) * ((offset + closest) / sigma)).exp()
                })
                .collect();
            let sum: f64 = weights.iter().sum();
            let t = if radius > 0. {
                (distance(root, point) / radius).min(1.)
            } else {
                1.
            };
            let mobility = t * t * (3. - 2. * t);
            for weight in &mut weights {
                *weight *= mobility / sum;
            }
            weights[0] += 1. - mobility;
            Ok(weights.into_iter().map(|w| w as f32).collect())
        })
        .collect()
}

pub(super) fn transfer_weights(
    sampler: &UvSampler,
    source_ids: &[VertexId],
    source: &MeshSkinning,
    bones: &[Bone<'_>],
    target_ids: &[VertexId],
    points: &[Vec2],
    selected: Option<&HashSet<VertexId>>,
    first: bool,
    control: &ConversionControl,
) -> Result<Vec<Vec<f32>>, Status> {
    let source_vertices: HashMap<_, _> = source.vertices.iter().map(|v| (v.vertex_id, v)).collect();
    let columns: HashMap<_, _> = bones.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
    target_ids
        .iter()
        .zip(points)
        .map(|(&id, &point)| {
            control.check()?;
            let included = selected.is_none_or(|vertices| vertices.contains(&id));
            if let Some((_, samples)) = included.then(|| sampler.weights(point)).flatten() {
                let mut weights = vec![0.; bones.len()];
                for (slot, coefficient) in samples {
                    for influence in &source_vertices[&source_ids[slot]].influences {
                        weights[columns[influence.bind.bone_id.as_str()]] +=
                            coefficient * f64::from(influence.bind.weight);
                    }
                }
                let sum: f64 = weights.iter().sum();
                if sum > 0. {
                    return Ok(weights
                        .into_iter()
                        .map(|weight| (weight / sum) as f32)
                        .collect());
                }
            }
            if first || (included && selected.is_some()) {
                return Err(Status::error(
                    "OUTSIDE_WEIGHT_TRANSFER_DOMAIN",
                    format!(
                        "Target vertex {id} needs a source weight sample or an existing binding"
                    ),
                ));
            }
            Ok(Vec::new())
        })
        .collect()
}
