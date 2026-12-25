//! Device-independent controller samples and reusable parameter bindings.
//! Only the host knows about pointers, presentation, time, or edit ownership.
use crate::{ParameterBatch, ParameterValue};
use anyhow::{Result, ensure};
use zipzi_core::function::{ControlDomain, ScalarMapping};

/// A snapshot of N independent channels. An inactive channel relinquishes its
/// override. A position at the neutral point is still an active input.
#[derive(Clone, Copy, Debug)]
pub struct ControllerSample<const N: usize> {
    channels: [Option<f32>; N],
    signed: bool,
}

impl<const N: usize> ControllerSample<N> {
    /// Positions in [0, 1]. Preserve the original precision for linear controls.
    pub fn fractions(values: [Option<f32>; N]) -> Option<Self> {
        Self::new(values, false)
    }

    /// Positions in [-1, 1]. None releases every target of that channel.
    pub fn signed(values: [Option<f32>; N]) -> Option<Self> {
        Self::new(values, true)
    }

    fn new(mut channels: [Option<f32>; N], signed: bool) -> Option<Self> {
        for value in channels.iter_mut().flatten() {
            if !value.is_finite() {
                return None;
            }
            *value = value.clamp(if signed { -1. } else { 0. }, 1.);
        }
        Some(Self { channels, signed })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Endpoints {
    Quantized,
    Pinned,
}

#[derive(Clone, Copy, Debug)]
enum Mapping {
    Linear {
        min: f32,
        max: f32,
        step: f32,
        endpoints: Endpoints,
    },
    Centered {
        domain: ControlDomain,
        influence_percent: f64,
        reversed: bool,
    },
}

/// A zero-based channel and one parameter UUID. One channel can feed many bindings.
#[derive(Debug)]
pub struct Binding {
    channel: usize,
    target: String,
    mapping: Mapping,
}

impl Binding {
    pub fn linear(channel: usize, parameter: &ParameterValue, endpoints: Endpoints) -> Self {
        Self {
            channel,
            target: parameter.id.clone(),
            mapping: Mapping::Linear {
                min: parameter.minimum,
                max: parameter.maximum,
                step: parameter.slider_step(),
                endpoints,
            },
        }
    }

    /// Map either half of the input to its own side of the authored default.
    pub fn centered(
        channel: usize,
        target: String,
        domain: ControlDomain,
        influence_percent: f64,
        reversed: bool,
    ) -> Self {
        Self {
            channel,
            target,
            mapping: Mapping::Centered {
                domain,
                influence_percent,
                reversed,
            },
        }
    }

    fn sample(&self, input: f32, signed: bool) -> f32 {
        match self.mapping {
            Mapping::Linear {
                min,
                max,
                step,
                endpoints,
            } => {
                let t = if signed { (input + 1.) * 0.5 } else { input };
                if matches!(endpoints, Endpoints::Pinned) {
                    if t == 0. {
                        return min;
                    }
                    if t == 1. {
                        return max;
                    }
                }
                let raw = min + (max - min) * t;
                ((raw / step).round() * step).clamp(min, max)
            }
            Mapping::Centered {
                domain,
                influence_percent,
                reversed,
            } => ScalarMapping::Cursor {
                domain,
                influence_percent,
                reversed,
            }
            .sample(|_| if signed { input } else { 2. * input - 1. }),
        }
    }
}

/// Validate once when a gesture or preview starts. Evaluation preserves declaration
/// order and borrows target IDs for live playback.
#[derive(Debug)]
pub struct Bindings<const N: usize>(Vec<Binding>);

impl<const N: usize> Bindings<N> {
    pub fn new(bindings: Vec<Binding>) -> Result<Self> {
        let mut seen = std::collections::HashSet::new();
        for b in &bindings {
            ensure!(b.channel < N, "Controller channel out of range");
            ensure!(
                !b.target.is_empty() && seen.insert(&b.target),
                "Missing or duplicate parameter target"
            );
            match b.mapping {
                Mapping::Linear { min, max, step, .. } => ensure!(
                    min.is_finite() && max.is_finite() && min <= max && step.is_finite(),
                    "Invalid linear domain"
                ),
                Mapping::Centered {
                    domain,
                    influence_percent,
                    ..
                } => ensure!(
                    domain.minimum.is_finite()
                        && domain.maximum.is_finite()
                        && (domain.minimum..=domain.maximum).contains(&domain.default_value)
                        && (0. ..=100.).contains(&influence_percent),
                    "Invalid centered domain"
                ),
            }
            ensure!(
                b.sample(-1., true).is_finite() && b.sample(1., true).is_finite(),
                "Non-finite mapped endpoint"
            );
        }
        Ok(Self(bindings))
    }

    pub fn live(
        &self,
        controller: ControllerSample<N>,
    ) -> impl Iterator<Item = (&str, Option<f32>)> {
        self.0.iter().map(move |binding| {
            let value = controller.channels[binding.channel]
                .map(|input| binding.sample(input, controller.signed));
            (binding.target.as_str(), value)
        })
    }

    /// Authoring is atomic. A released input cannot silently become a partial edit.
    pub fn edit(&self, controller: ControllerSample<N>) -> Option<ParameterBatch> {
        let values = self
            .live(controller)
            .map(|(target, value)| Some((target.to_owned(), value?)))
            .collect::<Option<Vec<_>>>()?;
        ParameterBatch::from_unique_targets(values)
    }

    /// An unmoved thumb keeps each target's exact value, even when several
    /// bindings share the same channel and have different domains.
    pub fn edit_preserving(
        &self,
        controller: ControllerSample<N>,
        original: &ParameterBatch,
        unchanged: [bool; N],
    ) -> Option<ParameterBatch> {
        if self.0.len() != original.entries().len() {
            return None;
        }
        let values = self
            .0
            .iter()
            .zip(original.entries())
            .map(|(binding, (id, value))| {
                let input = controller.channels[binding.channel]?;
                if binding.target != *id {
                    return None;
                }
                let value = if unchanged[binding.channel] {
                    *value
                } else {
                    binding.sample(input, controller.signed)
                };
                Some((id.clone(), value))
            })
            .collect::<Option<Vec<_>>>()?;
        ParameterBatch::from_unique_targets(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain() -> ControlDomain {
        ControlDomain {
            minimum: -10.,
            maximum: 30.,
            default_value: 0.,
            decimal_places: 1,
            repeat: false,
        }
    }

    fn parameter(id: &str, max: f32) -> ParameterValue {
        ParameterValue {
            id: id.into(),
            name: String::new(),
            group_id: None,
            minimum: -10.,
            maximum: max,
            default_value: 0.,
            value: 0.,
            decimal_places: 1,
        }
    }

    #[test]
    fn one_channel_can_drive_multiple_distinct_parameters_in_binding_order() {
        let bindings = Bindings::new(vec![
            Binding::linear(0, &parameter("head", 30.), Endpoints::Pinned),
            Binding::centered(0, "eyes".into(), domain(), 50., true),
            Binding::centered(0, "body".into(), domain(), 50., false),
        ])
        .unwrap();
        let positions = ControllerSample::fractions([Some(0.75)]).unwrap();
        let signed = ControllerSample::signed([Some(0.5)]).unwrap();
        let batch = bindings.edit(positions).unwrap();
        assert_eq!(
            batch.entries(),
            &[
                ("head".into(), 20.),
                ("eyes".into(), -2.5),
                ("body".into(), 7.5)
            ]
        );
        assert_eq!(bindings.edit(signed).unwrap().entries(), batch.entries());
        assert!(
            bindings
                .live(ControllerSample::signed([None]).unwrap())
                .all(|(_, v)| v.is_none())
        );
    }

    #[test]
    fn a_released_channel_is_not_a_neutral_value_or_a_partial_edit() {
        let bindings = Bindings::new(vec![
            Binding::centered(1, "y".into(), domain(), 100., false),
            Binding::centered(0, "x".into(), domain(), 100., false),
        ])
        .unwrap();
        let frame = ControllerSample::signed([Some(0.), None]).unwrap();
        assert_eq!(
            bindings.live(frame).collect::<Vec<_>>(),
            [("y", None), ("x", Some(0.))]
        );
        assert!(bindings.edit(frame).is_none());
    }

    #[test]
    fn preserves_exact_keys_and_distinct_endpoint_policies() {
        let p = parameter("x", 1.04);
        let sample = ControllerSample::fractions([Some(1.2)]).unwrap();
        for (policy, value) in [(Endpoints::Quantized, 1.), (Endpoints::Pinned, 1.04)] {
            let b = Bindings::new(vec![Binding::linear(0, &p, policy)]).unwrap();
            assert_eq!(
                b.edit_preserving(
                    sample,
                    &ParameterBatch::exact(vec![(p.id.clone(), 0.12345)]).unwrap(),
                    [true]
                )
                .unwrap()
                .entries()[0]
                    .1,
                0.12345
            );
            assert_eq!(b.edit(sample).unwrap().entries()[0].1, value);
        }
        assert_eq!(
            ParameterBatch::exact(vec![(p.id, 0.12345)])
                .unwrap()
                .entries()[0]
                .1,
            0.12345
        );
    }

    #[test]
    fn an_unmoved_channel_restores_each_target_without_quantization() {
        let bindings = Bindings::new(vec![
            Binding::linear(0, &parameter("head", 30.), Endpoints::Pinned),
            Binding::centered(0, "eyes".into(), domain(), 50., true),
            Binding::centered(1, "body".into(), domain(), 50., false),
        ])
        .unwrap();
        let original = ParameterBatch::exact(vec![
            ("head".into(), 0.12345),
            ("eyes".into(), -1.25),
            ("body".into(), 5.),
        ])
        .unwrap();
        let sample = ControllerSample::signed([Some(0.5), Some(0.5)]).unwrap();
        let batch = bindings
            .edit_preserving(sample, &original, [true, false])
            .unwrap();
        assert_eq!(&batch.entries()[..2], &original.entries()[..2]);
        assert_eq!(batch.entries()[2].1, 7.5);
        let released = ControllerSample::signed([None, Some(0.5)]).unwrap();
        assert!(
            bindings
                .edit_preserving(released, &original, [true, false])
                .is_none()
        );
        let mut wrong = original.into_values();
        wrong.swap(0, 1);
        assert!(
            bindings
                .edit_preserving(
                    sample,
                    &ParameterBatch::exact(wrong).unwrap(),
                    [true, false]
                )
                .is_none()
        );
    }

    #[test]
    fn rejects_invalid_inputs_before_publication() {
        let b = |i| Binding::linear(i, &parameter("x", 30.), Endpoints::Pinned);
        assert!(Bindings::<2>::new(vec![b(0), b(1)]).is_err());
        assert!(Bindings::<2>::new(vec![b(2)]).is_err());
        assert!(ControllerSample::fractions([Some(f32::NAN)]).is_none());
        assert!(ControllerSample::signed([Some(f32::INFINITY)]).is_none());
        assert!(ParameterBatch::exact(vec![("x".into(), f32::NAN)]).is_none());
        assert!(ParameterBatch::exact(vec![]).is_none());
        assert!(ParameterBatch::exact(vec![(String::new(), 0.)]).is_none());
        assert!(ParameterBatch::exact(vec![("x".into(), 0.), ("x".into(), 1.)]).is_none());
        assert!(
            Bindings::<1>::new(vec![Binding::centered(
                0,
                "x".into(),
                domain(),
                101.,
                false
            )])
            .is_err()
        );
        assert!(
            Bindings::<1>::new(vec![Binding::linear(
                0,
                &parameter("x", -11.),
                Endpoints::Pinned
            )])
            .is_err()
        );
    }
}
