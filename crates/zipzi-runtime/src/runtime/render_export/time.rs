use crate::{error, Result};
use zipzi_animation::represented_timeline_frame;
use zipzi_contract::render_export::{RenderIssue, RenderRange, RenderRate, RenderTime};
use zipzi_core::document::MotionClip;

pub(super) struct Schedule {
    pub time: RenderTime,
    pub issues: Vec<RenderIssue>,
}

fn invalid(message: &str) -> zipzi_sdk::Status {
    error("INVALID_RENDER_TIME", message)
}

impl Schedule {
    pub fn new(
        rate: RenderRate,
        range: RenderRange,
        clip: Option<&MotionClip>,
        exact_loop: bool,
    ) -> Result<Self> {
        let fps = normalized(rate)?;
        let (start, end, include_last, period) = match range {
            RenderRange::Seconds { start, end } => (start, end, false, None),
            RenderRange::AuthorFrames { start, end } => {
                let clip = clip.ok_or_else(|| invalid("Author frames require a direct clip"))?;
                if start >= end {
                    return Err(invalid("Expected a nonempty range of author frames"));
                }
                let author_fps = f64::from(clip.fps);
                (
                    start as f64 / author_fps,
                    end as f64 / author_fps,
                    false,
                    None,
                )
            }
            RenderRange::FullClip { cycles } => {
                let clip =
                    clip.ok_or_else(|| invalid("Combined playback requires an explicit range"))?;
                if cycles == 0 || (!clip.looping && cycles != 1) {
                    return Err(invalid(
                        "A full clip needs a positive cycle count; one-shot clips use one cycle",
                    ));
                }
                let author_fps = f64::from(clip.fps);
                let stored_duration = f64::from(clip.duration);
                let frame = represented_timeline_frame(stored_duration, clip.fps);
                let duration = frame.map_or(stored_duration, |frame| frame / author_fps);
                if clip.looping {
                    let period = frame.map_or(duration + 1. / author_fps, |frame| {
                        (frame + 1.) / author_fps
                    });
                    let end = frame.map_or(period * f64::from(cycles), |frame| {
                        (frame + 1.) * f64::from(cycles) / author_fps
                    });
                    (0., end, false, Some((period, clip.fps)))
                } else {
                    (0., duration, true, None)
                }
            }
        };
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.
            || end < start
            || (end == start && !include_last)
            || !(end as f32).is_finite()
        {
            return Err(invalid(
                "Expected a finite, nonnegative source time range representable by the evaluator",
            ));
        }
        let covered = first_frame_at_or_after(start, end, fps)?;
        let frame_count = covered
            .checked_add(u32::from(include_last))
            .ok_or_else(|| invalid("Frame count exceeds the representable range"))?;
        let display_seconds = offset(frame_count, fps);
        let mut issues = Vec::new();
        if let Some((period, author_fps)) = period {
            let frames = (period * f64::from(fps.num) / f64::from(fps.den)).round();
            let nearest_period = frames * f64::from(fps.den) / f64::from(fps.num);
            if period != nearest_period {
                issues.push(RenderIssue {
                    code: "INEXACT_LOOP".into(),
                    message: format!(
                        "The closest whole-frame cycle differs by {:+.9} seconds. Try the authored {author_fps} fps.",
                        nearest_period - period,
                    ),
                    blocking: exact_loop,
                });
            }
        } else if exact_loop {
            return Err(invalid("An exact loop requires a full looping clip"));
        }
        if !include_last && start + display_seconds != end {
            issues.push(RenderIssue {
                code: "FRAME_ROUNDING".into(),
                message: format!(
                    "The source range is {:.9} seconds; {} frames display for {:.9} seconds.",
                    end - start,
                    frame_count,
                    display_seconds,
                ),
                blocking: false,
            });
        }
        Ok(Self {
            time: RenderTime {
                fps,
                start_seconds: start,
                source_end_seconds: end,
                frame_count,
                display_seconds,
            },
            issues,
        })
    }

    #[cfg(any(feature = "gpu-observation", test))]
    pub fn sample_seconds(&self, frame: u32) -> f64 {
        self.time.start_seconds + offset(frame, self.time.fps)
    }
}

fn normalized(rate: RenderRate) -> Result<RenderRate> {
    if rate.num == 0 || rate.den == 0 {
        return Err(invalid(
            "Frame rate numerator and denominator must be positive",
        ));
    }
    let (mut divisor, mut remainder) = (rate.num, rate.den);
    while remainder != 0 {
        (divisor, remainder) = (remainder, divisor % remainder);
    }
    Ok(RenderRate {
        num: rate.num / divisor,
        den: rate.den / divisor,
    })
}

