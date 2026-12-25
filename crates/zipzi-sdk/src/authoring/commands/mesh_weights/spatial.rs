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

pub(super) struct WeightTransfer<'a> {
    sampler: UvSampler,
    mesh: &'a Mesh,
    vertices: HashMap<VertexId, &'a MeshSkinVertex>,
    authored: Vec<Vec2>,
}

pub(super) struct TransferSample {
    pub weights: Vec<f32>,
    pub locals: Vec<Option<Vec2>>,
}

impl<'a> WeightTransfer<'a> {
    pub fn new(
        mesh: &'a Mesh,
        skin: &'a MeshSkinning,
        points: &[Vec2],
        authored: Vec<Vec2>,
    ) -> Self {
        Self {
            sampler: UvSampler::from_channels(&mesh.vertex_ids, points, &mesh.triangles),
            mesh,
            vertices: skin.vertices.iter().map(|v| (v.vertex_id, v)).collect(),
            authored,
        }
    }

    pub fn same_reference(&self, reference: Option<[f64; 6]>) -> bool {
        self.mesh.skinning.as_ref().unwrap().reference == reference
    }
    pub fn sample(
        &self,
        point: Vec2,
        target_delta: [f64; 2],
        bones: &[Bone<'_>],
        columns: &HashMap<&str, usize>,
    ) -> Result<Option<TransferSample>, Status> {
        let Some((_, samples)) = self.sampler.weights(point) else {
            return Ok(None);
        };
        let mut sums = vec![(0., [0.; 2]); bones.len()];
        for (slot, coefficient) in samples {
            let base = self.mesh.base_positions[slot];
            let authored = self.authored[slot];
            // The evaluator adds each mesh's authored shape displacement to its bind points.
            let source = self.mesh.skinning.as_ref().unwrap().model_delta([
                f64::from(authored.x) - f64::from(base.x),
                f64::from(authored.y) - f64::from(base.y),
            ]);
            let delta = [source[0] - target_delta[0], source[1] - target_delta[1]];
            for influence in &self.vertices[&self.mesh.vertex_ids[slot]].influences {
                let bind = &influence.bind;
                let weight = coefficient * f64::from(bind.weight);
                if weight == 0. {
                    continue;
                }
                let b = columns[bind.bone_id.as_str()];
                let offset = if delta == [0.; 2] {
                    delta
                } else {
                    bones[b]
                        .bind
                        .inverse_vector(delta)
                        .ok_or_else(|| Status::error("SINGULAR_BIND_BASIS", bones[b].id))?
                };
                let (total, local) = &mut sums[b];
                *total += weight;
                local[0] += weight * (f64::from(bind.local.x) + offset[0]);
                local[1] += weight * (f64::from(bind.local.y) + offset[1]);
            }
        }
        if sums.iter().all(|(weight, _)| *weight == 0.) {
            return Ok(None);
        }
        let (weights, locals) = sums
            .into_iter()
            .map(|(weight, local)| {
                let point = (weight > 0.)
                    .then(|| Vec2::new((local[0] / weight) as f32, (local[1] / weight) as f32));
                (weight as f32, point)
            })
            .unzip();
        Ok(Some(TransferSample { weights, locals }))
    }
}
