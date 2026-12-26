use zipzi_eval::model::RenderFrameView as Frame;
use zipzi_rust::DrawableFrame;

pub const XY_TOLERANCE: f32 = 0.001;

/// Return the maximum absolute component error over all submitted vertices.
pub fn compare(a: Frame<'_>, b: &DrawableFrame, source_textures: &[usize]) -> Result<f32, String> {
    let mut max_error = 0.0f32;
    let mut expected: Vec<_> = b
        .drawables
        .iter()
        .enumerate()
        .filter(|(_, d)| d.renderable && d.enabled && d.visible && d.opacity > 0.)
        .collect();
    expected.sort_by_key(|(_, d)| d.render_order);
    if a.draws().len() != expected.len() {
        return Err(format!("draws {} vs {}", a.draws().len(), expected.len()));
    }
    for (draw, (i, d)) in a.draws().zip(expected) {
        macro_rules! equal {
            ($a:expr,$b:expr) => {
                if $a != $b {
                    return Err(format!("mesh {i} {}", stringify!($a)));
                }
            };
        }
        equal!(draw.mesh, i);
        equal!(
            source_textures
                .get(draw.texture)
                .copied()
                .unwrap_or(draw.texture),
            d.texture_slot as usize
        );
        equal!(draw.uvs, d.uvs.as_ref());
        equal!(draw.indices, d.indices.as_ref());
        equal!(draw.blend_mode, d.blend_mode);
        equal!(draw.raw_blend_mode, d.raw_blend_mode);
        equal!(draw.texture_repeat, d.texture_repeat);
        equal!(draw.double_sided, d.double_sided);
        equal!(draw.appearance.opacity, d.opacity);
        equal!(draw.appearance.multiply, d.multiply_color[..3]);
        equal!(draw.appearance.screen, d.screen_color[..3]);
        equal!(draw.dark_color, d.dark_color);
        equal!(draw.positions.len(), d.positions.len());
        for (j, (p, q)) in draw.positions.iter().zip(&d.positions).enumerate() {
            let dx = (p.x - q.x).abs();
            let dy = (p.y - q.y).abs();
            max_error = max_error.max(dx).max(dy);
            if !(dx < XY_TOLERANCE && dy < XY_TOLERANCE) {
                return Err(format!("mesh {i} vertex {j}: {p:?} vs {q:?}"));
            }
        }
    }
    Ok(max_error)
}
#[allow(dead_code)]
pub fn check(a: Frame<'_>, b: &DrawableFrame) {
    compare(a, b, &[]).unwrap();
}
