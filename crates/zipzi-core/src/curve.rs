//! Numeric sampling is shared with the game runtime. Editing operations live here.
pub mod editing;
pub use zipzi_eval::curve::{sample_scalar_curve, sample_scalar_edge, sequence_frame};
pub use zipzi_eval::motion::*;

#[cfg(test)]
mod sequence_tests {
    use super::sequence_frame;
    use crate::skeleton::{SequenceKey, SequenceMode::*};

    #[test]
    fn sequence_modes_are_stateless_at_keys_and_in_reverse_seek_order() {
        for (mode, frames) in [
            (Hold, [0, 0, 0, 0, 0]),
            (Once, [0, 1, 2, 2, 2]),
            (Loop, [0, 1, 2, 0, 1]),
            (Pingpong, [0, 1, 2, 1, 0]),
            (OnceReverse, [2, 1, 0, 0, 0]),
            (LoopReverse, [2, 1, 0, 2, 1]),
            (PingpongReverse, [2, 1, 0, 1, 2]),
        ] {
            let mut keys = [
                SequenceKey {
                    id: "start".into(),
                    time: 0.5,
                    mode,
                    index: 0,
                    delay: 0.125,
                },
                SequenceKey {
                    id: "stop".into(),
                    time: 1.125,
                    mode: Hold,
                    index: 1,
                    delay: 0.,
                },
            ];
            assert_eq!(sequence_frame(3, &keys, 0.5_f32.next_down()), None);
            assert_eq!(sequence_frame(3, &keys, 1.125), Some(1));
            assert_eq!(sequence_frame(3, &keys, 9.), Some(1));
            for step in (0..5).chain((0..5).rev()) {
                let t = 0.5 + step as f32 * 0.125;
                assert_eq!(
                    sequence_frame(3, &keys, t),
                    Some(frames[step]),
                    "{mode:?} {t}"
                );
                assert_eq!(sequence_frame(1, &keys, t), Some(0));
                assert_eq!(sequence_frame(0, &keys, t), None);
            }
            keys[0].delay = 0.;
            assert_eq!(sequence_frame(3, &keys, 1.), Some(frames[0]));
        }
    }
}
