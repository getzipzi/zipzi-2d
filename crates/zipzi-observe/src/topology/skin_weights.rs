use super::{Canvas, HeatLayer};
use crate::{ObservationError, ObservationInput, RenderRequest, ViewMapping};
use zipzi_contract::observation::ObservationSkinWeights;
use zipzi_sdk::skin_weights::{binding, weights_for_bone, BindingKind};

#[derive(Clone, Debug, serde::Serialize)]
pub struct SkinWeightReport {
    pub mesh_id: String,
    pub bone_id: String,
    pub binding: BindingKind,
    pub parent_bone_id: Option<String>,
    pub vertex_count: usize,
    pub positive_vertices: usize,
    pub min_weight: Option<f64>,
    pub max_weight: Option<f64>,
    pub visible: bool,
}

pub(crate) fn draw_weights(
    rgba: &mut [u8],
    request: &RenderRequest,
    view: ViewMapping,
    input: &ObservationInput,
    selection: &ObservationSkinWeights,
) -> Result<SkinWeightReport, ObservationError> {
    let missing = |code: &str, id: &str| ObservationError {
        code: code.into(),
        message: id.into(),
        asset_id: None,
    };
    let mesh = input
        .document
        .mesh(&selection.mesh_id)
        .ok_or_else(|| missing("MISSING_MESH", &selection.mesh_id))?;
    if input.document.bone_record(&selection.bone_id).is_none() {
        return Err(missing("MISSING_BONE", &selection.bone_id));
    }
    let drawable = input
        .frame
        .drawables
        .iter()
        .find(|d| d.id == mesh.id)
        .ok_or_else(|| missing("MISSING_DRAWABLE", &mesh.id))?;
    let weights =
        weights_for_bone(mesh, &selection.bone_id).map_err(|s| missing(&s.code, &s.message))?;
    let visible = drawable.enabled && drawable.visible && drawable.opacity > 0.;
    let paint = !request.bones.as_ref().is_some_and(|o| o.skeleton_only);
    if paint && !weights.is_empty() && (visible || selection.include_hidden) {
        let mut canvas = Canvas {
            rgba,
            width: request.width as i32,
            height: request.height as i32,
            remaining: 64_000_000,
            labels: Default::default(),
        };
        let mut layer = HeatLayer::new(request.width as usize * request.height as usize);
        if weights.len() != drawable.positions.len() {
            return Err(missing("INVALID_SKINNING", &mesh.id));
        }
        for triangle in drawable.indices.chunks_exact(3) {
            let indices = [
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            ];
            let positions = indices.map(|i| {
                let p = drawable.positions[i];
                (
                    f64::from(p.x) * f64::from(view.scale) + f64::from(view.offset.0),
                    -f64::from(p.y) * f64::from(view.scale) + f64::from(view.offset.1),
                )
            });
            canvas.shade_triangle(positions, &mut layer, |bary| {
                let value = (0..3)
                    .map(|i| bary[i] * weights[indices[i]])
                    .sum::<f64>()
                    .clamp(0., 1.);
                let red = (255. * value).round() as u8;
                ([red, 0, 255 - red, 192], value as f32)
            })?;
        }
        layer.composite(&mut canvas)?;
    }
    let (kind, parent) = binding(mesh);
    Ok(SkinWeightReport {
        mesh_id: mesh.id.clone(),
        bone_id: selection.bone_id.clone(),
        binding: kind,
        parent_bone_id: parent.map(str::to_owned),
        vertex_count: mesh.vertex_ids.len(),
        positive_vertices: weights.iter().filter(|&&v| v > 0.).count(),
        min_weight: weights.iter().copied().reduce(f64::min),
        max_weight: weights.iter().copied().reduce(f64::max),
        visible,
    })
}