/// Convert a frame number using its integer time base rather than stepping a clock.
fn offset(frame: u32, rate: RenderRate) -> f64 {
    (u64::from(frame) * u64::from(rate.den)) as f64 / f64::from(rate.num)
}

fn first_frame_at_or_after(start: f64, end: f64, rate: RenderRate) -> Result<u32> {
    if start == end {
        return Ok(0);
    }
    let index = ((end - start) * f64::from(rate.num) / f64::from(rate.den)).ceil();
    if index > f64::from(u32::MAX) + 1. {
        return Err(invalid("Frame count exceeds the representable range"));
    }
    // Compare against the same presentation grid used for sampling. This resolves
    // a rounding error in the duration multiplication without a time tolerance.
    let mut index = index as u64;
    let at = |frame: u64| {
        start + (u128::from(frame) * u128::from(rate.den)) as f64 / f64::from(rate.num)
    };
    if index > 1 && at(index - 1) >= end {
        index -= 1;
    } else if at(index) < end {
        index += 1;
    }
    u32::try_from(index).map_err(|_| invalid("Frame count exceeds the representable range"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(num: u32, den: u32) -> RenderRate {
        RenderRate { num, den }
    }

    fn clip(duration: f32, looping: bool) -> MotionClip {
        MotionClip {
            id: "clip".into(),
            name: "Clip".into(),
            duration,
            fps: 30.,
            looping,
            restricted_beziers: false,
            fade_in: None,
            fade_out: None,
            track_order: vec![],
            tracks: Default::default(),
            events: Default::default(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        }
    }

    #[test]
    fn native_loop_holds_tail_and_compares_adjacent_float_values() {
        let duration: f32 = 239. / 30.;
        for (duration, expected) in [
            (duration.next_down(), 240),
            (duration, 240),
            (duration.next_up(), 241),
        ] {
            let clip = clip(duration, true);
            let plan = Schedule::new(
                rate(30, 1),
                RenderRange::FullClip { cycles: 1 },
                Some(&clip),
                false,
            )
            .unwrap();
            assert_eq!(plan.time.frame_count, expected);
        }
        let clip = clip(duration, true);
        let plan = Schedule::new(
            rate(60, 2),
            RenderRange::FullClip { cycles: 2 },
            Some(&clip),
            true,
        )
        .unwrap();
        assert_eq!(plan.time.fps, rate(30, 1));
        assert_eq!(plan.time.frame_count, 480);
        assert_eq!(plan.sample_seconds(239), 239. / 30.);
        assert_eq!(plan.sample_seconds(240), 8.);
        assert!(plan.issues.is_empty());
    }

    #[test]
    fn still_pose_and_one_shot_cover_last_pose() {
        for (duration, frames) in [(0., 1), (1. / 30., 2), (0.04, 3)] {
            let clip = clip(duration, false);
            let plan = Schedule::new(
                rate(30, 1),
                RenderRange::FullClip { cycles: 1 },
                Some(&clip),
                false,
            )
            .unwrap();
            assert_eq!(plan.time.frame_count, frames);
        }
    }

    #[test]
    fn fractional_rate_preserves_half_open_end_and_detects_overflow() {
        let fps = rate(24_000, 1_001);
        let end = offset(240, fps);
        for (end, frames) in [(end.next_down(), 240), (end, 240), (end.next_up(), 241)] {
            let plan =
                Schedule::new(fps, RenderRange::Seconds { start: 0., end }, None, false).unwrap();
            assert_eq!(plan.time.frame_count, frames);
        }
        assert!(Schedule::new(
            fps,
            RenderRange::Seconds {
                start: 0.,
                end: 1e12
            },
            None,
            false
        )
        .is_err());
        assert!(Schedule::new(
            rate(0, 1),
            RenderRange::Seconds { start: 0., end: 1. },
            None,
            false
        )
        .is_err());
    }

    #[test]
    fn exact_loop_is_a_plan_issue_when_output_rate_cannot_close_cycle() {
        let clip = clip(239. / 30., true);
        let plan = Schedule::new(
            rate(24_000, 1_001),
            RenderRange::FullClip { cycles: 1 },
            Some(&clip),
            true,
        )
        .unwrap();
        assert!(plan
            .issues
            .iter()
            .any(|issue| issue.code == "INEXACT_LOOP" && issue.blocking));
    }
}
