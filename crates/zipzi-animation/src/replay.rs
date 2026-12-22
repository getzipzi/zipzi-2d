//! Absolute time grid shared by standalone and combined previews.
use crate::AnimationError;

pub(crate) use zipzi_eval::time::canonical_tick;

#[test]
fn canonical_differences_preserve_discrete_boundaries_and_subframes() {
    use zipzi_eval::time::elapsed;
    let start = 1. / 60.;
    let end = 31_f32 / 60.;
    assert_eq!(elapsed(start, end), 0.5);
    assert!(elapsed(start, end.next_down()) < 0.5);
    assert!(elapsed(start, end.next_up()) > 0.5);
    assert_eq!(elapsed(0.001, end), end - 0.001);
}

pub(crate) fn steps(time: f32) -> Result<zipzi_eval::time::ReplaySteps, AnimationError> {
    if !time.is_finite() || time < 0. {
        return Err(AnimationError::InvalidTime);
    }
    zipzi_eval::time::ReplaySteps::new(zipzi_eval::time::key_time(time))
        .ok_or(AnimationError::SeekLimit)
}
