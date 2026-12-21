use std::collections::BTreeMap;
use zipzi_contract::{
    function::{MixMode, ScalarMapping},
    model::Parameter,
};
/// Same scalar normalization for runtime slots and captured authoring inputs.
pub fn normalize(p: &zipzi_contract::function::ControlDomain, requested: f32) -> (f32, bool) {
    let range_length = p.maximum - p.minimum;
    if p.repeat {
        let normalized = (requested - p.minimum) / range_length;
        let wrapped = if normalized.is_finite() {
            normalized - normalized.floor()
        } else {
            // Finite f32 inputs can overflow during subtraction or division.
            (((requested as f64 - p.minimum as f64) % range_length as f64)
                .rem_euclid(range_length as f64)
                / range_length as f64) as f32
        };
        let mut val = wrapped * range_length + p.minimum;
        if val < p.minimum || val >= p.maximum {
            val = p.minimum;
        }
        (val, false)
    } else {
        let clamped_val = requested.clamp(p.minimum, p.maximum);
        (clamped_val, requested != clamped_val)
    }
}

pub fn repeat_value(parameter: &zipzi_contract::model::Parameter, value: f32) -> f32 {
    if !parameter.repeat {
        return value;
    }
    let (min, max) = (parameter.minimum, parameter.maximum);
    if value > max {
        let over = (value - max) % (max - min);
        if over.is_nan() {
            max
        } else {
            min + over
        }
    } else if value < min {
        let over = (min - value) % (max - min);
        if over.is_nan() {
            min
        } else {
            max - over
        }
    } else {
        value
    }
}

pub fn mix(
    parameter: &zipzi_contract::model::Parameter,
    base: f32,
    value: f32,
    weight: f32,
    effect: bool,
    mode: zipzi_contract::function::MixMode,
) -> f32 {
    let mixed = if weight == 0. {
        base
    } else {
        mode.apply(base, value, weight)
    };
    if effect && parameter.repeat {
        repeat_value(parameter, mixed)
    } else {
        mixed.clamp(parameter.minimum, parameter.maximum)
    }
}

/// An absolute track advances its fade on the persistent baseline, independent
/// of relative layers already mixed into this frame.
pub fn mix_motion(
    parameter: &Parameter,
    current: f32,
    value: f32,
    weight: f32,
    effect: bool,
    mode: MixMode,
    baseline: Option<&mut f32>,
) -> f32 {
    let apply = |base| mix(parameter, base, value, weight, effect, mode);
    let after = apply(current);
    if mode == MixMode::Override {
        if let Some(base) = baseline {
            *base = if *base == current {
                after
            } else {
                apply(*base)
            };
        }
    }
    after
}

/// Per-motion writes, shared by ordinary tracks and Function outputs.
pub(crate) struct MotionMix<'a> {
    pub mode: MixMode,
    pub baseline: Option<&'a mut [f32]>,
    pub groups: &'a [Vec<usize>; 2],
    pub effects: [Option<f32>; 2],
    pub keyed: &'a mut [bool],
}
impl MotionMix<'_> {
    pub fn write(
        &mut self,
        parameter: &Parameter,
        i: usize,
        current: f32,
        mut value: f32,
        weight: f32,
    ) -> f32 {
        let mut driven = false;
        if !self.keyed.is_empty() {
            self.keyed[i] = true;
            for ((group, effect), mapping) in self
                .groups
                .iter()
                .zip(self.effects)
                .zip([ScalarMapping::EyeBlink, ScalarMapping::LipSync])
            {
                if let Some(x) = effect.filter(|_| group.contains(&i)) {
                    value = mapping.sample(|port| if port == "base" { value } else { x });
                    driven = true;
                }
            }
        }
        if driven {
            value = repeat_value(parameter, value);
        }
        mix_motion(
            parameter,
            current,
            value,
            weight,
            driven,
            self.mode,
            self.baseline.as_deref_mut().map(|b| &mut b[i]),
        )
    }

    /// Unkeyed members receive absolute values in EyeBlink, LipSync order.
    pub fn write_unkeyed(&mut self, parameters: &[Parameter], values: &mut [f32], weight: f32) {
        for (group, effect) in self.groups.iter().zip(self.effects) {
            let Some(value) = effect else { continue };
            for &i in group {
                if !self.keyed[i] {
                    values[i] = mix_motion(
                        &parameters[i],
                        values[i],
                        value,
                        weight,
                        true,
                        MixMode::Override,
                        self.baseline.as_deref_mut().map(|b| &mut b[i]),
                    );
                }
            }
        }
    }
}

use zipzi_contract::document::ExpressionBlend;
#[derive(Debug, Clone, Copy)]
pub struct Components {
    pub additive: f32,
    pub multiply: f32,
    pub overwrite: f32,
}
fn lerp(from: f32, to: f32, weight: f32) -> f32 {
    from * (1. - weight) + to * weight
}
impl Components {
    pub fn new(base: f32) -> Self {
        Self {
            additive: 0.,
            multiply: 1.,
            overwrite: base,
        }
    }
    pub fn merge(
        &mut self,
        index: usize,
        base: f32,
        blend: Option<ExpressionBlend>,
        value: f32,
        weight: f32,
    ) {
        let mut desired = Self::new(base);
        match blend {
            Some(ExpressionBlend::Add) => desired.additive = value,
            Some(ExpressionBlend::Multiply) => desired.multiply = value,
            Some(ExpressionBlend::Overwrite) => desired.overwrite = value,
            None => {}
        }
        if index == 0 {
            *self = desired;
        } else {
            self.additive = lerp(self.additive, desired.additive, weight);
            self.multiply = lerp(self.multiply, desired.multiply, weight);
            // Overwrites are refreshed from the pre-expression parameter on every entry.
            self.overwrite = lerp(base, desired.overwrite, weight);
        }
    }
    pub fn apply(&self, p: &zipzi_contract::model::Parameter, base: f32, weight: f32) -> f32 {
        let target = (self.overwrite + self.additive) * self.multiply;
        lerp(base, target.clamp(p.minimum, p.maximum), weight)
    }
}

