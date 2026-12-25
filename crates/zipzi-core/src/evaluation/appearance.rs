//! Local appearance is evaluated before inheriting the parent's colors.
use crate::document::MeshAppearanceChannel as Channel;
use crate::function::MixMode;
use crate::types::{Appearance, Status};
use zipzi_contract::evaluation::LocalMeshAppearance;

/// The character and motion each see the previous stage's bounded colors.
/// Opacity may exceed 1 until a BlendShape or compositing stage bounds it.
pub(super) fn mesh_offsets(
    id: &str,
    ordinary: Appearance,
    offsets: Option<&[Option<f32>; 7]>,
    motion: Option<&[f32; 7]>,
) -> Result<LocalMeshAppearance, Status> {
    let apply = |mut appearance: Appearance, values: &[f32; 7]| {
        for channel in Channel::ALL {
            let delta = values[channel as usize];
            if delta == 0. {
                continue;
            }
            let value = MixMode::Additive.apply(channel.get(appearance), delta, 1.);
            if !value.is_finite() {
                return Err(Status::error("INVALID_MESH_OFFSET", id));
            }
            let value = match channel {
                Channel::Opacity => value.max(0.),
                _ => value.clamp(0., 1.),
            };
            channel.set(&mut appearance, value);
        }
        Ok(appearance)
    };
    let character = match offsets {
        Some(values) => apply(ordinary, &values.map(Option::unwrap_or_default))?,
        None => ordinary,
    };
    let motion = match motion {
        Some(values) => apply(character, values)?,
        None => character,
    };
    Ok(LocalMeshAppearance {
        ordinary,
        character,
        motion,
        offsets: offsets.copied().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_eval::grid::{add_delta, clamp_blend};

    #[test]
    fn offsets_bound_each_stage_and_preserve_authored_values() {
        let mut offsets = [None; 7];
        offsets[Channel::Opacity as usize] = Some(0.5);
        offsets[Channel::MultiplyRed as usize] = Some(0.5);
        let mut motion = [0.; 7];
        motion[Channel::Opacity as usize] = -0.25;
        motion[Channel::MultiplyRed as usize] = -0.25;
        let stages =
            mesh_offsets("m", Appearance::default(), Some(&offsets), Some(&motion)).unwrap();
        assert_eq!(stages.offsets, offsets);
        assert_eq!(stages.character.opacity, 1.5);
        assert_eq!(stages.character.multiply, [1.; 3]);
        assert_eq!(stages.motion.opacity, 1.25);
        assert_eq!(stages.motion.multiply, [0.75, 1., 1.]);
        motion[0] = f32::INFINITY;
        assert_eq!(
            mesh_offsets("m", Appearance::default(), None, Some(&motion))
                .unwrap_err()
                .code,
            "INVALID_MESH_OFFSET"
        );
    }

    #[test]
    fn blend_deltas_cancel_before_the_final_clamp() {
        let mut a = Appearance::default();
        add_delta(&mut a, Some(1.), Some([1.; 3]), Some([-1.; 3]), 0.5);
        add_delta(
            &mut a,
            Some(-0.75),
            Some([-0.75, 0., -2.]),
            Some([0.75, 0., 2.]),
            1.,
        );
        clamp_blend(&mut a);
        assert_eq!(a.opacity, 0.75);
        assert_eq!(a.multiply, [0.75, 1., 0.]);
        assert_eq!(a.screen, [0.25, 0., 1.]);
    }
}
