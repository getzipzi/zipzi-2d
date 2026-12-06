//! Pixel coverage sampling and hit order through masks and offscreen compositing.
use super::geometry::barycentric;
use super::{CanvasScene, PICK_ALPHA};
use crate::ModelPoint;
use std::collections::HashMap;
use zipzi_core::{DrawableFrame, Vec2, evaluation::RenderCommand};

#[derive(Debug)]
pub(super) struct MeshPickingLookup {
    pub(super) drawables: HashMap<String, usize>,
    pub(super) offscreens: HashMap<String, usize>,
    fallback_order: Vec<usize>,
}

impl MeshPickingLookup {
    pub(super) fn new(frame: &DrawableFrame) -> Self {
        let mut fallback_order = Vec::new();
        if frame.render_plan.is_empty() {
            fallback_order.extend(0..frame.drawables.len());
            fallback_order.sort_by_key(|&i| (frame.drawables[i].render_order, i));
        }
        Self {
            drawables: frame
                .drawables
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.clone(), i))
                .collect(),
            offscreens: frame
                .offscreens
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.clone(), i))
                .collect(),
            fallback_order,
        }
    }
}

impl CanvasScene {
    fn raw_alpha(&self, slot: usize, p: ModelPoint) -> f32 {
        let d = &self.source.viewport_frame.drawables[slot];
        let Some(mesh) = self.mesh(&d.id) else {
            return 0.;
        };
        if mesh
            .bounds
            .is_none_or(|b| p.x < b[0] || p.y < b[1] || p.x > b[2] || p.y > b[3])
        {
            return 0.;
        }
        let Some(texture) = self
            .texture_slots
            .get(&d.texture_asset_id)
            .map(|&i| &self.source.textures[i])
        else {
            return 0.;
        };
        let mut alpha: f32 = 0.;
        for indices in d.indices.chunks_exact(3) {
            let [a, b, c] = [
                indices[0] as usize,
                indices[1] as usize,
                indices[2] as usize,
            ];
            let Some((&pa, &pb, &pc)) = d
                .positions
                .get(a)
                .zip(d.positions.get(b))
                .zip(d.positions.get(c))
                .map(|((a, b), c)| (a, b, c))
            else {
                continue;
            };
            if !d.double_sided
                && (pb.x - pa.x) as f64 * (pc.y - pa.y) as f64
                    - (pb.y - pa.y) as f64 * (pc.x - pa.x) as f64
                    <= 0.
            {
                continue;
            }
            let Some(w) = barycentric(
                p,
                [pa, pb, pc].map(|p| crate::ModelPoint { x: p.x, y: p.y }),
            ) else {
                continue;
            };
            if let (Some(a), Some(b), Some(c)) = (d.uvs.get(a), d.uvs.get(b), d.uvs.get(c)) {
                alpha = alpha.max(texture_alpha(
                    texture,
                    Vec2::new(
                        a.x * w[0] + b.x * w[1] + c.x * w[2],
                        a.y * w[0] + b.y * w[1] + c.y * w[2],
                    ),
                ));
            }
        }
        alpha
    }
    pub fn mesh_hits(&self, p: ModelPoint) -> Vec<String> {
        self.mesh_hit_ids(p)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// Follow the compositing plan and keep ID ownership in the displayed frame.
    pub(super) fn mesh_hit_ids(&self, p: ModelPoint) -> Vec<&str> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.mesh_coverage_query");
        if !p.x.is_finite() || !p.y.is_finite() {
            return Vec::new();
        }
        let frame = &self.source.viewport_frame;
        let lookup = &self.mesh_picking;
        let raw: Vec<_> = (0..frame.drawables.len())
            .map(|i| self.raw_alpha(i, p))
            .collect();
        let mask = |ids: &[String], inverted: bool| {
            if ids.is_empty() {
                return 1.;
            }
            let coverage = 1.
                - ids.iter().fold(1., |a, id| {
                    a * (1. - lookup.drawables.get(id).map_or(0., |&i| raw[i]))
                });
            if inverted { 1. - coverage } else { coverage }
        };
        let alpha = |i: usize| {
            let d = &frame.drawables[i];
            if d.enabled && d.visible {
                raw[i] * d.opacity.clamp(0., 1.) * mask(&d.masks, d.inverted_mask)
            } else {
                0.
            }
        };
        let hit_id = |i: usize| {
            let id = frame.drawables[i].id.as_str();
            self.mesh_visible(id).then_some(id)
        };
        if frame.render_plan.is_empty() {
            return lookup
                .fallback_order
                .iter()
                .rev()
                .filter_map(|&i| (alpha(i) > PICK_ALPHA).then(|| hit_id(i)).flatten())
                .collect();
        }
        let mut stack = vec![Vec::new()];
        for command in &frame.render_plan {
            match command {
                RenderCommand::BeginOffscreen { .. } => stack.push(Vec::new()),
                RenderCommand::DrawMesh { mesh_id } => {
                    if let Some(&i) = lookup.drawables.get(mesh_id) {
                        let a = alpha(i);
                        if a > PICK_ALPHA {
                            stack.last_mut().unwrap().push((i, a));
                        }
                    }
                }
                RenderCommand::EndOffscreen { offscreen_id } => {
                    if stack.len() == 1 {
                        continue;
                    }
                    let group = stack.pop().unwrap();
                    if let Some(os) = lookup
                        .offscreens
                        .get(offscreen_id)
                        .map(|&i| &frame.offscreens[i])
                        .filter(|os| os.enabled)
                    {
                        let factor = os.opacity.clamp(0., 1.) * mask(&os.masks, os.flags & 8 != 0);
                        stack
                            .last_mut()
                            .unwrap()
                            .extend(group.into_iter().filter_map(|(i, a)| {
                                (a * factor > PICK_ALPHA).then_some((i, a * factor))
                            }));
                    }
                }
            }
        }
        stack
            .into_iter()
            .next()
            .unwrap_or_default()
            .into_iter()
            .rev()
            .filter_map(|(i, _)| hit_id(i))
            .collect()
    }
}
fn texture_alpha(t: &crate::SceneTexture, uv: Vec2) -> f32 {
    if t.width == 0 || t.height == 0 || !uv.x.is_finite() || !uv.y.is_finite() {
        return 0.;
    }
    let x = uv.x.clamp(0., 1.) * t.width as f32 - 0.5;
    // Drawable UVs are bottom-up; decoded RGBA rows are top-down. Match the
    // conversion in zipzi_render::gpu::append_vertices_for for draws and masks.
    let y = (1. - uv.y).clamp(0., 1.) * t.height as f32 - 0.5;
    let sample = |x: i32, y: i32| {
        let i = ((y.clamp(0, t.height as i32 - 1) as u32 * t.width
            + x.clamp(0, t.width as i32 - 1) as u32)
            * 4
            + 3) as usize;
        t.rgba.get(i).copied().unwrap_or(0) as f32 / 255.
    };
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    (sample(ix, iy) * (1. - fx) + sample(ix + 1, iy) * fx) * (1. - fy)
        + (sample(ix, iy + 1) * (1. - fx) + sample(ix + 1, iy + 1) * fx) * fy
}