pub fn set_value(target: &mut BTreeMap<String, f32>, id: &str, value: f32) {
    if let Some(slot) = target.get_mut(id) {
        *slot = value;
    } else {
        target.insert(id.to_owned(), value);
    }
}

use zipzi_contract::document::{PoseGroup, PosePartRef};
pub fn pose(
    groups: &[PoseGroup],
    opacities: &mut BTreeMap<String, f32>,
    fade: f32,
    dt: f32,
    control: impl Fn(&str) -> f32,
    mut observe: impl FnMut(bool, &str, &str, Option<f32>, f32, f32),
) {
    for group in groups {
        if group.entries.is_empty() {
            continue;
        }
        let mut visible = None;
        let mut new_opacity = 1.0;
        for (index, entry) in group.entries.iter().enumerate() {
            let PosePartRef::Resolved { part_id } = &entry.part else {
                continue;
            };
            if control(part_id) > 0.001 {
                if visible.is_some() {
                    break;
                }
                visible = Some(index);
                if fade == 0.0 {
                    new_opacity = 1.0;
                    continue;
                }
                new_opacity =
                    (opacities.get(part_id).copied().unwrap_or(1.0) + dt.max(0.0) / fade).min(1.0);
            }
        }
        let visible = visible.unwrap_or(0);
        if group.entries.iter().all(|entry| match &entry.part {
            PosePartRef::Resolved { part_id } => control(part_id) <= 0.001,
            PosePartRef::Unspecified | PosePartRef::Unresolved { .. } => true,
        }) {
            new_opacity = 1.0;
        }
        for (index, entry) in group.entries.iter().enumerate() {
            let PosePartRef::Resolved { part_id } = &entry.part else {
                continue;
            };
            let previous = opacities.get(part_id).copied().unwrap_or(1.0);
            if index == visible {
                opacities.insert(part_id.clone(), new_opacity);
            } else {
                // Framework's two Phi = 0.5 branches reduce to 1 - newOpacity.
                let mut alpha = 1.0 - new_opacity;
                let back = (1.0 - alpha) * (1.0 - new_opacity);
                if back > 0.15 {
                    alpha = 1.0 - 0.15 / (1.0 - new_opacity);
                }
                opacities.insert(part_id.clone(), previous.min(alpha));
            }
            observe(
                false,
                &group.id,
                &entry.id,
                Some(previous),
                control(part_id),
                opacities[part_id],
            );
        }
    }
    for group in groups {
        for entry in &group.entries {
            let PosePartRef::Resolved { part_id } = &entry.part else {
                continue;
            };
            let alpha = opacities.get(part_id).copied().unwrap_or(1.0);
            for link in entry.links.iter().flatten() {
                if let PosePartRef::Resolved { part_id } = &link.target {
                    let previous = opacities.insert(part_id.clone(), alpha);
                    observe(true, &group.id, &link.id, previous, alpha, alpha);
                }
            }
        }
    }
}

use std::collections::BTreeSet;
use zipzi_contract::function::AutoEyeBlinkDef;
#[derive(Clone, Copy)]
enum Phase {
    Waiting(f64),
    Closing(f64),
    Closed(f64),
    Opening(f64),
}

#[derive(Clone)]
pub struct AutoEyeBlink {
    seed: u32,
    timing: AutoEyeBlinkDef,
    random: u32,
    time: f64,
    phase: Phase,
    overridden: BTreeSet<String>,
}

impl AutoEyeBlink {
    pub fn new(seed: u32, timing: AutoEyeBlinkDef) -> Self {
        let mut blink = Self {
            seed,
            timing,
            random: seed,
            time: 0.,
            phase: Phase::Waiting(0.),
            overridden: BTreeSet::new(),
        };
        blink.wait();
        blink
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.seed, self.timing);
    }

    pub fn set_input_override(&mut self, id: &str, active: bool) {
        if active {
            if !self.overridden.contains(id) {
                self.overridden.insert(id.into());
            }
        } else {
            self.overridden.remove(id);
        }
    }

    pub fn heap_bytes(&self) -> usize {
        self.overridden.iter().map(|id| 512 + id.capacity()).sum()
    }

    fn wait(&mut self) {
        // A local generator makes replay independent of UI frame cadence and
        // other previews sharing the process.
        self.random = self
            .random
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let wait = self.timing.max_wait * f64::from(self.random) / f64::from(u32::MAX);
        self.phase = Phase::Waiting(self.time + wait);
    }

    pub fn sample(&mut self, dt: f32) -> f32 {
        self.time += f64::from(dt);
        let time = self.time;
        match self.phase {
            Phase::Waiting(until) => {
                if time > until {
                    self.phase = Phase::Closing(time);
                }
                1.
            }
            Phase::Closing(start) => {
                let fraction = ((time - start) / self.timing.closing).min(1.);
                if fraction == 1. {
                    self.phase = Phase::Closed(time);
                }
                (1. - fraction) as f32
            }
            Phase::Closed(start) => {
                if time - start >= self.timing.closed {
                    self.phase = Phase::Opening(time);
                }
                0.
            }
            Phase::Opening(start) => {
                let fraction = ((time - start) / self.timing.opening).min(1.);
                if fraction == 1. {
                    self.wait();
                }
                fraction as f32
            }
        }
    }

    pub fn overridden(&self, id: &str) -> bool {
        self.overridden.contains(id)
    }
}
