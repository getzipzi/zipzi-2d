//! Stepped channels shared by the editing sampler and the interval compiler.
//! A missing key leaves a lower layer intact. A present, empty key clears it.
use super::*;
use std::collections::BTreeMap;

/// A stepped write wins even if its value equals setup. Absent entries
/// follow the parameter-driven order until the next stepped write.
#[derive(Clone, Copy)]
pub enum DrawPriority {
    Authored(i32),
    Setup(i32),
}
impl DrawPriority {
    pub fn mesh(authored: Option<i32>, setup: i32) -> Self {
        authored.map_or(Self::Setup(setup), Self::Authored)
    }
    pub fn resolve(self, animated: Option<i32>) -> i32 {
        match self {
            Self::Authored(value) => value,
            Self::Setup(value) => animated.unwrap_or(value),
        }
    }
}

pub fn sample_discrete<'a>(
    data: &'a SkeletalChannels,
    time: f32,
    enabled: impl Fn(&str) -> bool,
    mut attachment: impl FnMut(&'a AttachmentTrack, &'a AttachmentKey),
) -> Option<&'a DrawOrderKey> {
    for track in &data.attachments {
        if enabled(&track.id) {
            if let Some(key) = track.key_at(time) {
                attachment(track, key);
            }
        }
    }
    let order = &data.draw_order;
    if !enabled(&order.id) {
        return None;
    }
    curve::at(&order.keys, time, |k| k.time).map(|i| &order.keys[i])
}

impl Topology {
    pub fn attachment(
        &self,
        slot: &str,
        choice: Option<&str>,
    ) -> Result<(usize, Option<usize>), Status> {
        let &i = self
            .slot_indices
            .get(slot)
            .ok_or_else(|| Status::error("MISSING_RIG_SLOT", slot))?;
        let key = choice
            .map(|id| {
                self.slots[i]
                    .choices
                    .get(id)
                    .copied()
                    .ok_or_else(|| Status::error("INVALID_RIG_PLACEHOLDER", id))
            })
            .transpose()?;
        Ok((i, key))
    }

    pub fn setup_choices(&self, dest: &mut Vec<Option<usize>>) {
        dest.clear();
        dest.extend(self.slots.iter().map(|s| s.setup));
    }

    /// Resolve in place after applying lower-priority sources first. Observers
    /// need placeholder indices before skin resolution turns them into members.
    pub fn select(
        &self,
        choices: &mut Vec<Option<usize>>,
        skins: &[usize],
        overrides: impl IntoIterator<Item = Result<(usize, Option<usize>), Status>>,
        observed: Option<&mut Vec<Option<usize>>>,
    ) -> Result<(), Status> {
        for selection in overrides {
            let (slot, key) = selection?;
            choices[slot] = key;
        }
        if let Some(observed) = observed {
            observed.clone_from(choices);
        }
        for (slot, key) in self.slots.iter().zip(choices) {
            *key = self.skin.resolve(slot.bone, *key, skins);
        }
        Ok(())
    }

    pub fn slot_orders<'a>(
        &self,
        rig: &Skeleton,
        layers: impl IntoIterator<Item = &'a BTreeMap<String, i32>>,
        out: &mut Vec<i32>,
    ) -> Result<(), Status> {
        out.clear();
        out.extend(rig.slots.iter().map(|s| s.draw_order));
        for (id, value) in layers.into_iter().flatten() {
            let slot = self
                .slot_indices
                .get(id)
                .ok_or_else(|| Status::error("INVALID_DRAW_ORDER", id))?;
            out[*slot] = *value;
        }
        Ok(())
    }
}

/// Only independent meshes may override their own priority. No overrides
/// leaves the buffer empty so animated scene priorities remain in effect.
pub fn mesh_orders<'a>(
    count: usize,
    independent: impl Fn(&str) -> Option<usize>,
    layers: impl IntoIterator<Item = &'a BTreeMap<String, i32>>,
    out: &mut Vec<Option<i32>>,
) -> Result<(), Status> {
    out.clear();
    for (id, value) in layers.into_iter().flatten() {
        let index = independent(id).ok_or_else(|| Status::error("INVALID_DRAW_ORDER", id))?;
        if out.is_empty() {
            out.resize(count, None);
        }
        out[index] = Some(*value);
    }
    Ok(())
}
