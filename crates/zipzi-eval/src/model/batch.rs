//! Each shard writes only its own actors and result slots. A host can submit
//! shards to a pool, then traverse the original slice in stable draw order.
use super::*;
use std::ops::Range;
use zipzi_contract::model::{Appearance, BlendMode};

pub fn advance_batch(
    actors: &mut [Instance],
    times: &[f64],
    results: &mut [Result<(), Status>],
) -> Result<(), Status> {
    if times.len() != actors.len() || results.len() != actors.len() {
        return Err(invalid("Batch size mismatch"));
    }
    for ((actor, &t), result) in actors.iter_mut().zip(times).zip(results) {
        *result = actor.advance_to(t).map(drop);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    pub generation: u64,
    pub texture: usize,
    pub repeat: Option<bool>,
    pub appearance: Appearance,
    pub dark_color: [f32; 3],
    pub blend_mode: BlendMode,
    pub raw_blend_mode: Option<u32>,
    pub double_sided: bool,
}

#[derive(Debug, PartialEq)]
pub struct DrawBatch {
    pub material: Material,
    pub indices: Range<usize>,
    pub composite: Option<usize>,
}

/// Each composite keeps the raw mask geometry and group chain for one actor.
#[derive(Debug, PartialEq)]
pub struct CompositeDraw {
    pub mesh: String,
    pub masks: Vec<String>,
    pub inverted: bool,
    pub offscreen: Option<usize>,
    pub dependency: bool,
    pub actor: usize,
}

/// A host-owned upload buffer. Static data is borrowed by default, copied
/// here only when the host asks for a contiguous stream with rebased indices.
#[derive(Default, Debug, PartialEq)]
pub struct FrameBuffers {
    pub positions: Vec<Vec2>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    pub batches: Vec<DrawBatch>,
    pub composites: Vec<CompositeDraw>,
    pub groups: Vec<Vec<zipzi_contract::evaluation::OffscreenFrame>>,
}
impl FrameBuffers {
    pub fn clear(&mut self) {
        self.positions.clear();
        self.uvs.clear();
        self.indices.clear();
        self.batches.clear();
        self.composites.clear();
        self.groups.clear();
    }
    pub fn append(&mut self, frame: RenderFrameView<'_>) -> Result<(), Status> {
        if self.positions.len().saturating_add(frame.positions().len()) > u32::MAX as usize {
            return Err(invalid("Vertex buffer exceeds u32 capacity"));
        }
        let separate = !frame.offscreens().is_empty()
            || frame.dependencies().len() != 0
            || frame.draws().any(|d| !d.masks.is_empty());
        let actor = self.groups.len();
        if separate {
            self.groups.push(frame.offscreens().to_vec());
        }
        for (draw, dependency) in frame
            .dependencies()
            .map(|d| (d, true))
            .chain(frame.draws().map(|d| (d, false)))
        {
            let composite = separate.then(|| {
                let slot = self.composites.len();
                self.composites.push(CompositeDraw {
                    mesh: draw.id.into(),
                    masks: draw.masks.to_vec(),
                    inverted: draw.inverted_mask,
                    offscreen: draw.offscreen,
                    dependency,
                    actor,
                });
                slot
            });
            let base = self.positions.len() as u32;
            let first = self.indices.len();
            self.positions.extend_from_slice(draw.positions);
            self.uvs.extend_from_slice(draw.uvs);
            self.indices.extend(draw.indices.iter().map(|v| v + base));
            let material = Material {
                generation: frame.generation(),
                texture: draw.texture,
                repeat: draw.texture_repeat,
                appearance: draw.appearance,
                dark_color: draw.dark_color,
                blend_mode: draw.blend_mode,
                raw_blend_mode: draw.raw_blend_mode,
                double_sided: draw.double_sided,
            };
            if let Some(last) = self
                .batches
                .last_mut()
                .filter(|last| !separate && last.composite.is_none() && last.material == material)
            {
                last.indices.end = self.indices.len();
            } else {
                self.batches.push(DrawBatch {
                    material,
                    composite,
                    indices: first..self.indices.len(),
                });
            }
        }
        Ok(())
    }
}
