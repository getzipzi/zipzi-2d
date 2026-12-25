//! Only material state survives a borrowed upload. Geometry stays with the host.
use crate::draw::DrawBlend;
use zipzi_contract::evaluation::{DrawableFrame, OffscreenFrame};
use zipzi_eval::model::RenderFrameView;

#[derive(Clone, Copy)]
pub struct Material {
    pub multiply_color: [f32; 4],
    pub screen_color: [f32; 4],
    pub dark_color: [f32; 3],
    pub opacity: f32,
    pub double_sided: bool,
    pub inverted_mask: bool,
    pub texture_repeat: Option<bool>,
    pub blend: DrawBlend,
}

pub trait Materials {
    fn material(&self, slot: usize) -> Material;
    fn texture(&self, slot: usize) -> &str;
    fn groups(&self) -> &[OffscreenFrame];
    fn slots(&self) -> usize;
    fn available(&self, slot: usize) -> bool;
}

impl Materials for DrawableFrame {
    fn slots(&self) -> usize {
        self.drawables.len()
    }
    fn available(&self, i: usize) -> bool {
        self.drawables[i].renderable
    }
    fn groups(&self) -> &[OffscreenFrame] {
        &self.offscreens
    }
    fn texture(&self, i: usize) -> &str {
        &self.drawables[i].texture_asset_id
    }
    fn material(&self, i: usize) -> Material {
        let d = &self.drawables[i];
        Material {
            multiply_color: d.multiply_color,
            screen_color: d.screen_color,
            dark_color: d.dark_color,
            opacity: d.opacity,
            double_sided: d.double_sided,
            inverted_mask: d.inverted_mask,
            texture_repeat: d.texture_repeat,
            blend: DrawBlend::mesh(d),
        }
    }
}

#[derive(Default)]
pub struct PlaybackMaterials {
    slots: Vec<(String, Option<Material>)>,
    groups: Vec<OffscreenFrame>,
}

impl PlaybackMaterials {
    pub fn update(&mut self, frame: RenderFrameView<'_>) {
        self.slots.resize_with(frame.mesh_count(), Default::default);
        for (_, m) in &mut self.slots {
            *m = None;
        }
        self.groups.clear();
        self.groups.extend_from_slice(frame.offscreens());
        for d in frame.draws().chain(frame.dependencies()) {
            let (id, m) = &mut self.slots[d.mesh];
            if id != d.texture_id {
                id.clear();
                id.push_str(d.texture_id);
            }
            let [r, g, b] = d.appearance.multiply;
            let [x, y, z] = d.appearance.screen;
            *m = Some(Material {
                multiply_color: [r, g, b, 1.],
                screen_color: [x, y, z, 1.],
                dark_color: d.dark_color,
                opacity: d.appearance.opacity,
                double_sided: d.double_sided,
                inverted_mask: d.inverted_mask,
                texture_repeat: d.texture_repeat,
                blend: DrawBlend::from_modes(d.blend_mode, d.raw_blend_mode),
            });
        }
    }
}
impl Materials for PlaybackMaterials {
    fn slots(&self) -> usize {
        self.slots.len()
    }
    fn available(&self, i: usize) -> bool {
        self.slots[i].1.is_some()
    }
    fn groups(&self) -> &[OffscreenFrame] {
        &self.groups
    }
    fn texture(&self, i: usize) -> &str {
        &self.slots[i].0
    }
    fn material(&self, i: usize) -> Material {
        self.slots[i].1.expect("planned material")
    }
}
