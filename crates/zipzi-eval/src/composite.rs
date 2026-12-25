//! Shared offscreen appearance, including neutral mapping entries and deltas.
use crate::grid::{BlendSelection, Selection};
use zipzi_contract::{
    evaluation::OffscreenFrame,
    function::MixMode,
    model::{DeltaKeyforms, Offscreen, OffscreenKeyform, Status},
};
/// Immutable inputs to compositing. The scene owns metadata and masks, while
/// the mapped appearance function owns its selection table and samples.
pub struct OffscreenView<'a> {
    pub id: &'a str,
    pub runtime_id: &'a str,
    pub part_id: &'a str,
    pub enabled: bool,
    pub flags: u8,
    pub blend_mode: u32,
    pub masks: &'a [String],
    pub part_keyform_indices: &'a [i32],
    pub keyforms: &'a [OffscreenKeyform],
}

impl<'a> From<&'a Offscreen> for OffscreenView<'a> {
    fn from(o: &'a Offscreen) -> Self {
        Self {
            id: &o.id,
            runtime_id: &o.runtime_id,
            part_id: &o.part_id,
            enabled: o.enabled,
            flags: o.flags,
            blend_mode: o.blend_mode,
            masks: &o.masks,
            part_keyform_indices: &o.part_keyform_indices,
            keyforms: &o.keyforms,
        }
    }
}

pub trait OffscreenLookup {
    fn keyform_index(
        &self,
        slot: usize,
        bound_key_count: Option<usize>,
    ) -> Result<Option<usize>, Status>;
}
impl OffscreenLookup for Offscreen {
    fn keyform_index(
        &self,
        slot: usize,
        bound_key_count: Option<usize>,
    ) -> Result<Option<usize>, Status> {
        OffscreenView::from(self).keyform_index(slot, bound_key_count)
    }
}
impl OffscreenLookup for OffscreenView<'_> {
    /// Resolve a Part key slot. None is a neutral appearance, including negative
    /// sentinels. Only an unbound Part may implicitly use static keyform zero.
    fn keyform_index(
        &self,
        slot: usize,
        bound_key_count: Option<usize>,
    ) -> Result<Option<usize>, Status> {
        let count = bound_key_count.unwrap_or(1);
        if slot >= count
            || (!self.part_keyform_indices.is_empty() && self.part_keyform_indices.len() != count)
        {
            return Err(Status::error("INVALID_LENGTH", self.id));
        }
        let index = self
            .part_keyform_indices
            .get(slot)
            .copied()
            .unwrap_or_else(|| {
                if bound_key_count.is_none() && !self.keyforms.is_empty() {
                    0
                } else {
                    -1
                }
            });
        if index < 0 {
            return Ok(None);
        }
        if index as usize >= self.keyforms.len() {
            return Err(Status::error("INDEX_OUT_OF_BOUNDS", self.id));
        }
        Ok(Some(index as usize))
    }
}

pub fn group<'a>(
    os: OffscreenView<'_>,
    owner_enabled: bool,
    selection: Option<(usize, &Selection)>,
    deltas: impl Iterator<Item = (&'a DeltaKeyforms, usize)>,
    blend_selections: &[BlendSelection],
    ro: i32,
    parent_os_id: Option<String>,
    renderable: bool,
) -> Result<OffscreenFrame, Status> {
    let mut opacity = 0.0f32;
    let mut mul_color = [1.0f32, 1.0, 1.0, 1.0];
    let mut scr_color = [0.0f32, 0.0, 0.0, 1.0];

    if owner_enabled {
        if let Some((count, s)) = selection {
            let mut interp_opa = 0.0f32;
            let mut interp_mul = [0.0f32; 3];
            let mut interp_scr = [0.0f32; 3];
            let mut has_color = false;
            for k in 0..s.indices.len() {
                let kf_idx = s.indices[k];
                let w = s.weights[k];
                let index = match os.keyform_index(kf_idx, Some(count)) {
                    Ok(index) => index,
                    Err(status) => return Err(status),
                };
                if let Some(index) = index {
                    let kf = &os.keyforms[index];
                    interp_opa += kf.opacity * w;
                    if let Some(m) = kf.multiply {
                        interp_mul[0] += m[0] * w;
                        interp_mul[1] += m[1] * w;
                        interp_mul[2] += m[2] * w;
                        has_color = true;
                    } else {
                        interp_mul[0] += 1.0 * w;
                        interp_mul[1] += 1.0 * w;
                        interp_mul[2] += 1.0 * w;
                    }
                    if let Some(scr) = kf.screen {
                        interp_scr[0] += scr[0] * w;
                        interp_scr[1] += scr[1] * w;
                        interp_scr[2] += scr[2] * w;
                        has_color = true;
                    }
                } else {
                    interp_opa += 1.0 * w;
                    interp_mul[0] += 1.0 * w;
                    interp_mul[1] += 1.0 * w;
                    interp_mul[2] += 1.0 * w;
                }
            }
            opacity = interp_opa;
            if has_color {
                mul_color = [interp_mul[0], interp_mul[1], interp_mul[2], 1.0];
                scr_color = [interp_scr[0], interp_scr[1], interp_scr[2], 1.0];
            }
        } else {
            let index = match os.keyform_index(0, None) {
                Ok(index) => index,
                Err(status) => return Err(status),
            };
            opacity = 1.0;
            if let Some(index) = index {
                let kf = &os.keyforms[index];
                opacity = kf.opacity;
                if let Some(m) = kf.multiply {
                    mul_color = [m[0], m[1], m[2], 1.0];
                }
                if let Some(scr) = kf.screen {
                    scr_color = [scr[0], scr[1], scr[2], 1.0];
                }
            }
        }

        // Apply blendshapes
        for (rows, slot) in deltas {
            if let DeltaKeyforms::Offscreen(forms) = rows {
                for &(kf_idx, eff_w) in blend_selections[slot].as_slice() {
                    if kf_idx < forms.len() {
                        let df = &forms[kf_idx];
                        opacity = MixMode::Additive.apply(opacity, df.opacity, eff_w);
                        if let Some(m) = df.multiply {
                            mul_color[0] = MixMode::Additive.apply(mul_color[0], m[0] - 1.0, eff_w);
                            mul_color[1] = MixMode::Additive.apply(mul_color[1], m[1] - 1.0, eff_w);
                            mul_color[2] = MixMode::Additive.apply(mul_color[2], m[2] - 1.0, eff_w);
                        }
                        if let Some(scr) = df.screen {
                            scr_color[0] = MixMode::Additive.apply(scr_color[0], scr[0], eff_w);
                            scr_color[1] = MixMode::Additive.apply(scr_color[1], scr[1], eff_w);
                            scr_color[2] = MixMode::Additive.apply(scr_color[2], scr[2], eff_w);
                        }
                    }
                }
            }
        }
        opacity = opacity.clamp(0.0, 1.0);
    }

    Ok(OffscreenFrame {
        renderable,
        id: os.id.to_owned(),
        runtime_id: os.runtime_id.to_owned(),
        owner_part_id: os.part_id.to_owned(),
        parent_offscreen_id: parent_os_id,
        render_order: ro,
        opacity,
        enabled: owner_enabled,
        blend_mode: os.blend_mode,
        flags: os.flags,
        masks: os.masks.to_vec(),
        multiply_color: mul_color,
        screen_color: scr_color,
    })
}
