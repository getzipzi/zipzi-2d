use super::{Canvas, HeatLayer};
use crate::{ObservationError, ObservationInput, RenderRequest, ViewMapping};
use std::collections::HashMap;
use zipzi_contract::observation::ObservationSkinWeights;
use zipzi_core::Mesh;
use zipzi_sdk::skin_weights::{
    binding, mixed_weight_rgba, weight_bone_color, weights_for_bone, BindingKind,
};

#[derive(Clone, Debug, serde::Serialize)]
pub struct WeightBone {
    pub bone_id: String,
    pub name: String,
    pub rgb: [u8; 3],
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct SkinWeightReport {
    pub mesh_id: String,
    pub bone_id: Option<String>,
    pub binding: BindingKind,
    pub parent_bone_id: Option<String>,
    pub vertex_count: usize,
    pub positive_vertices: usize,
    pub min_weight: Option<f64>,
    pub max_weight: Option<f64>,
    pub visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub palette: Option<Vec<WeightBone>>,
}

fn error(code: &str, id: &str) -> ObservationError {
    ObservationError {
        code: code.into(),
        message: id.into(),
        asset_id: None,
    }
}

#[derive(Default)]
struct MeshColors {
    rgba: Vec<[u8; 4]>,
    totals: Vec<f64>,
}

fn mesh_palette(input: &ObservationInput, mesh: &Mesh) -> Vec<WeightBone> {
    let Some(skin) = &mesh.skinning else {
        return Vec::new();
    };
    let bound = skin.referenced_bones();
    input
        .document
        .bone_order()
        .iter()
        .filter_map(|id| input.document.bone_record(id))
        .filter(|r| r.part_id.as_str() == mesh.part_id)
        .enumerate()
        .filter(|(_, r)| bound.get(r.bone.id.as_str()) == Some(&true))
        .map(|(index, r)| {
            let [_, red, green, blue] = weight_bone_color(index).to_be_bytes();
            WeightBone {
                bone_id: r.bone.id.clone(),
                name: r.bone.name.clone(),
                rgb: [red, green, blue],
            }
        })
        .collect()
}

fn vertex_colors(mesh: &Mesh, palette: &[WeightBone]) -> Result<MeshColors, ObservationError> {
    let Some(skin) = &mesh.skinning else {
        return Ok(Default::default());
    };
    let by_id: HashMap<_, _> = skin.vertices.iter().map(|v| (v.vertex_id, v)).collect();
    let slots: HashMap<_, _> = palette
        .iter()
        .enumerate()
        .map(|(i, b)| (b.bone_id.as_str(), i))
        .collect();
    let mut colors = MeshColors {
        rgba: Vec::with_capacity(mesh.vertex_ids.len()),
        totals: Vec::with_capacity(mesh.vertex_ids.len()),
    };
    let mut contributions = Vec::new();
    let mut slices = Vec::new();
    for id in &mesh.vertex_ids {
        let vertex = by_id
            .get(id)
            .ok_or_else(|| error("INVALID_SKINNING", &mesh.id))?;
        contributions.clear();
        for bind in vertex
            .influences
            .iter()
            .map(|i| &i.bind)
            .filter(|b| b.weight > 0.)
        {
            let slot = *slots
                .get(bind.bone_id.as_str())
                .ok_or_else(|| error("INVALID_SKINNING", &mesh.id))?;
            contributions.push((slot, f64::from(bind.weight)));
        }
        contributions.sort_by_key(|&(slot, _)| slot);
        let total: f64 = contributions.iter().map(|&(_, w)| w).sum();
        slices.clear();
        for group in contributions.chunk_by(|a, b| a.0 == b.0) {
            let [r, g, b] = palette[group[0].0].rgb;
            let weight: f64 = group.iter().map(|&(_, w)| w).sum();
            slices.push((u32::from_be_bytes([0, r, g, b]), (weight / total) as f32));
        }
        colors.rgba.push(mixed_weight_rgba(&slices).to_be_bytes());
        colors.totals.push(total);
    }
    Ok(colors)
}

pub(crate) fn draw_weights(
    rgba: &mut [u8],
    request: &RenderRequest,
    view: ViewMapping,
    input: &ObservationInput,
    selection: &ObservationSkinWeights,
) -> Result<SkinWeightReport, ObservationError> {
    let mesh = input
        .document
        .mesh(&selection.mesh_id)
        .ok_or_else(|| error("MISSING_MESH", &selection.mesh_id))?;
    let weights = if let Some(id) = &selection.bone_id {
        if input.document.bone_record(id).is_none() {
            return Err(error("MISSING_BONE", id));
        }
        Some(weights_for_bone(mesh, id).map_err(|s| error(&s.code, &s.message))?)
    } else {
        None
    };
    let drawable = input
        .frame
        .drawables
        .iter()
        .find(|d| d.id == mesh.id)
        .ok_or_else(|| error("MISSING_DRAWABLE", &mesh.id))?;
    if mesh.vertex_ids.len() != drawable.positions.len() {
        return Err(error("INVALID_SKINNING", &mesh.id));
    }
    let visible = drawable.enabled && drawable.visible && drawable.opacity > 0.;
    let paint = !request.bones.as_ref().is_some_and(|o| o.skeleton_only)
        && (visible || selection.include_hidden);
    let centers: Vec<_> = drawable
        .positions
        .iter()
        .map(|p| {
            (
                f64::from(p.x) * f64::from(view.scale) + f64::from(view.offset.0),
                -f64::from(p.y) * f64::from(view.scale) + f64::from(view.offset.1),
            )
        })
        .collect();
    let (palette, colors) = if weights.is_none() {
        let palette = mesh_palette(input, mesh);
        let colors = vertex_colors(mesh, &palette)?;
        (Some(palette), colors)
    } else {
        Default::default()
    };
    if paint && mesh.skinning.is_some() {
        let mut canvas = Canvas {
            rgba,
            width: request.width as i32,
            height: request.height as i32,
            remaining: 64_000_000,
            labels: Default::default(),
        };
        let mut layer = HeatLayer::new(request.width as usize * request.height as usize);
        let mut triangle = |idx: [usize; 3]| {
            canvas.shade_triangle(idx.map(|i| centers[i]), &mut layer, |bary| {
                if let Some(values) = &weights {
                    let value = (0..3)
                        .map(|j| bary[j] * values[idx[j]])
                        .sum::<f64>()
                        .clamp(0., 1.);
                    let red = (255. * value).round() as u8;
                    ([red, 0, 255 - red, 192], value as f32)
                } else {
                    let rgba = std::array::from_fn(|ch| {
                        (0..3)
                            .map(|j| bary[j] * f64::from(colors.rgba[idx[j]][ch]))
                            .sum::<f64>()
                            .round() as u8
                    });
                    (rgba, f32::from(rgba[3]))
                }
            })
        };
        if drawable.indices.is_empty() && selection.include_hidden && !visible {
            // Inactive Slot attachments keep evaluated positions but omit render indices.
            let slots: HashMap<_, _> = mesh
                .vertex_ids
                .iter()
                .enumerate()
                .map(|(i, &id)| (id, i))
                .collect();
            for ids in &mesh.triangles {
                triangle(ids.map(|id| slots[&id]))?;
            }
        } else {
            for t in drawable.indices.chunks_exact(3) {
                triangle([t[0] as usize, t[1] as usize, t[2] as usize])?;
            }
        }
        layer.composite(&mut canvas)?;
    }
    let (kind, parent) = binding(mesh);
    let totals = weights.as_deref().unwrap_or(&colors.totals);
    Ok(SkinWeightReport {
        mesh_id: mesh.id.clone(),
        bone_id: selection.bone_id.clone(),
        binding: kind,
        parent_bone_id: parent.map(str::to_owned),
        vertex_count: mesh.vertex_ids.len(),
        positive_vertices: totals.iter().filter(|&&w| w > 0.).count(),
        min_weight: totals.iter().copied().reduce(f64::min),
        max_weight: totals.iter().copied().reduce(f64::max),
        visible,
        palette,
    })
}
