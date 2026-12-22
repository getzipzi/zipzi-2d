//! The dense model and source projections differ in storage. They share
//! ordering, input lifetime and expression weight rules.
use crate::parameters::AutoEyeBlink;
use zipzi_contract::model::Parameter;

pub fn input(parameter: &Parameter, value: Option<f32>, blink: Option<&mut AutoEyeBlink>) -> f32 {
    if let Some(blink) = blink {
        blink.set_input_override(&parameter.id, value.is_some());
    }
    value
        .unwrap_or(parameter.default_value)
        .clamp(parameter.minimum, parameter.maximum)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Motions,
    Overrides,
    Expressions,
    Breath,
    Character,
    Physics,
    Pose,
}

/// Each adapter uses the same mutable frame throughout. No intermediate
/// stage can publish values or run subsequent stages after an error.
#[inline]
pub fn controls<E>(mut run: impl FnMut(Stage) -> Result<(), E>) -> Result<(), E> {
    use Stage::*;
    run(Motions)?;
    run(Overrides)?;
    run(Expressions)?;
    run(Breath)?;
    run(Character)?;
    run(Physics)?;
    run(Pose)
}

#[test]
fn failing_link_suppresses_breath_character_and_physics() {
    let mut stages = vec![];
    let result = controls(|s| {
        stages.push(s);
        if s == Stage::Expressions {
            Err(())
        } else {
            Ok(())
        }
    });
    assert!(result.is_err());
    assert_eq!(
        stages,
        [Stage::Motions, Stage::Overrides, Stage::Expressions]
    );
}
