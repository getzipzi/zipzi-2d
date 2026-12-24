use super::regions::{invalid, ResolvedRegion};
use serde::Deserialize;
use zipzi_core::skeleton::{skin_vertex, Bone, BoneInfluence, BoneWorld, WeightedVertex};
use zipzi_core::{Status, Vec2, VertexId};

// Some binary Spine exports round an almost-zero influence below zero.
// Bound the correction per vertex, including the original normalization error.
const WEIGHT_ROUNDOFF: f64 = 1e-4;

pub(super) struct Geometry {
    pub positions: Vec<Vec2>,
    pub uvs: Vec<Vec2>,
    pub triangles: Vec<[VertexId; 3]>,
    pub weights: Option<Vec<WeightedVertex>>,
}

#[derive(Clone, Deserialize)]
pub(super) struct MeshData {
    uvs: Option<Vec<f32>>,
    triangles: Option<Vec<u32>>,
    vertices: Option<Vec<f64>>,
    #[serde(alias = "parent")]
    pub(super) source: Option<String>,
}

impl MeshData {
    pub(super) fn geometry(
        &self,
        path: &str,
        region: &ResolvedRegion,
        bones: &[Bone],
        bind_worlds: &[BoneWorld],
    ) -> Result<Geometry, Status> {
        if self.source.is_some() {
            return Err(Status::error(
                "UNSUPPORTED_SPINE_FEATURE",
                format!("{path}: linked mesh"),
            ));
        }
        let uv = self
            .uvs
            .as_deref()
            .ok_or_else(|| invalid(path, "missing mesh UVs"))?;
        let (pairs, tail) = uv.as_chunks::<2>();
        if !tail.is_empty() || pairs.len() > i32::MAX as usize {
            return Err(invalid(path, "invalid mesh UV count"));
        }
        let [l, b, r, t] = region.trim_bounds;
        if !region.trim_bounds.iter().all(|x| (0.0..=1.0).contains(x)) || l >= r || b >= t {
            return Err(invalid(path, "invalid mesh atlas trim bounds"));
        }
        // Source UVs cover the original untrimmed image (V down). The page
        // corners include packing rotation; UVs outside the trimmed rectangle extrapolate.
        let [bl, br, _, tl] = region.uvs;
        let uvs = pairs
            .iter()
            .map(|&[u, v]| {
                let x = (u - l) / (r - l);
                let y = (1. - v - b) / (t - b);
                Vec2::new(
                    bl.x + x * (br.x - bl.x) + y * (tl.x - bl.x),
                    bl.y + x * (br.y - bl.y) + y * (tl.y - bl.y),
                )
            })
            .collect();
        let indices = self
            .triangles
            .as_deref()
            .ok_or_else(|| invalid(path, "missing mesh triangles"))?;
        let (faces, tail) = indices.as_chunks::<3>();
        if !tail.is_empty() || indices.iter().any(|&i| i as usize >= pairs.len()) {
            return Err(invalid(path, "invalid triangle indices"));
        }
        // Native vertex IDs start at one. Keep source vertex order and winding.
        let triangles = faces.iter().map(|face| face.map(|i| i + 1)).collect();
        let (positions, weights) = self.vertices(path, pairs.len(), bones, bind_worlds)?;
        Ok(Geometry {
            positions,
            uvs,
            triangles,
            weights,
        })
    }
    pub(super) fn vertices(
        &self,
        path: &str,
        count: usize,
        bones: &[Bone],
        bind_worlds: &[BoneWorld],
    ) -> Result<(Vec<Vec2>, Option<Vec<WeightedVertex>>), Status> {
        let raw = self
            .vertices
            .as_deref()
            .ok_or_else(|| invalid(path, "missing mesh vertices"))?;
        if count > raw.len() || count > i32::MAX as usize {
            return Err(invalid(path, "invalid vertex count"));
        }
        let mut positions = Vec::with_capacity(count);
        let weights = if raw.len() == count * 2 {
            positions.extend(
                raw.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&[x, y]| Vec2::new(x as f32, y as f32)),
            );
            None
        } else {
            let mut remaining = raw;
            let mut weights = Vec::with_capacity(count);
            for i in 0..count {
                let (&count, rest) = remaining
                    .split_first()
                    .ok_or_else(|| invalid(path, "missing influence count"))?;
                if count.fract() != 0. || count < 1. || count > (rest.len() / 4) as f64 {
                    return Err(invalid(path, "invalid influence count or truncated vertex"));
                }
                let (influence_data, next) = rest.split_at(count as usize * 4);
                remaining = next;
                let records = influence_data.as_chunks::<4>().0;
                let mut influences = Vec::with_capacity(records.len());
                let mut negative_mass = 0.;
                for &[index, x, y, w] in records {
                    if index.fract() != 0. || index < 0. || index >= bones.len() as f64 {
                        return Err(invalid(path, "invalid influence bone index"));
                    }
                    let local = Vec2::new(x as f32, y as f32);
                    let bone = &bones[index as usize];
                    if !local.x.is_finite() || !local.y.is_finite() {
                        return Err(invalid(
                            path,
                            &format!(
                                "vertex {i}, bone {}: invalid bind coordinates ({x}, {y})",
                                bone.name
                            ),
                        ));
                    }
                    negative_mass += (-w).max(0.);
                    if negative_mass > WEIGHT_ROUNDOFF || !(w as f32).is_finite() {
                        return Err(invalid(
                            path,
                            &format!("vertex {i}, bone {}: invalid bind weight {w}", bone.name),
                        ));
                    }
                    influences.push(BoneInfluence {
                        bone_id: bone.id.clone(),
                        local,
                        weight: w.max(0.) as f32,
                    });
                }
                if negative_mass > 0. {
                    let total: f64 = records.iter().map(|r| r[3]).sum();
                    if (total - 1.).abs() > WEIGHT_ROUNDOFF {
                        return Err(invalid(
                            path,
                            &format!(
                                "vertex {i}: negative bind weight with unnormalized sum {total}"
                            ),
                        ));
                    }
                    // Keep slots (including zero weights) in source order for deform keys.
                    let positive = total + negative_mass;
                    for (influence, record) in influences.iter_mut().zip(records) {
                        influence.weight = (record[3].max(0.) / positive) as f32;
                    }
                }
                positions.push(skin_vertex(records.iter().zip(&influences).map(
                    |(record, i)| (&bind_worlds[record[0] as usize], i.local, i.weight),
                )));
                weights.push(WeightedVertex {
                    vertex_id: i as VertexId + 1,
                    influences,
                });
            }
            if !remaining.is_empty() {
                return Err(invalid(path, "trailing weighted vertex data"));
            }
            Some(weights)
        };
        Ok((positions, weights))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_weight_roundoff_keeps_deform_indices_and_rejects_bad_weights() {
        let bones =
            crate::read_bone_tree(r#"{"skeleton":{"spine":"3.8.99"},"bones":[{"name":"root"}]}"#)
                .unwrap();
        let bind = [BoneWorld::skin_reference([0., 0., 1., 0., 0., 1.])];
        let decode = |a, b, c| {
            let mesh = MeshData {
                vertices: Some(vec![3., 0., 2., 0., a, 0., 30., 0., b, 0., 0., 2., c]),
                triangles: None,
                uvs: None,
                source: None,
            };
            mesh.vertices("mesh", 1, &bones, &bind)
        };
        let (points, weights) = decode(0.25, -0.00004, 0.75004).unwrap();
        let weights = weights.unwrap();
        let row = &weights[0].influences;
        assert_eq!(row.len(), 3);
        assert_eq!(row[1].weight, 0.);
        assert_eq!(row[1].local.x, 30.);
        assert!((row[0].weight - 0.25 / 1.00004).abs() < 1e-7);
        assert!((row[0].weight + row[2].weight - 1.).abs() < 1e-7);
        assert_eq!(points[0], Vec2::new(2. * row[0].weight, 2. * row[2].weight));
        // Existing nonnegative, non-unit source weights are significant.
        assert_eq!(decode(0.25, 0., 0.5).unwrap().0[0], Vec2::new(0.5, 1.));
        for bad in [
            decode(1.01, -0.01, 0.),
            decode(0.5, -0.00004, 0.),
            decode(1.00012, -0.00006, -0.00006),
            decode(1., f64::NAN, 0.),
        ] {
            let error = bad.unwrap_err();
            assert_eq!(error.code, "INVALID_SPINE");
            assert!(error.message.contains("vertex 0"));
        }
    }
}
