//! Document-local view preferences and reference coordinates. The timeline and
//! viewport use the same sampler. Only the viewport needs poses or dependencies.
mod preview;
mod projection;
mod sampling;

pub(crate) use preview::{CACHE_LIMIT as ONION_CACHE_LIMIT, bone_line};
pub use preview::{OnionCache, OnionLayer, OnionPreview};
pub use projection::{OnionMarkers, OnionPlan};
pub use sampling::OnionSample;

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OnionAxis {
    Motion(String),
    Parameter(String),
    Input { definition: String, input: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnionImage {
    None,
    Original,
    Tint,
    Silhouette,
    Outline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnionSampling {
    Keys,
    Interval,
}

/// Time rulers and value rulers have different units. Keep their sampling
/// choices separate while sharing appearance across the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnionRange {
    pub sampling: OnionSampling,
    pub counts: [u8; 2],
    /// Whole frames on a time ruler, percent of the domain on a value ruler.
    pub interval: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnionSettings {
    pub enabled: bool,
    pub all_objects: bool,
    pub image: OnionImage,
    pub colors: [u32; 2],
    pub opacity_percent: u8,
    pub fade: bool,
    pub above: bool,
    pub playback: bool,
    pub meshes: bool,
    pub bones: bool,
    pub deformers: bool,
    pub time: OnionRange,
    pub parameter: OnionRange,
    pub wrap_frames: bool,
}

impl Default for OnionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            all_objects: false,
            image: OnionImage::Tint,
            colors: [0xff5252, 0x448aff],
            opacity_percent: 30,
            fade: true,
            above: true,
            playback: false,
            meshes: false,
            bones: false,
            deformers: false,
            time: OnionRange {
                counts: [2, 2],
                sampling: OnionSampling::Interval,
                interval: 1,
            },
            parameter: OnionRange {
                counts: [1, 1],
                sampling: OnionSampling::Keys,
                interval: 10,
            },
            wrap_frames: false,
        }
    }
}

impl OnionSettings {
    pub const MAX_COUNT: u8 = 8;

    pub fn range(&self, timed: bool) -> OnionRange {
        if timed { self.time } else { self.parameter }
    }

    pub fn range_mut(&mut self, timed: bool) -> &mut OnionRange {
        if timed {
            &mut self.time
        } else {
            &mut self.parameter
        }
    }

    pub fn guides(self) -> bool {
        self.meshes || self.bones || self.deformers
    }

    fn draws(self) -> bool {
        self.enabled
            && self.opacity_percent > 0
            && (self.image != OnionImage::None || self.guides())
    }
}

/// Keep coordinate precision identical to the evaluation inputs. Both signs
/// of zero and a ruler time rounded through f32 denote one reference.
#[derive(Default)]
pub struct OnionSkin {
    pub settings: OnionSettings,
    pins: HashMap<OnionAxis, Vec<f32>>,
}

impl OnionSkin {
    pub fn pins(&self, axis: &OnionAxis) -> &[f32] {
        self.pins.get(axis).map_or(&[], Vec::as_slice)
    }

    pub fn pin(&mut self, axis: OnionAxis, position: f32) {
        if !position.is_finite() {
            return;
        }
        let pins = self.pins.entry(axis).or_default();
        let i = pins.partition_point(|&p| p < position);
        if pins.get(i) != Some(&position) {
            pins.insert(i, position);
        }
    }

    pub fn unpin(&mut self, axis: &OnionAxis, position: f32) {
        if let Some(pins) = self.pins.get_mut(axis) {
            pins.retain(|&p| p != position);
            if pins.is_empty() {
                self.clear_pins(axis);
            }
        }
    }

    pub fn clear_pins(&mut self, axis: &OnionAxis) {
        self.pins.remove(axis);
    }
}

/// Dragging over another pin previews a merge. Keep the stored coordinates
/// intact until release so crossing the pin or cancelling cannot delete it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnionDrag {
    pub binding: crate::TimelineBinding,
    serial: uuid::Uuid,
}

pub(super) struct PinPreview {
    token: OnionDrag,
    axis: OnionAxis,
    from: f32,
    to: f32,
}

impl crate::Editor {
    pub(super) fn cancel_onion_drag(&mut self, panel: Option<crate::TimelineBinding>) {
        if let Some(token) = self.timeline_panels.onion.as_ref().map(|d| d.token)
            && panel.is_none_or(|p| p == token.binding)
        {
            self.end_onion_drag(token, false);
        }
    }

    pub fn begin_onion_drag(
        &mut self,
        binding: crate::TimelineBinding,
        axis: OnionAxis,
        from: f32,
    ) -> Option<OnionDrag> {
        if self.timeline_panels.onion.is_some()
            || !self.timeline_binding_valid(binding)
            || !self.document()?.onion.pins(&axis).contains(&from)
        {
            return None;
        }
        let token = OnionDrag {
            binding,
            serial: uuid::Uuid::new_v4(),
        };
        self.timeline_panels.onion = Some(PinPreview {
            token,
            axis,
            from,
            to: from,
        });
        Some(token)
    }

    pub fn onion_drag_valid(&self, token: OnionDrag) -> bool {
        self.timeline_binding_valid(token.binding)
            && self
                .timeline_panels
                .onion
                .as_ref()
                .is_some_and(|drag| drag.token == token)
    }

    pub fn move_onion_drag(&mut self, token: OnionDrag, position: f32) -> bool {
        if !position.is_finite() || !self.onion_drag_valid(token) {
            return false;
        }
        let drag = self.timeline_panels.onion.as_mut().unwrap();
        if drag.to == position {
            return false;
        }
        drag.to = position;
        self.invalidate_onion();
        true
    }

    pub fn end_onion_drag(&mut self, token: OnionDrag, commit: bool) {
        let Some(drag) = self
            .timeline_panels
            .onion
            .take_if(|drag| drag.token == token)
        else {
            return;
        };
        if drag.from == drag.to || self.active_id() != Some(token.binding.document) {
            return;
        }
        if commit && self.timeline_binding_valid(token.binding) {
            if let Some(session) = self.active_session_mut() {
                let skin = &mut session.document.onion;
                skin.unpin(&drag.axis, drag.from);
                skin.pin(drag.axis, drag.to);
            }
        } else {
            self.invalidate_onion();
        }
    }

    pub fn edit_onion(&mut self, edit: impl FnOnce(&mut OnionSkin)) {
        let Some(session) = self.active_session_mut() else {
            return;
        };
        edit(&mut session.document.onion);
        self.invalidate_onion();
    }

    fn invalidate_onion(&mut self) {
        let Some(session) = self.active_session_mut() else {
            return;
        };
        // Keep the primary pose and hit geometry. Reject pending images that
        // were requested with the previous presentation settings.
        session.scene_revision += 1;
        self.invalidate_animation_requests();
    }
}
